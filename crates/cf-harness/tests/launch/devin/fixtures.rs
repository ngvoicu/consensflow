//! What the ported tests of Devin's adapter are made of: a throwaway home with a
//! stand-in `devin`, the launch to prepare, and a record that says what a test
//! says it does.

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use cf_base::env::Env;
use cf_base::path;
use cf_harness::contract::{
    Adapter, Agent, HostError, Launch, LaunchId, Pane, Prepared, Records, Specs, Window, Work,
};
use cf_harness::devin::DevinAdapter;
use cf_harness::records::{Item, Options, Reading, Record, Role, Settlement};
use cf_harness::testing::{
    called, fake_executable, finished, named, AnsweringHost, Fakes, FIRST_MESSAGE_MS,
};
use cf_proto::agents::Harness;
use cf_proto::specs::Variant;
use serde_json::{json, Value};
use tempfile::TempDir;

/// The launch's id: a uuid, as the engine mints one (Node's tests took any
/// filename-safe word).
pub(super) const LAUNCH: &str = "2c3d4e5f-6071-4283-9cad-1e2f3a4b5c6d";
pub(super) const TASK: &str = "[ConsensFlow m-1 · T-1 · task from @chief]\nWrite the parser";

/// A throwaway home, Devin config folder and a stand-in `devin` on PATH that
/// says its version.
pub(super) struct Home {
    pub(super) root: String,
    pub(super) vars: Vec<(String, String)>,
    pub(super) executable: String,
    pub(super) fakes: Fakes,
    pub(super) _dir: TempDir,
}

impl Home {
    pub(super) fn new() -> Self {
        Self::on(&[], "devin")
    }

    /// A machine whose environment says Windows, where Devin is a program with
    /// an extension Windows starts, which a POSIX machine finds in its place.
    pub(super) fn windows() -> Self {
        Self::on(
            &[("OS", "Windows_NT")],
            if cfg!(windows) { "devin" } else { "devin.exe" },
        )
    }

    pub(super) fn on(more: &[(&str, &str)], stand_in: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("cf-devin-adapter-")
            .tempdir()
            .unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let mut vars: Vec<(String, String)> = [
            ("HOME", "home"),
            ("CONSENSFLOW_HOME", "consensflow"),
            ("XDG_CONFIG_HOME", "config"),
            ("PATH", "bin"),
        ]
        .into_iter()
        .map(|(name, folder)| (name.to_owned(), path::join(&[&root, folder])))
        .collect();
        vars.extend(
            more.iter()
                .map(|&(name, value)| (name.to_owned(), value.to_owned())),
        );
        fs::create_dir_all(dir.path().join("bin")).unwrap();
        let executable = fake_executable(&dir.path().join("bin").join(stand_in));
        let fakes = Fakes::new(&Env::from_vars(vars.iter().cloned()));
        let home = Self {
            _dir: dir,
            root,
            vars,
            executable: executable.to_string_lossy().into_owned(),
            fakes,
        };
        home.says("devin 3000.10.22");
        home
    }

    /// Devin's store of sessions, made in this home as Devin makes it: `sessions.db` in
    /// its data folder (`AppData/Roaming` in the home on Windows, `.local/share`
    /// elsewhere), a table of sessions and a table of the messages of each.
    pub(super) fn store(&self) -> Store {
        let home = Path::new(&self.root).join("home");
        let data = if cfg!(windows) {
            home.join("AppData").join("Roaming")
        } else {
            home.join(".local").join("share")
        };
        let folder = data.join("devin").join("cli");
        fs::create_dir_all(&folder).unwrap();
        let db = rusqlite::Connection::open(folder.join("sessions.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, main_chain_id TEXT);
             CREATE TABLE message_nodes (row_id INTEGER PRIMARY KEY, session_id TEXT,
               node_id TEXT, parent_node_id TEXT, chat_message TEXT, created_at TEXT)",
        )
        .unwrap();
        Store(db)
    }

    /// What the stand-in `devin` says to `--version`, its line end with it.
    pub(super) fn says(&self, version: &str) {
        let line_end = if cfg!(windows) { "\r\n" } else { "\n" };
        self.fakes.processes.every_answer(
            &called(Path::new(&self.executable)),
            Ok(format!("{version}{line_end}")),
        );
    }

    /// The programs run since the last time this asked, each as a test names
    /// it (`devin --version`).
    pub(super) fn asked(&self) -> Vec<String> {
        self.fakes
            .processes
            .take_ran()
            .iter()
            .map(|(program, _)| named(program))
            .collect()
    }

    pub(super) fn env(&self) -> Env {
        Env::from_vars(self.vars.iter().cloned())
    }

    /// An adapter of windows that run in this home, the engine's record read as `records`.
    pub(super) fn adapter_over(&self, records: Option<Rc<dyn Records>>) -> DevinAdapter {
        let env = self.env();
        let mut services = self.fakes.services(&env, Path::new(&self.root));
        if let Some(records) = records {
            services.records = records;
        }
        DevinAdapter::new(&services)
    }

    pub(super) fn adapter(&self) -> DevinAdapter {
        self.adapter_over(None)
    }

    /// Where the launch's own files are.
    pub(super) fn folder(&self) -> String {
        path::join(&[&self.root, "consensflow", "integrations", "devin", LAUNCH])
    }

    pub(super) fn wire(&self) -> String {
        path::join(&[&self.folder(), "wire.jsonl"])
    }

    /// Devin's own log says its window now shows `session`.
    pub(super) fn selects(&self, session: &str) {
        fs::write(self.wire(), shows(session)).unwrap();
    }

    pub(super) fn appends(&self, text: &str) {
        let mut log = fs::read(self.wire()).unwrap();
        log.extend_from_slice(text.as_bytes());
        fs::write(self.wire(), log).unwrap();
    }
}

/// Devin's store of sessions, as a test writes it.
pub(super) struct Store(rusqlite::Connection);

impl Store {
    /// A session with nothing said in it.
    pub(super) fn begins(&self, session: &str) {
        self.0
            .execute("INSERT INTO sessions VALUES (?, NULL)", [session])
            .unwrap();
    }

    /// The row `node` of the session holding `message`, below `parent` (the first of a
    /// chain of its own where there is none): the main chain's head from now.
    pub(super) fn writes(&self, session: &str, node: &str, parent: Option<&str>, message: &Value) {
        self.0
            .execute(
                "INSERT INTO message_nodes (session_id, node_id, parent_node_id, chat_message, created_at)
                 VALUES (?, ?, ?, ?, '2026-11-10T20:35:15Z')",
                (session, node, parent, message.to_string()),
            )
            .unwrap();
        self.0
            .execute(
                "UPDATE sessions SET main_chain_id = ? WHERE id = ?",
                (node, session),
            )
            .unwrap();
    }

    /// A message of `role` on the session's main chain, the first of it.
    pub(super) fn says(&self, session: &str, role: &str, text: &str) {
        let node = format!("{session}-node-1");
        let message = json!({
            "role": role,
            "content": text,
            "message_id": format!("{session}-message-1"),
            "metadata": { "created_at": "2026-10-13T10:00:00Z" },
        });
        self.0
            .execute(
                "INSERT INTO message_nodes (session_id, node_id, parent_node_id, chat_message, created_at)
                 VALUES (?, ?, NULL, ?, '2026-10-13T10:00:00Z')",
                (session, &node, message.to_string()),
            )
            .unwrap();
        self.0
            .execute(
                "UPDATE sessions SET main_chain_id = ? WHERE id = ?",
                (&node, session),
            )
            .unwrap();
    }

    /// The answer `text` that ends the turn of the session's first message, as Devin stores
    /// one it stopped at (`finish_reason: stop`): the main chain's head.
    pub(super) fn replies(&self, session: &str, text: &str) {
        let node = format!("{session}-node-2");
        let message = json!({
            "role": "assistant",
            "content": text,
            "message_id": format!("{session}-message-2"),
            "metadata": { "created_at": "2026-10-13T10:00:05Z", "finish_reason": "stop" },
        });
        self.0
            .execute(
                "INSERT INTO message_nodes (session_id, node_id, parent_node_id, chat_message, created_at)
                 VALUES (?, ?, ?, ?, '2026-10-13T10:00:05Z')",
                (session, &node, format!("{session}-node-1"), message.to_string()),
            )
            .unwrap();
        self.0
            .execute(
                "UPDATE sessions SET main_chain_id = ? WHERE id = ?",
                (&node, session),
            )
            .unwrap();
    }

    /// A session Devin compacted once its turn was over, as its store has it (T-1388,
    /// Devin 3000.12.43, `/compact` through `devin acp`): the main chain is a new one of
    /// system messages alone, five that open any chain, the listing of the skills it
    /// loaded, and the summary of the conversation (`devin-rs/summary`). The messages the
    /// summary sums up are no longer on the chain, and none of them is a message of the
    /// user's.
    pub(super) fn is_compacted(&self, session: &str) {
        let skills =
            json!({ "agent-ext/skills-loaded": { "skills": [], "is_initial_listing": true } });
        let summary = json!({
            "chisel/conversation_history": { "messages": [] },
            "devin-rs/summary": { "source": "file_compactor", "kept_turns": 0 },
        });
        let mut chain: Vec<(&str, Option<Value>)> = (1..=5)
            .map(|at| {
                (
                    "The system's opening.",
                    (at == 1).then(|| json!({ "barista/cross_session_stable": true })),
                )
            })
            .collect();
        chain.push(("The skills loaded.", Some(skills)));
        chain.push(("The conversation so far.", Some(summary)));
        let mut parent: Option<String> = None;
        for (at, (text, extensions)) in chain.into_iter().enumerate() {
            // A chain of its own, whatever the session had before it.
            let node = format!("{session}-compacted-{}", at + 1);
            let mut metadata = json!({ "created_at": "2026-11-10T20:35:15Z" });
            if let Some(extensions) = extensions {
                metadata["extensions"] = extensions;
            }
            let message = json!({
                "role": "system",
                "content": text,
                "message_id": format!("{session}-compacted-message-{}", at + 1),
                "metadata": metadata,
            });
            self.0
                .execute(
                    "INSERT INTO message_nodes (session_id, node_id, parent_node_id, chat_message, created_at)
                     VALUES (?, ?, ?, ?, '2026-11-10T20:35:15Z')",
                    (session, &node, &parent, message.to_string()),
                )
                .unwrap();
            self.0
                .execute(
                    "UPDATE sessions SET main_chain_id = ? WHERE id = ?",
                    (&node, session),
                )
                .unwrap();
            parent = Some(node);
        }
    }
}

/// The line the log gains when its window configures a conversation it opens.
pub(super) fn shows(session: &str) -> String {
    let record = json!({
        "sessionId": session,
        "update": { "sessionUpdate": "config_option_update", "configOptions": [{ "id": "mode" }] },
    });
    format!("{record}\n")
}

/// A launch to prepare: a worker's, unless a test changes it.
pub(super) struct Request {
    pub(super) role: &'static str,
    pub(super) handle: &'static str,
    pub(super) instructions: String,
    pub(super) resume: Option<String>,
    pub(super) message: Option<String>,
    pub(super) agent: Option<Agent<'static>>,
    pub(super) first_message_ms: i64,
    /// The Specmint variant a chief is given, where its project has specs on.
    pub(super) specs: Option<Variant>,
    /// The folder its project keeps its specs in, relative to the project.
    pub(super) folder: &'static str,
    /// The size its project's members compact at, where the project chose one.
    pub(super) compaction: Option<u32>,
    /// Whether the project has its members run without Claude Code's own advisor tool.
    pub(super) advisor_off: bool,
    /// Whether the project has Claude Code's prompt suggestion off for its windows.
    pub(super) suggestion_off: bool,
}

impl Default for Request {
    fn default() -> Self {
        Self {
            role: "worker",
            handle: "zeus",
            instructions: "# ConsensFlow worker\n\nRole text for the test.".to_owned(),
            resume: None,
            message: Some(TASK.to_owned()),
            agent: Some(Agent {
                model: Some("swe-1-6-slow"),
                ..Agent::default()
            }),
            first_message_ms: FIRST_MESSAGE_MS,
            specs: None,
            folder: ".specs",
            compaction: None,
            advisor_off: false,
            suggestion_off: false,
        }
    }
}

impl Request {
    /// A chief's launch: no model of its own, no first message.
    pub(super) fn chief() -> Self {
        Self {
            role: "chief",
            handle: "chief",
            agent: None,
            message: None,
            ..Self::default()
        }
    }

    /// A window on the conversation `session`, opened again.
    pub(super) fn resumed(session: &str) -> Self {
        Self {
            resume: Some(session.to_owned()),
            message: None,
            ..Self::default()
        }
    }
}

pub(super) fn prepare_as(
    adapter: &DevinAdapter,
    request: &Request,
    id: &str,
) -> Result<Prepared, String> {
    let id = LaunchId::new(id).unwrap();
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
        starts_given_up: 0,
    };
    finished(adapter.prepare(&launch))
}

pub(super) fn prepare(adapter: &DevinAdapter, request: &Request) -> Result<Prepared, String> {
    prepare_as(adapter, request, LAUNCH)
}

/// The window of a prepared launch.
pub(super) fn window(adapter: &DevinAdapter, request: &Request) -> Rc<dyn Window> {
    prepare(adapter, request).unwrap().window
}

pub(super) fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|&word| word.to_owned()).collect()
}

pub(super) fn pane() -> Pane {
    Pane {
        id: "s1-zeus".to_owned(),
        generation: 2,
    }
}

/// A host whose window can be read, with no paste on its way, and takes every paste.
pub(super) fn readable() -> AnsweringHost<impl Fn(&str) -> Result<Value, HostError>> {
    AnsweringHost::new(|op| {
        Ok(if op == "pane.snapshot" {
            json!({ "ok": true, "pasteInFlight": false })
        } else {
            json!({ "ok": true })
        })
    })
}

/// What Devin's record of a conversation says, as the test says it, and
/// every conversation it was asked of.
pub(super) struct Said {
    pub(super) record: Record,
    pub(super) looked: RefCell<Vec<String>>,
}

impl Said {
    pub(super) fn new(record: Record) -> Rc<Self> {
        Rc::new(Self {
            record,
            looked: RefCell::new(Vec::new()),
        })
    }
}

/// A record that settled, holding one message of the conversation's own.
pub(super) fn settled(session: &str) -> Record {
    Record {
        items: vec![Item {
            id: Arc::from(format!("{session}-1").as_str()),
            role: Role::User,
            text: Arc::from("hello"),
            complete: true,
            at: None,
            commentary: false,
            synthetic: false,
            compaction: false,
            detail: None,
        }],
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
        quota: None,
        settlement: Settlement::Settled,
        pending: Default::default(),
        monitors: Vec::new(),
        commands: Vec::new(),
        lines: Box::default(),
        beside: Vec::new(),
    }
}

impl Records for Said {
    fn look<'a>(
        &'a self,
        _harness: Harness,
        session: &'a str,
        _options: &'a Options,
    ) -> Work<'a, Arc<Reading>> {
        self.looked.borrow_mut().push(session.to_owned());
        let mut record = self.record.clone();
        for item in &mut record.items {
            item.id = Arc::from(format!("{session}-1").as_str());
        }
        Box::pin(async move { Arc::new(Reading::Known(record)) })
    }

    fn has_transcript<'a>(
        &'a self,
        _harness: Harness,
        _session: &'a str,
    ) -> Work<'a, Result<bool, String>> {
        Box::pin(async { Ok(false) })
    }
}
