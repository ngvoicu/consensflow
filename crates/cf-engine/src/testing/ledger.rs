//! The ledger calls the dispatcher's tests make over and over, as they
//! made them on `context.ledger`: each is the ledger's own, read or written
//! straight (the ledger's calls are no behaviour of the engine's, and the
//! Node traces hold the events they log).

use cf_ledger::{MessageView, NewNote, NewQuestion, NewTask, TaskCreated};
use serde_json::json;

use super::context::Context;

impl Context {
    /// A task from the chief for a pool, at the standard tier, which the
    /// scheduler gives to a member's session (`open` of `withTiers`).
    pub fn pool_task(&self, project: i64, pool: &str, body: &str) -> TaskCreated {
        self.create_task(
            project,
            NewTask {
                from: "chief".to_owned(),
                pool: Some(pool.to_owned()),
                tier: Some("standard".to_owned()),
                body: body.to_owned(),
                ..NewTask::default()
            },
        )
    }

    /// A note from `from` to `to` (`ledger.note`).
    pub fn note(&self, project: i64, from: &str, to: &str, body: &str) -> MessageView {
        self.write_note(project, Some(from), to, body)
    }

    /// A note from ConsensFlow itself to `to` (`ledger.note` with no sender).
    pub fn note_from_consensflow(&self, project: i64, to: &str, body: &str) -> MessageView {
        self.write_note(project, None, to, body)
    }

    fn write_note(&self, project: i64, from: Option<&str>, to: &str, body: &str) -> MessageView {
        self.ledger
            .borrow_mut()
            .note(
                project,
                &NewNote {
                    from: from.map(str::to_owned),
                    to: to.to_owned(),
                    body: body.to_owned(),
                    task: None,
                },
            )
            .expect("a note")
    }

    /// A question from `from` to `to` about task `number` (`ledger.ask`).
    pub fn ask(&self, project: i64, from: &str, to: &str, number: i64, body: &str) -> MessageView {
        self.question(project, from, to, number, body, false)
    }

    /// The chief's urgent word to a task's window (`ledger.ask` with `urgent`).
    pub fn tell(&self, project: i64, to: &str, number: i64, body: &str) -> MessageView {
        self.question(project, "chief", to, number, body, true)
    }

    fn question(
        &self,
        project: i64,
        from: &str,
        to: &str,
        number: i64,
        body: &str,
        urgent: bool,
    ) -> MessageView {
        self.ledger
            .borrow_mut()
            .ask(
                project,
                &NewQuestion {
                    from: Some(from.to_owned()),
                    to: to.to_owned(),
                    body: Some(body.to_owned()),
                    task: Some(number),
                    questions: None,
                    urgent,
                },
            )
            .expect("a question")
    }

    /// A message as it is now (`ledger.message`).
    pub fn message(&self, id: i64) -> MessageView {
        self.ledger
            .borrow()
            .message(id)
            .expect("the ledger read")
            .expect("the message")
    }

    /// A participant's messages, newest first (`ledger.inbox`).
    pub fn inbox(&self, participant: i64) -> Vec<MessageView> {
        self.ledger
            .borrow()
            .inbox(participant, 100)
            .expect("the inbox")
    }

    /// The chief accepts task `number` if its result is in and it is not decided yet: a
    /// follow-up (`after`) of a task in that state waits for the acceptance (T-1118), so a
    /// test that means the follow-up to go to the window now decides the task first.
    pub fn accept_if_done(&self, project: i64, number: i64) {
        let done = self
            .ledger
            .borrow()
            .task(project, number)
            .expect("the ledger read")
            .is_some_and(|thread| thread.task.state == "done");
        if !done {
            return;
        }
        // A task with work in a copy is accepted through its bring-in, as `cf task accept`.
        let brings = self
            .ledger
            .borrow()
            .needs_bring_in(project, number)
            .expect("the ledger read");
        if brings {
            self.accept_task(project, number, "chief", None)
                .expect("the task accepted");
        } else {
            self.ledger
                .borrow_mut()
                .accept_task(project, number, "chief")
                .expect("the task accepted");
        }
    }

    /// `by` accepts T-`number` as `cf task accept` does (`checked`: what was checked of a failed
    /// one): its copy's work brought in first where it has some.
    pub fn accept_task(
        &self,
        project: i64,
        number: i64,
        by: &str,
        checked: Option<&str>,
    ) -> Result<cf_ledger::TaskView, crate::seams::EngineError> {
        let dispatcher = std::rc::Rc::clone(&self.dispatcher);
        let (by, checked) = (by.to_owned(), checked.map(str::to_owned));
        self.run(async move {
            dispatcher
                .accept_task(project, number, &by, checked.as_deref())
                .await
        })
    }

    /// The chief pauses task `number` (`ledger.pauseTask`).
    pub fn pause_task(&self, project: i64, number: i64) {
        self.ledger
            .borrow_mut()
            .pause_task(project, number, Some("chief"), None)
            .expect("the task paused");
    }

    /// The chief resumes task `number` with `body` (`ledger.resumeTask`).
    pub fn resume_task(&self, project: i64, number: i64, body: &str) {
        self.ledger
            .borrow_mut()
            .resume_task(project, number, Some("chief"), body)
            .expect("the task resumed");
    }

    /// The human pauses task `number` (`ledger.pauseTask` by `human`): what the
    /// chief wrote for its window is not taken back.
    pub fn human_pause(&self, project: i64, number: i64) {
        self.ledger
            .borrow_mut()
            .pause_task(project, number, Some("human"), None)
            .expect("the task paused");
    }

    /// The daemon holds task `number` while its member is out of quota, until
    /// a time the test never reaches (`ledger.holdTask`).
    pub fn hold_task(&self, project: i64, number: i64) {
        self.ledger
            .borrow_mut()
            .hold_task(project, number, "2099-01-01T00:00:00.000Z", "out of quota")
            .expect("the task held");
    }

    /// The chief answers `question` in words (`ledger.answer`).
    pub fn answer(&self, project: i64, question: i64, body: &str) -> MessageView {
        let chief = self.id(project, "chief");
        self.ledger
            .borrow_mut()
            .answer(question, chief, Some(&json!(body)), None)
            .expect("an answer")
    }
}
