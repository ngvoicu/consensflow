//! The suites that run against the native `cf`. They are Rust's (landings S8
//! and S9): the tests of `crates/cf-e2e`, which builds the `cf` and the pane
//! host they run, so a command here has nothing to build first and hands its
//! arguments to `cargo test`: the CLI's (`cli`), the daemon's as a process
//! (`daemon`), the rig's, with the daemon and the pane host in real terminals
//! (`rig`), the regressions (`regressions`: the rig's, one case for each bug the
//! owner hit in real use), and the daemon under load (`load`, which is ignored
//! unless asked for). `test daemons` runs the first three together, for a person
//! and for the gate; CI runs it in two steps, each with a limit of its own: the
//! daemon's and the rig's (`test daemon-and-rig`), and the regressions. CI runs
//! `test daemons` in shards, a part of its cases on each of several runners
//! at once ([`shard`], named by its variable `CF_TEST_SHARD`). The live tests are ignored too, and what they run is the machine's own
//! harness on its own login, which spends real quota: they are no part of
//! `check`, and a person asks for each by name, by [`crate::live`]'s one
//! command. The packaged smoke (`smoke`) is a test of the same crate, ignored
//! the same way, and is run by its own command, [`crate::smoke`], which takes
//! the app to run it on.

mod shard;

use std::ffi::OsString;

use crate::context::Context;
use crate::dispatch::{Command, Console, Failure, Run};
use crate::process::{self, Invocation};

pub const COMMANDS: &[Command] = &[
    Command {
        words: &["test", "daemons"],
        about: "Run the daemon suites, the rig's and the regressions (the daemon, rig and regressions tests of cf-e2e) against the native daemon, built for them",
        usage: "[cargo test arguments: --offline, or a test's name, or -- and libtest's]",
        run: Run::Native(daemons),
    },
    Command {
        words: &["test", "daemon-and-rig"],
        about: "Run the daemon suites without the regressions (the daemon and rig tests of cf-e2e) against the native daemon, built for them: the part of `test daemons` that CI runs beside `test regressions`",
        usage: "[cargo test arguments: --offline, or a test's name, or -- and libtest's]",
        run: Run::Native(daemon_and_rig),
    },
    Command {
        words: &["test", "integration"],
        about: "Run the rig's suites (the rig and regressions tests of cf-e2e): the daemon and the pane host in real terminals, with stand-in agents in the windows",
        usage: "[cargo test arguments: --offline, or a test's name, or -- and libtest's]",
        run: Run::Native(integration),
    },
    Command {
        words: &["test", "regressions"],
        about: "Run the regressions (the regressions test of cf-e2e): a case for each bug the owner hit in real use, on the rig, asserting what the owner should have seen",
        usage: "[cargo test arguments: --offline, or a test's name, or -- and libtest's]",
        run: Run::Native(regressions),
    },
    Command {
        words: &["test", "clis"],
        about: "Run the CLI suites (the cli test of cf-e2e) against the native cf, built for them",
        usage: "[cargo test arguments: --offline, or -- and a test's name]",
        run: Run::Native(clis),
    },
    Command {
        words: &["test", "load"],
        about: "Run the daemon under load (the load test of cf-e2e, which cargo test ignores unless asked)",
        usage: "[cargo test arguments: --offline, or -- and libtest's; CONSENSFLOW_LOAD_PROJECTS, _WAVES and _TASKS set the size]",
        run: Run::Native(load),
    },
];

/// A set of the tests of `cf-e2e`: which test files, which cases of them, and
/// whether they are the ones `cargo test` ignores.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Suite {
    /// The test files, by name: `cargo test --test <name>` for each.
    tests: &'static [&'static str],
    /// The cases, by the start of their names, when not all of the files'.
    filter: Option<&'static str>,
    /// Whether the cases are the ignored ones, which run only when asked.
    ignored: bool,
}

const DAEMONS: Suite = Suite {
    tests: &["daemon", "rig", "regressions"],
    filter: None,
    ignored: false,
};
const DAEMON_AND_RIG: Suite = Suite {
    tests: &["daemon", "rig"],
    filter: None,
    ignored: false,
};
const INTEGRATION: Suite = Suite {
    tests: &["rig", "regressions"],
    filter: None,
    ignored: false,
};
const REGRESSIONS: Suite = Suite {
    tests: &["regressions"],
    filter: None,
    ignored: false,
};
const CLIS: Suite = Suite {
    tests: &["cli"],
    filter: None,
    ignored: false,
};
const LOAD: Suite = Suite {
    tests: &["load"],
    filter: None,
    ignored: true,
};
/// The packaged smoke (`smoke`'s command): the one case of the smoke test, which
/// runs on a built app and which `cargo test` ignores for there being none.
pub(crate) const SMOKE: Suite = Suite {
    tests: &["smoke"],
    filter: None,
    ignored: true,
};

/// The suite `cargo xtask test <name>` runs, by its name: the plants run its
/// `cargo test` under nextest.
pub(crate) fn named(name: &str) -> Option<Suite> {
    match name {
        "daemons" => Some(DAEMONS),
        "daemon-and-rig" => Some(DAEMON_AND_RIG),
        "integration" => Some(INTEGRATION),
        "regressions" => Some(REGRESSIONS),
        "clis" => Some(CLIS),
        "load" => Some(LOAD),
        _ => None,
    }
}

fn daemons(context: &Context, args: &[OsString], console: &mut Console) -> Result<i32, Failure> {
    run(context, DAEMONS, args, console)
}

fn daemon_and_rig(
    context: &Context,
    args: &[OsString],
    console: &mut Console,
) -> Result<i32, Failure> {
    run(context, DAEMON_AND_RIG, args, console)
}

fn integration(
    context: &Context,
    args: &[OsString],
    console: &mut Console,
) -> Result<i32, Failure> {
    run(context, INTEGRATION, args, console)
}

fn regressions(
    context: &Context,
    args: &[OsString],
    console: &mut Console,
) -> Result<i32, Failure> {
    run(context, REGRESSIONS, args, console)
}

fn clis(context: &Context, args: &[OsString], console: &mut Console) -> Result<i32, Failure> {
    run(context, CLIS, args, console)
}

fn load(context: &Context, args: &[OsString], console: &mut Console) -> Result<i32, Failure> {
    run(context, LOAD, args, console)
}

/// Runs `suite` with `args`: whole, or the shard [`shard::SHARD`] names.
fn run(
    context: &Context,
    suite: Suite,
    args: &[OsString],
    console: &mut Console,
) -> Result<i32, Failure> {
    if let Some(named) = context.env.text(shard::SHARD) {
        let shard = shard::Shard::parse(named)?;
        return shard::run(context, suite, shard, args, console);
    }
    Ok(process::run(
        &cargo_test(context, suite, args),
        &context.env,
    )?)
}

/// `cargo test -p cf-e2e --test <file>…` from the checkout's root, with the
/// suite's cases named, followed by the arguments as they came. For the
/// ignored cases, `--ignored` is among the arguments for the test program: after
/// the `--` the caller gave, or after one this puts.
pub(crate) fn cargo_test(context: &Context, suite: Suite, args: &[OsString]) -> Invocation {
    let mut given: Vec<OsString> = args.to_vec();
    if suite.ignored {
        match given.iter().position(|word| word == "--") {
            Some(at) => given.insert(at + 1, "--ignored".into()),
            None => given.extend(["--".into(), "--ignored".into()]),
        }
    }
    let mut invocation = Invocation::new("cargo", &context.root).args(["test", "-p", "cf-e2e"]);
    for test in suite.tests {
        invocation = invocation.args(["--test", test]);
    }
    if let Some(filter) = suite.filter {
        invocation = invocation.arg(filter);
    }
    invocation.args(given)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::fs;
    use std::path::{Path, PathBuf};

    use cf_base::env::Env;

    fn context() -> Context {
        Context {
            root: PathBuf::from("checkout"),
            env: Env::default(),
        }
    }

    /// The line a suite runs as, given `words`, from the checkout's root with
    /// no variable of its own.
    fn line(suite: Suite, words: &[&str]) -> String {
        let args: Vec<OsString> = words.iter().map(OsString::from).collect();
        let invocation = cargo_test(&context(), suite, &args);
        assert_eq!(invocation.cwd, Path::new("checkout"));
        assert!(invocation.vars.is_empty());
        invocation.display()
    }

    #[test]
    fn every_suite_runs_in_rust_and_is_no_script() {
        for words in [
            ["test", "daemons"],
            ["test", "daemon-and-rig"],
            ["test", "integration"],
            ["test", "regressions"],
            ["test", "clis"],
            ["test", "load"],
        ] {
            let command = COMMANDS.iter().find(|command| command.words == words);
            assert!(
                matches!(command.map(|c| &c.run), Some(Run::Native(_))),
                "{words:?}"
            );
        }
    }

    #[test]
    fn every_suite_is_named_by_its_command_s_word_and_no_other_word_names_one() {
        let words: Vec<&str> = COMMANDS
            .iter()
            .filter_map(|command| match command.words {
                ["test", name] => Some(*name),
                _ => None,
            })
            .collect();
        assert_eq!(words.len(), COMMANDS.len());
        let suites = [
            DAEMONS,
            DAEMON_AND_RIG,
            INTEGRATION,
            REGRESSIONS,
            CLIS,
            LOAD,
        ];
        assert_eq!(words.len(), suites.len());
        for (word, suite) in words.iter().zip(suites) {
            assert_eq!(named(word), Some(suite), "{word}");
        }
        assert_eq!(named("smoke"), None);
        assert_eq!(named("daemon"), None);
    }

    #[test]
    fn the_cli_suite_is_the_cli_test_of_cf_e2e_with_the_arguments_after_it_as_they_came() {
        assert_eq!(line(CLIS, &[]), "cargo test -p cf-e2e --test cli");
        assert_eq!(
            line(CLIS, &["--offline"]),
            "cargo test -p cf-e2e --test cli --offline"
        );
        assert_eq!(
            line(
                CLIS,
                &["--", "adds_lists_edits_and_removes_an_agent", "--nocapture"]
            ),
            "cargo test -p cf-e2e --test cli -- adds_lists_edits_and_removes_an_agent --nocapture"
        );
    }

    #[test]
    fn the_daemon_suites_are_the_daemon_rig_and_regressions_tests_and_the_integration_suites_the_rigs(
    ) {
        assert_eq!(
            line(DAEMONS, &[]),
            "cargo test -p cf-e2e --test daemon --test rig --test regressions"
        );
        assert_eq!(
            line(DAEMONS, &["--offline", "core_slice::"]),
            "cargo test -p cf-e2e --test daemon --test rig --test regressions --offline core_slice::"
        );
        // CI runs the daemons in two steps with a limit each, and this is the first: all of them but the regressions.
        assert_eq!(
            line(DAEMON_AND_RIG, &[]),
            "cargo test -p cf-e2e --test daemon --test rig"
        );
        assert_eq!(
            line(DAEMON_AND_RIG, &["--offline", "--", "--nocapture"]),
            "cargo test -p cf-e2e --test daemon --test rig --offline -- --nocapture"
        );
        // The regressions are rig cases, one for each bug the owner met: wherever the rig runs, they do.
        assert_eq!(
            line(INTEGRATION, &[]),
            "cargo test -p cf-e2e --test rig --test regressions"
        );
        assert_eq!(
            line(INTEGRATION, &["--", "--nocapture"]),
            "cargo test -p cf-e2e --test rig --test regressions -- --nocapture"
        );
    }

    #[test]
    fn the_regressions_suite_is_the_regressions_test_of_cf_e2e_and_no_other() {
        assert_eq!(
            line(REGRESSIONS, &[]),
            "cargo test -p cf-e2e --test regressions"
        );
        assert_eq!(
            line(REGRESSIONS, &["--offline", "--", "--nocapture"]),
            "cargo test -p cf-e2e --test regressions --offline -- --nocapture"
        );
    }

    #[test]
    fn the_load_suite_asks_for_the_ignored_cases_after_the_arguments_for_cargo() {
        assert_eq!(
            line(LOAD, &[]),
            "cargo test -p cf-e2e --test load -- --ignored"
        );
        assert_eq!(
            line(LOAD, &["--offline"]),
            "cargo test -p cf-e2e --test load --offline -- --ignored"
        );
        // Words after a `--` the caller gave are the test program's: `--ignored` joins them.
        assert_eq!(
            line(LOAD, &["--", "--nocapture"]),
            "cargo test -p cf-e2e --test load -- --ignored --nocapture"
        );
    }

    #[test]
    fn no_suite_here_names_a_live_test_which_only_the_live_command_runs() {
        // Nothing that `check` or the workflows run asks for one: they are ignored,
        // and `live` is the one command that asks for the ignored.
        for suite in [
            DAEMONS,
            DAEMON_AND_RIG,
            INTEGRATION,
            REGRESSIONS,
            CLIS,
            LOAD,
            SMOKE,
        ] {
            assert!(
                suite.tests.iter().all(|test| !test.starts_with("live_")),
                "{:?}",
                suite.tests
            );
        }
    }

    /// The scripts the gate's steps run, `npm run test:<name>`, each as the suite
    /// it hands over to.
    fn suites_the_gate_runs() -> Vec<Suite> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let workflow = fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap();
        let package: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(root.join("package.json")).unwrap()).unwrap();
        workflow
            .lines()
            .filter_map(|line| line.trim().strip_prefix("- run: npm run test:"))
            .map(|script| {
                let command = package["scripts"][format!("test:{script}")]
                    .as_str()
                    .unwrap_or_else(|| panic!("ci.yml runs npm run test:{script}, which is none"));
                let name = command
                    .strip_prefix("cargo xtask test ")
                    .unwrap_or_else(|| panic!("npm run test:{script} is `{command}`"));
                named(name).unwrap_or_else(|| panic!("npm run test:{script} runs no suite"))
            })
            .collect()
    }

    /// The daemons' test files were one step of the gate and passed its limit, and
    /// are cut in two. However they are cut, between the steps each file of
    /// `test daemons` runs once: not left out of the gate, not run twice for the
    /// gate's time.
    #[test]
    fn the_steps_of_the_gate_between_them_run_each_test_file_of_the_daemons_once() {
        let run: Vec<&str> = suites_the_gate_runs()
            .iter()
            .flat_map(|suite| suite.tests.iter().copied())
            .collect();
        for file in DAEMONS.tests {
            let times = run.iter().filter(|ran| *ran == file).count();
            assert_eq!(
                times, 1,
                "ci.yml runs the {file} test {times} times: {run:?}"
            );
        }
    }

    /// The cases of every live suite that need no harness (what cargo test runs of
    /// `crates/cf-e2e/tests/live_*.rs` without `--ignored`) run in CI's checks job on
    /// both platforms (T-1161): until then no job ran them, and the local gate that did
    /// no longer lands the integrations. The programs the step names are found by
    /// running its own words over the folder, so a suite added there, or a name its
    /// pattern misses, is held here; and it asks for no ignored case, which only the
    /// `live` command runs on the real harnesses. The live matrix is the one suite it leaves
    /// out: it has a step of its own ([`ci_runs_the_live_matrix_in_a_job_of_its_own_in_two_halves_its_cases_side_by_side`]),
    /// and a suite named by both would run twice. Run where `sh` is (the words are the
    /// workflow's bash); Windows reads the same file.
    #[cfg(unix)]
    #[test]
    fn ci_runs_the_offline_cases_of_every_live_suite_on_both_platforms() {
        let jobs = jobs(&workflow());
        let (_, checks) = jobs
            .iter()
            .find(|(id, _)| id == "checks")
            .expect("ci.yml has no checks job");
        assert_eq!(listed(checks, "os"), ["macos-latest", "windows-latest"]);
        let at = checks
            .iter()
            .position(|line| line.starts_with("tests=$("))
            .unwrap_or_else(|| {
                panic!("no step of the checks job names the live suites: {checks:?}")
            });
        let enumeration = checks[at]
            .strip_prefix("tests=$(")
            .and_then(|line| line.strip_suffix(')'))
            .expect("the live suites are named by one command");
        let run = &checks[at + 1];
        assert!(
            run.starts_with("cargo test -p cf-e2e ") && run.ends_with(" $tests"),
            "the step runs the suites it names: {run}"
        );
        assert!(
            !run.contains("--ignored"),
            "the step runs no live case: {run}"
        );
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let named = process::capture(
            &Invocation::new("sh", &root).args(["-c", enumeration]),
            &Env::from_process(),
        )
        .unwrap();
        assert_eq!(named.code, 0, "{enumeration}");
        let words: Vec<&str> = named.stdout.split_whitespace().collect();
        let mut programs: Vec<&str> = words
            .chunks(2)
            .map(|pair| match pair {
                ["--test", program] => *program,
                other => panic!("the step names a program as --test <name>, not {other:?}"),
            })
            .collect();
        programs.sort_unstable();
        let mut suites: Vec<String> = fs::read_dir(root.join("crates/cf-e2e/tests"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter_map(|name| Some(name.strip_suffix(".rs")?.to_owned()))
            .filter(|name| name.starts_with("live_"))
            .collect();
        suites.sort_unstable();
        assert!(
            suites.iter().any(|suite| suite == MATRIX),
            "crates/cf-e2e/tests holds the live matrix"
        );
        suites.retain(|suite| suite != MATRIX);
        assert!(!suites.is_empty(), "crates/cf-e2e/tests holds live suites");
        assert_eq!(
            programs, suites,
            "the step names every live suite but the matrix, and only those"
        );
    }

    /// The live matrix's program, which CI runs in a job of its own.
    const MATRIX: &str = "live_matrix";

    /// The live matrix on the rig's stand-ins runs in a job of its own: on Windows in thirds,
    /// nextest's partitions of its cases by count (T-1195, T-1207: halves passed 6 minutes
    /// once the Devin and Codex seats came in), and on the Mac in one job, since GitHub runs
    /// five macOS jobs of an account at once and each part builds again (T-2475). Its 56 cases
    /// took 601 s 4 at a time on a Mac as a step of the checks job (T-1184), and 6 at a time
    /// lost two of them on Windows. Its cases take turns in one process (`cf_e2e::serial`), so
    /// the step runs them under nextest, each a process of its own and a board of its own (a
    /// home, a daemon, its ports), several at once; never the ignored cases, which are the
    /// real harnesses' and those run on request. The gate waits for the job, and no step of
    /// the checks job runs the matrix besides.
    #[test]
    fn ci_runs_the_live_matrix_in_a_job_of_its_own_each_case_once_on_each_platform() {
        let jobs = jobs(&workflow());
        let job = |id: &str| {
            jobs.iter()
                .find(|(name, _)| name == id)
                .map(|(_, lines)| lines)
                .unwrap_or_else(|| panic!("ci.yml has no {id} job"))
        };
        let matrix = job("live-matrix");
        assert_eq!(
            included(matrix),
            [
                "macos-latest, 1/1",
                "windows-latest, 1/3",
                "windows-latest, 2/3",
                "windows-latest, 3/3",
            ],
            "each part of each platform's cases once, and nothing besides"
        );
        assert!(
            !matrix
                .iter()
                .any(|line| line.starts_with("os: [") || line.starts_with("part: [")),
            "the parts are the included ones alone: {matrix:?}"
        );
        let program = format!("--test {MATRIX}");
        assert!(
            !job("checks").iter().any(|line| line.contains(&program)),
            "the checks job runs no case of the matrix besides"
        );
        assert!(
            listed(job("gate"), "needs")
                .iter()
                .any(|need| need == "live-matrix"),
            "the gate waits for the matrix"
        );
        let named: Vec<usize> = (0..matrix.len())
            .filter(|at| matrix[*at].contains(&program))
            .collect();
        let [at] = named[..] else {
            panic!("one line of the live-matrix job names {program}, not {named:?}: {matrix:?}")
        };
        let run = matrix[at]
            .strip_prefix("run: ")
            .unwrap_or_else(|| panic!("the matrix's step is one command: {}", matrix[at]));
        let words: Vec<&str> = run.split_whitespace().collect();
        assert_eq!(
            words[..5],
            ["cargo", "nextest", "run", "-p", "cf-e2e"],
            "nextest runs the matrix, a process a case: {run}"
        );
        assert!(
            words.contains(&"--no-fail-fast") && !run.contains("ignored"),
            "every case runs, and no live one: {run}"
        );
        assert!(
            run.ends_with(" --partition count:${{ matrix.part }}"),
            "each job runs its half: {run}"
        );
        let threads = words
            .iter()
            .position(|word| *word == "--test-threads")
            .and_then(|at| words.get(at + 1)?.parse::<usize>().ok())
            .unwrap_or_else(|| panic!("the step bounds how many cases run at once: {run}"));
        assert!(
            (2..=8).contains(&threads),
            "the cases run side by side, a few at once: {run}"
        );
        // A case red once on a runner runs once more, and only here: every other step is
        // strict (T-1177, m-7388).
        let retries = words
            .iter()
            .position(|word| *word == "--retries")
            .and_then(|at| words.get(at + 1).copied());
        assert_eq!(retries, Some("1"), "a red case runs once more: {run}");
        let retrying: Vec<String> = workflow()
            .lines()
            .filter(|line| line.contains("--retries") || line.contains("NEXTEST_RETRIES"))
            .map(|line| line.trim().to_owned())
            .collect();
        assert_eq!(
            retrying,
            [format!("run: {run}")],
            "no step but the matrix's runs a case again"
        );
        assert!(
            matrix[at - 1] == "- name: The live matrix on the stand-ins"
                && matrix[at + 1].starts_with("timeout-minutes: "),
            "the matrix's step is named and has a limit of its own: {:?}",
            &matrix[at - 1..=at + 1]
        );
        let installed = matrix
            .iter()
            .position(|line| line.starts_with("- run: cargo install cargo-nextest "))
            .expect("the live-matrix job installs nextest");
        assert!(installed < at, "nextest is installed before the step");
    }

    /// A suite run with the shard's variable set is that shard: a shard it cannot be is
    /// refused before anything runs, and without the variable the suite runs whole
    /// (here, in a folder that is not there, which the shard never reaches).
    #[test]
    fn the_shard_a_run_is_comes_from_its_variable() {
        let with = |value: Option<&str>| Context {
            root: PathBuf::from("no-such-checkout"),
            env: match value {
                Some(value) => Env::from_vars([(shard::SHARD, value)]),
                None => Env::default(),
            },
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut console = Console {
            out: &mut out,
            err: &mut err,
        };
        for (value, suite) in [(Some("4/3"), DAEMONS), (Some("1/2"), LOAD)] {
            assert!(
                matches!(
                    run(&with(value), suite, &[], &mut console),
                    Err(Failure::Usage(_))
                ),
                "{value:?} {suite:?}"
            );
        }
        assert!(matches!(
            run(&with(None), DAEMONS, &[], &mut console),
            Err(Failure::Process(_))
        ));
    }

    /// CI's workflow, as written.
    fn workflow() -> String {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        fs::read_to_string(root.join(".github/workflows/ci.yml")).unwrap()
    }

    /// The jobs of the workflow, by id, each with its lines.
    fn jobs(workflow: &str) -> Vec<(String, Vec<String>)> {
        let mut jobs: Vec<(String, Vec<String>)> = Vec::new();
        let mut inside = false;
        for line in workflow.lines() {
            if line.trim_start().starts_with('#') || line.trim().is_empty() {
                continue;
            }
            if !line.starts_with(' ') {
                inside = line == "jobs:";
                continue;
            }
            if !inside {
                continue;
            }
            match line.strip_prefix("  ").and_then(|id| id.strip_suffix(':')) {
                Some(id) if !id.starts_with(' ') => jobs.push((id.to_owned(), Vec::new())),
                _ => {
                    if let Some((_, lines)) = jobs.last_mut() {
                        lines.push(line.trim().to_owned());
                    }
                }
            }
        }
        jobs
    }

    /// The jobs a matrix's `include` lists, as `os, part` each, in its order.
    fn included(lines: &[String]) -> Vec<String> {
        lines
            .iter()
            .filter_map(|line| line.strip_prefix("- { os: ")?.strip_suffix(" }"))
            .map(|entry| {
                let (os, part) = entry
                    .split_once(", part: ")
                    .unwrap_or_else(|| panic!("an included job names its os and part: {entry}"));
                format!("{os}, {}", part.trim_matches('\''))
            })
            .collect()
    }

    /// The items of a flow list, `[a, 'b']`, after `key: ` in one of `lines`.
    fn listed(lines: &[String], key: &str) -> Vec<String> {
        let line = lines
            .iter()
            .find_map(|line| line.strip_prefix(&format!("{key}: [")))
            .unwrap_or_else(|| panic!("no `{key}: [` in {lines:?}"));
        line.trim_end_matches(']')
            .split(',')
            .map(|item| item.trim().trim_matches('\'').to_owned())
            .collect()
    }

    /// The daemons' suite runs in shards, and coverage rests on the shards being
    /// each of N once, `1/N` to `N/N`, on each platform, each named to the suite.
    #[test]
    fn ci_runs_the_daemons_in_each_shard_of_n_once_on_each_platform() {
        let jobs = jobs(&workflow());
        let (_, daemons) = jobs
            .iter()
            .find(|(_, lines)| {
                lines
                    .iter()
                    .any(|line| line == "- run: npm run test:daemons")
            })
            .expect("no job runs npm run test:daemons");
        let shards = listed(daemons, "shard");
        let count = shards.len();
        let each: Vec<String> = (1..=count)
            .map(|index| format!("{index}/{count}"))
            .collect();
        assert_eq!(shards, each);
        for index in 1..=count {
            assert!(shard::Shard::parse(&each[index - 1]).is_ok());
        }
        assert_eq!(listed(daemons, "os"), ["macos-latest", "windows-latest"]);
        assert!(
            daemons
                .iter()
                .any(|line| line == "CF_TEST_SHARD: ${{ matrix.shard }}"),
            "{daemons:?}"
        );
        assert_eq!(shard::SHARD, "CF_TEST_SHARD");
    }

    /// A shard says its time against its step's limit (T-836): the limit it is told is the
    /// step's own `timeout-minutes`, so that a change of either is a change of both.
    #[test]
    fn the_limit_a_shard_is_told_is_its_steps_timeout() {
        let jobs = jobs(&workflow());
        let (_, daemons) = jobs
            .iter()
            .find(|(_, lines)| {
                lines
                    .iter()
                    .any(|line| line == "- run: npm run test:daemons")
            })
            .expect("no job runs npm run test:daemons");
        let step: Vec<&String> = daemons
            .iter()
            .skip_while(|line| *line != "- run: npm run test:daemons")
            .skip(1)
            .take_while(|line| !line.starts_with("- "))
            .collect();
        let value = |key: &str| {
            step.iter()
                .find_map(|line| line.strip_prefix(&format!("{key}: ")))
                .unwrap_or_else(|| panic!("the step has no {key}: {step:?}"))
                .to_owned()
        };
        assert_eq!(value(shard::LIMIT), value("timeout-minutes"), "{step:?}");
        assert!(value("timeout-minutes").parse::<u64>().is_ok());
    }

    /// cf-publish's tests run in jobs of their own, not in the workspace's: with them
    /// the workspace's step passed its limit on both platforms (run 46297867612). All
    /// of them but the sweep run on both platforms. The sweep reads nothing of one
    /// system's and takes the longest, so it runs on Linux, where the feeds are
    /// published from, in shards: each of its big tests alone, and the rest of the
    /// file's tests in one that is said as "not those", so that a test added to the
    /// file runs there.
    #[test]
    fn ci_runs_each_of_the_publishers_tests_once_in_jobs_of_their_own() {
        let jobs = jobs(&workflow());
        let job = |id: &str| {
            jobs.iter()
                .find(|(name, _)| name == id)
                .map(|(_, lines)| lines)
                .unwrap_or_else(|| panic!("ci.yml has no {id} job"))
        };
        let has = |id: &str, line: &str| job(id).iter().any(|each| each == line);

        assert!(
            has(
                "workspace",
                "run: cargo test --workspace --exclude app --exclude cf-e2e --exclude cf-engine --exclude cf-harness --exclude cf-publish"
            ),
            "the workspace's job leaves cf-publish to its own"
        );

        assert_eq!(
            listed(job("publisher"), "os"),
            ["macos-latest", "windows-latest"]
        );
        assert!(
            has(
                "publisher",
                "run: cargo nextest run -p cf-publish --no-fail-fast -E 'not binary(bridges_sweep)'"
            ),
            "{:?}",
            job("publisher")
        );

        assert!(has("sweep", "runs-on: ubuntu-latest"));
        assert!(
            has(
                "sweep",
                "run: cargo nextest run -p cf-publish --test bridges_sweep --no-fail-fast -E '${{ matrix.filter }}'"
            ),
            "{:?}",
            job("sweep")
        );
        let filters: Vec<&str> = job("sweep")
            .iter()
            .filter_map(|line| line.strip_prefix("filter: "))
            .collect();
        let (rest, alone) = filters.split_last().expect("the sweep has shards");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let sweep =
            fs::read_to_string(root.join("tools/cf-publish/tests/bridges_sweep.rs")).unwrap();
        let named: Vec<&str> = alone
            .iter()
            .map(|filter| {
                let name = filter
                    .strip_prefix("test(=")
                    .and_then(|filter| filter.strip_suffix(')'))
                    .unwrap_or_else(|| panic!("a shard of one test says its name: {filter}"));
                assert!(
                    sweep.contains(&format!("#[test]\nfn {name}()")),
                    "the sweep has no test {name}"
                );
                name
            })
            .collect();
        assert_eq!(
            named,
            [
                "stable_bridge_before_both_alphas_every_fault_converges",
                "stable_bridge_between_the_two_alphas_every_fault_converges",
                "stable_bridge_after_both_alphas_every_fault_converges",
                "close_under_every_fault_installs_no_other_document_and_the_attended_road_converges",
            ],
            "each big test has a shard of its own"
        );
        assert_eq!(
            *rest,
            format!("not ({})", alone.join(" or ")),
            "the last shard runs every other test of the file"
        );
    }

    /// The workspace's tests on Windows open their panes' consoles with the console host
    /// the app ships, which the key tests ask for: CI puts it beside the build before
    /// them, as the Windows runner does. Without it they ran on the system's own, which
    /// made a mark typed as text the Alt key carrying it (main's CI, 2026-10-27).
    #[test]
    fn ci_puts_the_console_host_the_app_ships_beside_the_workspace_tests_on_windows() {
        let jobs = jobs(&workflow());
        let (_, workspace) = jobs
            .iter()
            .find(|(id, _)| id == "workspace")
            .expect("ci.yml has no workspace job");
        let host = workspace
            .iter()
            .position(|line| line == "run: cargo xtask conpty --into app/src-tauri/target/debug")
            .expect("the workspace job puts the console host");
        assert_eq!(
            workspace[host - 1],
            "- if: runner.os == 'Windows'",
            "on Windows only, and for every part: {workspace:?}"
        );
        for (_, at) in workspace_test_steps(workspace) {
            assert!(host < at, "the console host is there first: {workspace:?}");
        }
        assert_eq!(listed(workspace, "os"), ["macos-latest", "windows-latest"]);
    }

    /// The workspace job's `cargo test` steps: the part each is for, and where it is.
    fn workspace_test_steps(workspace: &[String]) -> Vec<(String, usize)> {
        let found: Vec<(String, usize)> = workspace
            .iter()
            .enumerate()
            .filter(|(_, line)| line.starts_with("run: cargo test "))
            .map(|(at, _)| {
                let part = workspace[at - 1]
                    .strip_prefix("- if: matrix.part == '")
                    .and_then(|rest| rest.strip_suffix('\''))
                    .unwrap_or_else(|| panic!("each test step is one part's: {workspace:?}"));
                (part.to_owned(), at)
            })
            .collect();
        assert!(!found.is_empty(), "no test step: {workspace:?}");
        found
    }

    /// The workspace's tests run in two jobs a platform (T-2475: one job ran 50 minutes, the
    /// longest of the run). Between its parts, each on each platform, every package of the
    /// workspace but the three with jobs of their own (the app, cf-e2e, cf-publish) runs once: a
    /// part names packages, and the other is the workspace without them, so that a crate
    /// added to the workspace runs in it, not in neither.
    #[test]
    fn ci_runs_each_workspace_package_in_one_part_of_the_workspace_job() {
        let jobs = jobs(&workflow());
        let (_, workspace) = jobs
            .iter()
            .find(|(id, _)| id == "workspace")
            .expect("ci.yml has no workspace job");
        let parts = listed(workspace, "part");
        let steps = workspace_test_steps(workspace);
        let mut stepped: Vec<&String> = steps.iter().map(|(part, _)| part).collect();
        stepped.sort();
        let mut named = parts.iter().collect::<Vec<_>>();
        named.sort();
        assert_eq!(
            stepped, named,
            "each part has one test step, and only parts do"
        );
        let mut picked: Vec<String> = Vec::new();
        let mut excluded: Vec<Vec<String>> = Vec::new();
        for (_, at) in &steps {
            let words: Vec<&str> = workspace[*at]["run: cargo test ".len()..]
                .split_whitespace()
                .collect();
            if words.first() == Some(&"--workspace") {
                excluded.push(
                    words[1..]
                        .chunks(2)
                        .map(|pair| match pair {
                            ["--exclude", name] => (*name).to_owned(),
                            other => panic!("the rest only excludes: {other:?}"),
                        })
                        .collect(),
                );
            } else {
                picked.extend(words.chunks(2).map(|pair| match pair {
                    ["-p", name] => (*name).to_owned(),
                    other => panic!("a part names its packages as -p NAME: {other:?}"),
                }));
            }
        }
        let [rest] = &excluded[..] else {
            panic!("one part is the workspace without the others' packages: {excluded:?}")
        };
        let mut left: Vec<String> = picked.clone();
        left.extend(["app", "cf-e2e", "cf-publish"].map(str::to_owned));
        left.sort();
        let mut rest = rest.clone();
        rest.sort();
        assert_eq!(
            rest, left,
            "the rest excludes just what the other parts run, and the three with jobs of their own"
        );
        let mut once = picked.clone();
        once.sort();
        once.dedup();
        assert_eq!(
            once.len(),
            picked.len(),
            "no package in two parts: {picked:?}"
        );
        let names = workspace_packages();
        for name in &picked {
            assert!(
                names.contains(name),
                "{name} is no package of the workspace"
            );
        }
    }

    /// The names of the workspace's packages, from the manifests its members have.
    fn workspace_packages() -> Vec<String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let manifest = fs::read_to_string(root.join("Cargo.toml")).unwrap();
        manifest
            .lines()
            .skip_while(|line| *line != "members = [")
            .skip(1)
            .take_while(|line| *line != "]")
            .map(|line| {
                let member = line.trim().trim_end_matches(',').trim_matches('"');
                let own = fs::read_to_string(root.join(member).join("Cargo.toml")).unwrap();
                own.lines()
                    .find_map(|line| line.strip_prefix("name = \""))
                    .and_then(|name| name.strip_suffix('"'))
                    .unwrap_or_else(|| panic!("{member} has no name"))
                    .to_owned()
            })
            .collect()
    }

    /// The check a release and a branch rule trust, `gate (<os>)`: it waits for
    /// every other job of the workflow, runs whatever they did, and passes only
    /// when each passed: a job that failed, was cancelled or was skipped fails it,
    /// as does a run of none. Its test of the jobs' results is run with jq, the
    /// runner's, where this machine has one.
    #[test]
    fn the_gate_is_green_only_when_every_other_job_of_ci_passed() {
        let workflow = workflow();
        let jobs = jobs(&workflow);
        let (_, gate) = jobs
            .iter()
            .find(|(id, _)| id == "gate")
            .expect("ci.yml has no gate job");
        let mut others: Vec<String> = jobs
            .iter()
            .map(|(id, _)| id.clone())
            .filter(|id| id != "gate")
            .collect();
        let mut needs = listed(gate, "needs");
        others.sort();
        needs.sort();
        assert_eq!(needs, others);
        assert!(gate.iter().any(|line| line == "if: always()"), "{gate:?}");
        assert_eq!(listed(gate, "os"), ["macos-latest", "windows-latest"]);
        assert!(gate
            .iter()
            .any(|line| line == "NEEDS: ${{ toJSON(needs) }}"));
        let program = gate
            .iter()
            .find_map(|line| {
                line.strip_prefix("echo \"$NEEDS\" | jq -e '")?
                    .strip_suffix("' > /dev/null")
            })
            .expect("the gate tests the jobs' results with no `jq -e`");
        let results = |each: &[&str]| -> String {
            let entries: Vec<String> = each
                .iter()
                .enumerate()
                .map(|(at, result)| {
                    format!("\"job{at}\":{{\"result\":\"{result}\",\"outputs\":{{}}}}")
                })
                .collect();
            format!("{{{}}}", entries.join(","))
        };
        let passes = |each: &[&str]| -> Option<bool> {
            let jq = Invocation::new("jq", ".")
                .args(["-n", "-e", "--argjson", "needs"])
                .arg(results(each))
                .arg(format!("$needs | ({program})"));
            let answered = process::capture(&jq, &Env::from_process()).ok()?;
            Some(answered.code == 0)
        };
        let Some(all) = passes(&["success", "success", "success"]) else {
            eprintln!("there is no jq here: the gate's test of the results is not run");
            return;
        };
        assert!(all);
        for each in [
            &["success", "failure", "success"][..],
            &["success", "cancelled", "success"],
            &["skipped", "success", "success"],
            &[],
        ] {
            assert_eq!(passes(each), Some(false), "{each:?}");
        }
    }
}
