//! What the release's tests run on: a checkout in a temporary tree with two
//! bare repositories for its remotes, `origin` and `upstream`, which `git`
//! really pushes to; and a GitHub that is a script. `gh` lists, shows and
//! starts runs the test sets up (`gh workflow run` starts a hand run of the
//! Release workflow, the trial, which publishes nothing and may end red at a
//! step the test names, or a run of the Feeds workflow, which offers a release
//! on the new feeds), and answers `gh api` for CI's runs of a commit, a run's
//! jobs and artifacts as the Actions API does, and for a file of the feeds
//! branch as the contents API does. A push of `main` or of a `release/` branch
//! to upstream starts CI, whose run keeps `publisher-plan.json` (what the
//! commit's publisher, `cf_publish::publish::Writes`, says it writes); a push
//! of a tag starts the Release run, which (when it ends green) hosts the release
//! itself (the files `gh release download` gives, signed by a key the checkout
//! pins) and moves no feed. `cargo run … cf-publish feeds prove` is the prover,
//! held to the feeds as the script holds them; `cargo update` writes the
//! lockfile's version as cargo does. Nothing here reaches GitHub, reads a public
//! address or moves a feed.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use cf_base::env::Env;
use cf_publish::rule::Offer;
use cf_publish::testing::signing::{sign, test_key};
use cf_publish::version::{named_release, Channel, Version};
use serde_json::json;

use sha2::{Digest, Sha256};

use crate::process::{self, Captured, Invocation};
use crate::release::system::System;
use crate::release::{Error, Pace, Release};

/// The id the tests' key says of itself, as a minisign public key's comment writes it.
pub const KEY_ID: &str = "CF7E57C0FFEE0001";
/// A key, signing nothing, for a checkout that pins the wrong one.
pub const OTHER_KEY: &str = include_str!("fixtures/other.pub");
/// The update archive of every stand-in release.
pub const ARCHIVE: &[u8] = include_bytes!("fixtures/archive.bin");
/// Where a release's files are downloaded from, as a latest.json names its archive.
pub const DOWNLOADS: &str = "https://github.com/ngvoicu/consensflow/releases/download";
/// The paths of the new feeds on the feeds branch, as the tests' manifest names them.
pub const ALPHA_FEED: &str = "alpha/latest.json";
pub const STABLE_FEED: &str = "stable/latest.json";
/// How cargo starts the publisher of the checkout's tree, and the words of its prover.
const PUBLISHER: [&str; 7] = [
    "run",
    "-q",
    "--locked",
    "-p",
    "cf-publish",
    "--bin",
    "cf-publish",
];
const PROVE: [&str; 4] = ["feeds", "prove", "--repo", "ngvoicu/consensflow"];

/// The files of a stand-in release by their names, as a published one holds them.
pub type Files = BTreeMap<String, Vec<u8>>;

/// The key the stand-in checkout pins in `tauri.conf.json`, as that file writes
/// it (the base64 of the key's two lines): cf-publish's tests' key, with which
/// every `.sig` a stand-in release carries is made, as Tauri's signer makes them.
pub fn signing_key() -> String {
    STANDARD.encode(format!(
        "untrusted comment: minisign public key: {KEY_ID}\n{}\n",
        test_key()
    ))
}

/// The `.sig` of the update archive of `version`, signed by the tests' key as
/// Tauri's signer leaves it (the base64 of the minisign signature's text, its
/// trusted comment naming the archive).
pub fn archive_sig(version: &str) -> String {
    sign(ARCHIVE, &archive_name(version))
}

/// `sums`'s signature for `version` under the tests' key, as the sign job leaves
/// it beside the list: its trusted comment names the release's SHA256SUMS.
pub fn signature_of(sums: &str, version: &str) -> Vec<u8> {
    let version = Version::parse(version).unwrap();
    sign(sums.as_bytes(), &cf_publish::sums::signed_name(&version)).into_bytes()
}

/// The files' SHA256SUMS and its signature under the tests' key, as the sign job
/// leaves them beside each other.
pub fn sign_sums(files: &mut Files, version: &str) {
    let sums = sums_of(files);
    files.insert("SHA256SUMS".to_owned(), sums.clone().into_bytes());
    files.insert("SHA256SUMS.sig".to_owned(), signature_of(&sums, version));
}

/// The name of the update archive of `version`'s release.
pub fn archive_name(version: &str) -> String {
    format!("ConsensFlow_{version}_aarch64.app.tar.gz")
}

/// Where the feed of `version` says to fetch its archive.
pub fn archive_url(version: &str) -> String {
    format!("{DOWNLOADS}/v{version}/{}", archive_name(version))
}

/// SHA-256 of `bytes`, as `sha256sum` writes it.
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The files `version`'s release publishes when nothing is wrong with it: the
/// update archive and its signature, the feed's entry, an installer or two, and
/// a SHA256SUMS over every one but itself, with the list's signature beside it.
pub fn good_release(version: &str) -> Files {
    let mut files = Files::new();
    let archive = archive_name(version);
    files.insert(archive.clone(), ARCHIVE.to_vec());
    files.insert(format!("{archive}.sig"), archive_sig(version).into_bytes());
    files.insert(
        format!("ConsensFlow_{version}_aarch64.dmg"),
        format!("the DMG of {version}\n").into_bytes(),
    );
    files.insert(
        format!("ConsensFlow_{version}_x64-setup.exe"),
        format!("the installer of {version}\n").into_bytes(),
    );
    files.insert("latest.json".to_owned(), latest(version).into_bytes());
    sign_sums(&mut files, version);
    files
}

/// A SHA256SUMS over `files`, as `sha256sum` writes it: neither itself nor its
/// signature is listed, the list being what the signature signs.
pub fn sums_of(files: &Files) -> String {
    files
        .iter()
        .filter(|(name, _)| *name != "SHA256SUMS" && *name != "SHA256SUMS.sig")
        .map(|(name, bytes)| format!("{}  {name}\n", sha256(bytes)))
        .collect()
}

/// Writes `text` to `path`, in folders made for it.
pub fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// What `git` says to `args` in `dir`, which must end well.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let ran = process::capture(
        &Invocation::new("git", dir).args(args.iter().copied()),
        &Env::from_process(),
    )
    .unwrap();
    assert_eq!(
        ran.code,
        0,
        "git {args:?} in {}: {}",
        dir.display(),
        ran.stderr
    );
    ran.stdout.trim().to_owned()
}

/// Whether `git` ends `args` with 0 in `dir`.
pub fn git_says_yes(dir: &Path, args: &[&str]) -> bool {
    process::capture(
        &Invocation::new("git", dir).args(args.iter().copied()),
        &Env::from_process(),
    )
    .unwrap()
    .code
        == 0
}

/// The version files of a checkout at `version`, as the repository writes them,
/// with two workspace crates and one from the registry in the lockfile.
pub fn version_files(version: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "package.json",
            format!("{{\n  \"name\": \"consensflow\",\n  \"version\": \"{version}\",\n  \"private\": true\n}}\n"),
        ),
        (
            "package-lock.json",
            format!(
                "{{\n  \"name\": \"consensflow\",\n  \"version\": \"{version}\",\n  \"lockfileVersion\": 3,\n  \
                 \"packages\": {{\n    \"\": {{\n      \"name\": \"consensflow\",\n      \"version\": \"{version}\"\n    }},\n    \
                 \"node_modules/semver\": {{\n      \"version\": \"7.6.0\"\n    }}\n  }}\n}}\n"
            ),
        ),
        (
            "Cargo.toml",
            format!("[workspace]\nmembers = [\"crates/cf\", \"tools/xtask\"]\n\n[workspace.package]\nversion = \"{version}\"\nedition = \"2024\"\n"),
        ),
        (
            "Cargo.lock",
            format!(
                "# This file is automatically @generated by Cargo.\nversion = 4\n\n[[package]]\nname = \"cf\"\n\
                 version = \"{version}\"\ndependencies = [\n \"serde\",\n]\n\n[[package]]\nname = \"serde\"\n\
                 version = \"1.0.228\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n\
                 [[package]]\nname = \"xtask\"\nversion = \"{version}\"\n"
            ),
        ),
        (
            "app/src-tauri/tauri.conf.json",
            conf(version, &signing_key()),
        ),
    ]
}

/// `tauri.conf.json` at `version`, pinning `key` for the updater.
pub fn conf(version: &str, key: &str) -> String {
    format!(
        "{{\n  \"productName\": \"ConsensFlow\",\n  \"version\": \"{version}\",\n  \
         \"bundle\": {{\n    \"macOS\": {{\n      \"minimumSystemVersion\": \"13.5\"\n    }}\n  }},\n  \
         \"plugins\": {{\n    \"updater\": {{\n      \"pubkey\": \"{key}\"\n    }}\n  }}\n}}\n"
    )
}

/// The manifest the release commands are tested with, whatever `app/feeds.json` configures today
/// (the shipping manifest's own bridges are asserted in `cf-publish`'s tests): Alpha's bridge is
/// 3.0.5-alpha.9 and Stable's 3.0.5, so the 3.0.6 releases these tests make come after both.
pub fn test_manifest() -> cf_publish::manifest::Manifest {
    cf_publish::manifest::Manifest::from_json(&test_feeds()).unwrap()
}

/// `app/feeds.json` of the tests' checkouts, in the shape the publisher reads.
pub fn test_feeds() -> serde_json::Value {
    json!({
        "branch": "feeds",
        "paths": { "alpha": ALPHA_FEED, "stable": STABLE_FEED },
        "bridge": {
            "alpha": { "version": "3.0.5-alpha.9" },
            "stable": { "version": "3.0.5", "signed_sums": false },
        },
        "old": {
            "update-alpha": { "channel": "alpha", "pin": "3.0.0-alpha.81" },
            "feed-alpha": { "channel": "alpha", "pin": "bridge" },
            "feed-stable": { "channel": "stable", "pin": "bridge" },
        },
        "never": ["update-stable"],
        "highest_minimum_without_check": { "macos": "13.5" },
    })
}

/// A checkout and its two remotes, in a temporary tree, and the notes of a release.
pub struct World {
    pub root: PathBuf,
    pub origin: PathBuf,
    pub upstream: PathBuf,
    pub notes: PathBuf,
    /// The tree everything is in, removed with the world.
    _temp: tempfile::TempDir,
}

impl World {
    /// A checkout on `main` at `version`, committed and pushed to both remotes.
    pub fn new(version: &str) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("checkout");
        let origin = temp.path().join("origin.git");
        let upstream = temp.path().join("upstream.git");
        fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        // The checkout's own settings, before any the machine has.
        for (key, value) in [
            ("user.name", "Release Test"),
            ("user.email", "release@example.com"),
            ("commit.gpgsign", "false"),
            ("tag.gpgsign", "false"),
            ("core.autocrlf", "false"),
        ] {
            git(&root, &["config", key, value]);
        }
        for remote in [&origin, &upstream] {
            fs::create_dir_all(remote).unwrap();
            git(remote, &["init", "-q", "--bare", "-b", "main"]);
        }
        let notes = temp.path().join("notes.txt");
        write(
            &notes,
            "The title of the release\n\nWhat changed, for the people updating.\n",
        );
        let world = Self {
            _temp: temp,
            root,
            origin,
            upstream,
            notes,
        };
        write(&world.root.join(".gitignore"), "app/src-tauri/target/\n");
        write(&world.root.join("README.md"), "ConsensFlow\n");
        write(
            &world.root.join("app/feeds.json"),
            &serde_json::to_string_pretty(&test_feeds()).unwrap(),
        );
        world.at_version(version, "the first commit");
        for remote in ["origin", "upstream"] {
            let path = if remote == "origin" {
                &world.origin
            } else {
                &world.upstream
            };
            git(
                &world.root,
                &["remote", "add", remote, &path.to_string_lossy()],
            );
        }
        world.push_main();
        world
    }

    /// Writes the version files at `version` and commits every change as `message`.
    pub fn at_version(&self, version: &str, message: &str) {
        for (path, text) in version_files(version) {
            write(&self.root.join(path), &text);
        }
        self.commit(message);
    }

    /// Commits every change of the checkout as `message`.
    pub fn commit(&self, message: &str) {
        git(&self.root, &["add", "-A"]);
        git(&self.root, &["commit", "-q", "-m", message]);
    }

    /// Makes the checkout pin `key` for the updater, and commits it.
    pub fn pin(&self, version: &str, key: &str) {
        write(
            &self.root.join("app/src-tauri/tauri.conf.json"),
            &conf(version, key),
        );
        self.commit("pin another key");
    }

    /// The build declares `minimum` as the macOS it needs, in a commit pushed to both remotes.
    pub fn declare(&self, minimum: &str) {
        let path = self.root.join("app/src-tauri/tauri.conf.json");
        let text = fs::read_to_string(&path)
            .unwrap()
            .replace("\"13.5\"", &format!("\"{minimum}\""));
        write(&path, &text);
        self.commit("raise the minimum");
        self.push_main();
    }

    pub fn push_main(&self) {
        for remote in ["origin", "upstream"] {
            git(&self.root, &["push", "-q", remote, "main"]);
        }
    }

    /// The commit `reference` names in the checkout.
    pub fn commit_of(&self, reference: &str) -> String {
        git(
            &self.root,
            &["rev-parse", &format!("{reference}^{{commit}}")],
        )
    }

    pub fn head(&self) -> String {
        self.commit_of("HEAD")
    }

    /// `version` released: its tag on HEAD, pushed to both remotes.
    pub fn released(&self, version: &str) {
        let tag = format!("v{version}");
        git(&self.root, &["tag", "-a", &tag, "-m", version]);
        for remote in ["origin", "upstream"] {
            git(&self.root, &["push", "-q", remote, &tag]);
        }
    }

    /// The commit the tag `tag` names in the bare repository `remote`, if it has it.
    pub fn tagged(remote: &Path, tag: &str) -> Option<String> {
        let reference = format!("refs/tags/{tag}^{{commit}}");
        git_says_yes(remote, &["rev-parse", "-q", "--verify", &reference])
            .then(|| git(remote, &["rev-parse", &reference]))
    }

    /// The release command `run` on `system`, with no waits: what it answered
    /// and what it said on the way.
    pub fn run<T>(
        &self,
        system: &mut Fake,
        run: impl FnOnce(&mut Release) -> Result<T, Error>,
    ) -> (Result<T, Error>, String) {
        let mut said = Vec::new();
        let mut release = Release {
            root: self.root.clone(),
            system,
            said: &mut said,
            pace: Pace {
                appear: Duration::ZERO,
                appear_attempts: 5,
                poll: Duration::ZERO,
            },
            manifest: test_manifest(),
        };
        let outcome = run(&mut release);
        (outcome, String::from_utf8(said).unwrap())
    }
}

/// A run of a workflow, as GitHub keeps it.
#[derive(Debug, Clone)]
pub struct FakeRun {
    pub id: u64,
    pub workflow: String,
    pub commit: String,
    pub event: String,
    pub conclusion: String,
    pub jobs: Vec<(String, String)>,
    /// The steps a job of it has that matter to what is said: the job, the
    /// step, how it ended. A job with none lists none, as one cancelled whole does.
    pub steps: Vec<(String, String, String)>,
    /// The looks at it before it has ended.
    pub running_for: u32,
    /// The lists of runs it is not yet in.
    pub unlisted_for: u32,
}

/// What happens once GitHub has started the run a hand run asked for.
pub type AfterDispatch = Box<dyn FnOnce(&mut Fake)>;

/// The machine a release test runs on: real `git`, and the rest a script.
pub struct Fake {
    upstream: PathBuf,
    pub runs: Vec<FakeRun>,
    /// What each new feed holds on the feeds branch, by its path.
    pub feeds: BTreeMap<String, String>,
    /// The releases published, by tag: their files, as `gh release download` gives them.
    pub releases: BTreeMap<String, Files>,
    /// What is done to the files a release run publishes, by its version, once they
    /// are made: a byte changed after SHA256SUMS was written, say.
    pub published_with: Option<fn(&str, &mut Files)>,
    /// Whether a green Release run puts the release's files up; not, and `gh release
    /// download` finds none.
    pub publishes_files: bool,
    /// Whether a green run of the Feeds workflow offers its release: moves the new feeds the
    /// release serves forward to it, as main's publisher does.
    pub offers: bool,
    /// Whether the runs of CI keep `publisher-plan.json`, as CI does from the update feeds'
    /// publication on, and what is done to the plan the publisher describes.
    pub keeps_plans: bool,
    pub plan_with: Option<fn(&mut serde_json::Value)>,
    /// What the prover says is wrong, beside what it finds of the feeds; none, and it holds
    /// where the feeds do.
    pub prove_fails: Option<&'static str>,
    /// The list `--held` named, as the prover read it.
    pub held: std::cell::RefCell<Option<String>>,
    /// How each run of a workflow by an event ends; `success` where none is named.
    pub conclusions: BTreeMap<(&'static str, &'static str), &'static str>,
    /// The job and the step that fail a run of a workflow by an event that does
    /// not end `success`, which the other job of a Release run then does not share.
    pub failed_steps: BTreeMap<(&'static str, &'static str), (&'static str, &'static str)>,
    /// The jobs of a CI run.
    pub ci_jobs: Vec<(&'static str, &'static str)>,
    /// Jobs API requests that fail with a server error before it answers.
    pub ci_jobs_failures: usize,
    /// The looks at a new run before it ends, and the lists it is not yet in.
    pub running_for: u32,
    pub unlisted_for: u32,
    /// What `cargo update` writes beyond the version: text added to the
    /// lockfile, and a file of its own.
    pub cargo_adds_to_the_lockfile: Option<&'static str>,
    pub cargo_writes: Option<(&'static str, &'static str)>,
    /// The remote that refuses pushes, as one whose hook declines them, and
    /// the start of the references it refuses (`""` for all).
    pub refuses_pushes: Option<&'static str>,
    pub refused_refs: &'static str,
    /// Whether a fetch of a tag by name fails, as one does when the network does.
    pub tag_fetch_fails: bool,
    /// Whether a tag pushed to upstream starts its Release run.
    pub tags_start_runs: bool,
    /// Whether a hand run `gh workflow run` asks for starts, and whether
    /// `gh` refuses to ask for it (a token that may not dispatch).
    pub hand_runs_start: bool,
    pub dispatch_fails: bool,
    /// What happens once CI's run of the commit has been watched: main moves on, say.
    pub after_ci: Option<Box<dyn FnOnce()>>,
    /// What happens when a hand run is asked for, before GitHub takes `--ref`'s head
    /// (main moves on, say), and once its run is started (someone else's hand run
    /// of another commit follows it, say).
    pub before_dispatch: Option<Box<dyn FnOnce()>>,
    pub after_dispatch: Option<AfterDispatch>,
    /// The runs, by id, that `gh run view` cannot answer for (a 502, say).
    pub view_fails: Vec<u64>,
    /// Whether `gh run list` takes no notice of `--commit`, as it would if GitHub's
    /// filter did not hold.
    pub ignores_commit_filter: bool,
    /// Whether a `release/` branch pushed to upstream starts CI on it, and
    /// whether someone runs CI on it by hand as well, beside the push's run.
    pub branches_start_ci: bool,
    pub branch_ci_by_hand: bool,
    /// Whether every `gh` fails, as it does when it is not logged in, and the part of a path
    /// every `gh api` of which fails so.
    pub gh_fails: bool,
    pub api_fails_for: Option<&'static str>,
    /// Whether `gh run list` fails so, every other `gh` answering.
    pub run_list_fails: bool,
    /// Every program run, in order.
    pub ran: Vec<Invocation>,
    pub pauses: u32,
}

impl Fake {
    /// GitHub as `world`'s upstream has it, with new feeds that name
    /// `alpha_feed` and `stable_feed`.
    pub fn new(world: &World, alpha_feed: &str, stable_feed: &str) -> Self {
        let feeds = [(ALPHA_FEED, alpha_feed), (STABLE_FEED, stable_feed)]
            .into_iter()
            .map(|(path, version)| (path.to_owned(), latest(version)))
            .collect();
        Self {
            upstream: world.upstream.clone(),
            runs: Vec::new(),
            feeds,
            releases: BTreeMap::new(),
            published_with: None,
            publishes_files: true,
            offers: true,
            keeps_plans: true,
            plan_with: None,
            prove_fails: None,
            held: Default::default(),
            conclusions: BTreeMap::new(),
            failed_steps: BTreeMap::new(),
            ci_jobs: vec![
                ("gate (macos-latest)", "success"),
                ("gate (windows-latest)", "success"),
            ],
            ci_jobs_failures: 0,
            running_for: 1,
            unlisted_for: 0,
            cargo_adds_to_the_lockfile: None,
            cargo_writes: None,
            refuses_pushes: None,
            refused_refs: "",
            tag_fetch_fails: false,
            tags_start_runs: true,
            hand_runs_start: true,
            dispatch_fails: false,
            after_ci: None,
            before_dispatch: None,
            after_dispatch: None,
            view_fails: Vec::new(),
            ignores_commit_filter: false,
            branches_start_ci: true,
            branch_ci_by_hand: false,
            gh_fails: false,
            api_fails_for: None,
            run_list_fails: false,
            ran: Vec::new(),
            pauses: 0,
        }
    }

    /// The same, with CI's push run on `commit` there already and green.
    pub fn with_ci_on(world: &World, commit: &str, alpha_feed: &str, stable_feed: &str) -> Self {
        let mut fake = Self::new(world, alpha_feed, stable_feed);
        fake.start("ci.yml", commit, "push");
        fake
    }

    /// The lines of what was run, as a person reads each.
    pub fn lines(&self) -> Vec<String> {
        self.ran.iter().map(Invocation::display).collect()
    }

    /// Where in what was run the first line that starts with `start` is.
    pub fn when(&self, start: &str) -> Option<usize> {
        self.lines().iter().position(|line| line.starts_with(start))
    }

    /// Where in what was run the last line that starts with `start` is.
    pub fn last(&self, start: &str) -> Option<usize> {
        self.lines()
            .iter()
            .rposition(|line| line.starts_with(start))
    }

    /// The runs of `workflow` by `event`.
    pub fn runs_of(&self, workflow: &str, event: &str) -> Vec<&FakeRun> {
        self.runs
            .iter()
            .filter(|run| run.workflow == workflow && run.event == event)
            .collect()
    }

    /// What the new feed at `path` names, by its version.
    pub fn serves(&self, path: &str) -> Option<String> {
        named_release(self.feeds.get(path)?.as_bytes()).map(|version| version.as_str().to_owned())
    }

    /// A run of `workflow` on `commit` by `event`, as GitHub starts one: its id.
    pub fn start(&mut self, workflow: &str, commit: &str, event: &str) -> u64 {
        let key = self
            .conclusions
            .keys()
            .find(|(named, by)| *named == workflow && *by == event)
            .copied();
        let conclusion = key
            .and_then(|key| self.conclusions.get(&key).copied())
            .unwrap_or("success");
        // The job a named step fails is the only one that does; with none named, every job shares the run's end.
        let failed = key
            .and_then(|key| self.failed_steps.get(&key).copied())
            .filter(|_| conclusion != "success");
        let jobs = if workflow == "ci.yml" {
            self.ci_jobs
                .iter()
                .map(|(job, ended)| ((*job).to_owned(), (*ended).to_owned()))
                .collect()
        } else {
            let names: &[&str] = if workflow == "feeds.yml" {
                &["gate", "publisher", "run"]
            } else {
                &["mac", "windows / build"]
            };
            names
                .iter()
                .map(|job| {
                    let ended = match failed {
                        Some((named, _)) if named != *job => "success",
                        _ => conclusion,
                    };
                    ((*job).to_owned(), ended.to_owned())
                })
                .collect()
        };
        // The step that failed, with the one before it that passed and the one after it that did not run.
        let steps = failed
            .map(|(job, step)| {
                [
                    ("Build the release tool", "success"),
                    (step, conclusion),
                    ("Sign the update bundle", "skipped"),
                ]
                .into_iter()
                .map(|(name, ended)| (job.to_owned(), name.to_owned(), ended.to_owned()))
                .collect()
            })
            .unwrap_or_default();
        let id = 1000 + self.runs.len() as u64;
        self.runs.push(FakeRun {
            id,
            workflow: workflow.to_owned(),
            commit: commit.to_owned(),
            event: event.to_owned(),
            conclusion: conclusion.to_owned(),
            jobs,
            steps,
            running_for: self.running_for,
            unlisted_for: self.unlisted_for,
        });
        id
    }

    /// What upstream's `reference` names.
    fn upstream_commit(&self, reference: &str) -> String {
        git(
            &self.upstream,
            &["rev-parse", &format!("{reference}^{{commit}}")],
        )
    }

    /// What GitHub does when upstream is pushed `refspec`.
    fn pushed(&mut self, refspec: &str) {
        let target = refspec.rsplit(':').next().unwrap_or(refspec);
        if let Some(version) = target.strip_prefix('v') {
            if !self.tags_start_runs {
                return;
            }
            let commit = self.upstream_commit(target);
            let id = self.start("release.yml", &commit, "push");
            let green = self
                .runs
                .iter()
                .any(|run| run.id == id && run.conclusion == "success");
            // The tag's publisher makes the versioned release, and moves no feed.
            if green && self.publishes_files {
                let mut files = good_release(version);
                if let Some(then) = self.published_with {
                    then(version, &mut files);
                }
                self.releases.insert(target.to_owned(), files);
            }
        } else if target == "main" || target == "refs/heads/main" {
            let commit = self.upstream_commit("main");
            self.start("ci.yml", &commit, "push");
        } else if let Some(branch) = target
            .strip_prefix("refs/heads/")
            .or(Some(target))
            .filter(|branch| branch.starts_with("release/"))
        {
            let commit = self.upstream_commit(&format!("refs/heads/{branch}"));
            if self.branches_start_ci {
                self.start("ci.yml", &commit, "push");
            }
            if self.branch_ci_by_hand {
                self.start("ci.yml", &commit, "workflow_dispatch");
            }
        }
    }

    /// What main's publisher does in the green Feeds run `run`, asked to offer `tag`: each new
    /// feed the release serves, by the manifest's rule, that names an earlier release (or none)
    /// moves to it; a feed that names it or a later one is left.
    fn offered(&mut self, run: u64, tag: &str) {
        let green = self
            .runs
            .iter()
            .any(|listed| listed.id == run && listed.conclusion == "success");
        if !green || !self.offers {
            return;
        }
        let version = tag.strip_prefix('v').unwrap();
        let ours = Version::parse(version).unwrap();
        let manifest = test_manifest();
        for channel in Offer::of(&ours, &manifest).served() {
            let path = manifest.path(channel).to_owned();
            let named = self
                .feeds
                .get(&path)
                .and_then(|body| named_release(body.as_bytes()));
            if named.is_none_or(|named| named < ours) {
                self.feeds.insert(path, latest(version));
            }
        }
    }

    fn gh(&mut self, args: &[String]) -> Captured {
        let api_fails = args.first().is_some_and(|word| word == "api")
            && self
                .api_fails_for
                .is_some_and(|part| args.iter().any(|arg| arg.contains(part)));
        let list_fails =
            self.run_list_fails && args.starts_with(&["run".to_owned(), "list".to_owned()]);
        if self.gh_fails || api_fails || list_fails {
            return Captured {
                code: 4,
                stdout: String::new(),
                stderr: "To get started with GitHub CLI, please run:  gh auth login".to_owned(),
            };
        }
        let flag = |name: &str| {
            args.iter()
                .position(|arg| arg == name)
                .and_then(|at| args.get(at + 1))
                .cloned()
        };
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["api", path] if path.contains("/jobs") && self.ci_jobs_failures > 0 => {
                self.ci_jobs_failures -= 1;
                Captured {
                    code: 1,
                    stdout: String::new(),
                    stderr: "HTTP 502: Bad Gateway".to_owned(),
                }
            }
            ["api", path] => {
                let route = path
                    .strip_prefix("repos/ngvoicu/consensflow/")
                    .unwrap_or_else(|| panic!("the API is asked another repository: {path}"));
                match route.strip_prefix("contents/") {
                    Some(file) => self.contents(file),
                    None => said(&self.actions(path)),
                }
            }
            ["release", "download", tag, ..] => {
                let Some(files) = self.releases.get(*tag) else {
                    return Captured {
                        code: 1,
                        stdout: String::new(),
                        stderr: "release not found".to_owned(),
                    };
                };
                let dir =
                    PathBuf::from(flag("--dir").expect("a release is downloaded into a folder"));
                for (name, bytes) in files {
                    fs::write(dir.join(name), bytes).unwrap();
                }
                said("")
            }
            ["run", "download", id, ..] => {
                let id: u64 = id.parse().unwrap();
                assert_eq!(
                    flag("--name").as_deref(),
                    Some("publisher-plan.json"),
                    "the one artifact asked for is the publisher's plan"
                );
                let dir =
                    PathBuf::from(flag("--dir").expect("an artifact is downloaded into a folder"));
                self.plan_download(id, &dir)
            }
            ["workflow", "run", workflow, ..] => {
                assert!(
                    matches!(*workflow, "release.yml" | "feeds.yml"),
                    "only the Release workflow's trial and the Feeds workflow's offer are run by hand: {args:?}"
                );
                let tag = words.iter().find_map(|word| word.strip_prefix("tag="));
                if *workflow == "feeds.yml" {
                    assert!(
                        words.contains(&"operation=offer")
                            && words.contains(&"dry_run=false")
                            && tag.is_some(),
                        "a release command starts an offer of a tag, and never a freeze: {args:?}"
                    );
                }
                if self.dispatch_fails {
                    return Captured {
                        code: 1,
                        stdout: String::new(),
                        stderr: "HTTP 403: Resource not accessible by personal access token"
                            .to_owned(),
                    };
                }
                if let Some(then) = self.before_dispatch.take() {
                    then();
                }
                if self.hand_runs_start {
                    let commit =
                        self.upstream_commit(&flag("--ref").expect("a hand run is on a branch"));
                    let id = self.start(workflow, &commit, "workflow_dispatch");
                    if *workflow == "feeds.yml" {
                        self.offered(id, tag.unwrap_or_default());
                    }
                }
                if let Some(then) = self.after_dispatch.take() {
                    then(self);
                }
                said("")
            }
            ["run", "list", ..] => {
                let workflow = flag("--workflow").unwrap();
                let (commit, event) = (flag("--commit"), flag("--event"));
                let by_commit = !self.ignores_commit_filter;
                let mut newest: Option<(u64, String)> = None;
                for run in &mut self.runs {
                    let fits = run.workflow == workflow
                        && commit
                            .as_ref()
                            .is_none_or(|commit| !by_commit || run.commit == *commit)
                        && event.as_ref().is_none_or(|event| run.event == *event);
                    if !fits {
                        continue;
                    }
                    if run.unlisted_for > 0 {
                        run.unlisted_for -= 1;
                        continue;
                    }
                    if newest.as_ref().is_none_or(|(id, _)| run.id > *id) {
                        newest = Some((run.id, run.commit.clone()));
                    }
                }
                let listed: Vec<_> = newest
                    .map(|(id, commit)| json!({ "databaseId": id, "headSha": commit }))
                    .into_iter()
                    .collect();
                said(&json!(listed).to_string())
            }
            ["run", "view", id, ..] => {
                let id: u64 = id.parse().unwrap();
                if self.view_fails.contains(&id) {
                    return Captured {
                        code: 1,
                        stdout: String::new(),
                        stderr: "HTTP 502: Bad Gateway".to_owned(),
                    };
                }
                let run = self.runs.iter_mut().find(|run| run.id == id).unwrap();
                let (status, conclusion) = if run.running_for > 0 {
                    run.running_for -= 1;
                    ("in_progress", "")
                } else {
                    ("completed", run.conclusion.as_str())
                };
                let jobs: Vec<_> = run
                    .jobs
                    .iter()
                    .map(|(name, ended)| {
                        let steps: Vec<_> = run
                            .steps
                            .iter()
                            .filter(|(job, ..)| job == name)
                            .map(|(_, step, ended)| json!({ "name": step, "conclusion": ended }))
                            .collect();
                        json!({ "name": name, "conclusion": ended, "steps": steps })
                    })
                    .collect();
                said(
                    &json!({
                        "status": status, "conclusion": conclusion,
                        "headSha": run.commit, "jobs": jobs,
                    })
                    .to_string(),
                )
            }
            _ => panic!("gh was asked what GitHub's script does not answer: {args:?}"),
        }
    }

    /// What the contents API answers for `file` (`<path>?ref=<branch>`): the new feed at that
    /// path of the feeds branch, its bytes in base64 wrapped in lines as GitHub wraps them; 404
    /// where the branch holds none.
    fn contents(&self, file: &str) -> Captured {
        let (path, query) = file.split_once('?').unwrap_or((file, ""));
        assert_eq!(query, "ref=feeds", "a feed is read from the feeds branch");
        let Some(body) = self.feeds.get(path) else {
            return Captured {
                code: 1,
                stdout: String::new(),
                stderr: "gh: Not Found (HTTP 404)".to_owned(),
            };
        };
        let encoded = STANDARD.encode(body);
        let wrapped: Vec<String> = encoded
            .as_bytes()
            .chunks(60)
            .map(|line| String::from_utf8(line.to_vec()).unwrap())
            .collect();
        said(
            &json!({
                "type": "file", "encoding": "base64", "path": path,
                "content": wrapped.join("\n") + "\n",
            })
            .to_string(),
        )
    }

    /// What the Actions API answers `path`: CI's runs of a commit, newest
    /// first, each run looked at once more; a run's jobs; or a run's artifacts.
    fn actions(&mut self, path: &str) -> String {
        let (route, query) = path.split_once('?').unwrap_or((path, ""));
        let word = |name: &str| {
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix(&format!("{name}=")))
                .map(str::to_owned)
        };
        let page: usize = word("page").and_then(|page| page.parse().ok()).unwrap_or(1);
        let prefix = "repos/ngvoicu/consensflow/actions/";
        let route = route.strip_prefix(prefix).unwrap_or_else(|| {
            panic!("the API is asked what GitHub's script does not answer: {path}")
        });
        if let Some(workflow) = route
            .strip_prefix("workflows/")
            .and_then(|rest| rest.strip_suffix("/runs"))
        {
            let commit = word("head_sha").expect("CI's runs are asked by the commit");
            let mut listed = Vec::new();
            for run in self.runs.iter_mut().rev() {
                if run.workflow != workflow || run.commit != commit || page > 1 {
                    continue;
                }
                if run.unlisted_for > 0 {
                    run.unlisted_for -= 1;
                    continue;
                }
                let (status, conclusion) = if run.running_for > 0 {
                    run.running_for -= 1;
                    ("in_progress", serde_json::Value::Null)
                } else {
                    ("completed", json!(run.conclusion))
                };
                listed.push(json!({
                    "id": run.id, "head_sha": run.commit, "event": run.event,
                    "head_repository": { "full_name": "ngvoicu/consensflow" },
                    "status": status, "conclusion": conclusion,
                }));
            }
            return json!({ "total_count": listed.len(), "workflow_runs": listed }).to_string();
        }
        if let Some(id) = route
            .strip_prefix("runs/")
            .and_then(|rest| rest.strip_suffix("/artifacts"))
        {
            let id: u64 = id.parse().unwrap();
            let run = self.runs.iter().find(|run| run.id == id).unwrap();
            let artifacts: Vec<_> = (self.keeps_plans && run.workflow == "ci.yml")
                .then(
                    || json!({ "id": 5000 + id, "name": "publisher-plan.json", "expired": false }),
                )
                .into_iter()
                .collect();
            return json!({ "total_count": artifacts.len(), "artifacts": artifacts }).to_string();
        }
        let id: u64 = route
            .strip_prefix("runs/")
            .and_then(|rest| rest.strip_suffix("/jobs"))
            .and_then(|id| id.parse().ok())
            .unwrap_or_else(|| {
                panic!("the API is asked what GitHub's script does not answer: {path}")
            });
        let run = self.runs.iter().find(|run| run.id == id).unwrap();
        let jobs: Vec<_> = run
            .jobs
            .iter()
            .filter(|_| page == 1)
            .map(|(name, ended)| json!({ "name": name, "conclusion": ended }))
            .collect();
        let answer = json!({ "total_count": jobs.len(), "jobs": jobs }).to_string();
        // The jobs are the last thing the verdict on CI asks.
        if let Some(then) = self.after_ci.take() {
            then();
        }
        answer
    }

    /// `gh run download <run> --name publisher-plan.json --dir <dir>`: the plan CI's run kept,
    /// what the publisher at the run's commit describes for the version its sources say
    /// (`cf-publish release describe`), written into `dir`.
    fn plan_download(&self, id: u64, dir: &Path) -> Captured {
        let run = self.runs.iter().find(|run| run.id == id).unwrap();
        if !self.keeps_plans || run.workflow != "ci.yml" {
            return Captured {
                code: 1,
                stdout: String::new(),
                stderr: "no artifact matches any of the names or patterns provided".to_owned(),
            };
        }
        let package = git(
            &self.upstream,
            &["show", &format!("{}:package.json", run.commit)],
        );
        let document: serde_json::Value = serde_json::from_str(&package).unwrap();
        let version = Version::parse(document["version"].as_str().unwrap()).unwrap();
        let mut plan = cf_publish::publish::Writes::of(&version).describe();
        if let Some(then) = self.plan_with {
            then(&mut plan);
        }
        fs::write(
            dir.join("publisher-plan.json"),
            serde_json::to_string_pretty(&plan).unwrap(),
        )
        .unwrap();
        said("")
    }

    /// `cf-publish feeds prove [--tag v<version>]`, as the prover answers of the feeds the
    /// script holds: both new feeds are there, and each the release is offered on names it or
    /// a later release. Its calls are logged as the publisher logs them.
    fn prove(&self, words: &[String]) -> Captured {
        assert_eq!(
            words
                .iter()
                .take(PROVE.len())
                .map(String::as_str)
                .collect::<Vec<_>>(),
            PROVE,
            "the release commands run the publisher's prover, and nothing else of it: {words:?}"
        );
        let rest: Vec<&str> = words[PROVE.len()..].iter().map(String::as_str).collect();
        let tag = match rest.as_slice() {
            [] => None,
            ["--tag", tag] => Some(*tag),
            ["--tag", tag, "--held", list] => {
                let list = fs::read_to_string(list).expect("the list `--held` names is there");
                *self.held.borrow_mut() = Some(list);
                Some(*tag)
            }
            _ => panic!("the prover is asked what it does not take: {words:?}"),
        };
        let manifest = test_manifest();
        let mut problems: Vec<String> = self
            .prove_fails
            .iter()
            .map(|why| (*why).to_owned())
            .collect();
        for channel in Channel::ALL {
            let path = manifest.path(channel);
            if !self.feeds.contains_key(path) {
                problems.push(format!("the branch feeds holds no {path}"));
            }
        }
        if let Some(tag) = tag {
            let ours = Version::parse(tag.strip_prefix('v').unwrap()).unwrap();
            for channel in Offer::of(&ours, &manifest).served() {
                let path = manifest.path(channel);
                let named = self
                    .feeds
                    .get(path)
                    .and_then(|body| named_release(body.as_bytes()));
                match named {
                    Some(named) if named >= ours => {}
                    Some(named) => problems.push(format!(
                        "{path} names {named}, which is earlier than {ours}: it is not offered yet"
                    )),
                    None => {}
                }
            }
        }
        let calls = "feeds: gh api repos/ngvoicu/consensflow/git/ref/heads/feeds\n";
        if problems.is_empty() {
            return said(&format!(
                "{calls}feeds: every public address serves what the API holds (10 reads)\nfeeds: wrote nothing\n"
            ));
        }
        Captured {
            code: 1,
            stdout: calls.to_owned(),
            stderr: format!(
                "feeds: the feeds do not hold:\n- {}\n",
                problems.join("\n- ")
            ),
        }
    }

    /// `cargo update --workspace --offline` in `tree`: the workspace's crates in
    /// the lockfile take the version the manifest says, as cargo writes it.
    fn cargo(&self, tree: &Path) -> Captured {
        let manifest = fs::read_to_string(tree.join("Cargo.toml")).unwrap();
        let version = manifest
            .lines()
            .find_map(|line| line.strip_prefix("version = "))
            .unwrap()
            .to_owned();
        let lockfile = tree.join("Cargo.lock");
        let mut lines: Vec<String> = fs::read_to_string(&lockfile)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect();
        for at in 1..lines.len() {
            let member = lines[at - 1] == "name = \"cf\"" || lines[at - 1] == "name = \"xtask\"";
            if member && lines[at].starts_with("version = ") {
                lines[at] = format!("version = {version}");
            }
        }
        let mut text = lines.join("\n") + "\n";
        if let Some(more) = self.cargo_adds_to_the_lockfile {
            text += more;
        }
        fs::write(&lockfile, text).unwrap();
        if let Some((path, text)) = self.cargo_writes {
            write(&tree.join(path), text);
        }
        said("")
    }
}

/// What a program that wrote `stdout` and ended well left.
fn said(stdout: &str) -> Captured {
    Captured {
        code: 0,
        stdout: stdout.to_owned(),
        stderr: String::new(),
    }
}

/// A release's latest.json, naming `version`.
pub fn latest(version: &str) -> String {
    json!({
        "version": version,
        "notes": "notes",
        "platforms": {
            "darwin-aarch64": {
                "signature": archive_sig(version).trim().to_owned(),
                "url": archive_url(version),
            }
        },
    })
    .to_string()
}

impl System for Fake {
    fn capture(&mut self, invocation: &Invocation) -> Result<Captured, Error> {
        self.ran.push(invocation.clone());
        let args: Vec<String> = invocation
            .args
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        match invocation.program.to_string_lossy().as_ref() {
            "git" => {
                // `push -q <remote> <refspec>`
                let pushing_to = (args.first().is_some_and(|word| word == "push"))
                    .then(|| args.get(2).cloned())
                    .flatten();
                let refused = args
                    .get(3)
                    .is_some_and(|refspec| refspec.starts_with(self.refused_refs));
                if pushing_to.is_some() && pushing_to.as_deref() == self.refuses_pushes && refused {
                    return Ok(Captured {
                        code: 1,
                        stdout: String::new(),
                        stderr: "! [remote rejected] (pre-receive hook declined)".to_owned(),
                    });
                }
                let fetching_a_tag = args.first().is_some_and(|word| word == "fetch")
                    && args.iter().any(|arg| arg.starts_with("+refs/tags/"));
                if fetching_a_tag && self.tag_fetch_fails {
                    return Ok(Captured {
                        code: 128,
                        stdout: String::new(),
                        stderr: "fatal: unable to access the remote: Could not resolve host"
                            .to_owned(),
                    });
                }
                let ran = process::capture(invocation, &Env::from_process())?;
                if ran.code == 0 && pushing_to.as_deref() == Some("upstream") {
                    self.pushed(&args[3]);
                }
                Ok(ran)
            }
            "gh" => Ok(self.gh(&args)),
            "cargo" if args.first().is_some_and(|word| word == "run") => {
                let at = args
                    .iter()
                    .position(|arg| arg == "--")
                    .expect("cargo run hands the publisher its words after --");
                assert_eq!(
                    args[..at].to_vec(),
                    PUBLISHER,
                    "the publisher is cargo's build of the checkout's tree"
                );
                Ok(self.prove(&args[at + 1..]))
            }
            "cargo" => {
                assert_eq!(args, ["update", "--workspace", "--offline"]);
                Ok(self.cargo(&invocation.cwd))
            }
            program => panic!(
                "a release does not run {program}: no public address is read but by the prover"
            ),
        }
    }

    fn pause(&mut self, _duration: Duration) {
        self.pauses += 1;
    }
}
