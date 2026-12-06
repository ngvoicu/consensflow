//! Pi's adapter and its extension, as Node's Pi adapter and install suites and
//! the Pi cases of its role-skills suite held them (TEST-BDC-05, IMPL-BDC-07),
//! each case under its sentence: how a Pi window is launched, how a message
//! reaches it through the extension's inbox, what the extension says of the
//! window, and what is made for it to load. Each test gets a throwaway home and
//! a stand-in `pi` on PATH.
//!
//! A window comes only from a prepare here, where Node's tests made up a
//! launch bag: a test of a window on a known conversation prepares it as
//! that conversation resumed. The extension's part in a window is the
//! test's: it reads each record from the inbox and writes its verdict.
//! Where Node's test stood in the records of a conversation, a stand-in
//! `Records` does here. The Specmint skill a chief is given is `specs`'s.

mod advisor_off;
mod dialogs;
mod prompt_suggestion_off;
mod specs;

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use cf_base::env::Env;
use cf_base::path;
use cf_harness::contract::{
    Adapter, Admission, Agent, CompactionWord, Held, Launch, LaunchId, Pane, Prepared, Readiness,
    Records, Specs, Work, NOT_ADMITTED,
};
use cf_harness::pi::{prepare_extension, Extension, PiAdapter};
use cf_harness::records::{Item, Options, PiSettlement, Quota, Reading, Record, Role, Settlement};
use cf_harness::seams::Time;
use cf_harness::testing::{
    fake_executable, finished, Answer, AnsweringHost, Driver, Fakes, ScriptedHost, FIRST_MESSAGE_MS,
};
use cf_proto::agents::Harness;
use cf_proto::specs::Variant;
use serde_json::{json, Value};
use tempfile::TempDir;

/// The launch's id: a uuid, as the engine mints one (Node's tests took any
/// filename-safe word).
const LAUNCH: &str = "0a1b2c3d-4e5f-4061-8a7b-9c0d1e2f3a4b";
const TASK: &str = "[ConsensFlow m-1 \u{b7} T-1 \u{b7} task from @chief]\nWrite the parser";
const MODEL: &str = "openrouter/meta/muse-spark-1.3";
const ROLE: &str = "# ConsensFlow worker\n\nRole text for the test.";

/// A throwaway home, ConsensFlow's folder and a stand-in `pi` on PATH.
struct Home {
    root: String,
    vars: Vec<(String, String)>,
    /// Where the stand-in `pi` is found, once it is installed.
    executable: String,
    _dir: TempDir,
}

impl Home {
    /// A home with a stand-in `pi` on PATH.
    fn new() -> Self {
        let mut home = Self::without_pi();
        home.executable = home.install_pi();
        home
    }

    /// A home whose PATH holds no `pi`, yet.
    fn without_pi() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("cf-pi-adapter-")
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
        Self {
            _dir: dir,
            root,
            vars,
            executable: String::new(),
        }
    }

    /// Puts a stand-in `pi` on PATH: where it is found.
    fn install_pi(&self) -> String {
        let file = Path::new(&self.root).join("bin").join("pi");
        fake_executable(&file).to_string_lossy().into_owned()
    }

    fn var(&self, name: &str) -> &str {
        let found = self.vars.iter().find(|(held, _)| held == name);
        &found.unwrap().1
    }

    fn env(&self) -> Env {
        Env::from_vars(self.vars.iter().cloned())
    }

    /// Where the launch's own files are.
    fn launch_folder(&self) -> String {
        path::join(&[self.var("CONSENSFLOW_HOME"), "integrations", "pi", LAUNCH])
    }
}

/// A launch to prepare: a worker's, unless a test changes it.
struct Request {
    resume: Option<String>,
    message: Option<String>,
    instructions: String,
    role: &'static str,
    handle: &'static str,
    /// The Specmint variant a chief is given, where its project has specs on.
    specs: Option<Variant>,
    /// The folder its project keeps its specs in, relative to the project.
    folder: &'static str,
    /// The folder the window opens in.
    directory: String,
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
            handle: "zeus",
            resume: None,
            message: Some(TASK.to_owned()),
            instructions: ROLE.to_owned(),
            role: "worker",
            specs: None,
            folder: ".specs",
            directory: "/work/app".to_owned(),
            compaction: None,
            advisor_off: false,
            suggestion_off: false,
        }
    }
}

fn prepare(adapter: &PiAdapter, request: &Request) -> Result<Prepared, String> {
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
        also: &[],
        resume: request.resume.as_deref(),
        previous_gone: false,
        message: request.message.as_deref(),
        agent: Some(Agent {
            model: Some(MODEL),
            effort: None,
            thinking: Some("high"),
            designer: false,
        }),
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
        first_message_ms: FIRST_MESSAGE_MS,
        starts_given_up: 0,
    };
    finished(adapter.prepare(&launch))
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|&word| word.to_owned()).collect()
}

/// A record that says what the test wants of it, and what it was asked.
struct Stand {
    asked: RefCell<Vec<(Harness, String, Options)>>,
    reading: Arc<Reading>,
}

impl Records for Stand {
    fn look<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
        options: &'a Options,
    ) -> Work<'a, Arc<Reading>> {
        self.asked
            .borrow_mut()
            .push((harness, session.to_owned(), options.clone()));
        Box::pin(async { Arc::clone(&self.reading) })
    }

    fn has_transcript<'a>(
        &'a self,
        _harness: Harness,
        _session: &'a str,
    ) -> Work<'a, Result<bool, String>> {
        Box::pin(async { Ok(false) })
    }
}

/// An adapter whose records are `records`, its clock and randomness the
/// fakes' of `home`.
fn adapter_with(home: &Home, records: Rc<dyn Records>) -> (PiAdapter, Fakes) {
    let env = home.env();
    let fakes = Fakes::new(&env);
    let mut services = fakes.services(&env, Path::new(&home.root));
    services.records = records;
    (PiAdapter::new(&services), fakes)
}

/// An adapter that reads the conversation's own record, from the files of
/// `home`.
fn adapter(home: &Home) -> (PiAdapter, Fakes) {
    let env = home.env();
    let fakes = Fakes::new(&env);
    let services = fakes.services(&env, Path::new(&home.root));
    (PiAdapter::new(&services), fakes)
}

/// What the extension writes when its window starts on a conversation.
fn shows(home: &Home, session: &str) {
    let settled = path::join(&[&home.launch_folder(), "settled"]);
    fs::create_dir_all(&settled).unwrap();
    let file = path::join(&[&settled, &format!("{LAUNCH}.shown.json")]);
    let said = json!({ "launchId": LAUNCH, "sessionId": session });
    fs::write(file, format!("{said}\n")).unwrap();
}

/// What the extension does with each record in the inbox: takes it,
/// acknowledges it as taken, and takes it out. The text of each.
fn extension_takes(home: &Home) -> Vec<String> {
    extension_answers(home, &json!({ "admitted": true, "mode": "tui" }))
}

/// The extension answers each message in its inbox with `verdict`, as its own
/// acknowledgement writes it, and says what each held.
fn extension_answers(home: &Home, verdict: &Value) -> Vec<String> {
    let folder = home.launch_folder();
    let (inbox, ack) = (
        path::join(&[&folder, "inbox"]),
        path::join(&[&folder, "ack"]),
    );
    let mut names: Vec<String> = fs::read_dir(&inbox)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(".json"))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut texts = Vec::new();
    for name in names {
        let file = path::join(&[&inbox, &name]);
        let record: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        texts.push(record["text"].as_str().unwrap().to_owned());
        fs::create_dir_all(&ack).unwrap();
        let mut verdict = verdict.clone();
        verdict["id"] = record["id"].clone();
        fs::write(path::join(&[&ack, &name]), verdict.to_string()).unwrap();
        fs::remove_file(file).unwrap();
    }
    texts
}

#[test]
fn launches_pi_with_its_extension_a_session_name_of_ours_and_no_task_or_role_text_on_its_command_line(
) {
    let home = Home::new();
    let (adapter, _fakes) = adapter(&home);
    let plan = prepare(&adapter, &Request::default()).unwrap();
    let session = plan.native_session.clone().unwrap();
    // `cf-<project>-<handle>-` and 4 bytes in hex.
    let named = session.strip_prefix("cf-1-zeus-").unwrap();
    assert!(
        named.len() == 8
            && named
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()),
        "{session}"
    );
    let extension = plan.argv[2].clone();
    let shaped = extension.replace('\\', "/");
    let (folder, file) = shaped.split_once("extensions/pi/").unwrap();
    assert!(folder.starts_with(&home.var("CONSENSFLOW_HOME").replace('\\', "/")));
    let (hash, rest) = file.split_once('/').unwrap();
    assert!(!hash.is_empty() && hash.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_eq!(rest, "hosts/pi-extension/consensflow-delivery.mjs");
    let skill = path::join(&[
        &home.launch_folder(),
        "role",
        ".claude",
        "skills",
        "consensflow-worker",
        "SKILL.md",
    ]);
    let mut argv = vec![home.executable.clone(), "--extension".to_owned(), extension];
    argv.extend(["--skill".to_owned(), skill.clone()]);
    // The role's text by its file, which Pi reads where the path names one.
    argv.extend(["--append-system-prompt".to_owned(), skill]);
    argv.extend(words(&["--session-id"]));
    argv.push(session);
    argv.extend(words(&[
        "--model",
        MODEL,
        "--thinking",
        "high",
        "--approve",
    ]));
    // Its task goes in through the extension's inbox once the window is up
    // (`FirstMessage::Delivered`): every process on the machine reads a command line.
    assert_eq!(plan.argv, argv);
    assert!(plan
        .argv
        .iter()
        .all(|word| !word.contains(TASK) && !word.contains(ROLE)));
    let root = home.launch_folder();
    let env = |name: &str| {
        let found = plan.env.iter().find(|(held, _)| held == name);
        found.map(|(_, value)| value.clone())
    };
    assert_eq!(
        env("CF_DELIVERY_INBOX"),
        Some(path::join(&[&root, "inbox"]))
    );
    assert_eq!(
        env("CF_DELIVERY_SETTLED"),
        Some(path::join(&[&root, "settled"]))
    );
    assert_eq!(env("CF_DELIVERY_LAUNCH_ID").as_deref(), Some(LAUNCH));
    // The pane draws OSC 8 hyperlinks and Pi does not know its name: this launch says so, so a link
    // is its words with the whole address behind them, not `words (address)` text cut where Pi's
    // rows end (T-1315).
    assert_eq!(env("PI_HYPERLINKS").as_deref(), Some("1"));
    assert_eq!(plan.drop_env, Vec::<String>::new());
}

/// The texts the window is given to append to Pi's system prompt, in order.
fn appended(argv: &[String]) -> Vec<String> {
    argv.windows(2)
        .filter(|pair| pair[0] == "--append-system-prompt")
        .map(|pair| pair[1].clone())
        .collect()
}

#[test]
fn a_window_keeps_the_append_system_file_pi_finds_by_itself_before_its_role() {
    // T-549: given `--append-system-prompt`, Pi reads no APPEND_SYSTEM.md, so a
    // member lost the user's and the project's that a terminal's Pi has.
    let home = Home::new();
    let (adapter, _fakes) = adapter(&home);
    let project = path::join(&[&home.root, "project"]);
    let request = Request {
        directory: project.clone(),
        ..Request::default()
    };
    let plan = prepare(&adapter, &request).unwrap();
    // The role by its file (T-432), after what Pi would have found by itself.
    let role = path::join(&[
        &home.launch_folder(),
        "role",
        ".claude",
        "skills",
        "consensflow-worker",
        "SKILL.md",
    ]);
    assert_eq!(appended(&plan.argv), [role.as_str()]);
    let agent = path::join(&[home.var("HOME"), ".pi", "agent"]);
    fs::create_dir_all(&agent).unwrap();
    let user = path::join(&[&agent, "APPEND_SYSTEM.md"]);
    fs::write(&user, "the user's").unwrap();
    let plan = prepare(&adapter, &request).unwrap();
    assert_eq!(appended(&plan.argv), [user.as_str(), role.as_str()]);
    // The project's, where there is one, and not the user's: Pi reads one.
    fs::create_dir_all(path::join(&[&project, ".pi"])).unwrap();
    let own = path::join(&[&project, ".pi", "APPEND_SYSTEM.md"]);
    fs::write(&own, "the project's").unwrap();
    let plan = prepare(&adapter, &request).unwrap();
    assert_eq!(appended(&plan.argv), [own.as_str(), role.as_str()]);
    // Everything else is where it was, and the task on no word of it (it goes in through
    // the extension's inbox once the window is up).
    assert!(plan.argv.iter().all(|word| !word.contains(TASK)));
}

#[test]
fn resumes_the_session_it_has() {
    let home = Home::new();
    let (adapter, _fakes) = adapter(&home);
    let request = Request {
        resume: Some("cf-1-zeus-0000abcd".to_owned()),
        message: None,
        ..Request::default()
    };
    let plan = prepare(&adapter, &request).unwrap();
    assert_eq!(plan.native_session.as_deref(), Some("cf-1-zeus-0000abcd"));
    assert_eq!(
        plan.argv[7..],
        words(&[
            "--session-id",
            "cf-1-zeus-0000abcd",
            "--model",
            MODEL,
            "--thinking",
            "high",
            "--approve",
        ])
    );
}

#[test]
fn can_go_on_with_any_session_of_its_own_whether_or_not_a_file_of_it_is_where_a_look_would_find_one(
) {
    // `--session-id` makes the session it has none of and resumes the one it has, so a
    // window opened on any session ends at none; and Pi's `sessionDir` setting and the
    // launch's working directory choose where its files are, which a look from here
    // does not know.
    let home = Home::new();
    let (pi, _fakes) = adapter(&home);
    let session = "cf-1-zeus-0000abcd";
    assert_eq!(finished(pi.resumable(session)), Some(true), "no file of it");
    let folder = Path::new(&home.root)
        .join("home")
        .join(".pi")
        .join("agent")
        .join("sessions")
        .join("--work--");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join(format!("2026-10-13T10-00-00-000Z_{session}.jsonl")),
        "",
    )
    .unwrap();
    assert_eq!(finished(pi.resumable(session)), Some(true), "its file");
    assert_eq!(
        finished(pi.resumable("cf-1-zeus-0000ffff")),
        Some(true),
        "another session's file is none of its own"
    );
    // Where its folder cannot be looked for, it is the same.
    let env = Env::default();
    let services = Fakes::new(&env).services(&env, Path::new(&home.root));
    let nowhere = PiAdapter::new(&services);
    assert_eq!(finished(nowhere.resumable(session)), Some(true));
}

#[test]
fn delivers_through_the_real_channel_a_claim_then_the_extension_inbox() {
    let home = Home::new();
    let (adapter, fakes) = adapter(&home);
    let window = prepare(&adapter, &Request::default()).unwrap().window;
    let host = Rc::new(AnsweringHost::new(|_| Ok(json!({ "ok": true }))));
    let pane = Pane {
        id: "s1-zeus".to_owned(),
        generation: 2,
    };
    let mut driver = Driver::default();
    let mut taken = Vec::new();
    // Pi hands the text to its model's API, which refuses half a character
    // too. Node's second case began with half a surrogate pair, which it
    // dropped: a Rust text holds none.
    for (op, text) in [
        (0, "hi"),
        (1, "half  of it, \u{1b}[31mred\u{1b}[0m and 50%\r60%"),
    ] {
        let (window, host, pane, text) = (
            Rc::clone(&window),
            Rc::clone(&host),
            pane.clone(),
            text.to_owned(),
        );
        driver.begin(
            op,
            async move { window.deliver(&*host, &pane, &text).await },
        );
        assert!(driver.run().is_empty(), "waits for the extension's verdict");
        // The extension's part, which the clock lets it do between two looks.
        taken.extend(extension_takes(&home));
        assert!(fakes.time.fire_next(fakes.time.wall_ms() + 10));
        assert_eq!(
            driver.run(),
            [(
                op,
                Ok(Admission::Admitted {
                    queued: true,
                    paste: None
                })
            )],
            "admitted, in the queue"
        );
    }
    let claim = (
        "pane.claim".to_owned(),
        json!({ "pane": "s1-zeus", "generation": 2 }),
    );
    assert_eq!(*host.asked.borrow(), [claim.clone(), claim]);
    assert_eq!(
        taken,
        [
            "hi",
            "half  of it, \u{241b}[31mred\u{241b}[0m and 50%\u{240d}60%"
        ]
    );
}

/// The extension sends nothing while Pi is at work (`nativeTuiState`'s `chief busy`):
/// that refusal is the harness's word that it is busy, which spends no attempt
/// (3.0.7 chief-meeting, D9). Any other refusal is one.
#[test]
fn a_refusal_of_the_extension_s_for_pi_being_at_work_is_busy_and_any_other_a_refusal() {
    for (reason, admission) in [
        (
            "chief busy",
            Admission::Busy {
                reason: "Pi is at work: its extension sends nothing until it is idle".to_owned(),
            },
        ),
        (
            "native TUI unavailable",
            Admission::Refused {
                reason: "failed-with-zero-bytes".to_owned(),
            },
        ),
    ] {
        let home = Home::new();
        let (adapter, fakes) = adapter(&home);
        let window = prepare(&adapter, &Request::default()).unwrap().window;
        let host = Rc::new(AnsweringHost::new(|_| Ok(json!({ "ok": true }))));
        let pane = Pane {
            id: "s1-zeus".to_owned(),
            generation: 2,
        };
        let mut driver = Driver::default();
        driver.begin(0, async move { window.deliver(&*host, &pane, "hi").await });
        assert!(driver.run().is_empty(), "waits for the extension's verdict");
        let refused = json!({ "admitted": false, "bytesWritten": 0, "reason": reason });
        assert_eq!(extension_answers(&home, &refused), ["hi"]);
        assert!(fakes.time.fire_next(fakes.time.wall_ms() + 10));
        assert_eq!(driver.run(), [(0, Ok(admission))], "{reason}");
    }
}

/// Both reviews of 2026-10-16, round 4: Pi's claim comes after the engine's last
/// look at the project. Once it is answered, the host is asked whether it still
/// admits the send: one it does not leaves the inbox as it was, the record's
/// temporary removed.
#[test]
fn a_send_the_host_stops_admitting_while_its_claim_waits_never_reaches_the_inbox() {
    let home = Home::new();
    let (adapter, _fakes) = adapter(&home);
    let window = prepare(&adapter, &Request::default()).unwrap().window;
    let host = Rc::new(ScriptedHost::default());
    host.answer("pane.claim", [Answer::Held]);
    let pane = Pane {
        id: "s1-zeus".to_owned(),
        generation: 2,
    };
    let mut driver = Driver::default();
    let (deliver, claims) = (Rc::clone(&window), Rc::clone(&host));
    driver.begin(
        0,
        async move { deliver.deliver(&*claims, &pane, "late").await },
    );
    assert!(driver.run().is_empty(), "the claim waits for the host");
    host.refuse_hand_overs();
    assert!(host.release("pane.claim", Ok(json!({ "ok": true }))));
    assert_eq!(
        driver.run(),
        [(
            0,
            Ok(Admission::Refused {
                reason: NOT_ADMITTED.to_owned()
            })
        )]
    );
    let inbox = path::join(&[&home.launch_folder(), "inbox"]);
    let left: Vec<String> = fs::read_dir(&inbox)
        .map(|entries| {
            entries
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    assert!(left.is_empty(), "the inbox holds nothing: {left:?}");
}

/// The reading of a conversation holding `items`, its turn `settlement`.
fn reading(items: Vec<Item>, settlement: Settlement, quota: Option<Arc<Quota>>) -> Arc<Reading> {
    Arc::new(Reading::Known(Record {
        items,
        in_flight: false,
        asking: false,
        failed: false,
        failure: None,
        failure_kind: None,
        last_call: None,
        took_back: false,
        aborted: false,
        model_moved: None,
        model_drift: None,
        quota,
        settlement,
        pending: Default::default(),
        monitors: Vec::new(),
        commands: Vec::new(),
        lines: Box::default(),
        beside: Vec::new(),
    }))
}

/// The reading of a conversation whose turn settled: one user message and
/// the assistant's answer.
fn settled_record(text: &str) -> Arc<Reading> {
    let item = |id: &str, role| Item {
        id: Arc::from(id),
        role,
        text: Arc::from(text),
        complete: true,
        at: None,
        commentary: false,
        synthetic: false,
        compaction: false,
        detail: None,
    };
    let items = vec![item("1", Role::User), item("2", Role::Assistant)];
    reading(items, Settlement::Settled, None)
}

#[test]
fn follows_the_window_to_the_conversation_a_new_or_resume_left_it_on_holding_until_it_names_one() {
    let home = Home::new();
    let stand = Rc::new(Stand {
        asked: RefCell::new(Vec::new()),
        reading: settled_record("hello"),
    });
    let (adapter, _fakes) = adapter_with(&home, Rc::clone(&stand) as Rc<dyn Records>);
    let plan = prepare(&adapter, &Request::default()).unwrap();
    let (window, native) = (plan.window, plan.native_session.unwrap());
    let host = AnsweringHost::new(|_| Ok(json!({ "ok": true })));
    let pane = Pane {
        id: "s1-zeus".to_owned(),
        generation: 1,
    };
    let ready = || finished(window.ready(&host, &pane)).unwrap();
    // Until its extension starts, Pi has not said which conversation it shows.
    let before = finished(window.observe()).unwrap();
    assert!(before.unnamed);
    let held = before.waiting.unwrap().reason.unwrap();
    assert!(held.contains("Pi has not said"), "{held}");
    assert_eq!(ready(), Readiness::Held(Held::Because(held)));
    shows(&home, &native);
    assert!(finished(window.observe()).unwrap().settled);
    assert_eq!(ready(), Readiness::Ready);

    // /new: the extension says the window shows another conversation.
    let fresh = "0199a6f0-4cc1-7d3e-9f7a-3c5b2e1d0a98";
    shows(&home, fresh);
    let observed = finished(window.observe()).unwrap();
    assert_eq!(observed.switched.as_deref(), Some(fresh));
    assert!(!observed.settled);
    assert_eq!(ready(), Readiness::Held(Held::ShowsAnother));

    // The dispatcher follows the window: the new conversation's record is read.
    window.follow(fresh);
    let followed = finished(window.observe()).unwrap();
    assert_eq!(followed.switched, None);
    assert_eq!(stand.asked.borrow().last().unwrap().1, fresh);
    assert_eq!(ready(), Readiness::Ready);
}

/// What the extension writes when it asks Pi to compact the conversation at a rest for the
/// project's size: its word, in the launch's settled folder.
fn asks_for_a_compaction(home: &Home, session: &str, at: i64) {
    let settled = path::join(&[&home.launch_folder(), "settled"]);
    fs::create_dir_all(&settled).unwrap();
    let file = path::join(&[&settled, &format!("{LAUNCH}.compacting.json")]);
    let said = json!({ "launchId": LAUNCH, "sessionId": session, "startedAt": at });
    fs::write(file, format!("{said}\n")).unwrap();
}

#[test]
fn a_window_says_when_its_extension_asked_for_a_compaction_while_the_word_stands_and_the_conversation_is_its_own(
) {
    let home = Home::new();
    let stand = Rc::new(Stand {
        asked: RefCell::new(Vec::new()),
        reading: settled_record("hello"),
    });
    let (adapter, _fakes) = adapter_with(&home, Rc::clone(&stand) as Rc<dyn Records>);
    let plan = prepare(&adapter, &Request::default()).unwrap();
    let (window, native) = (plan.window, plan.native_session.unwrap());
    assert_eq!(
        window.compaction_asked(),
        CompactionWord::Absent,
        "before any word"
    );
    asks_for_a_compaction(&home, &native, 1_790_000_000_000);
    assert_eq!(
        window.compaction_asked(),
        CompactionWord::Asked(1_790_000_000_000)
    );
    // The window was switched to another conversation (a /new or /resume): the word was the
    // earlier one's.
    window.follow("0199a6f0-4cc1-7d3e-9f7a-3c5b2e1d0a98");
    assert_eq!(window.compaction_asked(), CompactionWord::Absent);
    window.follow(&native);
    assert_eq!(
        window.compaction_asked(),
        CompactionWord::Asked(1_790_000_000_000)
    );
    // Taken back as the compaction ends.
    let settled = path::join(&[&home.launch_folder(), "settled"]);
    fs::remove_file(path::join(&[
        &settled,
        &format!("{LAUNCH}.compacting.json"),
    ]))
    .unwrap();
    assert_eq!(window.compaction_asked(), CompactionWord::Absent);
}

#[test]
fn reads_each_turn_s_end_from_the_extension_s_settled_marker() {
    let home = Home::new();
    let quota = Arc::new(Quota::Exhausted {
        at: None,
        resets_at: Some("2026-09-22T10:00:00.000Z".to_owned()),
    });
    let stand = Rc::new(Stand {
        asked: RefCell::new(Vec::new()),
        reading: reading(Vec::new(), Settlement::Unknown, Some(Arc::clone(&quota))),
    });
    let (adapter, _fakes) = adapter_with(&home, Rc::clone(&stand) as Rc<dyn Records>);
    let plan = prepare(&adapter, &Request::default()).unwrap();
    let observed = finished(plan.window.observe()).unwrap();
    assert!(observed.settled, "no turn begun, nothing in flight");
    assert_eq!(observed.quota, Some(quota));
    let asked = stand.asked.borrow();
    let (harness, session, options) = &asked[0];
    assert_eq!(
        (*harness, session.as_str()),
        (Harness::Pi, plan.native_session.as_deref().unwrap())
    );
    assert_eq!(
        options.pi_settlement,
        Some(PiSettlement {
            directory: Some(path::join(&[&home.launch_folder(), "settled"])),
            launch_id: Some(LAUNCH.to_owned()),
        })
    );
}

mod compaction;
mod failed;
mod install;
mod resumed;
mod roles;

#[test]
fn a_leads_pi_window_is_opened_as_the_chiefs() {
    // Pi's window is told its role by its role text alone: a lead's and the chief's launches
    // are the same but for the role's name in the path of its file. Each on a home of its
    // own, so that what a launch draws (a session) is the same.
    let shape = |role: &'static str| {
        let home = Home::new();
        let (adapter, _fakes) = adapter(&home);
        let handle = if role == "lead" { "lead-1" } else { "chief" };
        let plan = prepare(
            &adapter,
            &Request {
                role,
                handle,
                message: None,
                ..Request::default()
            },
        )
        .unwrap();
        // Pi names its fresh session by the participant's handle, which is the one thing that
        // differs by who the window is.
        cf_harness::testing::shape_of(&plan, role, &home.root)
            .into_iter()
            .map(|line| line.replace(&format!("cf-1-{handle}-"), "cf-1-HANDLE-"))
            .collect::<Vec<_>>()
    };
    cf_harness::testing::assert_same_shape(&shape("lead"), &shape("chief"));
}
