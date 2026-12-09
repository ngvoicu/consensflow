//! The dispatcher of Node's page tests, as the engine the page is given: each
//! call the page makes on it is the next one Node's operation made, asserted by
//! its name and its arguments, and answered as Node's answered, with the ledger
//! calls its stand-in made made again on the player's ledger, in their place
//! among the ledger's own.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::ready;
use std::rc::Rc;

use cf_base::refusal::Refusal;
use cf_daemon::page::Engine;
use cf_engine::seams::EngineError;
use cf_engine::{Finished, SwitchTo, SwitchWhen};
use cf_harness::contract::Work;
use cf_ledger::{
    ChiefSwitch, DeletedProject, Ledger, LedgerError, NewMember, NewProject, ParticipantView,
    ProjectView, RemovedMember, TaskReleased,
};
use serde::Serialize;
use serde_json::{json, Value};

use crate::ledger::Rig;
use crate::notes::Notes;
use crate::support::compare::differs;

/// The engine of a trace: what its operations call, as Node's stand-ins answered.
pub struct Standin {
    rig: Rc<Rig>,
    notes: Rc<Notes>,
    seams: RefCell<VecDeque<Value>>,
}

/// One call of the stand-in, whose answer is Node's: the ledger calls it made
/// are still to be made.
struct Seam {
    rig: Rc<Rig>,
    notes: Rc<Notes>,
    recorded: Value,
    calls: VecDeque<Value>,
}

impl Standin {
    pub fn new(rig: Rc<Rig>, notes: Rc<Notes>) -> Self {
        Self {
            rig,
            notes,
            seams: RefCell::new(VecDeque::new()),
        }
    }

    /// What the next operation is to call, in order.
    pub fn expect(&self, seams: Vec<Value>) {
        *self.seams.borrow_mut() = seams.into();
    }

    /// After the operation: what it did not call that Node's did.
    pub fn leftover(&self) -> Vec<String> {
        self.seams
            .borrow_mut()
            .drain(..)
            .map(|seam| format!("never called {}", named(&seam)))
            .collect()
    }

    /// The call the page makes now: it is the next one Node's operation made,
    /// with these arguments.
    fn seam(&self, method: &str, args: Vec<Value>) -> Seam {
        let Some(recorded) = self.seams.borrow_mut().pop_front() else {
            self.notes
                .note(format!("called {method} past Node's last call"));
            return Seam::none(&self.rig, &self.notes);
        };
        if recorded["method"] != method || recorded["seam"] != "dispatcher" {
            self.notes.note(format!(
                "called dispatcher.{method}, Node {}",
                named(&recorded)
            ));
        }
        // The arguments are compared as values: a request's keys are in the
        // order Rust's request holds them, as Node's were in its own.
        let asked = Value::Array(args);
        let given = normal(&recorded["args"]);
        if asked != given {
            let what = format!("{method}'s arguments");
            if let Some(why) = differs(&what, asked.to_string(), given.to_string()) {
                self.notes.note(why);
            }
        }
        Seam {
            rig: Rc::clone(&self.rig),
            notes: Rc::clone(&self.notes),
            calls: recorded["calls"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into(),
            recorded,
        }
    }

    /// A projection or a check, answered as Node's stand-in answered it.
    fn recorded(&self, method: &str, args: Vec<Value>) -> Value {
        let seam = self.seam(method, args);
        seam.expect_no_calls();
        seam.recorded["result"].clone()
    }
}

/// A recorded call by its name: `dispatcher.pane`.
fn named(seam: &Value) -> String {
    let word = |field: &str| seam[field].as_str().unwrap_or("?").to_owned();
    format!("{}.{}", word("seam"), word("method"))
}

/// The recorder's `{"$undefined": true}` for a flag that was not given: `false`.
fn normal(args: &Value) -> Value {
    match args {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| {
                    let said = if key == "gate" && value.get("$undefined").is_some() {
                        Value::Bool(false)
                    } else {
                        normal(value)
                    };
                    (key.clone(), said)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(normal).collect()),
        other => other.clone(),
    }
}

impl Seam {
    /// A call there was none of: the problem is noted, and the answer is empty.
    fn none(rig: &Rc<Rig>, notes: &Rc<Notes>) -> Self {
        Self {
            rig: Rc::clone(rig),
            notes: Rc::clone(notes),
            recorded: json!({}),
            calls: VecDeque::new(),
        }
    }

    /// The next ledger call Node's stand-in made, made here: on the same
    /// ledger as the operation's own calls, which are held to their own
    /// readings and events meanwhile.
    fn call<T: Serialize>(
        &mut self,
        method: &str,
        make: impl FnOnce(&mut Ledger) -> Result<T, LedgerError>,
    ) -> Result<T, LedgerError> {
        let Some(recorded) = self.calls.pop_front() else {
            self.notes.note(format!(
                "made ledger {method}, which Node's stand-in did not"
            ));
            return make(&mut self.rig.ledger.borrow_mut());
        };
        let what = format!("the stand-in's ledger {method}");
        if recorded["method"] != method {
            self.notes
                .note(format!("{what}: Node's call was {}", recorded["method"]));
        }
        let (made, problem) = self.rig.around(&recorded, make);
        if let Some(why) = problem {
            self.notes.note(format!("{what}: {why}"));
        }
        made
    }

    fn expect_no_calls(&self) {
        for call in &self.calls {
            self.notes.note(format!(
                "never made the ledger call {} that Node's stand-in made",
                call["method"]
            ));
        }
    }

    /// What the call answered, held to what Node's did: a value, or the words of a refusal.
    fn settle<T: Serialize>(self, answered: &Result<T, EngineError>) {
        self.expect_no_calls();
        let said = &self.recorded;
        match answered {
            Ok(value) => {
                if said.get("refusal").is_some() {
                    self.notes
                        .note(format!("answered, where Node refused: {}", said["refusal"]));
                    return;
                }
                let mut ours = serde_json::to_value(value).unwrap_or(Value::Null);
                let mut theirs = if said["result"].get("$undefined").is_some() {
                    Value::Null
                } else {
                    said["result"].clone()
                };
                cf_ledger::testing::hold_apart_what_members_run_on(&mut ours);
                cf_ledger::testing::hold_apart_what_members_run_on(&mut theirs);
                if let Some(why) = differs("the answer", ours.to_string(), theirs.to_string()) {
                    self.notes.note(why);
                }
            }
            Err(error) => {
                if said["refusal"]["message"] != error.to_string() {
                    self.notes
                        .note(format!("refused with {error:?}, Node {}", said["refusal"]));
                }
            }
        }
    }
}

/// What the dispatcher's own refusals (a string thrown, an `Error`) become here.
fn refused(words: impl Into<String>) -> EngineError {
    EngineError::Refused(Refusal::new("stand-in", words))
}

/// The recorded refusal of a call that made no ledger call, when there is one.
fn thrown(seam: &Seam) -> Option<EngineError> {
    seam.recorded["refusal"]["message"].as_str().map(refused)
}

/// A request as Node's stand-in saw it: `{directory, name, chief, gate, staff}`.
fn project_json(request: &NewProject) -> Value {
    let staff: Vec<Value> = request
        .staff
        .iter()
        .map(|member| {
            // Node's member named its ready-made agent, its handle: this one's name of
            // its model, which a trace's request gave it ([`super::player`]).
            json!({
                "agent": member.model_name.clone().or_else(|| member.model.clone()),
                "harness": member.harness,
                "designer": member.designer,
                "tier": member.tier,
                "roles": member.roles,
            })
        })
        .collect();
    json!({
        "directory": request.directory,
        "name": request.name,
        "chief": request.chief.as_ref().map(|chief| json!({ "harness": chief.harness, "model": chief.model })),
        "gate": request.gate,
        "staff": staff,
    })
}

impl Engine for Standin {
    fn send_on_vacation<'a>(
        &'a self,
        _: i64,
        _: &'a str,
    ) -> Work<'a, Result<ParticipantView, EngineError>> {
        unreachable!("Vacation is not part of the recorded page traces")
    }

    fn bring_back_from_vacation(&self, _: i64, _: &str) -> Result<ParticipantView, EngineError> {
        unreachable!("Vacation is not part of the recorded page traces")
    }

    fn add_lead(
        &self,
        _: i64,
        _: cf_ledger::NewLead,
    ) -> Work<'_, Result<ParticipantView, EngineError>> {
        unreachable!("Making a lead is not part of the recorded page traces")
    }

    fn reopen_chief(&self, _: i64) -> Work<'_, Result<(), EngineError>> {
        unreachable!("the stand-in opens no chief")
    }

    fn add_chief(
        &self,
        _: i64,
        _: cf_ledger::NewChief,
        _: Option<bool>,
    ) -> Work<'_, Result<ParticipantView, EngineError>> {
        unreachable!("Adding a chief is not part of the recorded page traces")
    }

    fn reopen_lead(&self, _: i64, _: i64) -> Work<'_, Result<(), EngineError>> {
        unreachable!("A lead's window is not part of the recorded page traces")
    }

    fn switch_lead(
        &self,
        _: i64,
        _: i64,
        _: SwitchTo,
        _: SwitchWhen,
        _: bool,
    ) -> Work<'_, Result<ParticipantView, EngineError>> {
        unreachable!("A lead's switch is not part of the recorded page traces")
    }

    fn copies_because(&self, _: i64) -> Work<'_, Result<Option<String>, EngineError>> {
        unreachable!("Making a lead is not part of the recorded page traces")
    }

    fn remove_coordinator(
        &self,
        _: i64,
        _: i64,
        _: cf_ledger::Handover,
    ) -> Work<'_, Result<cf_ledger::Removed, EngineError>> {
        unreachable!("Removing a coordinator is not part of the recorded page traces")
    }

    fn open_project(
        &self,
        request: NewProject,
    ) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        let mut seam = self.seam("openProject", vec![project_json(&request)]);
        let answered = seam
            .call("createProject", |ledger| ledger.create_project(&request))
            .map(Some)
            .map_err(EngineError::from);
        seam.settle(&answered);
        Box::pin(ready(answered))
    }

    fn resume_project(&self, project: i64) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        let mut seam = self.seam("resumeProject", vec![json!(project)]);
        let answered = seam
            .call("setProjectState", |ledger| {
                ledger.set_project_state(project, "open")
            })
            .map(Some)
            .map_err(EngineError::from);
        seam.settle(&answered);
        Box::pin(ready(answered))
    }

    fn close_project(&self, project: i64) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        let mut seam = self.seam("closeProject", vec![json!(project)]);
        let answered = seam
            .call("setProjectState", |ledger| {
                ledger.set_project_state(project, "suspended")
            })
            .map(Some)
            .map_err(EngineError::from);
        seam.settle(&answered);
        Box::pin(ready(answered))
    }

    fn delete_project(&self, project: i64) -> Work<'_, Result<DeletedProject, EngineError>> {
        let mut seam = self.seam("deleteProject", vec![json!(project)]);
        let answered = seam
            .call("deleteProject", |ledger| ledger.delete_project(project))
            .map_err(EngineError::from);
        seam.settle(&answered);
        Box::pin(ready(answered))
    }

    fn switch_chief(
        &self,
        project: i64,
        to: SwitchTo,
        when: SwitchWhen,
        note: bool,
    ) -> Work<'_, Result<Option<ProjectView>, EngineError>> {
        let when = match when {
            SwitchWhen::Now => "now",
            SwitchWhen::Turn => "turn",
        };
        let request =
            json!({ "harness": to.harness, "model": to.model, "when": when, "note": note });
        let mut seam = self.seam("switchChief", vec![json!(project), request]);
        let switch = ChiefSwitch {
            harness: to.harness,
            model: to.model,
            effort: None,
            cut: false,
            model_name: None,
        };
        let answered = seam
            .call("switchChief", |ledger| {
                ledger.switch_chief(project, &switch)
            })
            .map(Some)
            .map_err(EngineError::from);
        seam.settle(&answered);
        Box::pin(ready(answered))
    }

    fn open_window<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<Option<ProjectView>, EngineError>> {
        Box::pin(ready(self.window("openWindow", project, handle)))
    }

    fn hide_window<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<Option<ProjectView>, EngineError>> {
        Box::pin(ready(self.window("hideWindow", project, handle)))
    }

    fn end_session<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<ProjectView, EngineError>> {
        let mut seam = self.seam("endSession", vec![json!(project), json!(handle)]);
        let answered = seam
            .call("endSession", |ledger| {
                ledger.end_session(project, handle, "human")
            })
            .map_err(EngineError::from);
        seam.settle(&answered);
        Box::pin(ready(answered))
    }

    fn remove_member<'a>(
        &'a self,
        project: i64,
        handle: &'a str,
    ) -> Work<'a, Result<RemovedMember, EngineError>> {
        let mut seam = self.seam("removeMember", vec![json!(project), json!(handle)]);
        let answered = seam
            .call("removeMember", |ledger| {
                ledger.remove_member(project, handle)
            })
            .map_err(EngineError::from);
        seam.settle(&answered);
        Box::pin(ready(answered))
    }

    fn change_backup<'a>(
        &'a self,
        _: i64,
        _: &'a str,
        _: &'a NewMember,
    ) -> Work<'a, Result<ParticipantView, EngineError>> {
        unreachable!("recorded page traces predate backup operations")
    }

    fn remove_backup<'a>(
        &'a self,
        _: i64,
        _: &'a str,
    ) -> Work<'a, Result<ParticipantView, EngineError>> {
        unreachable!("recorded page traces predate backup operations")
    }

    fn reassign_task(
        &self,
        project: i64,
        number: i64,
    ) -> Work<'_, Result<TaskReleased, EngineError>> {
        let mut seam = self.seam("reassignTask", vec![json!(project), json!(number)]);
        let answered = seam
            .call("releaseTask", |ledger| {
                ledger.release_task(project, number, "by @human")
            })
            .map_err(EngineError::from);
        seam.settle(&answered);
        Box::pin(ready(answered))
    }

    fn back_from_quota(&self, project: i64, handle: &str) -> Result<ParticipantView, EngineError> {
        let mut seam = self.seam("backFromQuota", vec![json!(project), json!(handle)]);
        let found = seam.call("project", |ledger| ledger.project(project));
        let participant = found
            .ok()
            .flatten()
            .and_then(|found| found.participants.into_iter().find(|p| p.handle == handle));
        let answered = match participant {
            Some(participant) if participant.role != "human" => {
                let owner = participant.member_id.unwrap_or(participant.id);
                seam.call("markBack", |ledger| ledger.mark_back(owner, "by @human"))
                    .map_err(EngineError::from)
            }
            _ => Err(refused(format!("no @{handle} in project {project}"))),
        };
        seam.settle(&answered);
        answered
    }

    fn require_adapter(&self, harness: &str) -> Result<(), EngineError> {
        let seam = self.seam("requireAdapter", vec![json!(harness)]);
        seam.expect_no_calls();
        thrown(&seam).map_or(Ok(()), Err)
    }

    fn activity(&self, participant: i64) -> Value {
        self.recorded("activity", vec![json!(participant)])
    }

    fn holding(&self, participant: i64) -> Result<bool, EngineError> {
        Ok(self.recorded("holding", vec![json!(participant)]) == true)
    }

    /// Not recorded: the goldens were recorded before it, and it is asked of every lane.
    fn holding_unproven(&self, _: i64) -> Result<bool, EngineError> {
        Ok(false)
    }

    fn hidden(&self, participant: i64) -> bool {
        self.recorded("hidden", vec![json!(participant)]) == true
    }

    fn pending_switch(&self, participant: i64) -> Option<Value> {
        Some(self.recorded("pendingSwitch", vec![json!(participant)]))
            .filter(|shown| !shown.is_null())
    }

    fn pane(&self, participant: i64) -> Option<Value> {
        Some(self.recorded("pane", vec![json!(participant)])).filter(|shown| !shown.is_null())
    }

    /// Node's dispatcher never says a window ignored its stop.
    fn unstopped(&self, _participant: i64) -> Option<Value> {
        None
    }

    /// Node's dispatcher held no task for a job its harness wakes its agent for, and
    /// finished none: no recording asks it.
    fn held(&self, _participant: i64) -> Option<Value> {
        None
    }

    /// No recording has a member out for a busy model.
    fn model_busy_until(&self, _member: &ParticipantView) -> Option<String> {
        None
    }

    fn finish_task(&self, project: i64, number: i64) -> Work<'_, Result<Finished, EngineError>> {
        let refusal = refused(format!(
            "no recording finishes T-{number} of project {project}"
        ));
        Box::pin(async move { Err(refusal) })
    }

    fn copy_look(
        &self,
        _: i64,
        _: i64,
    ) -> Work<'_, Result<cf_proto::copies::CopyLook, EngineError>> {
        unreachable!("A kept copy is not part of the recorded page traces")
    }

    fn copy_remove(
        &self,
        _: i64,
        _: i64,
    ) -> Work<'_, Result<cf_proto::copies::CopyRemoved, EngineError>> {
        unreachable!("A kept copy is not part of the recorded page traces")
    }

    fn changes_list(
        &self,
        _: i64,
        _: i64,
        _: Option<String>,
        _: bool,
    ) -> Work<'_, Result<cf_proto::changes::ChangesPage, EngineError>> {
        unreachable!("Changes are not part of the recorded page traces")
    }

    fn changes_file(
        &self,
        _: i64,
        _: i64,
        _: String,
        _: u64,
        _: bool,
    ) -> Work<'_, Result<cf_proto::changes::ChangePart, EngineError>> {
        unreachable!("Changes are not part of the recorded page traces")
    }
}

impl Standin {
    /// `openWindow` and `hideWindow` of the stand-ins: the project as the
    /// ledger has it, or what Node's threw.
    fn window(
        &self,
        method: &str,
        project: i64,
        handle: &str,
    ) -> Result<Option<ProjectView>, EngineError> {
        let mut seam = self.seam(method, vec![json!(project), json!(handle)]);
        if let Some(thrown) = thrown(&seam) {
            seam.expect_no_calls();
            return Err(thrown);
        }
        let answered = seam
            .call("project", |ledger| ledger.project(project))
            .map_err(EngineError::from);
        seam.settle(&answered);
        answered
    }
}
