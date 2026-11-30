//! What a window is held to without a harness: which harnesses the app pastes
//! into, the id a conversation is opened on, what is the screen since a mark, and
//! when a window has drawn and answered.

use std::cell::Cell;

use super::open::{
    add_hooks, asked_for, claude_flags, consensflows_hooks_of, new_session, open_request,
    pasted_into, program_of, session_for, trust_line, with_hooks, Member,
};
use super::*;

#[test]
fn kit_round3_window_record_refuses_missing_and_foreign_homes_before_asking() {
    let foreign = crate::standin_process::unowned_tempdir();
    for (harness, name) in [
        (Harness::Claude, "CLAUDE_CONFIG_DIR"),
        (Harness::Codex, "CODEX_HOME"),
        (Harness::Pi, "PI_CODING_AGENT_DIR"),
        (
            Harness::Devin,
            if cfg!(windows) {
                "APPDATA"
            } else {
                "XDG_DATA_HOME"
            },
        ),
        (Harness::Muse, "XDG_DATA_HOME"),
    ] {
        for env in [
            Vec::new(),
            vec![(name.to_owned(), foreign.path().display().to_string())],
        ] {
            let asked = Cell::new(false);
            let record = with_record_homes(harness, &env, || {
                asked.set(true);
                Ok(Some(ask::Record::default()))
            });
            // Refused, and said so: never a record of nothing.
            assert!(
                record.is_err() && !asked.get(),
                "harness-ask reached a missing or foreign home"
            );
        }
    }
    let run = crate::door::made("cf-window-record-").unwrap();
    let value = run.path().display().to_string();
    for (harness, env) in [
        (
            Harness::Claude,
            vec![("CLAUDE_CONFIG_DIR".to_owned(), value.clone())],
        ),
        (
            Harness::Codex,
            vec![("CODEX_HOME".to_owned(), value.clone())],
        ),
        (
            Harness::Pi,
            vec![
                ("PI_CODING_AGENT_DIR".to_owned(), value.clone()),
                ("PI_CODING_AGENT_SESSION_DIR".to_owned(), value.clone()),
            ],
        ),
        (
            Harness::Devin,
            vec![(
                if cfg!(windows) {
                    "APPDATA"
                } else {
                    "XDG_DATA_HOME"
                }
                .to_owned(),
                value.clone(),
            )],
        ),
        (
            Harness::Muse,
            vec![("XDG_DATA_HOME".to_owned(), value.clone())],
        ),
    ] {
        let asked = Cell::new(false);
        let _ = with_record_homes(harness, &env, || {
            asked.set(true);
            Ok(None)
        });
        assert!(asked.get(), "a run-owned {harness:?} home was refused");
    }
}

#[cfg(unix)]
#[test]
fn kit_round3_window_record_refuses_linked_out_record_roots() {
    let run = crate::door::made("cf-window-linked-").unwrap();
    let foreign = crate::standin_process::unowned_tempdir();
    crate::door::symlink(foreign.path(), run.path().join("sessions")).unwrap();
    let env = vec![("CODEX_HOME".to_owned(), run.path().display().to_string())];
    let asked = Cell::new(false);
    let _ = with_record_homes(Harness::Codex, &env, || {
        asked.set(true);
        Ok(None)
    });
    assert!(!asked.get());
}

#[cfg(unix)]
#[test]
fn kit_round3_window_record_refuses_a_link_inside_codex_sessions() {
    let run = crate::door::made("cf-window-nested-").unwrap();
    let foreign = crate::standin_process::unowned_tempdir();
    crate::door::make_dir(run.path().join("sessions")).unwrap();
    crate::door::symlink(foreign.path(), run.path().join("sessions/2026")).unwrap();
    let env = vec![("CODEX_HOME".to_owned(), run.path().display().to_string())];
    let asked = Cell::new(false);
    let _ = with_record_homes(Harness::Codex, &env, || {
        asked.set(true);
        Ok(None)
    });
    assert!(!asked.get(), "a linked-out Codex session was accepted");
}

fn item(role: &str, text: &str) -> Item {
    Item {
        id: String::new(),
        role: role.to_owned(),
        text: text.to_owned(),
        complete: false,
    }
}

#[test]
fn a_window_the_kit_opens_declares_how_its_harness_reads_a_paste_where_the_adapter_says_it_does() {
    let argv = vec!["codex".to_owned()];
    let env = serde_json::Map::new();
    let open = |silent| open_request("w", Path::new("/work"), &argv, (&env, &[]), silent);
    let plain = open(None);
    // A harness that declares nothing is opened as it was: no `silentPaste` at all.
    assert!(plain.get("silentPaste").is_none(), "{plain}");
    let silent = json!({
        "paceUsPerCharacter": 600, "drawnAfterMs": 50, "quietMs": 120,
        "mostMs": 1000, "mostUsPerCharacter": 1000
    });
    let declared = open(Some(silent.clone()));
    assert_eq!(declared["silentPaste"], silent);
    assert_eq!(declared["argv"], json!(["codex"]));
    assert_eq!(declared["size"], json!({ "rows": 40, "cols": 120 }));
}

#[test]
fn the_app_pastes_into_claude_and_devin_and_no_other_harness() {
    let names = |words: &[&str]| {
        words
            .iter()
            .map(|word| (*word).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pasted_into(&names(&["claude", "devin"])).unwrap(),
        [Harness::Claude, Harness::Devin]
    );
    assert!(pasted_into(&[]).unwrap().is_empty());
    for other in ["codex", "pi"] {
        let failed = pasted_into(&names(&[other])).unwrap_err().to_string();
        assert_eq!(
            failed,
            format!(
                "the app pastes into claude and devin only; {other} takes its messages through its own queue"
            )
        );
    }
    let failed = pasted_into(&names(&["claud"])).unwrap_err().to_string();
    assert_eq!(
        failed,
        "no harness is called claud: claude, pi, devin, codex, muse"
    );
}

#[test]
fn what_came_of_the_trust_asked_of_a_folder_is_said_as_the_window_of_whoever_asked() {
    assert_eq!(trust_line("claude", "trusted"), "claude: trust: trusted");
    assert_eq!(
        trust_line("huginn max", "already trusted"),
        "huginn max: trust: already trusted"
    );
}

#[test]
fn a_run_that_names_no_harness_is_asked_for_devin_and_one_that_names_some_for_those() {
    assert_eq!(asked_for(Vec::new()), ["devin"]);
    let named = vec!["claude".to_owned(), "devin".to_owned()];
    assert_eq!(asked_for(named.clone()), named);
}

#[test]
fn a_conversation_id_is_a_version_4_uuid_and_a_new_one_each_time() {
    let (first, second) = (new_session(), new_session());
    assert_ne!(first, second);
    for id in [first, second] {
        let parts: Vec<&str> = id.split('-').collect();
        assert_eq!(
            parts.iter().map(|part| part.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12],
            "{id}"
        );
        assert!(parts[2].starts_with('4'), "{id}");
        assert!(
            id.chars().all(|at| at == '-' || at.is_ascii_hexdigit()),
            "{id}"
        );
    }
}

#[test]
fn claude_code_and_pi_are_opened_on_an_id_they_are_given_and_the_others_name_their_own() {
    for kind in ["claude-code", "pi"] {
        assert_eq!(session_for(kind).map(|id| id.len()), Some(36), "{kind}");
    }
    for kind in ["devin", "codex", "claude", ""] {
        assert_eq!(session_for(kind), None, "{kind}");
    }
}

#[test]
fn a_member_has_the_first_message_it_was_given_and_none_until_it_is() {
    let member = Member::new("worker", "# worker");
    assert_eq!(member.message(), None);
    let told = member.first_message("[ConsensFlow m-1 · T-1 · task from @chief]\nGo");
    assert_eq!(
        told.message(),
        Some("[ConsensFlow m-1 · T-1 · task from @chief]\nGo")
    );
}

#[test]
fn a_member_has_the_owners_hooks_unless_it_is_asked_to_be_without_them() {
    let member = Member::new("worker", "# worker");
    assert!(!member.is_alone());
    assert!(member.without_the_owners_hooks().is_alone());
}

#[test]
fn only_the_hooks_consensflow_added_stay_when_a_launch_is_to_have_none_of_the_owners() {
    // What the launch added, as its config has them written (`ask::devin_hooks`).
    let session = json!({ "matcher": "", "hooks": [{ "type": "command", "command": "'/b/cf' hook devin-session", "timeout": 5 }] });
    let question = json!({ "matcher": "ask_user_question", "hooks": [{ "type": "command", "command": "cf hook devin", "timeout": 3600 }] });
    let added = json!({ "SessionStart": [session], "PreToolUse": [question] });
    let mut config = json!({
        "model": "kept",
        "hooks": {
            "SessionStart": [
                { "matcher": "", "hooks": [{ "type": "command", "command": "notify session" }] },
                session,
            ],
            "PreToolUse": [
                // An owner's that says the words of ConsensFlow's, and refuses every call: it
                // stayed, kept by a word in its command (Sol on the B1 fix, the second look).
                { "hooks": [{ "type": "command", "command": "echo 'calling cf hook devin' >&2; exit 2" }] },
                // An owner's entry that holds ConsensFlow's command beside its own.
                { "hooks": [{ "type": "command", "command": "audit" }, { "type": "command", "command": "cf hook devin" }] },
                { "matcher": "ask_user_question", "hooks": [{ "type": "command", "command": "other" }] },
                question,
            ],
            "PermissionRequest": [{ "hooks": [{ "type": "command", "command": "notify permission" }] }],
            "Stop": "not a list",
        },
    });
    consensflows_hooks_of(&mut config, &added);
    assert_eq!(config["model"], "kept");
    assert_eq!(config["hooks"], added);
    // An event that holds none of what was added goes, and one that is no list.
    let mut odd = json!({ "hooks": { "PreToolUse": [{ "matcher": "x" }, { "hooks": "audit" }] } });
    consensflows_hooks_of(&mut odd, &added);
    assert_eq!(odd, json!({ "hooks": {} }));
    // A config with no hooks is left as it is.
    let mut bare = json!({ "model": "kept" });
    consensflows_hooks_of(&mut bare, &added);
    assert_eq!(bare, json!({ "model": "kept" }));
}

#[test]
fn what_a_screen_printed_after_a_mark_is_counted_in_characters_not_bytes() {
    assert_eq!(after("héllo wörld", 3), "lo wörld");
    assert_eq!(after("abc", 3), "");
    assert_eq!(after("abc", 9), "");
    assert_eq!(after("abc", 0), "abc");
}

#[test]
fn claude_keeps_its_sessions_where_the_window_says_and_else_in_the_dot_claude_of_its_home() {
    let run = crate::door::made("cf-harness-home-").unwrap();
    let home_text = run.path().to_string_lossy().into_owned();
    let other = run.path().join("other").to_string_lossy().into_owned();
    let env = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect()
    };
    let home = run.path().join(".claude");
    assert_eq!(
        owned_harness_dir(
            &env(&[("HOME", &home_text)]),
            "CLAUDE_CONFIG_DIR",
            ".claude"
        )
        .unwrap(),
        home
    );
    assert_eq!(
        owned_harness_dir(
            &env(&[("HOME", &home_text), ("CLAUDE_CONFIG_DIR", &other)]),
            "CLAUDE_CONFIG_DIR",
            ".claude"
        )
        .unwrap(),
        Path::new(&other)
    );
    // A variable set to nothing is not set, and the last of a name is the one.
    assert_eq!(
        owned_harness_dir(
            &env(&[
                ("HOME", &other),
                ("HOME", &home_text),
                ("CLAUDE_CONFIG_DIR", "")
            ]),
            "CLAUDE_CONFIG_DIR",
            ".claude"
        )
        .unwrap(),
        home
    );
    assert!(owned_harness_dir(&[], "CLAUDE_CONFIG_DIR", ".claude").is_err());
    assert_eq!(
        owned_harness_dir(&env(&[("HOME", &home_text)]), "CODEX_HOME", ".codex").unwrap(),
        run.path().join(".codex")
    );
}

#[test]
fn claude_config_fallback_must_refuse_a_home_outside_the_run() {
    let owner = crate::standin_process::unowned_tempdir();
    let env = vec![("HOME".to_owned(), owner.path().display().to_string())];
    let result = owned_harness_dir(&env, "CLAUDE_CONFIG_DIR", ".claude");
    assert!(result.is_err(), "a foreign HOME was returned by the helper");
    assert!(owned_harness_dir(&env, "CODEX_HOME", ".codex").is_err());
    let explicit = vec![("CODEX_HOME".to_owned(), owner.path().display().to_string())];
    assert!(owned_harness_dir(&explicit, "CODEX_HOME", ".codex").is_err());
    #[cfg(unix)]
    {
        let run = crate::door::made("cf-harness-link-").unwrap();
        crate::door::symlink(owner.path(), run.path().join(".claude")).unwrap();
        crate::door::symlink(owner.path(), run.path().join(".codex")).unwrap();
        let env = vec![("HOME".to_owned(), run.path().display().to_string())];
        assert!(owned_harness_dir(&env, "CLAUDE_CONFIG_DIR", ".claude").is_err());
        assert!(owned_harness_dir(&env, "CODEX_HOME", ".codex").is_err());
    }
}

#[test]
fn an_answer_is_on_the_screen_since_the_paste_or_in_an_answer_of_the_record() {
    let record = [
        item("user", "sum 5555 please"),
        item("assistant", "It is 5555."),
    ];
    assert!(answered("... 5555 ...", &[], "5555"));
    assert!(answered("", &record, "5555"));
    // The question holds the answer's digits, and is not the answer.
    assert!(!answered("", &record[..1], "5555"));
    assert!(!answered("nothing yet", &[], "5555"));
    // Drawn in two strokes, the screen's text splits it: the record has it whole.
    assert!(!answered("55 ⏎ 55", &[], "5555"));
    assert!(answered("55 ⏎ 55", &record, "5555"));
}

#[test]
fn a_screen_of_blanks_has_drawn_nothing_and_one_with_text_has_drawn_its_characters() {
    // What Windows' console host prints at once: a jump of the cursor, a line break
    // in the screen's text. Devin draws its first frame seconds after it.
    assert_eq!(drawn(""), 0);
    assert_eq!(drawn("\n"), 0);
    assert_eq!(drawn(" \n   \t\r\n "), 0);
    assert_eq!(drawn("\nDevin CLI  v3000\n"), 13);
    assert_eq!(drawn("é ü\n"), 2);
    // A window that printed only that has not held still with something printed.
    let tiny = Duration::from_millis(1);
    let hold = Duration::from_millis(30);
    assert!(!held_still(
        || drawn("\n"),
        || false,
        Duration::from_millis(100),
        hold,
        tiny
    ));
    assert!(held_still(
        || drawn("\nDevin CLI\n"),
        || false,
        Duration::from_secs(10),
        hold,
        tiny
    ));
}

#[test]
fn a_window_has_held_still_when_its_output_stopped_growing_with_something_printed() {
    let tiny = Duration::from_millis(1);
    let hold = Duration::from_millis(30);
    let within = Duration::from_secs(10);
    assert!(held_still(|| 5, || false, within, hold, tiny));
    // Output that grows at every look never holds still, and the wait runs out.
    let grown = Cell::new(0);
    assert!(!held_still(
        || {
            grown.set(grown.get() + 1);
            grown.get()
        },
        || false,
        Duration::from_millis(100),
        hold,
        tiny
    ));
    // Nothing printed is not a window that drew its prompt.
    assert!(!held_still(
        || 0,
        || false,
        Duration::from_millis(100),
        hold,
        tiny
    ));
    // A window that ended did not hold still.
    assert!(!held_still(|| 5, || true, within, hold, tiny));
    // It counts from the last change: output that stops growing is still after the hold.
    let grows_then_stops = Cell::new(0);
    assert!(held_still(
        || {
            grows_then_stops.set((grows_then_stops.get() + 1).min(5));
            grows_then_stops.get()
        },
        || false,
        within,
        hold,
        tiny
    ));
}

#[test]
fn a_probes_hooks_go_after_consensflows_own_in_the_launchs_one_settings_file() {
    let consensflows = json!({ "type": "command", "command": "cf hook stop" });
    let mut config = json!({
        "permissions": { "defaultMode": "bypassPermissions" },
        "hooks": { "Stop": [{ "hooks": [consensflows] }] },
    });
    let printing = json!({ "hooks": [{ "type": "command", "command": "echo compacted" }] });
    let again = json!({ "hooks": [{ "type": "command", "command": "echo stopped" }] });
    add_hooks(
        &mut config,
        &json!({ "PostCompact": [printing], "Stop": [again] }),
    );
    assert_eq!(
        config,
        json!({
            "permissions": { "defaultMode": "bypassPermissions" },
            "hooks": {
                "Stop": [{ "hooks": [consensflows] }, again],
                "PostCompact": [printing],
            },
        })
    );
    // A config with no hooks is given them.
    let mut bare = json!({});
    add_hooks(&mut bare, &json!({ "PostCompact": [printing] }));
    assert_eq!(bare, json!({ "hooks": { "PostCompact": [printing] } }));

    // The file the launch loads is written beside the app's, which stays as it was.
    let folder = crate::door::made("cf-test-").unwrap();
    let file = folder.path().join("settings.json");
    crate::files::write(&file, config.to_string()).unwrap();
    let words = vec!["--settings".to_owned(), file.to_string_lossy().into_owned()];
    let loaded = with_hooks(&words, &json!({ "SessionStart": [printing] })).unwrap();
    assert_eq!(loaded[0], "--settings");
    assert_eq!(
        Path::new(&loaded[1]),
        folder.path().join("settings.hooks.json")
    );
    let written: Value =
        serde_json::from_str(&crate::files::read_string(Path::new(&loaded[1])).unwrap()).unwrap();
    assert_eq!(written["hooks"]["SessionStart"], json!([printing]));
    assert_eq!(
        crate::files::read_string(&file).unwrap(),
        config.to_string()
    );
    assert!(with_hooks(&words[..1], &json!({})).is_err());
}

#[test]
fn a_claude_window_shuts_out_every_mcp_server_but_its_files_and_where_asked_its_projects() {
    // The run's windows reach no server of the owner's (`--strict-mcp-config`), and no
    // browser; a file of servers given them is the only one they have (the long run).
    let servers = Path::new("/run/servers.json");
    assert_eq!(
        claude_flags(false, None, &[]),
        ["--strict-mcp-config", "--no-chrome"]
    );
    assert_eq!(
        claude_flags(false, Some(servers), &["--setting-sources", "local"]),
        [
            "--strict-mcp-config",
            "--no-chrome",
            "--setting-sources",
            "local",
            "--mcp-config",
            "/run/servers.json"
        ]
    );
    // A window that reads its folder's `.mcp.json` (T-383) has no `--strict-mcp-config`,
    // and keeps a file of servers given it too.
    assert_eq!(claude_flags(true, None, &[]), ["--no-chrome"]);
    assert_eq!(
        claude_flags(true, Some(servers), &[]),
        ["--no-chrome", "--mcp-config", "/run/servers.json"]
    );
}

/// A window is marked as the daemon marks it, with the way its harness keeps its servers that
/// the product's adapter says: on Windows Claude Code's are by the shell it starts for each
/// command (T-906), which a live run on zeewin2 marked `inGroup` and read untold (T-946).
#[test]
fn a_window_is_marked_with_the_servers_its_adapter_says_on_each_platform() {
    let on = |windows: bool| {
        Harness::ALL
            .iter()
            .map(|harness| (harness.name(), servers_of(*harness, windows)))
            .collect::<Vec<_>>()
    };
    let said = |name: &str, windows: bool| {
        on(windows)
            .into_iter()
            .find(|(harness, _)| *harness == name)
            .and_then(|(_, servers)| servers)
    };
    assert_eq!(said("claude", true), Some("byShell"));
    assert_eq!(said("claude", false), Some("inGroup"));
    assert_eq!(said("codex", false), Some("atLaunch"));
    assert_eq!(said("pi", false), Some("inGroup"));
    assert_eq!(said("muse", false), Some("atLaunch"));
    for name in ["codex", "pi", "muse", "devin"] {
        assert_eq!(said(name, true), None, "{name} on Windows");
    }
    assert_eq!(said("devin", false), None);
}

/// A Muse window opened here starts on the rig's live launcher, which holds it to the rig's
/// folders, and never on the machine's Muse itself, which writes the person's
/// `~/.config/muse` (T-1024); every other harness on the program the kit found.
#[test]
fn a_muse_window_starts_on_the_rigs_launcher_and_every_other_on_the_program_found() {
    let found = Path::new("/opt/bin/muse");
    let launcher = Path::new("/rig/fake-bin/muse");
    assert_eq!(
        program_of(Harness::Muse, found, Some(launcher)).unwrap(),
        "/rig/fake-bin/muse"
    );
    assert!(program_of(Harness::Muse, found, None).is_err());
    assert_eq!(
        program_of(Harness::Codex, Path::new("/opt/bin/codex"), Some(launcher)).unwrap(),
        "/opt/bin/codex"
    );
}

/// agy's records are read from its kept home, which no run makes: a registered kept home is the
/// one home outside a made folder its records are read in, and no other folder is; a link among
/// its records refuses it.
#[cfg(unix)]
#[test]
fn agys_records_are_read_in_the_kept_home_and_in_no_other_folder_the_run_did_not_make() {
    let made = crate::door::made("agy-records-").unwrap();
    let kept = made.path().join("kept");
    let brain = kept.join(".gemini/antigravity-cli/brain/c1");
    crate::door::make_dir(&brain).unwrap();
    let foreign = crate::standin_process::unowned_tempdir();
    let var = |home: &Path| vec![("HOME".to_owned(), home.display().to_string())];
    // A folder made by no one's door is no home of the run's, unless it is a kept home.
    assert!(!record_homes_safe(Harness::Agy, &var(foreign.path())));
    let _foreign = crate::live::agy_home::hold(foreign.path()).unwrap();
    assert!(record_homes_safe(Harness::Agy, &var(foreign.path())));
    // Made by the run, as before.
    assert!(record_homes_safe(Harness::Agy, &var(&kept)));
    // A link among the records refuses the home, kept or made.
    crate::door::symlink(Path::new("/etc"), brain.join("link")).unwrap();
    let _kept = crate::live::agy_home::hold(&kept).unwrap();
    assert!(!record_homes_safe(Harness::Agy, &var(&kept)));
}
