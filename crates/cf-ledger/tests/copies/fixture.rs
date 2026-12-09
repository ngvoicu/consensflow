//! A project with a chief and one member holding every role these tests give, and what a test
//! reads of the rows no view says.

use cf_ledger::testing::{make_feature, put_under, switch_copies};
use cf_ledger::{
    open_ledger, Ledger, LedgerError, NewChief, NewLead, NewMember, NewProject, NewTask, Options,
    TaskCreated,
};

pub struct World {
    pub ledger: Ledger,
    pub project: i64,
    zeus: i64,
    dir: tempfile::TempDir,
}

/// A copy's row, as far as who works where goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: i64,
    pub task: i64,
    pub from: Option<i64>,
    pub into: Option<i64>,
    pub start_from: Option<String>,
}

pub fn world() -> World {
    let dir = tempfile::tempdir().expect("a home");
    let mut ledger =
        open_ledger(&dir.path().join("consensflow.db"), Options::default()).expect("a ledger");
    let view = ledger
        .create_project(&new_project("/work/app"))
        .expect("a project");
    let zeus = view
        .participants
        .iter()
        .find(|participant| {
            participant.member_id.is_none()
                && participant.handle != "human"
                && participant.handle != "chief"
        })
        .expect("the member")
        .id;
    World {
        ledger,
        project: view.id,
        zeus,
        dir,
    }
}

/// The project every world opens, in the folder `directory`.
fn new_project(directory: &str) -> NewProject {
    NewProject {
        directory: directory.into(),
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
            roles: ["worker", "integrator", "reviewer", "advisor"]
                .map(String::from)
                .to_vec(),
            tier: "standard".into(),
        }],
        gate: false,
        wake_up: None,
        specs: None,
        staff_rules: None,
        compaction: None,
        advisor_tool: false,
        prompt_suggestion: false,
        own_hands: false,
    }
}

impl World {
    /// A second project of the same ledger, in another folder: its id.
    pub fn other_project(&mut self) -> i64 {
        self.ledger
            .create_project(&new_project("/work/other"))
            .expect("another project")
            .id
    }

    /// The ledger's file.
    pub fn file(&self) -> std::path::PathBuf {
        self.dir.path().join("consensflow.db")
    }

    pub fn on(self) -> Self {
        switch_copies(&self.ledger, self.project, true);
        self
    }

    pub fn create(&mut self, task: NewTask) -> Result<TaskCreated, LedgerError> {
        self.ledger.create_task(self.project, &task)
    }

    /// The chief opens a task for the standard members of `pool`.
    pub fn open(&mut self, pool: &str) -> i64 {
        self.open_needing(pool, &[]).expect("a task").task.number
    }

    pub fn open_needing(&mut self, pool: &str, needs: &[i64]) -> Result<TaskCreated, LedgerError> {
        self.create(NewTask {
            from: "chief".into(),
            pool: Some(pool.into()),
            tier: Some("standard".into()),
            needs: numbers(needs),
            body: format!("A {pool}'s task"),
            ..NewTask::default()
        })
    }

    pub fn follow_up(&mut self, after: i64, needs: &[i64]) -> Result<TaskCreated, LedgerError> {
        self.create(NewTask {
            from: "chief".into(),
            after: Some(after),
            needs: numbers(needs),
            body: "The next step".into(),
            ..NewTask::default()
        })
    }

    /// The daemon gives open task `number` a new session of the member; the session's handle.
    pub fn assign(&mut self, number: i64) -> String {
        self.ledger
            .assign_task(self.project, number, self.zeus)
            .expect("assigned")
            .task
            .assignee
            .expect("a session")
    }

    /// A task of `pool`, given its window.
    pub fn at_work(&mut self, pool: &str) -> (i64, String) {
        let number = self.open(pool);
        let session = self.assign(number);
        (number, session)
    }

    /// Its brief reaches its window, and its result is in.
    pub fn finish(&mut self, number: i64) {
        let brief = self
            .ledger
            .task(self.project, number)
            .expect("read")
            .expect("the task")
            .messages
            .iter()
            .find(|message| message.kind == "task" && message.state == "queued")
            .expect("its brief")
            .id;
        self.ledger.begin_delivery(brief).expect("begins");
        self.ledger
            .confirm_delivery(brief, None)
            .expect("confirmed");
        self.ledger
            .record_finished(self.project, number, "Done", (0, 0))
            .expect("finished");
    }

    /// The chief accepts task `number`: a task with work in a copy through the two writes the
    /// engine's bring-in makes, as if git had brought it in.
    pub fn accept(&mut self, number: i64) {
        let plan = self
            .ledger
            .begin_accept(self.project, number, "chief", None)
            .expect("begun");
        match plan {
            cf_ledger::AcceptPlan::Plain => {
                self.ledger
                    .accept_task(self.project, number, "chief")
                    .expect("accepted");
            }
            cf_ledger::AcceptPlan::Bring(bring) => {
                self.ledger
                    .accept_brought(&cf_ledger::Brought {
                        project: self.project,
                        number,
                        by: "chief".into(),
                        checked: None,
                        copy: bring.copy.id,
                        result: bring.result,
                        head: format!("head-of-T-{number}"),
                        into: "main".into(),
                    })
                    .expect("accepted");
            }
        }
    }

    pub fn release(&mut self, number: i64) {
        self.ledger
            .release_task(self.project, number, "the person reassigned it")
            .expect("released");
    }

    /// A lead, and a feature of its own, with the feature's copy where `with_copy`: the
    /// feature's number and its copy.
    pub fn feature(&mut self, with_copy: bool) -> (i64, Option<i64>) {
        let lead = self
            .ledger
            .add_lead(
                self.project,
                &NewLead {
                    harness: "claude-code".into(),
                    model: None,
                    effort: None,
                    model_name: None,
                    scope: "the site".into(),
                    own_hands: false,
                },
            )
            .expect("a lead")
            .handle;
        self.owned_feature(&lead, with_copy)
    }

    /// A feature of `owner`'s own.
    pub fn owned_feature(&mut self, owner: &str, with_copy: bool) -> (i64, Option<i64>) {
        let number = self
            .create(NewTask {
                from: "chief".into(),
                to: Some(owner.into()),
                body: "A feature".into(),
                ..NewTask::default()
            })
            .expect("its task")
            .task
            .number;
        (
            number,
            make_feature(&self.ledger, self.project, number, with_copy),
        )
    }

    /// A task of `pool` under `feature`, open on the board.
    pub fn under(&mut self, pool: &str, feature: i64) -> i64 {
        let number = self.open(pool);
        put_under(&self.ledger, self.project, number, feature);
        number
    }

    pub fn state(&self, number: i64) -> String {
        self.ledger
            .task(self.project, number)
            .expect("read")
            .expect("the task")
            .task
            .state
    }

    pub fn set(&self, sql: &str) {
        self.ledger.sqlite().execute_batch(sql).expect(sql);
    }

    fn one(&self, sql: &str, value: impl rusqlite::ToSql) -> Option<i64> {
        self.ledger
            .sqlite()
            .query_row(sql, [value], |row| row.get(0))
            .expect(sql)
    }

    /// The copy a session's window works in; none: the project's folder.
    pub fn window(&self, handle: &str) -> Option<i64> {
        self.one("SELECT copy_id FROM participant WHERE handle = ?", handle)
    }

    /// The copy the task's accept would bring in.
    pub fn work(&self, number: i64) -> Option<i64> {
        self.one("SELECT copy_id FROM task WHERE number = ?", number)
    }

    pub fn copies(&self) -> Vec<Row> {
        self.ledger
            .sqlite()
            .prepare("SELECT id, task_number, from_copy_id, into_copy_id, start_from FROM copy ORDER BY id")
            .expect("read")
            .query_map([], |row| {
                Ok(Row {
                    id: row.get(0)?,
                    task: row.get(1)?,
                    from: row.get(2)?,
                    into: row.get(3)?,
                    start_from: row.get(4)?,
                })
            })
            .expect("read")
            .map(Result::unwrap)
            .collect()
    }

    pub fn copy(&self, id: Option<i64>) -> Row {
        let id = id.expect("a copy");
        self.copies()
            .into_iter()
            .find(|row| row.id == id)
            .unwrap_or_else(|| panic!("no copy {id}"))
    }

    /// Names a copy and, where `made`, records it made, as its making does.
    pub fn name(&self, copy: i64, branch: &str, made: bool) {
        self.set(&format!(
            "UPDATE copy SET folder = '/copies/{branch}', branch = '{branch}', base = 'base-{branch}', named_at = 'x' WHERE id = {copy}"
        ));
        if made {
            self.set(&format!("UPDATE copy SET made_at = 'x' WHERE id = {copy}"));
        }
    }
}

pub fn numbers(tasks: &[i64]) -> Vec<u64> {
    tasks
        .iter()
        .map(|number| u64::try_from(*number).expect("a task number"))
        .collect()
}
