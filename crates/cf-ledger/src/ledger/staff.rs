//! The ledger's staff and their sessions, as its callers hold them.

use cf_proto::hold::HoldForm;

use super::Ledger;
use crate::{
    staff, Candidate, HoldKind, LedgerError, MemberEdit, MemberView, NewMember, ParticipantView,
    ProjectView, RemovedMember, StaffMember,
};

impl Ledger {
    /// Retire idle sessions, except windows and operations the caller protects.
    pub fn retire_idle_sessions(&mut self, protected: &[i64]) -> Result<usize, LedgerError> {
        staff::retire_idle_sessions(&mut self.store, protected)
    }

    /// Retire idle sessions and return their ids so the engine can forget their records.
    pub fn retire_idle_sessions_with_ids(
        &mut self,
        protected: &[i64],
    ) -> Result<Vec<i64>, LedgerError> {
        staff::retire_idle_sessions_with_ids(&mut self.store, protected)
    }

    /// Retire this session if it is idle; caller has proved its window closed.
    pub fn retire_idle_session(&mut self, id: i64) -> Result<bool, LedgerError> {
        staff::retire_idle_session(&mut self.store, id)
    }

    /// Whether this staff row is a backup rather than an independent member.
    pub fn is_backup(&self, project: i64, handle: &str) -> Result<bool, LedgerError> {
        Ok(self
            .store
            .participant_by_handle(project, handle)?
            .backup_of
            .is_some())
    }

    /// Adds a lead to a project: the lowest `lead-N` never any participant's, and at most three
    /// at once. The page's `lead.add` reaches it through the engine, which launches its window.
    pub fn add_lead(
        &mut self,
        project: i64,
        lead: &crate::NewLead,
    ) -> Result<ParticipantView, LedgerError> {
        crate::leads::add_lead(&mut self.store, project, lead)
    }

    /// What a removal of coordinator `who` would hand over: read only, for the page's dialog.
    /// Refused as the removal is (`last-coordinator`, `lead-removed`, `not-a-coordinator`).
    pub fn leaving(&self, project: i64, who: i64) -> Result<crate::Leaving, LedgerError> {
        crate::removal::leaving(&self.store, project, who)
    }

    /// Whether removing coordinator `who` of `project` as `handover` asks would be refused, read
    /// only: the write's own refusals (`last-coordinator`, `lead-removed`, `not-a-coordinator`,
    /// `unknown-inheritor`, `not-its-feature`, and `handover-broken` for a landing or an accept
    /// of its still under way), all but its window's transport, which only the window's close
    /// settles. The engine asks it before it closes the window (step 10c).
    pub fn check_removal(
        &self,
        project: i64,
        who: i64,
        handover: &crate::Handover,
    ) -> Result<(), LedgerError> {
        crate::removal::check(&self.store, project, who, handover)
    }

    /// Removes coordinator `who` of `project` in one write: its questions, its work and its
    /// other mail to the inheritors `handover` names (a line left out takes the default), one
    /// summary to each, then its retirement. Its window is closed and settled by now (the
    /// engine's retirement, step 10c); a refusal anywhere writes nothing.
    pub fn remove_coordinator(
        &mut self,
        project: i64,
        who: i64,
        handover: &crate::Handover,
    ) -> Result<crate::Removed, LedgerError> {
        crate::removal::remove_coordinator(&mut self.store, project, who, handover)
    }

    /// Refuses an id that is no lead of `project` (`no-lead`) or a lead that was removed
    /// (`lead-removed`), in the contracts' words; answers the lead's handle otherwise.
    pub fn require_present_lead(&self, project: i64, lead: i64) -> Result<String, LedgerError> {
        crate::leads::present_lead(&self.store, project, lead).map(|(handle, _, _)| handle)
    }

    /// Switches lead `lead` to another harness, model or effort in one write (the page's
    /// `lead.switch`, through the engine, which closes its window before and opens it after):
    /// its conversation ends and one note of where its work is waits as its first message. A
    /// pick it runs on already writes nothing.
    pub fn switch_lead(
        &mut self,
        project: i64,
        lead: i64,
        to: &crate::LeadSwitch,
    ) -> Result<crate::LeadSwitched, LedgerError> {
        crate::lead_switch::switch_lead(&mut self.store, project, lead, to)
    }

    /// Changes what lead `lead` leads, its own-hands switch, or both, under its open window:
    /// it is told at its next rest, as a role's news is (the page's `lead.change`).
    pub fn change_lead(
        &mut self,
        project: i64,
        lead: i64,
        scope: Option<&str>,
        own_hands: Option<bool>,
    ) -> Result<ParticipantView, LedgerError> {
        crate::leads::change_lead(&mut self.store, project, lead, scope, own_hands)
    }

    /// Add a dedicated backup for a member.
    pub fn add_backup(
        &mut self,
        project: i64,
        member: &str,
        backup: &NewMember,
    ) -> Result<ParticipantView, LedgerError> {
        staff::add_backup(&mut self.store, project, member, backup)
    }

    /// Replace a member's backup; the old one's work is cancelled as it leaves.
    pub fn change_backup(
        &mut self,
        project: i64,
        member: &str,
        backup: &NewMember,
    ) -> Result<ParticipantView, LedgerError> {
        staff::change_backup(&mut self.store, project, member, backup)
    }

    /// Remove a member's backup.
    pub fn remove_backup(
        &mut self,
        project: i64,
        member: &str,
    ) -> Result<ParticipantView, LedgerError> {
        staff::remove_backup(&mut self.store, project, member)
    }

    /// Why a participant is out, as the ledger kept it with its mark: none when it is not out,
    /// or its mark has no kind (a timed mark from before the kind was kept).
    pub fn hold_kind(&self, participant: i64) -> Result<Option<HoldKind>, LedgerError> {
        staff::hold_kind(&self.store, participant)
    }

    /// The closed, validated form of an account refusal, if one was recorded.
    pub fn hold_form(&self, participant: i64) -> Result<Option<HoldForm>, LedgerError> {
        staff::hold_form(&self.store, participant)
    }

    /// Put a staff row on Vacation. `unopened` identifies its sessions the caller
    /// has proved have no window or open in flight, while holding its engine step.
    pub fn send_on_vacation(
        &mut self,
        project: i64,
        member: &str,
        unopened: &[i64],
    ) -> Result<ParticipantView, LedgerError> {
        staff::send_on_vacation(&mut self.store, project, member, unopened)
    }

    /// Return the never-opened tasks of `unopened` sessions of a staff row on Vacation. It
    /// never sets the mark, and does nothing once the row has been brought back.
    pub fn release_unopened(
        &mut self,
        project: i64,
        member: &str,
        unopened: &[i64],
    ) -> Result<ParticipantView, LedgerError> {
        staff::release_unopened(&mut self.store, project, member, unopened)
    }

    /// Bring a staff row back from Vacation without changing its quota hold.
    pub fn bring_back(
        &mut self,
        project: i64,
        member: &str,
    ) -> Result<ParticipantView, LedgerError> {
        staff::return_from_vacation(&mut self.store, project, member)
    }

    /// Mark a member out for a typed reason, kept with its reset.
    pub fn mark_out_with_kind(
        &mut self,
        participant: i64,
        until: &str,
        reason: &str,
        kind: HoldKind,
    ) -> Result<ParticipantView, LedgerError> {
        staff::mark_out_kind(
            &mut self.store,
            participant,
            until,
            reason,
            Some(kind),
            None,
        )
    }

    /// Mark a member out for an account's refusal, with the closed form of the refusal kept
    /// with the hold for the board to say (T-2353).
    pub fn mark_out_with_form(
        &mut self,
        participant: i64,
        until: &str,
        reason: &str,
        form: Option<HoldForm>,
    ) -> Result<ParticipantView, LedgerError> {
        staff::mark_out_kind(
            &mut self.store,
            participant,
            until,
            reason,
            Some(HoldKind::Account),
            form,
        )
    }

    /// A member joins the staff, named by its model, or one that left on the same
    /// harness, model and effort rejoins it in the roles and tier given now.
    pub fn add_member(
        &mut self,
        project_id: i64,
        member: &NewMember,
    ) -> Result<ParticipantView, LedgerError> {
        staff::add_member(&mut self.store, project_id, member)
    }

    /// A member runs on another model, effort or tier from its next window (T-1143); so
    /// do its sessions. Its handle stays.
    pub fn edit_member(
        &mut self,
        project_id: i64,
        handle: &str,
        edit: &MemberEdit,
    ) -> Result<ParticipantView, LedgerError> {
        staff::edit_member(&mut self.store, project_id, handle, edit)
    }

    /// A member's roles change in place; a role it gains must fit it, be offered at its tier
    /// and have its slot free. Its tier stays: only Edit changes one.
    pub fn set_roles<S: AsRef<str>>(
        &mut self,
        project_id: i64,
        handle: &str,
        roles: &[S],
    ) -> Result<ParticipantView, LedgerError> {
        staff::set_roles(&mut self.store, project_id, handle, roles)
    }

    /// [`Ledger::set_roles`] that is refused (`roles-changed`) when the member's roles are no
    /// longer `expected`, the ones the writer read: the check and the write are one transaction.
    pub fn set_roles_if<S: AsRef<str>, E: AsRef<str>>(
        &mut self,
        project_id: i64,
        handle: &str,
        roles: &[S],
        expected: &[E],
    ) -> Result<ParticipantView, LedgerError> {
        staff::set_roles_if(&mut self.store, project_id, handle, roles, Some(expected))
    }

    /// A member leaves the staff, its open tasks cancelled.
    pub fn remove_member(
        &mut self,
        project_id: i64,
        handle: &str,
    ) -> Result<RemovedMember, LedgerError> {
        staff::remove_member(&mut self.store, project_id, handle)
    }

    /// The members of the newest project that has any: the staff a new project starts from.
    pub fn last_staff(&self) -> Result<Vec<StaffMember>, LedgerError> {
        staff::last_staff(&self.store)
    }

    /// Whether a participant's window has a task in hand (queued, working or
    /// waiting, or paused, whose window stays for the resumption): what keeps
    /// a member's window open. A follow-up waiting on the board for what it
    /// needs is not in hand; it keeps the session from being given another
    /// task, which is not the window's question.
    pub fn has_task_in_hand(&self, participant_id: i64) -> Result<bool, LedgerError> {
        staff::has_task_in_hand(&self.store, participant_id)
    }

    /// The active members an open task may go to, with what the daemon ranks them by.
    pub fn candidates(&self, project_id: i64, number: i64) -> Result<Vec<Candidate>, LedgerError> {
        staff::candidates(&self.store, project_id, number)
    }

    /// Candidates for a fresh task of a role and tier, before there is a task.
    pub fn candidates_for(
        &self,
        project_id: i64,
        role: &str,
        tier: Option<&str>,
    ) -> Result<Vec<Candidate>, LedgerError> {
        staff::candidates_for(&self.store, project_id, role, tier)
    }

    /// The active members of one role, in join order.
    pub fn members(&self, project_id: i64, role: &str) -> Result<Vec<MemberView>, LedgerError> {
        staff::members(&self.store, project_id, Some(role))
    }

    /// The human ends a session that holds no work, `by` saying who did.
    pub fn end_session(
        &mut self,
        project_id: i64,
        handle: &str,
        by: &str,
    ) -> Result<ProjectView, LedgerError> {
        staff::end_session(&mut self.store, project_id, handle, by)
    }

    /// A member out of quota takes no work until `until`, an ISO time.
    pub fn mark_out(
        &mut self,
        participant_id: i64,
        until: &str,
        reason: &str,
    ) -> Result<ParticipantView, LedgerError> {
        staff::mark_out(&mut self.store, participant_id, until, reason)
    }

    /// A member out of quota is back before its reset; the tasks held for it go on.
    pub fn mark_back(
        &mut self,
        participant_id: i64,
        because: &str,
    ) -> Result<ParticipantView, LedgerError> {
        staff::mark_back(&mut self.store, participant_id, because)
    }

    /// A person's Try again now (or an edit that lifts the hold): the member is back as in
    /// [`Ledger::mark_back`], and the tries of every task its windows hold start again.
    pub fn mark_back_by_person(
        &mut self,
        participant_id: i64,
        because: &str,
    ) -> Result<ParticipantView, LedgerError> {
        staff::mark_back_by(&mut self.store, participant_id, because, true)
    }
}
