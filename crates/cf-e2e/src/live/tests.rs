//! What every live test is held to, and what they share of saying and waiting.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::rig::ClaudeConfig;

/// The 1-based lines of the `#[test]`s of `source` that no `#[ignore` stands
/// beside, above or below (the two attributes are a pair of lines, in either
/// order), and that no `#[cfg(test)]` before them says is a unit test of the
/// file's own helpers: those run nothing live.
fn unignored(source: &str) -> Vec<usize> {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let live = lines
        .iter()
        .position(|line| *line == "#[cfg(test)]")
        .unwrap_or(lines.len());
    (0..live)
        .filter(|at| lines[*at] == "#[test]")
        .filter(|at| {
            let beside =
                |line: Option<&&str>| line.is_some_and(|line| line.starts_with("#[ignore"));
            !(beside(lines.get(at + 1))
                || beside(at.checked_sub(1).and_then(|before| lines.get(before))))
        })
        .map(|at| at + 1)
        .collect()
}

/// A run of the workspace's tests that found a live test not ignored would
/// spend the machine's quota, on every developer's machine that has the
/// harnesses, and fail on every one that has not.
#[test]
fn every_live_test_is_ignored_unless_asked_for() {
    let folder = crate::checkout::path("crates/cf-e2e/tests");
    let mut live_files = 0;
    for entry in fs::read_dir(&folder).unwrap() {
        let file = entry.unwrap().path();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        if !name.starts_with("live_") || !name.ends_with(".rs") {
            continue;
        }
        live_files += 1;
        let source = fs::read_to_string(&file).unwrap();
        let live = source.split("#[cfg(test)]").next().unwrap();
        assert!(live.contains("#[test]"), "{name} holds no live test");
        assert_eq!(
            unignored(&source),
            Vec::<usize>::new(),
            "{name}: a live test is ignored unless asked for (the lines of those that are not)"
        );
    }
    assert!(live_files > 0, "no live test file in {}", folder.display());
}

/// The source files of the live tests: `tests/live_<name>.rs` and the folders of the same
/// name beside them, with their modules.
fn live_sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() && name.starts_with("live_") {
            live_sources(&path, found);
        } else if path.is_file() && path.extension().is_some_and(|ext| ext == "rs") {
            if folder.file_name().is_some_and(|dir| dir == "tests") && !name.starts_with("live_") {
                continue;
            }
            found.push(path);
        }
    }
}

/// A live test does not choose the config folder of its Claude Code: the kit gives every
/// real Claude window the throwaway folder of the run ([`login`]), and a suite that set the
/// variable (or cleared it, which leaves Claude on the person's own `~/.claude`) would run a
/// window past it, writing the person's settings, history and projects.
#[test]
fn no_live_test_sets_or_clears_the_config_folder_of_its_claude_code() {
    let folder = crate::checkout::path("crates/cf-e2e/tests");
    let mut sources = Vec::new();
    live_sources(&folder, &mut sources);
    assert!(
        !sources.is_empty(),
        "no live test file in {}",
        folder.display()
    );
    for source in sources {
        let text = fs::read_to_string(&source).unwrap();
        for (at, line) in text.lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            for choosing in [
                ".unset(\"CLAUDE_CONFIG_DIR\"",
                ".var(\"CLAUDE_CONFIG_DIR\",",
            ] {
                assert!(
                    !code.contains(choosing),
                    "{}:{}: a live test leaves the config folder of its Claude Code to the kit: {code}",
                    source.display(),
                    at + 1
                );
            }
        }
    }
}

/// The live tests whose windows run agents of their own, not the models of
/// [`agents`]: the catalog's agents named (`live_agent.rs`), and the catalog's
/// image designer (`live_designer.rs`); Muse's background work and its member's
/// posture, turns on its own model in its own TUI (`live_muse_background.rs`,
/// `live_muse_posture.rs`); the one that runs no window and no model at all, which
/// reads what Muse says of its models and its allowance (`live_muse_reads.rs`); the
/// one that reads what each harness lists of its models (`live_models.rs`); and the one
/// that runs the machine's Claude Code against servers of its own and a model server that
/// answers 401 (`live_keychain.rs`): a `--models` would be read by nothing there too.
const OWN_AGENTS: [&str; 7] = [
    "live_agent.rs",
    "live_designer.rs",
    "live_keychain.rs",
    "live_models.rs",
    "live_muse_background.rs",
    "live_muse_posture.rs",
    "live_muse_reads.rs",
];

/// A run that does not begin with `Log::begin` takes a `--models` that no window
/// could be asked for as far as its first window, and says nowhere what its
/// harnesses ran on; one of agents of its own that does not begin with
/// `Log::own_agents` takes a `--models` it never reads without a word.
#[test]
fn every_live_run_on_the_shared_models_begins_by_reading_them_and_the_others_do_not() {
    let folder = crate::checkout::path("crates/cf-e2e/tests");
    let mut begun = 0;
    for entry in fs::read_dir(&folder).unwrap() {
        let file = entry.unwrap().path();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        if !name.starts_with("live_") || !name.ends_with(".rs") {
            continue;
        }
        let source = fs::read_to_string(&file).unwrap();
        let live = source.split("#[cfg(test)]").next().unwrap();
        if OWN_AGENTS.contains(&name.as_str()) {
            assert!(
                !live.contains("Log::begin("),
                "{name} runs agents of its own"
            );
            // `live models` reads Pi's `--models` alone (T-2455 finding 11).
            let refuses = if name == "live_models.rs" {
                "Log::models_read("
            } else {
                "Log::own_agents("
            };
            assert!(
                live.contains(refuses) && !live.contains("Log::new("),
                "{name}: its run does not begin with {refuses}, which refuses --models"
            );
            continue;
        }
        begun += 1;
        assert!(
            live.contains("Log::begin("),
            "{name}: its run does not begin with Log::begin"
        );
        assert!(
            !live.contains("Log::new("),
            "{name}: a run of it is a Log::new, which reads no --models"
        );
    }
    assert!(begun > 0, "no live test file in {}", folder.display());
}

#[test]
fn a_run_of_agents_of_its_own_given_models_says_it_reads_none_and_what_to_ask_instead() {
    assert_eq!(
        not_asked_for_models("live agent", "use --agent", None, None),
        Ok(())
    );
    assert_eq!(
        not_asked_for_models(
            "live agent",
            "use --agent",
            Some("claude=claude-opus-5-5"),
            None
        ),
        Err(
            "live agent runs agents of its own, each on the model and effort it has, and reads \
             no --models or --claude-model: --models was given and would be run on nothing; \
             use --agent"
                .to_owned()
        )
    );
    let claude = not_asked_for_models("live designer", "it runs pygmalion", None, Some("x"));
    assert!(
        claude.as_ref().is_err_and(|refused| refused
            .contains("--claude-model was given and would be run on nothing; it runs pygmalion")
            && !refused.contains(" x ")),
        "{claude:?}"
    );
    // The run that is given neither begins.
    assert!(Log::own_agents("live agent", "use --agent").is_ok());
}

/// T-2455 finding 11: `live models` can follow its own advice: it takes `--models pi=…`, which
/// its Pi refusals name, and refuses another harness's model or `--claude-model`, which nothing
/// reads there, in fixed words that hold no word of the caller's.
#[test]
fn live_models_takes_a_models_flag_that_names_pis_model_alone() {
    let read = |models: Option<&str>, claude: Option<&str>| {
        only_pi_models(
            "live models",
            "it reads what each harness lists",
            models,
            claude,
        )
    };
    assert_eq!(read(None, None), Ok(()));
    assert_eq!(read(Some("pi=openai/gpt-5.6-luna"), None), Ok(()));
    assert_eq!(read(Some(" pi = openrouter/x:high "), None), Ok(()));
    for (models, claude) in [
        (Some("codex=MARK-T2459-sk-abcdefghijklmnop"), None),
        (Some("pi=openai/x,claude=MARK-T2459"), None),
        (None, Some("MARK-T2459")),
        (Some("MARK-T2459"), None),
    ] {
        let refused = read(models, claude).unwrap_err();
        assert!(refused.starts_with("live models"), "{refused}");
        assert!(!refused.contains("MARK"), "{refused}");
    }
}

#[test]
fn a_test_that_is_not_ignored_is_found_wherever_it_is_in_the_file_before_its_unit_tests() {
    let source = "\
#[test]
#[ignore = \"opt-in\"]
fn one() {}

#[ignore]
#[test]
fn two() {}

#[test]
fn three() {}

#[ignore]
fn not_a_test() {}

#[test]

#[ignore]
fn four_the_attributes_are_not_a_pair() {}

#[cfg(test)]
mod tests {
    #[test]
    fn a_unit_test_of_the_files_own_helpers() {}
}
";
    assert_eq!(unignored(source), [9, 15]);
    assert_eq!(unignored(""), Vec::<usize>::new());
}

#[test]
fn a_live_run_keeps_what_it_made_when_the_variable_says_anything_but_nothing_or_zero() {
    assert!(!kept(None));
    assert!(!kept(Some("")));
    assert!(!kept(Some("0")));
    assert!(kept(Some("1")));
    assert!(kept(Some("yes")));
}

#[test]
fn a_flag_sets_the_variable_of_its_name_in_capitals_with_underscores_for_dashes() {
    assert_eq!(variable("harness"), HARNESS);
    assert_eq!(variable("steps"), STEPS);
    assert_eq!(variable("keep"), KEEP);
    assert_eq!(variable("input-box"), "CONSENSFLOW_LIVE_INPUT_BOX");
    assert!(HARNESS.starts_with(PREFIX) && KEEP.starts_with(PREFIX) && STEPS.starts_with(PREFIX));
}

#[test]
fn a_flag_given_more_than_once_or_with_commas_is_a_list_in_the_order_given() {
    assert_eq!(words("claude,devin"), ["claude", "devin"]);
    // A word given twice is one (T-2471 finding 5: `live models pi pi` read Pi's login twice).
    assert_eq!(words("pi,pi, claude ,pi"), ["pi", "claude"]);
    assert_eq!(words(" claude , ,devin,"), ["claude", "devin"]);
    assert_eq!(words("8000"), ["8000"]);
    assert!(words("").is_empty());
    assert!(words(" , ").is_empty());
    // What the run was not given is nothing.
    assert!(list("flag-that-no-test-is-given").is_empty());
    assert_eq!(option("flag-that-no-test-is-given"), None);
}

#[test]
fn what_cannot_be_read_says_so_and_what_can_is_indented_json() {
    assert_eq!(pretty(Ok(json!({ "a": 1 }))), "{\n  \"a\": 1\n}");
    let failed = pretty(Err(Error::Daemon("no answer".to_owned())));
    assert_eq!(failed, "(could not be read: no answer)");
}

#[test]
fn only_the_warnings_and_errors_of_a_log_are_kept_and_at_most_so_many() {
    let log = "t info start\nt warn slow pass\nt error it broke\nt info done\n";
    assert_eq!(warnings(log), ["t warn slow pass", "t error it broke"]);
    assert!(warnings("t info start\n").is_empty());
    let many: String = (0..30).map(|at| format!("t warn {at}\n")).collect();
    assert_eq!(warnings(&many).len(), WARNINGS);
}

#[test]
fn what_the_product_answered_fits_a_line_cut_where_it_is_too_long() {
    assert_eq!(cut("a\n  b\t c", 10), "a b c");
    assert_eq!(cut("abcdef", 3), "abc…");
    assert_eq!(cut("abc", 3), "abc");
    // Counted in characters, not bytes.
    assert_eq!(cut("ééé", 2), "éé…");
    // A JSON string as the text it is; anything else as JSON writes it.
    assert_eq!(text(&json!("a b")), "a b");
    assert_eq!(text(&json!(7)), "7");
    assert_eq!(text(&json!(null)), "null");
    assert_eq!(text(&json!({ "a": 1 })), r#"{"a":1}"#);
}

#[test]
fn what_a_window_printed_last_is_the_last_eight_lines_with_something_in_them_on_one_line() {
    assert_eq!(last_lines(""), "");
    assert_eq!(last_lines("  one \n\n   \ntwo"), "one ⏎ two");
    let nine: String = (1..=9).map(|at| format!("line {at}\n")).collect();
    assert_eq!(
        last_lines(&nine),
        "line 2 ⏎ line 3 ⏎ line 4 ⏎ line 5 ⏎ line 6 ⏎ line 7 ⏎ line 8 ⏎ line 9"
    );
}

#[test]
fn a_span_of_milliseconds_is_seconds_with_one_decimal() {
    assert_eq!(seconds(0), "0.0");
    assert_eq!(seconds(12_340), "12.3");
    assert_eq!(seconds(-1_500), "-1.5");
    // A span of time is said the same way.
    assert_eq!(secs(Duration::ZERO), "0.0");
    assert_eq!(secs(Duration::from_millis(12_340)), "12.3");
    assert_eq!(secs(Duration::from_secs(301)), "301.0");
}

#[test]
fn a_run_says_how_long_it_has_gone_on_and_a_scope_of_it_goes_on_as_long() {
    let log = Log::new("live test");
    let scoped = log.scoped("claude");
    std::thread::sleep(Duration::from_millis(20));
    assert!(log.elapsed() >= Duration::from_millis(20));
    // One run, whatever the scope that says what it is doing.
    assert!(scoped.elapsed() >= Duration::from_millis(20));
    assert!(scoped.elapsed() <= log.elapsed());
}

#[test]
fn a_wait_ends_with_the_first_thing_it_finds_and_with_nothing_when_the_time_runs_out() {
    let looks = Cell::new(0);
    let found = until(Duration::from_secs(10), Duration::from_millis(1), || {
        looks.set(looks.get() + 1);
        (looks.get() == 3).then_some("there")
    });
    assert_eq!((found, looks.get()), (Some("there"), 3));
    let nothing: Option<()> = until(Duration::from_millis(30), Duration::from_millis(5), || None);
    assert_eq!(nothing, None);
    // It looks once even where it is given no time.
    let once = Cell::new(0);
    until(Duration::ZERO, Duration::from_millis(1), || {
        once.set(once.get() + 1);
        None::<()>
    });
    assert_eq!(once.get(), 1);
}

#[test]
fn a_harness_that_cannot_be_found_or_run_has_an_unknown_version_and_says_why() {
    let nowhere = Installed::at(Harness::Pi, "/no/such/folder/pi", "/home/me");
    assert_eq!(said_version(Ok(nowhere)), "unknown");
    let refused = Error::Daemon("could not find pi: log in by running `pi` once".to_owned());
    assert_eq!(
        said_version(Err(refused)),
        "unknown (could not find pi: log in by running `pi` once)"
    );
}

#[test]
fn a_harness_found_is_said_with_its_program_its_version_and_where_its_login_is_read_from() {
    let install = Installed::at(Harness::Pi, "/usr/local/bin/pi", "/home/me");
    assert_eq!(
        found_line(&install, "1.2.3"),
        "pi is /usr/local/bin/pi (1.2.3); its login is read from /home/me"
    );
    let codex = Installed::at(Harness::Codex, "/opt/codex", "/home/me/.codex");
    assert_eq!(
        found_line(&codex, "unknown"),
        "codex is /opt/codex (unknown); its login is read from /home/me/.codex"
    );
}

/// T-1121's finding 7: a Muse with no isolation row of the kit's (Windows, until T-1084's row
/// lands) is not read in place: the rig copies its login into its own home, every key named
/// `refresh` left out (`cf_e2e::muse::seed_live_home`), and its line says so.
#[test]
fn a_muse_found_with_no_home_of_the_kits_says_its_login_is_copied_into_the_rigs_home() {
    let muse = Installed::at(Harness::Muse, "/m/muse.cmd", "/home/me");
    assert_eq!(
        found_line(&muse, "1.4.14"),
        format!(
            "muse is /m/muse.cmd (1.4.14); its login is copied from {} into the rig's own home, \
             with no key named refresh",
            Path::new("/home/me")
                .join(".config")
                .join("muse")
                .join("auth.json")
                .display()
        )
    );
}

#[derive(Debug)]
struct Copied;

impl ClaudeConfig for Copied {
    fn folder(&self) -> Result<PathBuf> {
        Ok(PathBuf::from("/run/claude"))
    }

    fn described(&self) -> String {
        "the Keychain".to_owned()
    }

    fn finish(&self) -> Result {
        Ok(())
    }
}

#[test]
fn a_claude_whose_windows_run_on_a_copy_of_the_login_says_where_it_is_copied_from_and_not_the_home()
{
    let claude = Installed::at(Harness::Claude, "/home/me/.local/bin/claude", "/home/me")
        .with_claude_config(Arc::new(Copied));
    assert_eq!(
        found_line(&claude, "2.1.308"),
        "claude is /home/me/.local/bin/claude (2.1.308); its login is copied from the Keychain \
         into a config folder of the run's own"
    );
}

/// T-931 P2-2: a harness the run left out is said in its report's title and body, where a
/// green run is read, not once at its start.
#[test]
fn a_run_that_left_a_harness_out_says_so_in_its_report() {
    let log = Log::new("live approval");
    log.leave_out(vec![
        "muse is left out of every seat: this machine cannot run it (no muse)".to_owned(),
    ]);
    assert_eq!(
        log.titled("what each step came to"),
        "what each step came to (muse left out)"
    );
    assert!(
        log.reported("ok  a step")
            .ends_with("muse is left out of every seat: this machine cannot run it (no muse)"),
        "{}",
        log.reported("ok  a step")
    );
    let whole = Log::new("live approval");
    assert_eq!(
        whole.titled("what each step came to"),
        "what each step came to"
    );
}

#[test]
fn a_case_is_planned_for_ten_minutes_unless_it_says_more_and_each_scope_of_it_says_the_same() {
    // T-1066: Pi's `openai` login was refused at 42 minutes left for a case of about ten minutes,
    // because every case was held to a fixed two hours. A case now states its length, and the
    // logins of its harnesses must last that and the margin.
    assert_eq!(PLANNED, Duration::from_secs(10 * 60));
    let log = Log::new("live x");
    assert_eq!(log.planned, PLANNED);
    assert_eq!(log.scoped("claude").planned, PLANNED);
    let longer = Duration::from_secs(90 * 60);
    let approval = log.lasting(longer);
    assert_eq!(approval.planned, longer);
    assert_eq!(approval.scoped("pi").planned, longer);
    // The run that begins on the shared models is planned the same way.
    let begun = Log::begun("live x", Ok(agents::parse(None, None).unwrap())).unwrap();
    assert_eq!(begun.planned, PLANNED);
}

#[test]
fn what_a_caller_names_for_an_export_gets_a_new_folder_of_the_runs_own_and_is_never_written_into() {
    use crate::live::layout::Layout;
    // `--transcripts <folder>`, `CF_EVIDENCE`, `history-items --keep`: the caller's folder has files
    // in it, an earlier run's child among them.
    let mut layout = Layout::new().unwrap();
    let theirs = layout.home().join("evidence");
    layout
        .plant_tree(
            &theirs,
            &[
                ("devin-0/store.db", "a store of an earlier run"),
                ("compaction-routes-devin-1-2-3/devin-0/log", "its log"),
                ("notes.txt", "a person's note"),
            ],
        )
        .unwrap();
    let named = theirs.display().to_string();
    let first = export_folder(Some(&named), "compaction-routes-devin")
        .unwrap()
        .unwrap();
    let second = export_folder(Some(&named), "compaction-routes-devin")
        .unwrap()
        .unwrap();
    assert_ne!(first, second, "two runs were given one folder");
    for child in [&first, &second] {
        assert!(
            child.is_dir() && child.parent() == Some(theirs.as_path()),
            "{child:?}"
        );
        assert!(
            child
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("compaction-routes-devin-"),
            "{child:?}"
        );
        // The run goes on to write in its own folder.
        crate::door::write(child.join("devin-0/store.db"), "this run's store").unwrap();
        assert_eq!(
            fs::read_to_string(child.join("devin-0/store.db")).unwrap(),
            "this run's store"
        );
    }
    layout.untouched().unwrap();
    // None named, or an empty word: nothing is made.
    assert_eq!(export_folder(None, "x").unwrap(), None);
    assert_eq!(export_folder(Some(""), "x").unwrap(), None);
    // A name that is a file of the caller's is refused, and the file is as it was.
    let file = theirs.join("notes.txt");
    assert!(export_folder(Some(&file.display().to_string()), "x").is_err());
    layout.untouched().unwrap();
    crate::door::again_under_audit("live::tests::what_a_caller_names_for_an_export_gets_a_new_folder_of_the_runs_own_and_is_never_written_into").unwrap();
}

/// K4 row 14, the run's own sink: what a run says in its first line of the models `--models`
/// gives (every `Log::begin` run) and in its report of what its windows ran on holds a Pi model
/// only where the pinned Pi's own catalog lists it; a word of the caller's is never said as it
/// came.
#[test]
fn a_runs_first_line_and_report_name_a_pi_model_only_where_the_pins_catalog_has_it() {
    let marked = "MARK-PROVIDER/MARK-MODEL-sk-MARK";
    let models = agents::parse(Some(&format!("pi={marked}")), None).map_err(Error::Daemon);
    let (log, said) = capturing(|| Log::begun("live k4", models));
    let log = log.unwrap();
    log.launched(&json!({ "kind": "pi", "model": marked }));
    let (_, reported) = capturing(|| {
        log.report("what each check came to", "| a | b |");
    });
    let all = [said, reported].concat().join("\n");
    assert!(!all.is_empty(), "the run said nothing");
    assert!(!all.contains("MARK"), "the caller's word was said: {all}");
    assert!(all.contains("pi the model asked for"), "{all}");
    // A model of the catalog is named as it is.
    let (_, named) = capturing(|| {
        Log::begun(
            "live k4",
            agents::parse(Some("pi=openai/gpt-5.6-luna"), None).map_err(Error::Daemon),
        )
        .unwrap();
    });
    assert!(
        named.join("\n").contains("pi openai/gpt-5.6-luna"),
        "{named:?}"
    );
}

/// T-2471 finding 1: what a live run says as it goes holds no value of the run's login and no
/// value after a credential's name.
#[test]
fn what_a_run_says_holds_no_login_value_and_no_named_value() {
    const HELD: &str = "zq-said-held-value-with-no-shape";
    crate::live::pi_kept::hold(HELD);
    let (_, said) = capturing(|| said(&format!("FAIL pi  the window said {HELD} cookie: 'a b'")));
    assert_eq!(said.len(), 1);
    assert!(
        said[0].starts_with("FAIL pi  the window said ") && !said[0].contains(HELD),
        "{said:?}"
    );
    assert!(!said[0].contains("a b"), "{said:?}");
}

/// T-2473: the folder a run makes for what it keeps is the account's alone from its making.
#[cfg(unix)]
#[test]
fn an_export_folder_is_private_from_its_making() {
    use std::os::unix::fs::PermissionsExt as _;
    let named = crate::door::made("t-export-").unwrap();
    let child = export_folder(Some(&named.path().display().to_string()), "claude")
        .unwrap()
        .unwrap();
    let mode = std::fs::metadata(&child).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700, "{}", child.display());
}
