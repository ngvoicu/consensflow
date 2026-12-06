//! Claude Code's adapter, as Node's Claude adapter suite held it (TEST-BDC-05,
//! IMPL-BDC-06), each case under its sentence: how a Claude window is launched,
//! how a message reaches it, and what Claude's own records say about it. Each
//! test gets a throwaway home, Claude config folder and a stand-in `claude` on
//! PATH.
//!
//! A window comes only from a prepare here, where Node's tests made up a
//! launch bag: a test of a window on a known conversation prepares it as
//! that conversation resumed.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::Path;
use std::rc::Rc;

use cf_base::env::Env;
use cf_base::path;
use cf_harness::claude::ClaudeAdapter;
use cf_harness::contract::{
    Adapter, Admission, Agent, Held, HostError, Launch, LaunchId, Pane, Prepared, Question,
    Readiness, Specs, Waiting, Window,
};
use cf_harness::records::Role;
use cf_harness::testing::{
    fake_executable, finished, AnsweringHost, Fakes, OtherProcess, FIRST_MESSAGE_MS,
};
use cf_proto::agents::Harness;
use cf_proto::specs::Variant;
use serde_json::{json, Map, Value};
use tempfile::TempDir;

mod advisor_off;
mod agents;
mod closed_at_rest;
mod compact_cancelled;
mod compaction_window;
mod dialogs;
mod follows;
mod moves;
#[cfg(unix)]
mod off_thread;
mod outside;
#[cfg(unix)]
mod plan_off_thread;
mod private_folders;
mod prompt_suggestion_off;
mod relaunched;
mod resumed;
mod specs;
mod stops;
mod typed_line;

/// The launch's id: a uuid, as the engine mints one (Node's tests took any
/// filename-safe word).
const LAUNCH: &str = "0a1b2c3d-4e5f-4061-8a7b-9c0d1e2f3a4b";
const TASK: &str = "[ConsensFlow m-1 · T-1 · task from @chief]\nWrite the parser";
/// A process id no process has.
const DEAD: u32 = 999_999;

/// A throwaway home, Claude config folder and a stand-in `claude` on PATH.
struct Home {
    root: String,
    vars: Vec<(String, String)>,
    executable: String,
    _dir: TempDir,
}

/// An adapter of windows that run with `env`, served by fakes, its bundle
/// under `root`.
fn adapter(env: &Env, root: &Path) -> ClaudeAdapter {
    ClaudeAdapter::new(&Fakes::new(env).services(env, root))
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("cf-claude-adapter-")
            .tempdir()
            .unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let vars: Vec<(String, String)> = [
            ("HOME", "home"),
            ("CONSENSFLOW_HOME", "consensflow"),
            ("CLAUDE_CONFIG_DIR", "claude"),
            ("PATH", "bin"),
        ]
        .into_iter()
        .map(|(name, folder)| (name.to_owned(), path::join(&[&root, folder])))
        .collect();
        fs::create_dir_all(dir.path().join("bin")).unwrap();
        let executable = fake_executable(&dir.path().join("bin").join("claude"));
        Self {
            _dir: dir,
            root,
            vars,
            executable: executable.to_string_lossy().into_owned(),
        }
    }

    fn var(&self, name: &str) -> &str {
        let found = self.vars.iter().find(|(held, _)| held == name);
        &found.unwrap().1
    }

    fn env(&self) -> Env {
        Env::from_vars(self.vars.iter().cloned())
    }

    /// An adapter of windows that run with this home's environment.
    fn adapter(&self) -> ClaudeAdapter {
        adapter(&self.env(), Path::new(&self.root))
    }

    /// The transcript of `session`, in Claude's project folder for /work/app.
    fn transcript(&self, session: &str, lines: &[String]) {
        let folder = path::join(&[self.var("CLAUDE_CONFIG_DIR"), "projects", "-work-app"]);
        fs::create_dir_all(&folder).unwrap();
        let file = path::join(&[&folder, &format!("{session}.jsonl")]);
        fs::write(file, lines.concat()).unwrap();
    }

    /// Claude's own status file of the live process `pid`.
    fn status(&self, session: &str, fields: &Value, pid: u32) {
        let folder = path::join(&[self.var("CLAUDE_CONFIG_DIR"), "sessions"]);
        fs::create_dir_all(&folder).unwrap();
        let mut row = Map::new();
        row.insert("pid".to_owned(), json!(pid));
        row.insert("sessionId".to_owned(), json!(session));
        row.insert("kind".to_owned(), json!("interactive"));
        row.extend(fields.as_object().unwrap().clone());
        let file = path::join(&[&folder, &format!("{pid}.json")]);
        fs::write(file, Value::Object(row).to_string()).unwrap();
    }

    /// Where the launch's own files are.
    fn launch_folder(&self) -> String {
        path::join(&[
            self.var("CONSENSFLOW_HOME"),
            "integrations",
            "claude",
            LAUNCH,
        ])
    }
}

/// A launch to prepare: a worker's, unless a test changes it.
struct Request {
    role: &'static str,
    handle: &'static str,
    instructions: &'static str,
    resume: Option<String>,
    /// The program of the window before was proven gone: the pane host named
    /// none it could not end.
    previous_gone: bool,
    message: Option<String>,
    agent: Option<Agent<'static>>,
    /// The Specmint variant a chief is given, where its project has specs on.
    specs: Option<Variant>,
    /// The size the project chose for its members' windows to compact at.
    compaction: Option<u32>,
    /// Whether the project has its members run without Claude Code's own advisor tool.
    advisor_off: bool,
    /// Whether the project has Claude Code's prompt suggestion off for its windows.
    suggestion_off: bool,
    /// The folder its project keeps its specs in, relative to the project.
    folder: &'static str,
    /// The project's folder, where the window opens.
    directory: String,
    also: Vec<&'static str>,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            role: "worker",
            handle: "zeus",
            instructions: "# ConsensFlow worker\n\nRole text for the test.",
            resume: None,
            previous_gone: true,
            message: Some(TASK.to_owned()),
            agent: Some(Agent {
                model: Some("claude-sonnet-5"),
                effort: Some("high"),
                thinking: None,
                designer: false,
            }),
            specs: None,
            compaction: None,
            advisor_off: false,
            suggestion_off: false,
            folder: ".specs",
            also: Vec::new(),
            directory: "/work/app".to_owned(),
        }
    }
}

impl Request {
    /// A chief's launch: no model of its own, no first message.
    fn chief() -> Self {
        Self {
            role: "chief",
            handle: "chief",
            agent: None,
            message: None,
            ..Self::default()
        }
    }

    /// A window on the conversation `session`, opened again.
    fn resumed(session: &str) -> Self {
        Self {
            resume: Some(session.to_owned()),
            message: None,
            ..Self::default()
        }
    }
}

fn prepare(adapter: &ClaudeAdapter, request: &Request) -> Result<Prepared, String> {
    let id = LaunchId::new(LAUNCH).unwrap();
    let skill = request
        .specs
        .map(|variant| adapter.specmint(variant, request.folder).unwrap());
    let launch = Launch {
        id: &id,
        project: 1,
        handle: request.handle,
        role: request.role,
        directory: &request.directory,
        also: &request.also,
        resume: request.resume.as_deref(),
        previous_gone: request.previous_gone,
        message: request.message.as_deref(),
        agent: request.agent,
        instructions: request.instructions,
        specs: request
            .specs
            .zip(skill.as_ref())
            .map(|(variant, skill)| Specs {
                variant,
                folder: request.folder,
                skill,
            }),
        compaction: request.compaction,
        advisor_off: request.advisor_off,
        suggestion_off: request.suggestion_off,
        first_message_ms: FIRST_MESSAGE_MS,
        starts_given_up: 0,
    };
    finished(adapter.prepare(&launch))
}

/// The window of a prepared launch.
fn window(adapter: &ClaudeAdapter, request: &Request) -> Rc<dyn Window> {
    prepare(adapter, request).unwrap().window
}

/// One Claude transcript line, in the shape Claude Code writes, at second `n`.
fn record(session: &str, n: u32, fields: &Value) -> String {
    let mut line = Map::new();
    line.insert("sessionId".to_owned(), json!(session));
    line.insert("version".to_owned(), json!("2.1.277"));
    line.insert(
        "timestamp".to_owned(),
        json!(format!("2026-09-19T12:00:{n:02}.000Z")),
    );
    line.insert("uuid".to_owned(), json!(format!("{session}-{n}")));
    line.extend(fields.as_object().unwrap().clone());
    format!("{}\n", Value::Object(line))
}

fn user_line(session: &str, n: u32, text: &str) -> String {
    record(
        session,
        n,
        &json!({ "type": "user", "message": { "role": "user", "content": text } }),
    )
}

fn answer_line(session: &str, n: u32, text: &str) -> String {
    let message = json!({
        "id": format!("{session}-message-{n}"),
        "role": "assistant",
        "content": [{ "type": "text", "text": text }],
        "stop_reason": "end_turn",
    });
    record(
        session,
        n,
        &json!({ "type": "assistant", "message": message }),
    )
}

fn stop_line(session: &str, n: u32) -> String {
    let fields = json!({
        "type": "system",
        "subtype": "stop_hook_summary",
        "preventedContinuation": false,
        "hookCount": 1,
    });
    record(session, n, &fields)
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|&word| word.to_owned()).collect()
}

/// This test's own process: a live one.
fn me() -> u32 {
    std::process::id()
}

#[test]
fn launches_a_fresh_worker_on_its_own_session_id_in_full_permission_mode_its_task_on_no_command_line(
) {
    let home = Home::new();
    let plan = prepare(&home.adapter(), &Request::default()).unwrap();
    let session = plan.native_session.clone().unwrap();
    assert!(
        session.len() == 36
            && session
                .bytes()
                .all(|byte| byte == b'-' || byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
        "{session}"
    );
    let settings = path::join(&[&home.launch_folder(), "settings.json"]);
    let roles = path::join(&[&home.launch_folder(), "role"]);
    let skill = path::join(&[
        &roles,
        ".claude",
        "skills",
        "consensflow-worker",
        "SKILL.md",
    ]);
    let mut argv = vec![
        home.executable.clone(),
        "--settings".to_owned(),
        settings.clone(),
    ];
    argv.extend(["--add-dir".to_owned(), roles]);
    argv.extend(["--append-system-prompt-file".to_owned(), skill]);
    argv.extend(words(&["--system-prompt-snapshot", "off", "--session-id"]));
    argv.push(session);
    argv.extend(words(&[
        "--model",
        "claude-sonnet-5",
        "--effort",
        "high",
        "--permission-mode",
        "bypassPermissions",
    ]));
    // Its task is pasted once the window is up (`FirstMessage::Delivered`): every
    // process on the machine reads a command line.
    assert_eq!(plan.argv, argv);
    assert!(plan.argv.iter().all(|word| !word.contains(TASK)));
    // Nothing of the window's environment moves its PATH, so cf stays usable inside it; its
    // one variable turns Claude Code's surveys off (T-1183).
    assert_eq!(
        plan.env,
        [(
            "CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY".to_owned(),
            "1".to_owned()
        )],
        "cf stays usable inside the window"
    );
    assert_eq!(plan.drop_env, ["ANTHROPIC_API_KEY"]);
    let written: Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(written["permissions"]["defaultMode"], "bypassPermissions");
    assert_eq!(written["skipDangerousModePermissionPrompt"], true);
    // Messages from other Claude sessions keep Claude's own approval hold:
    // ConsensFlow pastes its messages, so nothing of its own comes that way.
    assert!(written.get("crossSessionInbound").is_none());
    assert_eq!(
        written["hooks"]["Stop"],
        json!([{ "hooks": [{ "type": "command", "command": "exit 0" }] }])
    );
    // The bundle's own `cf` by its whole path, quoted: Claude Code's Git Bash on Windows is
    // a login shell, whose PATH puts the user's `~/bin` before the window's folder
    // (2.1.312, 2026-10-31), so the word `cf` there can be another program.
    let cf = format!(
        "{}/bundle/bin/cf{}",
        home.root.replace('\\', "/"),
        if cfg!(windows) { ".exe" } else { "" }
    );
    assert_eq!(
        written["hooks"]["PreToolUse"],
        json!([{
            "matcher": "AskUserQuestion",
            "hooks": [{ "type": "command", "command": format!("'{cf}' hook claude"), "timeout": 3600 }],
        }]),
        "Claude's question tool is answered from the board, for an hour, then in the window"
    );
}

#[test]
fn starts_a_member_with_the_humans_mcp_servers_connectors_and_browser_as_it_starts_the_chief_neither_command_line_switches_them_off(
) {
    let home = Home::new();
    let adapter = home.adapter();
    let member = prepare(&adapter, &Request::default()).unwrap();
    let chief = prepare(&adapter, &Request::chief()).unwrap();
    // What a command line could say of them: a flag that names MCP or the browser.
    let switches = |plan: &Prepared| -> Vec<String> {
        plan.argv
            .iter()
            .filter(|arg| arg.starts_with('-'))
            .filter(|flag| {
                let flag = flag.to_ascii_lowercase();
                flag.contains("mcp") || flag.contains("chrome")
            })
            .cloned()
            .collect()
    };
    assert_eq!(switches(&chief), Vec::<String>::new());
    assert_eq!(switches(&member), switches(&chief));
}

#[test]
fn gives_the_chief_claude_s_own_question_dialog_no_hook_puts_its_questions_on_the_board() {
    let home = Home::new();
    let chief = prepare(&home.adapter(), &Request::chief()).unwrap();
    let at = chief
        .argv
        .iter()
        .position(|arg| arg == "--settings")
        .unwrap();
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&chief.argv[at + 1]).unwrap()).unwrap();
    assert_eq!(settings["hooks"]["PreToolUse"], json!([]));
}

/// Each folder named with `--add-dir`, in order.
fn added(prepared: &Prepared) -> Vec<String> {
    prepared
        .argv
        .windows(2)
        .filter(|pair| pair[0] == "--add-dir")
        .map(|pair| pair[1].clone())
        .collect()
}

#[test]
fn adds_a_launchs_further_folders_after_its_own_and_a_launch_with_none_as_it_was() {
    let home = Home::new();
    let adapter = home.adapter();
    // On one conversation, so that no session id differs.
    let chief = || Request {
        resume: Some("0b1c2d3e-4f50-4617-8a9b-0c1d2e3f4a5b".to_owned()),
        ..Request::chief()
    };
    let plain = prepare(&adapter, &chief()).unwrap();
    let request = Request {
        also: vec!["/copies/1-abcdef"],
        ..chief()
    };
    let given = prepare(&adapter, &request).unwrap();
    let mut expected = added(&plain);
    expected.push("/copies/1-abcdef".to_owned());
    assert_eq!(added(&given), expected);
    // Everything else of the command line is the same.
    let mut without = given.argv.clone();
    let at = without
        .iter()
        .position(|word| word == "/copies/1-abcdef")
        .unwrap();
    without.drain(at - 1..=at);
    assert_eq!(without, plain.argv);
}

#[test]
fn resumes_a_conversation_on_the_session_it_already_has() {
    let home = Home::new();
    let session = "0f8fad5b-d9cb-469f-a165-70867728950e";
    home.transcript(session, &[user_line(session, 1, "Write the parser")]);
    let plan = prepare(&home.adapter(), &Request::resumed(session)).unwrap();
    assert_eq!(plan.native_session.as_deref(), Some(session));
    assert_eq!(
        plan.argv[9..],
        words(&[
            "--resume",
            session,
            "--model",
            "claude-sonnet-5",
            "--effort",
            "high",
            "--permission-mode",
            "bypassPermissions",
        ])
    );
}

#[test]
fn starts_afresh_under_the_same_id_a_conversation_claude_never_kept_instead_of_resuming_nothing() {
    let home = Home::new();
    // A window opened by hand and lost before anything was said in it:
    // Claude kept no record, and `--resume` would say "No conversation found".
    let session = "6a2f41ac-8c1d-4c55-9b4e-2f1e8a3d9c70";
    let request = Request {
        message: Some("Review T-1".to_owned()),
        ..Request::resumed(session)
    };
    let plan = prepare(&home.adapter(), &request).unwrap();
    assert_eq!(plan.native_session.as_deref(), Some(session));
    assert!(!plan.argv.iter().any(|arg| arg == "--resume"));
    let at = plan
        .argv
        .iter()
        .position(|arg| arg == "--session-id")
        .unwrap();
    assert_eq!(plan.argv[at..at + 2], words(&["--session-id", session]));
    assert!(
        plan.argv.iter().all(|word| !word.contains("Review T-1")),
        "the brief is pasted once the window is up"
    );
}

#[test]
fn can_go_on_with_a_conversation_whose_transcript_claude_kept_and_not_with_one_it_kept_none_of() {
    let home = Home::new();
    let session = "0f8fad5b-d9cb-469f-a165-70867728950e";
    let claude = home.adapter();
    assert_eq!(
        finished(claude.resumable(session)),
        Some(false),
        "nothing was said in it: Claude kept no transcript"
    );
    home.transcript(session, &[user_line(session, 1, "Write the parser")]);
    assert_eq!(finished(claude.resumable(session)), Some(true));
    assert_eq!(
        finished(claude.resumable("6a2f41ac-8c1d-4c55-9b4e-2f1e8a3d9c70")),
        Some(false),
        "another conversation's"
    );
    // Where its folder cannot be looked for, Claude cannot tell.
    let nowhere = adapter(&Env::default(), Path::new(&home.root));
    assert_eq!(finished(nowhere.resumable(session)), None);
}

#[test]
fn gives_a_chief_its_role_instructions_and_no_model_of_its_own() {
    let home = Home::new();
    let request = Request {
        instructions: "CHIEF INSTRUCTIONS",
        ..Request::chief()
    };
    let plan = prepare(&home.adapter(), &request).unwrap();
    let at = plan
        .argv
        .iter()
        .position(|arg| arg == "--append-system-prompt-file")
        .unwrap();
    let file = plan.argv[at + 1].replace('\\', "/");
    assert!(
        file.contains(&format!("integrations/claude/{LAUNCH}/role/"))
            && file.ends_with("consensflow-chief/SKILL.md"),
        "{file}"
    );
    // Its front matter says no model may load it as a skill: a sub-agent lists none.
    assert_eq!(
        fs::read_to_string(&plan.argv[at + 1]).unwrap(),
        "---\ndisable-model-invocation: true\n---\n\nCHIEF INSTRUCTIONS"
    );
    assert!(!plan.argv.iter().any(|arg| arg == "--model"));
}

#[test]
fn refuses_to_launch_when_claude_is_not_installed() {
    let home = Home::new();
    let mut vars = home.vars.clone();
    vars.retain(|(name, _)| name != "PATH");
    vars.push(("PATH".to_owned(), "/nowhere".to_owned()));
    let adapter = adapter(&Env::from_vars(vars), Path::new(&home.root));
    let Err(refused) = prepare(&adapter, &Request::default()) else {
        panic!("a launch with no claude");
    };
    assert!(refused.contains("claude is not installed"), "{refused}");
}

#[test]
fn reads_the_conversation_from_the_transcript_and_waits_for_claude_itself_to_say_the_window_is_idle(
) {
    let home = Home::new();
    let session = "1b4e28ba-2fa1-41d2-883f-0016d3cca427";
    home.transcript(
        session,
        &[
            user_line(session, 1, TASK),
            answer_line(session, 2, "Parser done"),
            stop_line(session, 3),
        ],
    );
    let window = window(&home.adapter(), &Request::resumed(session));
    // A transcript that settled before this window opened is not the window
    // at its prompt: Claude's own status says when it is.
    let observed = finished(window.observe()).unwrap();
    assert!(!observed.settled, "no word from Claude yet");
    home.status(session, &json!({ "status": "idle" }), me());
    let observed = finished(window.observe()).unwrap();
    assert!(observed.settled);
    assert_eq!(observed.waiting, None);
    let items: Vec<(Role, &str, bool)> = observed
        .items()
        .iter()
        .map(|item| (item.role, &*item.text, item.complete))
        .collect();
    assert_eq!(
        items,
        [
            (Role::User, TASK, true),
            (Role::Assistant, "Parser done", true)
        ]
    );

    let waiting = json!({ "status": "waiting", "waitingFor": "permission to run a command" });
    home.status(session, &waiting, me());
    let observed = finished(window.observe()).unwrap();
    assert!(!observed.settled);
    assert_eq!(
        observed.waiting,
        Some(Waiting {
            reason: Some("permission to run a command".to_owned())
        })
    );

    home.status(session, &json!({ "status": "busy" }), me());
    assert!(!finished(window.observe()).unwrap().settled);
}

#[test]
fn counts_a_new_window_with_no_transcript_yet_as_idle_once_claude_says_so() {
    let home = Home::new();
    let session = "e2c56db5-dffb-48d2-b060-d0f5a71096e0";
    let window = window(&home.adapter(), &Request::resumed(session));
    let before = finished(window.observe()).unwrap();
    assert!(
        !before.settled && before.items().is_empty(),
        "still starting"
    );
    home.status(session, &json!({ "status": "idle" }), me());
    let after = finished(window.observe()).unwrap();
    assert!(after.settled && after.items().is_empty());
}

/// A host whose window can always be read, with no paste on its way.
fn readable() -> AnsweringHost<impl Fn(&str) -> Result<Value, HostError>> {
    AnsweringHost::new(|op| {
        Ok(if op == "pane.snapshot" {
            json!({ "ok": true, "pasteInFlight": false })
        } else {
            json!({ "ok": false })
        })
    })
}

#[test]
fn follows_the_window_to_the_conversation_a_clear_or_resume_left_it_on() {
    let home = Home::new();
    let first = "1b4e28ba-2fa1-41d2-883f-0016d3cca427";
    let cleared = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
    let host = readable();
    let pane = Pane {
        id: "s1-chief".to_owned(),
        generation: 1,
    };
    home.transcript(
        first,
        &[
            user_line(first, 1, "hello"),
            answer_line(first, 2, "Hi"),
            stop_line(first, 3),
        ],
    );
    let window = window(&home.adapter(), &Request::resumed(first));
    home.status(first, &json!({ "status": "idle" }), me());
    assert!(finished(window.observe()).unwrap().settled);
    assert_eq!(finished(window.ready(&host, &pane)), Ok(Readiness::Ready));

    // /clear: the window's own Claude process now names another conversation.
    home.status(cleared, &json!({ "status": "idle" }), me());
    let observed = finished(window.observe()).unwrap();
    assert_eq!(observed.switched.as_deref(), Some(cleared));
    assert!(!observed.settled);
    let texts: Vec<&str> = observed.items().iter().map(|item| &*item.text).collect();
    assert_eq!(texts, ["hello", "Hi"], "the old conversation's last look");
    assert_eq!(
        finished(window.ready(&host, &pane)),
        Ok(Readiness::Held(Held::ShowsAnother))
    );

    // The dispatcher follows the window: the launch names the new conversation.
    window.follow(cleared);
    home.transcript(
        cleared,
        &[
            user_line(cleared, 1, "fresh start"),
            answer_line(cleared, 2, "Ready"),
            stop_line(cleared, 3),
        ],
    );
    let followed = finished(window.observe()).unwrap();
    assert_eq!(followed.switched, None);
    assert!(followed.settled);
    let texts: Vec<&str> = followed.items().iter().map(|item| &*item.text).collect();
    assert_eq!(texts, ["fresh start", "Ready"]);
    assert_eq!(finished(window.ready(&host, &pane)), Ok(Readiness::Ready));
}

#[test]
fn follows_a_clear_before_the_first_look_by_the_status_file_named_after_the_windows_process() {
    let home = Home::new();
    let adapter = home.adapter();
    let first = "1b4e28ba-2fa1-41d2-883f-0016d3cca427";
    let cleared = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
    // The pane host named the window's process, whose Claude was cleared
    // before ConsensFlow first looked; another Claude still shows the
    // launch's conversation (the human resumed it elsewhere).
    let other = OtherProcess::start();
    home.status(cleared, &json!({ "status": "idle" }), me());
    home.status(first, &json!({ "status": "idle" }), other.pid());
    let named = window(&adapter, &Request::resumed(first));
    named.opened(Some(me()));
    let observed = finished(named.observe()).unwrap();
    assert_eq!(observed.switched.as_deref(), Some(cleared));
    // Unnamed, the window's process is the first whose file names the
    // launch's conversation, as it always was: here, the wrong one.
    let guessed = finished(window(&adapter, &Request::resumed(first)).observe()).unwrap();
    assert_eq!((guessed.switched, guessed.settled), (None, true));
}

#[test]
fn takes_the_first_status_file_naming_the_launchs_conversation_when_none_is_named_after_the_windows_process(
) {
    let home = Home::new();
    let first = "1b4e28ba-2fa1-41d2-883f-0016d3cca427";
    let cleared = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
    // Claude may run as another process than the pane's own child (one it
    // starts in its place): no status file is named after the child.
    let window = window(&home.adapter(), &Request::resumed(first));
    window.opened(Some(DEAD));
    home.status(first, &json!({ "status": "idle" }), me());
    assert!(finished(window.observe()).unwrap().settled);
    // That process is the window's from then on: a /clear in it is followed.
    home.status(cleared, &json!({ "status": "idle" }), me());
    let observed = finished(window.observe()).unwrap();
    assert_eq!(observed.switched.as_deref(), Some(cleared));
}

#[test]
fn gives_the_window_text_it_can_take_and_leaves_a_paste_the_bridge_lost_uncertain() {
    let home = Home::new();
    let adapter = home.adapter();
    // Node's case began with half a surrogate pair, which it dropped: a Rust
    // text holds none.
    let text = "half  of it, \u{1b}[31mred\u{1b}[0m and 50%\r60%";
    let taken = "half  of it, \u{241b}[31mred\u{241b}[0m and 50%\u{240d}60%";
    let request = Request {
        message: Some(text.to_owned()),
        ..Request::default()
    };
    let plan = prepare(&adapter, &request).unwrap();
    assert!(plan.argv.iter().all(|word| word != taken && word != text));
    let answer: RefCell<Result<Value, HostError>> = RefCell::new(Ok(json!({ "ok": true })));
    let host = AnsweringHost::new(|op| {
        if op == "pane.snapshot" {
            return Ok(json!({
                "ok": true, "typed": 0, "seen": "00000000000000aa", "bottom": [], "outputCaughtUp": true,
            }));
        }
        answer.borrow().clone()
    });
    let pane = Pane {
        id: "s1-zeus".to_owned(),
        generation: 7,
    };
    let deliver = || finished(plan.window.deliver(&host, &pane, text)).unwrap();
    assert_eq!(
        deliver(),
        Admission::Admitted {
            queued: false,
            paste: None
        }
    );
    let pasted = host.asked.borrow().last().unwrap().1["body"].clone();
    assert_eq!(pasted, taken);
    let uncertain = |reason: &str| Admission::Uncertain {
        reason: reason.to_owned(),
        paste: None,
    };
    // The bridge's own deadline, or its end, after the paste went out.
    *answer.borrow_mut() = Ok(json!({ "ok": false, "error": "deadline" }));
    assert_eq!(deliver(), uncertain("deadline"));
    *answer.borrow_mut() = Err(HostError {
        error: Some("eof".to_owned()),
        message: "eof".to_owned(),
    });
    assert_eq!(deliver(), uncertain("eof"));
    // The host's word: refused before a byte, or failed once bytes went out.
    *answer.borrow_mut() = Ok(json!({
        "ok": false, "admitted": false, "bytesWritten": 0, "error": "stale", "cause": "stale pane",
    }));
    assert_eq!(
        deliver(),
        Admission::Refused {
            reason: "stale pane".to_owned()
        }
    );
    *answer.borrow_mut() = Ok(json!({
        "ok": false, "admitted": null, "error": "uncertain", "cause": "broken pipe",
    }));
    assert_eq!(deliver(), uncertain("broken pipe"));
}

#[test]
fn pastes_a_message_into_the_window_waiting_for_a_paste_on_its_way_and_for_what_the_human_has_not_sent(
) {
    let home = Home::new();
    let paste_in_flight = Cell::new(false);
    let unsent = Cell::new(false);
    let host = AnsweringHost::new(|op| {
        Ok(match op {
            "pane.snapshot" => json!({
                "ok": true, "pasteInFlight": paste_in_flight.get(), "unsent": unsent.get(),
            }),
            "pane.write_paste" => json!({ "ok": true }),
            _ => json!({ "ok": false, "error": "unexpected" }),
        })
    });
    let pane = Pane {
        id: "s1-zeus".to_owned(),
        generation: 7,
    };
    let window = window(
        &home.adapter(),
        &Request::resumed("e2c56db5-dffb-48d2-b060-d0f5a71096e0"),
    );
    assert_eq!(finished(window.ready(&host, &pane)), Ok(Readiness::Ready));
    assert_eq!(
        finished(window.deliver(&host, &pane, "hello")),
        Ok(Admission::Admitted {
            queued: false,
            paste: None
        })
    );
    let pasted = host.asked.borrow().last().unwrap().clone();
    assert_eq!(pasted.0, "pane.write_paste");
    assert_eq!(pasted.1["body"], "hello");
    assert!(pasted.1.get("readEmpty").is_none() && pasted.1.get("clearFirst").is_none());
    paste_in_flight.set(true);
    assert_eq!(
        finished(window.ready(&host, &pane)),
        Ok(Readiness::Held(Held::Because(
            "a paste is on its way to the window".to_owned()
        )))
    );
    // What the human typed and has not sent holds the paste: never pasted
    // into their text (the owner's choice, 2026-10-03).
    paste_in_flight.set(false);
    unsent.set(true);
    assert_eq!(
        finished(window.ready(&host, &pane)),
        Ok(Readiness::Held(Held::Unsent))
    );
}

/// Keys the human typed into a dialog or picker and left with Escape count as unsent
/// (the pane host's guess from keys), though the input box is empty (T-288): the box
/// on the screen says. Read empty, with the human's last key a second past, the window
/// is ready, and its paste says at which count of the keys the box read empty, so the
/// host takes it over the count unless a key came since. A box with words in it, one
/// it cannot read, or a key a moment ago still holds the paste.
/// T-829: the engine presses no key into a box its harness reads empty (Control-C there
/// arms Claude Code's exit): the window says so of a box drawn empty, and not of one with
/// words in it or of a screen with no box.
#[test]
fn the_engine_is_told_the_box_is_empty_only_where_claude_draws_it_empty() {
    const RULE: &str = "────────────────────────────────────────";
    let drawn = |typed: &str| {
        json!({ "ok": true, "bottom": ["⏺ 4", "", RULE, typed, RULE,
            "  ⏵⏵ bypass permissions on (shift+tab to cycle)"] })
    };
    assert!(reads_empty(Harness::Claude, &drawn("❯ ")));
    assert!(!reads_empty(Harness::Claude, &drawn("❯ half a sentence")));
    assert!(!reads_empty(
        Harness::Claude,
        &json!({ "ok": true, "bottom": ["⏺ 4"] })
    ));
}

/// Whether the look `snapshot` is (given the `seen` and `typed` a real host's carries) reads the
/// box of `harness` empty.
fn reads_empty(harness: cf_proto::agents::Harness, snapshot: &Value) -> bool {
    let mut snapshot = snapshot.clone();
    snapshot["seen"] = json!("00000000000000aa");
    snapshot["outputCaughtUp"] = json!(true);
    snapshot["typed"] = json!(0);
    cf_harness::Look::of(&snapshot)
        .is_ok_and(|look| look.reads(harness) == cf_harness::BoxReading::Empty)
}

#[test]
fn a_window_whose_input_box_reads_empty_takes_the_paste_over_keys_left_in_a_dialog() {
    const RULE: &str = "────────────────────────────────────────";
    let home = Home::new();
    let typed_in_box = RefCell::new("❯ ".to_owned());
    // The human's last key 2 s ago.
    let quiet = Cell::new(2_000_u64);
    let cursor = RefCell::new(Value::Null);
    let host = AnsweringHost::new(|op| {
        Ok(match op {
            "pane.snapshot" => json!({
                "ok": true, "pasteInFlight": false, "unsent": true, "outputCaughtUp": true,
                "typed": 4, "typedQuietMs": quiet.get(),
                // They erased what their box held with a key the count cannot follow.
                "unsentAt": { "pressedOver": { "current": true,
                    "bottom": [RULE, "❯ half a thought", RULE] } },
                "bottom": ["⏺ 4", "", RULE, typed_in_box.borrow().clone(), RULE,
                    "  ⏵⏵ bypass permissions on (shift+tab to cycle)"],
                "cursor": cursor.borrow().clone(),
            }),
            "pane.write_paste" => json!({ "ok": true }),
            _ => json!({ "ok": false, "error": "unexpected" }),
        })
    });
    let pane = Pane {
        id: "s1-zeus".to_owned(),
        generation: 7,
    };
    let window = window(
        &home.adapter(),
        &Request::resumed("e2c56db5-dffb-48d2-b060-d0f5a71096e0"),
    );
    let ready = || finished(window.ready(&host, &pane));
    assert_eq!(ready(), Ok(Readiness::Ready));
    assert_eq!(
        host.asked.borrow().last().unwrap(),
        &(
            "pane.snapshot".to_owned(),
            json!({ "id": "s1-zeus", "generation": 7, "bottom": 40 })
        ),
        "the screen as drawn is asked for once the count holds"
    );
    assert_eq!(
        finished(window.deliver(&host, &pane, "hello")),
        Ok(Admission::Admitted {
            queued: false,
            paste: None
        })
    );
    let pasted = host.asked.borrow().last().unwrap().clone();
    assert_eq!(pasted.0, "pane.write_paste");
    assert_eq!(
        (
            &pasted.1["body"],
            &pasted.1["readEmpty"],
            &pasted.1["typed"]
        ),
        (
            &json!("hello"),
            &json!({ "typed": 4, "by": "erased" }),
            &json!(4)
        ),
        "told the box read empty at the count and why, over the look it was read on"
    );
    assert!(pasted.1["at"].is_string());
    // A key a moment ago may not be drawn yet.
    quiet.set(200);
    assert_eq!(ready(), Ok(Readiness::Held(Held::Unsent)));
    quiet.set(2_000);
    // The suggestion in a conversation with nothing said yet, the cursor at the box's
    // start and nothing after it drawn plain: an empty box (T-330).
    *typed_in_box.borrow_mut() = "❯ Try \"how do I log an error?\"".to_owned();
    *cursor.borrow_mut() = json!({ "line": 3, "col": 2, "shown": true, "plainAfter": 0 });
    assert_eq!(ready(), Ok(Readiness::Ready));
    *cursor.borrow_mut() = Value::Null;
    for held in [
        "❯ half a thought",
        "❯ Try \"how do I log an error?\"",
        " ❯ 1. Default",
    ] {
        *typed_in_box.borrow_mut() = held.to_owned();
        assert_eq!(ready(), Ok(Readiness::Held(Held::Unsent)), "{held}");
    }
    // A host that says no `typed` takes no `readEmpty`: the count holds, and the
    // screen is not asked for.
    let older = AnsweringHost::new(|op| {
        Ok(match op {
            "pane.snapshot" => json!({ "ok": true, "pasteInFlight": false, "unsent": true }),
            _ => json!({ "ok": true }),
        })
    });
    assert_eq!(
        finished(window.ready(&older, &pane)),
        Ok(Readiness::Held(Held::Unsent))
    );
    assert_eq!(older.asked.borrow().len(), 1);
    // A paste is licensed by a look, and a look that holds licenses none: nothing is written.
    let before = host.asked.borrow().len();
    assert!(matches!(
        finished(window.deliver(&host, &pane, "hello")),
        Ok(Admission::Refused { .. })
    ));
    assert!(
        host.asked.borrow()[before..]
            .iter()
            .all(|(op, _)| op == "pane.snapshot"),
        "no paste went out"
    );
}

#[test]
fn reports_a_refused_request_as_exhausted_quota_with_the_reset_its_text_names() {
    let home = Home::new();
    let session = "2c1a6b64-0d2c-4f4e-9a7b-6f1c5f2e8d90";
    let refused = json!({
        "type": "assistant",
        "isApiErrorMessage": true,
        "apiErrorStatus": 429,
        "error": "rate_limit",
        "message": {
            "id": format!("{session}-message-2"),
            "role": "assistant",
            "content": [{ "type": "text", "text": "You've hit your limit. Resets in 2 hours." }],
        },
    });
    home.transcript(
        session,
        &[user_line(session, 1, TASK), record(session, 2, &refused)],
    );
    let window = window(&home.adapter(), &Request::resumed(session));
    let observed = finished(window.observe()).unwrap();
    assert_eq!(
        serde_json::to_value(&observed.quota).unwrap(),
        json!({
            "state": "exhausted",
            "at": "2026-09-19T12:00:02.000Z",
            "resetsAt": "2026-09-19T14:00:02.000Z",
        })
    );
    home.transcript(
        session,
        &[
            user_line(session, 1, "hello"),
            answer_line(session, 2, "Hi"),
            stop_line(session, 3),
        ],
    );
    assert_eq!(finished(window.observe()).unwrap().quota, None);
}

#[test]
fn a_leads_claude_window_is_opened_as_the_chiefs_and_never_as_a_members() {
    // Each seat with a handle of its own, as every real one has, so that nothing a window is
    // opened with can be read off the chief's.
    // Each on a home of its own, so that what a launch draws (a session, a port) is the same.
    let handle_of = |role: &str| match role {
        "lead" => "lead-1",
        "worker" => "worker-1",
        _ => "chief",
    };
    let shape = |role: &'static str| {
        let home = Home::new();
        let plan = prepare(
            &home.adapter(),
            &Request {
                role,
                handle: handle_of(role),
                ..Request::chief()
            },
        )
        .unwrap();
        cf_harness::testing::shape_of(&plan, role, &home.root)
    };
    let chief = shape("chief");
    cf_harness::testing::assert_same_shape(&shape("lead"), &chief);
    assert_ne!(
        shape("worker"),
        chief,
        "a member's settings differ from a coordinator's, so the likeness above says something"
    );
}

/// Claude Code's "Adding a new directory" dialog for `folder`, its choice on No (2.1.326).
fn adding(folder: &str) -> Vec<String> {
    format!("Adding a new directory:\n{folder}\nThis session hasn't worked here before. Is this a directory you created or one you trust?\nClaude Code'll be able to read, edit, and execute files here. Its skills, commands, and agents load and can run\ncommands, and so can the git settings of its repository. Your answer holds for this session. Starting Claude Code in\nthis directory and trusting it there lasts, and covers its whole repository or everything below it.\nSecurity guide\n❯ No, exit\n  Yes, add it\nEnter to confirm · Esc to cancel")
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_coordinators_further_folder_is_answered_in_the_added_directory_dialog_and_no_other_folder_is()
{
    // The engine gives a coordinator the project's copies folder it made (`Launch::also`): a
    // copy is trusted as its project is (leads step 17b), so the dialog that asks of that
    // folder, by the name given or as the system names it, is answered for this session.
    let home = Home::new();
    let adapter = home.adapter();
    let made = tempfile::tempdir().unwrap();
    let copies = made.path().join("copies");
    std::fs::create_dir(&copies).unwrap();
    // As the system names it: a Mac's `/var/folders/…` is `/private/var/folders/…`.
    let real = std::fs::canonicalize(&copies)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let real = real.strip_prefix(r"\\?\").unwrap_or(&real).to_owned();
    let given: &'static str = Box::leak(copies.to_string_lossy().into_owned().into_boxed_str());
    let request = Request {
        also: vec![given],
        ..Request::chief()
    };
    let coordinator = window(&adapter, &request);
    for named in [given.to_owned(), real.clone()] {
        assert!(
            matches!(
                coordinator.toward_trust(&adding(&named)),
                Some(Question::Added(Some(_)))
            ),
            "{named} is not answered"
        );
    }
    // Any other folder, a folder in it among them, is the person's.
    let other = made.path().join("elsewhere").to_string_lossy().into_owned();
    let below = copies.join("1-abcdef").to_string_lossy().into_owned();
    for named in [other, below] {
        assert_eq!(coordinator.toward_trust(&adding(&named)), None, "{named}");
    }
    // A launch with no further folder answers none of them.
    let plain = window(&adapter, &Request::chief());
    assert_eq!(plain.toward_trust(&adding(given)), None);
}

#[test]
fn a_further_folder_inside_a_git_work_tree_is_left_to_the_person() {
    // A yes to a folder in a repository lets that repository's git settings run: the copies
    // folder of a home kept in git, or of a CONSENSFLOW_HOME inside a checkout, is answered
    // by the person, as the project's folder is where its repository's root is above it.
    let home = Home::new();
    let adapter = home.adapter();
    for marker in ["folder", "file"] {
        let made = tempfile::tempdir().unwrap();
        let git = made.path().join(".git");
        if marker == "folder" {
            std::fs::create_dir(&git).unwrap();
        } else {
            std::fs::write(&git, "gitdir: elsewhere\n").unwrap();
        }
        let copies = made.path().join("home").join("copies").join("1-abcdef");
        std::fs::create_dir_all(&copies).unwrap();
        let given: &'static str = Box::leak(copies.to_string_lossy().into_owned().into_boxed_str());
        let request = Request {
            also: vec![given],
            ..Request::chief()
        };
        let coordinator = window(&adapter, &request);
        assert_eq!(
            coordinator.toward_trust(&adding(given)),
            None,
            "a .git {marker} above {given}: answered"
        );
    }
}
