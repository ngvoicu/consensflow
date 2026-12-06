//! A project with a chief, two leads and one member holding every role these tests give.

use cf_ledger::{
    open_ledger, Ledger, LedgerError, NewChief, NewFeature, NewLead, NewMember, NewProject,
    NewTask, Options, TaskCreated, TaskThread, TaskView,
};

pub struct World {
    pub ledger: Ledger,
    pub project: i64,
    pub zeus: i64,
    _dir: tempfile::TempDir,
}

/// The two leads' handles, as `add_lead` names them.
pub const LEAD: &str = "lead-1";
pub const OTHER: &str = "lead-2";

pub fn world() -> World {
    world_gated(false)
}

pub fn world_gated(gate: bool) -> World {
    let dir = tempfile::tempdir().expect("a home");
    let mut ledger =
        open_ledger(&dir.path().join("consensflow.db"), Options::default()).expect("a ledger");
    let view = ledger
        .create_project(&NewProject {
            directory: "/work/app".into(),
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
                roles: [
                    "worker",
                    "integrator",
                    "reviewer",
                    "researcher",
                    "advisor",
                    "tester",
                ]
                .map(String::from)
                .to_vec(),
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
    let mut world = World {
        ledger,
        project: view.id,
        zeus,
        _dir: dir,
    };
    for expected in [LEAD, OTHER] {
        let lead = world
            .ledger
            .add_lead(
                world.project,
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
    world
}

impl World {
    pub fn create(&mut self, task: NewTask) -> Result<TaskCreated, LedgerError> {
        self.ledger.create_task(self.project, &task)
    }

    /// `owner` opens a feature of its own.
    pub fn open(&mut self, owner: &str) -> TaskView {
        self.ledger
            .open_feature(
                self.project,
                &NewFeature {
                    owner: owner.into(),
                    requester: owner.into(),
                    brief: format!("Resume, as {owner} understood it"),
                    ..NewFeature::default()
                },
            )
            .expect("opened")
    }

    /// The chief hands `lead` a feature.
    pub fn hand(&mut self, lead: &str) -> Result<TaskCreated, LedgerError> {
        self.create(NewTask {
            from: "chief".into(),
            to: Some(lead.into()),
            handed: true,
            body: "Build Resume".into(),
            ..NewTask::default()
        })
    }

    /// A task of `pool` from `from`, under `feature`.
    pub fn under(
        &mut self,
        from: &str,
        pool: &str,
        feature: Option<i64>,
    ) -> Result<TaskCreated, LedgerError> {
        self.create(NewTask {
            from: from.into(),
            pool: Some(pool.into()),
            tier: Some("standard".into()),
            feature,
            body: format!("A {pool}'s task"),
            ..NewTask::default()
        })
    }

    pub fn assign(&mut self, number: i64) -> String {
        self.ledger
            .assign_task(self.project, number, self.zeus)
            .expect("assigned")
            .task
            .assignee
            .expect("a session")
    }

    pub fn thread(&self, number: i64) -> TaskThread {
        self.ledger
            .task(self.project, number)
            .expect("read")
            .expect("the task")
    }

    /// The brief queued for a task's window reaches it.
    pub fn arrives(&mut self, number: i64) {
        let brief = self
            .thread(number)
            .messages
            .iter()
            .find(|m| m.kind == "task" && m.state == "queued")
            .expect("its brief")
            .id;
        self.ledger.begin_delivery(brief).expect("begins");
        self.ledger
            .confirm_delivery(brief, None)
            .expect("confirmed");
    }

    /// The handle's participant id.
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

    /// `cf task done` by `by`.
    pub fn done(&mut self, number: i64, by: &str, words: &str) -> Result<TaskView, LedgerError> {
        let by = self.id(by);
        self.ledger
            .record_result_by(self.project, number, by, words)
            .map(|moved| moved.task)
    }

    pub fn count(&self, sql: &str) -> i64 {
        self.ledger
            .sqlite()
            .query_row(sql, [], |row| row.get(0))
            .expect(sql)
    }

    /// The copy of the feature `number`'s row, if it has one.
    pub fn feature_copy(&self, number: i64) -> Option<i64> {
        self.ledger
            .sqlite()
            .query_row(
                "SELECT f.copy_id FROM feature f JOIN task t ON t.id = f.task_id WHERE t.number = ?",
                [number],
                |row| row.get(0),
            )
            .expect("a feature row")
    }
}

/// The code and the words of a refusal.
#[track_caller]
pub fn refused<T: std::fmt::Debug>(result: Result<T, LedgerError>) -> (String, String) {
    match result {
        Ok(value) => panic!("not refused: {value:?}"),
        Err(failed) => (failed.code().unwrap_or("-").to_owned(), failed.to_string()),
    }
}
