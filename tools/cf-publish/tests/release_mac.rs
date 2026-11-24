//! The Mac job of the release workflow (.github/workflows/release.yml): the step that asks the
//! feeds whether they would take the build, run as written as a hand run and as a tag run
//! (`cf-publish feeds offer --dry-run --latest`, with a `gh` that is GitHub as the simulator has
//! it), the notes a hand run writes, and the smoke of the bundle it ships. The release jobs run on
//! macOS and Linux: so do these.
#![cfg(unix)]
// A failure in a test is the test's answer, in its helpers too.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cf_publish::testing::workflow::release::NOTES;
use cf_publish::testing::workflow::{job, read, step};

/// The Mac job's step that asks whether the feeds would take the build.
const OFFER: &str = "The feeds would take this build";

/// The release run smokes the bundle it ships, not a copy: the one place the app signed under
/// the Developer ID with its hardened runtime is run (the smoke starts it on GitHub's runner
/// alone, where no live app runs), and the bundle's seal is checked again once it ran.
#[test]
fn the_release_run_smokes_the_bundle_it_ships_and_checks_its_seal_after() {
    let workflow = read("release.yml");
    let smoke = step(&workflow, "The signed app passes the packaged smoke");
    let env = smoke.env();
    let set = |name: &str| {
        env.iter()
            .find(|(it, _)| it == name)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(
        set("CONSENSFLOW_SMOKE_SHIPPED").as_deref(),
        Some("\"1\""),
        "{env:?}"
    );
    assert!(
        set("CONSENSFLOW_SMOKE_APP")
            .is_some_and(|app| app.ends_with("/bundle/macos/ConsensFlow.app")),
        "{env:?}"
    );
    let sealed = step(&workflow, "Sign the update bundle").script();
    assert!(
        sealed.contains("codesign --verify --deep --strict ConsensFlow.app"),
        "{sealed}"
    );
}

mod the_mac_job_as_a_hand_run_and_as_a_tag_run {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;

    use cf_publish::testing::bridges::{today, World};
    use cf_publish::testing::workflow::{bash, expand};
    use cf_publish::testing::{
        gh_dir, manifest_json, signing::test_key, Ran, TempDir, AFTER_GUARD, GUARD, STABLE_GUARD,
    };
    use cf_publish::version::Channel;

    use super::*;

    /// The Mac job's runner: a checkout of nothing but the version `package.json` says, the built
    /// cf-publish where the job's build leaves it, the latest.json the notes step made where it
    /// leaves it, and a `gh` that asks the world's GitHub.
    struct Mac {
        checkout: TempDir,
        runner_temp: TempDir,
        tmp: TempDir,
        gh: TempDir,
    }

    impl Mac {
        /// The runner of a build of `version`, whose latest.json is the one `world` builds for it.
        fn building(world: &World, version: &str) -> Self {
            let checkout = TempDir::new("mac");
            fs::write(
                checkout.path().join("package.json"),
                format!("{{\"version\":\"{version}\"}}"),
            )
            .unwrap();
            let release = checkout.path().join("app/src-tauri/target/release");
            fs::create_dir_all(&release).unwrap();
            std::os::unix::fs::symlink(
                env!("CARGO_BIN_EXE_cf-publish"),
                release.join("cf-publish"),
            )
            .unwrap();
            let runner_temp = TempDir::new("runner");
            let out = runner_temp.path().join("release");
            fs::create_dir(&out).unwrap();
            fs::write(out.join("latest.json"), world.latest(version)).unwrap();
            Self {
                checkout,
                runner_temp,
                tmp: TempDir::new("tmp"),
                gh: gh_dir(Path::new(env!("CARGO_BIN_EXE_fake-gh"))),
            }
        }

        /// Runs the step as written, as a run of `event`, with the environment the step gives
        /// itself; `without` names what it is run without.
        fn ask(&self, world: &World, event: &str, without: &[&str]) -> Ran {
            let mac = job(&read("release.yml"), "mac");
            let asking = step(&mac, OFFER);
            let runner_temp = self.runner_temp.path().to_string_lossy().into_owned();
            let tmp = self.tmp.path().to_string_lossy().into_owned();
            let manifest = manifest_json(GUARD, STABLE_GUARD);
            let known = [
                ("github.token", "a-token"),
                ("github.repository", world.github.repo()),
            ];
            let mut vars: BTreeMap<String, String> = [
                ("GITHUB_EVENT_NAME", event),
                ("GITHUB_REPOSITORY", world.github.repo()),
                ("RUNNER_TEMP", runner_temp.as_str()),
                ("TMPDIR", tmp.as_str()),
                ("GH_SIM", world.github.base()),
                ("CF_PUBLISH_TEST_KEY", test_key()),
                ("CF_PUBLISH_TEST_MANIFEST", manifest.as_str()),
            ]
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect();
            for (variable, value) in asking.env() {
                vars.insert(variable, expand(&value, &known));
            }
            for variable in without {
                vars.remove(*variable);
            }
            let vars: Vec<(&str, &str)> =
                vars.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
            bash(
                &asking.script(),
                self.checkout.path(),
                &vars,
                &[self.gh.path()],
            )
        }
    }

    #[test]
    fn takes_the_bridge_reading_only_and_says_what_main_would_offer() {
        let world = today();
        world.init().expect("init");
        let mac = Mac::building(&world, GUARD);
        let before = world.github.mutation_count();
        for event in ["push", "workflow_dispatch"] {
            let ran = mac.ask(&world, event, &[]);
            assert_eq!(ran.status, 0, "{event}: {}", ran.said());
            let lines: Vec<&str> = ran.stdout.lines().collect();
            assert!(
                lines.contains(&"feeds: alpha/latest.json: Write"),
                "{}",
                ran.stdout
            );
            assert!(
                lines.contains(&format!("feeds: v{GUARD} would be offered (a dry run)").as_str()),
                "{}",
                ran.stdout
            );
            assert!(lines.contains(&"feeds: wrote nothing"), "{}", ran.stdout);
        }
        assert_eq!(world.github.mutation_count(), before, "the question wrote");
        assert_eq!(world.served_new(Channel::Alpha), world.served("feed-alpha"));
    }

    #[test]
    fn refuses_a_tag_above_the_bridge_before_the_old_feed_is_frozen_and_tells_a_hand_run() {
        let world = today();
        world.init().expect("init");
        world.declares(AFTER_GUARD, "15.4");
        let mac = Mac::building(&world, AFTER_GUARD);
        let frozen_first = format!("feed-alpha is not frozen at {GUARD}");
        let before = world.github.mutation_count();

        let tag = mac.ask(&world, "push", &[]);
        assert_eq!(tag.status, 1, "{}", tag.said());
        assert!(
            tag.stderr.lines().any(|line| line
                == format!("feeds: {AFTER_GUARD} is not offered, and nothing was written:")),
            "{}",
            tag.stderr
        );
        assert!(tag.stderr.contains(&frozen_first), "{}", tag.stderr);
        assert!(!tag.stdout.contains("::warning::"), "{}", tag.stdout);

        let hand = mac.ask(&world, "workflow_dispatch", &[]);
        assert_eq!(hand.status, 0, "{}", hand.said());
        assert!(hand.stderr.contains(&frozen_first), "{}", hand.stderr);
        assert!(
            hand.stdout.lines().any(|line| line
                == format!("::warning::a tag of v{AFTER_GUARD} would be refused: the feeds would not take this build, for what is said above")),
            "{}",
            hand.stdout
        );
        assert_eq!(world.github.mutation_count(), before, "the question wrote");
    }

    #[test]
    fn takes_a_release_above_the_bridge_once_the_old_feed_is_frozen() {
        let world = today();
        world.declares(AFTER_GUARD, "15.4");
        world.init().expect("init");
        world.publish(GUARD).expect("publish the bridge");
        world.offer(GUARD).expect("offer the bridge");
        world.freeze(Channel::Alpha).expect("freeze");
        let mac = Mac::building(&world, AFTER_GUARD);
        let before = world.github.mutation_count();
        let tag = mac.ask(&world, "push", &[]);
        assert_eq!(tag.status, 0, "{}", tag.said());
        assert!(
            tag.stdout.contains(&format!(
                "feeds: v{AFTER_GUARD} would be offered (a dry run)"
            )),
            "{}",
            tag.stdout
        );
        assert_eq!(world.github.mutation_count(), before);
    }

    #[test]
    fn asks_with_the_token_and_the_repository_the_step_gives_gh_and_a_tag_run_without_them_fails() {
        let world = today();
        world.init().expect("init");
        let mac = Mac::building(&world, GUARD);
        let calls = world.github.calls().len();
        for missing in ["GH_TOKEN", "GH_REPO"] {
            let ran = mac.ask(&world, "push", &[missing]);
            assert_eq!(ran.status, 1, "{missing}: {}", ran.said());
            assert_eq!(
                world.github.calls().len(),
                calls,
                "{missing}: gh reached GitHub"
            );
        }
    }
}

mod the_notes_a_hand_run_writes {
    //! The part of the notes step that writes `notes.txt` when the run is no
    //! tag's: the dispatch's `notes` input when one reached it, else the commits
    //! since the previous release, cut at a whole line under the feed's 64 KiB
    //! (prepare-update refuses more), the last line saying how many were left
    //! out. Trial 42197090358 failed on this: the range since the tag was
    //! 82,306 bytes of commit lines, which the fallback wrote whole.
    use std::fs;
    use std::path::Path;

    use cf_publish::testing::workflow::bash;
    use cf_publish::testing::{Ran, TempDir};

    use super::*;

    /// The slice of the step's script that writes `notes.txt`: from the previous
    /// tag's look-up to the archive's copy, needing only `version`, `out` and the
    /// run's variables (`GITHUB_REF_TYPE`, `TRIAL_NOTES`).
    fn writing_notes() -> String {
        let mac = job(&read("release.yml"), "mac");
        let script = step(&mac, NOTES).script();
        let start = script
            .find("previous=")
            .expect("the step looks for the previous tag");
        let end = script
            .find("archive=")
            .expect("the step names the archive after the notes");
        script[start..end].to_string()
    }

    /// A checkout whose `git log` since v1.0.0 is over 64 KiB of commit lines:
    /// the checkout, and the lines the fallback's log lists.
    fn checkout_over_64_kib() -> (TempDir, Vec<String>) {
        let root = TempDir::new("notes");
        // 60 empty commits of a ~1.4 KiB subject each: 84 KiB of commit lines.
        let made = bash(
            r#"set -e
cd "$CHECKOUT"
git init -q -b main
git config user.name Notes && git config user.email notes@example.com
git commit -q --allow-empty -m "the first commit"
git tag v1.0.0
subject=$(printf 'x%.0s' $(seq 1 1400))
for i in $(seq 1 60); do
    git commit -q --allow-empty -m "commit $i of a long range since the tag $subject"
done"#,
            root.path(),
            &[("CHECKOUT", &root.path().to_string_lossy())],
            &[],
        );
        assert_eq!(made.status, 0, "{}", made.said());
        let listed = bash(
            "git log --no-merges --format='- %s' v1.0.0..HEAD",
            root.path(),
            &[],
            &[],
        );
        assert_eq!(listed.status, 0, "{}", listed.said());
        assert!(
            listed.stdout.len() > 64 * 1024,
            "the log is {} bytes, not over 64 KiB",
            listed.stdout.len()
        );
        (root, listed.stdout.lines().map(str::to_owned).collect())
    }

    /// The step's notes slice, run in `checkout` as a run of `ref_type` given
    /// `trial_notes` as its input: how it ended, and what `notes.txt` holds.
    fn the_notes(checkout: &Path, ref_type: &str, trial_notes: &str) -> (Ran, TempDir, String) {
        let out = TempDir::new("out");
        let script = format!(
            "set -euo pipefail\nversion=9.9.9-alpha.9\nout={}\nmkdir -p \"$out\"\n{}",
            out.path().display(),
            writing_notes()
        );
        let ran = bash(
            &script,
            checkout,
            &[("GITHUB_REF_TYPE", ref_type), ("TRIAL_NOTES", trial_notes)],
            &[],
        );
        let notes = fs::read_to_string(out.path().join("notes.txt")).unwrap_or_default();
        (ran, out, notes)
    }

    #[test]
    fn the_fallback_is_cut_under_the_feeds_limit_at_a_whole_line_saying_what_was_left_out() {
        let (checkout, listed) = checkout_over_64_kib();
        let (ran, _out, notes) = the_notes(checkout.path(), "branch", "");
        assert_eq!(ran.status, 0, "{}", ran.said());
        assert!(
            notes.len() < 64 * 1024,
            "the notes are {} bytes, not under the feed's 64 KiB",
            notes.len()
        );
        let lines: Vec<&str> = notes.lines().collect();
        assert_eq!(
            &lines[..2],
            ["ConsensFlow 9.9.9-alpha.9, the changes since 1.0.0:", ""]
        );
        // Whole lines of the log, in order, then the line that counts the rest.
        let kept = lines.len() - 3;
        let left_out = format!(
            "- {} commits left out, the log cut to keep the notes under 64 KiB",
            listed.len() - kept
        );
        assert_eq!(lines[lines.len() - 1], left_out, "{lines:?}");
        assert_eq!(
            lines[2..lines.len() - 1],
            listed[..kept],
            "the lines kept are not the log's first whole lines"
        );
    }

    #[test]
    fn a_run_given_the_dispatch_s_notes_reads_them_as_the_tag_s_run_reads_the_tag_s() {
        let (checkout, _listed) = checkout_over_64_kib();
        let given = "ConsensFlow 9.9.9-alpha.9: the title\n\n- the change the release carries\n";
        let (ran, _out, notes) = the_notes(checkout.path(), "branch", given);
        assert_eq!(ran.status, 0, "{}", ran.said());
        assert_eq!(notes, format!("{given}\n"), "the input's notes, verbatim");
    }

    #[test]
    fn a_hand_run_takes_its_notes_as_the_dispatch_s_input() {
        let workflow = read("release.yml");
        let dispatch = workflow
            .split("workflow_dispatch:")
            .nth(1)
            .expect("the workflow is run by hand");
        assert!(
            dispatch.contains("inputs:") && dispatch.contains("notes:"),
            "the hand run has no `notes` input the dispatch can carry:\n{dispatch}"
        );
    }
}
