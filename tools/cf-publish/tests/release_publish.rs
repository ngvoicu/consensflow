//! The words of the workflows that publish and offer a release: the release workflow
//! (.github/workflows/release.yml), which publishes a tag's versioned release and writes no feed;
//! the Feeds workflow (.github/workflows/feeds.yml), which moves the feeds from main, one run at a
//! time, after CI passed the commit; and CI's answer of what this commit's publisher would write
//! (.github/workflows/ci.yml). Who may publish, what holds the repository's write token, how the
//! publisher is built and checked before it runs. The logic is cf-publish's, held to its cases in
//! its own tests; the steps run as written are tests/release_steps.rs (the publish job, the feeds
//! job, CI's plan) and tests/release_mac.rs (the Mac job).

// A failure in a test is the test's answer, in its helpers too.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cf_publish::testing::workflow::release::{BUILD_PUBLISHER, BUILD_RULE, HASH, NOTES, PUBLISHER};
use cf_publish::testing::workflow::{files, job, live, read, step, steps};

/// The publish job's step that publishes the versioned release.
const PUBLISH: &str = "Publish the versioned release";

/// The Mac job's step that asks whether the feeds would take the build.
const OFFER: &str = "The feeds would take this build";

/// The Mac job's step that holds the archive built to the publisher's own check, in the trial
/// too: no tag is spent on a build the publisher would refuse.
const ARCHIVE: &str = "The Mac archive is what the publisher takes";

/// The feeds job's step that runs the operation.
const OPERATION: &str = "The operation on the feeds";

/// The Feeds gate's step that refuses every ref but main.
const ON_MAIN: &str = "The run is on main";

/// The gates' step that asks whether CI passed the commit.
const CI_PASSED: &str = "CI passed this commit on both platforms";

/// CI's step that keeps what this commit's publisher would write.
const DESCRIBE: &str = "What this commit's publisher would write for a tag of its version";

/// The feeds commands that write.
const WRITING: [&str; 3] = ["feeds offer", "feeds freeze", "feeds init"];

/// The value of the key `key` of a job, at four spaces in.
fn job_key(job: &str, key: &str) -> Option<String> {
    let prefix = format!("    {key}: ");
    job.lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .map(str::to_string)
}

/// The permissions a job names, one `name: level` a line.
fn permissions_of(job: &str) -> Vec<String> {
    job.split("\n    permissions:\n")
        .nth(1)
        .map(|rest| {
            rest.lines()
                .take_while(|line| line.starts_with("      "))
                .map(|line| line.trim().to_string())
                .collect()
        })
        .unwrap_or_default()
}

mod who_may_publish {
    use super::*;

    #[test]
    fn is_the_push_of_a_tag_not_a_hand_run_though_it_is_on_a_tag() {
        let publish = job(&read("release.yml"), "publish");
        let condition = job_key(&publish, "if").expect("the publish job has a condition");
        let needed: Vec<&str> = condition.split("&&").map(str::trim).collect();
        assert!(
            needed.contains(&"github.event_name == 'push'"),
            "{condition}"
        );
        assert!(needed.contains(&"github.ref_type == 'tag'"), "{condition}");
        assert!(!condition.contains("||"), "no way round it");
    }

    #[test]
    fn is_the_push_of_a_tag_for_the_group_of_releases_that_go_out_one_at_a_time_too() {
        let text = read("release.yml");
        let group = text
            .lines()
            .find_map(|line| line.strip_prefix("  group: "))
            .expect("the workflow has a concurrency group");
        let group = group.trim_start_matches("${{ ").trim_end_matches(" }}");
        let (tagged, trial) = group.split_once("||").expect("two groups");
        assert!(tagged.contains("github.event_name == 'push'"), "{group}");
        assert!(tagged.contains("github.ref_type == 'tag'"), "{group}");
        assert_eq!(trial.trim(), "format('release-trial-{0}', github.run_id)");
    }

    #[test]
    fn keeps_every_call_of_gh_in_the_publisher_which_is_tested_the_workflow_only_runs_it() {
        for file in ["release.yml", "feeds.yml"] {
            let text = read(file);
            assert!(
                !live(&text).contains("gh release") && !live(&text).contains("gh api"),
                "{file}: a call of gh in a step"
            );
            assert!(
                !text.contains("--clobber"),
                "{file}: a file replaced by deleting it first"
            );
        }
    }

    #[test]
    fn has_the_publish_job_run_the_publisher_that_was_built_and_nothing_of_the_tree() {
        let publish = job(&read("release.yml"), "publish");
        assert!(
            !publish.contains("actions/checkout"),
            "a checkout of the tree"
        );
        assert!(
            !publish.contains("actions/setup-node"),
            "a Node on the write path"
        );
        assert!(
            !live(&publish).contains("npm "),
            "an installer on the write path"
        );
        let needs = job_key(&publish, "needs").unwrap();
        for job in ["mac", "windows", "gate", "publisher", "sign"] {
            assert!(
                needs.contains(job),
                "the publish job does not wait for {job}: {needs}"
            );
        }
        // The release's files, the signature and the publisher, each downloaded by name into a
        // folder of its own: none merged unchecked.
        for name in [
            "ConsensFlow-mac",
            "ConsensFlow-windows",
            "ConsensFlow-signature",
        ] {
            assert!(
                publish.contains(&format!("          name: {name}\n")),
                "the release's {name} by name"
            );
        }
        assert!(
            !publish.contains("pattern: "),
            "a download by pattern, held to nothing"
        );
        assert!(
            publish.contains("          name: cf-publish\n"),
            "the publisher by name"
        );
        assert!(publish.contains("          path: ${{ runner.temp }}/dist\n"));
        assert!(publish.contains("          path: ${{ runner.temp }}/publisher\n"));
        // The hash of the job that built it is what the publisher is checked against, before it runs.
        let at = |name: &str| {
            publish
                .find(&format!("- name: {name}"))
                .unwrap_or_else(|| panic!("no step {name}"))
        };
        assert!(at(HASH) < at(PUBLISH), "check the publisher, then publish");
        let hashing = step(&publish, HASH);
        assert!(
            hashing.env().contains(&(
                "PUBLISHER_SHA256".to_string(),
                "${{ needs.publisher.outputs.sha256 }}".to_string()
            )),
            "{:?}",
            hashing.env()
        );
        let running = step(&publish, PUBLISH);
        assert!(
            running
                .script()
                .contains(&format!("\"{PUBLISHER}\" release publish ")),
            "{PUBLISH} runs another binary, or another command"
        );
        assert_eq!(
            running.field("working-directory").as_deref(),
            Some("${{ runner.temp }}/dist"),
            "{PUBLISH} works where the release's files are"
        );
        assert!(
            live(&publish)
                .lines()
                .all(|line| !line.contains("cf-publish ")
                    || line.contains(PUBLISHER)
                    || line.contains("name: cf-publish")),
            "a run of cf-publish that is not the downloaded one"
        );
    }

    #[test]
    fn builds_cf_publish_without_the_tests_kit_so_no_key_but_the_update_key_is_taken() {
        // The tests' kit (`test-support`) is what reads CF_PUBLISH_TEST_KEY and
        // CF_PUBLISH_TEST_MANIFEST: no build of a workflow's turns it on, by a feature named or by
        // every feature.
        for (file, count, what) in [
            (
                "release.yml",
                3,
                "the Mac job's and the two publisher jobs'",
            ),
            ("feeds.yml", 1, "the publisher job's"),
            ("ci.yml", 1, "the step that keeps the publisher's plan"),
        ] {
            let text = read(file);
            let builds: Vec<&str> = text
                .lines()
                .filter(|line| line.contains("cargo build") && line.contains("cf-publish"))
                .collect();
            assert_eq!(builds.len(), count, "{file}: {what}: {builds:?}");
            for line in builds {
                assert!(
                    line.trim_end()
                        .ends_with("cargo build --release --locked -p cf-publish"),
                    "{file}: {line}"
                );
            }
            for word in [
                "test-support",
                "all-features",
                "CF_PUBLISH_TEST_KEY",
                "CF_PUBLISH_TEST_MANIFEST",
            ] {
                assert!(!text.contains(word), "{file}: {word}");
            }
        }
    }

    #[test]
    fn builds_the_publisher_where_no_secret_is() {
        // The publisher the publish job runs (Linux), the one the sign job runs (macOS), and the
        // one the Feeds workflow runs.
        for (file, name, building_step, artifact) in [
            ("release.yml", "publisher", BUILD_PUBLISHER, "cf-publish"),
            (
                "release.yml",
                "publisher-macos",
                "Build cf-publish for macOS, and say what it hashes to",
                "cf-publish-macos",
            ),
            ("feeds.yml", "publisher", BUILD_PUBLISHER, "cf-publish"),
        ] {
            let publisher = job(&read(file), name);
            assert!(
                publisher.contains("    permissions:\n      contents: read\n"),
                "{file}: {name} reads the tree and nothing more"
            );
            assert_eq!(
                permissions_of(&publisher),
                ["contents: read"],
                "{file}: {name}"
            );
            for word in [
                "secrets.",
                "GH_TOKEN",
                "github.token",
                "environment:",
                "contents: write",
                "id-token",
            ] {
                assert!(!publisher.contains(word), "{file}: {name} holds {word}");
            }
            for line in publisher.lines().filter(|line| line.contains("uses:")) {
                assert!(
                    line.contains("uses: actions/"),
                    "{file}: a third-party action builds what runs under the token: {line}"
                );
            }
            let checkout = publisher
                .split("- uses: actions/checkout")
                .nth(1)
                .expect("a checkout");
            assert!(
                checkout
                    .lines()
                    .take(4)
                    .any(|line| line.trim() == "persist-credentials: false"),
                "{file}: the checkout leaves no credential behind"
            );
            let building = step(&publisher, building_step);
            assert!(building
                .script()
                .contains("cargo build --release --locked -p cf-publish"));
            assert!(building
                .script()
                .contains("shasum -a 256 app/src-tauri/target/release/cf-publish"));
            assert!(building.script().contains("\"$GITHUB_OUTPUT\""));
            assert_eq!(building.field("id").as_deref(), Some("build"));
            assert!(publisher.contains("      sha256: ${{ steps.build.outputs.sha256 }}\n"));
            assert!(publisher.contains(&format!("          name: {artifact}\n")));
            assert!(publisher.contains("          path: app/src-tauri/target/release/cf-publish\n"));
        }
        // In the release workflow it runs on a hand run too: that is the trial of its build, its
        // hash and its upload.
        for name in ["publisher", "publisher-macos"] {
            assert!(
                job_key(&job(&read("release.yml"), name), "if").is_none(),
                "{name} runs on a hand run too"
            );
        }
        // The sign job runs the macOS one, held to that job's hash.
        let sign = job(&read("release.yml"), "sign");
        assert!(sign.contains("          name: cf-publish-macos\n"));
        assert!(sign.contains("BUILT_SHA256: ${{ needs.publisher-macos.outputs.sha256 }}"));
    }

    #[test]
    fn gives_the_write_token_to_the_step_that_publishes_the_versioned_release_and_to_no_other() {
        let text = read("release.yml");
        let publish = job(&text, "publish");
        assert!(
            !publish.contains("\n    env:"),
            "the token is not the job's"
        );
        assert_eq!(permissions_of(&publish), ["contents: write"]);
        // In the publish job the token reaches one step, the one that runs `release publish`.
        let holding: Vec<String> = steps(&publish)
            .iter()
            .filter(|step| step.text().contains("GH_TOKEN"))
            .map(|step| step.name())
            .collect();
        assert_eq!(holding, [PUBLISH]);
        let env = step(&publish, PUBLISH).env();
        for (variable, value) in [
            ("GH_TOKEN", "${{ github.token }}"),
            ("GH_REPO", "${{ github.repository }}"),
        ] {
            assert!(
                env.contains(&(variable.to_string(), value.to_string())),
                "{PUBLISH} lacks {variable}: {env:?}"
            );
        }
        // The write permission is the publish job's alone; the workflow's own, which every other
        // job has, reads. The gate's token reads CI's runs (tests/release_tool.rs holds its
        // step), and the Mac job's reads the feeds (its step that asks them).
        let top = text.split("\njobs:\n").next().unwrap();
        assert!(
            top.contains("\npermissions:\n  contents: read\n"),
            "the workflow's token writes"
        );
        assert_eq!(
            live(&text).matches("contents: write").count(),
            1,
            "the write permission is one job's"
        );
        let mac = job(&text, "mac");
        assert!(
            !mac.contains("\n    permissions:"),
            "the Mac job asks for another token than the workflow's"
        );
        let holders: Vec<String> = steps(&text)
            .iter()
            .filter(|step| step.text().contains("GH_TOKEN"))
            .map(|step| step.name())
            .collect();
        assert_eq!(
            holders,
            [OFFER, CI_PASSED, PUBLISH],
            "the token is in another step, or one fewer"
        );
        for word in ["GH_REPO:", "github.repository }}"] {
            assert_eq!(
                live(&text).matches(word).count(),
                3,
                "{word} is in some other place, or one fewer"
            );
        }
    }

    #[test]
    fn writes_no_feed_from_a_tag_the_publish_job_publishes_the_versioned_release_and_stops() {
        let text = read("release.yml");
        let publish = job(&text, "publish");
        // The publisher's last step is the one that publishes; nothing after it reads or moves a
        // feed.
        let all = steps(&publish);
        assert_eq!(all.last().map(|step| step.name()).as_deref(), Some(PUBLISH));
        let script = step(&publish, PUBLISH).script();
        assert_eq!(
            script
                .lines()
                .filter(|line| line.contains(PUBLISHER))
                .count(),
            1,
            "{script}"
        );
        assert!(
            script.contains(&format!(
                "\"{PUBLISHER}\" release publish --dir . --tag \"$GITHUB_REF_NAME\""
            )),
            "{script}"
        );
        assert!(!live(&publish).contains("feeds "), "{publish}");
        // Nowhere in the workflow does a command that writes a feed run with the write token: the
        // one feeds command is the Mac job's, a dry run on a built latest.json, under the token
        // that reads.
        for line in live(&text).lines() {
            for command in WRITING {
                if line.contains(&format!("cf-publish {command}")) {
                    assert_eq!(command, "feeds offer", "{line}");
                    assert!(line.contains("--dry-run"), "{line}");
                }
            }
            assert!(!line.contains("feeds prove"), "{line}");
        }
        assert!(live(&publish)
            .lines()
            .all(|line| !WRITING.iter().any(|command| line.contains(command))));
    }

    #[test]
    fn names_no_feed_of_the_releases_kind_that_is_gone() {
        for file in files() {
            assert!(!read(&file).contains("feed2-"), "{file}");
        }
    }
}

mod the_mac_job {
    use super::*;

    #[test]
    fn asks_the_feeds_whether_they_would_take_the_build_as_a_dry_run_on_the_latest_json_it_made() {
        let mac = job(&read("release.yml"), "mac");
        let asking = step(&mac, OFFER);
        let script = asking.script();
        assert!(
            script.contains(
                "app/src-tauri/target/release/cf-publish feeds offer --tag \"v$version\" --dry-run \\\n  --latest \"$RUNNER_TEMP/release/latest.json\""
            ),
            "{script}"
        );
        assert!(
            script.contains("version=$(node -p \"require('./package.json').version\")"),
            "{script}"
        );
        // The latest.json it reads is the one the notes step makes.
        let notes = step(&mac, NOTES).script();
        assert!(notes.contains("out=\"$RUNNER_TEMP/release\""), "{notes}");
        assert!(notes.contains("--output \"$out/latest.json\""), "{notes}");
        assert!(
            !notes.contains("cf-publish"),
            "the notes step asks the feeds"
        );
        // A tag's run is failed by a refusal; a hand run is told.
        assert!(
            script.contains("if [ \"$GITHUB_EVENT_NAME\" = push ]; then exit \"$status\"; fi"),
            "{script}"
        );
        assert!(script.contains("::warning::a tag of v$version would be refused"));
        // The token reads (the workflow's `contents: read`), and the step holds nothing else.
        assert_eq!(
            asking.env(),
            [
                ("GH_TOKEN".to_string(), "${{ github.token }}".to_string()),
                (
                    "GH_REPO".to_string(),
                    "${{ github.repository }}".to_string()
                ),
            ]
        );
    }

    #[test]
    fn asks_once_the_build_is_made_and_before_its_files_are_listed_for_the_jobs_after_it() {
        let mac = job(&read("release.yml"), "mac");
        let names: Vec<String> = steps(&mac).iter().map(|step| step.name()).collect();
        let at = |name: &str| {
            names
                .iter()
                .position(|it| it == name)
                .unwrap_or_else(|| panic!("no step {name}: {names:?}"))
        };
        assert_eq!(at(ARCHIVE), at(NOTES) + 1, "{names:?}");
        assert_eq!(at(OFFER), at(ARCHIVE) + 1, "{names:?}");
        assert!(at(OFFER) < at("What the Mac's files hash to"), "{names:?}");
        // One question of the feeds in the job: the early one and the plan are one.
        let asking: Vec<String> = steps(&mac)
            .iter()
            .filter(|step| step.text().contains("cf-publish feeds"))
            .map(|step| step.name())
            .collect();
        assert_eq!(asking, [OFFER], "{names:?}");
    }

    #[test]
    fn holds_the_archive_to_the_publishers_check_in_the_trial_that_builds_it_and_for_a_tag_alike() {
        let mac = job(&read("release.yml"), "mac");
        let checking = step(&mac, ARCHIVE);
        let text = checking.text();
        assert!(
            text.contains("release check-archive")
                && text.contains("--archive")
                && text.contains("--latest"),
            "{text}"
        );
        // Neither a tag nor a trial skips it, and it needs no token.
        assert!(checking.field("if").is_none(), "{text}");
        assert!(!text.contains("GH_TOKEN"), "{text}");
    }

    #[test]
    fn builds_the_rule_in_the_mac_job_before_it_asks_it_in_a_step_that_holds_no_secret_and_calls_it_by_its_path(
    ) {
        let mac = job(&read("release.yml"), "mac");
        let building = step(&mac, BUILD_RULE);
        assert!(building
            .script()
            .contains("cargo build --release --locked -p cf-publish"));
        assert!(!building.text().contains("env:") && !building.text().contains("secrets."));
        let lines: Vec<&str> = mac.lines().collect();
        let at = |text: &str| lines.iter().position(|line| line.contains(text));
        assert!(at(&format!("name: {BUILD_RULE}")) < at(&format!("name: {OFFER}")));
        let asking = step(&mac, OFFER);
        assert!(
            asking
                .script()
                .contains("app/src-tauri/target/release/cf-publish feeds offer "),
            "{OFFER} does not call the built cf-publish by its path"
        );
        assert!(!asking.text().contains("secrets."));
        assert!(
            !live(&mac).contains("app/scripts/feeds")
                && !live(&mac).contains("app/scripts/publish"),
            "the Mac job still asks a script of the feeds"
        );
    }
}

mod the_feeds_workflow {
    use super::*;

    fn feeds() -> String {
        read("feeds.yml")
    }

    /// The inputs of its `workflow_dispatch`, each with its lines.
    fn inputs() -> Vec<(String, Vec<String>)> {
        let text = feeds();
        let rest = text
            .split("\n    inputs:\n")
            .nth(1)
            .expect("the workflow takes inputs");
        let mut found: Vec<(String, Vec<String>)> = Vec::new();
        for line in rest.lines() {
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            if !line.starts_with("      ") {
                break;
            }
            if let Some(name) = line
                .strip_prefix("      ")
                .filter(|rest| !rest.starts_with(' '))
                .and_then(|rest| rest.strip_suffix(':'))
            {
                found.push((name.to_string(), Vec::new()));
            } else if let Some((_, lines)) = found.last_mut() {
                lines.push(line.trim().to_string());
            }
        }
        found
    }

    #[test]
    fn is_the_workflow_named_feeds_started_by_hand_alone_with_the_inputs_of_its_operations() {
        let text = feeds();
        assert!(text.contains("\nname: Feeds\n"), "the name others follow");
        // The events it runs on: the keys of `on:`, two spaces in.
        let on: Vec<&str> = text
            .split("\non:\n")
            .nth(1)
            .expect("it says when it runs")
            .lines()
            .take_while(|line| line.is_empty() || line.starts_with("  "))
            .filter(|line| !line.starts_with("   ") && !line.trim().is_empty())
            .collect();
        assert_eq!(on, ["  workflow_dispatch:"]);
        let inputs = inputs();
        let names: Vec<&str> = inputs.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "operation",
                "tag",
                "channel",
                "alpha_from",
                "stable_from",
                "dry_run"
            ]
        );
        let of = |name: &str| {
            inputs
                .iter()
                .find(|(it, _)| it == name)
                .map(|(_, lines)| lines.clone())
                .unwrap()
        };
        let operation = of("operation");
        assert!(
            operation.contains(&"type: choice".to_string()),
            "{operation:?}"
        );
        assert!(
            operation.contains(&"options: [init, offer, freeze, close, prove]".to_string()),
            "{operation:?}"
        );
        // Left as it is, a run writes nothing.
        assert!(
            operation.contains(&"default: prove".to_string()),
            "{operation:?}"
        );
        let dry = of("dry_run");
        assert!(dry.contains(&"type: boolean".to_string()), "{dry:?}");
        assert!(dry.contains(&"default: true".to_string()), "{dry:?}");
        for name in ["tag", "channel", "alpha_from", "stable_from"] {
            assert!(of(name).contains(&"type: string".to_string()), "{name}");
        }
    }

    #[test]
    fn runs_on_main_alone() {
        let text = feeds();
        // The gate refuses any other ref, as its first step: a run on another branch or a tag is
        // red, and nothing after it runs (tests/release_steps.rs runs the step).
        let gate = job(&text, "gate");
        let first = steps(&gate).into_iter().next().expect("the gate has steps");
        assert_eq!(first.name(), ON_MAIN);
        let script = first.script();
        assert!(
            script.contains("if [ \"$GITHUB_REF\" != refs/heads/main ]; then"),
            "{script}"
        );
        assert!(script.contains("exit 1"), "{script}");
        // And the jobs after it are not even started there.
        for name in ["publisher", "feeds"] {
            assert_eq!(
                job_key(&job(&text, name), "if").as_deref(),
                Some("github.ref == 'refs/heads/main'"),
                "{name}"
            );
        }
        assert_eq!(
            job_key(&job(&text, "feeds"), "needs").as_deref(),
            Some("[gate, publisher]")
        );
    }

    #[test]
    fn runs_one_at_a_time_and_never_cancels_a_run_in_progress() {
        let text = feeds();
        assert!(
            text.contains("\nconcurrency:\n  group: feeds\n  cancel-in-progress: false\n"),
            "{text}"
        );
        assert_eq!(live(&text).matches("cancel-in-progress").count(), 1);
    }

    #[test]
    fn moves_nothing_unless_ci_passed_the_commit_asked_with_no_event_that_would_only_tell() {
        let gate = job(&feeds(), "gate");
        let asking = step(&gate, CI_PASSED);
        let script = asking.script();
        assert!(
            script.starts_with(
                "app/src-tauri/target/release/cf-release ci-passed --github \"$GITHUB_REPOSITORY\""
            ),
            "{script}"
        );
        assert!(script.contains("--commit \"$GITHUB_SHA\""), "{script}");
        // `--event` other than a push only tells a refusal: here none is given, so a commit CI
        // has not passed fails the gate.
        assert!(!script.contains("--event"), "{script}");
        assert_eq!(
            asking.env(),
            [("GH_TOKEN".to_string(), "${{ github.token }}".to_string())]
        );
        assert_eq!(permissions_of(&gate), ["actions: read", "contents: read"]);
        assert!(gate.contains("persist-credentials: false"), "{gate}");
        assert!(!gate.contains("secrets.") && !gate.contains("environment:"));
        let names: Vec<String> = steps(&gate).iter().map(|step| step.name()).collect();
        let at = |name: &str| names.iter().position(|it| it == name).unwrap();
        assert!(at("Build the release tool") < at(CI_PASSED), "{names:?}");
        assert!(step(&gate, "Build the release tool")
            .script()
            .contains("cargo build --release --locked -p cf-release"));
    }

    #[test]
    fn runs_the_operation_with_the_binary_that_was_built_and_nothing_of_the_tree() {
        let feeds = job(&feeds(), "feeds");
        for word in ["actions/checkout", "actions/setup-node", "npm ", "cargo "] {
            assert!(!live(&feeds).contains(word), "the feeds job runs {word}");
        }
        for line in feeds.lines().filter(|line| line.contains("uses:")) {
            assert!(line.contains("uses: actions/download-artifact@"), "{line}");
        }
        assert!(feeds.contains("          name: cf-publish\n"));
        assert!(feeds.contains("          path: ${{ runner.temp }}/publisher\n"));
        let names: Vec<String> = steps(&feeds).iter().map(|step| step.name()).collect();
        let at = |name: &str| names.iter().position(|it| it == name).unwrap();
        assert!(at(HASH) < at(OPERATION), "{names:?}");
        assert_eq!(names.last().map(String::as_str), Some(OPERATION));
        assert!(step(&feeds, HASH).env().contains(&(
            "PUBLISHER_SHA256".to_string(),
            "${{ needs.publisher.outputs.sha256 }}".to_string()
        )));
        // The hash is checked as the release's publish job checks its own.
        assert_eq!(
            step(&feeds, HASH).script(),
            step(&job(&read("release.yml"), "publish"), HASH).script()
        );
        let script = step(&feeds, OPERATION).script();
        assert!(
            script.contains(&format!("\"{PUBLISHER}\" feeds \"$OPERATION\" ")),
            "{script}"
        );
        assert!(
            live(&feeds)
                .lines()
                .all(|line| !line.contains("cf-publish ")
                    || line.contains(PUBLISHER)
                    || line.contains("name: cf-publish")),
            "a run of cf-publish that is not the downloaded one"
        );
    }

    #[test]
    fn gives_the_write_token_to_the_one_step_that_runs_the_operation_and_the_inputs_as_variables() {
        let text = feeds();
        let top = text.split("\njobs:\n").next().unwrap();
        assert!(top.contains("\npermissions:\n  contents: read\n"));
        let feeds = job(&text, "feeds");
        assert_eq!(permissions_of(&feeds), ["contents: write"]);
        assert_eq!(live(&text).matches("contents: write").count(), 1);
        assert!(!feeds.contains("\n    env:"), "the token is not the job's");
        let holders: Vec<String> = steps(&text)
            .iter()
            .filter(|step| step.text().contains("GH_TOKEN"))
            .map(|step| step.name())
            .collect();
        assert_eq!(holders, [CI_PASSED, OPERATION]);
        let running = step(&feeds, OPERATION);
        let env = running.env();
        for (variable, value) in [
            ("GH_TOKEN", "${{ github.token }}"),
            ("GH_REPO", "${{ github.repository }}"),
            ("OPERATION", "${{ inputs.operation }}"),
            ("TAG", "${{ inputs.tag }}"),
            ("CHANNEL", "${{ inputs.channel }}"),
            ("ALPHA_FROM", "${{ inputs.alpha_from }}"),
            ("STABLE_FROM", "${{ inputs.stable_from }}"),
            ("DRY_RUN", "${{ inputs.dry_run }}"),
        ] {
            assert!(
                env.contains(&(variable.to_string(), value.to_string())),
                "{variable}: {env:?}"
            );
        }
        // No input is written into the script, where its text would be code.
        let script = running.script();
        assert!(!script.contains("${{"), "{script}");
        for (flag, variable) in [
            ("--tag", "\"$TAG\""),
            ("--channel", "\"$CHANNEL\""),
            ("--alpha-from", "\"$ALPHA_FROM\""),
            ("--stable-from", "\"$STABLE_FROM\""),
        ] {
            assert!(
                script.contains(&format!("{flag} {variable}")),
                "{flag}: {script}"
            );
        }
        assert!(
            script.contains("if [ \"$DRY_RUN\" = true ]; then args+=(--dry-run); fi"),
            "{script}"
        );
        // The plan, and what was written, is the run's summary.
        assert!(script.contains(">> \"$GITHUB_STEP_SUMMARY\""), "{script}");
    }

    #[test]
    fn names_its_dry_runs_so_that_what_follows_a_feeds_run_can_tell_them() {
        let text = feeds();
        let name = text
            .lines()
            .find_map(|line| line.strip_prefix("run-name: "))
            .expect("the run says what it is");
        assert!(name.starts_with("Feeds ${{ inputs.operation }}"), "{name}");
        assert!(
            name.ends_with("${{ inputs.dry_run && ' (dry run)' || '' }}"),
            "{name}"
        );
    }
}

mod what_follows_the_feeds {
    use super::*;

    #[test]
    fn the_installers_real_install_follows_a_feeds_run_not_a_release_run() {
        let text = read("installers.yml");
        let on = text.split("\non:\n").nth(1).expect("it says when it runs");
        let followed = on
            .split("  workflow_run:\n")
            .nth(1)
            .expect("it follows a workflow")
            .lines()
            .find_map(|line| line.strip_prefix("    workflows: "))
            .expect("the workflows it follows");
        assert_eq!(followed, "[Feeds]");
        assert!(!live(&text).contains("[Release]"));
    }
}

mod the_plan_ci_keeps {
    use super::*;

    #[test]
    fn is_this_commits_own_publisher_s_answer_kept_as_an_artifact_by_a_job_the_gate_waits_for() {
        let ci = read("ci.yml");
        let job_text = job(&ci, "platform-free");
        assert_eq!(
            job_key(&job_text, "runs-on").as_deref(),
            Some("ubuntu-latest")
        );
        let describing = step(&job_text, DESCRIBE);
        let script = describing.script();
        assert!(
            script.contains("cargo build --release --locked -p cf-publish"),
            "{script}"
        );
        assert!(
            script.contains(
                "app/src-tauri/target/release/cf-publish release describe \\\n  --tag \"v$(node -p \"require('./package.json').version\")\" > \"$RUNNER_TEMP/publisher-plan.json\""
            ),
            "{script}"
        );
        assert!(!describing.text().contains("secrets.") && !describing.text().contains("GH_TOKEN"));
        // Kept by name, from where the step wrote it, and a run that wrote none fails.
        let all = steps(&job_text);
        let at = all.iter().position(|step| step.name() == DESCRIBE).unwrap();
        let upload = all[at + 1].text();
        assert!(
            upload.contains(
                "uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9 # v7.0.2"
            ),
            "pinned as CI's other uploads are: {upload}"
        );
        for line in [
            "          name: publisher-plan.json",
            "          path: ${{ runner.temp }}/publisher-plan.json",
            "          if-no-files-found: error",
        ] {
            assert!(upload.lines().any(|it| it == line), "{line}: {upload}");
        }
        assert!(!upload.contains("if:"), "kept only for some runs: {upload}");
        // The gate CI's green is read from waits for the job.
        let needs = job_key(&job(&ci, "gate"), "needs").unwrap();
        assert!(needs.contains("platform-free"), "{needs}");
    }
}
