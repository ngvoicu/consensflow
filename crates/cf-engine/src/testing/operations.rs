//! The engine's operations as a test calls them (the human's, the pane host's
//! exits, and a restart's engine, which the human's Resume then brings the
//! project back on): each written down where it begins, by its
//! Node name, as the Node recorder marks the dispatcher's operations a test
//! calls, with what it answered, or failed with, once it ends; and the work
//! it began run to stillness. Calls a test made without awaiting the first
//! are begun where they were called and run after ([`Context::begin_pass`]).

use std::future::Future;
use std::rc::{Rc, Weak};

use cf_harness::contract::Pane;
use cf_ledger::{
    DeletedProject, NewProject, ParticipantView, ProjectView, RemovedMember, TaskReleased,
};
use serde::Serialize;
use serde_json::{json, Value};

use super::context::Context;
use super::executor::Answer;
use crate::chief_switch::SwitchTo;
use crate::dispatcher::{Dispatcher, SwitchWhen};
use crate::seams::EngineError;
use crate::turn_end::Finished;
use crate::windows::Activity;

/// What a Switch chief is asked, as `switchChief` is given it.
fn switch_asked(project: i64, to: &SwitchTo, when: SwitchWhen, note: bool) -> Value {
    let mut asked = json!({ "harness": to.harness, "model": to.model });
    if when == SwitchWhen::Turn {
        asked["when"] = json!("turn");
    }
    if note {
        asked["note"] = json!(true);
    }
    json!([project, asked])
}

/// An answer as the Node recorder writes it: the JSON the ledger's views are.
pub(super) fn answer<T: Serialize>(answer: &T) -> Value {
    serde_json::to_value(answer).expect("an answer as JSON")
}

/// What an operation that answers nothing answered: JavaScript's `undefined`.
pub(super) fn nothing(_: &()) -> Value {
    json!({ "$undefined": true })
}

impl Context {
    /// Writes down an operation where it begins, and its answer, as `told`
    /// writes it, or its failure once it ends: the work, as it ran.
    pub(super) fn operation<T: 'static>(
        &self,
        name: &str,
        args: Value,
        told: fn(&T) -> Value,
        work: impl Future<Output = Result<T, EngineError>> + 'static,
    ) -> impl Future<Output = Result<T, EngineError>> + 'static {
        let (at, recorder) = (self.recorder.op(name, args), self.recorder.clone());
        async move {
            let result = work.await;
            match &result {
                Ok(done) => recorder.answered(at, told(done)),
                Err(cause) => recorder.threw(at, &cause.to_string()),
            }
            result
        }
    }

    /// A pass begun where it is called, its first wait not passed:
    /// [`Context::finish`] or [`Context::settle`] runs the rest.
    pub fn begin_pass(&self) -> Answer<Result<(), EngineError>> {
        let dispatcher = Rc::clone(&self.dispatcher);
        let pass = self.operation("pass", json!([]), nothing, async move {
            dispatcher.pass().await
        });
        self.executor.start_now(pass)
    }

    /// A project opened (`openProject`), begun where it is called.
    pub fn begin_open_project(
        &self,
        request: Value,
    ) -> Answer<Result<Option<ProjectView>, EngineError>> {
        let dispatcher = Rc::clone(&self.dispatcher);
        let asked = request.clone();
        let open = self.operation("openProject", json!([request]), answer, async move {
            let request = NewProject::from_json(&super::context::staffed(&asked))?;
            dispatcher.open_project(request).await
        });
        self.executor.start_now(open)
    }

    /// The human sends a member on Vacation, begun where it is called.
    pub fn begin_send_on_vacation(
        &self,
        project: i64,
        handle: &str,
    ) -> Answer<Result<ParticipantView, EngineError>> {
        let (dispatcher, handle) = (Rc::clone(&self.dispatcher), handle.to_owned());
        let sending = self.operation(
            "sendOnVacation",
            json!([project, handle]),
            answer,
            async move { dispatcher.send_on_vacation(project, &handle).await },
        );
        self.executor.start_now(sending)
    }

    /// The human sends a member on Vacation.
    pub fn send_on_vacation(
        &self,
        project: i64,
        handle: &str,
    ) -> Result<ParticipantView, EngineError> {
        let sending = self.begin_send_on_vacation(project, handle);
        self.finish(sending)
    }

    /// The human brings a member back from Vacation.
    pub fn bring_back_from_vacation(
        &self,
        project: i64,
        handle: &str,
    ) -> Result<ParticipantView, EngineError> {
        self.dispatcher.bring_back_from_vacation(project, handle)
    }

    /// A member's backup taken off the staff, begun where it is called.
    pub fn begin_remove_backup(
        &self,
        project: i64,
        handle: &str,
    ) -> Answer<Result<ParticipantView, EngineError>> {
        let (dispatcher, handle) = (Rc::clone(&self.dispatcher), handle.to_owned());
        let removal = self.operation(
            "removeBackup",
            json!([project, handle]),
            answer,
            async move { dispatcher.remove_backup(project, &handle).await },
        );
        self.executor.start_now(removal)
    }

    /// A member's backup taken off the staff.
    pub fn remove_backup(
        &self,
        project: i64,
        handle: &str,
    ) -> Result<ParticipantView, EngineError> {
        let removal = self.begin_remove_backup(project, handle);
        self.finish(removal)
    }

    /// A member's backup replaced.
    pub fn change_backup(
        &self,
        project: i64,
        handle: &str,
        backup: cf_ledger::NewMember,
    ) -> Result<ParticipantView, EngineError> {
        let change = self.begin_change_backup(project, handle, backup);
        self.finish(change)
    }

    /// A member's backup replaced, begun where it is called.
    pub fn begin_change_backup(
        &self,
        project: i64,
        handle: &str,
        backup: cf_ledger::NewMember,
    ) -> Answer<Result<ParticipantView, EngineError>> {
        let (dispatcher, handle) = (Rc::clone(&self.dispatcher), handle.to_owned());
        let change = self.operation(
            "changeBackup",
            json!([project, handle]),
            answer,
            async move { dispatcher.change_backup(project, &handle, &backup).await },
        );
        self.executor.start_now(change)
    }

    /// A member taken off the staff, begun where it is called.
    pub fn begin_remove_member(
        &self,
        project: i64,
        handle: &str,
    ) -> Answer<Result<RemovedMember, EngineError>> {
        let (dispatcher, handle) = (Rc::clone(&self.dispatcher), handle.to_owned());
        let removal = self.operation(
            "removeMember",
            json!([project, handle]),
            answer,
            async move { dispatcher.remove_member(project, &handle).await },
        );
        self.executor.start_now(removal)
    }

    /// The human's Resume (`resumeProject`).
    pub fn resume_project(&self, project: i64) -> Result<Option<ProjectView>, EngineError> {
        self.run(self.resuming(project))
    }

    /// The human's Resume, begun where it is called.
    pub fn begin_resume_project(
        &self,
        project: i64,
    ) -> Answer<Result<Option<ProjectView>, EngineError>> {
        self.executor.start_now(self.resuming(project))
    }

    fn resuming(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Option<ProjectView>, EngineError>> + 'static {
        let dispatcher = Rc::clone(&self.dispatcher);
        self.operation("resumeProject", json!([project]), answer, async move {
            dispatcher.resume_project(project).await
        })
    }

    /// The human's Close (`closeProject`).
    pub fn close_project(&self, project: i64) -> Result<Option<ProjectView>, EngineError> {
        self.run(self.closing(project))
    }

    /// The human's Close, begun where it is called.
    pub fn begin_close_project(
        &self,
        project: i64,
    ) -> Answer<Result<Option<ProjectView>, EngineError>> {
        self.executor.start_now(self.closing(project))
    }

    fn closing(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Option<ProjectView>, EngineError>> + 'static {
        let dispatcher = Rc::clone(&self.dispatcher);
        self.operation("closeProject", json!([project]), answer, async move {
            dispatcher.close_project(project).await
        })
    }

    /// The human deletes a closed project (`deleteProject`).
    pub fn delete_project(&self, project: i64) -> Result<DeletedProject, EngineError> {
        self.run(self.deleting(project))
    }

    /// The human deletes a closed project, begun where it is called.
    pub fn begin_delete_project(
        &self,
        project: i64,
    ) -> Answer<Result<DeletedProject, EngineError>> {
        self.executor.start_now(self.deleting(project))
    }

    fn deleting(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<DeletedProject, EngineError>> + 'static {
        let dispatcher = Rc::clone(&self.dispatcher);
        self.operation("deleteProject", json!([project]), answer, async move {
            dispatcher.delete_project(project).await
        })
    }

    /// The human takes a member off the staff (`removeMember`).
    pub fn remove_member(&self, project: i64, handle: &str) -> Result<RemovedMember, EngineError> {
        let (dispatcher, handle) = (Rc::clone(&self.dispatcher), handle.to_owned());
        let removal = self.operation(
            "removeMember",
            json!([project, handle]),
            answer,
            async move { dispatcher.remove_member(project, &handle).await },
        );
        self.run(removal)
    }

    /// The person removes a coordinator ([`Dispatcher::remove_coordinator`], the page's
    /// `coordinator.remove`), written down with who left as it left.
    pub fn remove_coordinator(
        &self,
        project: i64,
        who: i64,
        handover: cf_ledger::Handover,
    ) -> Result<cf_ledger::Removed, EngineError> {
        let removal = self.begin_remove_coordinator(project, who, handover);
        self.finish(removal)
    }

    /// A removal of a coordinator begun where it is called, its first wait not passed.
    pub fn begin_remove_coordinator(
        &self,
        project: i64,
        who: i64,
        handover: cf_ledger::Handover,
    ) -> Answer<Result<cf_ledger::Removed, EngineError>> {
        let dispatcher = Rc::clone(&self.dispatcher);
        let removal = self.operation(
            "removeCoordinator",
            json!([project, who, handover.features, handover.rest]),
            |removed: &cf_ledger::Removed| answer(&removed.who),
            async move { dispatcher.remove_coordinator(project, who, handover).await },
        );
        self.executor.start_now(removal)
    }

    /// The human opens a session's window (`openWindow`).
    pub fn open_window(
        &self,
        project: i64,
        handle: &str,
    ) -> Result<Option<ProjectView>, EngineError> {
        let (dispatcher, handle) = (Rc::clone(&self.dispatcher), handle.to_owned());
        let opening = self.operation("openWindow", json!([project, handle]), answer, async move {
            dispatcher.open_window(project, &handle).await
        });
        self.run(opening)
    }

    /// The person adds a lead (the page's `lead.add`).
    pub fn add_lead(
        &self,
        project: i64,
        lead: cf_ledger::NewLead,
    ) -> Result<ParticipantView, EngineError> {
        let dispatcher = Rc::clone(&self.dispatcher);
        let adding = self.operation(
            "addLead",
            json!([project, lead.harness, lead.scope]),
            answer,
            async move { dispatcher.add_lead(project, lead).await },
        );
        self.run(adding)
    }

    /// The person adds a chief to a project with none ([`Dispatcher::add_chief`]).
    pub fn add_chief(
        &self,
        project: i64,
        chief: cf_ledger::NewChief,
        own_hands: Option<bool>,
    ) -> Result<ParticipantView, EngineError> {
        let dispatcher = Rc::clone(&self.dispatcher);
        let adding = self.operation(
            "addChief",
            json!([project, chief.harness, chief.model]),
            answer,
            async move { dispatcher.add_chief(project, chief, own_hands).await },
        );
        self.run(adding)
    }

    /// The person reopens the chief's window on its pane (the page's `chief.reopen`).
    pub fn reopen_chief(&self, project: i64) -> Result<(), EngineError> {
        let dispatcher = Rc::clone(&self.dispatcher);
        let reopening = self.operation(
            "reopenChief",
            json!([project]),
            |_: &()| Value::Null,
            async move { dispatcher.reopen_chief(project).await },
        );
        self.run(reopening)
    }

    /// The person switches a lead to another harness, model or effort (the page's
    /// `lead.switch`), now and with no note first: what 11d's page sent.
    pub fn switch_lead(
        &self,
        project: i64,
        lead: i64,
        to: SwitchTo,
    ) -> Result<ParticipantView, EngineError> {
        self.switch_lead_when(project, lead, to, SwitchWhen::Now, false)
    }

    /// The person switches a lead, now or after its turn, asking it first where things stand
    /// when `note` is set.
    pub fn switch_lead_when(
        &self,
        project: i64,
        lead: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> Result<ParticipantView, EngineError> {
        self.run(self.switching_lead(project, lead, to, when, note))
    }

    /// The person's `lead.switch`, now, begun where it is called.
    pub fn begin_switch_lead(
        &self,
        project: i64,
        lead: i64,
        to: SwitchTo,
    ) -> Answer<Result<ParticipantView, EngineError>> {
        self.executor
            .start_now(self.switching_lead(project, lead, to, SwitchWhen::Now, false))
    }

    fn switching_lead(
        &self,
        project: i64,
        lead: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> impl Future<Output = Result<ParticipantView, EngineError>> + 'static {
        let dispatcher = Rc::clone(&self.dispatcher);
        let asked = json!([project, lead, to.harness, to.model, to.effort]);
        self.operation("switchLead", asked, answer, async move {
            dispatcher.switch_lead(project, lead, to, when, note).await
        })
    }

    /// The person reopens a lead's window on its pane (the page's `lead.reopen`).
    pub fn reopen_lead(&self, project: i64, lead: i64) -> Result<(), EngineError> {
        let dispatcher = Rc::clone(&self.dispatcher);
        let reopening = self.operation(
            "reopenLead",
            json!([project, lead]),
            |_: &()| Value::Null,
            async move { dispatcher.reopen_lead(project, lead).await },
        );
        self.run(reopening)
    }

    /// `by` (the chief's handle, or `human`) finishes T-`number` (`cf task finish`, the
    /// board's Finish): an operation Node's dispatcher had none of.
    pub fn finish_task(
        &self,
        project: i64,
        number: i64,
        by: &str,
    ) -> Result<Finished, EngineError> {
        let (dispatcher, by) = (Rc::clone(&self.dispatcher), by.to_owned());
        let finishing = self.operation(
            "finishTask",
            json!([project, number, by]),
            |finished: &Finished| {
                json!({
                    "task": finished.task.number,
                    "state": finished.task.state,
                    "jobs": finished.jobs,
                    "agents": finished.agents,
                })
            },
            async move { dispatcher.finish_task(project, number, &by).await },
        );
        self.run(finishing)
    }

    /// ConsensFlow gives T-`number` up `because` its window's turn failed, as a look at a failed
    /// turn does (`fail_task`): the give-up alone, at a moment a test chooses.
    pub fn give_up_task(
        &self,
        project: i64,
        number: i64,
        because: &str,
    ) -> Result<(), EngineError> {
        let project = self.dispatcher.known_project(project)?;
        let thread = self
            .ledger
            .borrow()
            .task(project.id, number)?
            .expect("the task");
        let handle = thread.task.assignee.clone().expect("its window's session");
        let participant = self.id(project.id, &handle);
        self.dispatcher
            .fail_task(&project, participant, &thread.task, because, "")
    }

    /// The human hides a session's terminal (`hideWindow`).
    pub fn hide_window(
        &self,
        project: i64,
        handle: &str,
    ) -> Result<Option<ProjectView>, EngineError> {
        let (dispatcher, handle) = (Rc::clone(&self.dispatcher), handle.to_owned());
        let hiding = self.operation("hideWindow", json!([project, handle]), answer, async move {
            dispatcher.hide_window(project, &handle).await
        });
        self.run(hiding)
    }

    /// The human gives a task in a window to another member (`reassignTask`).
    pub fn reassign_task(&self, project: i64, number: i64) -> Result<TaskReleased, EngineError> {
        let dispatcher = Rc::clone(&self.dispatcher);
        let reassigning = self.operation(
            "reassignTask",
            json!([project, number]),
            answer,
            async move { dispatcher.reassign_task(project, number).await },
        );
        self.run(reassigning)
    }

    /// The human deletes a session (`endSession`).
    pub fn end_session(&self, project: i64, handle: &str) -> Result<ProjectView, EngineError> {
        self.run(self.ending_session(project, handle))
    }

    /// The human deletes a session, begun where it is called: its window's close may
    /// wait on the test.
    pub fn begin_end_session(
        &self,
        project: i64,
        handle: &str,
    ) -> Answer<Result<ProjectView, EngineError>> {
        self.executor
            .start_now(self.ending_session(project, handle))
    }

    fn ending_session(
        &self,
        project: i64,
        handle: &str,
    ) -> impl Future<Output = Result<ProjectView, EngineError>> + 'static {
        let (dispatcher, handle) = (Rc::clone(&self.dispatcher), handle.to_owned());
        self.operation("endSession", json!([project, handle]), answer, async move {
            dispatcher.end_session(project, &handle).await
        })
    }

    /// A member marked out for its busy model, as a refusal of one does (T-1112) but with no
    /// window refused: out until `until`, and said to be busy.
    pub fn mark_out_busy(&self, member: i64, until: &str) {
        self.ledger
            .borrow_mut()
            .mark_out_with_kind(member, until, "model busy", cf_ledger::HoldKind::Busy)
            .expect("the member marked out");
    }

    /// The human says a member out of quota is back (`backFromQuota`).
    pub fn back_from_quota(
        &self,
        project: i64,
        handle: &str,
    ) -> Result<ParticipantView, EngineError> {
        let at = self.recorder.op("backFromQuota", json!([project, handle]));
        let back = self.dispatcher.back_from_quota(project, handle);
        match &back {
            Ok(member) => self.recorder.answered(at, answer(member)),
            Err(cause) => self.recorder.threw(at, &cause.to_string()),
        }
        back
    }

    /// The human's Switch chief (`switchChief`).
    pub fn switch_chief(
        &self,
        project: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> Result<Option<ProjectView>, EngineError> {
        self.run(self.switching(project, to, when, note))
    }

    /// The human's Switch chief, begun where it is called.
    pub fn begin_switch_chief(
        &self,
        project: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> Answer<Result<Option<ProjectView>, EngineError>> {
        self.executor
            .start_now(self.switching(project, to, when, note))
    }

    fn switching(
        &self,
        project: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> impl Future<Output = Result<Option<ProjectView>, EngineError>> + 'static {
        let dispatcher = Rc::clone(&self.dispatcher);
        let asked = switch_asked(project, &to, when, note);
        self.operation("switchChief", asked, answer, async move {
            dispatcher.switch_chief(project, to, when, note).await
        })
    }

    /// The last window of `handle` exits, as the pane host says it (`host.exit`).
    pub fn exit(&self, handle: &str) {
        let (host, handle) = (Rc::clone(&self.host), handle.to_owned());
        self.run(async move { host.exit(&handle).await });
    }

    /// The same, begun where it is called: what the exit does may wait on the test.
    pub fn begin_exit(&self, handle: &str) -> Answer<()> {
        let (host, handle) = (Rc::clone(&self.host), handle.to_owned());
        self.executor
            .start_now(async move { host.exit(&handle).await })
    }

    /// An engine made again on the same ledger and fakes, as after a
    /// restart (`context.make()`): the pane host tells it exits too, and the
    /// context holds it until the test is closed.
    pub fn make(&self) -> Restarted<'_> {
        let engine = Dispatcher::new(self.seams.clone());
        self.host.attach(&engine);
        let made = Rc::downgrade(&engine);
        self.restarted.borrow_mut().push(engine);
        Restarted {
            context: self,
            engine: made,
        }
    }
}

/// An engine a restart made ([`Context::make`]).
pub struct Restarted<'a> {
    context: &'a Context,
    engine: Weak<Dispatcher>,
}

impl Restarted<'_> {
    fn engine(&self) -> Rc<Dispatcher> {
        self.engine.upgrade().expect("the context holds the engine")
    }

    /// Open the chief on the engine made by the restart.
    pub fn open_chief(&self, participant: i64) {
        let engine = self.engine();
        self.context
            .run(async move { engine.open_soon(participant, None).await });
    }

    /// The human says a member out of quota is back (`backFromQuota`), to this engine.
    pub fn back_from_quota(
        &self,
        project: i64,
        handle: &str,
    ) -> Result<ParticipantView, EngineError> {
        self.engine().back_from_quota(project, handle)
    }

    /// Until when this engine says `member` is out for a busy model.
    pub fn model_busy_until(&self, member: &ParticipantView) -> Option<String> {
        self.engine().model_busy_until(member)
    }

    /// What this engine says the participant's window is doing.
    pub fn activity(&self, participant: i64) -> Activity {
        self.engine().activity(participant)
    }

    /// Number of forgotten generations still held for settlement.
    pub fn leaving_count(&self) -> usize {
        self.engine().leaving_count()
    }

    /// The pane this engine holds the participant's window in, if any.
    pub fn pane(&self, participant: i64) -> Option<Pane> {
        self.engine().pane(participant)
    }

    /// One pass, everything it began run to stillness.
    pub fn pass(&self) -> Result<(), EngineError> {
        self.context.run(self.passing())
    }

    /// One pass, begun where it is called.
    pub fn begin_pass(&self) -> Answer<Result<(), EngineError>> {
        self.context.executor.start_now(self.passing())
    }

    fn passing(&self) -> impl Future<Output = Result<(), EngineError>> + 'static {
        let engine = self.engine();
        self.context.operation(
            "pass",
            json!([]),
            nothing,
            async move { engine.pass().await },
        )
    }

    /// The human's Switch chief, everything it began run to stillness.
    pub fn switch_chief(
        &self,
        project: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> Result<Option<ProjectView>, EngineError> {
        let engine = self.engine();
        let asked = switch_asked(project, &to, when, note);
        let switching = self
            .context
            .operation("switchChief", asked, answer, async move {
                engine.switch_chief(project, to, when, note).await
            });
        self.context.run(switching)
    }

    /// What was on its way is settled, and nothing else comes of the projects
    /// that were open: they wait for the human's Resume.
    pub fn settle_after_restart(&self) -> Result<(), EngineError> {
        self.context.run(self.settling())
    }

    /// What was on its way is settled, begun where it is called.
    pub fn begin_settle_after_restart(&self) -> Answer<Result<(), EngineError>> {
        self.context.executor.start_now(self.settling())
    }

    fn settling(&self) -> impl Future<Output = Result<(), EngineError>> + 'static {
        let engine = self.engine();
        self.context
            .operation("settleAfterRestart", json!([]), nothing, async move {
                engine.settle_after_restart().await
            })
    }

    /// The human's Resume, of a project this engine's start left suspended.
    pub fn resume_project(&self, project: i64) -> Result<Option<ProjectView>, EngineError> {
        self.context.run(self.resuming(project))
    }

    /// `by` finishes T-`number` with this engine ([`Context::finish_task`]).
    pub fn finish_task(
        &self,
        project: i64,
        number: i64,
        by: &str,
    ) -> Result<Finished, EngineError> {
        let (engine, by) = (self.engine(), by.to_owned());
        let finishing = self.context.operation(
            "finishTask",
            json!([project, number, by]),
            |finished: &Finished| {
                json!({
                    "task": finished.task.number,
                    "state": finished.task.state,
                    "jobs": finished.jobs,
                    "agents": finished.agents,
                })
            },
            async move { engine.finish_task(project, number, &by).await },
        );
        self.context.run(finishing)
    }

    /// The human's Resume, begun where it is called.
    pub fn begin_resume_project(
        &self,
        project: i64,
    ) -> Answer<Result<Option<ProjectView>, EngineError>> {
        self.context.executor.start_now(self.resuming(project))
    }

    fn resuming(
        &self,
        project: i64,
    ) -> impl Future<Output = Result<Option<ProjectView>, EngineError>> + 'static {
        let engine = self.engine();
        self.context
            .operation("resumeProject", json!([project]), answer, async move {
                engine.resume_project(project).await
            })
    }

    /// The human's Close, of a project this engine resumed, begun where it is called.
    pub fn begin_close_project(
        &self,
        project: i64,
    ) -> Answer<Result<Option<ProjectView>, EngineError>> {
        let engine = self.engine();
        let closing =
            self.context
                .operation("closeProject", json!([project]), answer, async move {
                    engine.close_project(project).await
                });
        self.context.executor.start_now(closing)
    }
}
