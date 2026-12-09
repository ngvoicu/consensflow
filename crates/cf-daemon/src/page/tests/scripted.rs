//! An engine that does only what a test scripts: a window that takes three
//! turns to open or hide, saying each, and a lane whose activity, read, does
//! what the test says. What a test does not script it does not call.

use cf_engine::seams::EngineError;
use cf_engine::{Finished, SwitchTo, SwitchWhen};
use cf_harness::contract::Work;
use cf_ledger::{
    DeletedProject, NewMember, NewProject, ParticipantView, ProjectView, RemovedMember,
    TaskReleased,
};

use super::*;

/// What a test's operations do not call.
const UNUSED: &str = "the operations of this test do not call it";

pub(super) struct Scripted {
    /// What the windows did, in order.
    pub(super) steps: Rc<RefCell<Vec<String>>>,
    /// Told the participant whose activity is read.
    pub(super) reading: Box<dyn Fn(i64)>,
    /// The state every window says it is in, which a test sets as it goes.
    pub(super) state: Rc<Cell<&'static str>>,
}

impl Scripted {
    pub(super) fn new() -> Self {
        Self::in_state(Rc::new(Cell::new("idle")))
    }

    /// An engine whose windows are all in the state `state` holds at the time they are asked.
    pub(super) fn in_state(state: Rc<Cell<&'static str>>) -> Self {
        Self {
            steps: Rc::default(),
            reading: Box::new(|_| {}),
            state,
        }
    }

    /// A piece of work that says its three steps, a turn apart, and answers no project.
    fn work(&self, what: String) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        let steps = Rc::clone(&self.steps);
        Box::pin(async move {
            for step in 0..3 {
                steps.borrow_mut().push(format!("{what} {step}"));
                next_turn().await;
            }
            Ok(None)
        })
    }
}

impl Engine for Scripted {
    fn open_window<'a>(
        &'a self,
        _project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<Option<ProjectView>, EngineError>> {
        self.work(format!("open {handle}"))
    }

    fn hide_window<'a>(
        &'a self,
        _project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<Option<ProjectView>, EngineError>> {
        self.work(format!("hide {handle}"))
    }

    fn activity(&self, participant: i64) -> Value {
        (self.reading)(participant);
        json!({ "state": self.state.get() })
    }

    fn holding(&self, _: i64) -> Result<bool, EngineError> {
        Ok(false)
    }

    fn holding_unproven(&self, _: i64) -> Result<bool, EngineError> {
        Ok(false)
    }

    fn hidden(&self, _: i64) -> bool {
        false
    }

    fn pending_switch(&self, _: i64) -> Option<Value> {
        None
    }

    fn pane(&self, _: i64) -> Option<Value> {
        None
    }

    fn unstopped(&self, _: i64) -> Option<Value> {
        None
    }

    fn held(&self, _: i64) -> Option<Value> {
        None
    }

    fn model_busy_until(&self, _: &ParticipantView) -> Option<String> {
        None
    }

    fn open_project(&self, _: NewProject) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn resume_project(&self, _: i64) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn close_project(&self, _: i64) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn delete_project(&self, _: i64) -> Work<'_, Result<DeletedProject, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn switch_chief(
        &self,
        _: i64,
        _: SwitchTo,
        _: SwitchWhen,
        _: bool,
    ) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn end_session<'a>(&'a self, _: i64, _: &'a str) -> Work<'a, Result<ProjectView, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn remove_member<'a>(
        &'a self,
        _: i64,
        _: &'a str,
    ) -> Work<'a, Result<RemovedMember, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn change_backup<'a>(
        &'a self,
        _: i64,
        _: &'a str,
        _: &'a NewMember,
    ) -> Work<'a, Result<ParticipantView, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn remove_backup<'a>(
        &'a self,
        _: i64,
        _: &'a str,
    ) -> Work<'a, Result<ParticipantView, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn send_on_vacation<'a>(
        &'a self,
        _: i64,
        _: &'a str,
    ) -> Work<'a, Result<ParticipantView, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn bring_back_from_vacation(&self, _: i64, _: &str) -> Result<ParticipantView, EngineError> {
        unreachable!("{UNUSED}")
    }

    fn finish_task(&self, _: i64, _: i64) -> Work<'_, Result<Finished, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn reassign_task(&self, _: i64, _: i64) -> Work<'_, Result<TaskReleased, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn add_lead(
        &self,
        _: i64,
        _: cf_ledger::NewLead,
    ) -> Work<'_, Result<ParticipantView, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn add_chief(
        &self,
        _: i64,
        _: cf_ledger::NewChief,
        _: Option<bool>,
    ) -> Work<'_, Result<ParticipantView, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn reopen_lead(&self, _: i64, _: i64) -> Work<'_, Result<(), EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn switch_lead(
        &self,
        _: i64,
        _: i64,
        _: SwitchTo,
        _: SwitchWhen,
        _: bool,
    ) -> Work<'_, Result<ParticipantView, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn reopen_chief(&self, _: i64) -> Work<'_, Result<(), EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn copies_because(&self, _: i64) -> Work<'_, Result<Option<String>, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn remove_coordinator(
        &self,
        _: i64,
        _: i64,
        _: cf_ledger::Handover,
    ) -> Work<'_, Result<cf_ledger::Removed, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn back_from_quota(&self, _: i64, _: &str) -> Result<ParticipantView, EngineError> {
        unreachable!("{UNUSED}")
    }

    fn require_adapter(&self, _: &str) -> Result<(), EngineError> {
        unreachable!("{UNUSED}")
    }

    fn copy_look(
        &self,
        _: i64,
        _: i64,
    ) -> Work<'_, Result<cf_proto::copies::CopyLook, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn copy_remove(
        &self,
        _: i64,
        _: i64,
    ) -> Work<'_, Result<cf_proto::copies::CopyRemoved, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn changes_list(
        &self,
        _: i64,
        _: i64,
        _: Option<String>,
        _: bool,
    ) -> Work<'_, Result<cf_proto::changes::ChangesPage, EngineError>> {
        unreachable!("{UNUSED}")
    }

    fn changes_file(
        &self,
        _: i64,
        _: i64,
        _: String,
        _: u64,
        _: bool,
    ) -> Work<'_, Result<cf_proto::changes::ChangePart, EngineError>> {
        unreachable!("{UNUSED}")
    }
}
