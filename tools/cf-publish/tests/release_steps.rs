//! The steps that run the publisher under the repository's write token, run as written by bash with
//! a `gh` that is GitHub as the simulator has it: the release workflow's publish job
//! (.github/workflows/release.yml), which publishes the versioned release and writes no feed; the
//! Feeds workflow's jobs (.github/workflows/feeds.yml), which refuse every ref but main and run
//! one operation on the feeds; and CI's step that keeps what this commit's publisher would write
//! (.github/workflows/ci.yml). A hand run of the release workflow shows none of the publish job's
//! steps (it publishes nothing), and a Feeds run is the release's own day: a slip in one is found
//! here. The jobs run on Linux and macOS: so do these.
#![cfg(unix)]
// A failure in a test is the test's answer, in its helpers too.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use cf_publish::digest::sha256_hex;
use cf_publish::testing::bridges::{today, World, BRANCH};
use cf_publish::testing::workflow::release::HASH;
use cf_publish::testing::workflow::{bash, expand, job, read, step};
use cf_publish::testing::{
    gh_dir, manifest_json, signing::test_key, Ran, TempDir, ALPHA_BEFORE, GUARD, STABLE_BEFORE,
    STABLE_GUARD,
};
use cf_publish::version::Channel;

/// The publish job's step that publishes the versioned release.
const PUBLISH: &str = "Publish the versioned release";

/// The Feeds gate's step that refuses every ref but main.
const ON_MAIN: &str = "The run is on main";

/// The feeds job's step that runs the operation.
const OPERATION: &str = "The operation on the feeds";

/// CI's step that keeps what this commit's publisher would write.
const DESCRIBE: &str = "What this commit's publisher would write for a tag of its version";

/// What a runner of either workflow is made of: GitHub as it is today, a `gh` that asks it, and
/// `$RUNNER_TEMP` with the publisher downloaded into it.
struct Runner {
    world: World,
    /// What the publisher hashes to, as the job that built it reported.
    sha256: String,
    // The temporary folders go last.
    gh: TempDir,
    runner_temp: TempDir,
    /// The temporary folder the commands make their scratch in.
    tmp: TempDir,
}

impl Runner {
    fn new() -> Self {
        let world = today();
        let runner_temp = TempDir::new("runner");
        let folder = runner_temp.path().join("publisher");
        fs::create_dir(&folder).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_cf-publish"), folder.join("cf-publish")).unwrap();
        let sha256 = sha256_hex(&fs::read(folder.join("cf-publish")).unwrap());
        Self {
            world,
            gh: gh_dir(Path::new(env!("CARGO_BIN_EXE_fake-gh"))),
            runner_temp,
            tmp: TempDir::new("tmp"),
            sha256,
        }
    }

    fn publisher(&self) -> PathBuf {
        self.runner_temp.path().join("publisher").join("cf-publish")
    }

    fn runner_temp(&self) -> String {
        self.runner_temp.path().to_string_lossy().into_owned()
    }

    /// Runs the step `name` of the job `job` of `file` in `cwd`, with the environment the step
    /// gives itself (its `${{ … }}` read from `known`) and what an Actions runner gives every step
    /// (`runner`), then `env`, replacing; `without` names what it is run without. `edit` is applied
    /// to the script.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        (file, job_name, name): (&str, &str, &str),
        cwd: &Path,
        known: &[(&str, &str)],
        runner: &[(&str, &str)],
        env: &[(&str, &str)],
        without: &[&str],
        edit: &dyn Fn(String) -> String,
    ) -> Ran {
        let text = job(&read(file), job_name);
        let step = step(&text, name);
        let runner_temp = self.runner_temp();
        let tmp = self.tmp.path().to_string_lossy().into_owned();
        let manifest = manifest_json(GUARD, STABLE_GUARD);
        let mut known: Vec<(&str, &str)> = known.to_vec();
        known.extend([
            ("github.token", "a-token"),
            ("github.repository", self.world.github.repo()),
            ("runner.temp", runner_temp.as_str()),
            ("needs.publisher.outputs.sha256", self.sha256.as_str()),
        ]);
        let mut vars: BTreeMap<String, String> = [
            ("RUNNER_TEMP", runner_temp.as_str()),
            ("GITHUB_REPOSITORY", self.world.github.repo()),
            ("GH_SIM", self.world.github.base()),
            ("HOME", runner_temp.as_str()),
            ("TMPDIR", tmp.as_str()),
            // The binary built with the tests' kit checks signatures against the tests' key, and
            // reads the tests' manifest: the bridges of the world it runs on.
            ("CF_PUBLISH_TEST_KEY", test_key()),
            ("CF_PUBLISH_TEST_MANIFEST", manifest.as_str()),
        ]
        .iter()
        .chain(runner)
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect();
        for (variable, value) in step.env() {
            vars.insert(variable, expand(&value, &known));
        }
        for (variable, value) in env {
            vars.insert((*variable).to_string(), (*value).to_string());
        }
        for variable in without {
            vars.remove(*variable);
        }
        let vars: Vec<(&str, &str)> = vars.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
        bash(&edit(step.script()), cwd, &vars, &[self.gh.path()])
    }
}

fn has_line(text: &str, line: &str) -> bool {
    text.lines().any(|found| found == line)
}

mod the_publish_job_run_as_written {
    use super::*;

    /// Runs a step of the publish job for `version`, in the folder the jobs built it into, as the
    /// push of its tag.
    fn run(
        runner: &Runner,
        name: &str,
        version: &str,
        env: &[(&str, &str)],
        without: &[&str],
    ) -> Ran {
        let dir = runner.world.folder(version);
        let tag = format!("v{version}");
        runner.run(
            ("release.yml", "publish", name),
            &dir,
            &[],
            &[
                ("GITHUB_REF_NAME", tag.as_str()),
                ("GITHUB_EVENT_NAME", "push"),
                ("GITHUB_REF_TYPE", "tag"),
            ],
            env,
            without,
            &|script| {
                // The proof that ends a publication reads the loopback host, as the feeds' does.
                let (raw, download) = (
                    runner.world.github.raw_base(BRANCH),
                    runner.world.github.base().to_string(),
                );
                script.replace(
                    "release publish ",
                    &format!(
                        "release publish --raw-base '{raw}' --download-base '{download}' --attempts 2 --wait 1 --pause 0 "
                    ),
                )
            },
        )
    }

    #[test]
    fn a_publication_whose_archive_downloads_as_other_bytes_than_the_api_lists_fails_its_own_proof()
    {
        let runner = Runner::new();
        runner.world.init().expect("the feeds' branch is made");
        let mut other = cf_publish::testing::archive_bytes(GUARD);
        let last = other.len() - 1;
        other[last] ^= 1;
        runner.world.github.serve(
            &format!("/v{GUARD}/{}", cf_publish::testing::archive_name(GUARD)),
            cf_publish::testing::Served::Body(other),
        );
        let published = run(&runner, PUBLISH, GUARD, &[], &[]);
        assert_ne!(published.status, 0, "{}", published.said());
        assert!(
            published.said().contains("its archive failed its proof")
                && published.said().contains("downloads as"),
            "{}",
            published.said()
        );
    }

    /// Publishes `GUARD`, changing the release's own file `name` (removed where `with` is none)
    /// as the third public read of its archive, which is the last, is served: what the tag's
    /// closing line claims must still be true after it.
    fn published_while_a_file_changes(name: &str, change: fn(&World) -> Option<Vec<u8>>) -> Ran {
        let runner = Runner::new();
        let with = change(&runner.world);
        runner.world.init().expect("the feeds' branch is made");
        let tag = format!("v{GUARD}");
        let name = name.to_string();
        runner.world.github.arm(
            "the file changed",
            cf_publish::testing::When::PublicRead(3),
            move |github| match with {
                None => github.remove(&tag, &name),
                Some(bytes) => github.put(&tag, &name, bytes),
            },
        );
        run(&runner, PUBLISH, GUARD, &[], &[])
    }

    /// A publication of `GUARD` that is already public, run again: `swap` is made as the first
    /// public read of its archive is served and undone as the third (the last) is, so that the
    /// release is whole at the run's last read. The public is served as `served` all along. Both
    /// changes are armed: the test fails where either never happens (T-2256's 52).
    fn published_while_the_release_is_swapped(
        served: cf_publish::testing::Served,
        swap: impl Fn(&cf_publish::testing::Handle, bool) + Send + Sync + 'static,
    ) -> Ran {
        let runner = Runner::new();
        runner.world.init().expect("the feeds' branch is made");
        runner.world.publish(GUARD).expect("published");
        runner.world.github.serve(
            &format!("/v{GUARD}/{}", cf_publish::testing::archive_name(GUARD)),
            served,
        );
        let swap = std::sync::Arc::new(swap);
        let undo = swap.clone();
        runner.world.github.arm(
            "the swap",
            cf_publish::testing::When::PublicRead(1),
            move |github| swap(github, true),
        );
        runner.world.github.arm(
            "the swap undone",
            cf_publish::testing::When::PublicRead(3),
            move |github| undo(github, false),
        );
        run(&runner, PUBLISH, GUARD, &[], &[])
    }

    /// T-2244's finding 43: the served latest.json swapped for one naming an older release while
    /// the tag proved its archive, the release's own archive answering 503 all along.
    #[test]
    fn a_latest_json_swapped_for_an_older_releases_does_not_choose_the_archive_the_tag_proves() {
        let tag = format!("v{GUARD}");
        let older = format!("v{ALPHA_BEFORE}");
        // The document the release holds before the swap, to be put back.
        let own = std::sync::Mutex::new(None);
        let published = published_while_the_release_is_swapped(
            cf_publish::testing::Served::Status(503),
            move |github, swapped| {
                let bytes = if swapped {
                    *own.lock().unwrap() = github.asset(&tag, "latest.json");
                    github.asset(&older, "latest.json")
                } else {
                    own.lock().unwrap().take()
                };
                github.put(&tag, "latest.json", bytes.expect("a document"));
            },
        );
        assert_ne!(published.status, 0, "{}", published.said());
        assert!(
            published
                .said()
                .contains(&cf_publish::testing::archive_name(GUARD))
                && published.said().contains("503"),
            "{}",
            published.said()
        );
    }

    /// The same address, an old digest: the archive replaced in the API while it is proved, the
    /// public serving the older bytes all along.
    #[test]
    fn an_archive_digest_that_changes_back_does_not_choose_what_the_tag_expects() {
        let tag = format!("v{GUARD}");
        let name = cf_publish::testing::archive_name(GUARD);
        let built = cf_publish::testing::archive_bytes(GUARD);
        let mut older = built.clone();
        let last = older.len() - 1;
        older[last] ^= 1;
        let (swapped_tag, swapped_name, swapped_older) = (tag.clone(), name.clone(), older.clone());
        let published = published_while_the_release_is_swapped(
            cf_publish::testing::Served::Body(older),
            move |github, swapped| {
                let bytes = if swapped { &swapped_older } else { &built };
                github.put(&swapped_tag, &swapped_name, bytes);
            },
        );
        assert_ne!(published.status, 0, "{}", published.said());
        assert!(
            published.said().contains("downloads as"),
            "{}",
            published.said()
        );
    }

    /// T-2244's note 45: a file the API gives no size for is not passed by its digest alone.
    #[test]
    fn a_file_the_api_gives_no_size_for_fails_the_publication_and_is_named() {
        let runner = Runner::new();
        runner.world.init().expect("the feeds' branch is made");
        runner.world.publish(GUARD).expect("published");
        let setup = cf_publish::testing::installer_name(GUARD);
        runner.world.github.hide_size(&format!("v{GUARD}"), &setup);
        let published = run(&runner, PUBLISH, GUARD, &[], &[]);
        assert_ne!(published.status, 0, "{}", published.said());
        assert!(
            published
                .said()
                .contains(&format!("{setup}: the API gives no size")),
            "{}",
            published.said()
        );
    }

    #[test]
    fn a_file_removed_while_the_archive_is_proved_fails_the_publication_and_is_named() {
        let setup = cf_publish::testing::installer_name(GUARD);
        let published = published_while_a_file_changes(&setup, |_| None);
        assert_ne!(published.status, 0, "{}", published.said());
        assert!(
            published
                .said()
                .contains(&format!("{setup} is not in the release")),
            "{}",
            published.said()
        );
        assert!(
            !published.said().contains("held every file built"),
            "{}",
            published.said()
        );
    }

    #[test]
    fn latest_json_changed_while_the_archive_is_proved_fails_the_publication_and_is_named() {
        let published = published_while_a_file_changes("latest.json", |world| {
            let changed = world
                .latest(GUARD)
                .replace("\"notes\":\"notes\"", "\"notes\":\"other notes\"");
            assert_ne!(changed, world.latest(GUARD));
            Some(changed.into_bytes())
        });
        assert_ne!(published.status, 0, "{}", published.said());
        assert!(
            published.said().contains("latest.json"),
            "{}",
            published.said()
        );
        assert!(
            !published.said().contains("held every file built"),
            "{}",
            published.said()
        );
    }

    #[test]
    fn publishes_the_versioned_release_and_writes_no_feed() {
        let runner = Runner::new();
        runner.world.init().expect("the feeds' branch is made");
        let world = &runner.world;
        let feeds = world.feed_bytes();
        let head = world.github.branch_at(BRANCH);
        let before = world.github.mutations();
        let reads_before = world.github.requests().len();
        let published = run(&runner, PUBLISH, GUARD, &[], &[]);
        assert_eq!(published.status, 0, "{}", published.said());
        assert!(
            published
                .stdout
                .lines()
                .any(|line| line.starts_with(&format!(
                    "release: {GUARD}: the release was created; wrote "
                ))),
            "{}",
            published.stdout
        );
        // And it ends with the proof of its own release and archive, and says exactly that: it
        // reads no feed and claims none (the offer's work and `feeds prove`'s).
        assert_eq!(
            published.stdout.lines().last(),
            Some(&format!("release: {GUARD} is proved: its archive downloads as the bytes built, asked for three ways, and the release held every file built (name, size and digest, and latest.json's bytes) as of the read made after that; no feed was read or moved")[..]),
            "{}",
            published.stdout
        );
        let asked = world.github.requests()[reads_before..].to_vec();
        assert!(
            asked
                .iter()
                .all(|path| path.starts_with(&format!("/v{GUARD}/"))),
            "a tag's publication read an address that is no file of its release: {asked:?}"
        );
        assert!(!asked.is_empty(), "its archive was read");
        assert!(!world.github.is_draft(&format!("v{GUARD}")));
        // No feed moved, old or new, and nothing of the branch was written.
        assert_eq!(world.feed_bytes(), feeds);
        assert_eq!(world.github.branch_at(BRANCH), head);
        let mutations = world.github.mutations();
        for kind in [
            "blob",
            "tree",
            "commit",
            "branch made",
            "branch update",
            "file renamed",
            "file deleted",
        ] {
            assert_eq!(
                mutations.get(kind),
                before.get(kind),
                "{kind}: {mutations:?}"
            );
        }
        for args in world.github.calls() {
            for feed in ["update-alpha", "feed-alpha", "feed-stable", "update-stable"] {
                assert!(!args.iter().any(|arg| arg.contains(feed)), "{args:?}");
            }
        }
    }

    #[test]
    fn is_run_again_after_a_failure_and_finishes_the_work() {
        let runner = Runner::new();
        runner.world.init().expect("the feeds' branch is made");
        let github = &runner.world.github;
        github.fail(|args, _| {
            (args.first().map(String::as_str) == Some("release")
                && args.get(1).map(String::as_str) == Some("upload"))
            .then(|| "the network went away".to_string())
        });
        let cut = run(&runner, PUBLISH, GUARD, &[], &[]);
        assert_eq!(cut.status, 1);
        assert!(
            cut.stderr.contains("the network went away"),
            "{}",
            cut.stderr
        );
        assert!(github.is_draft(&format!("v{GUARD}")), "nothing is public");
        github.clear_fail();
        let again = run(&runner, PUBLISH, GUARD, &[], &[]);
        assert_eq!(again.status, 0, "{}", again.said());
        assert!(
            again
                .stdout
                .contains(&format!("release: {GUARD}: the release was remade; wrote ")),
            "{}",
            again.stdout
        );
        let tag = format!("v{GUARD}");
        let creates = github
            .calls()
            .iter()
            .filter(|args| args[1] == "create" && args.contains(&tag))
            .count();
        assert_eq!(creates, 1);
        // Once public, a third run finds it whole and writes nothing.
        let before = github.mutation_count();
        let kept = run(&runner, PUBLISH, GUARD, &[], &[]);
        assert_eq!(kept.status, 0, "{}", kept.said());
        assert!(
            has_line(
                &kept.stdout,
                &format!("release: {GUARD}: the release was kept; wrote nothing")
            ),
            "{}",
            kept.stdout
        );
        assert_eq!(github.mutation_count(), before);
    }

    #[test]
    fn publishes_nothing_for_a_hand_run_on_a_tag_the_step_refuses_of_itself() {
        let runner = Runner::new();
        let ran = run(
            &runner,
            PUBLISH,
            GUARD,
            &[("GITHUB_EVENT_NAME", "workflow_dispatch")],
            &[],
        );
        assert_eq!(ran.status, 1);
        assert!(
            ran.stderr.contains(
                "only the push of a version tag publishes; this is workflow_dispatch on tag"
            ),
            "{}",
            ran.stderr
        );
        assert_eq!(runner.world.github.calls(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn gets_nowhere_without_the_token_and_the_repository_the_step_gives_gh() {
        for missing in ["GH_TOKEN", "GH_REPO"] {
            let runner = Runner::new();
            let ran = run(&runner, PUBLISH, GUARD, &[], &[missing]);
            assert_eq!(ran.status, 1, "{missing}: {}", ran.said());
            assert_eq!(
                runner.world.github.calls(),
                Vec::<Vec<String>>::new(),
                "{missing}: gh reached GitHub"
            );
            assert!(!runner.world.github.has(&format!("v{GUARD}")));
        }
    }

    #[test]
    fn runs_the_publisher_only_once_it_is_the_binary_the_job_that_built_it_reported() {
        hash_step_holds_the_publisher_to_its_hash("release.yml", "publish");
    }

    #[test]
    fn refuses_a_publisher_that_was_replaced_since_it_was_built() {
        let runner = Runner::new();
        fs::write(
            runner.publisher(),
            "#!/bin/sh\ntouch replaced-publisher-ran\n",
        )
        .unwrap();
        let cwd = TempDir::new("cwd");
        let ran = runner.run(
            ("release.yml", "publish", HASH),
            cwd.path(),
            &[],
            &[],
            &[],
            &[],
            &|script| script,
        );
        assert_eq!(ran.status, 1, "{}", ran.said());
        assert!(
            ran.stderr.contains("the publisher downloaded hashes to"),
            "{}",
            ran.stderr
        );
        assert!(!cwd.path().join("replaced-publisher-ran").exists());
    }
}

/// The step `HASH` of `job` in `file`: a wrong hash or none refuses the publisher and leaves it
/// unable to run; the right one makes it run.
fn hash_step_holds_the_publisher_to_its_hash(file: &str, job_name: &str) {
    let runner = Runner::new();
    let publisher = runner.publisher();
    let cwd = TempDir::new("cwd");
    let hash = |env: &[(&str, &str)]| {
        runner.run(
            (file, job_name, HASH),
            cwd.path(),
            &[],
            &[],
            env,
            &[],
            &|script| script,
        )
    };
    // An artifact comes without the bit that makes a file run.
    fs::set_permissions(&publisher, fs::Permissions::from_mode(0o644)).unwrap();
    let wrong = "0".repeat(64);
    let refused = hash(&[("PUBLISHER_SHA256", wrong.as_str())]);
    assert_eq!(refused.status, 1, "{file}: {}", refused.said());
    assert!(
        refused.stderr.contains(&format!(
            "the publisher downloaded hashes to {}, and the job that built it says {wrong}",
            runner.sha256
        )),
        "{file}: {}",
        refused.stderr
    );
    let silent = hash(&[("PUBLISHER_SHA256", "")]);
    assert_eq!(silent.status, 1, "{file}: {}", silent.said());
    assert!(
        silent.stderr.contains("says nothing"),
        "{file}: {}",
        silent.stderr
    );
    assert_eq!(
        fs::metadata(&publisher).unwrap().permissions().mode() & 0o111,
        0,
        "{file}: not made to run"
    );
    let right = hash(&[]);
    assert_eq!(right.status, 0, "{file}: {}", right.said());
    assert_ne!(
        fs::metadata(&publisher).unwrap().permissions().mode() & 0o111,
        0,
        "{file}: made to run"
    );
}

mod the_feeds_workflow_run_as_written {
    use super::*;

    /// The inputs of a run, as the dispatch gives them: the empty ones empty, as GitHub gives an
    /// input left empty.
    #[derive(Clone, Copy, Default)]
    struct Inputs<'a> {
        operation: &'a str,
        tag: &'a str,
        channel: &'a str,
        alpha_from: &'a str,
        stable_from: &'a str,
        dry_run: bool,
    }

    /// What the operation said, and what its summary holds.
    struct Done {
        ran: Ran,
        summary: String,
    }

    /// Runs the feeds job's operation as written, with `inputs`, and the bases the public reads go
    /// to (the simulator's, which the workflow leaves to the binary to derive from the repository)
    /// added to the command, with a patience of two quick reads.
    fn operate(runner: &Runner, inputs: Inputs, without: &[&str]) -> Done {
        let dry = if inputs.dry_run { "true" } else { "false" };
        let raw = runner.world.github.raw_base(BRANCH);
        let download = runner.world.github.base().to_string();
        let summary = TempDir::new("summary");
        let summary_file = summary.path().join("summary.md");
        let summary_path = summary_file.to_string_lossy().into_owned();
        let cwd = TempDir::new("workspace");
        let ran = runner.run(
            ("feeds.yml", "feeds", OPERATION),
            cwd.path(),
            &[
                ("inputs.operation", inputs.operation),
                ("inputs.tag", inputs.tag),
                ("inputs.channel", inputs.channel),
                ("inputs.alpha_from", inputs.alpha_from),
                ("inputs.stable_from", inputs.stable_from),
                ("inputs.dry_run", dry),
            ],
            &[
                ("GITHUB_REF", "refs/heads/main"),
                ("GITHUB_EVENT_NAME", "workflow_dispatch"),
                ("GITHUB_STEP_SUMMARY", summary_path.as_str()),
            ],
            &[],
            without,
            &|script| {
                let quick = script.replace(
                    "feeds \"$OPERATION\" ",
                    &format!(
                        "feeds \"$OPERATION\" --raw-base '{raw}' --download-base '{download}' --attempts 2 --wait 1 --pause 0 "
                    ),
                );
                assert_ne!(quick, script, "the step does not run feeds \"$OPERATION\"");
                quick
            },
        );
        Done {
            ran,
            summary: fs::read_to_string(&summary_file).unwrap_or_default(),
        }
    }

    /// The tags `init` starts from: the releases the old feeds serve today.
    fn sources() -> (String, String) {
        (format!("v{ALPHA_BEFORE}"), format!("v{STABLE_BEFORE}"))
    }

    fn init<'a>((alpha_from, stable_from): &'a (String, String), dry_run: bool) -> Inputs<'a> {
        Inputs {
            operation: "init",
            alpha_from,
            stable_from,
            dry_run,
            ..Inputs::default()
        }
    }

    #[test]
    fn refuses_every_ref_but_main_before_anything_is_built() {
        let runner = Runner::new();
        let cwd = TempDir::new("cwd");
        for (reference, status) in [
            ("refs/heads/main", 0),
            ("refs/heads/feeds", 1),
            ("refs/heads/release/3.0.6", 1),
            ("refs/tags/v3.0.6", 1),
            ("refs/heads/mainline", 1),
            ("", 1),
        ] {
            let ran = runner.run(
                ("feeds.yml", "gate", ON_MAIN),
                cwd.path(),
                &[],
                &[("GITHUB_REF", reference)],
                &[],
                &[],
                &|script| script,
            );
            assert_eq!(ran.status, status, "{reference}: {}", ran.said());
            if status != 0 {
                assert!(
                    ran.stderr.contains(&format!(
                        "the feeds are moved from main alone, and this run is on {reference}"
                    )),
                    "{}",
                    ran.stderr
                );
            }
        }
    }

    #[test]
    fn runs_the_publisher_only_once_it_is_the_binary_the_job_that_built_it_reported() {
        hash_step_holds_the_publisher_to_its_hash("feeds.yml", "feeds");
    }

    #[test]
    fn a_dry_init_plans_and_writes_nothing_and_init_makes_both_endpoints_saying_so_in_the_summary()
    {
        let runner = Runner::new();
        let world = &runner.world;
        let sources = sources();
        let dry = operate(&runner, init(&sources, true), &[]);
        assert_eq!(dry.ran.status, 0, "{}", dry.ran.said());
        assert_eq!(world.github.mutation_count(), 0);
        assert_eq!(world.github.branch_at(BRANCH), None);
        assert!(
            has_line(&dry.ran.stdout, "feeds: wrote nothing"),
            "{}",
            dry.ran.stdout
        );
        assert!(
            dry.summary.starts_with(&format!(
                "### feeds init --alpha-from v{ALPHA_BEFORE} --stable-from v{STABLE_BEFORE} --dry-run\n"
            )),
            "{}",
            dry.summary
        );
        assert!(dry.summary.contains(&dry.ran.stdout), "{}", dry.summary);

        let made = operate(&runner, init(&sources, false), &[]);
        assert_eq!(made.ran.status, 0, "{}", made.ran.said());
        assert_eq!(world.github.mutations().get("branch made"), Some(&1));
        assert_eq!(
            world.served_new(Channel::Alpha).as_deref(),
            Some(ALPHA_BEFORE)
        );
        assert_eq!(
            world.served_new(Channel::Stable).as_deref(),
            Some(STABLE_BEFORE)
        );
        assert!(
            made.ran
                .stdout
                .contains(&format!("feeds: the branch {BRANCH} is made at ")),
            "{}",
            made.ran.stdout
        );
        // The summary is what the command said: its plan, each call, and what it wrote.
        assert!(made.summary.contains(&made.ran.stdout), "{}", made.summary);
        assert!(made.summary.contains("feeds: wrote "), "{}", made.summary);
        assert!(!made.summary.contains("--dry-run"), "{}", made.summary);
    }

    #[test]
    fn offers_a_published_release_freezes_its_channel_and_proves_and_a_rerun_writes_nothing() {
        let runner = Runner::new();
        let world = &runner.world;
        world.init().expect("init");
        world.publish(GUARD).expect("the bridge published");
        let tag = format!("v{GUARD}");
        let offer = Inputs {
            operation: "offer",
            tag: &tag,
            ..Inputs::default()
        };

        let planned = operate(
            &runner,
            Inputs {
                dry_run: true,
                ..offer
            },
            &[],
        );
        assert_eq!(planned.ran.status, 0, "{}", planned.ran.said());
        assert!(
            has_line(&planned.ran.stdout, "feeds: alpha/latest.json: Write"),
            "{}",
            planned.ran.stdout
        );
        assert_eq!(
            world.served_new(Channel::Alpha).as_deref(),
            Some(ALPHA_BEFORE)
        );

        let offered = operate(&runner, offer, &[]);
        assert_eq!(offered.ran.status, 0, "{}", offered.ran.said());
        assert_eq!(world.served_new(Channel::Alpha).as_deref(), Some(GUARD));
        assert_eq!(
            world.served_new(Channel::Stable).as_deref(),
            Some(STABLE_BEFORE)
        );
        assert_eq!(world.served("feed-alpha").as_deref(), Some(ALPHA_BEFORE));
        assert!(
            offered.summary.contains("feeds: wrote "),
            "{}",
            offered.summary
        );

        let written = world.github.mutation_count();
        let again = operate(&runner, offer, &[]);
        assert_eq!(again.ran.status, 0, "{}", again.ran.said());
        assert!(
            has_line(&again.ran.stdout, "feeds: wrote nothing"),
            "{}",
            again.ran.stdout
        );
        assert_eq!(world.github.mutation_count(), written);

        let freeze = Inputs {
            operation: "freeze",
            channel: "alpha",
            ..Inputs::default()
        };
        let frozen = operate(&runner, freeze, &[]);
        assert_eq!(frozen.ran.status, 0, "{}", frozen.ran.said());
        assert_eq!(world.served("feed-alpha").as_deref(), Some(GUARD));
        assert!(world.github.title("feed-alpha").contains("pinned"));
        assert!(
            has_line(
                &frozen.ran.stdout,
                "feeds: feed-alpha: frozen at its bridge"
            ),
            "{}",
            frozen.ran.stdout
        );

        for tag in [tag.as_str(), ""] {
            let proved = operate(
                &runner,
                Inputs {
                    operation: "prove",
                    tag,
                    ..Inputs::default()
                },
                &[],
            );
            assert_eq!(proved.ran.status, 0, "{tag}: {}", proved.ran.said());
            assert!(
                proved
                    .ran
                    .stdout
                    .contains("feeds: every public address serves what the API holds"),
                "{}",
                proved.ran.stdout
            );
        }
        assert_eq!(world.broken().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn an_operation_without_its_input_is_refused_and_writes_nothing() {
        let runner = Runner::new();
        let world = &runner.world;
        world.init().expect("init");
        let before = world.github.mutation_count();
        for (inputs, said) in [
            (
                Inputs {
                    operation: "offer",
                    ..Inputs::default()
                },
                "feeds: offer needs --tag",
            ),
            (
                Inputs {
                    operation: "freeze",
                    ..Inputs::default()
                },
                "feeds: freeze needs --channel alpha or stable",
            ),
            (
                Inputs {
                    operation: "init",
                    ..Inputs::default()
                },
                "feeds: init needs --alpha-from and --stable-from",
            ),
            (
                Inputs {
                    operation: "publish",
                    ..Inputs::default()
                },
                "there is no operation 'publish': init, offer, freeze, close or prove",
            ),
        ] {
            let done = operate(&runner, inputs, &[]);
            assert_eq!(
                done.ran.status,
                1,
                "{}: {}",
                inputs.operation,
                done.ran.said()
            );
            assert!(done.ran.said().contains(said), "{}", done.ran.said());
            assert_eq!(
                world.github.mutation_count(),
                before,
                "{}",
                inputs.operation
            );
        }
    }

    #[test]
    fn a_failure_is_the_steps_failure_and_its_line_is_in_the_summary() {
        let runner = Runner::new();
        let world = &runner.world;
        world.init().expect("init");
        // A release that was never published is not offered.
        let done = operate(
            &runner,
            Inputs {
                operation: "offer",
                tag: "v3.0.2-alpha.9",
                ..Inputs::default()
            },
            &[],
        );
        assert_eq!(done.ran.status, 1, "{}", done.ran.said());
        assert!(
            done.summary
                .contains("feeds: 3.0.2-alpha.9 is not offered, and nothing was written:"),
            "{}",
            done.summary
        );
        assert!(
            done.summary.contains("there is no release v3.0.2-alpha.9"),
            "{}",
            done.summary
        );
    }

    #[test]
    fn gets_nowhere_without_the_token_and_the_repository_the_step_gives_gh() {
        for missing in ["GH_TOKEN", "GH_REPO"] {
            let runner = Runner::new();
            let done = operate(&runner, init(&sources(), false), &[missing]);
            assert_eq!(done.ran.status, 1, "{missing}: {}", done.ran.said());
            assert_eq!(
                runner.world.github.calls(),
                Vec::<Vec<String>>::new(),
                "{missing}: gh reached GitHub"
            );
            assert_eq!(runner.world.github.branch_at(BRANCH), None);
        }
    }
}

mod the_plan_ci_keeps_run_as_written {
    use super::*;

    #[test]
    fn is_the_one_versioned_release_of_the_trees_version_and_no_feed() {
        let version = "3.0.7-alpha.17";
        // A checkout of nothing but the version package.json says, and the publisher where the
        // step's build leaves it; the build itself is a `cargo` that says what it was asked.
        let checkout = TempDir::new("checkout");
        fs::write(
            checkout.path().join("package.json"),
            format!("{{\"version\":\"{version}\"}}"),
        )
        .unwrap();
        let built = checkout.path().join("app/src-tauri/target/release");
        fs::create_dir_all(&built).unwrap();
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_cf-publish"), built.join("cf-publish"))
            .unwrap();
        let tools = TempDir::new("cargo");
        let cargo = tools.path().join("cargo");
        fs::write(
            &cargo,
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$CARGO_ASKED\"\n",
        )
        .unwrap();
        fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
        let asked = tools.path().join("asked.txt");
        let asked_path = asked.to_string_lossy().into_owned();
        let text = job(&read("ci.yml"), "platform-free");
        let script = step(&text, DESCRIBE).script();
        let temp = TempDir::new("runner");
        let runner_temp = temp.path().to_string_lossy().into_owned();
        let ran = bash(
            &script,
            checkout.path(),
            &[
                ("RUNNER_TEMP", runner_temp.as_str()),
                ("CARGO_ASKED", asked_path.as_str()),
            ],
            &[tools.path()],
        );
        assert_eq!(ran.status, 0, "{}", ran.said());
        assert_eq!(
            fs::read_to_string(&asked).unwrap(),
            "build --release --locked -p cf-publish\n"
        );
        let kept = fs::read_to_string(temp.path().join("publisher-plan.json")).unwrap();
        let plan: serde_json::Value = serde_json::from_str(&kept).expect("JSON");
        assert_eq!(
            plan["releases"],
            serde_json::json!([format!("v{version}")]),
            "{kept}"
        );
        assert_eq!(plan["feeds"], serde_json::json!([]), "{kept}");
        assert_eq!(plan["branches"], serde_json::json!([]), "{kept}");
        // And the log says it.
        assert!(ran.stdout.contains(kept.trim()), "{}", ran.stdout);
    }
}

/// `feeds prove --tag vX --held <file>`, the real command: the file names the release's files by
/// SHA-256 and the proof holds the release to them, and a word that cannot be held is refused.
#[test]
fn the_binary_holds_a_release_to_the_list_it_is_given() {
    let world = today();
    world.init().expect("init");
    world.publish(GUARD).expect("publish");
    world.offer(GUARD).expect("offer");
    let tag = format!("v{GUARD}");
    let dir = TempDir::new("held");
    let gh = gh_dir(Path::new(env!("CARGO_BIN_EXE_fake-gh")));
    let (raw, download) = (
        world.github.raw_base(BRANCH),
        world.github.base().to_string(),
    );
    let list = |edit: &dyn Fn(String) -> String| {
        let text: String = world
            .github
            .names(&tag)
            .expect("the release")
            .iter()
            .map(|name| {
                let bytes = world.github.asset(&tag, name).expect("a file");
                format!("{}  {name}\n", sha256_hex(&bytes))
            })
            .collect();
        let path = dir.path().join("held");
        fs::write(&path, edit(text)).unwrap();
        path.to_string_lossy().into_owned()
    };
    let prove = |extra: &[&str]| {
        let mut args = vec!["feeds", "prove", "--repo", "ngvoicu/consensflow"];
        args.extend([
            "--raw-base",
            raw.as_str(),
            "--download-base",
            download.as_str(),
        ]);
        args.extend(["--attempts", "2", "--wait", "1", "--pause", "0"]);
        args.extend(extra);
        cf_publish::testing::run_binary(
            Path::new(env!("CARGO_BIN_EXE_cf-publish")),
            &args,
            &[
                ("GH_SIM", world.github.base()),
                ("CF_PUBLISH_TEST_KEY", test_key()),
                // The stand-in's own words, never a real token.
                ("GH_TOKEN", "a-token"),
                ("GH_REPO", world.github.repo()),
            ],
            Some(gh.path()),
        )
    };
    let held = list(&|text| text);
    let ran = prove(&["--tag", &tag, "--held", &held]);
    assert_eq!(ran.status, 0, "{}", ran.said());
    let held = list(&|text| {
        let line = text.lines().next().unwrap().to_string();
        text.replace(&line[..64], &"0".repeat(64))
    });
    let ran = prove(&["--tag", &tag, "--held", &held]);
    assert_eq!(ran.status, 1, "{}", ran.said());
    assert!(
        ran.said().contains("release verify checked"),
        "{}",
        ran.said()
    );
    for (extra, wanted) in [
        (vec!["--held", held.as_str()], "--held needs the --tag"),
        (
            vec!["--tag", tag.as_str(), "--held", "/nonexistent/held"],
            "could not read",
        ),
    ] {
        let ran = prove(&extra);
        assert_eq!(ran.status, 1, "{}", ran.said());
        assert!(ran.said().contains(wanted), "{}", ran.said());
    }
    let held = list(&|_| "not a list\n".to_string());
    let ran = prove(&["--tag", &tag, "--held", &held]);
    assert!(
        ran.said()
            .contains("is not a SHA-256, two spaces and a file name"),
        "{}",
        ran.said()
    );
}

/// `feeds close`, the real command, over a release it does not serve and that is broken: it closes
/// the window, says what it found, and says to run `feeds prove`.
#[test]
fn the_binary_closes_a_window_and_says_what_it_found_elsewhere() {
    let world = today();
    world.init().expect("init");
    world.publish(GUARD).expect("publish");
    world.offer(GUARD).expect("offer");
    let bridge = world.latest(GUARD).into_bytes();
    world.github.remove("feed-alpha", "latest.json");
    world
        .github
        .set_asset("feed-alpha", "latest.next.json", bridge);
    world.github.remove(
        &format!("v{STABLE_BEFORE}"),
        &cf_publish::testing::installer_name(STABLE_BEFORE),
    );
    let gh = gh_dir(Path::new(env!("CARGO_BIN_EXE_fake-gh")));
    let (raw, download) = (
        world.github.raw_base(BRANCH),
        world.github.base().to_string(),
    );
    let ran = cf_publish::testing::run_binary(
        Path::new(env!("CARGO_BIN_EXE_cf-publish")),
        &[
            "feeds",
            "close",
            "--repo",
            "ngvoicu/consensflow",
            "--channel",
            "alpha",
            "--raw-base",
            &raw,
            "--download-base",
            &download,
        ],
        &[
            ("GH_SIM", world.github.base()),
            ("CF_PUBLISH_TEST_KEY", test_key()),
            ("GH_TOKEN", "a-token"),
            ("GH_REPO", world.github.repo()),
        ],
        Some(gh.path()),
    );
    assert_eq!(ran.status, 0, "{}", ran.said());
    for wanted in [
        "its staged file is now its latest.json",
        "elsewhere, which does not stop the close: the retained release v3.0.0 holds no",
        "run `cf-publish feeds prove`",
    ] {
        assert!(ran.stdout.contains(wanted), "{wanted}: {}", ran.said());
    }
}
