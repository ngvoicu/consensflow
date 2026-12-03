//! Codex's adapter and its channel, as Node's Codex adapter suite, its channel
//! suite and the Codex cases of its role-skills suite held them (TEST-BDC-05,
//! IMPL-BDC-07), each case under its sentence: how a Codex window is launched
//! under the supervisor (here), how it is followed (`windows`), how a message
//! reaches it through the supervisor's broker (`channel`), the role it is
//! given (`roles`), the Specmint skill a chief is given (`specs`), and a window
//! opened again on a thread the app's quit cut in a turn (`resumed`). Each test
//! gets a throwaway home and a stand-in `codex` on PATH, whose answers (its
//! native queue, its version) and whose app-server are scripted. Asked anything
//! else, the stand-in is not there: a launch that asks it more fails. The
//! channel's cases against a broker on real sockets and the machine's own clock
//! are in `tests/channels/codex.rs`.
//!
//! A window comes only from a prepare here, where Node's tests made up a
//! launch bag: a test of a window on a known thread prepares it as that
//! thread resumed. The broker's part is the test's: the loopback answers
//! each question of the window, and a message it was handed is what the test
//! reads from what the loopback was asked. Where Node's channel test took a
//! target of any shape, a Rust target has only the shapes that can be
//! written: a launch that is not a Codex one, or has no broker, or a text
//! that is none, cannot be made, and the pane, the thread and the claim are
//! the cases left.

mod advisor_off;
mod channel;
mod compaction;
mod dialogs;
mod prompt_suggestion_off;
mod resumed;
mod roles;
mod specs;
mod windows;

use std::fs;
use std::path::Path;
use std::rc::Rc;

use cf_base::env::Env;
use cf_base::path;
use cf_harness::codex::CodexAdapter;
use cf_harness::contract::{Adapter, Agent, Launch, LaunchId, Pane, Prepared, Records, Specs};
use cf_harness::testing::{
    fake_executable, finished, named, ChildScript, Ends, Fakes, Sent, Served, FIRST_MESSAGE_MS,
};
use cf_proto::specs::Variant;
use serde_json::{json, Value};
use tempfile::TempDir;

/// The launch's id: a uuid, as the engine mints one (Node's tests took any
/// filename-safe word).
const LAUNCH: &str = "0a1b2c3d-4e5f-4061-8a7b-9c0d1e2f3a4b";
const THREAD: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
const NEXT: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";
const TASK: &str = "[ConsensFlow m-1 \u{b7} T-1 \u{b7} task from @chief]\nWrite the parser";
const ROLE: &str = "# ConsensFlow worker\n\nRole text for the test.";
const USAGE: &str = "Usage: codex queue --thread <id> --message <text>\n";
const LUNA: Agent = Agent {
    model: Some("gpt-5.6-luna"),
    effort: Some("low"),
    thinking: None,
    designer: false,
};

/// A throwaway home, ConsensFlow's folder and a stand-in `codex` on PATH.
struct Home {
    root: String,
    vars: Vec<(String, String)>,
    /// Where the stand-in `codex` is found.
    executable: String,
    _dir: TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("cf-codex-adapter-")
            .tempdir()
            .unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let vars: Vec<(String, String)> = [
            ("HOME", "home"),
            ("CONSENSFLOW_HOME", "consensflow"),
            ("PATH", "bin"),
        ]
        .into_iter()
        .map(|(name, folder)| (name.to_owned(), path::join(&[&root, folder])))
        .collect();
        fs::create_dir_all(dir.path().join("bin")).unwrap();
        let file = dir.path().join("bin").join("codex");
        let executable = fake_executable(&file).to_string_lossy().into_owned();
        Self {
            _dir: dir,
            root,
            vars,
            executable,
        }
    }

    fn env(&self) -> Env {
        Env::from_vars(self.vars.iter().cloned())
    }
}

/// A launch to prepare: a worker's, unless a test changes it.
struct Request {
    role: &'static str,
    handle: &'static str,
    resume: Option<String>,
    message: Option<String>,
    agent: Option<Agent<'static>>,
    instructions: String,
    first_message_ms: i64,
    /// How many of the participant's windows in a row were given up before this one.
    starts_given_up: u32,
    /// The Specmint variant a chief is given, where its project has specs on.
    specs: Option<Variant>,
    /// The folder its project keeps its specs in, relative to the project.
    folder: &'static str,
    /// The size its project's members compact at, where the project chose one.
    compaction: Option<u32>,
    /// Whether the project has its members run without Claude Code's own advisor tool.
    advisor_off: bool,
    /// Whether the project has Claude Code's prompt suggestion off for its windows.
    suggestion_off: bool,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            role: "worker",
            handle: "diana",
            resume: None,
            message: Some(TASK.to_owned()),
            agent: Some(LUNA),
            instructions: ROLE.to_owned(),
            first_message_ms: FIRST_MESSAGE_MS,
            starts_given_up: 0,
            specs: None,
            folder: ".specs",
            compaction: None,
            advisor_off: false,
            suggestion_off: false,
        }
    }
}

impl Request {
    /// The chief's: no model of its own, no first message.
    fn chief() -> Self {
        Self {
            role: "chief",
            message: None,
            agent: None,
            ..Self::default()
        }
    }

    fn resuming(thread: &str) -> Self {
        Self {
            resume: Some(thread.to_owned()),
            message: None,
            ..Self::default()
        }
    }
}

fn prepare(adapter: &CodexAdapter, request: &Request) -> Result<Prepared, String> {
    let id = LaunchId::new(LAUNCH).unwrap();
    let skill = request
        .specs
        .map(|variant| adapter.specmint(variant, request.folder).unwrap());
    let launch = Launch {
        id: &id,
        project: 1,
        handle: request.handle,
        role: request.role,
        directory: "/work/app",
        also: &[],
        resume: request.resume.as_deref(),
        previous_gone: false,
        message: request.message.as_deref(),
        agent: request.agent,
        instructions: &request.instructions,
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
        first_message_ms: request.first_message_ms,
        starts_given_up: request.starts_given_up,
    };
    finished(adapter.prepare(&launch))
}

/// T-1328: a Codex window is `cf codex-session`, which ends with the status of why when it could not
/// get Codex ready (70 to 80, its own: it reports a status Codex returned in that range as 1); the
/// engine asks the adapter what a status says, and only Codex's reads it. A status of the same
/// number from a window of any other harness is that harness's own.
#[test]
fn only_codexs_adapter_reads_a_status_of_why_its_window_never_ran_its_harness() {
    use cf_base::startup::{StartFailure, StartKind};
    use cf_harness::claude::ClaudeAdapter;
    use cf_harness::devin::DevinAdapter;
    use cf_harness::muse::MuseAdapter;
    use cf_harness::pi::PiAdapter;

    let home = Home::new();
    let env = home.env();
    let fakes = Fakes::new(&env);
    let services = fakes.services(&env, Path::new(&home.root));
    let codex = CodexAdapter::new(&services);
    for kind in [
        StartKind::NotFound,
        StartKind::NotAllowed,
        StartKind::NoNode,
        StartKind::NoNodeForPi,
        StartKind::NotAnNpmShim,
        StartKind::NotStarted,
        StartKind::NoAnswer,
        StartKind::Failed,
        StartKind::NotSetUp,
        StartKind::ServerStopped,
        StartKind::ServerSilent,
    ] {
        let status = u32::try_from(kind.exit_status()).unwrap();
        assert_eq!(
            codex.never_ran(status),
            Some(StartFailure::of(kind)),
            "{kind:?}"
        );
    }
    for status in [0, 1, 2, 69, 81, 126, 127, 130, 255, 0xC000_013A] {
        assert_eq!(codex.never_ran(status), None, "{status}");
    }
    let others: Vec<(&str, Box<dyn Adapter>)> = vec![
        ("claude-code", Box::new(ClaudeAdapter::new(&services))),
        ("pi", Box::new(PiAdapter::new(&services))),
        ("devin", Box::new(DevinAdapter::new(&services))),
        ("muse", Box::new(MuseAdapter::new(&services))),
    ];
    for (harness, adapter) in others {
        for status in 70..=80 {
            assert_eq!(adapter.never_ran(status), None, "{harness} {status}");
        }
    }
}

/// An adapter whose records are `records`, its clock, randomness and programs
/// the fakes' of `home`: a Codex that has the native queue (or not, as
/// `queue` says), and an app-server that gives `instructions`. One launch's
/// worth of the stand-in's answers, and more app-servers, for a test that
/// prepares again: a probe's answer is kept.
fn adapter_with(
    home: &Home,
    records: Option<Rc<dyn Records>>,
    instructions: &str,
    queue: bool,
) -> (CodexAdapter, Fakes) {
    let env = home.env();
    let fakes = Fakes::new(&env);
    let mut services = fakes.services(&env, Path::new(&home.root));
    if let Some(records) = records {
        services.records = records;
    }
    let answer = |text: &str| Ok(text.to_owned());
    let processes = &fakes.processes;
    processes.run_answer(
        "codex queue --help",
        if queue {
            answer(USAGE)
        } else {
            Err(cf_harness::seams::processes::Failed {
                message: "Command failed: codex queue --help\n".to_owned(),
                code: Some(2),
                killed: false,
                stdout: String::new(),
            })
        },
    );
    processes.run_answer("codex --version", answer("codex-cli 0.150.0\n"));
    for _ in 0..8 {
        app_server(&fakes, instructions);
    }
    (CodexAdapter::new(&services), fakes)
}

/// The adapter of a Codex with the native queue, reading the records of `home`.
fn adapter(home: &Home) -> (CodexAdapter, Fakes) {
    adapter_with(home, None, "", true)
}

/// An app-server that answers the role's dialogue with `instructions`.
fn app_server(fakes: &Fakes, instructions: &str) {
    let config =
        json!({ "id": 2, "result": { "config": { "developer_instructions": instructions } } });
    fakes.processes.child(
        "codex",
        ChildScript {
            lines: vec![r#"{"id":1,"result":{}}"#.to_owned(), config.to_string()],
            ends: Ends::Asked,
        },
    );
}

/// What the broker says: the window shows `session` (a thread, or none) and
/// would take a message, or not.
fn shows(session: Option<&str>, available: bool) -> Served {
    let word = json!({ "launchId": LAUNCH, "sessionId": session, "available": available });
    Served::Head {
        status: 200,
        body: Sent::Now(word.to_string().into_bytes()),
    }
}

fn replies(body: &str) -> Served {
    Served::Head {
        status: 200,
        body: Sent::Now(body.as_bytes().to_vec()),
    }
}

/// The launch arguments, which hold no role text: a window's goes by the file its
/// environment names ([`role_file`]).
fn without_role(argv: &[String]) -> Vec<String> {
    assert!(
        !argv
            .iter()
            .any(|arg| arg.contains("developer_instructions")),
        "the role is on the command line: {argv:?}"
    );
    argv.to_vec()
}

/// The role text a window was launched with: the file its environment names, as
/// its supervisor reads it.
fn role_file(plan: &Prepared) -> String {
    let file = plan
        .env
        .iter()
        .find_map(|(name, value)| (name == "CF_CODEX_ROLE_FILE").then_some(value))
        .expect("the window's environment names its role's file");
    fs::read_to_string(file).expect("the role's file is there")
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|&word| word.to_owned()).collect()
}

/// A pane of the window `diana`.
fn pane() -> Pane {
    Pane {
        id: "s1-diana".to_owned(),
        generation: 2,
    }
}

#[test]
fn runs_codex_under_its_supervisor_in_full_permission_mode_its_task_on_no_command_line() {
    let home = Home::new();
    let (adapter, fakes) = adapter(&home);
    let plan = prepare(&adapter, &Request::default()).unwrap();
    assert_eq!(plan.native_session, None, "the broker names the thread");
    let spawned: Vec<String> = fakes
        .processes
        .take_spawned()
        .iter()
        .map(|(program, _)| named(program))
        .collect();
    assert_eq!(spawned, ["codex app-server"]);
    let mut expected = vec![
        path::join(&[
            &home.root,
            "bundle",
            "bin",
            if cfg!(windows) { "cf.exe" } else { "cf" },
        ]),
        "codex-session".to_owned(),
        home.executable.clone(),
    ];
    expected.extend(words(&[
        "--enable",
        "default_mode_request_user_input",
        "-c",
        "suppress_unstable_features_warning=true",
        "-c",
        "check_for_update_on_startup=false",
        "-c",
        "allow_login_shell=false",
        "-c",
        "notice.hide_rate_limit_model_nudge=true",
        "-c",
        "features.tool_suggest=false",
        "-c",
        "features.skill_mcp_dependency_install=false",
        "--model",
        "gpt-5.6-luna",
        "-c",
        "model_reasoning_effort=\"low\"",
        "--dangerously-bypass-approvals-and-sandbox",
    ]));
    // Its task goes in through the broker once the window is up
    // (`FirstMessage::Delivered`): every process on the machine reads a command line.
    assert_eq!(without_role(&plan.argv), expected);
    assert!(plan.argv.iter().all(|word| !word.contains(TASK)));
    let [(name, bridge), (role, file), (children, children_file), (types, kinds)] = &plan.env[..]
    else {
        panic!("{:?}", plan.env);
    };
    assert_eq!(name, "CF_CODEX_SESSION_BRIDGE");
    let told: Value = serde_json::from_str(bridge).unwrap();
    assert_eq!(told["launchId"], LAUNCH);
    assert_eq!(role, "CF_CODEX_ROLE_FILE");
    assert_eq!(
        *file,
        path::join(&[
            &home.root,
            "consensflow",
            "integrations",
            "codex",
            LAUNCH,
            "developer-instructions.md"
        ])
    );
    // What its sub-agents start with in place of the role, beside it, for each of Codex's
    // own agent types (the owner's configuration here defines none).
    assert_eq!(children, "CF_CODEX_SUBAGENT_FILE");
    assert_eq!(types, "CF_CODEX_SUBAGENT_TYPES");
    assert_eq!(kinds, "default,explorer,worker");
    assert_eq!(
        *children_file,
        path::join(&[
            &home.root,
            "consensflow",
            "integrations",
            "codex",
            LAUNCH,
            "sub-agents.toml"
        ])
    );
    let configured: toml::Table =
        toml::from_str(&fs::read_to_string(children_file).unwrap()).unwrap();
    let told = configured["developer_instructions"].as_str().unwrap();
    assert!(
        told.ends_with("You are a sub-agent of a ConsensFlow worker; you have no board identity, so never run cf."),
        "{told}"
    );
    assert!(!told.contains(ROLE), "a sub-agent is given no role: {told}");
    assert_eq!(plan.drop_env, ["OPENAI_API_KEY"]);
}

#[test]
fn resumes_its_thread() {
    let home = Home::new();
    let (adapter, _fakes) = adapter(&home);
    let plan = prepare(&adapter, &Request::resuming(THREAD)).unwrap();
    assert_eq!(plan.native_session.as_deref(), Some(THREAD));
    assert_eq!(
        without_role(&plan.argv)[2..],
        [
            home.executable.as_str(),
            "--enable",
            "default_mode_request_user_input",
            "-c",
            "suppress_unstable_features_warning=true",
            "-c",
            "check_for_update_on_startup=false",
            "-c",
            "allow_login_shell=false",
            "-c",
            "notice.hide_rate_limit_model_nudge=true",
            "-c",
            "features.tool_suggest=false",
            "-c",
            "features.skill_mcp_dependency_install=false",
            "resume",
            THREAD,
            "--model",
            "gpt-5.6-luna",
            "-c",
            "model_reasoning_effort=\"low\"",
            "--dangerously-bypass-approvals-and-sandbox",
        ]
    );
}

#[test]
fn can_go_on_with_a_thread_whose_rollout_codex_kept_and_not_with_one_it_kept_none_of() {
    let home = Home::new();
    let (codex, _fakes) = adapter(&home);
    assert_eq!(
        finished(codex.resumable(THREAD)),
        Some(false),
        "a thread that has had no turn has no rollout"
    );
    // Codex begins a thread's rollout with its first turn, in the folder of the day,
    // and names it by when it began and the thread. Only that name counts: a copy
    // kept beside it, and a file that holds the thread's id and no more, are none.
    let day = Path::new(&home.root)
        .join("home")
        .join(".codex")
        .join("sessions")
        .join("2026")
        .join("10")
        .join("13");
    fs::create_dir_all(&day).unwrap();
    for name in [
        format!("rollout-2026-10-13T10-00-00-{THREAD}.jsonl.bak"),
        format!("rollout-2026-10-13T10-00-00-{THREAD}-copy.jsonl"),
        format!("{THREAD}.jsonl"),
    ] {
        fs::write(day.join(name), "").unwrap();
    }
    assert_eq!(
        finished(codex.resumable(THREAD)),
        Some(false),
        "a copy of a rollout is no rollout"
    );
    // The file is found and not read: an empty one is the record all the same.
    fs::write(
        day.join(format!("rollout-2026-10-13T10-00-00-{THREAD}.jsonl")),
        "",
    )
    .unwrap();
    assert_eq!(finished(codex.resumable(THREAD)), Some(true));
    assert_eq!(
        finished(codex.resumable(NEXT)),
        Some(false),
        "another thread's"
    );
    // Where its folder cannot be looked for, Codex cannot tell.
    let env = Env::default();
    let services = Fakes::new(&env).services(&env, Path::new(&home.root));
    let nowhere = CodexAdapter::new(&services);
    assert_eq!(finished(nowhere.resumable(THREAD)), None);
}

#[test]
fn opens_an_image_agent_s_window_on_codex_s_own_model_whose_image_tool_draws_no_model_or_effort_of_its_agent(
) {
    let home = Home::new();
    let (adapter, _fakes) = adapter(&home);
    let designer = Agent {
        model: Some("codex-image"),
        effort: Some("high"),
        thinking: None,
        designer: true,
    };
    let fresh = Request {
        agent: Some(designer),
        ..Request::default()
    };
    let plan = prepare(&adapter, &fresh).unwrap();
    let tail: Vec<String> = without_role(&plan.argv)[2..].to_vec();
    assert_eq!(
        tail,
        [
            home.executable.as_str(),
            "--enable",
            "default_mode_request_user_input",
            "-c",
            "suppress_unstable_features_warning=true",
            "-c",
            "check_for_update_on_startup=false",
            "-c",
            "allow_login_shell=false",
            "-c",
            "notice.hide_rate_limit_model_nudge=true",
            "-c",
            "features.tool_suggest=false",
            "-c",
            "features.skill_mcp_dependency_install=false",
            "--dangerously-bypass-approvals-and-sandbox",
        ]
    );
    let resumed = Request {
        agent: Some(designer),
        ..Request::resuming(THREAD)
    };
    let again = prepare(&adapter, &resumed).unwrap();
    let argv = without_role(&again.argv);
    assert_eq!(
        argv[argv.len() - 3..],
        [
            "resume",
            THREAD,
            "--dangerously-bypass-approvals-and-sandbox"
        ]
    );
    assert_eq!(plan.drop_env, ["OPENAI_API_KEY"]);
}

#[test]
fn starts_a_member_with_codex_s_mcp_servers_as_it_starts_the_chief_neither_command_line_switches_them_off(
) {
    let home = Home::new();
    let (adapter, _fakes) = adapter(&home);
    let member = prepare(&adapter, &Request::default()).unwrap();
    let chief = prepare(&adapter, &Request::chief()).unwrap();
    // What a command line could say of them: a flag, or a `-c` setting, that names MCP.
    let switches = |plan: &Prepared| -> Vec<String> {
        let argv = without_role(&plan.argv);
        let settings = argv
            .iter()
            .enumerate()
            .filter(|&(at, arg)| arg.starts_with('-') || (at > 0 && argv[at - 1] == "-c"));
        settings
            .map(|(_, setting)| setting.clone())
            .filter(|setting| setting.to_ascii_lowercase().contains("mcp"))
            .collect()
    };
    // The one setting that names MCP turns off Codex's offer to install the servers a skill
    // names, which is no server of the owner's (T-1183).
    assert_eq!(
        switches(&chief),
        ["features.skill_mcp_dependency_install=false"]
    );
    assert_eq!(switches(&member), switches(&chief));
}

#[test]
fn lists_no_mcp_server_of_codex_s_for_a_member_s_launch_there_is_none_to_switch_off() {
    let home = Home::new();
    let (adapter, fakes) = adapter(&home);
    // A Codex that has servers and would list them if it were asked.
    let listing = json!([
        { "name": "cua_repl", "transport": { "type": "stdio", "command": "cua", "args": [] } },
        {
            "name": "idea",
            "transport": { "type": "streamable_http", "url": "http://127.0.0.1:64342/stream" },
        },
        { "name": "computer-history" },
    ]);
    fakes
        .processes
        .always_answer("codex mcp list --json", Ok(listing.to_string()));
    prepare(&adapter, &Request::default()).unwrap();
    let ran: Vec<String> = fakes
        .processes
        .take_ran()
        .iter()
        .map(|(program, _)| named(program))
        .collect();
    assert_eq!(ran, ["codex queue --help"], "all it is asked is its queue");
}

#[test]
fn gives_the_chief_no_question_tool_it_asks_the_human_in_plain_words_in_its_window() {
    let home = Home::new();
    let (adapter, _fakes) = adapter(&home);
    let member = prepare(&adapter, &Request::default()).unwrap();
    assert!(
        member
            .argv
            .iter()
            .any(|arg| arg == "default_mode_request_user_input"),
        "a member asks the board"
    );
    let chief = prepare(&adapter, &Request::chief()).unwrap();
    assert!(!chief
        .argv
        .iter()
        .any(|arg| arg == "default_mode_request_user_input"));
    assert!(!chief
        .argv
        .iter()
        .any(|arg| arg == "suppress_unstable_features_warning=true"));
}

#[test]
fn refuses_to_open_a_codex_without_the_native_queue_naming_its_version() {
    let home = Home::new();
    let (adapter, _fakes) = adapter_with(&home, None, "", false);
    assert_eq!(
        prepare(&adapter, &Request::default()).err().as_deref(),
        Some("Codex 0.150.0 has no native queue, which ConsensFlow needs to reach its window: update Codex.")
    );
}

#[test]
fn a_leads_codex_window_is_opened_as_the_chiefs_and_never_as_a_members() {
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
        let (adapter, _fakes) = adapter(&home);
        let plan = prepare(
            &adapter,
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
