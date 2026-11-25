//! The command line:
//!
//! ```text
//! cf-publish release publish --dir <dist> --tag v<version> [--repo <owner>/<repo>] [--dry-run]
//!     makes the versioned release built in <dist>, and nothing else: no feed is touched
//! cf-publish release check-archive --archive <file> --latest <file> --signature <file> --tag v<version> [--repo <owner>/<repo>]
//!     the Mac archive and latest.json built, held to what the tag's publisher holds them to
//!     (read-only: the trial that builds the artifacts runs it, so that no tag is spent on a
//!     build the publisher would refuse)
//! cf-publish release describe --tag v<version>
//!     prints, as JSON, every remote object that publishing the tag can write
//! cf-publish feeds init --alpha-from v<x> --stable-from v<y> [--dry-run]
//!     once: makes the branch of the new feeds, both endpoints together
//! cf-publish feeds offer --tag v<version> [--latest <file>] [--dry-run]
//!     offers a published release on the new feeds it serves, forward only
//! cf-publish feeds freeze --channel alpha|stable [--dry-run]
//!     once at each bridge: the old feed's last write
//! cf-publish feeds close --channel alpha|stable [--dry-run]
//!     closes the window a freeze left (the old feed with no latest.json), by one rename and
//!     nothing else, after judging what it serves; what is wrong elsewhere it says, and it
//!     stops nothing
//! cf-publish feeds prove [--tag v<version> [--held <file>]]
//!     writes nothing: judges every release a feed names, reads the five public addresses until
//!     each serves what the API holds, and reads everything again; with --held, holds the release
//!     of --tag to the files listed there (`<sha256>  <name>`), file for file. Where the state
//!     moved under it, it is made again from nothing, up to three times
//! cf-publish sums --dir <dist> --version <v>
//!     writes the SHA256SUMS of the release built in <dist>, and the copy of it the
//!     signing job signs, whose name it prints
//! ```
//!
//! Every feeds command works on `--repo`, else `GH_REPO`, else `GITHUB_REPOSITORY`, and derives
//! where the public reads from it; `--raw-base` and `--download-base` name other bases (the
//! tests'), `--attempts` and `--wait` (milliseconds) say how long a public read waits, and `--pause`
//! (milliseconds) how long a command waits between asking GitHub again. Every command that
//! writes has `--dry-run`, which plans and writes nothing, and ends with one line that says what
//! it wrote, by kind and count.
//!
//! Every failure ends the run with status 1 and one line on stderr, prefixed by the command
//! (`feeds: `, `release: ` or `sums: `).

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::api::Api;
use crate::assets::members_of;
use crate::failure::Failure;
use crate::freeze::{close, freeze, Closed, Frozen};
use crate::gh::{ProcessGh, Runner};
use crate::init::{init, Inited};
use crate::manifest::Manifest;
use crate::offer::{offer, Means, Source};
use crate::prove::{prove, Held, Proved, Public};
use crate::publish::{
    archive_problems, prove_published, publish_release, Built, Means as PublishMeans, Publication,
    Writes,
};
use crate::read::Patience;
use crate::sums::{update_key, write_sums};
use crate::version::{Channel, Version};

/// What the workflow's run says about itself, read once by `main`: `release publish` publishes
/// only for the push of the version tag it is asked for.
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
    /// kit (`test-support`) checks signatures against; never read otherwise.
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

    fn number(&self, name: &str, otherwise: u64) -> Result<u64, Failure> {
        match self.values.get(name) {
            None => Ok(otherwise),
            Some(text) => text
                .parse()
                .map_err(|_| Failure::new(format!("--{name} needs a whole number, not {text}"))),
        }
    }

    /// How long a public read waits when `--attempts` or `--wait` say so: `own` otherwise.
    fn patience(&self, own: Patience) -> Result<Patience, Failure> {
        if !self.values.contains_key("attempts") && !self.values.contains_key("wait") {
            return Ok(own);
        }
        let attempts =
            u32::try_from(self.number("attempts", u64::from(own.attempts))?).unwrap_or(u32::MAX);
        if attempts == 0 {
            return Err(Failure::new("--attempts needs at least 1"));
        }
        let wait = self.number("wait", own.wait.as_millis().try_into().unwrap_or(u64::MAX))?;
        Ok(Patience::new(attempts, Duration::from_millis(wait)))
    }
}

/// What a command wrote, counted by kind from the `gh` calls it made.
#[derive(Default)]
struct Tally(RefCell<BTreeMap<&'static str, usize>>);

impl Tally {
    /// Counts `line` (a call as the runner logs it) if it writes.
    fn count(&self, line: &str) {
        let Some(call) = line.strip_prefix("gh ") else {
            return;
        };
        let kind = if call.starts_with("release create") {
            "release made"
        } else if call.starts_with("release upload") {
            "upload"
        } else if call.starts_with("release delete-asset") {
            "file deleted"
        } else if call.starts_with("release edit") {
            "release edited"
        } else if call.contains("--method PATCH") && call.contains("/releases/assets/") {
            "file renamed"
        } else if call.contains("--method POST") && call.contains("/git/blobs") {
            "blob"
        } else if call.contains("--method POST") && call.contains("/git/trees") {
            "tree"
        } else if call.contains("--method POST") && call.contains("/git/commits") {
            "commit"
        } else if call.contains("--method POST") && call.contains("/git/refs") {
            "branch made"
        } else if call.contains("--method PATCH") && call.contains("/git/refs/") {
            "branch update"
        } else {
            return;
        };
        *self.0.borrow_mut().entry(kind).or_default() += 1;
    }

    fn said(&self) -> String {
        let counts = self.0.borrow();
        if counts.is_empty() {
            return "wrote nothing".to_string();
        }
        let parts: Vec<String> = counts
            .iter()
            .map(|(kind, count)| format!("{count} {kind}"))
            .collect();
        format!("wrote {}", parts.join(", "))
    }
}

/// A scratch folder for the commands that send files to GitHub, removed when it is dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(base: Option<&str>) -> Result<Self, Failure> {
        let root = base.map_or_else(std::env::temp_dir, PathBuf::from);
        for attempt in 0..1000 {
            let path = root.join(format!("cf-publish-{}-{attempt}", std::process::id()));
            if fs::create_dir(&path).is_ok() {
                return Ok(Self(path));
            }
        }
        Err(Failure::new("could not make a scratch folder"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The repository a command works on.
fn repo_of<'a>(options: &'a Options, env: &'a Environment) -> Result<&'a str, Failure> {
    options
        .get("repo")
        .or(env.gh_repo.as_deref())
        .or(env.github_repository.as_deref())
        .filter(|repo| !repo.is_empty())
        .ok_or_else(|| Failure::new("it needs the repository: --repo, or GH_REPO"))
}

const FEEDS_TAKES: [&str; 14] = [
    "repo",
    "tag",
    "latest",
    "channel",
    "alpha-from",
    "stable-from",
    "raw-base",
    "download-base",
    "attempts",
    "wait",
    "pause",
    "work",
    "dir",
    "held",
];

/// How many times `feeds prove` run by itself makes its proof against a state that moved.
const TRIES: usize = 3;

/// The proof of the command `feeds prove`, and the one loop there is: made, and made again only
/// where the record moved, each time with a new [`Api`] and so an empty record. An operation is a
/// library function that is handed its `Api` and can make no other, so it cannot reach this.
pub(crate) fn prove_command<'a>(
    new_api: impl Fn() -> Api<'a>,
    manifest: &Manifest,
    public: &Public,
    release: Option<&Version>,
    held: Option<&Held>,
) -> Result<Proved, Failure> {
    let mut moved = Failure::new("not proved");
    for _ in 0..TRIES {
        match prove(&new_api(), manifest, public, release, held) {
            Err(failure) if failure.is_moved() => moved = failure,
            other => return other,
        }
    }
    Err(moved.after(&format!(
        "the state moved while it was proved, {TRIES} times: another run writes the feeds; run this again when it has ended\n"
    )))
}

/// The list `--held` names: the SHA-256 and name of each file of a release, a line each.
fn held_of(path: &str) -> Result<Held, Failure> {
    let text = fs::read_to_string(path)
        .map_err(|cause| Failure::new(format!("could not read {path}: {cause}")))?;
    let mut held = Held::new();
    for line in text.lines() {
        let row = line.split_once("  ").filter(|(sha256, name)| {
            sha256.len() == 64
                && sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                && !name.is_empty()
        });
        let Some((sha256, name)) = row else {
            return Err(Failure::new(format!(
                "{path}: {line:?} is not a SHA-256, two spaces and a file name"
            )));
        };
        if held.insert(name.to_string(), sha256.to_string()).is_some() {
            return Err(Failure::new(format!("{path}: {name} is listed twice")));
        }
    }
    if held.is_empty() {
        return Err(Failure::new(format!("{path} lists no file")));
    }
    Ok(held)
}

/// Where the public is read, and how long: the repository's, unless the options name other bases.
fn public_of(
    options: &Options,
    env: &Environment,
    repo: &str,
    manifest: &Manifest,
) -> Result<Public, Failure> {
    let mut public = Public::of(repo, manifest);
    public.key = Some(signing_key(env)?);
    if let Some(raw) = options.get("raw-base") {
        public.raw = raw.to_string();
    }
    if let Some(download) = options.get("download-base") {
        public.download = download.to_string();
    }
    public.raw_patience = options.patience(public.raw_patience)?;
    public.download_patience = options.patience(public.download_patience)?;
    Ok(public)
}

/// `cf-publish feeds …`.
///
/// What it says of its own calls to GitHub comes after what it says of the result: a failure
/// begins with its first line (a freeze that left a feed in the window begins with the command to
/// run), and the calls follow it, so that the first thing a person reads in the log and in a job's
/// summary is what to do.
fn feeds(args: &[String], env: &Environment, out: &mut dyn Write) -> Result<u8, Failure> {
    let calls = RefCell::new(Vec::<String>::new());
    let result = feeds_run(args, env, out, &calls);
    let calls = calls.into_inner();
    match result {
        // The calls come before what the run wrote, so that the last line a run ends with is the
        // one that says what it wrote.
        Ok((status, wrote)) => {
            for line in calls {
                writeln!(out, "feeds: {line}")?;
            }
            writeln!(out, "feeds: {wrote}")?;
            Ok(status)
        }
        Err(failure) if calls.is_empty() => Err(failure),
        Err(failure) => Err(Failure::new(format!(
            "{failure}\n\nthe calls made, in order:\n{}",
            calls
                .iter()
                .map(|line| format!("  {line}"))
                .collect::<Vec<_>>()
                .join("\n")
        ))),
    }
}

fn feeds_run(
    args: &[String],
    env: &Environment,
    out: &mut dyn Write,
    calls: &RefCell<Vec<String>>,
) -> Result<(u8, String), Failure> {
    let (command, rest) = args.split_first().map_or((None, &[][..]), |(first, rest)| {
        (Some(first.as_str()), rest)
    });
    let options = Options::parse(rest, &FEEDS_TAKES, &["dry-run"])?;
    if options.get("held").is_some() && command != Some("prove") {
        return Err(Failure::new("--held is a word of `feeds prove`"));
    }
    let manifest = manifest_of(env)?;
    let repo = repo_of(&options, env)?;
    let scratch = Scratch::new(options.get("work"))?;
    let tally = Tally::default();
    let out = RefCell::new(out);
    let log = |line: &str| {
        tally.count(line);
        calls.borrow_mut().push(line.to_string());
    };
    let runner = Runner::new(&ProcessGh, &scratch.0, &log);
    let api = Api::new(runner, repo);
    let public = public_of(&options, env, repo, &manifest)?;
    let key = signing_key(env)?;
    let means = Means {
        api: &api,
        manifest: &manifest,
        key: &key,
        public: &public,
        pause: Duration::from_millis(options.number("pause", 3000)?),
    };
    let dry = options.flag("dry-run");
    let say = |line: String| {
        let _ = writeln!(out.borrow_mut(), "feeds: {line}");
    };
    match command {
        Some("init") => {
            let (Some(alpha), Some(stable)) =
                (options.get("alpha-from"), options.get("stable-from"))
            else {
                return Err(Failure::new("init needs --alpha-from and --stable-from"));
            };
            match init(&means, alpha, stable, dry)? {
                Inited::Made(commit) => say(format!(
                    "the branch {} is made at {commit}",
                    manifest.branch
                )),
                Inited::Already => say(format!(
                    "the branch {} is there with these files: nothing to do",
                    manifest.branch
                )),
            }
        }
        Some("offer") => {
            let Some(tag) = options.get("tag") else {
                return Err(Failure::new("offer needs --tag"));
            };
            let built = match options.get("latest") {
                Some(path) => Some(
                    fs::read(path)
                        .map_err(|cause| Failure::new(format!("could not read {path}: {cause}")))?,
                ),
                None => None,
            };
            let source = match &built {
                Some(bytes) => Source::Built(bytes),
                None => Source::Published,
            };
            let dry = dry || built.is_some();
            let offered = offer(&means, tag, &source, dry)?;
            for (channel, action) in &offered.plan.moves {
                say(format!("{}: {action:?}", manifest.path(*channel)));
            }
            if dry {
                say(format!("{tag} would be offered (a dry run)"));
            }
        }
        Some("freeze") => {
            let channel = options
                .get("channel")
                .and_then(Channel::from_name)
                .ok_or_else(|| Failure::new("freeze needs --channel alpha or stable"))?;
            for (feed, did) in freeze(&means, channel, dry)? {
                say(format!(
                    "{feed}: {}",
                    match did {
                        Frozen::Written => "frozen at its bridge",
                        Frozen::Already => "already frozen at its bridge",
                    }
                ));
            }
        }
        Some("close") => {
            let channel = options
                .get("channel")
                .and_then(Channel::from_name)
                .ok_or_else(|| Failure::new("close needs --channel alpha or stable"))?;
            let mut closed = false;
            let closing = close(&means, channel, dry)?;
            for (feed, did) in closing.feeds {
                closed |= did == Closed::Closed;
                say(format!(
                    "{feed}: {}",
                    match did {
                        Closed::NoWindow => "has its latest.json: nothing to close",
                        Closed::Closed => "its staged file is now its latest.json",
                        Closed::Would =>
                            "its staged file would be renamed to latest.json (a dry run)",
                    }
                ));
            }
            if closed {
                say(format!(
                    "the window is closed: now run `cf-publish feeds freeze --channel {}` to finish the freeze",
                    channel.name()
                ));
            }
            if !closing.elsewhere.is_empty() {
                for problem in &closing.elsewhere {
                    say(format!(
                        "elsewhere, which does not stop the close: {problem}"
                    ));
                }
                say(
                    "run `cf-publish feeds prove`: not everything the feeds name holds".to_string(),
                );
            }
        }
        Some("prove") => {
            let version = match options.get("tag") {
                Some(tag) => Some(tag.strip_prefix('v').map_or_else(
                    || Err(Failure::new(format!("{tag} is not a version tag"))),
                    Version::parse,
                )?),
                None => None,
            };
            let held = options.get("held").map(held_of).transpose()?;
            if held.is_some() && version.is_none() {
                return Err(Failure::new("--held needs the --tag it lists the files of"));
            }
            let proved = prove_command(
                || Api::new(Runner::new(&ProcessGh, &scratch.0, &log), repo),
                &manifest,
                &public,
                version.as_ref(),
                held.as_ref(),
            )?;
            say(format!(
                "every public address serves what the API holds ({} reads)",
                proved.reads
            ));
        }
        _ => {
            return Err(Failure::new(
                "usage: cf-publish feeds init|offer|freeze|close|prove",
            ))
        }
    }
    Ok((0, tally.said()))
}

/// `cf-publish release …`.
fn release(args: &[String], env: &Environment, out: &mut dyn Write) -> Result<u8, Failure> {
    let (command, rest) = args.split_first().map_or((None, &[][..]), |(first, rest)| {
        (Some(first.as_str()), rest)
    });
    let options = Options::parse(
        rest,
        &[
            "dir",
            "tag",
            "repo",
            "archive",
            "latest",
            "signature",
            "raw-base",
            "download-base",
            "attempts",
            "wait",
            "pause",
        ],
        &["dry-run"],
    )?;
    match command {
        Some("check-archive") => check_archive(&options, env, out),
        Some("describe") => {
            let Some(tag) = options.get("tag") else {
                return Err(Failure::new("describe needs --tag"));
            };
            let version = tag
                .strip_prefix('v')
                .ok_or_else(|| Failure::new(format!("{tag} is not a version tag")))
                .and_then(Version::parse)?;
            writeln!(out, "{}", Writes::of(&version).describe())?;
            Ok(0)
        }
        Some("publish") => publish(&options, env, out),
        _ => Err(Failure::new("usage: cf-publish release publish|describe")),
    }
}

/// `cf-publish release check-archive …`: the archive and document built for a release, held to
/// the checks of the tag's publisher.
fn check_archive(options: &Options, env: &Environment, out: &mut dyn Write) -> Result<u8, Failure> {
    let repo = repo_of(options, env)?;
    let (Some(archive), Some(latest), Some(signature), Some(tag)) = (
        options.get("archive"),
        options.get("latest"),
        options.get("signature"),
        options.get("tag"),
    ) else {
        return Err(Failure::new(
            "check-archive needs --archive, --latest, --signature and --tag",
        ));
    };
    let version = tag
        .strip_prefix('v')
        .ok_or_else(|| Failure::new(format!("{tag} is not a version tag")))
        .and_then(Version::parse)?;
    let read = |path: &str| {
        fs::read(path).map_err(|cause| Failure::new(format!("could not read {path}: {cause}")))
    };
    let (latest, signature, bytes) = (read(latest)?, read(signature)?, read(archive)?);
    let members = members_of(Path::new(archive))?;
    let key = signing_key(env)?;
    let scratch = Scratch::new(None)?;
    let (problems, _) = archive_problems(&Built {
        version: &version,
        repo,
        key: &key,
        latest: &latest,
        signature: &signature,
        archive: &bytes,
        scratch: &scratch.0,
        members: &members,
    });
    if !problems.is_empty() {
        return Err(Failure::new(format!(
            "{tag}'s archive would be refused by the publisher:\n- {}",
            problems.join("\n- ")
        )));
    }
    writeln!(
        out,
        "release: {tag}'s archive and latest.json are what the publisher takes"
    )?;
    Ok(0)
}

/// `cf-publish release publish …`: the release built in `--dir`, for the push of the version tag
/// `--tag` and no other run.
fn publish(options: &Options, env: &Environment, out: &mut dyn Write) -> Result<u8, Failure> {
    let repo = repo_of(options, env)?;
    let (Some(dir), Some(tag)) = (options.get("dir"), options.get("tag")) else {
        return Err(Failure::new("publish needs --dir and --tag"));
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
    let tally = Tally::default();
    let out = RefCell::new(out);
    let log = |line: &str| {
        tally.count(line);
        let _ = writeln!(out.borrow_mut(), "release: {line}");
    };
    let publication = Publication {
        dir: Path::new(dir),
        tag,
        repo,
        manifest: &manifest,
        key: &key,
    };
    let means = PublishMeans {
        gh: &ProcessGh,
        members: &members_of,
        log: &log,
    };
    if options.flag("dry-run") {
        return Err(Failure::new("publish has no dry run: its plan is the first thing it does, and it writes nothing where the plan refuses"));
    }
    let done = publish_release(&publication, &means)?;
    writeln!(
        out.borrow_mut(),
        "release: {}: the release was {}; {}",
        done.version,
        done.release,
        tally.said()
    )?;
    // A tag's publication proves and states only its own release: the archive it built downloads
    // from its release's address, asked for in each way; and the release, read again from the API
    // after that last public read, holds every file built. It claims only what that read saw. It
    // reads no feed and says nothing of one: moving a feed, and proving it, is the offer's work and
    // `feeds prove`'s.
    let public = public_of(options, env, repo, &manifest)?;
    let runner = Runner::new(&ProcessGh, Path::new(dir), &log);
    let api = Api::unrecorded(runner, repo);
    prove_published(Path::new(dir), &api, &public, &done.version)?;
    writeln!(
        out.borrow_mut(),
        "release: {} is proved: its archive downloads as the bytes built, asked for three ways, and the release held every file built (name, size and digest, and latest.json's bytes) as of the read made after that; no feed was read or moved",
        done.version
    )?;
    Ok(0)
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

/// The key signatures must verify under: the update key this binary was built with. A build with
/// the tests' kit (`test-support`, never the release's) takes the tests' own from
/// `CF_PUBLISH_TEST_KEY`, for the tests that run the workflow's steps as written.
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
        Some("feeds") => ("feeds", feeds(&args[1..], env, out)),
        Some("release") => ("release", release(&args[1..], env, out)),
        Some("sums") => ("sums", sums(&args[1..], out)),
        _ => (
            "cf-publish",
            Err(Failure::new(
                "usage: cf-publish feeds init|offer|freeze|prove, release publish|describe, or sums",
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
