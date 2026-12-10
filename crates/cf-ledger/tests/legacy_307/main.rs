//! A 3.0.7 ledger's copy-era rows under a build that runs no git (no-git §7.3, the cases of
//! §5.1, §5.2 and §5.4): each state is built on a schema-54 ledger in a temporary home with the
//! kept raw-SQL scaffolding (`cf_ledger::testing`), its copy folders made on disk, and then the
//! no-git ledger steps run over it. Copy, landing and feature rows stay as they are and block
//! nothing; a landing held at the gate is withdrawn once; a session that ran in a copy opens
//! afresh once; a second boot writes nothing; no notice names a copy; nothing on disk goes.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod boots;
mod busy;
mod landings;
mod sessions;
mod shapes;

use std::path::{Path, PathBuf};

use cf_ledger::{open_ledger, Ledger, NewChief, NewLead, NewMember, NewProject, NewTask, Options};

/// The leads' handles, as `add_lead` names them.
pub const LEAD: &str = "lead-1";
pub const OTHER: &str = "lead-2";

/// The words of the note a landing's owner is told its landing was withdrawn in (§5.2).
pub fn withdrawn_words(number: i64) -> String {
    format!(
        "A held landing for T-{number} was withdrawn: ConsensFlow no longer lands features, and nothing was merged. Its branch and its folder are as they were; merge it yourself if it is still wanted."
    )
}

/// The words a member at work is told once its window opens afresh (§5.4).
pub fn afresh_words(number: i64) -> String {
    format!(
        "ConsensFlow reopened your window in the project's folder with a fresh conversation, so your earlier conversation on T-{number} is not in it. Read what was done with `cf task get T-{number} --transcript`, then go on with T-{number}."
    )
}

/// The reason a withdrawn landing is cancelled with.
pub const NO_LANDING: &str = "ConsensFlow no longer lands features";

/// What no notice ConsensFlow writes holds.
pub const COPY_WORDS: [&str; 3] = ["copies/", "cf/T-", "worktree"];

/// A 3.0.7 project: a chief, two leads, one member `zeus` of every role, in a home of its own
/// whose ledger is a file, so a boot opens it again.
pub struct World {
    pub ledger: Ledger,
    pub project: i64,
    /// The member's participant.
    pub zeus: i64,
    pub file: PathBuf,
    pub home: tempfile::TempDir,
}

pub fn world(gate: bool) -> World {
    let home = tempfile::tempdir().expect("a home");
    let folder = home.path().join("app");
    std::fs::create_dir(&folder).unwrap();
    let file = home.path().join("consensflow.db");
    let mut ledger = open_ledger(&file, Options::default()).expect("a ledger");
    let view = ledger
        .create_project(&NewProject {
            directory: folder.to_string_lossy().into_owned(),
            name: "app".into(),
            chief: Some(NewChief {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
            }),
            leads: Vec::new(),
            staff: vec![NewMember {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: Some("zeus".into()),
                designer: false,
                roles: ["worker", "reviewer"].map(String::from).to_vec(),
                tier: "standard".into(),
            }],
            gate,
            wake_up: None,
            specs: None,
            staff_rules: None,
            compaction: None,
            advisor_tool: false,
            prompt_suggestion: false,
            own_hands: false,
        })
        .expect("a project");
    let zeus = view
        .participants
        .iter()
        .find(|p| p.member_id.is_none() && p.handle != "human" && p.handle != "chief")
        .expect("the member")
        .id;
    for expected in [LEAD, OTHER] {
        let lead = ledger
            .add_lead(
                view.id,
                &NewLead {
                    harness: "claude-code".into(),
                    model: None,
                    effort: None,
                    model_name: None,
                    scope: "the site".into(),
                    own_hands: false,
                },
            )
            .expect("a lead");
        assert_eq!(lead.handle, expected);
    }
    World {
        ledger,
        project: view.id,
        zeus,
        file,
        home,
    }
}

impl World {
    /// The ledger opened again, as a start opens it.
    pub fn reopen(&mut self) {
        self.ledger.close_in_place().expect("let go");
        self.ledger = open_ledger(&self.file, Options::default()).expect("opened again");
    }

    /// What a start does of the ledger: it opens it, and withdraws what is held (§5.2).
    pub fn boot(&mut self) -> Vec<i64> {
        self.reopen();
        self.ledger.withdraw_held_landings().expect("withdrawn")
    }

    /// The participant `handle` now.
    pub fn id(&self, handle: &str) -> i64 {
        self.ledger
            .sqlite()
            .query_row(
                "SELECT id FROM participant WHERE handle = ? AND left_at IS NULL",
                [handle],
                |row| row.get(0),
            )
            .expect(handle)
    }

    pub fn count(&self, sql: &str) -> i64 {
        self.ledger
            .sqlite()
            .query_row(sql, [], |row| row.get(0))
            .expect(sql)
    }

    /// The rows of messages, events and conversations: what a step that writes nothing
    /// leaves as it was.
    pub fn written(&self) -> (i64, i64, i64) {
        (
            self.count("SELECT count(*) FROM message"),
            self.count("SELECT count(*) FROM event"),
            self.count("SELECT count(*) FROM conversation"),
        )
    }

    /// A feature `owner` opened in 3.0.7, as its rows stand at the upgrade: `owner`'s own task
    /// at work, and its `feature` row; its number.
    pub fn feature(&mut self, owner: &str) -> i64 {
        let number = cf_ledger::testing::put_coordinator_task(
            &self.ledger,
            self.project,
            owner,
            owner,
            "working",
            "Resume",
        );
        cf_ledger::testing::make_feature(&self.ledger, self.project, number, false);
        number
    }

    /// A feature of `owner`'s and its landing 3.0.7 held at the gate, with the proposal it
    /// wrote beside it: the feature's number and the held note.
    pub fn held_landing(&mut self, owner: &str) -> (i64, i64) {
        let number = self.feature(owner);
        let id = cf_ledger::testing::put_held_landing(&self.ledger, self.project, number, owner);
        self.ledger
            .sqlite()
            .execute(
                "INSERT INTO landing_proposal (message_id, owner, head, target, branch)
                 VALUES (?1, ?2, 'x1', 'h0', 'main')",
                rusqlite::params![id, owner],
            )
            .unwrap();
        (number, id)
    }

    /// A copy folder 3.0.7 made for task `number`, on disk, with a file in it.
    pub fn copy_folder(&self, number: i64) -> PathBuf {
        let folder = self
            .home
            .path()
            .join("copies")
            .join("1-abcdef")
            .join(format!("T-{number}"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("work.txt"), "the work\n").unwrap();
        folder
    }

    /// A session `handle` of `zeus` that 3.0.7 ran in a copy of task `number`, made on disk:
    /// the session's id, its copy's and the folder.
    pub fn copy_session(&mut self, handle: &str, number: i64) -> (i64, i64, PathBuf) {
        let folder = self.copy_folder(number);
        let member: String = self
            .ledger
            .sqlite()
            .query_row(
                "SELECT handle FROM participant WHERE id = ?",
                [self.zeus],
                |row| row.get(0),
            )
            .unwrap();
        let (session, copy) = cf_ledger::testing::put_copy_session(
            &self.ledger,
            self.project,
            &member,
            handle,
            number,
            &folder.to_string_lossy(),
        );
        (session, copy, folder)
    }

    /// A worker's task from the chief; its number.
    pub fn task(&mut self) -> i64 {
        self.ledger
            .create_task(
                self.project,
                &NewTask {
                    from: "chief".into(),
                    pool: Some("worker".into()),
                    tier: Some("standard".into()),
                    body: "Build it".into(),
                    ..NewTask::default()
                },
            )
            .expect("a task")
            .task
            .number
    }

    /// Task `number` given to `session` in `state`, as 3.0.7 left it.
    pub fn at_work(&self, number: i64, session: i64, state: &str) {
        self.ledger
            .sqlite()
            .execute(
                "UPDATE task SET assignee_id = ?1, state = ?2 WHERE project_id = ?3 AND number = ?4",
                rusqlite::params![session, state, self.project, number],
            )
            .unwrap();
    }

    /// Every row of `table`, each as its values' text, in the order they were written.
    pub fn rows(&self, table: &str) -> Vec<String> {
        let db = self.ledger.sqlite();
        let mut read = db
            .prepare(&format!("SELECT * FROM {table} ORDER BY rowid"))
            .unwrap();
        let columns = read.column_count();
        read.query_map([], |row| {
            Ok((0..columns)
                .map(|column| format!("{:?}", row.get_ref(column).unwrap()))
                .collect::<Vec<_>>()
                .join("|"))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    /// The bodies of the messages written after message `after`.
    pub fn written_after(&self, after: i64) -> Vec<String> {
        let db = self.ledger.sqlite();
        let mut read = db
            .prepare("SELECT body FROM message WHERE id > ? ORDER BY id")
            .unwrap();
        read.query_map([after], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    /// The newest message's id.
    pub fn last_message(&self) -> i64 {
        self.count("SELECT coalesce(max(id), 0) FROM message")
    }

    /// The notes to `recipient` whose words are `body`.
    pub fn notes_to(&self, recipient: i64, body: &str) -> Vec<(Option<i64>, Option<i64>, String)> {
        let db = self.ledger.sqlite();
        let mut read = db
            .prepare(
                "SELECT m.sender_id, t.number, m.state FROM message m
                   LEFT JOIN task t ON t.id = m.task_id
                  WHERE m.recipient_id = ? AND m.kind = 'note' AND m.body = ? ORDER BY m.id",
            )
            .unwrap();
        read.query_map(rusqlite::params![recipient, body], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    /// The (state, reason) of message `id`.
    pub fn message(&self, id: i64) -> (String, Option<String>) {
        self.ledger
            .sqlite()
            .query_row(
                "SELECT state, reason FROM message WHERE id = ?",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    }

    /// How many events of `kind` name `key` = `value`.
    pub fn events(&self, kind: &str, key: &str, value: i64) -> i64 {
        self.ledger
            .sqlite()
            .query_row(
                "SELECT count(*) FROM event WHERE kind = ?1 AND json_extract(data, ?2) = ?3",
                rusqlite::params![kind, format!("$.{key}"), value],
                |row| row.get(0),
            )
            .unwrap()
    }
}

/// Whether `folder` is still there with what was in it.
pub fn still_there(folder: &Path) {
    assert_eq!(
        std::fs::read_to_string(folder.join("work.txt")).unwrap(),
        "the work\n",
        "{folder:?}"
    );
}
