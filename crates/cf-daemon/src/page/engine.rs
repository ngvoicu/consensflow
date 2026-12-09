//! What the page's operations call on the engine: the human's operations on the
//! dispatcher, and the projections `board.get` adds to each lane. The
//! operations are written against this trait, so that their tests stand a small
//! stand-in in the engine's place, and the daemon gives
//! [`cf_engine::Dispatcher`].
//!
//! An operation that waits answers a [`Work`]: nothing runs until it is
//! polled, and the handler polls it where it makes the call, so the engine's
//! work is begun in the handler's first poll, in the order the frames were
//! read. The projections and the quota's `back_from_quota` read what the
//! engine knows now and wait for nothing.
//!
//! **A projection is what Node's page copied onto the lane**, and it looked
//! inside none of them: it is the JSON the dispatcher gives, which the lane
//! carries as it is. [`activity`](Engine::activity), [`pane`](Engine::pane) and
//! [`pending_switch`](Engine::pending_switch) answer it so, and the
//! dispatcher's own typed views are written out as Node's dispatcher wrote its
//! objects, here and nowhere else. A stand-in whose activity says more than the
//! dispatcher's does (the scenario of `corners-page-002` gives `since`, a pane
//! `title` and `size`) is then held to the byte too.

use std::collections::BTreeMap;
use std::rc::Rc;

use cf_engine::seams::EngineError;
use cf_engine::{Activity, ActivityState, Dispatcher, Finished, SwitchTo, SwitchWhen};
use cf_harness::contract::{Pane, Work};
use cf_ledger::{
    DeletedProject, Handover, MessageView, NewChief, NewLead, NewMember, NewProject,
    ParticipantView, ProjectView, Removed, RemovedMember, TaskReleased,
};
use cf_proto::changes::{ChangePart, ChangesPage};
use cf_proto::copies::{CopyLook, CopyRemoved};
use serde_json::{json, Map, Value};

/// The engine, as the page's operations use it.
pub trait Engine {
    /// A new project (`openProject`): its chief's window opens after the
    /// answer. None where the project was deleted meanwhile.
    fn open_project(
        &self,
        request: NewProject,
    ) -> Work<'_, Result<Option<ProjectView>, EngineError>>;

    /// A project whose source staff may contain backup links.
    fn open_project_with_staff(
        &self,
        request: NewProject,
        _source: Value,
    ) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        self.open_project(request)
    }

    /// The human's Resume (`resumeProject`).
    fn resume_project(&self, project: i64) -> Work<'_, Result<Option<ProjectView>, EngineError>>;

    /// The person approves a feature's landing held at the gate (`message.approve` of one):
    /// it lands, if neither branch moved since its owner looked. A stand-in that lands nothing
    /// refuses it.
    fn approve_landing(&self, message: i64) -> Work<'_, Result<MessageView, EngineError>> {
        Box::pin(async move {
            Err(EngineError::Refused(
                cf_base::refusal::Refusal::with_status(
                    "no-engine",
                    format!("message {message} is a landing, which this engine does not land"),
                    409,
                ),
            ))
        })
    }

    /// The human's Close (`closeProject`): every window of the project goes.
    fn close_project(&self, project: i64) -> Work<'_, Result<Option<ProjectView>, EngineError>>;

    /// A closed project goes for good (`deleteProject`).
    fn delete_project(&self, project: i64) -> Work<'_, Result<DeletedProject, EngineError>>;

    /// The human's Switch chief (`switchChief`): the chief goes on in a fresh
    /// window on `to`, now or once its turn ends, with a note first if asked.
    fn switch_chief(
        &self,
        project: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> Work<'_, Result<Option<ProjectView>, EngineError>>;

    /// A session's window opened by the human (`openWindow`).
    fn open_window<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<Option<ProjectView>, EngineError>>;

    /// A session's window hidden by the human (`hideWindow`).
    fn hide_window<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<Option<ProjectView>, EngineError>>;

    /// A session deleted with its window (`endSession`).
    fn end_session<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<ProjectView, EngineError>>;

    /// A member off the staff once its step in progress is over
    /// (`removeMember`).
    fn remove_member<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<RemovedMember, EngineError>>;

    /// Replace a backup, closing and forgetting the old one's windows.
    fn change_backup<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
        backup: &'a NewMember,
    ) -> Work<'a, Result<ParticipantView, EngineError>>;

    /// Remove a backup, closing and forgetting its windows.
    fn remove_backup<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<ParticipantView, EngineError>>;

    /// Send a member on Vacation, returning its unopened pool work to the board.
    fn send_on_vacation<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<ParticipantView, EngineError>>;

    /// Bring a member back from Vacation.
    fn bring_back_from_vacation(
        &self,
        project: i64,
        handle: &str,
    ) -> Result<ParticipantView, EngineError>;

    /// The scheduler's currently eligible backup for each affected role.
    fn backup_ready(
        &self,
        _project: &ProjectView,
    ) -> Result<BTreeMap<i64, BTreeMap<String, String>>, EngineError> {
        Ok(BTreeMap::new())
    }

    /// A task given to another member of its tier (`reassignTask`).
    fn reassign_task(
        &self,
        project: i64,
        number: i64,
    ) -> Work<'_, Result<TaskReleased, EngineError>>;

    /// The human's Finish: what the worker of a working task said last is its result,
    /// and nothing it left running is ended (`finishTask`). Refused, with the reason, for
    /// a task that is not working, that no member's open window works on, or whose worker
    /// wrote no complete answer since its latest message.
    fn finish_task(&self, project: i64, number: i64) -> Work<'_, Result<Finished, EngineError>>;

    /// The person makes a lead (`lead.add`): its row, and its window launched with it.
    fn add_lead(
        &self,
        project: i64,
        lead: NewLead,
    ) -> Work<'_, Result<ParticipantView, EngineError>>;

    /// The person adds a chief to a project its leads coordinate (`chief.add`): its row, its
    /// mode where one is given, and its window launched with it in an open project.
    fn add_chief(
        &self,
        project: i64,
        chief: NewChief,
        own_hands: Option<bool>,
    ) -> Work<'_, Result<ParticipantView, EngineError>>;

    /// The person opens a lead's window again on its pane (`lead.reopen`).
    fn reopen_lead(&self, project: i64, lead: i64) -> Work<'_, Result<(), EngineError>>;

    /// The person runs a lead on another harness, model or effort (`lead.switch`), now or after
    /// its turn, asked first where things stand: it goes on with its hand-over, keeping its
    /// participant.
    fn switch_lead(
        &self,
        project: i64,
        lead: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> Work<'_, Result<ParticipantView, EngineError>>;

    /// The person opens the chief's window again, where the project has a lead (`chief.reopen`).
    fn reopen_chief(&self, project: i64) -> Work<'_, Result<(), EngineError>>;

    /// Why a project's features could have no copy, as git says it (`copies.because`).
    fn copies_because(&self, project: i64) -> Work<'_, Result<Option<String>, EngineError>>;

    /// The person removes a coordinator (`coordinator.remove`): its window closes, then one
    /// write hands its work to who `handover` names; a refusal anywhere writes nothing of it.
    fn remove_coordinator(
        &self,
        project: i64,
        who: i64,
        handover: Handover,
    ) -> Work<'_, Result<Removed, EngineError>>;

    /// A member out of quota is back before its reset (`backFromQuota`).
    fn back_from_quota(&self, project: i64, handle: &str) -> Result<ParticipantView, EngineError>;

    /// Refuses a harness ConsensFlow has no adapter for (`requireAdapter`).
    fn require_adapter(&self, harness: &str) -> Result<(), EngineError>;

    /// What a participant's window is doing (`activity`): `{state}`, and
    /// `reason` where there is one to give.
    fn activity(&self, participant: i64) -> Value;

    /// Whether a message waits for the human to send what they typed in the
    /// participant's window (`holding`).
    fn holding(&self, participant: i64) -> Result<bool, EngineError>;

    /// Whether that wait is for keys nothing shows are gone (`holdingUnproven`): the page
    /// says to press Ctrl+U.
    fn holding_unproven(&self, participant: i64) -> Result<bool, EngineError>;

    /// Whether the human hid the window and it has not closed yet (`hidden`).
    fn hidden(&self, participant: i64) -> bool;

    /// The Switch chief waiting for this chief's turn to end (`pendingSwitch`):
    /// `{harness, agent}`, none when nothing waits.
    fn pending_switch(&self, participant: i64) -> Option<Value>;

    /// The participant's live window (`pane`): `{id, generation, harness}`, none when it has
    /// none; `harness` is the one the window was launched with (T-1336), left out where
    /// its launch did not say.
    fn pane(&self, participant: i64) -> Option<Value>;

    /// A stop its window ignored in every round and has not paid, the host
    /// having refused to close it: `{task, rounds}`, none when there is none,
    /// which is nearly always. A lane says it only then, so no other board
    /// answer moves.
    fn unstopped(&self, participant: i64) -> Option<Value>;

    /// What the task of the participant's window waits on, while it does:
    /// `{task, jobs, agents}`, none when it waits on nothing, which is nearly
    /// always. A lane says it only then, as it says an ignored stop.
    fn held(&self, participant: i64) -> Option<Value>;

    /// A task whose resume words wait for its window, and why.
    fn resume_wait(&self, _participant: i64) -> Result<Option<Value>, EngineError> {
        Ok(None)
    }

    /// A task whose message its window has not taken for long, and the words its card says
    /// (`untaken`, T-2542).
    fn untaken(&self, _participant: i64) -> Result<Option<Value>, EngineError> {
        Ok(None)
    }

    /// Notices for a board, computed once where the engine supports it.
    fn untaken_for_board(
        &self,
        project: &ProjectView,
    ) -> Result<BTreeMap<i64, Value>, EngineError> {
        let mut notices = BTreeMap::new();
        for participant in &project.participants {
            if let Some(notice) = self.untaken(participant.id)? {
                notices.insert(participant.id, notice);
            }
        }
        Ok(notices)
    }

    /// Until when `member` is out because its model is busy for a moment, while it is
    /// (`model_busy_until`, T-1357): none when it is not out, or out for anything else.
    /// A lane of the member says it only then, as it says an ignored stop.
    fn model_busy_until(&self, member: &ParticipantView) -> Option<String>;

    /// What git says of a kept copy now, and whether Remove would take it (`copy.look`):
    /// read, never written, with no turn of the project.
    fn copy_look(&self, project: i64, copy: i64) -> Work<'_, Result<CopyLook, EngineError>>;

    /// The person removes a kept copy (`copy.remove`): its folder goes, its branch stays.
    fn copy_remove(&self, project: i64, copy: i64) -> Work<'_, Result<CopyRemoved, EngineError>>;

    /// A page of the files task `number`'s copy changed (`changes.list`, leads step 24b), after
    /// the path `after`; `whole`, for a feature that has landed, since before its first landing.
    /// Read only.
    fn changes_list(
        &self,
        project: i64,
        number: i64,
        after: Option<String>,
        whole: bool,
    ) -> Work<'_, Result<ChangesPage, EngineError>>;

    /// The part from character `from` of the diff of `path`, one of task `number`'s changed
    /// files (`changes.file`, leads step 24b). Read only.
    fn changes_file(
        &self,
        project: i64,
        number: i64,
        path: String,
        from: u64,
        whole: bool,
    ) -> Work<'_, Result<ChangePart, EngineError>>;
}

/// An activity as Node's dispatcher wrote its object: `{state}`, `{state,
/// reason}` for a window out of quota or whose look failed, and for a window
/// that waits, whose reason is `null` when the harness named none
/// (`observed.waiting.reason ?? null`).
fn activity_value(activity: &Activity) -> Value {
    let mut shown = Map::new();
    shown.insert("state".to_owned(), json!(activity.state.as_str()));
    match &activity.reason {
        Some(reason) => {
            shown.insert("reason".to_owned(), json!(reason));
        }
        None if activity.state == ActivityState::Waiting => {
            shown.insert("reason".to_owned(), Value::Null);
        }
        None => {}
    }
    Value::Object(shown)
}

/// A pane as the dispatcher holds it, `{id, generation}`, and the harness its window was launched
/// with where that is known: the page's keys for the window are that harness's, not the
/// harness the member is configured to run now.
fn pane_value(pane: &Pane, harness: Option<&str>) -> Value {
    let mut shown = json!({ "id": pane.id, "generation": pane.generation });
    if let (Some(harness), Some(fields)) = (harness, shown.as_object_mut()) {
        fields.insert("harness".to_owned(), json!(harness));
    }
    shown
}

/// A Switch chief waiting for the turn to end: `{harness, model}`.
fn switch_value(to: &SwitchTo) -> Value {
    json!({ "harness": to.harness, "model": to.model })
}

/// The dispatcher is the engine the daemon gives: each call is its own.
impl Engine for Rc<Dispatcher> {
    fn open_project(
        &self,
        request: NewProject,
    ) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        Box::pin(Dispatcher::open_project(self, request))
    }

    fn open_project_with_staff(
        &self,
        request: NewProject,
        source: Value,
    ) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        Box::pin(Dispatcher::open_project_with_staff(self, request, source))
    }

    fn resume_project(&self, project: i64) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        Box::pin(Dispatcher::resume_project(self, project))
    }

    fn approve_landing(&self, message: i64) -> Work<'_, Result<MessageView, EngineError>> {
        Box::pin(Dispatcher::approve_landing(self, message))
    }

    fn close_project(&self, project: i64) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        Box::pin(Dispatcher::close_project(self, project))
    }

    fn delete_project(&self, project: i64) -> Work<'_, Result<DeletedProject, EngineError>> {
        Box::pin(Dispatcher::delete_project(self, project))
    }

    fn switch_chief(
        &self,
        project: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        Box::pin(Dispatcher::switch_chief(self, project, to, when, note))
    }

    fn open_window<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<Option<ProjectView>, EngineError>> {
        Box::pin(Dispatcher::open_window(self, project, handle))
    }

    fn hide_window<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<Option<ProjectView>, EngineError>> {
        Box::pin(Dispatcher::hide_window(self, project, handle))
    }

    fn end_session<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<ProjectView, EngineError>> {
        Box::pin(Dispatcher::end_session(self, project, handle))
    }

    fn remove_member<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<RemovedMember, EngineError>> {
        Box::pin(Dispatcher::remove_member(self, project, handle))
    }

    fn change_backup<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
        backup: &'a NewMember,
    ) -> Work<'a, Result<ParticipantView, EngineError>> {
        Box::pin(Dispatcher::change_backup(self, project, handle, backup))
    }

    fn remove_backup<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<ParticipantView, EngineError>> {
        Box::pin(Dispatcher::remove_backup(self, project, handle))
    }

    fn send_on_vacation<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<ParticipantView, EngineError>> {
        Box::pin(Dispatcher::send_on_vacation(self, project, handle))
    }

    fn bring_back_from_vacation(
        &self,
        project: i64,
        handle: &str,
    ) -> Result<ParticipantView, EngineError> {
        Dispatcher::bring_back_from_vacation(self, project, handle)
    }

    fn backup_ready(
        &self,
        project: &ProjectView,
    ) -> Result<BTreeMap<i64, BTreeMap<String, String>>, EngineError> {
        Dispatcher::backup_ready(self, project)
    }

    fn reassign_task(
        &self,
        project: i64,
        number: i64,
    ) -> Work<'_, Result<TaskReleased, EngineError>> {
        Box::pin(Dispatcher::reassign_task(self, project, number))
    }

    fn finish_task(&self, project: i64, number: i64) -> Work<'_, Result<Finished, EngineError>> {
        Box::pin(Dispatcher::finish_task(self, project, number, "human"))
    }

    fn add_lead(
        &self,
        project: i64,
        lead: NewLead,
    ) -> Work<'_, Result<ParticipantView, EngineError>> {
        Box::pin(Dispatcher::add_lead(self, project, lead))
    }

    fn add_chief(
        &self,
        project: i64,
        chief: NewChief,
        own_hands: Option<bool>,
    ) -> Work<'_, Result<ParticipantView, EngineError>> {
        Box::pin(Dispatcher::add_chief(self, project, chief, own_hands))
    }

    fn reopen_lead(&self, project: i64, lead: i64) -> Work<'_, Result<(), EngineError>> {
        Box::pin(Dispatcher::reopen_lead(self, project, lead))
    }

    fn switch_lead(
        &self,
        project: i64,
        lead: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> Work<'_, Result<ParticipantView, EngineError>> {
        Box::pin(Dispatcher::switch_lead(self, project, lead, to, when, note))
    }

    fn reopen_chief(&self, project: i64) -> Work<'_, Result<(), EngineError>> {
        Box::pin(Dispatcher::reopen_chief(self, project))
    }

    fn copies_because(&self, project: i64) -> Work<'_, Result<Option<String>, EngineError>> {
        Box::pin(async move { Dispatcher::copies_because(self, project).await })
    }

    fn remove_coordinator(
        &self,
        project: i64,
        who: i64,
        handover: Handover,
    ) -> Work<'_, Result<Removed, EngineError>> {
        Box::pin(Dispatcher::remove_coordinator(self, project, who, handover))
    }

    fn back_from_quota(&self, project: i64, handle: &str) -> Result<ParticipantView, EngineError> {
        Dispatcher::back_from_quota(self, project, handle)
    }

    fn require_adapter(&self, harness: &str) -> Result<(), EngineError> {
        Dispatcher::requires_adapter(self, harness)
    }

    fn activity(&self, participant: i64) -> Value {
        activity_value(&Dispatcher::activity(self, participant))
    }

    fn holding(&self, participant: i64) -> Result<bool, EngineError> {
        Dispatcher::holding(self, participant)
    }

    fn holding_unproven(&self, participant: i64) -> Result<bool, EngineError> {
        Dispatcher::holding_unproven(self, participant)
    }

    fn hidden(&self, participant: i64) -> bool {
        Dispatcher::hidden(self, participant)
    }

    fn pending_switch(&self, participant: i64) -> Option<Value> {
        Dispatcher::pending_switch(self, participant)
            .as_ref()
            .map(switch_value)
    }

    fn pane(&self, participant: i64) -> Option<Value> {
        let harness = Dispatcher::window_harness(self, participant);
        Dispatcher::pane(self, participant)
            .as_ref()
            .map(|pane| pane_value(pane, harness.as_deref()))
    }

    fn unstopped(&self, participant: i64) -> Option<Value> {
        Dispatcher::unstopped(self, participant)
            .map(|ignored| json!({ "task": ignored.task, "rounds": ignored.rounds }))
    }

    fn held(&self, participant: i64) -> Option<Value> {
        Dispatcher::held_for(self, participant)
            .map(|hold| json!({ "task": hold.task, "jobs": hold.jobs, "agents": hold.agents }))
    }

    fn resume_wait(&self, participant: i64) -> Result<Option<Value>, EngineError> {
        Dispatcher::resume_wait(self, participant)
    }

    fn untaken(&self, participant: i64) -> Result<Option<Value>, EngineError> {
        Dispatcher::untaken_on(self, participant)
    }

    fn untaken_for_board(
        &self,
        project: &ProjectView,
    ) -> Result<BTreeMap<i64, Value>, EngineError> {
        Dispatcher::untaken_for_board(self, project)
    }

    fn model_busy_until(&self, member: &ParticipantView) -> Option<String> {
        Dispatcher::model_busy_until(self, member)
    }

    fn copy_look(&self, project: i64, copy: i64) -> Work<'_, Result<CopyLook, EngineError>> {
        Box::pin(Dispatcher::copy_look(self, project, copy))
    }

    fn copy_remove(&self, project: i64, copy: i64) -> Work<'_, Result<CopyRemoved, EngineError>> {
        Box::pin(Dispatcher::copy_remove(self, project, copy))
    }

    fn changes_list(
        &self,
        project: i64,
        number: i64,
        after: Option<String>,
        whole: bool,
    ) -> Work<'_, Result<ChangesPage, EngineError>> {
        Box::pin(async move { Dispatcher::changes_list(self, project, number, after, whole).await })
    }

    fn changes_file(
        &self,
        project: i64,
        number: i64,
        path: String,
        from: u64,
        whole: bool,
    ) -> Work<'_, Result<ChangePart, EngineError>> {
        Box::pin(async move {
            Dispatcher::changes_file(self, project, number, &path, from, whole).await
        })
    }
}

#[cfg(test)]
mod tests;
