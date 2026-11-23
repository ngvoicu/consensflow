//! The command line:
//!
//! ```text
//! cf-publish feeds plan --version <v> --archive <file> [--latest <file>] [--dry-run]
//!     prints the feeds this release moves, one per line, the new ones first
//! cf-publish feeds prerequisites --version <v> --base <url> [--dry-run]
//!     says whether the old feeds serve the bridge, which a later release needs
//! cf-publish feeds check --dir <dir> --version <v> --base <url>
//!     says whether, once published, the files and the feeds serve what the rule says
//! cf-publish feeds setup --base <url> [--dry-run]
//!     makes feed2-alpha and feed2-stable serve the bytes of feed-alpha and feed-stable, once,
//!     before either bridge ships (refuses a new feed that holds other bytes)
//! cf-publish sums --dir <dist> --version <v>
//!     writes the SHA256SUMS of the release built in <dist>, and the copy of it the
//!     signing job signs, whose name it prints
//! cf-publish publish --dir <dist> --tag v<version> --base <url> [--repo <owner>/<repo>]
//!     publishes the release built in <dist>, and moves its feeds
//! ```
//!
//! `--dry-run` is for a hand run of the workflow, which publishes nothing: what
//! a tag would be refused for is said, and is not a failure. `--attempts` and
//! `--wait` (milliseconds) say how long the reads wait for a feed that is not
//! right yet. `publish` works on `--repo`, else `GH_REPO`, else
//! `GITHUB_REPOSITORY`, and only for the push of the tag it is asked for
//! (`GITHUB_EVENT_NAME`, `GITHUB_REF_TYPE` and `GITHUB_REF_NAME`).
//!
//! Every failure ends the run with status 1 and one line on stderr, prefixed by
//! the command (`feeds: `, `sums: ` or `publish: `); a refusal of the rule is
//! that too.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use crate::assets::{members_of, missing_for_old_apps};
use crate::checks::{check_feeds, check_feeds_with, check_prerequisites};
use crate::failure::Failure;
use crate::gh::ProcessGh;
use crate::manifest::Manifest;
use crate::publish::{publish_release, Means, Publication};
use crate::read::{Patience, Reader};
use crate::rule::{plan_feeds, role_of, Role};
use crate::setup::{setup_feeds, SetupMeans};
use crate::sums::{update_key, write_sums};
use crate::version::Version;

/// What the workflow's run says about itself, read once by `main`: `publish`
/// publishes only for the push of the version tag it is asked for.
#[derive(Clone, Debug, Default)]
pub struct Environment {
    /// `GITHUB_EVENT_NAME`.
    pub event_name: Option<String>,
    /// `GITHUB_REF_TYPE`.
    pub ref_type: Option<String>,
    /// `GITHUB_REF_NAME`.
    pub ref_name: Option<String>,
    /// `GH_REPO`, the repository `gh` works on.
    pub gh_repo: Option<String>,
    /// `GITHUB_REPOSITORY`.
    pub github_repository: Option<String>,
    /// `CF_PUBLISH_TEST_KEY`, the tests' own key, which a build with the tests'
    /// kit (`test-support`) checks SHA256SUMS against; never read otherwise.
    pub test_key: Option<String>,
    /// `CF_PUBLISH_TEST_MANIFEST`, the text of a feeds manifest the tests run the binary on in
    /// place of `app/feeds.json`; never read where the tests' kit is not built.
    pub test_manifest: Option<String>,
}

/// The manifest the rule is read from: `app/feeds.json` as it was when this was built, or in a
/// build with the tests' kit the one `CF_PUBLISH_TEST_MANIFEST` carries.
fn manifest_of(env: &Environment) -> Result<Manifest, Failure> {
    #[cfg(feature = "test-support")]
    if let Some(text) = env.test_manifest.as_ref().filter(|text| !text.is_empty()) {
        let document: serde_json::Value = serde_json::from_str(text)
            .map_err(|cause| Failure::new(format!("CF_PUBLISH_TEST_MANIFEST: {cause}")))?;
        return Manifest::from_json(&document);
    }
    #[cfg(not(feature = "test-support"))]
    let _ = &env.test_manifest;
    Manifest::embedded()
}

/// The words after a command's name, by option.
struct Options {
    values: BTreeMap<String, String>,
    flags: BTreeSet<String>,
}

impl Options {
    /// `args` as options: `--name value` or `--name=value` for the names in
    /// `takes`, `--name` for the names in `flags`; anything else is refused.
    fn parse(args: &[String], takes: &[&str], flags: &[&str]) -> Result<Self, Failure> {
        let mut options = Self {
            values: BTreeMap::new(),
            flags: BTreeSet::new(),
        };
        let mut words = args.iter();
        while let Some(word) = words.next() {
            let Some(option) = word.strip_prefix("--") else {
                return Err(Failure::new(if word.starts_with('-') && word.len() > 1 {
                    format!("Unknown option '{word}'")
                } else {
                    format!(
                        "Unexpected argument '{word}'. This command does not take positional arguments"
                    )
                }));
            };
            let (name, joined) = match option.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (option, None),
            };
            if takes.contains(&name) {
                let value = match joined {
                    Some(value) => value.to_string(),
                    None => words.next().cloned().ok_or_else(|| {
                        Failure::new(format!("Option '--{name} <value>' argument missing"))
                    })?,
                };
                options.values.insert(name.to_string(), value);
            } else if flags.contains(&name) && joined.is_none() {
                options.flags.insert(name.to_string());
            } else {
                return Err(Failure::new(format!("Unknown option '{word}'")));
            }
        }
        Ok(options)
    }

    /// The value of `name`, where one was given and is not empty.
    fn get(&self, name: &str) -> Option<&str> {
        self.values
            .get(name)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }

    fn flag(&self, name: &str) -> bool {
        self.flags.contains(name)
    }

    /// How long reads wait: what `--attempts` and `--wait` say, else twelve
    /// asks five seconds apart.
    fn patience(&self) -> Result<Patience, Failure> {
        let number = |name: &str, otherwise: u64| -> Result<u64, Failure> {
            match self.values.get(name) {
                None => Ok(otherwise),
                Some(text) => text.parse().map_err(|_| {
                    Failure::new(format!("--{name} needs a whole number, not {text}"))
                }),
            }
        };
        let attempts = u32::try_from(number("attempts", 12)?).unwrap_or(u32::MAX);
        if attempts == 0 {
            return Err(Failure::new("--attempts needs at least 1"));
        }
        Ok(Patience::new(
            attempts,
            Duration::from_millis(number("wait", 5000)?),
        ))
    }
}

/// What a command found, said as it is by the one that runs it: refusals, or
/// for a hand run what a tag would meet. The status is 1 for a refusal, 0 for a
/// hand run's.
fn say(
    problems: &[String],
    dry: bool,
    ok: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, Failure> {
    if problems.is_empty() {
        writeln!(out, "feeds: {ok}")?;
        return Ok(0);
    }
    for problem in problems {
        let note = if dry { " (a tag would be refused)" } else { "" };
        writeln!(err, "feeds{note}: {problem}")?;
    }
    Ok(u8::from(!dry))
}

/// The feeds a release moves, and the role it has, or why it may not; with the latest.json it
/// made (`latest`), what that declares held to the rule too.
fn planned(
    version: &str,
    archive: &str,
    latest: Option<&str>,
    env: &Environment,
) -> Result<(Version, Role, Vec<String>), Failure> {
    let manifest = manifest_of(env)?;
    let members = members_of(Path::new(archive))?;
    let version = Version::parse(version)?;
    let feeds = plan_feeds(&version, &missing_for_old_apps(&members), &manifest)?;
    let role = role_of(&version, &manifest)?;
    if let Some(latest) = latest {
        let bytes = std::fs::read(latest)
            .map_err(|cause| Failure::new(format!("could not read {latest}: {cause}")))?;
        let problems = crate::rule::minimum_problems(&version, &manifest, &bytes);
        if !problems.is_empty() {
            return Err(Failure::new(problems.join("; ")));
        }
    }
    Ok((version, role, feeds))
}

fn plan(
    options: &Options,
    env: &Environment,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, Failure> {
    let (Some(version), Some(archive)) = (options.get("version"), options.get("archive")) else {
        return Err(Failure::new("plan needs --version and --archive"));
    };
    let dry = options.flag("dry-run");
    match planned(version, archive, options.get("latest"), env) {
        Ok((version, role, feeds)) => {
            writeln!(
                err,
                "feeds: {version} is {}: {}",
                role.describe(),
                feeds.join(", ")
            )?;
            writeln!(out, "{}", feeds.join("\n"))?;
            Ok(0)
        }
        Err(refusal) if dry => say(&[refusal.to_string()], dry, "", out, err),
        Err(refusal) => Err(refusal),
    }
}

fn prerequisites(
    options: &Options,
    env: &Environment,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, Failure> {
    let (Some(version), Some(base)) = (options.get("version"), options.get("base")) else {
        return Err(Failure::new("prerequisites needs --version and --base"));
    };
    let manifest = manifest_of(env)?;
    let patience = options.patience()?;
    let (problems, role) = match Version::parse(version) {
        Err(refusal) => (vec![refusal.to_string()], None),
        Ok(version) => {
            let problems = check_prerequisites(&version, base, &manifest, patience);
            let role = role_of(&version, &manifest)
                .ok()
                .filter(|_| problems.is_empty());
            (problems, role)
        }
    };
    let ok = format!(
        "{version} may move its feeds ({})",
        match role {
            Some(Role::Bridge) => "it is the bridge",
            Some(Role::Guard) =>
                "it moves a frozen feed, and the bridges it needs are out, with their files",
            Some(Role::Later) if manifest.guard.is_none() => {
                "the old feeds serve the bridge, with its files"
            }
            Some(Role::Later) => "the bridges it needs are out, with their files",
            None => "the rule is met",
        }
    );
    say(&problems, options.flag("dry-run"), &ok, out, err)
}

fn check(
    options: &Options,
    env: &Environment,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, Failure> {
    let (Some(dir), Some(version), Some(base)) = (
        options.get("dir"),
        options.get("version"),
        options.get("base"),
    ) else {
        return Err(Failure::new("check needs --dir, --version and --base"));
    };
    let manifest = manifest_of(env)?;
    let patience = options.patience()?;
    let problems = match Version::parse(version) {
        Err(refusal) => vec![refusal.to_string()],
        Ok(version) => {
            let dir = Path::new(dir);
            // With the repository known (the workflow's step has it), what is decided is read
            // through the API, and the public downloads only confirm it.
            let repo = options
                .get("repo")
                .or(env.gh_repo.as_deref())
                .filter(|repo| !repo.is_empty());
            match repo {
                Some(repo) => check_feeds_with(
                    dir,
                    &version,
                    base,
                    &manifest,
                    &mut Reader::through(&ProcessGh, repo, patience),
                    Some(&mut Reader::new(patience)),
                )?,
                None => check_feeds(dir, &version, base, &manifest, patience)?,
            }
        }
    };
    say(
        &problems,
        false,
        "serve this release as the rule says",
        out,
        err,
    )
}

/// `cf-publish feeds setup`: the new feeds, made once.
fn setup(
    options: &Options,
    env: &Environment,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, Failure> {
    let Some(base) = options.get("base") else {
        return Err(Failure::new("setup needs --base"));
    };
    let manifest = manifest_of(env)?;
    let dry = options.flag("dry-run");
    let scratch = (0..)
        .map(|count| {
            std::env::temp_dir().join(format!("cf-publish-setup-{}-{count}", std::process::id()))
        })
        .find(|path| std::fs::create_dir(path).is_ok())
        .ok_or_else(|| Failure::new("could not make a folder for the setup"))?;
    let log = |line: &str| {
        let _ = writeln!(std::io::stderr(), "feeds: {line}");
    };
    let means = SetupMeans {
        gh: &ProcessGh,
        log: &log,
    };
    let repo = options
        .get("repo")
        .or(env.gh_repo.as_deref())
        .or(env.github_repository.as_deref())
        .filter(|repo| !repo.is_empty());
    let Some(repo) = repo else {
        let _ = std::fs::remove_dir_all(&scratch);
        return Err(Failure::new(
            "setup needs the repository: --repo, or GH_REPO",
        ));
    };
    let done = setup_feeds(
        &manifest,
        base,
        repo,
        options.patience()?,
        &means,
        &scratch,
        dry,
    );
    let _ = std::fs::remove_dir_all(&scratch);
    for (feed, did) in done? {
        writeln!(
            out,
            "feeds: {feed} {}{}",
            did,
            if dry {
                " (dry run: nothing written)"
            } else {
                ""
            }
        )?;
    }
    let _ = err;
    Ok(0)
}

/// `cf-publish feeds …`.
fn feeds(
    args: &[String],
    env: &Environment,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8, Failure> {
    let (command, rest) = args.split_first().map_or((None, &[][..]), |(first, rest)| {
        (Some(first.as_str()), rest)
    });
    let takes = [
        "version", "archive", "latest", "dir", "base", "attempts", "wait",
    ];
    let options = Options::parse(rest, &takes, &["dry-run"])?;
    match command {
        Some("plan") => plan(&options, env, out, err),
        Some("prerequisites") => prerequisites(&options, env, out, err),
        Some("check") => check(&options, env, out, err),
        Some("setup") => setup(&options, env, out, err),
        _ => Err(Failure::new(
            "usage: cf-publish feeds plan|prerequisites|check|setup",
        )),
    }
}

/// `cf-publish sums …`: the SHA256SUMS of the release built in `--dir`, and the
/// copy of it that is signed ([`write_sums`]).
fn sums(args: &[String], out: &mut dyn Write) -> Result<u8, Failure> {
    let options = Options::parse(args, &["dir", "version"], &[])?;
    let (Some(dir), Some(version)) = (options.get("dir"), options.get("version")) else {
        return Err(Failure::new("sums needs --dir and --version"));
    };
    let signed = write_sums(Path::new(dir), &Version::parse(version)?)?;
    writeln!(out, "{signed}")?;
    Ok(0)
}

/// `cf-publish publish …`: the release built in `--dir`, for the push of the
/// version tag `--tag` and no other run.
fn publish(args: &[String], env: &Environment, out: &mut dyn Write) -> Result<u8, Failure> {
    let options = Options::parse(args, &["dir", "tag", "base", "repo"], &[])?;
    let repo = options
        .get("repo")
        .or(env.gh_repo.as_deref())
        .or(env.github_repository.as_deref())
        .filter(|repo| !repo.is_empty());
    let (Some(dir), Some(tag), Some(base), Some(repo)) = (
        options.get("dir"),
        options.get("tag"),
        options.get("base"),
        repo,
    ) else {
        return Err(Failure::new(
            "publish needs --dir, --tag and --base, and the repository (GH_REPO)",
        ));
    };
    if env.event_name.as_deref() != Some("push") || env.ref_type.as_deref() != Some("tag") {
        return Err(Failure::new(format!(
            "only the push of a version tag publishes; this is {} on {}",
            env.event_name.as_deref().unwrap_or("not a workflow"),
            env.ref_type.as_deref().unwrap_or("nothing"),
        )));
    }
    if env.ref_name.as_deref() != Some(tag) {
        return Err(Failure::new(format!(
            "this run is for {}, and it was asked to publish {tag}",
            env.ref_name.as_deref().unwrap_or("undefined"),
        )));
    }
    let manifest = manifest_of(env)?;
    let key = signing_key(env)?;
    let out = RefCell::new(out);
    let log = |line: &str| {
        let _ = writeln!(out.borrow_mut(), "publish: {line}");
    };
    let publication = Publication {
        dir: Path::new(dir),
        tag,
        base,
        repo,
        manifest: &manifest,
        patience: Patience::default(),
        key: &key,
    };
    let means = Means {
        gh: &ProcessGh,
        members: &members_of,
        log: &log,
    };
    let done = publish_release(&publication, &means)?;
    let moved: Vec<String> = done
        .feeds
        .iter()
        .map(|(feed, did)| format!("{feed} {did}"))
        .collect();
    writeln!(
        out.borrow_mut(),
        "publish: {}: the release was {}; {}",
        done.version,
        done.release,
        moved.join(", ")
    )?;
    Ok(0)
}

/// The key SHA256SUMS must be signed by: the update key this binary was built
/// with. A build with the tests' kit (`test-support`, never the release's) takes
/// the tests' own from `CF_PUBLISH_TEST_KEY`, for the tests that run the
/// workflow's steps as written.
fn signing_key(env: &Environment) -> Result<String, Failure> {
    #[cfg(feature = "test-support")]
    if let Some(key) = &env.test_key {
        return Ok(key.clone());
    }
    #[cfg(not(feature = "test-support"))]
    let _ = &env.test_key;
    update_key()
}

/// Runs the command line `args` (without the program's name): the status it
/// ends with, 0 when it finished and 1 when it could not or the rule refused.
pub fn run(args: &[String], env: &Environment, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (who, result) = match args.first().map(String::as_str) {
        Some("feeds") => ("feeds", feeds(&args[1..], env, out, err)),
        Some("sums") => ("sums", sums(&args[1..], out)),
        Some("publish") => ("publish", publish(&args[1..], env, out)),
        _ => (
            "cf-publish",
            Err(Failure::new(
                "usage: cf-publish feeds plan|prerequisites|check, sums, or publish",
            )),
        ),
    };
    match result {
        Ok(status) => status,
        Err(failure) => {
            let _ = writeln!(err, "{who}: {failure}");
            1
        }
    }
}
