//! Who takes which task, and who is out of quota: each open tiered task goes to
//! the best free member, its requester told once when nobody is free; a
//! window's refusal takes its member out until the reset, its work held with
//! its window; held work goes on there, and work of a member whose agent is
//! gone goes back to the board. The ledger says what may happen to a task; this says
//! which, and to whom. It owns the record's quota part and the tasks whose
//! requesters were told they wait.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use cf_base::refusal::Refusal;
use cf_base::time;
use cf_harness::contract::Observed;
use cf_harness::records::{Level, Quota, Role};
use cf_ledger::{
    BackupCandidate, BoundHoldNote, Candidate, HeldTask, HoldKind, LedgerError, MemberView,
    NewNote, ParticipantView, ProjectView, TaskCard, TaskPlaced, TaskThread, TaskView,
    RESUME_WORDS,
};
use serde_json::Value;

use crate::deliveries::Delivering;
use crate::delivery_text::header_id;
use crate::dispatcher::Dispatcher;
use crate::record::Record;
use crate::seams::EngineError;

/// What the note to the human says of an account refused again as soon as its
/// task went on.
const MAY_NEED_YOU: &str = "may need you";

/// How soon after the words that resumed a task a refusal answers them, and
/// is the same wait going on.
const AGAIN_MS: i64 = 5 * 60_000;

/// How long a quota lasts when its harness names no reset.
const UNKNOWN_RESET_MS: i64 = 60 * 60_000;

/// What a member is marked out until when its account is unavailable (MUS-23): no
/// reset exists, so nothing resets it, and its held tasks are due at no time of their
/// own. Only the human's Try again now, or a count of its allowance that is not used up
/// (Muse's `usage`), or a turn of its account that got through, ends it.
const NEVER: &str = "9999-12-31T23:59:59.998Z";

/// What a member is marked out until when its harness moved its window's model on its own
/// (MUS-24): the same no time, and later than [`NEVER`], so a member held for both is held
/// for the move. Only the human's Try again now for that member ends it: no teammate's turn,
/// no allowance and no other window's answer does, or the engine would paste into a window
/// on a model nobody chose (T-816). It is the ledger's one record of the kind of hold, which
/// holds across a restart of the daemon (its schema takes no column for it).
const MOVED: &str = "9999-12-31T23:59:59.999Z";

/// How long a task whose model was busy waits before it is tried again (T-1112), by how many
/// times in a row its window was refused so: a minute, then two, then four. The harness has
/// already retried for seconds before it gave up (Claude Code and Codex do, with backoffs of
/// their own), so a provider at capacity is past its seconds and into its minutes: these try
/// again within the few minutes such a spell lasts, and three tries take seven minutes.
const BUSY_BACKOFF_MS: [i64; 3] = [60_000, 120_000, 240_000];

/// How long a task whose model was busy at every try waits between tries once they are spent,
/// held with its window because no other member of its tier is free (T-1112).
const BUSY_HOLD_MS: i64 = 5 * 60_000;

/// What the ledger keeps of a member out, and of a task held, while its model is busy.
pub(crate) const BUSY_HOLD: &str = "model busy";

/// Whether `until`, a member's time out, is a hold no time ends: [`NEVER`] or [`MOVED`].
pub(crate) fn never(until: &str) -> bool {
    until.starts_with("9999-")
}

/// Whether `until` is the hold of a member whose model was moved ([`MOVED`]).
pub(crate) fn moved_hold(until: &str) -> bool {
    until == MOVED
}

/// Why a member is held other than for a quota that resets: for no time, its account
/// refused for what only its human cures (MUS-23), or its harness moved its window's model on
/// its own (MUS-24); or for a moment, its model busy (T-1112), tried again after a backoff of
/// the engine's. The words are the reader's.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Unwell<'a> {
    Account(&'a str),
    Moved(&'a str),
    Busy(&'a str),
}

impl<'a> Unwell<'a> {
    /// What a quota held for no time says, where it says one.
    pub(crate) fn of(quota: Option<&'a Quota>) -> Option<Self> {
        match quota {
            Some(Quota::Unavailable { because, .. }) => Some(Unwell::Account(because)),
            Some(Quota::Moved { because, .. }) => Some(Unwell::Moved(because)),
            Some(Quota::Busy { because, .. }) => Some(Unwell::Busy(because)),
            _ => None,
        }
    }

    fn because(self) -> &'a str {
        match self {
            Unwell::Account(because) | Unwell::Moved(because) | Unwell::Busy(because) => because,
        }
    }

    /// The reason the ledger keeps of the member's hold.
    pub(crate) fn hold(self) -> &'static str {
        match self {
            Unwell::Account(_) => "account unavailable",
            Unwell::Moved(_) => "model moved",
            Unwell::Busy(_) => BUSY_HOLD,
        }
    }
}

/// Whether a window's last turn failed on a refusal of its busy model (T-1112): a server
/// error, its model overloaded or at capacity, which waiting cures.
pub(crate) fn busy_turn(observed: &Observed) -> bool {
    observed.failed && observed.quota.as_deref().is_some_and(Quota::busy)
}

/// What holds a member that is out now. Each ends its own way: a quota at its reset, or at
/// the human's word that it was renewed; an account at the human's word that the login works
/// or the credit is bought (T-1357); a busy model after its back-off, which no press shortens;
/// a model that moved at the human's word for that member alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Held {
    Quota,
    Account,
    Moved,
    Busy,
}

/// What a window of a member out says it is doing: out of quota until the reset, or, where
/// the member is held for no time, why: its account (MUS-23) or its model's move (MUS-24).
pub(crate) fn out_words(until: &str, unwell: Option<Unwell<'_>>) -> String {
    match unwell {
        Some(Unwell::Account(because)) => format!("unavailable: {because}"),
        Some(Unwell::Moved(because)) => format!("moved: {because}"),
        Some(Unwell::Busy(because)) => format!("model busy, tried again at {until}: {because}"),
        None if moved_hold(until) => "model moved on its own".to_owned(),
        None if never(until) => "unavailable".to_owned(),
        None => format!("out of quota until {until}"),
    }
}

/// How much later one reset must be than another to be a limit of its own: a
/// harness names a reset to the hour (Claude Code's "resets 3pm"), or none, and
/// one that names none is an hour from each refusal.
const SAME_LIMIT_MS: i64 = 60 * 60_000;

/// The record's quota part.
#[derive(Debug, Default)]
pub(crate) struct QuotaPart {
    /// What the window's harness last said of its quota.
    pub(crate) reported: Option<Arc<Quota>>,
    /// The refusal this window acted on: the same one is history after.
    pub(crate) handled: Option<Arc<Quota>>,
    /// The words that resumed the window's task whose going on its requester
    /// was told of (`tell_it_went_on`): the ledger tells it once anyway.
    pub(crate) told_going_on: Option<i64>,
    /// The time of the window's last answer that was looked at as news of its
    /// account's quota: each answer is news once.
    pub(crate) answered: Option<String>,
    /// The changes of model the human was told of in this window, each way by the two models:
    /// a flip back and forth (`opusplan`) is told once for each way. Cleared as a window opens,
    /// whose harness starts its own baseline (T-841).
    pub(crate) drifts_told: HashSet<String>,
}

/// News that an account has quota again.
pub(crate) enum News<'a> {
    /// A turn of the window `record` got through (`observed`, its look).
    /// `returned` is the reset its member was out until, where that turn brought
    /// it back: none where the member was not out.
    Turn {
        record: &'a Record,
        observed: &'a Observed,
        returned: Option<String>,
    },
    /// The human's Try again now.
    Human,
}

/// What the scheduler keeps across records: the open tasks whose requester
/// heard that they wait for a free member, each with its project; and the
/// windows out of quota whose waiting messages the human heard of, each with
/// the time its participant was marked out.
#[derive(Debug, Default)]
pub(crate) struct SchedulerState {
    /// The open tasks whose requester was told they wait: each with its project and the
    /// note it was told by. A note withdrawn before the requester had it is no telling.
    waiting_noted: RefCell<HashMap<i64, (i64, Option<i64>)>>,
    out_noted: RefCell<HashSet<(i64, String)>>,
    /// The members held for no time whose human was told why, each with the time it was
    /// marked out: apart from `out_noted`, whose mark a member out for a 429 with a message
    /// waiting already has when a billing refusal arrives (T-816).
    unwell_noted: RefCell<HashSet<(i64, String)>>,
    /// The participants a window's turn brought back, or left out for a later
    /// limit, each with the reset it was out until: the same limit again is no
    /// news a teammate's turn can undo. In memory, so a restart may bring a chief
    /// on a weekly limit back once more (one refused turn, one note).
    tried: RefCell<HashMap<i64, String>>,
    /// Guidance for a bound task's current hold, by task and backup: project and note id.
    bound_noted: RefCell<HashMap<(i64, i64), (i64, i64)>>,
    /// The tasks whose window's model was busy (T-1112), each with how many times in a row it
    /// was refused so: the backoff grows with it, and once the tries are spent the task goes
    /// to another free member of its tier. A turn of the task that gets through clears it. In
    /// memory: a restart of the daemon counts again from none, at most three tries more.
    busy: RefCell<HashMap<i64, usize>>,
    /// The members out because their model was busy, each with the time it was marked out
    /// until: their lane and the board say so, not that they are out of quota. In memory, as
    /// the ledger keeps no kind of a member's time out; after a restart they read as out.
    /// The members whose model was busy past [`BUSY_BACKOFF_MS`]'s tries on a task: for them
    /// the busy hold is a failure their backup takes work for. Cleared once the member is no
    /// longer out for a busy model. In memory, as the tries are.
    busy_spent: RefCell<HashSet<i64>>,
}

/// The same refusal: the one a record's reading gave, or one of the same time.
fn same_refusal(handled: Option<&Arc<Quota>>, quota: &Arc<Quota>) -> bool {
    handled.is_some_and(|handled| {
        Arc::ptr_eq(handled, quota)
            || quota.at().is_some_and(|at| handled.at() == Some(at))
            // A member held for no time says its words and time again as a new object at every
            // look (a move of the model, MUS-24): equal, it is the one refusal.
            || (quota.held_for_the_human() && handled == quota)
    })
}

/// What a message is, as the human is told of it: the result of a task, its words.
pub(crate) fn what_it_is(kind: &str, task: Option<i64>) -> String {
    match (kind, task) {
        ("result", Some(number)) => format!("the result of T-{number}"),
        ("task", Some(number)) => format!("the words of T-{number}"),
        (kind, Some(number)) => format!("{} {kind} on T-{number}", article(kind)),
        (kind, None) => format!("{} {kind}", article(kind)),
    }
}

/// The article a kind of message takes: an answer, a note.
fn article(kind: &str) -> &'static str {
    if kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    }
}

/// Whether the reset `until` is a later limit's than the reset `returned`: more
/// than [`SAME_LIMIT_MS`] after it.
fn later_limit(until: &str, returned: &str) -> bool {
    time::parse(until)
        .zip(time::parse(returned))
        .is_some_and(|(until, returned)| until - returned > SAME_LIMIT_MS)
}

/// Whether the resets `one` and `other` are one limit's: within [`SAME_LIMIT_MS`]
/// of each other, as a reset no refusal named is an hour from each refusal.
fn same_limit(one: &str, other: &str) -> bool {
    time::parse(one)
        .zip(time::parse(other))
        .is_some_and(|(one, other)| (one - other).abs() <= SAME_LIMIT_MS)
}

/// When a window's last turn that got through answered, as its record names the
/// time (its text, or the milliseconds a record may date a message in): none for a turn
/// that failed or was refused. An assistant's item with nothing of the model's in it
/// is no answer (`synthetic`, T-530): Claude Code's close of a turn it found cut,
/// written when the next message comes, and a step Pi wrote of a run that failed or was
/// aborted before the model's first token.
fn last_answer(observed: &Observed) -> Option<String> {
    if observed.failed
        || observed
            .quota
            .as_deref()
            .is_some_and(|quota| quota.level() == Level::Exhausted)
    {
        return None;
    }
    observed
        .items()
        .iter()
        .rev()
        .find(|item| item.role == Role::Assistant && !item.synthetic)
        .and_then(|item| match item.at.as_ref()? {
            Value::String(at) => Some(at.clone()),
            Value::Number(ms) => ms.as_i64().map(time::iso),
            _ => None,
        })
}

/// Whether the time `later` names comes after the one `earlier` names; a
/// time that does not read is after nothing.
fn after(later: &str, earlier: &str) -> bool {
    time::parse(later)
        .zip(time::parse(earlier))
        .is_some_and(|(later, earlier)| later > earlier)
}

/// A member or a backup as the pick looks at it: its row, whether it is on Vacation, and the
/// kind of its hold as the ledger keeps it.
struct Seat<'a> {
    member: &'a MemberView,
    vacation_since: Option<&'a str>,
    out_kind: Option<HoldKind>,
}

impl<'a> Seat<'a> {
    fn of(candidate: &'a Candidate) -> Self {
        Self {
            member: &candidate.member,
            vacation_since: candidate.vacation_since.as_deref(),
            out_kind: candidate.out_kind,
        }
    }

    fn of_backup(backup: &'a BackupCandidate) -> Self {
        Self {
            member: &backup.member,
            vacation_since: backup.vacation_since.as_deref(),
            out_kind: backup.out_kind,
        }
    }
}

/// Why a member is not free, the first reason that holds, as the pick reads it; the words the
/// board shows are made from it ([`NotFree::words`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum NotFree {
    NoAdapter {
        handle: String,
        harness: String,
    },
    NeedsEdit {
        handle: String,
        agent: Option<String>,
    },
    Vacation {
        handle: String,
    },
    Out {
        handle: String,
        until: String,
        held: Held,
        kind: Option<HoldKind>,
        /// A busy model whose tries are spent.
        spent: bool,
    },
}

impl NotFree {
    /// Whether the member cannot run a task, which its backup takes work for: out of quota,
    /// refused for its login or billing, on a model that moved, on a model busy past its tries,
    /// or unable to open its harness or in need of an edit. Not Vacation, which is the human's
    /// choice; not a busy model within its tries, nor a hold whose kind the ledger has not kept
    /// (a timed hold from before the kind was kept).
    fn cannot_run(&self) -> bool {
        match self {
            NotFree::NoAdapter { .. } | NotFree::NeedsEdit { .. } => true,
            NotFree::Vacation { .. } => false,
            NotFree::Out {
                held, kind, spent, ..
            } => match held {
                Held::Quota | Held::Account => {
                    matches!(kind, Some(HoldKind::Quota | HoldKind::Account))
                }
                Held::Moved => matches!(kind, Some(HoldKind::Moved)),
                Held::Busy => *spent,
            },
        }
    }

    /// When the member comes back by itself, as the pick orders them: a member that does not
    /// (its login, its moved model, a harness that cannot open, an edit) counts as the latest.
    fn comes_back_at(&self) -> Option<i64> {
        match self {
            NotFree::Out { until, .. } => time::parse(until),
            NotFree::NoAdapter { .. } | NotFree::NeedsEdit { .. } => Some(i64::MAX),
            NotFree::Vacation { .. } => None,
        }
    }

    fn words(&self) -> String {
        match self {
            NotFree::NoAdapter { handle, harness } => format!(
                "@{handle} runs on {harness}, whose windows ConsensFlow cannot open (remove @{handle} from the staff and add a member on another harness)"
            ),
            NotFree::NeedsEdit { handle, agent } => needs_an_edit_because(handle, agent.as_deref()),
            NotFree::Vacation { handle } => format!("@{handle} is on Vacation"),
            NotFree::Out {
                handle,
                until,
                held,
                ..
            } => match held {
                Held::Moved => {
                    format!("@{handle}'s model moved on its own (it waits for the human's word)")
                }
                Held::Account => format!(
                    "@{handle}'s account is unavailable (its billing or login was refused)"
                ),
                Held::Busy => {
                    format!("@{handle}'s model is busy (ConsensFlow tries it again at {until})")
                }
                Held::Quota => format!("@{handle} is out of quota until {until}"),
            },
        }
    }
}

/// Who takes a task.
enum Taker<'a> {
    Member(&'a Candidate),
    /// The backup of a member that cannot run the task.
    Backup {
        backup: &'a BackupCandidate,
        of: &'a Candidate,
    },
}

impl Taker<'_> {
    fn id(&self) -> i64 {
        match self {
            Taker::Member(member) => member.member.id,
            Taker::Backup { backup, .. } => backup.member.id,
        }
    }
}

impl Dispatcher {
    /// The backups the scheduler would pick for a fresh task of each role and tier now.
    /// This uses the same verdict and choice as a real assignment, including other members.
    pub fn backup_ready(
        &self,
        project: &ProjectView,
    ) -> Result<BTreeMap<i64, BTreeMap<String, String>>, EngineError> {
        let mut ready = BTreeMap::<i64, BTreeMap<String, String>>::new();
        for owner in project.participants.iter().filter(|owner| {
            owner.member_id.is_none()
                && owner.backup_of.is_none()
                && project
                    .participants
                    .iter()
                    .any(|backup| backup.backup_of == Some(owner.id))
        }) {
            for role in &owner.roles {
                let tier = if cf_ledger::roles::takes_no_tier(std::slice::from_ref(role)) {
                    None
                } else {
                    owner.tier.as_deref()
                };
                let candidates = self
                    .seams
                    .ledger
                    .borrow()
                    .candidates_for(project.id, role, tier)?;
                let verdicts: Vec<_> = candidates
                    .iter()
                    .map(|candidate| self.not_free(&Seat::of(candidate)))
                    .collect();
                if let Some(Taker::Backup { backup, of, .. }) = self.taker(&candidates, &verdicts) {
                    if of.member.id == owner.id {
                        ready
                            .entry(owner.id)
                            .or_default()
                            .insert(role.clone(), backup.member.handle.clone());
                    }
                }
            }
        }
        Ok(ready)
    }

    /// Each open task goes to the best free member of its tier; the
    /// requester hears once when none is. A task that needs others waits
    /// for them to be accepted, in silence: its card says what it waits for.
    /// Says whether it gave any task out.
    pub(crate) fn assign_open_tasks(&self, project: &ProjectView) -> Result<bool, EngineError> {
        let mut assigned = self.hand_work_to_backups(project)?;
        let open = self.seams.ledger.borrow().open_tasks(project.id)?;
        for task in open {
            // One under a handed feature waits for the copy its brief makes, as for a need.
            if !task.blocked_by.is_empty() || task.awaits_copy.is_some() {
                continue;
            }
            // The placement: the task stays in its slot, falls to the nearest held one
            // outside Critical (its requester is told once whose), or waits where no slot
            // of its role is held but Critical's, which takes only critical work.
            let placed = self
                .seams
                .ledger
                .borrow_mut()
                .retier_open_task(project.id, task.number)?;
            let mut task = task;
            let mut critical_only = None;
            match placed {
                TaskPlaced::Stays => {}
                TaskPlaced::Fell(moved) => {
                    self.tell_retiered(project, &task, &moved.from, &moved.to, &moved.holders)?;
                    task.tier = Some(moved.to);
                }
                TaskPlaced::Waits { critical } if !critical.is_empty() => {
                    critical_only = Some(critical);
                }
                TaskPlaced::Waits { .. } => {}
            }
            if let Some(critical) = critical_only {
                // Given to nobody, even where Critical is held: told once the way on.
                self.tell_wait(project, &task, &critical_only_words(&task, &critical))?;
                continue;
            }
            let candidates = self
                .seams
                .ledger
                .borrow()
                .candidates(project.id, task.number)?;
            let verdicts: Vec<Option<NotFree>> = candidates
                .iter()
                .map(|member| self.not_free(&Seat::of(member)))
                .collect();
            if let Some(taker) = self.taker(&candidates, &verdicts) {
                self.seams
                    .ledger
                    .borrow_mut()
                    .assign_task(project.id, task.number, taker.id())?;
                self.scheduler.waiting_noted.borrow_mut().remove(&task.id);
                self.changed();
                assigned = true;
            } else if self.wait_needs_telling(&task)? {
                let pool = cf_ledger::roles::pool_name(task.pool.as_deref(), task.tier.as_deref());
                let mut why: Vec<String> = Vec::new();
                for (member, verdict) in candidates.iter().zip(&verdicts) {
                    let Some(reason) = verdict else { continue };
                    why.push(reason.words());
                    // A member out for its quota or its login has a backup that did not take
                    // the task: it says why.
                    if let Some(backup) = member.backup.as_ref().filter(|_| reason.cannot_run()) {
                        if let Some(rests) = self.not_free(&Seat::of_backup(backup)) {
                            why.push(format!("its backup {}", rests.words()));
                        }
                    }
                }
                // A wait always says why: nobody holds the role (the last member of it left
                // after the task was given), or, if it ever came to it, that no member is free.
                if why.is_empty() {
                    why.push(match candidates.is_empty() {
                        true => format!(
                            "no {} is on the staff (ask the human for one, in your terminal)",
                            task.pool
                                .as_deref()
                                .map_or("member", cf_ledger::roles::name_of)
                        ),
                        false => "none of them is free".to_owned(),
                    });
                }
                // A member out until its reset may have had its quota renewed by hand, and one
                // whose account was refused may have been logged in again or paid for: the
                // human's Try again now says either (T-1357), and the wait says to press it.
                // A busy model is tried again after its back-off, and a model that moved waits
                // for its own word: neither has a button here.
                let mut renewed = String::new();
                for (held, said) in [
                    (Held::Quota, "the quota was renewed early"),
                    (Held::Account, "the login or the billing was fixed"),
                ] {
                    let out = self.out_for(&candidates, held);
                    if !out.is_empty() {
                        renewed.push_str(&format!(
                            " If {said}, the human presses Try again now on {}.",
                            out.join(" or ")
                        ));
                    }
                }
                // Where a backup or Vacation is in play, the wait says when the first of them
                // may be free again.
                if let Some(first) = self.earliest_reset(&candidates) {
                    renewed.push_str(&format!(" The earliest reset is {first}."));
                }
                let words = format!(
                    "T-{} waits for a free {pool}: {}.{renewed}",
                    task.number,
                    why.join("; ")
                );
                self.tell_wait(project, &task, &words)?;
            }
        }
        Ok(assigned)
    }

    /// The work of a member that cannot run it goes to the member's backup, as soon as the
    /// backup is free (the owner, 2026-11-17: "tasks that the main worker cannot do from various
    /// reasons should go to the backup"; of one in progress, "start over if it has a backup").
    /// A task queued, working, waiting or held for the member's hold, given by tier, is
    /// released as the human's Reassign releases it (its next member is warned to check for
    /// partial changes) and given to the backup, whose window starts it over. A task given by
    /// name, a follow-up (both given by name), the chief's own and a task the human paused stay.
    /// With the backup unable too, the task stays held and goes to whichever of the two is free
    /// first. A member on Vacation rests with its backup. Says whether it moved any task. The sweep
    /// awaits nothing: the old window is not stopped here, so a window the human reopened that
    /// is mid-turn on the task keeps its turn until its session ends (a known limit).
    fn hand_work_to_backups(&self, project: &ProjectView) -> Result<bool, EngineError> {
        let mut moved = false;
        let mut seen = HashSet::new();
        for owner in project.participants.iter().filter(|owner| {
            owner.member_id.is_none()
                && owner.backup_of.is_none()
                && owner.seat().is_member()
                && project
                    .participants
                    .iter()
                    .any(|backup| backup.backup_of == Some(owner.id))
        }) {
            for role in &owner.roles {
                if !seen.insert(owner.id) {
                    continue;
                }
                let tier = if cf_ledger::roles::takes_no_tier(std::slice::from_ref(role)) {
                    None
                } else {
                    owner.tier.as_deref()
                };
                let candidates = self
                    .seams
                    .ledger
                    .borrow()
                    .candidates_for(project.id, role, tier)?;
                let Some(of) = candidates
                    .iter()
                    .find(|candidate| candidate.member.id == owner.id)
                else {
                    continue;
                };
                let Some(why) = self
                    .not_free(&Seat::of(of))
                    .filter(|why| why.cannot_run() && of.vacation_since.is_none())
                else {
                    continue;
                };
                let Some(backup) = of.backup.as_ref() else {
                    continue;
                };
                let backup_free = self.not_free(&Seat::of_backup(backup)).is_none();
                for task in self.work_of_member(project, owner.id)? {
                    if task.pool.is_none() {
                        if task.held_until.is_some()
                            && matches!(
                                &why,
                                NotFree::Out {
                                    held: Held::Quota | Held::Account,
                                    ..
                                }
                            )
                        {
                            let key = (task.id, backup.member.id);
                            let cached = self.scheduler.bound_noted.borrow().get(&key).copied();
                            let cached = match cached {
                                Some((_, id)) => self
                                    .seams
                                    .ledger
                                    .borrow()
                                    .message(id)?
                                    .filter(|message| {
                                        matches!(
                                            message.state.as_str(),
                                            "queued" | "delivering" | "delivered" | "read"
                                        )
                                    })
                                    .map(|message| message.id),
                                None => None,
                            };
                            let noted = match cached {
                                Some(id) => Some(id),
                                None => self.seams.ledger.borrow().bound_backup_notice(
                                    project.id,
                                    task.number,
                                    &backup.member.handle,
                                )?,
                            };
                            let noted = if let Some(id) = noted {
                                id
                            } else {
                                let sent = self.seams.ledger.borrow_mut().note(
                                    project.id,
                                    &NewNote {
                                        from: None,
                                        to: task.requester.clone(),
                                        task: Some(task.number),
                                        body: format!(
                                            "T-{} remains held. {}",
                                            task.number,
                                            cf_ledger::bound_backup_guidance(
                                                task.number,
                                                &backup.member.handle
                                            )
                                        ),
                                    },
                                )?;
                                self.changed();
                                sent.id
                            };
                            self.scheduler
                                .bound_noted
                                .borrow_mut()
                                .insert(key, (project.id, noted));
                        }
                        continue;
                    }
                    if !backup_free
                        || self
                            .seams
                            .ledger
                            .borrow()
                            .check_release(project.id, task.number)
                            .is_err()
                    {
                        continue;
                    }
                    // A busy model is refused per request: a window at work on its own task
                    // runs it, and only a task whose own tries are spent moves.
                    if matches!(
                        &why,
                        NotFree::Out {
                            held: Held::Busy,
                            ..
                        }
                    ) && self
                        .scheduler
                        .busy
                        .borrow()
                        .get(&task.id)
                        .is_none_or(|tries| *tries <= BUSY_BACKOFF_MS.len())
                    {
                        continue;
                    }
                    // The backup must be able to take the task: where it may not, the task
                    // stays in its member's window, held (a tier moved while it held it, or a
                    // Critical backup and work that is not critical's).
                    if self
                        .seams
                        .ledger
                        .borrow()
                        .check_taker(project.id, task.number, backup.member.id)
                        .is_err()
                    {
                        continue;
                    }
                    self.seams.ledger.borrow_mut().hand_task_on(
                        project.id,
                        task.number,
                        &format!("{}; it starts over on its backup", why.words()),
                    )?;
                    self.scheduler.busy.borrow_mut().remove(&task.id);
                    self.seams.ledger.borrow_mut().assign_task(
                        project.id,
                        task.number,
                        backup.member.id,
                    )?;
                    self.changed();
                    moved = true;
                }
            }
        }
        Ok(moved)
    }

    /// The tasks a member holds across its windows that a hold may be keeping: queued, working,
    /// waiting, or held for its hold (a task the human paused is none of them).
    fn work_of_member(
        &self,
        project: &ProjectView,
        member: i64,
    ) -> Result<Vec<TaskCard>, EngineError> {
        let board = self.seams.ledger.borrow().board(project.id)?;
        Ok(board
            .lanes
            .into_iter()
            .filter(|lane| {
                lane.participant.id == member || lane.participant.member_id == Some(member)
            })
            .flat_map(|lane| lane.tasks)
            .filter(|task| match task.state.as_str() {
                "queued" | "working" | "waiting" => true,
                "paused" => task.held_until.is_some(),
                _ => false,
            })
            .collect())
    }

    /// Who takes a task: the best free member; only where none is free, the backup of the member
    /// that cannot run it whose reset is latest, if that backup is free.
    fn taker<'a>(
        &self,
        candidates: &'a [Candidate],
        verdicts: &'a [Option<NotFree>],
    ) -> Option<Taker<'a>> {
        let free: Vec<&Candidate> = candidates
            .iter()
            .zip(verdicts)
            .filter(|(_, verdict)| verdict.is_none())
            .map(|(member, _)| member)
            .collect();
        if let Some(best) = rank(free, candidates).first() {
            return Some(Taker::Member(best));
        }
        candidates
            .iter()
            .zip(verdicts)
            .filter_map(|(of, verdict)| {
                let why = verdict.as_ref().filter(|v| v.cannot_run())?;
                // A member on Vacation rests with its backup, whatever else holds it.
                of.vacation_since.is_none().then_some(())?;
                let backup = of.backup.as_ref()?;
                self.not_free(&Seat::of_backup(backup))
                    .is_none()
                    .then_some(())?;
                Some((why.comes_back_at()?, of, backup))
            })
            .max_by_key(|(reset, of, ..)| (*reset, std::cmp::Reverse(of.member.id)))
            .map(|(_, of, backup)| Taker::Backup { backup, of })
    }

    /// The first time a member or a backup that is in play comes back by its reset, when the
    /// staff has a backup or a member on Vacation: none where it has neither, or none has a reset.
    /// A member on Vacation is resting, and its backup with it.
    fn earliest_reset(&self, candidates: &[Candidate]) -> Option<String> {
        if !candidates
            .iter()
            .any(|member| member.backup.is_some() || member.vacation_since.is_some())
        {
            return None;
        }
        let timed = |until: Option<&str>| {
            until
                .filter(|until| !never(until) && self.out(Some(until)))
                .and_then(|until| time::parse(until).map(|at| (at, until.to_owned())))
        };
        candidates
            .iter()
            .filter(|member| member.vacation_since.is_none())
            .flat_map(|member| {
                let own = self.not_free(&Seat::of(member));
                let backup = member
                    .backup
                    .as_ref()
                    .filter(|backup| backup.vacation_since.is_none())
                    .filter(|_| own.as_ref().is_some_and(NotFree::cannot_run));
                [
                    timed(member.member.out_until.as_deref()),
                    backup.and_then(|backup| timed(backup.member.out_until.as_deref())),
                ]
            })
            .flatten()
            .min_by_key(|(at, _)| *at)
            .map(|(_, until)| until)
    }

    /// Tells a task's requester, once, that the tier it asked went to the nearest
    /// one somebody holds, and whose it is.
    /// Whether the requester of a waiting task is yet to be told it waits: no note was sent
    /// while the daemon ran, or the one sent was withdrawn before the requester had it (the
    /// Resume of a waiting task the person paused withdraws it), which is no telling.
    fn wait_needs_telling(&self, task: &TaskView) -> Result<bool, EngineError> {
        let noted = self.scheduler.waiting_noted.borrow().get(&task.id).copied();
        Ok(match noted {
            None => true,
            Some((_, None)) => false,
            Some((_, Some(note))) => self
                .seams
                .ledger
                .borrow()
                .message(note)?
                .is_some_and(|message| message.state == "cancelled"),
        })
    }

    /// Tells the requester of a waiting task `words`, once: the mark keeps the note it sent.
    fn tell_wait(
        &self,
        project: &ProjectView,
        task: &TaskView,
        words: &str,
    ) -> Result<(), EngineError> {
        if !self.wait_needs_telling(task)? {
            return Ok(());
        }
        let note = self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: task.requester.clone(),
                task: Some(task.number),
                body: words.to_owned(),
            },
        )?;
        self.scheduler
            .waiting_noted
            .borrow_mut()
            .insert(task.id, (project.id, Some(note.id)));
        self.changed();
        Ok(())
    }

    fn tell_retiered(
        &self,
        project: &ProjectView,
        task: &TaskView,
        from: &str,
        to: &str,
        holders: &[String],
    ) -> Result<(), EngineError> {
        let pool = task.pool.as_deref().unwrap_or("member");
        let members: Vec<String> = holders.iter().map(|handle| format!("@{handle}")).collect();
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: task.requester.clone(),
                task: Some(task.number),
                body: format!(
                    "T-{} asked for a {from} {pool}; none is on the staff, so it goes to the {to} tier: {}.",
                    task.number,
                    members.join(", ")
                ),
            },
        )?;
        self.changed();
        Ok(())
    }

    /// Why a member is not free, the first reason that holds for it: on a harness whose windows
    /// open, not needing an edit, not on Vacation, not out (of quota, or held for its account or
    /// its model); none when it is free. A quota nearly spent holds nobody: a member works to the
    /// end of its allowance, on every harness, and waits only when its harness says it is out
    /// (T-1356).
    fn not_free(&self, seat: &Seat<'_>) -> Option<NotFree> {
        let member = seat.member;
        let harness = member.harness.as_deref().unwrap_or("null");
        if self.seams.adapters.adapter(harness).is_none() {
            return Some(NotFree::NoAdapter {
                handle: member.handle.clone(),
                harness: harness.to_owned(),
            });
        }
        if member.needs_edit {
            return Some(NotFree::NeedsEdit {
                handle: member.handle.clone(),
                agent: member.agent.clone(),
            });
        }
        if seat.vacation_since.is_some() {
            return Some(NotFree::Vacation {
                handle: member.handle.clone(),
            });
        }
        if self.out(member.out_until.as_deref()) {
            let until = member.out_until.clone().unwrap_or_default();
            return Some(NotFree::Out {
                handle: member.handle.clone(),
                held: held_of(&until, seat.out_kind),
                kind: seat.out_kind,
                spent: held_of(&until, seat.out_kind) == Held::Busy
                    && self.scheduler.busy_spent.borrow().contains(&member.id),
                until,
            });
        }
        self.scheduler.busy_spent.borrow_mut().remove(&member.id);
        None
    }

    /// The member a session belongs to; a member or the chief is its own.
    pub(crate) fn member_of(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
    ) -> ParticipantView {
        participant
            .member_id
            .and_then(|member| project.participants.iter().find(|p| p.id == member))
            .unwrap_or(participant)
            .clone()
    }

    /// Whether a member is out of quota now.
    pub(crate) fn is_out(&self, member: &ParticipantView) -> bool {
        self.out(member.out_until.as_deref())
    }

    /// What holds `member`, out until `until`: its model's move and its account's refusal
    /// are marked by the time they are out until (`MOVED`, `NEVER`); a busy model by the
    /// kind the ledger kept with the mark (it outlasts a restart, and a later quota refusal
    /// never relabels a longer hold); else a quota.
    pub(crate) fn kind_of_hold(&self, member: i64, until: &str) -> Held {
        let kept = self.seams.ledger.borrow().hold_kind(member).ok().flatten();
        held_of(until, kept)
    }

    /// The handles, as "@zeus", of the `candidates` that are out now for `held`.
    fn out_for(&self, candidates: &[Candidate], held: Held) -> Vec<String> {
        candidates
            .iter()
            .filter(|candidate| {
                candidate.member.out_until.as_deref().is_some_and(|until| {
                    self.out(Some(until)) && held_of(until, candidate.out_kind) == held
                })
            })
            .map(|candidate| format!("@{}", candidate.member.handle))
            .collect()
    }

    fn out(&self, until: Option<&str>) -> bool {
        until
            .and_then(time::parse)
            .is_some_and(|until| until > self.now())
    }

    /// Whether the refusal a window shows is news for it: each window of a
    /// member runs into its quota on its own, the first marking the member
    /// out and every one holding or giving back its own work. A harness
    /// keeps its last record, so a refusal stays in view long after its
    /// reset: one whose reset has passed, one dated before the member was
    /// last marked out or back, and one this window acted on already are
    /// history.
    pub(crate) fn refused_here(&self, record: &Record, owner: &ParticipantView) -> bool {
        let (reported, handled) = {
            let quota = record.quota.borrow();
            (quota.reported.clone(), quota.handled.clone())
        };
        let Some(quota) = reported.filter(|quota| quota.level() == Level::Exhausted) else {
            return false;
        };
        if quota
            .resets_at()
            .and_then(time::parse)
            .is_some_and(|reset| reset <= self.now())
        {
            return false;
        }
        if same_refusal(handled.as_ref(), &quota) || self.older_than_the_window(record, &quota) {
            return false;
        }
        match (
            owner.out_since.as_deref(),
            quota.at().filter(|at| !at.is_empty()),
        ) {
            (Some(since), Some(at)) => after(at, since),
            _ => true,
        }
    }

    /// Whether a window shows a refusal of its own it has not acted on, whose
    /// reset has not passed: in a window of a member already out, one its harness
    /// dated before the daemon marked the member out, which `refused_here` takes
    /// for history (two windows of a member refused in one pass; the review of the
    /// quota wait, T-88).
    pub(crate) fn refused_unhandled(&self, record: &Record) -> bool {
        let (reported, handled) = {
            let quota = record.quota.borrow();
            (quota.reported.clone(), quota.handled.clone())
        };
        let Some(quota) = reported.filter(|quota| quota.level() == Level::Exhausted) else {
            return false;
        };
        let passed = quota
            .resets_at()
            .and_then(time::parse)
            .is_some_and(|reset| reset <= self.now());
        !passed
            && !same_refusal(handled.as_ref(), &quota)
            && !self.older_than_the_window(record, &quota)
    }

    /// Whether `quota` holds a member for no time (an account only its human cures, a model its
    /// harness moved) and is dated before the window of `record` opened: the human's Resume and
    /// Try again now came after it, so it holds nothing. The reading keeps it all the same: it is
    /// how the engine knows the last turn that failed was the refusal's and not the task's
    /// (`cut_short`), which a window reopened on the conversation reads as it was left (T-841).
    fn older_than_the_window(&self, record: &Record, quota: &Quota) -> bool {
        quota.held_for_the_human() && self.before_open(record, quota.at())
    }

    /// Marks the refusal a window shows as acted on, so the window acts on it once.
    pub(crate) fn handled(&self, record: &Record) {
        let mut quota = record.quota.borrow_mut();
        let reported = quota.reported.clone();
        quota.handled = reported;
    }

    /// Whether a window of a member out of quota answered after it was
    /// marked out: its harness got a turn through, so the quota is back
    /// before its reset. Only a record that names its time says so.
    pub(crate) fn answered_since(&self, owner: &ParticipantView, observed: &Observed) -> bool {
        let Some(since) = owner.out_since.as_deref() else {
            return false;
        };
        last_answer(observed).is_some_and(|at| after(&at, since))
    }

    /// Whether a window of a member whose account is unavailable shows the harness's own
    /// count of an allowance, not used up: the refusal that made it unavailable is over, with
    /// no human to say so (Muse's `usage`, MUS-23). A member out for a quota that resets
    /// waits for its reset, whatever a count in an old record says, and one held for its
    /// model's move waits for the human, whatever its account has (T-816).
    pub(crate) fn shows_an_allowance(&self, owner: &ParticipantView, observed: &Observed) -> bool {
        owner
            .out_until
            .as_deref()
            .is_some_and(|until| never(until) && !moved_hold(until))
            && matches!(
                observed.quota.as_deref(),
                Some(Quota::Usage {
                    level: Level::Ok | Level::Low,
                    ..
                })
            )
    }

    /// Whether a window's last turn ended in a refusal its member is past
    /// now: the turn was cut short, and failed nothing.
    pub(crate) fn cut_short(&self, observed: &Observed) -> bool {
        observed.failed
            && observed
                .quota
                .as_deref()
                .is_some_and(|quota| quota.level() == Level::Exhausted)
    }

    /// Whether words were given to a window after the turn its record ends in: the failure
    /// its look still reads is that turn's, and the words begin another, so the task does not
    /// go on in place over them (the Resume's or Try again's paste into a window opened on a
    /// conversation a refusal ended, whose reader clears the failure only once the paste lands
    /// in the record: T-841). Decided on the words and not on the refusal's date: a window
    /// nothing was given after the cut (a Resume that wrote no note, a window kept open) goes
    /// on, and a refusal that comes of it is dated after the open (T-853).
    ///
    /// The task's last paste is found in the record (a message is `delivered` only once the
    /// record shows it), and no turn of the window's own follows it. Words still on their way
    /// leave the task queued, which `go_on` passes over.
    pub(crate) fn words_since_the_cut(
        &self,
        participant: &ParticipantView,
        observed: &Observed,
    ) -> Result<bool, EngineError> {
        let task = self
            .seams
            .ledger
            .borrow()
            .active_task(participant.id, false)?;
        let Some(thread) = task else {
            return Ok(false);
        };
        let items = observed.items();
        Ok(self
            .delivered_at(participant.id, &thread, items)?
            .is_some_and(|pasted| {
                !items[pasted + 1..]
                    .iter()
                    .any(|item| item.role == Role::Assistant)
            }))
    }

    /// What a window's harness says of its quota, as of this look. Only a
    /// refusal acts (`refused_here`); a count that is nearly spent, which Codex
    /// and Muse report ahead of time, holds nothing: the member is given work
    /// until its harness refuses.
    pub(crate) fn record_quota(&self, record: &Record, quota: Option<Arc<Quota>>) {
        record.quota.borrow_mut().reported = quota;
    }

    /// When a refusal happened: the time its record names, or now.
    pub(crate) fn refused_at(&self, quota: Option<&Quota>) -> i64 {
        quota
            .and_then(Quota::at)
            .and_then(time::parse)
            .unwrap_or_else(|| self.now())
    }

    /// When a quota resets: the time its harness names, or an hour from now.
    pub(crate) fn reset_of(&self, quota: Option<&Quota>) -> String {
        if quota.is_some_and(Quota::moved) {
            return MOVED.to_owned();
        }
        if quota.is_some_and(Quota::unavailable) {
            return NEVER.to_owned();
        }
        quota
            .and_then(Quota::resets_at)
            .map_or_else(|| time::iso(self.now() + UNKNOWN_RESET_MS), str::to_owned)
    }

    /// The human is told why a member is held for no time, once for each time it is marked
    /// out, whatever waits for it: its account is unavailable (MUS-23) or its model moved
    /// on its own (MUS-24). Nothing is sent to it until their word, so they hear it and what
    /// to do.
    pub(crate) fn tell_unwell(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        owner: &ParticipantView,
        unwell: Unwell<'_>,
    ) -> Result<(), EngineError> {
        // A busy model is the requester's to hear, once, and nothing for the human to do (T-1112).
        if let Unwell::Busy(_) = unwell {
            return Ok(());
        }
        let mark = (owner.id, owner.out_since.clone().unwrap_or_default());
        if !self.scheduler.unwell_noted.borrow_mut().insert(mark) {
            return Ok(());
        }
        let because = unwell.because();
        let body = match unwell {
            // What it was is said from the closed form alone: no word of the harness's.
            Unwell::Account(_) => format!(
                "@{}'s account is unavailable{}. Nothing is sent to it until you say it works again: press Try again now on @{} once it does.",
                participant.handle,
                cf_harness::records::hold_form(because)
                    .map_or_else(String::new, |form| format!(": {}", form.words())),
                owner.handle
            ),
            Unwell::Moved(_) => format!(
                "@{}: {because}. Nothing is sent to it until you say it may go on: put it back on the model you chose, or accept this one, then press Try again now on @{}.",
                participant.handle, owner.handle
            ),
            Unwell::Busy(_) => unreachable!("a busy model is told above"),
        };
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: "human".to_owned(),
                task: None,
                body,
            },
        )?;
        self.changed();
        Ok(())
    }

    /// The human is told, once, that the model a window answers from changed in its harness's
    /// records with no word of the harness's own for it (Claude Code's drift: an alias
    /// repointed from under it, a restart on another model, a flip of `opusplan`). Nothing
    /// is held: only the harness saying it switched holds a window, and a hold for every
    /// drift would hold every Claude lane on a repoint day (T-816). A drift dated before
    /// the window opened is history.
    pub(crate) fn tell_drift(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        record: &Record,
        observed: &Observed,
    ) -> Result<(), EngineError> {
        let Some(drift) = observed.model_drift() else {
            return Ok(());
        };
        if self.before_open(record, drift.at.as_deref()) {
            return Ok(());
        }
        let way = format!("{}>{}", drift.from, drift.to);
        if !record.quota.borrow_mut().drifts_told.insert(way) {
            return Ok(());
        }
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: "human".to_owned(),
                task: None,
                body: format!(
                    "@{}'s records name another model: {} before, {} now. Nothing is held: its harness gave no word of its own that it switched (an alias repointed, a restart, or a plan mode that flips). If this is not the model you chose, put it back.",
                    participant.handle, drift.from, drift.to
                ),
            },
        )?;
        self.changed();
        Ok(())
    }

    /// Whether `at`, a time a record names, is before the window of `record` opened: what
    /// a harness wrote before is history, as a Resume brings it back in a transcript.
    /// A record that names no time, or a window with no open time, is read as live.
    pub(crate) fn before_open(&self, record: &Record, at: Option<&str>) -> bool {
        let opened = record.window.borrow().opened_at;
        opened
            .zip(at.and_then(time::parse))
            .is_some_and(|(opened, at)| at < opened)
    }

    /// News that an account has quota again brings back the others out on it.
    /// Where every window of `owner`'s harness is logged into the one account
    /// (`Adapter::one_account`), a quota that came back is theirs too: each other
    /// member out on that harness, and the chief, is back. A chief at rest takes
    /// no turn of its own, so a `/login` that brought its members back left it out
    /// until its reset, with everything sent to it queued (the field report of
    /// 2026-10-22, T-254).
    ///
    /// The human's word brings back all of them, in every project (`back_from_quota`):
    /// the quota they renewed by hand is the account's. A window's turn that got through
    /// is news for those marked out before it, read from the ledger as it is now
    /// (one marked out earlier in this pass too), once for each answer. One
    /// account is not one quota: a plan may limit one model by the week, so a
    /// member back from a reset brings back none out until a later one, and the
    /// human hears it stays out; and a turn brings one back once for each limit
    /// it is out until: refused again with the same reset, or one within the hour
    /// of it, its limit is not the teammate's.
    pub(crate) fn back_on_its_account(
        &self,
        project: i64,
        owner: &ParticipantView,
        news: &News<'_>,
    ) -> Result<(), EngineError> {
        let Some(harness) = owner.harness.as_deref() else {
            return Ok(());
        };
        // A window's turn is news for the others only where nobody has to look to know they
        // share the account (`one_account`); the human's word is for the harness's one login on
        // the machine (`one_login`): the quota they renewed is the account's.
        let shared = self
            .seams
            .adapters
            .adapter(harness)
            .is_some_and(|adapter| match news {
                News::Human => adapter.one_login(),
                News::Turn { .. } => adapter.one_account(),
            });
        if !shared {
            return Ok(());
        }
        if let News::Turn {
            record, observed, ..
        } = news
        {
            let Some(at) = last_answer(observed) else {
                return Ok(());
            };
            let mut quota = record.quota.borrow_mut();
            if quota.answered.as_deref() == Some(at.as_str()) {
                return Ok(());
            }
            // One read of the project for each new answer of a one-account
            // window: a turn adds one for each call it makes, bounded by the looks.
            quota.answered = Some(at);
        }
        let because = format!("@{} has quota again on the same account", owner.handle);
        let mut brought = false;
        for other in self.known_project(project)?.participants {
            let marked = other.role != "human" && other.member_id.is_none();
            if !marked
                || other.id == owner.id
                || other.harness.as_deref() != Some(harness)
                || !self.is_out(&other)
            {
                continue;
            }
            let until = other.out_until.clone().unwrap_or_default();
            // A member held for its model's move comes back at the human's word for that
            // member alone (`back_from_quota`): no teammate's turn and no Try again now on
            // another member does, or the engine would paste into a window on a model
            // nobody chose (T-816).
            if moved_hold(&until) {
                continue;
            }
            // The human's word is that the login works again (a quota renewed, a login
            // done again, a credit bought). A model busy for a moment is none of those:
            // its back-off is its own, and a press that shortened it would send its task
            // back into a model still at capacity and spend one of its tries (T-1357).
            if matches!(news, News::Human) && self.kind_of_hold(other.id, &until) == Held::Busy {
                continue;
            }
            let back = match news {
                News::Human => true,
                News::Turn {
                    observed,
                    returned: Some(returned),
                    ..
                } => {
                    // A later reset is a limit of its own; an account unavailable has none (MUS-23),
                    // and a turn that got through says its refusal is over.
                    if later_limit(&until, returned) && !never(&until) {
                        // A later reset is a limit of its own, which no teammate's turn
                        // undoes: the human hears it stays out, once for the limit.
                        if self.tried_anew(other.id, &until) {
                            self.tell_still_out(project, &other, owner, &until)?;
                        }
                        false
                    } else {
                        self.answered_since(&other, observed) && self.tried_anew(other.id, &until)
                    }
                }
                News::Turn {
                    observed,
                    returned: None,
                    ..
                } => self.answered_since(&other, observed) && self.tried_anew(other.id, &until),
            };
            if back {
                // The human's press is a person's action on every task of those it brings back.
                if matches!(news, News::Human) {
                    self.seams
                        .ledger
                        .borrow_mut()
                        .mark_back_by_person(other.id, &because)?;
                } else {
                    self.seams
                        .ledger
                        .borrow_mut()
                        .mark_back(other.id, &because)?;
                }
                brought = true;
            }
        }
        if brought {
            self.changed();
        }
        Ok(())
    }

    /// Whether a window's turn is news for `participant`, out until `until`, and
    /// records it: none where it was tried already for the same limit.
    fn tried_anew(&self, participant: i64, until: &str) -> bool {
        let mut tried = self.scheduler.tried.borrow_mut();
        if tried
            .get(&participant)
            .is_some_and(|last| same_limit(until, last))
        {
            return false;
        }
        tried.insert(participant, until.to_owned());
        true
    }

    /// `other` stays out though `owner` came back on its account: its limit
    /// resets later, a limit of its own (a model's weekly one) or of the account
    /// the human left. The human hears it, as a `/login` in a member's window
    /// brings back that member alone.
    fn tell_still_out(
        &self,
        project: i64,
        other: &ParticipantView,
        owner: &ParticipantView,
        until: &str,
    ) -> Result<(), EngineError> {
        self.seams.ledger.borrow_mut().note(
            project,
            &NewNote {
                from: None,
                to: "human".to_owned(),
                task: None,
                body: format!(
                    "@{0} is still out of quota until {until}, though @{1} is back on the same account: its limit resets later than @{1}'s. If its account has quota again (another account, a bigger plan), press Try again now on @{0}.",
                    other.handle, owner.handle
                ),
            },
        )?;
        self.changed();
        Ok(())
    }

    /// A window out of quota with a message waiting for it, in its queue or carried
    /// by the launch that opened it while out: nothing goes into it
    /// before the reset unless its account has quota again, which ConsensFlow
    /// learns only from a window whose turn gets through or from the human's Try
    /// again now. So the human hears it, once for each time its participant is
    /// marked out, rather than finding what was sent to it queued for days.
    pub(crate) fn tell_what_waits(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        record: &Record,
        owner: &ParticipantView,
    ) -> Result<(), EngineError> {
        // An unavailable account is told once, whatever waits (`tell_unavailable`).
        if owner.out_until.as_deref().is_some_and(never) {
            return Ok(());
        }
        // What a window opened while out carries as its first message waits in it too.
        let carried = record
            .delivery
            .borrow()
            .delivering
            .as_ref()
            .map(|delivering| delivering.message);
        let waiting = match self.next_in_line(record)? {
            Some(next) => Some(next),
            None => carried.map_or(Ok(None), |id| self.seams.ledger.borrow().message(id))?,
        };
        let Some(waiting) = waiting else {
            return Ok(());
        };
        let mark = (participant.id, owner.out_since.clone().unwrap_or_default());
        if !self.scheduler.out_noted.borrow_mut().insert(mark) {
            return Ok(());
        }
        let until = owner.out_until.clone().unwrap_or_default();
        // A busy model is tried again after a back-off no press shortens: nothing for the human
        // to press, and not a quota (T-1357).
        let body = if self.kind_of_hold(owner.id, &until) == Held::Busy {
            format!(
                "@{}'s model is busy, and m-{} ({}) waits for it, as does whatever is sent to it until ConsensFlow tries it again at {until}.",
                participant.handle,
                waiting.id,
                what_it_is(&waiting.kind, waiting.task_number),
            )
        } else {
            format!(
                "@{} is out of quota until {until}, and m-{} ({}) waits for it, as does whatever is sent to it until then. If its account has quota again (another account, a bigger plan), press Try again now on @{}: what waits is typed in once it is back.",
                participant.handle,
                waiting.id,
                what_it_is(&waiting.kind, waiting.task_number),
                owner.handle
            )
        };
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: "human".to_owned(),
                task: None,
                body,
            },
        )?;
        self.changed();
        Ok(())
    }

    /// The work a window of a member out of quota until `until` holds, once
    /// its harness refused it: it waits with its window, which has its work,
    /// and goes on there by itself, whoever else of its tier is free; only the
    /// human or the chief gives it to another (dip-agentos, 2026-10-19). The
    /// chief keeps its own tasks. Its requester is told it waits, where a
    /// refusal at `refused_at` (ms) holds it (none: held with no note), unless
    /// the refusal answered the words that resumed it: that is the same wait
    /// going on, which a reset nobody named, or a limit that does not reset by
    /// itself, would tell again at every hour; the human is told once, then,
    /// that the account may need them (the review of the quota wait, T-88).
    pub(crate) fn hold_work(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        owner: &ParticipantView,
        until: &str,
        refused_at: Option<i64>,
        unwell: Option<Unwell<'_>>,
    ) -> Result<(), EngineError> {
        if participant.seat().coordinates() {
            return Ok(());
        }
        for task in self.active_work(project, participant)? {
            // A previous iteration may have handed this window's other work on too.
            if self
                .seams
                .ledger
                .borrow()
                .task(project.id, task.number)?
                .is_none_or(|current| {
                    current.task.assignee.as_deref() != Some(participant.handle.as_str())
                })
            {
                continue;
            }
            if let Some(Unwell::Busy(because)) = unwell {
                self.hold_busy(project, participant, owner, &task, until, because)?;
                continue;
            }
            let again = match refused_at {
                Some(at) if unwell.is_none() => self.refused_its_resume(participant, &task, at)?,
                _ => false,
            };
            self.seams.ledger.borrow_mut().hold_task(
                project.id,
                task.number,
                until,
                unwell.map_or("out of quota", Unwell::hold),
            )?;
            if task.pool.is_none() {
                self.scheduler
                    .bound_noted
                    .borrow_mut()
                    .retain(|(id, _), _| *id != task.id);
            }
            // Complete an eligible move before announcing a wait. Checking availability alone
            // is not enough: a backup can be ineligible for this task, or the move can fail.
            // The sweep checks both and a task that stays receives the ordinary hold note.
            let mut move_error = None;
            if refused_at.is_some() && task.pool.is_some() {
                move_error = self.hand_work_to_backups(project).err();
                if self
                    .seams
                    .ledger
                    .borrow()
                    .task(project.id, task.number)?
                    .is_none_or(|current| {
                        current.task.assignee.as_deref() != Some(participant.handle.as_str())
                    })
                {
                    if let Some(error) = move_error {
                        return Err(error);
                    }
                    continue;
                }
            }
            if refused_at.is_none() {
                continue;
            }
            let backup = task
                .pool
                .is_none()
                .then(|| {
                    project
                        .participants
                        .iter()
                        .find(|member| member.backup_of == Some(owner.id))
                })
                .flatten();
            if let Some(backup) =
                backup.filter(|_| matches!(unwell, None | Some(Unwell::Account(_))))
            {
                let form = match unwell {
                    Some(Unwell::Account(because)) => cf_harness::records::hold_form(because),
                    _ => None,
                };
                let sent = self.seams.ledger.borrow_mut().note_bound_hold(
                    project.id,
                    &BoundHoldNote {
                        to: &task.requester,
                        number: task.number,
                        handle: &participant.handle,
                        backup: &backup.handle,
                        until: unwell.is_none().then_some(until),
                        form,
                    },
                )?;
                self.scheduler
                    .bound_noted
                    .borrow_mut()
                    .insert((task.id, backup.id), (project.id, sent.id));
                if again {
                    self.tell_the_human_it_may_need_them(project, participant, owner, &task)?;
                }
            } else if let Some(unwell) = unwell {
                // The requester is told it waits for the human's word, whatever the
                // refusal answered: the human is told too, once (`tell_unwell`).
                let mut ledger = self.seams.ledger.borrow_mut();
                match unwell {
                    Unwell::Account(because) => ledger.note_hold_unavailable(
                        project.id,
                        &task.requester,
                        task.number,
                        &participant.handle,
                        cf_harness::records::hold_form(because),
                    )?,
                    Unwell::Moved(because) => ledger.note_hold_moved(
                        project.id,
                        &task.requester,
                        task.number,
                        &participant.handle,
                        because,
                    )?,
                    Unwell::Busy(_) => unreachable!("a busy model's task is held above"),
                };
            } else if again {
                self.tell_the_human_it_may_need_them(project, participant, owner, &task)?;
            } else {
                self.seams.ledger.borrow_mut().note_hold(
                    project.id,
                    &task.requester,
                    task.number,
                    &participant.handle,
                    until,
                )?;
            }
            if let Some(error) = move_error {
                return Err(error);
            }
        }
        Ok(())
    }

    /// A task whose window's model was busy (T-1112): one more try refused. It is held until
    /// `until`, the backoff its tries name ([`Dispatcher::busy_reset`]), and goes on in its
    /// window then, as a task held for its quota does. Once [`BUSY_BACKOFF_MS`]'s tries were
    /// refused too, a task given by tier goes back to the board while another member of its
    /// tier is free: its member is out until the backoff, so the board gives it to that one,
    /// and the release tells its requester where it went. While none is, it is held on, tried
    /// every [`BUSY_HOLD_MS`]. Its requester is told once that it waits and why, in plain
    /// words, at the first refusal that holds it, and of no try after: a note withdrawn
    /// before it was given is told again.
    fn hold_busy(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        owner: &ParticipantView,
        task: &TaskCard,
        until: &str,
        because: &str,
    ) -> Result<(), EngineError> {
        let tries = {
            let mut busy = self.scheduler.busy.borrow_mut();
            let tries = busy.entry(task.id).or_insert(0);
            *tries += 1;
            *tries
        };
        // A task given by name is the ledger's to keep with its member: it releases only a
        // task given by tier (`check_release`, in `another_is_free`).
        let spent = tries > BUSY_BACKOFF_MS.len();
        if spent {
            // Its backup takes the work from here (`hand_work_to_backups`), before any member.
            self.scheduler.busy_spent.borrow_mut().insert(owner.id);
        }
        if spent
            && !self.backup_is_free(project, owner, task)?
            && self.another_is_free(project, owner, task)?
        {
            self.scheduler.busy.borrow_mut().remove(&task.id);
            self.seams.ledger.borrow_mut().release_task(
                project.id,
                task.number,
                &format!("its model was busy at {tries} tries in a row: {because}"),
            )?;
            return Ok(());
        }
        self.seams
            .ledger
            .borrow_mut()
            .hold_task(project.id, task.number, until, BUSY_HOLD)?;
        if let Some((note, over)) = self.told_busy(project, task)? {
            // One note for the wait, whatever its tries: a try is a move, which ended what the
            // task's line said of it, and the hold says it again (RS-25).
            if over {
                self.seams
                    .ledger
                    .borrow_mut()
                    .show_again(project.id, note)?;
            }
        } else {
            self.seams.ledger.borrow_mut().note_hold_busy(
                project.id,
                &task.requester,
                task.number,
                &participant.handle,
                because,
                task.pool.is_some(),
            )?;
        }
        Ok(())
    }

    /// Whether `owner` has a backup that is free to take `task` now, and the ledger would let
    /// the task go.
    fn backup_is_free(
        &self,
        project: &ProjectView,
        owner: &ParticipantView,
        task: &TaskCard,
    ) -> Result<bool, EngineError> {
        if task.pool.is_none()
            || self
                .seams
                .ledger
                .borrow()
                .check_release(project.id, task.number)
                .is_err()
        {
            return Ok(false);
        }
        let candidates = self
            .seams
            .ledger
            .borrow()
            .candidates(project.id, task.number)?;
        Ok(candidates.iter().any(|member| {
            member.member.id == owner.id
                && member.vacation_since.is_none()
                && member
                    .backup
                    .as_ref()
                    .is_some_and(|backup| self.not_free(&Seat::of_backup(backup)).is_none())
        }))
    }

    /// Whether a member of `task`'s tier other than `owner` is free to take it now, and the
    /// ledger would let it go back to the board.
    fn another_is_free(
        &self,
        project: &ProjectView,
        owner: &ParticipantView,
        task: &TaskCard,
    ) -> Result<bool, EngineError> {
        if self
            .seams
            .ledger
            .borrow()
            .check_release(project.id, task.number)
            .is_err()
        {
            return Ok(false);
        }
        let candidates = self
            .seams
            .ledger
            .borrow()
            .candidates(project.id, task.number)?;
        Ok(candidates.iter().any(|member| {
            member.member.id != owner.id && self.not_free(&Seat::of(member)).is_none()
        }))
    }

    /// The note that `task`'s window's model is busy, where its requester was given it, or is
    /// to be given it, and whether it was shown on the task's line, not typed (RS-25), and a
    /// move of the task ended what the line said. A note withdrawn before it was given told
    /// nobody.
    fn told_busy(
        &self,
        project: &ProjectView,
        task: &TaskCard,
    ) -> Result<Option<(i64, bool)>, EngineError> {
        let Some(requester) = project
            .participants
            .iter()
            .find(|participant| participant.handle == task.requester)
        else {
            return Ok(None);
        };
        Ok(self
            .seams
            .ledger
            .borrow()
            .inbox(requester.id, i64::MAX)?
            .iter()
            .find(|message| {
                message.kind == "note"
                    && message.task_number == Some(task.number)
                    && message.state != "cancelled"
                    && cf_ledger::is_busy_note(task.number, &message.body)
            })
            .map(|message| {
                let over = message.receipt.get(cf_ledger::SHOWN).is_some()
                    && message.receipt.get("over").is_some();
                (message.id, over)
            }))
    }

    /// When a window whose model was busy is tried again (T-1112): after the backoff the most
    /// tries of its tasks name, [`BUSY_HOLD_MS`] once they are spent; its member is out until
    /// then, and takes no other work.
    pub(crate) fn busy_reset(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
    ) -> Result<String, EngineError> {
        let busy = self.scheduler.busy.borrow();
        let tries = self
            .active_work(project, participant)?
            .iter()
            .filter_map(|task| busy.get(&task.id).copied())
            .max()
            .unwrap_or(0);
        let wait = BUSY_BACKOFF_MS.get(tries).copied().unwrap_or(BUSY_HOLD_MS);
        Ok(time::iso(self.now() + wait))
    }

    /// Until when `member`, as the ledger has it now, is out because its model is busy for a
    /// moment (T-1112): none when it is not out, or is out for anything else. The page says it
    /// of the member's lanes, for a busy hold looks like any timed hold by its time alone and
    /// no press ends it (T-1357).
    pub fn model_busy_until(&self, member: &ParticipantView) -> Option<String> {
        let until = member
            .out_until
            .as_deref()
            .filter(|_| self.is_out(member))?;
        (self.kind_of_hold(member.id, until) == Held::Busy).then(|| until.to_owned())
    }

    /// A task whose window's model was busy got a turn through: its tries begin again.
    fn busy_over(&self, task: i64) {
        self.scheduler.busy.borrow_mut().remove(&task);
    }

    /// Whether a refusal at `refused_at` (ms) answered the daemon's own words
    /// that resumed `task`: they are the last the window was given about it, and
    /// went in within `AGAIN_MS` of it. A task that worked for hours in the turn
    /// they began, and then runs out, waits anew (T-96).
    fn refused_its_resume(
        &self,
        participant: &ParticipantView,
        task: &TaskCard,
        refused_at: i64,
    ) -> Result<bool, EngineError> {
        let last = self
            .seams
            .ledger
            .borrow()
            .last_pasted(participant.id, task.id)?;
        Ok(last.is_some_and(|message| {
            message.sender.is_none()
                && message.body == format!("Resumed: {RESUME_WORDS}")
                && message
                    .delivered_at
                    .as_deref()
                    .and_then(time::parse)
                    .is_some_and(|delivered| refused_at - delivered <= AGAIN_MS)
        }))
    }

    /// A task the daemon resumed whose window got a turn through in it: the
    /// words that resumed it are the last the window was given about it, and
    /// its harness answered after them, with no failure and no refusal. Its
    /// requester, told it waits, is told once that it goes on: not when the
    /// words go in, which a limit that is still spent refuses at once (T-96).
    pub(crate) fn tell_it_went_on(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        record: &Record,
        observed: &Observed,
    ) -> Result<(), EngineError> {
        // A refusal the window has not acted on yet is no turn through; one it
        // acted on before the words went in is the record's last word no more.
        if participant.seat().coordinates() || observed.failed || self.refused_unhandled(record) {
            return Ok(());
        }
        let task = self
            .seams
            .ledger
            .borrow()
            .active_task(participant.id, false)?;
        let Some(thread) = task else {
            return Ok(());
        };
        let task = &thread.task;
        let latest = self
            .seams
            .ledger
            .borrow()
            .last_pasted(participant.id, task.id)?;
        let Some(latest) = latest.filter(|message| {
            message.sender.is_none()
                && message
                    .body
                    .starts_with(&format!("Resumed: {RESUME_WORDS}"))
        }) else {
            return Ok(());
        };
        if record.quota.borrow().told_going_on == Some(latest.id) {
            return Ok(());
        }
        let items = observed.items();
        let Some(pasted) = self.delivered_at(participant.id, &thread, items)? else {
            return Ok(());
        };
        // Through, with no refusal since: its answer is complete, as a turn of the
        // window's own must be (`went_on_by_itself`), or it has worked past the
        // time in which a refusal is still the same wait (`AGAIN_MS`). A fragment a
        // second in is neither: a refusal a minute later would then be the same
        // wait, and the requester would have heard a false "goes on" (T-165).
        let Some(last) = items[pasted + 1..]
            .iter()
            .rev()
            .find(|item| item.role == Role::Assistant)
        else {
            return Ok(());
        };
        let working = latest
            .delivered_at
            .as_deref()
            .and_then(time::parse)
            .is_some_and(|delivered| self.now() - delivered > AGAIN_MS);
        if !last.complete && !working {
            return Ok(());
        }
        self.busy_over(task.id);
        self.seams
            .ledger
            .borrow_mut()
            .tell_it_goes_on(project.id, task.number)?;
        record.quota.borrow_mut().told_going_on = Some(latest.id);
        self.changed();
        Ok(())
    }

    /// The human is told, once for a task, that the account of the member its
    /// window is refused on again as soon as it goes on may need them.
    fn tell_the_human_it_may_need_them(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        owner: &ParticipantView,
        task: &TaskCard,
    ) -> Result<(), EngineError> {
        let Some(human) = project.participants.iter().find(|p| p.role == "human") else {
            return Ok(());
        };
        let told = self
            .seams
            .ledger
            .borrow()
            .inbox(human.id, i64::MAX)?
            .iter()
            .any(|message| {
                message.kind == "note"
                    && message.task_number == Some(task.number)
                    && message.body.contains(MAY_NEED_YOU)
            });
        if told {
            return Ok(());
        }
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: human.handle.clone(),
                task: Some(task.number),
                body: format!(
                    "T-{} was refused for quota again as soon as it went on: @{}'s account {MAY_NEED_YOU} (a plan that includes its model, a balance, or another account). It waits, and ConsensFlow tries it again at each reset; press Try again now on @{} once its account has quota.",
                    task.number, participant.handle, owner.handle
                ),
            },
        )?;
        Ok(())
    }

    /// A member window whose last turn its quota cut short, the member past
    /// it now: its task goes on in the window, as a held task does at its
    /// time, and is not taken for failed. A queued task is on its way to the
    /// window already: its delivery starts the next turn.
    pub(crate) fn go_on(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
    ) -> Result<(), EngineError> {
        let now = time::iso(self.now());
        for task in self.active_work(project, participant)? {
            // A queued task is on its way to the window already, and so is one that reads
            // working or waiting while the words that resumed it wait (`resumed_at_work`):
            // held and resumed here, its window would be told to go on twice (T-1153's F3).
            if task.state == "queued" || self.resume_words_wait(project.id, task.number)? {
                continue;
            }
            self.seams.ledger.borrow_mut().hold_task(
                project.id,
                task.number,
                &now,
                "out of quota",
            )?;
        }
        Ok(())
    }

    /// A held task whose time has come goes on in its own window, unless its
    /// member is still out. One the ledger refuses to resume is its own
    /// trouble (`stay_paused`): the others, and the rest of the pass, go on.
    pub(crate) fn resume_held(&self) -> Result<(), EngineError> {
        let due = self
            .seams
            .ledger
            .borrow()
            .held_tasks_due(&time::iso(self.now()))?;
        for held in due {
            let project = self.seams.ledger.borrow().project(held.project_id)?;
            let Some(project) = project.filter(|project| project.state == "open") else {
                continue;
            };
            let owner = held
                .assignee_id
                .and_then(|id| project.participants.iter().find(|p| p.id == id))
                .map(|assignee| self.member_of(&project, assignee));
            if owner.is_some_and(|owner| self.is_out(&owner)) {
                continue;
            }
            let resumed = self.seams.ledger.borrow_mut().resume_held_task(
                held.project_id,
                held.number,
                RESUME_WORDS,
            );
            match resumed {
                Ok(_) => {}
                // A refusal is this task's; the ledger failing is the pass's.
                Err(LedgerError::Refused(refusal)) => self.stay_paused(&held, &refusal)?,
                Err(failed) => return Err(failed.into()),
            }
            self.changed();
        }
        Ok(())
    }

    /// A held task the ledger would not resume (its session was deleted while
    /// it was held, and a task given to a session is its own: only a
    /// follow-up brings the session back, and that is not the daemon's to
    /// do): it stays paused with its words, its hold cleared so it is not due
    /// again, and its requester is told once that it waits for a decision.
    fn stay_paused(&self, held: &HeldTask, refusal: &Refusal) -> Result<(), EngineError> {
        let thread = self
            .seams
            .ledger
            .borrow()
            .task(held.project_id, held.number)?;
        let Some(TaskThread { task, .. }) = thread else {
            return Ok(());
        };
        self.seams.ledger.borrow_mut().clear_hold(
            held.project_id,
            held.number,
            &refusal.message,
        )?;
        // A member given the task by name has no session to name: the refusal says it.
        let why = match task.session {
            Some(session) if refusal.code == "session-ended" => {
                format!("@{session}, the session it was given to, was deleted")
            }
            _ => format!(
                "it could not go on when its hold ended ({})",
                refusal.message
            ),
        };
        self.seams.ledger.borrow_mut().note(
            held.project_id,
            &NewNote {
                from: None,
                to: task.requester,
                task: Some(held.number),
                body: format!(
                    "T-{} stays paused: {why}. It waits for your decision: cancel it, or give the work again.",
                    held.number
                ),
            },
        )?;
        Ok(())
    }

    /// A held task's window that went on with it by itself, in a turn of its own
    /// that got through: Claude Code continues once its limit resets, or the
    /// human typed into it (T-95). That turn begins with a user's words that are
    /// no paste of ConsensFlow's, after the latest words the window was given
    /// about the task, and an answer follows them; a failed turn, or one refused
    /// again, is none. The task goes on with no words, or with the daemon's bare
    /// words that resume it withdrawn (`go_on_in_window`, which tells its
    /// requester it goes on), and the turn is its turn: turn-end's `collect`
    /// takes its final answer, what the window wrote after the last user's words.
    pub(crate) fn went_on_by_itself(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        observed: &Observed,
    ) -> Result<(), EngineError> {
        let refused = observed
            .quota
            .as_deref()
            .is_some_and(|quota| quota.level() == Level::Exhausted);
        if participant.seat().coordinates() || observed.failed || refused {
            return Ok(());
        }
        let Some(thread) = self.seams.ledger.borrow().task_in_hand(participant.id)? else {
            return Ok(());
        };
        let task = &thread.task;
        let held = task.state == "paused" && task.held_until.is_some();
        if !held && task.state != "queued" {
            return Ok(());
        }
        // Where the latest words the window was given about the task went in, as
        // turn-end finds them for the task's result (`delivered_at`).
        let items = observed.items();
        let Some(pasted) = self.delivered_at(participant.id, &thread, items)? else {
            return Ok(());
        };
        let after = &items[pasted + 1..];
        // Another paste of ConsensFlow's since; a compaction's summary that quotes a
        // header is none (T-532's P3-1).
        if after.iter().any(|item| {
            item.role == Role::User && !item.compaction && header_id(&item.text).is_some()
        }) {
            return Ok(());
        }
        // A compaction's summary, written in the user's place, is no turn of its own,
        // as it is none of the answer's (`answers_to_the_task`).
        let Some(own) = after
            .iter()
            .rposition(|item| item.role == Role::User && !item.compaction)
        else {
            return Ok(());
        };
        let answered = after[own + 1..]
            .iter()
            .any(|item| item.role == Role::Assistant && item.complete);
        if !answered {
            return Ok(());
        }
        match self
            .seams
            .ledger
            .borrow_mut()
            .go_on_in_window(project.id, task.number)
        {
            Ok(_) => {}
            // Words that carry more, or are on their way already, go in.
            Err(LedgerError::Refused(_)) => return Ok(()),
            Err(failed) => return Err(failed.into()),
        }
        self.changed();
        Ok(())
    }

    /// A member that runs nothing now: its tiered work goes back to the board for another
    /// member with `because`, and what was on its way to it (`delivering`) fails, so its
    /// requester hears why.
    pub(crate) fn release_its_work(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        because: &str,
        delivering: Option<Delivering>,
    ) -> Result<(), EngineError> {
        let tiered: Vec<TaskCard> = self
            .active_work(project, participant)?
            .into_iter()
            .filter(|task| task.pool.is_some())
            .collect();
        for task in &tiered {
            self.seams
                .ledger
                .borrow_mut()
                .release_task(project.id, task.number, because)?;
        }
        match delivering {
            Some(delivering) => self.settle_failure(delivering, because, false)?,
            None if !tiered.is_empty() => self.changed(),
            None => {}
        }
        Ok(())
    }

    /// The work a participant holds and has not finished: queued, working or waiting.
    pub(crate) fn active_work(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
    ) -> Result<Vec<TaskCard>, EngineError> {
        let board = self.seams.ledger.borrow().board(project.id)?;
        Ok(board
            .lanes
            .into_iter()
            .find(|lane| lane.participant.id == participant.id)
            .map(|lane| lane.tasks)
            .unwrap_or_default()
            .into_iter()
            .filter(|task| matches!(task.state.as_str(), "queued" | "working" | "waiting"))
            .collect())
    }

    /// A deleted project's open tasks wait for nobody now: what their
    /// requesters heard is forgotten.
    pub(crate) fn forget_project(&self, project: i64) {
        self.scheduler
            .waiting_noted
            .borrow_mut()
            .retain(|_, (noted, _)| *noted != project);
        self.scheduler
            .bound_noted
            .borrow_mut()
            .retain(|_, (noted, _)| *noted != project);
    }
}

/// What a task given to nobody says of its wait where no slot of its role is held but the
/// critical one, which takes only critical work: and the way on.
fn critical_only_words(task: &TaskView, critical: &[String]) -> String {
    let pool = task.pool.as_deref();
    let role = cf_ledger::roles::name_of(pool.unwrap_or("member"));
    let who: Vec<String> = critical.iter().map(|handle| format!("@{handle}")).collect();
    let holds = if who.len() == 1 { "holds" } else { "hold" };
    format!(
        "T-{n} waits for {a}: no {role} slot is held but the critical one, which takes only critical work. To go on: if it is critical work, cf task edit T-{n} --tier critical --purpose <purpose> ({who} {holds} it); else ask the human for {art} {role}, in your terminal.",
        n = task.number,
        a = cf_ledger::roles::a_pool(pool, task.tier.as_deref()),
        who = who.join(", "),
        art = pool
            .and_then(cf_ledger::roles::find)
            .map_or("a", |role| role.article),
    )
}

/// Who of the free members takes a task: one it was taken from goes last;
/// then the harness whose members of this role and tier have taken the
/// fewest tasks, so a tier's work is shared across harnesses; then the
/// member with the fewest; then the earliest joined.
fn rank<'a>(mut free: Vec<&'a Candidate>, candidates: &[Candidate]) -> Vec<&'a Candidate> {
    let mut load: HashMap<Option<&str>, i64> = HashMap::new();
    for member in candidates {
        *load.entry(member.member.harness.as_deref()).or_default() += member.member.taken;
    }
    free.sort_by_key(|member| {
        (
            member.had_it,
            load.get(&member.member.harness.as_deref())
                .copied()
                .unwrap_or_default(),
            member.member.taken,
            member.member.id,
        )
    });
    free
}

/// Why a member that needs an edit (T-1202), `handle`, runs nothing: the update could not
/// tell what its agent (`agent`) ran on, and it runs on no default.
pub(crate) fn needs_an_edit_because(handle: &str, agent: Option<&str>) -> String {
    format!(
        "@{handle} needs an edit: the update could not tell what it ran on ({} is in no catalog and no agents file); edit it under Project settings, or remove it",
        agent.unwrap_or("its agent")
    )
}

/// Why a hold is what it is: a moved model or a refused account by the time it is marked until
/// (`MOVED`, `NEVER`); a busy model by the kind the ledger kept with the mark; else a quota.
pub(crate) fn held_of(until: &str, kept: Option<cf_ledger::HoldKind>) -> Held {
    if moved_hold(until) {
        Held::Moved
    } else if never(until) {
        Held::Account
    } else if kept == Some(cf_ledger::HoldKind::Busy) {
        Held::Busy
    } else {
        Held::Quota
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_waits_is_told_by_its_kind_and_task_with_the_article_it_takes() {
        assert_eq!(what_it_is("result", Some(47)), "the result of T-47");
        assert_eq!(what_it_is("task", Some(3)), "the words of T-3");
        assert_eq!(what_it_is("answer", Some(3)), "an answer on T-3");
        assert_eq!(what_it_is("question", Some(3)), "a question on T-3");
        assert_eq!(what_it_is("note", None), "a note");
    }

    #[test]
    fn an_unavailable_refusal_a_look_read_again_is_the_same_refusal_whatever_its_time() {
        // A window's look gives the refusal as a new object each time where the harness's
        // reading names one it did not keep (a move of the model, MUS-24): equal words and time
        // are one refusal, and a record that names no time is one too, or it would be acted on
        // at every look.
        let refusal = |at: Option<&str>, because: &str| {
            Arc::new(Quota::Unavailable {
                at: at.map(str::to_owned),
                because: because.to_owned(),
            })
        };
        let handled = refusal(None, "moved");
        assert!(same_refusal(Some(&handled), &refusal(None, "moved")));
        assert!(!same_refusal(Some(&handled), &refusal(None, "moved again")));
        let dated = refusal(Some("2026-10-27T05:00:00.000Z"), "moved");
        assert!(same_refusal(
            Some(&dated),
            &refusal(Some("2026-10-27T05:00:00.000Z"), "moved")
        ));
        assert!(!same_refusal(
            Some(&dated),
            &refusal(Some("2026-10-27T06:00:00.000Z"), "moved")
        ));
    }
}
