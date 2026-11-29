//! The answers the live tools are given, each asked as the
//! test binary is: a question as JSON, an answer as JSON.

use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use super::*;

const LAUNCH: &str = "00000000-0000-4000-8000-000000000001";

/// The question `op`, with `fields` besides.
fn ask(op: &str, fields: Value) -> Value {
    let mut question = json!({ "op": op });
    for (name, value) in fields.as_object().into_iter().flatten() {
        question[name] = value.clone();
    }
    question
}

/// A Claude transcript of the session `s1` in a config folder of its own: the
/// user's turn, the assistant's answer, and, when `ended`, the record that says
/// the turn took its time and is over.
fn claude_folder(ended: bool) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let base = |record: Value| {
        let mut record = record;
        record["sessionId"] = json!("s1");
        record["isSidechain"] = json!(false);
        record
    };
    let mut records = vec![
        base(json!({
            "type": "user", "uuid": "u1", "parentUuid": null,
            "message": { "role": "user", "content": "Hello" },
        })),
        base(json!({
            "type": "assistant", "uuid": "a1", "parentUuid": "u1",
            "message": {
                "id": "m1", "role": "assistant",
                "content": [{ "type": "text", "text": "Hi" }],
                "stop_reason": if ended { json!("end_turn") } else { Value::Null },
            },
        })),
    ];
    if ended {
        records.push(base(json!({
            "type": "system", "subtype": "turn_duration", "uuid": "d1", "parentUuid": "a1",
            "durationMs": 5, "messageCount": 2,
        })));
    }
    let lines: Vec<String> = records.iter().map(Value::to_string).collect();
    fs::create_dir_all(root.path().join("projects")).unwrap();
    fs::write(
        root.path().join("projects").join("s1.jsonl"),
        format!("{}\n", lines.join("\n")),
    )
    .unwrap();
    root
}

/// A look at the session `s1` in the Claude config folder `root`.
fn look_at(root: &Path) -> Result<Value, String> {
    answer(&ask(
        "records",
        json!({
            "kind": "claude-code",
            "session": "s1",
            "env": { "CLAUDE_CONFIG_DIR": root.to_str().unwrap(), "HOME": root.to_str().unwrap() },
        }),
    ))
}

#[test]
fn a_record_is_read_whole_and_a_turn_that_ended_is_settled() {
    let root = claude_folder(true);
    let looked = look_at(root.path()).unwrap();
    assert_eq!(looked["settled"], json!(true));
    let items: Vec<(&str, &str, &str)> = looked["reading"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["id"].as_str().unwrap(),
                item["role"].as_str().unwrap(),
                item["text"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(items, [("u1", "user", "Hello"), ("m1", "assistant", "Hi")]);
    assert_eq!(
        looked["reading"]["settlement"],
        json!({ "state": "settled" })
    );
}

#[test]
fn a_turn_still_at_work_is_not_settled() {
    let root = claude_folder(false);
    let looked = look_at(root.path()).unwrap();
    assert_eq!(looked["settled"], json!(false));
    assert_eq!(
        looked["reading"]["settlement"],
        json!({ "state": "in-flight" })
    );
}

#[test]
fn a_conversation_the_harness_kept_no_record_of_reads_as_unknown_and_settled() {
    let root = tempfile::tempdir().unwrap();
    let looked = look_at(root.path()).unwrap();
    assert_eq!(looked["reading"]["unknown"], json!(true));
    assert!(looked["reading"]["reason"].is_string());
    // Nothing is in flight in a conversation with no record: the dispatcher may send to it.
    assert_eq!(looked["settled"], json!(true));
}

/// K3 step 8 (T-1997 finding 7): a record read says which of the adapter's three states it came
/// to: `held`, `absent` (the harness wrote nothing of the conversation yet) or `failed` (the
/// record could not be read), so that no reader takes a failure for an empty record.
#[test]
fn a_read_that_failed_says_failed_and_a_record_not_there_says_absent() {
    let held = claude_folder(true);
    assert_eq!(look_at(held.path()).unwrap()["read"], json!("held"));
    let absent = tempfile::tempdir().unwrap();
    assert_eq!(look_at(absent.path()).unwrap()["read"], json!("absent"));
    // The record is there and cannot be read: its file may not be opened.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let failed = claude_folder(true);
        let file = failed.path().join("projects").join("s1.jsonl");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        let read = look_at(failed.path()).unwrap()["read"].clone();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(read, json!("failed"));
    }
}

/// A Devin data folder under `root`, its store made by `schema` where there is one, and a look
/// at the session `s1` in it.
fn devin_look(schema: Option<&str>) -> Value {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    if let Some(schema) = schema {
        fs::create_dir_all(data.join("devin/cli")).unwrap();
        let store = rusqlite::Connection::open(data.join("devin/cli/sessions.db")).unwrap();
        store.execute_batch(schema).unwrap();
    }
    let under = |rest: &Path| rest.to_str().unwrap().to_owned();
    answer(&ask(
        "records",
        json!({
            "kind": "devin",
            "session": "s1",
            "env": {
                "HOME": under(root.path()),
                "XDG_DATA_HOME": under(&data),
                "APPDATA": under(&data),
                "CONSENSFLOW_HOME": under(&root.path().join("home")),
            },
        }),
    ))
    .unwrap()
}

/// T-1997 finding 7 (round 2): Devin's native reader in the three states. A store whose schema
/// it does not know (no `id` column) is a read that failed, the SQL error named, never a record
/// of no rows; a store with no row of the session, or no store at all, is absent.
#[test]
fn a_devin_store_the_reader_cannot_read_says_failed_and_one_not_there_says_absent() {
    let unknown_schema = devin_look(Some(
        "CREATE TABLE sessions (session_id TEXT PRIMARY KEY, main_chain_id TEXT);
         CREATE TABLE message_nodes (row_id INTEGER PRIMARY KEY, session_id TEXT,
           node_id TEXT, parent_node_id TEXT, chat_message TEXT, created_at TEXT);
         INSERT INTO sessions VALUES ('s1', NULL);",
    ));
    assert_eq!(unknown_schema["read"], json!("failed"), "{unknown_schema}");
    let reason = unknown_schema["reading"]["reason"].as_str().unwrap();
    assert!(reason.contains("no such column: id"), "{reason}");
    assert!(unknown_schema["reading"].get("items").is_none());
    let no_row = devin_look(Some(
        "CREATE TABLE sessions (id TEXT PRIMARY KEY, main_chain_id TEXT);
         CREATE TABLE message_nodes (row_id INTEGER PRIMARY KEY, session_id TEXT,
           node_id TEXT, parent_node_id TEXT, chat_message TEXT, created_at TEXT);",
    ));
    assert_eq!(no_row["read"], json!("absent"), "{no_row}");
    let no_store = devin_look(None);
    assert_eq!(no_store["read"], json!("absent"), "{no_store}");
}

#[test]
fn a_question_that_cannot_be_answered_says_why() {
    let failed = |question: Value| answer(&question).unwrap_err();
    assert!(failed(json!({})).contains("names no op"));
    assert!(failed(json!({ "op": "nothing" })).contains("asks for nothing"));
    let env = json!({ "HOME": "/h" });
    assert_eq!(
        failed(json!({ "op": "records", "kind": "claude", "session": "s", "env": env })),
        "no harness runs as claude"
    );
    assert!(failed(json!({ "op": "records", "kind": "codex", "session": "s" })).contains("env"));
    assert!(failed(json!({ "op": "records", "kind": "codex", "env": env })).contains("session"));
    assert!(failed(ask("window_text", json!({}))).contains("names no text"));
}

#[test]
fn a_variable_the_caller_removed_is_not_in_the_environment_a_record_is_read_in() {
    let root = claude_folder(true);
    // CLAUDE_CONFIG_DIR given null is gone: the transcript is then looked for under HOME,
    // which holds none, so the folder that has it is not read.
    let nowhere = tempfile::tempdir().unwrap();
    let looked = answer(&ask(
        "records",
        json!({
            "kind": "claude-code",
            "session": "s1",
            "env": { "CLAUDE_CONFIG_DIR": null, "HOME": nowhere.path().to_str().unwrap() },
        }),
    ))
    .unwrap();
    assert_eq!(looked["reading"]["unknown"], json!(true));
    assert!(root.path().exists());
}

#[test]
fn a_window_starts_as_the_harness_opens_one_on_a_new_conversation() {
    let start = |agent: Value, session: Value, seed: Value| {
        answer(&ask(
            "start",
            json!({ "agent": agent, "session": session, "seed": seed }),
        ))
        .unwrap()
    };
    assert_eq!(
        start(
            json!({ "kind": "claude-code", "model": "claude-haiku-5-5", "effort": "low" }),
            json!("s-1"),
            Value::Null,
        ),
        json!({
            "command": "claude",
            "args": [
                "--session-id", "s-1", "--model", "claude-haiku-5-5", "--effort", "low",
                "--permission-mode", "bypassPermissions",
            ],
            "env": {},
            "dropEnv": ["ANTHROPIC_API_KEY"],
        })
    );
    // Devin takes its first message in another way than as an argument, and the
    // effort joined to its model; Codex names no session of its own to start on.
    assert_eq!(
        start(
            json!({ "kind": "devin", "model": "swe-2", "effort": "medium" }),
            Value::Null,
            json!("Go on"),
        ),
        json!({
            "command": "devin",
            "args": [
                "--model", "swe-2-medium", "--permission-mode", "dangerous",
                "--respect-workspace-trust", "false",
            ],
            "prompt": "Go on",
            "env": {},
            "dropEnv": [],
        })
    );
    assert_eq!(
        start(json!({ "kind": "codex" }), json!("ignored"), Value::Null)["args"],
        json!(["--dangerously-bypass-approvals-and-sandbox"])
    );
    // Claude needs a conversation id of ConsensFlow's to start on, and a kind the build does not run has no window.
    assert_eq!(
        start(json!({ "kind": "claude-code" }), Value::Null, Value::Null),
        Value::Null
    );
    assert_eq!(
        start(json!({ "kind": "kimi" }), json!("s"), Value::Null),
        Value::Null
    );
}

#[test]
fn a_window_resumes_the_conversation_the_harness_keeps_when_the_question_says_so() {
    let resumed = |agent: Value, session: Value| {
        answer(&ask(
            "start",
            json!({ "agent": agent, "session": session, "seed": null, "resume": true }),
        ))
        .unwrap()
    };
    assert_eq!(
        resumed(
            json!({ "kind": "claude-code", "model": "claude-haiku-5-5", "effort": "low" }),
            json!("s-1"),
        )["args"],
        json!([
            "--resume",
            "s-1",
            "--model",
            "claude-haiku-5-5",
            "--effort",
            "low",
            "--permission-mode",
            "bypassPermissions",
        ])
    );
    assert_eq!(
        resumed(json!({ "kind": "codex" }), json!("t-1"))["args"],
        json!([
            "resume",
            "t-1",
            "--dangerously-bypass-approvals-and-sandbox"
        ])
    );
    // A conversation to resume has to be named.
    assert_eq!(
        resumed(json!({ "kind": "claude-code" }), Value::Null),
        Value::Null
    );
}

#[test]
fn a_devin_windows_wire_says_its_mode_and_the_command_the_daemon_gives_it_before_it_is_ready() {
    let folder = tempfile::tempdir().unwrap();
    let wire = folder.path().join("wire.jsonl");
    let ready = || answer(&ask("devin_ready", json!({ "wire": wire }))).unwrap();
    // A log not written yet says nothing, and the window is given nothing.
    assert_eq!(
        ready(),
        json!({ "shown": null, "mode": null, "command": null })
    );
    let configured = json!({ "sessionId": "mild-coin", "update": {
        "sessionUpdate": "config_option_update",
        "configOptions": [{ "id": "mode", "currentValue": "normal" }] } });
    fs::write(&wire, format!("{configured}\n")).unwrap();
    assert_eq!(
        ready(),
        json!({ "shown": "mild-coin", "mode": "normal", "command": "/bypass" })
    );
    let changed = json!({ "sessionId": "mild-coin",
        "update": { "sessionUpdate": "current_mode_update", "currentModeId": "bypass" } });
    fs::write(&wire, format!("{configured}\n{changed}\n")).unwrap();
    assert_eq!(
        ready(),
        json!({ "shown": "mild-coin", "mode": "bypass", "command": null })
    );
    assert!(
        answer(&ask("devin_ready", json!({}))).is_err(),
        "it names a wire"
    );
}

#[test]
fn text_is_given_as_a_window_and_the_console_take_it() {
    let said = |op: &str, text: &str| answer(&ask(op, json!({ "text": text }))).unwrap();
    // A CR before a newline goes; a control character is shown as its picture.
    assert_eq!(said("window_text", "a\r\nb\u{1b}c"), json!("a\nb\u{241b}c"));
    // What the console would drop is spelled in ASCII.
    assert_eq!(said("console_text", "a — b → €"), json!("a -- b -> EUR"));
}

#[test]
fn a_turn_is_interrupted_as_the_harness_says() {
    let keys = |kind: &str| answer(&ask("interrupt", json!({ "kind": kind }))).unwrap();
    // Escape once, unless the harness says more.
    assert_eq!(
        keys("claude-code"),
        json!({ "presses": 1, "closeAfterMs": null })
    );
    // Devin's rewind opens at a turn just ended: a second Escape, and one more a second later.
    assert_eq!(keys("devin"), json!({ "presses": 2, "closeAfterMs": 1000 }));
    for kind in ["codex", "pi"] {
        assert_eq!(keys(kind)["presses"], json!(1), "{kind}");
    }
}

#[test]
fn a_window_takes_what_it_is_handed_pasted_or_over_a_channel_as_the_harness_says() {
    let input = |kind: &str| answer(&ask("input", json!({ "kind": kind }))).unwrap();
    // Pasted, and the box emptied with Control-C.
    for kind in ["claude-code", "devin"] {
        assert_eq!(
            input(kind),
            json!({ "pasted": true, "clear": [3] }),
            "{kind}"
        );
    }
    for kind in ["codex", "pi"] {
        assert_eq!(
            input(kind),
            json!({ "pasted": false, "clear": null }),
            "{kind}"
        );
    }
}

#[test]
fn a_window_declares_how_it_reads_a_paste_as_its_adapter_says_it_on_this_machine() {
    let declared = |kind: &str| answer(&ask("silent_paste", json!({ "kind": kind }))).unwrap();
    // Only Codex on Windows reads a paste silently of these; the rest take it as it comes.
    for kind in ["claude-code", "pi"] {
        assert_eq!(declared(kind), json!(null), "{kind}");
    }
    if cfg!(windows) {
        assert_eq!(
            declared("codex"),
            json!({
                "paceUsPerCharacter": 600, "drawnAfterMs": 50, "quietMs": 120,
                "mostMs": 1000, "mostUsPerCharacter": 1000
            })
        );
    } else {
        assert_eq!(declared("codex"), json!(null));
    }
}

#[test]
fn the_key_toward_a_yes_is_the_one_the_engine_reads_in_a_harnesss_question_about_its_folder() {
    let read = |kind: &str, screen: &[&str]| {
        answer(&ask("trust", json!({ "kind": kind, "screen": screen }))).unwrap()
    };
    let claude = [
        " Quick safety check",
        " ❯ No, exit",
        "   Yes, I trust this folder",
    ];
    assert_eq!(
        read("claude-code", &claude),
        json!({ "asks": true, "key": "down", "grants": false, "servers": false, "prompt": false, "names": true })
    );
    // Its cursor drawn otherwise: asked, and no key known.
    assert_eq!(
        read(
            "claude-code",
            &[
                " Quick safety check",
                " > No, exit",
                "   Yes, I trust this folder"
            ]
        ),
        json!({ "asks": true, "key": null, "grants": false, "servers": false, "prompt": false, "names": true })
    );
    // Asked of a trusted folder's grants (T-354): asked, and its key toward a yes.
    assert_eq!(
        read(
            "claude-code",
            &[
                " These will apply without asking. Only proceed if you trust this configuration.",
                " ❯ No, continue without these permissions",
                "   Yes, I trust this folder",
                " Enter to confirm · Esc to cancel"
            ]
        ),
        json!({ "asks": true, "key": "down", "grants": true, "servers": false, "prompt": false, "names": false })
    );
    // The dialog of a new server of `.mcp.json` (T-383): asked, and Up toward using it.
    assert_eq!(
        read(
            "claude-code",
            &[
                " New MCP server found in this project: probe",
                "   Use this MCP server",
                "   Use this and all future MCP servers in this project",
                " ❯ Continue without using this MCP server",
                " Enter to confirm · Esc to cancel"
            ]
        ),
        json!({ "asks": true, "key": "up", "grants": false, "servers": true, "prompt": false, "names": false })
    );
    let codex = [
        "  Trust this folder? Codex can read, edit, and run files here.",
        "› 1. Trust and continue",
        "  2. Back to Agent Command Center",
    ];
    // A harness that never asks as ConsensFlow opens it reads none, whatever the
    // screen shows: Codex's own question is its window's opened alone.
    let none = json!({ "asks": false, "key": null, "grants": false, "servers": false, "prompt": false, "names": false });
    assert_eq!(read("codex", &codex), none);
    for kind in ["pi", "devin"] {
        assert_eq!(read(kind, &claude), none, "{kind}");
    }
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join("project");
    std::fs::create_dir(&directory).unwrap();
    let asked = answer(&ask(
        "trust",
        json!({ "kind": "claude-code", "screen": claude, "directory": directory }),
    ))
    .unwrap();
    let real = std::fs::canonicalize(&directory).unwrap();
    let real = real.to_string_lossy();
    assert_eq!(
        asked["trusts"],
        json!({ "folder": real.strip_prefix(r"\\?\").unwrap_or(&real), "inside": true, "servers_above": null })
    );
    let prompt = [
        "❯ Try \"fix lint errors\"",
        "  ⏵⏵ bypass permissions on (shift+tab to cycle)",
    ];
    assert_eq!(
        read("claude-code", &prompt),
        json!({ "asks": false, "key": null, "grants": false, "servers": false, "prompt": true, "names": false })
    );
    // A conversation that quotes the question's choices, drawn above a prompt: the watch
    // reads the prompt first (the question's cursor is not placed in a quote), and the
    // screen still names the choices, so a yes is not read from it (`cleared`, the exit's
    // `yes_at_exit`).
    let quoted = [
        "  No, exit",
        "  Yes, I trust this folder",
        "  ⏵⏵ bypass permissions on (shift+tab to cycle)",
    ];
    assert_eq!(
        read("claude-code", &quoted),
        json!({ "asks": true, "key": null, "grants": false, "servers": false, "prompt": true, "names": true })
    );
}

#[test]
fn safety_added_tooling_binds_the_launch_path() {
    let screen = [
        "Adding a new directory:",
        "/run/role",
        "This session hasn't worked here before. Is this a directory you created or one you trust?",
        "Security guide",
        "❯ No, exit",
        "  Yes, add it",
        "Enter to confirm · Esc to cancel",
    ];
    let read = |added: Value| {
        answer(&ask(
            "trust",
            json!({ "kind": "claude-code", "screen": screen, "added_dirs": added }),
        ))
        .unwrap()
    };
    assert_eq!(read(json!([]))["key"], Value::Null);
    assert_eq!(read(json!(["/run/another"]))["key"], Value::Null);
    assert_eq!(read(json!(["/run/role"]))["key"], "down");
    let on_yes = screen.map(|line| match line {
        "❯ No, exit" => "  No, exit",
        "  Yes, add it" => "❯ Yes, add it",
        _ => line,
    });
    let answer = answer(&ask(
        "trust",
        json!({ "kind": "claude-code", "screen": on_yes, "added_dirs": ["/run/role"] }),
    ))
    .unwrap();
    assert_eq!(answer["key"], "enter");
}

#[test]
fn a_claude_member_of_a_project_that_chose_a_size_gets_it_in_the_settings_file_of_its_launch() {
    let home = tempfile::tempdir().unwrap();
    let settings = |compaction: Option<u64>| {
        let mut question = json!({
            "env": { "CONSENSFLOW_HOME": home.path().to_str().unwrap() },
            "launch": LAUNCH,
            "cf": "/bundle/bin/cf",
        });
        if let Some(size) = compaction {
            question["compaction"] = json!(size);
        }
        let args = answer(&ask("claude_settings", question)).unwrap();
        let file = args[1].as_str().unwrap().to_owned();
        serde_json::from_str::<Value>(&fs::read_to_string(file).unwrap()).unwrap()
    };
    assert_eq!(settings(Some(400_000))["autoCompactWindow"], json!(400_000));
    assert!(
        settings(None).get("autoCompactWindow").is_none(),
        "no size, no key: the file is as it always was"
    );
    let refused = answer(&ask(
        "claude_settings",
        json!({
            "env": { "CONSENSFLOW_HOME": home.path().to_str().unwrap() },
            "launch": LAUNCH,
            "cf": "/bundle/bin/cf",
            "compaction": u64::MAX,
        }),
    ));
    assert_eq!(
        refused.unwrap_err(),
        format!("the compaction {} is too large", u64::MAX)
    );
}

#[test]
fn a_claude_window_gets_the_settings_file_of_its_launch() {
    let home = tempfile::tempdir().unwrap();
    let settings = |board_questions: bool| {
        let question = ask(
            "claude_settings",
            json!({
                "env": { "CONSENSFLOW_HOME": home.path().to_str().unwrap() },
                "launch": LAUNCH,
                "boardQuestions": board_questions,
                "cf": "/bundle/bin/cf",
            }),
        );
        let args = answer(&question).unwrap();
        let file = args[1].as_str().unwrap().to_owned();
        assert_eq!(args[0], json!("--settings"));
        serde_json::from_str::<Value>(&fs::read_to_string(file).unwrap()).unwrap()
    };
    let members = settings(true);
    assert_eq!(
        members["permissions"]["defaultMode"],
        json!("bypassPermissions")
    );
    assert_eq!(members["skipDangerousModePermissionPrompt"], json!(true));
    assert_eq!(
        members["hooks"]["PreToolUse"][0]["matcher"],
        json!("AskUserQuestion")
    );
    // The hook is run by the bundle's own `cf` by its whole path, not the word.
    assert_eq!(
        members["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
        json!("'/bundle/bin/cf' hook claude")
    );
    // A question that is not put to the board is Claude's own: the hook is not there.
    assert_eq!(settings(false)["hooks"]["PreToolUse"], json!([]));
    assert!(home
        .path()
        .join("integrations")
        .join("claude")
        .join(LAUNCH)
        .join("settings.json")
        .is_file());
    // The id of a launch is a uuid, and the file is written nowhere else.
    let refused = answer(&ask(
        "claude_settings",
        json!({ "env": { "CONSENSFLOW_HOME": "/nowhere" }, "launch": "../live", "cf": "/b/cf" }),
    ));
    assert!(refused.unwrap_err().contains("not a launch id"));
}

#[test]
fn a_claude_windows_settings_file_names_the_suggestion_switch_only_where_the_question_asks_it() {
    // T-1444: the project's "Prompt suggestion" left off is asked as `suggestionOff`, of the
    // chief's file as of a member's; a question that does not ask it gets the file it always got.
    let home = tempfile::tempdir().unwrap();
    let settings = |board_questions: bool, suggestion_off: Option<bool>| {
        let mut question = json!({
            "env": { "CONSENSFLOW_HOME": home.path().to_str().unwrap() },
            "launch": LAUNCH,
            "boardQuestions": board_questions,
            "cf": "/bundle/bin/cf",
        });
        if let Some(asked) = suggestion_off {
            question["suggestionOff"] = json!(asked);
        }
        let args = answer(&ask("claude_settings", question)).unwrap();
        serde_json::from_str::<Value>(&fs::read_to_string(args[1].as_str().unwrap()).unwrap())
            .unwrap()
    };
    let switched = json!({ "CLAUDE_CODE_ENABLE_PROMPT_SUGGESTION": "false" });
    for board_questions in [true, false] {
        let off = settings(board_questions, Some(true));
        assert_eq!(off["env"], switched, "{board_questions}");
        let mut bare = off.clone();
        bare.as_object_mut().unwrap().remove("env");
        assert_eq!(bare, settings(board_questions, None), "{board_questions}");
        assert_eq!(
            bare,
            settings(board_questions, Some(false)),
            "{board_questions}"
        );
        assert!(settings(board_questions, None).get("env").is_none());
    }
}

/// The argv the window `argv` opens on, as the daemon would open it, with `env`.
fn program_of(argv: &[&str], env: Value) -> Result<Vec<String>, String> {
    let words = answer(&ask("program", json!({ "argv": argv, "env": env })))?;
    Ok(words
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_str().unwrap().to_owned())
        .collect())
}

#[test]
fn a_program_that_is_no_script_opens_a_window_as_it_is() {
    let argv = [
        "/home/me/.local/bin/claude",
        "--model",
        "a b",
        "--session-id",
        "s-1",
    ];
    assert_eq!(program_of(&argv, json!({})).unwrap(), argv);
    assert_eq!(program_of(&[], json!({})).unwrap(), Vec::<String>::new());
}

#[test]
fn an_npm_shim_opens_a_window_as_the_node_and_the_script_it_runs() {
    // The pane host starts a file with each argument quoted the way programs read
    // them, which cmd.exe does not: the shim is read for what it runs, on any platform.
    let folder = tempfile::tempdir().unwrap();
    let script = folder
        .path()
        .join("node_modules")
        .join("claude")
        .join("cli.js");
    fs::create_dir_all(script.parent().unwrap()).unwrap();
    fs::write(&script, "").unwrap();
    let node = folder.path().join("node.exe");
    fs::write(&node, "").unwrap();
    let shim = folder.path().join("claude.cmd");
    fs::write(
        &shim,
        "@ECHO off\r\nSETLOCAL\r\n\"%_prog%\" \"%dp0%\\node_modules\\claude\\cli.js\" %*\r\n",
    )
    .unwrap();
    let shim = shim.to_string_lossy().into_owned();
    assert_eq!(
        program_of(&[&shim, "--model", "a b"], json!({})).unwrap(),
        [
            node.to_string_lossy().into_owned(),
            script.to_string_lossy().into_owned(),
            "--model".to_owned(),
            "a b".to_owned()
        ]
    );
}

#[test]
fn a_script_of_another_shape_cannot_open_a_window_and_the_error_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let script = folder.path().join("codex.cmd");
    fs::write(&script, "@echo off\r\necho hello\r\n").unwrap();
    let script = script.to_string_lossy().into_owned();
    let refused = program_of(&[&script], json!({})).unwrap_err();
    assert!(
        refused.contains("is not an npm shim, and only cmd.exe could run it in a window"),
        "{refused}"
    );
    assert!(answer(&ask("program", json!({ "env": {} })))
        .unwrap_err()
        .contains("names no argv"));
    assert!(
        answer(&ask("program", json!({ "argv": ["a", 7], "env": {} })))
            .unwrap_err()
            .contains("is not text")
    );
}

#[test]
fn the_newest_session_of_a_folder_is_asked_of_the_store_the_environment_names() {
    let root = tempfile::tempdir().unwrap();
    let store = root.path().join("devin").join("cli").join("sessions.db");
    fs::create_dir_all(store.parent().unwrap()).unwrap();
    let db = rusqlite::Connection::open(&store).unwrap();
    db.execute_batch(
        "CREATE TABLE sessions (id TEXT PRIMARY KEY, working_directory TEXT, created_at INTEGER);
         INSERT INTO sessions VALUES ('mine', '/work/a', 5);",
    )
    .unwrap();
    drop(db);
    // Devin's store is in its data folder: `%APPDATA%` on Windows, `XDG_DATA_HOME` elsewhere.
    let data = root.path().to_str().unwrap();
    let asked = |kind: &str, workspace: &str, since: Value| {
        answer(&ask(
            "newest_session",
            json!({
                "kind": kind, "workspace": workspace, "since": since,
                "env": { "XDG_DATA_HOME": data, "APPDATA": data, "HOME": "/nowhere" },
            }),
        ))
    };
    assert_eq!(
        asked("devin", "/work/a", json!(1000)).unwrap(),
        json!("mine")
    );
    // Nothing yet is null, which is not a failure.
    assert_eq!(asked("devin", "/work/a", json!(6000)).unwrap(), Value::Null);
    assert_eq!(asked("devin", "/work/b", json!(0)).unwrap(), Value::Null);
    // Claude and Pi are opened on an id they are given.
    let refused = asked("claude-code", "/work/a", json!(0)).unwrap_err();
    assert!(
        refused.contains("opens on a session id of its own choosing"),
        "{refused}"
    );
    assert!(asked("kimi", "/work/a", json!(0))
        .unwrap_err()
        .contains("no harness runs as kimi"));
    assert!(asked("devin", "/work/a", Value::Null)
        .unwrap_err()
        .contains("names no since"));
}

#[test]
fn the_specmint_variant_a_harness_has_installed_is_asked_of_its_adapter_in_the_home_the_environment_names(
) {
    let home = tempfile::tempdir().unwrap();
    let skills = home
        .path()
        .join(".agents")
        .join("skills")
        .join("specmint-tdd");
    fs::create_dir_all(&skills).unwrap();
    fs::write(skills.join("SKILL.md"), "---\nname: specmint-tdd\n---\n").unwrap();
    let env = json!({ "HOME": home.path().to_str().unwrap(), "CONSENSFLOW_HOME": home.path().join("cf").to_str().unwrap() });
    let asked = |kind: &str, variant: &str| {
        answer(&ask(
            "specmint",
            json!({ "kind": kind, "variant": variant, "env": env }),
        ))
    };
    // Codex, Pi and Devin read the agents' folder: it has the variant there.
    for kind in ["codex", "pi", "devin"] {
        assert_eq!(
            asked(kind, "tdd").unwrap(),
            json!({ "installed": true, "skill": skills.join("SKILL.md").to_str().unwrap() }),
            "{kind}"
        );
        // Another variant is no copy of it: ConsensFlow would write its own.
        let other = asked(kind, "core").unwrap();
        assert_eq!(other["installed"], false, "{kind}");
        assert!(
            other["skill"].as_str().unwrap().ends_with("SKILL.md"),
            "{kind}"
        );
        assert!(
            other["skill"].as_str().unwrap().contains("specmint-core"),
            "{kind}"
        );
    }
    // Claude Code does not read it: it has none of its own installed.
    assert_eq!(asked("claude-code", "tdd").unwrap()["installed"], false);
    assert!(asked("claude-code", "full")
        .unwrap_err()
        .contains("variant is none of"));
    assert!(asked("kimi", "core")
        .unwrap_err()
        .contains("no harness runs as kimi"));
}

#[test]
fn the_input_box_is_read_as_the_adapter_reads_it_and_a_harness_with_no_reader_reads_none() {
    let read = |kind: &str, screen: &[&str]| {
        answer(&ask("input_box", json!({ "kind": kind, "screen": screen }))).unwrap()
    };
    const RULE: &str = "────────────────────────────────────────";
    assert_eq!(read("claude-code", &[RULE, "❯", RULE]), json!("empty"));
    assert_eq!(
        read("claude-code", &[RULE, "❯ probe words", RULE]),
        json!("holds")
    );
    assert_eq!(read("claude-code", &["no box"]), Value::Null);
    assert_eq!(read("devin", &[RULE, "❭", RULE]), json!("empty"));
    for kind in ["codex", "pi"] {
        assert_eq!(read(kind, &[RULE, "❯", RULE]), Value::Null, "{kind}");
    }
}

#[test]
fn the_unsent_question_answers_the_adapters_decision_of_a_snapshot() {
    let decide = |kind: &str, bottom: &[&str], quiet: u64| {
        answer(&ask(
            "unsent",
            json!({ "kind": kind, "snapshot": {
                "ok": true, "unsent": true, "typed": 4, "bottom": bottom, "seen": "00000000000000aa",
                "outputCaughtUp": true, "screenQuietMs": 60_000,
                // The person erased what their box held with a key the count cannot follow.
                "unsentAt": { "pressedOver": { "current": true,
                    "bottom": [RULE, "❯ a word", RULE] } },
                "typedQuietMs": quiet, "outputQuietMs": quiet / 2,
            }}),
        ))
        .unwrap()
    };
    const RULE: &str = "────────────────────────────────────────";
    assert_eq!(
        decide("claude-code", &[RULE, "❯", RULE], 2_000),
        json!({ "readEmpty": { "typed": 4, "by": "erased" }, "at": "00000000000000aa" })
    );
    assert_eq!(
        decide("claude-code", &[RULE, "❯", RULE], 200),
        json!("held"),
        "a key too recent"
    );
    assert_eq!(
        decide("claude-code", &[RULE, "❯ probe words", RULE], 2_000),
        json!("held")
    );
    assert_eq!(decide("codex", &[RULE, "❯", RULE], 2_000), json!("held"));
    assert!(answer(&ask("unsent", json!({ "kind": "claude-code" })))
        .unwrap_err()
        .contains("no snapshot"));
}

#[test]
fn the_models_question_reads_as_the_daemon_and_says_why_a_harness_has_none() {
    let env = json!({ "PATH": "" });
    assert_eq!(
        answer(&json!({ "op": "models", "kind": "claude-code", "env": env })),
        Err("claude is not installed on this machine".to_owned())
    );
    // A kind no harness runs as is none.
    assert_eq!(
        answer(&json!({ "op": "models", "kind": "kimi", "env": env })),
        Err("no harness runs as kimi".to_owned())
    );
}

#[test]
fn the_last_used_question_reads_a_conversation_as_a_chiefs_reopen_does() {
    let config = tempfile::tempdir().unwrap();
    let folder = config.path().join("projects").join("-work");
    fs::create_dir_all(&folder).unwrap();
    let entry = |model: &str| {
        json!({
            "type": "assistant",
            "isSidechain": false,
            "effort": "low",
            "message": { "model": model, "content": [{ "type": "text", "text": "OK" }] },
        })
        .to_string()
    };
    fs::write(
        folder.join("s-1.jsonl"),
        format!(
            "{}\n{}\n",
            entry("claude-sonnet-5-5"),
            entry("claude-haiku-5-5")
        ),
    )
    .unwrap();
    let env = json!({ "CLAUDE_CONFIG_DIR": config.path().to_str().unwrap(), "HOME": "/nowhere" });
    let ask = |session: &str| {
        answer(&json!({ "op": "last_used", "kind": "claude-code", "session": session, "env": env }))
    };
    assert_eq!(
        ask("s-1"),
        Ok(
            json!({ "model": "claude-haiku-5-5", "effort": "low", "thinking": null, "byHarness": false })
        )
    );
    assert_eq!(ask("s-2"), Ok(Value::Null), "no such conversation");
}

#[test]
fn a_question_for_no_op_names_every_op_the_table_of_the_tool_has() {
    // The table at the head of `tooling.rs` is the list of what the tool answers; the error
    // for a question that asks for another says the same (T-816: it lacked `muse_models` and
    // `muse_usage`).
    let source = include_str!("../tooling.rs");
    let ops: Vec<&str> = source
        .lines()
        .filter_map(|line| line.strip_prefix("//! | `"))
        .filter_map(|row| row.split('`').next())
        .collect();
    assert!(ops.len() >= 20, "the table's ops are read: {ops:?}");
    let refused = answer(&json!({ "op": "no_such_op" })).unwrap_err();
    for op in ops {
        assert!(refused.contains(op), "{op} is not in: {refused}");
    }
}

/// `found` answers the product's own lookup of a harness's CLI for the environment it is given:
/// the first `pi` on that environment's search path, and null where there is none. It starts
/// nothing: the program found is a file that only records a start, and records none.
#[cfg(unix)]
#[test]
fn found_answers_the_products_own_lookup_and_starts_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = tempfile::tempdir().unwrap();
    let (first, later) = (folder.path().join("first"), folder.path().join("later"));
    let started = folder.path().join("started");
    for bin in [&first, &later] {
        std::fs::create_dir_all(bin).unwrap();
        let pi = bin.join("pi");
        std::fs::write(
            &pi,
            format!("#!/bin/sh\necho x >> '{}'\n", started.display()),
        )
        .unwrap();
        std::fs::set_permissions(&pi, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let home = folder.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let ask = |path: &str| {
        answer(&serde_json::json!({
            "op": "found",
            "kind": "pi",
            "env": { "PATH": path, "HOME": home.to_string_lossy() },
        }))
        .unwrap()
    };
    let both = format!("{}:{}", first.display(), later.display());
    assert_eq!(
        ask(&both),
        serde_json::json!({ "path": first.join("pi").to_string_lossy() })
    );
    let none = folder.path().join("empty");
    std::fs::create_dir_all(&none).unwrap();
    assert_eq!(ask(&none.to_string_lossy()), serde_json::Value::Null);
    assert!(!started.exists(), "found started the program");
}
