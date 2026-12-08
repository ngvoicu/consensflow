//! What goes into a window and what comes back out: into a window, ready,
//! `beginDelivery`, the hand-over; its arrival is watched for by `arrival`, and
//! what it came to is settled here: tried again or failed. What was on its way
//! when the daemon or the window went is `in_flight`'s; what a worker's answer
//! comes to, out of a window, is `turn_end`'s. It owns the record's delivery
//! part; the window's part it only reads.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use cf_base::js;
use cf_harness::contract::{
    Admission, Held, HostError, Observed, Over, Pane, PaneHost, Readiness, Window, Work,
    SETTLING_WORDS_MS,
};
use cf_harness::records::{Reading, Role};
use cf_harness::PasteLicence;
use cf_ledger::model::MAX_BODY;
use cf_ledger::{
    is_told, reopen_or_accept, resumed_in_vain, waiting_for_the_reopen, GivenUp, HandOver,
    MessageView, NewNote, Owed, ParticipantView, ProjectView, TaskView,
};
use cf_proto::panes::{HumanInput, PasteReport};
use cf_proto::trace::WindowEvent;
use serde_json::{json, Value};

use crate::at_work::OnWork;
use crate::delivery_text::{is_paste_of, marker_of};
use crate::dispatcher::{is_lead, Dispatcher};
use crate::pacing::{Frontier, Pace};
use crate::record::Record;
use crate::role_change::Prelude;
use crate::runtime::returning;
#[cfg(test)]
mod tests;
use crate::seams::EngineError;
use crate::shown::{after_words, words_key, Evidence, Paste, Shown};

/// What ends the words of a failed message sent back to whoever sent them where they
/// fill a note's whole room.
const CUT_SHORT: &str = "\n… (cut short: a note holds no more)";

/// How a paste went, and what the look that licensed it saw: kept in memory with its delivery, for the
/// one look at the window made when the record is late (`arrival`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pasted {
    /// What the pane host said of the paste: none from a host older than the report.
    pub(crate) report: Option<PasteReport>,
    /// What the screen showed of the box at the look that licensed the paste.
    pub(crate) seen: Option<String>,
}

/// The one message on its way into a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Delivering {
    /// It, whose paste proves it arrived (`is_paste_of`).
    pub(crate) message: i64,
    /// When it was handed over, on the engine's clock.
    pub(crate) since: i64,
    /// Since when the window has been at rest without the record showing it:
    /// from the hand-over, but for the turns the window was in since. None
    /// while it is in one, or its harness holds it (`arrival`).
    pub(crate) rested_since: Option<i64>,
    /// Since when its harness has not held it in a turn: the hand-over, where the
    /// harness did not hold it then, else the first look that found it held no longer
    /// after the last that did. None while the harness holds it (`arrival`).
    pub(crate) free_since: Option<i64>,
    /// A look found the window in a turn since the hand-over, or its harness holding
    /// it (`arrival`): the rest counted is since then.
    pub(crate) turned: bool,
    /// It is a launch's first message.
    pub(crate) launch: bool,
    /// It is the chief's first message, a handoff most often, or what a launch put
    /// ahead of it (the replacement of the role): never given up for being slow.
    pub(crate) chief: bool,
    /// The harness's own queue took it, as it said at the hand-over or after
    /// (`Window::took`).
    pub(crate) queued: bool,
    /// Enter was pressed once more for it.
    pub(crate) entered_again: bool,
    /// Its window sends once ([`cf_harness::contract::Window::sent_once`]) and its record never
    /// showed it in the arrival window: whoever can act was told, once (`arrival`).
    pub(crate) receipt_told: bool,
    /// How its paste went, where the pane host said (`arrival`).
    pub(crate) pasted: Option<Pasted>,
    /// The rows its paste was begun with, which an Enter pressed once more for it
    /// sends with it (`arrival`). None for a launch's first message that went in
    /// as its window opened, which is never pressed for.
    pub(crate) carried: Vec<i64>,
    /// The conversation it was pasted into (its harness's session), where it was
    /// pasted into an open window's: one the human switched the window away from
    /// before its record showed it says what came of it (`arrival`).
    pub(crate) session: Option<String>,
    /// A launch's first message not handed over yet, and the text it goes in as:
    /// its window is delivered it once it is past any question of trusting its
    /// folder and has drawn ([`FirstMessage::Delivered`], [`Dispatcher::hand_first`]).
    /// None once handed, and for every other message.
    pub(crate) owed: Option<String>,
    /// A launch's first message that was handed over once its window was up, by
    /// the window's own deliver: pressed Enter for once more as any paste is
    /// (`arrival`), where one its window read as it opened never is.
    pub(crate) late: bool,
    /// What the looks found of the window's work while it waits (`at_work`).
    pub(crate) work: OnWork,
    /// A launch's first message not handed over yet: why its window was last not ready
    /// for it, as the trace said, which a launch given up for that says.
    pub(crate) not_ready: Option<String>,
}

/// The reads of a window that came to nothing while a message was on its way
/// (`arrival`'s `unknown`), as its log line counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unread {
    pub(crate) message: i64,
    /// When the first came to nothing.
    pub(crate) first: i64,
    pub(crate) reads: u32,
    /// When the log last said so.
    pub(crate) told: Option<i64>,
}

/// How the reason of a `delivery.retried` begins where the pane host refused the hand-over
/// before anything was written, for a look no longer true of the window (its box changed, output
/// pending, the person typed since): nothing went in, no attempt is spent, and the next look
/// pastes it. Whoever reads the events tells this from a paste taken for lost by these words.
pub const CHANGED_AS_HANDED_OVER: &str = "the window changed as the message was handed over";

/// Why the message at the head of a window's queue does not go in now: the one place
/// that says it, for the trace, the board and the human's note of a message held long
/// (T-842's P2; T-839's bound and note are built on it, T-883).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldBack {
    /// The message held.
    pub message: i64,
    /// Why, in words a person reads: the gate's, the window's readiness's, or the box's.
    pub reason: String,
    /// Since when this message has been held, on the engine's clock, whatever its
    /// reasons since.
    pub since_ms: i64,
    /// Whether what holds it is what the person typed in its window ([`Held::for_typing`]).
    pub unsent: bool,
    /// Whether it is that the box reads empty and nothing shows where their keys went
    /// ([`Held::Unproven`]): the note says then what to press; otherwise what the box shows.
    pub unproven: bool,
    /// Whether the trace has been told this reason: a chief's window read at work holds
    /// its head quietly until the human is told (`held_not_at_rest`).
    pub traced: bool,
}

/// Whether the board says what to press for `held`: a wait for the person's keys with nothing
/// to show where they went, or a wait for a still screen that has lasted
/// [`SETTLING_WORDS_MS`] (N4). Keeps when a wait for a still screen began.
fn unproven_words(part: &mut DeliveryPart, held: Option<&Held>, now: i64) -> bool {
    if held != Some(&Held::Settling) {
        part.settling_since = None;
        return held == Some(&Held::Unproven);
    }
    let since = *part.settling_since.get_or_insert(now);
    now - since >= SETTLING_WORDS_MS
}

/// The record's delivery part.
#[derive(Debug, Default)]
pub(crate) struct DeliveryPart {
    pub(crate) delivering: Option<Delivering>,
    /// The physical window and message whose transport is reporting now.
    brief_report: Option<(Pane, i64, bool)>,
    /// The reads that came to nothing for the message on its way, or the last.
    pub(crate) unread: Option<Unread>,
    /// A message waits for what the human typed and has not sent.
    pub(crate) unsent: bool,
    /// That wait is for [`Held::Unproven`], or for [`Held::Settling`] and has lasted
    /// [`SETTLING_WORDS_MS`]: the board says to press Ctrl+U.
    pub(crate) unproven: bool,
    /// Since when the wait has been for [`Held::Settling`], with no other hold between.
    pub(crate) settling_since: Option<i64>,
    /// The host's count of the person's keys at the first look that saw our stop's put-back in
    /// the box (N11).
    pub(crate) put_back_typed: Option<u64>,
    /// A message waits for what only the human can do in the window, in the window's words
    /// ([`Held::ForHuman`]): the board says them as the window's wait, and the window is
    /// asked again at every look.
    pub(crate) for_human: Option<String>,
    /// For the message on its way, pasted into a conversation the window left: how many
    /// items that conversation's record held while it read a turn at work, and since when
    /// it has held as many (`arrival`'s `watch_left`).
    pub(crate) left_at_work: Option<(i64, usize, i64)>,
    /// Why the message at the head of the window's queue does not go in now, told to
    /// the trace once a reason (`held_once`): what `Dispatcher::held_back` reads.
    pub(crate) held: Option<HeldBack>,
    /// What the pane host said of the human's input into the window at this look, where
    /// it read a snapshot of the pane (the gate's, or the window's readiness's): what the
    /// trace of a hold says of it (`hold`).
    pub(crate) input: Option<HumanInput>,
    /// Why the window has no rest that a message could go in on, where a look said:
    /// its record could not be read, or its harness says it is at work (`pacing`).
    pub(crate) unrest: Option<String>,
    /// Since when the window's record has read its turn over while its harness said it
    /// is at work, on the engine's clock: a settle of it asks the harness again
    /// (`Dispatcher::recheck_if_due`).
    pub(crate) at_work_since: Option<i64>,
    /// The message whose delivery began last, and when, as the ledger writes a time:
    /// what an item since then is held to (`take_unproven`), with no scan of the events.
    /// A start has none, and asks the ledger's `delivery_begun_at`.
    pub(crate) begun_at: Option<(i64, String)>,
    /// The message whose sender and the human were told it waits on the window's work
    /// (`at_work`): once a message, however many times it is pasted.
    pub(crate) told_work: Option<i64>,
    /// The record of the window as it stood when the words that resumed its task were
    /// first seen waiting, for the look that finds the window acting after them
    /// (`resumed_at_work`).
    pub(crate) resumed: Option<crate::resumed_at_work::ResumeWatch>,
    /// Resume words observed waiting on an earlier look.
    pub(crate) resume_wait_seen: Option<i64>,
    /// The words whose task was sent back to queued because the window rested without them
    /// going in, and when, on the engine's clock: it is not shown working for them again
    /// for a while (`resumed_at_work`).
    pub(crate) sent_back: Option<(i64, i64)>,
    /// What goes into the window before anything else of its queue, in this
    /// order and while it waits and may go: a launch that is to say a role
    /// first puts the replacement here, and the message it displaced after it
    /// ([`Dispatcher::next_in_line`]), and owes it until it is told
    /// ([`Dispatcher::owed`]). Each launch says it anew, and none that opened a
    /// window leaves it as it was.
    pub(crate) prelude: Option<Prelude>,
    /// The note that gives the role to a session no hook greeted, the window switched to
    /// it (`Dispatcher::greet_switched`): it goes first while it waits
    /// ([`Dispatcher::next_in_line`]), and is no launch's prelude: nothing of a launch's
    /// watch is on it (the time a launch has, the close of a window it never gets into).
    pub(crate) greeting: Option<i64>,
    /// The failed turn whose note is settled: the message the window had last
    /// been given, and to whom the failure was told or found told
    /// ([`Dispatcher::untold_failure`]). The ledger says the same after a restart.
    pub(crate) failure_settled: Option<(i64, String)>,
    /// What the failure last told of the window said ([`Why::key`]), while no
    /// turn of it has ended with an answer since: the same is not told again, once
    /// an outage however many turns it fails (the chief's decision of 2026-10-22,
    /// T-245). Known limit, kept on purpose (the chief, T-274): this is the
    /// record's alone, so after a restart the same outage may be told once more.
    pub(crate) failure_told: Option<String>,
    /// How many lines of the window's record were lost (torn, and passed
    /// over) as its last look read it: for a harness whose reading cannot say
    /// where its turn began ([`lost_in_turn`](crate::turn_end::lost_in_turn)).
    pub(crate) lost: usize,
    /// The message last handed over to the window, and how many lines its
    /// record had lost before it: one lost since is lost from that turn.
    pub(crate) lost_before: Option<(i64, usize)>,
    /// A paste whose Enter was withheld (`arrival`), which the window's input box
    /// may hold: the next paste into that window empties it first, with the key that goes with
    /// the paste ([`cf_harness::PasteLicence`]), unless the window's record
    /// shows the human sent it. A window opened since has a box of its own, which
    /// holds nothing of it.
    pub(crate) uncleared: Option<Uncleared>,
    /// A paste that got no Enter whose message the ledger could not give back to its queue (a
    /// transient failure of its file): its id and the reason, given back at the window's next
    /// look ([`Dispatcher::refund_unentered`]). The pane's mark is kept meanwhile.
    pub(crate) unrefunded: Option<(i64, String)>,
    /// The messages given to the window after its task's turn, as its last readable look read
    /// them ([`cf_harness::records::Lines::sent_after_task`]): a send among them that is new since
    /// a paste got no Enter lifts that paste's mark.
    pub(crate) sent_after_task: Vec<cf_harness::records::SentAfterTask>,
    /// The look the attempt's licence is made from: the one the delivery took as it began, and
    /// the fresh one the pacing took just before the paste ([`crate::box_keys`]).
    pub(crate) looked: Option<cf_harness::Look>,
    /// The rest the window's looks have read since it began (`pacing`): none while a
    /// look reads it otherwise.
    pub(crate) rest: Option<crate::pacing::Rest>,
    /// How many looks of the step the window has had: a rest is read over looks that
    /// follow each other, so one a step left unread (it returned before) ends it.
    pub(crate) looks: u64,
    /// What the look that let the message at the head of its queue go read, for the
    /// fresh look before its paste and for its `delivery.begun` (`pacing`).
    pub(crate) paced: Option<crate::pacing::Paced>,
    /// What the looks read of the window while the message on its way, or the last,
    /// was on its way (`arrival`), for its retry or failure to say.
    pub(crate) watched: Option<crate::arrival::Watched>,
    /// The message at the head of a chief's queue while its window is not at rest, and
    /// how many items its record held at the first such look: what it has written since
    /// (`held_not_at_rest`).
    pub(crate) head_items: Option<(i64, usize)>,
}

/// The report is accepted only while this exact window's delivery is in flight.
struct AwaitingBriefReport {
    record: Rc<Record>,
    pane: Pane,
    message: i64,
}

impl AwaitingBriefReport {
    fn new(record: &Rc<Record>, pane: &Pane, message: i64) -> Self {
        record.delivery.borrow_mut().brief_report = Some((pane.clone(), message, false));
        Self {
            record: Rc::clone(record),
            pane: pane.clone(),
            message,
        }
    }
}

impl Drop for AwaitingBriefReport {
    fn drop(&mut self) {
        let mut delivery = self.record.delivery.borrow_mut();
        if delivery
            .brief_report
            .as_ref()
            .is_some_and(|(pane, message, _)| *pane == self.pane && *message == self.message)
        {
            delivery.brief_report = None;
        }
    }
}

/// A paste whose Enter was withheld, left in its window's input box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Uncleared {
    pub(crate) pane: Pane,
    /// The message it was the paste of.
    pub(crate) message: i64,
    /// The rows it was begun with.
    pub(crate) carried: Vec<i64>,
    /// When its Enter was withheld, on the ledger's clock ([`cf_ledger::Ledger::now`]):
    /// only what the window's record was given from then on can be its paste, sent
    /// by the human.
    pub(crate) since: String,
    /// Since when, on the engine's clock, the window has not been quiet for the key
    /// that empties its box: none while it was, at the last ask.
    pub(crate) unquiet_since: Option<i64>,
    /// When a look last found it not quiet: a gap longer than the arrival window
    /// since (a hold for what the human typed, a closed project, another message
    /// first, a turn) starts the count again (Calliope's review of 2026-10-21,
    /// round 13).
    pub(crate) unquiet_last: Option<i64>,
    /// The paste got no Enter at all, the window having drawn nothing of it
    /// ([`Admission::Unentered`]): its box may come to hold it, and has no key that empties it.
    /// None for a paste whose Enter was withheld by the arrival.
    pub(crate) unentered: Option<UnenteredMark>,
}

/// A paste into a pane that got no Enter, the window having drawn nothing of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnenteredMark {
    /// The look the paste was licensed by: a paste goes into the pane again only on a look whose
    /// `at` is this one (the screen as it was, no key of the person's since).
    pub(crate) at: cf_harness::At,
    /// How many pastes in a row into the pane got no Enter, this one the last.
    pub(crate) tries: u8,
    /// Where ConsensFlow's copy of the window's conversations stood as the paste went in
    /// ([`cf_ledger::Ledger::transcript_boundary`]): only an item given to the window that the
    /// copy did not hold then lifts the mark, never one it had then and wrote again since.
    pub(crate) after: cf_ledger::TranscriptBoundary,
    /// The words of the messages given to the window after its task's turn that its last look read
    /// as the paste went in ([`DeliveryPart::sent_after_task`]): one read since is sent after it,
    /// which no copy of the conversation shows (agy's reader leaves it out), only where its words
    /// are read more often than they were then. A record written again with its old steps
    /// renumbered sends nothing (T-2657 finding 4).
    pub(crate) sent_before: Vec<std::sync::Arc<str>>,
    /// When the host said so, on the engine's clock that does not step ([`Time::monotonic_ms`]):
    /// the next paste waits the settle from then, so that a window only slow to read the last is
    /// not pasted again before it draws it.
    ///
    /// [`Time::monotonic_ms`]: cf_harness::seams::Time::monotonic_ms
    pub(crate) answered: i64,
}

/// The messages given to the window after its task's turn that were sent since a paste got no
/// Enter, `before` the words of those its look read then: each by its id and its words, where its
/// words are read more often now than then. Ids are no proof: a record written again may renumber
/// its old steps (T-2657 finding 4).
fn sent_since(
    now: &[cf_harness::records::SentAfterTask],
    before: &[std::sync::Arc<str>],
) -> Vec<(String, String)> {
    let mut then: HashMap<&str, usize> = HashMap::new();
    for text in before {
        *then.entry(text).or_default() += 1;
    }
    now.iter()
        .filter(|sent| match then.get_mut(&*sent.text) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        })
        .map(|sent| (sent.id.to_string(), sent.text.to_string()))
        .collect()
}

/// How many pastes in a row into one pane may get no Enter: after the last the pane is held for
/// the person, for every message to it. A window that draws nothing takes nothing, and more pastes
/// only fill its terminal.
pub(crate) const UNENTERED_PASTES: u8 = 3;

/// Why a paste that got no Enter goes back to its queue: the try it was of the pane's
/// [`UNENTERED_PASTES`].
fn unentered_words(tries: u8) -> String {
    format!(
        "its paste got no Enter: the window drew nothing of it (paste {tries} of {UNENTERED_PASTES})"
    )
}

/// What the Enter pressed once more for a paste does, as the ledger says now
/// ([`Dispatcher::enter_admitted`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Enter {
    /// It goes: the paste is admitted as it was at its hand-over.
    Go,
    /// No key goes, and the paste went back to its queue: what it held was
    /// withdrawn since, or its project closed. It stays in the input box.
    Withheld,
    /// No key goes: the window has the paste, and it is taken for arrived.
    Arrived,
}

/// The pane host as a window is handed it for a delivery: the host's own requests,
/// and the engine's word whether the window may be handed the text now
/// ([`PaneHost::admits`]). Every adapter asks it at the moment of its hand-over,
/// after every wait of its own (Claude's keys that clear its input box, the pane's
/// claim Pi's rename waits for, the connection a send over loopback waits for): a
/// Close that comes during any of them hands the
/// window nothing (both reviews of 2026-10-16, rounds 4 and 5). Of a message
/// begun, the ledger answers, in the write that marks it handed if it goes
/// ([`cf_ledger::Ledger::admit`]): it goes while its project is open and nothing
/// of its paste was withdrawn since it was begun (a continuation whose task moved
/// on, round 7), and from then on a reader of a closed project reads its text. An
/// Enter that sends what waits in an input box, a paste handed already, is asked
/// for as its hand-over was, and a row of it its window has since says it arrived
/// ([`Admitting::again`]).
pub(crate) struct Admitting<'a> {
    dispatcher: &'a Dispatcher,
    /// The message it hands over, begun.
    message: i64,
    /// The rows its paste carries.
    carried: Vec<i64>,
    /// What it hands over is a paste handed over already, which an Enter sends.
    again: bool,
    /// A row of the paste its window has since, which says the window took it.
    received: Cell<Option<i64>>,
    /// It said no, or could not tell: what was to go in did not.
    refused: Cell<bool>,
    /// It said no because what was to go in was withdrawn since it was begun.
    withdrawn: Cell<bool>,
    /// The tell's pause changed before this paste was handed over.
    pause_changed: Cell<bool>,
    /// Why it could not tell, where the ledger could not be read.
    failed: RefCell<Option<EngineError>>,
    /// The transport reported a delivery but its holding could not be recorded.
    report_failed: RefCell<Option<EngineError>>,
}

impl<'a> Admitting<'a> {
    /// The host for the hand-over of `message`, begun with the rows `carried`.
    pub(crate) fn handing(dispatcher: &'a Dispatcher, message: i64, carried: Vec<i64>) -> Self {
        Self {
            dispatcher,
            message,
            carried,
            again: false,
            received: Cell::new(None),
            refused: Cell::new(false),
            withdrawn: Cell::new(false),
            pause_changed: Cell::new(false),
            failed: RefCell::new(None),
            report_failed: RefCell::new(None),
        }
    }

    /// The host for a paste handed over already, which an Enter sends: a row of it
    /// its window has since is no row withdrawn.
    pub(crate) fn again(mut self) -> Self {
        self.again = true;
        self
    }

    /// Whether it turned a hand-over away: then nothing of it went in, and why it
    /// could not tell, if the ledger failed it.
    pub(crate) fn turned_away(&self) -> Option<Option<EngineError>> {
        self.refused.get().then(|| self.failed.borrow_mut().take())
    }

    /// Why what was to go in went back to its queue, where it turned it away.
    pub(crate) fn because(&self) -> &'static str {
        if self.withdrawn.get() {
            "what its paste held was withdrawn before it was handed over"
        } else if self.pause_changed.get() {
            "the tell's pause changed before its answer was handed over"
        } else {
            "its project was closed before it was handed over"
        }
    }

    /// Whether the window may be handed the text now, as the ledger says.
    fn may(&self) -> Result<bool, EngineError> {
        let (message, carried) = (self.message, &self.carried);
        if self.again {
            let received = self
                .dispatcher
                .seams
                .ledger
                .borrow()
                .received_of(message, carried)?;
            if received.is_some() {
                self.received.set(received);
                return Ok(false);
            }
        }
        let handed = if self.again {
            self.dispatcher
                .seams
                .ledger
                .borrow_mut()
                .admit_again(message, carried)?
        } else {
            self.dispatcher
                .seams
                .ledger
                .borrow_mut()
                .admit(message, carried)?
        };
        self.withdrawn.set(handed == HandOver::Withdrawn);
        self.pause_changed.set(handed == HandOver::PauseChanged);
        Ok(handed == HandOver::Admitted)
    }
}

impl PaneHost for Admitting<'_> {
    fn request<'b>(&'b self, op: &'b str, body: Value) -> Work<'b, Result<Value, HostError>> {
        let mut brief = false;
        if op == "pane.write_paste" && !self.again {
            let message = self.dispatcher.seams.ledger.borrow().message(self.message);
            match message {
                Ok(Some(message)) if message.kind == "task" => {
                    let started = self
                        .dispatcher
                        .seams
                        .ledger
                        .borrow_mut()
                        .question_brief_handed_over(self.message);
                    if let Err(error) = started {
                        let cause = EngineError::from(error);
                        let message = cause.to_string();
                        *self.failed.borrow_mut() = Some(cause);
                        self.refused.set(true);
                        return Box::pin(async move {
                            Err(HostError {
                                error: None,
                                message,
                            })
                        });
                    }
                    brief = true;
                }
                Ok(_) => {}
                Err(error) => {
                    let cause = EngineError::from(error);
                    let message = cause.to_string();
                    *self.failed.borrow_mut() = Some(cause);
                    self.refused.set(true);
                    return Box::pin(async move {
                        Err(HostError {
                            error: None,
                            message,
                        })
                    });
                }
            }
        }
        let sent = self.dispatcher.seams.host.request(op, body);
        Box::pin(async move {
            let answer = sent.await;
            if brief {
                let mut ledger = self.dispatcher.seams.ledger.borrow_mut();
                let settled = match &answer {
                    Ok(reply) if reply.get("ok") == Some(&Value::Bool(true)) => {
                        Some(ledger.question_brief_confirmed(self.message))
                    }
                    Ok(reply)
                        if reply.get("admitted") == Some(&Value::Bool(false))
                            || reply.get("bytesWritten").and_then(Value::as_u64) == Some(0) =>
                    {
                        Some(ledger.question_brief_refused(self.message))
                    }
                    // The write may have arrived; its former questions end.
                    _ => Some(ledger.question_brief_uncertain(self.message)),
                };
                if let Some(Err(error)) = settled {
                    let cause = EngineError::from(error);
                    let message = cause.to_string();
                    *self.failed.borrow_mut() = Some(cause);
                    self.refused.set(true);
                    return Err(HostError {
                        error: None,
                        message,
                    });
                }
            }
            answer
        })
    }

    fn admits(&self) -> bool {
        match self.may() {
            Ok(true) => return true,
            Ok(false) => {}
            Err(cause) => *self.failed.borrow_mut() = Some(cause),
        }
        self.refused.set(true);
        false
    }

    fn hand_over_to_broker(&self) -> bool {
        if !self.admits() {
            return false;
        }
        if let Err(error) = self
            .dispatcher
            .seams
            .ledger
            .borrow_mut()
            .question_brief_handed_over(self.message)
        {
            *self.failed.borrow_mut() = Some(EngineError::from(error));
            self.refused.set(true);
            return false;
        }
        true
    }

    fn broker_send_failed(&self) {
        if let Err(error) = self
            .dispatcher
            .seams
            .ledger
            .borrow_mut()
            .question_brief_refused(self.message)
        {
            *self.failed.borrow_mut() = Some(EngineError::from(error));
            self.refused.set(true);
        }
    }

    fn send_admission_unknown(&self) {
        if let Err(error) = self
            .dispatcher
            .seams
            .ledger
            .borrow_mut()
            .question_brief_uncertain(self.message)
        {
            *self.report_failed.borrow_mut() = Some(EngineError::from(error));
        }
    }

    fn delivery_reported(&self, pane: &Pane) {
        if let Err(cause) = self.dispatcher.brief_written(pane, self.message) {
            *self.report_failed.borrow_mut() = Some(cause);
        }
    }
}

impl Dispatcher {
    /// The transport reported a brief to this physical pane. Ignore a late
    /// report from an old pane or one naming another participant's message.
    pub fn brief_written(&self, pane: &Pane, message: i64) -> Result<(), EngineError> {
        let Some(record) = self.record_of_pane(pane) else {
            return Ok(());
        };
        if !record.delivery.borrow().brief_report.as_ref().is_some_and(
            |(pending_pane, pending_message, reported)| {
                pending_pane == pane && *pending_message == message && !reported
            },
        ) {
            return Ok(());
        }
        let valid = self
            .seams
            .ledger
            .borrow()
            .message(message)?
            .is_some_and(|message| message.kind == "task" && message.recipient_id == record.id);
        if valid {
            self.seams
                .ledger
                .borrow_mut()
                .question_brief_reported(message)?;
            if let Some((_, _, reported)) = record.delivery.borrow_mut().brief_report.as_mut() {
                *reported = true;
            }
            self.changed();
        }
        Ok(())
    }
    /// Whether `message`, handed over into a window that holds the task `owner`'s work,
    /// begins a turn: in a member's window that holds a task, only one its result is taken
    /// from, as the ledger's `last_pasted` finds it (the task's message, an answer, or words
    /// told to its assignee); in any other window, every message. Only such a hand-over
    /// moves the count a turn's lost lines are counted from ([`DeliveryPart::lost_before`]):
    /// a note that goes into a member's window during its task's turn leaves it (Calliope's
    /// P3 (d), T-624).
    fn begins_a_turn(
        &self,
        owner: Option<i64>,
        message: &MessageView,
    ) -> Result<bool, EngineError> {
        let Some(owner) = owner else {
            return Ok(true);
        };
        let Some(number) = message.task_number.filter(|&number| number == owner) else {
            return Ok(false);
        };
        if matches!(message.kind.as_str(), "task" | "answer") {
            return Ok(true);
        }
        let task = self
            .seams
            .ledger
            .borrow()
            .task(message.project_id, number)?;
        let assignee = task.and_then(|thread| thread.task.assignee);
        Ok(is_told(message, assignee.as_deref()))
    }

    /// Whether `project` is open now, as a delivery asks after each wait: a
    /// closed project's window is handed nothing.
    pub(crate) fn in_open_project(&self, project: i64) -> Result<bool, EngineError> {
        Ok(self
            .project_now(project)?
            .is_some_and(|project| project.state == "open"))
    }

    /// Hands `message` to a window that is idle. A participant forgotten
    /// while its delivery waits (it left, or its project was deleted) is
    /// handed nothing, and what its harness did with the message settles
    /// nothing: its window goes with the record. A window closed while it
    /// got ready is handed nothing, and the message waits for the next.
    pub(crate) async fn deliver(
        self: &Rc<Self>,
        record: &Rc<Record>,
        message: MessageView,
    ) -> Result<(), EngineError> {
        // A handed feature's brief waits for its copy.
        if let Some(participant) = &self.participant_of(record)? {
            if !self.ready_for_feature(participant, &message).await? {
                return Ok(());
            }
        }
        let (Some(window), Some(pane)) = self.window_of(record) else {
            return Ok(());
        };
        if self.lift_unentered(record, &pane)? {
            return Ok(());
        }
        let ready = self.readiness_on_a_look(record, &window, &pane).await?;
        if let Some(input) = window.human_input() {
            record.delivery.borrow_mut().input = Some(input);
        }
        if self.forgotten(record) {
            return Ok(());
        }
        // A project closed while the window got ready gives it nothing: the message
        // waits, queued, for the Resume (both reviews of 2026-10-16, round 3).
        if !self.in_open_project(message.project_id)? {
            return Ok(());
        }
        // Withdrawn, or overtaken, while the window got ready (its task cancelled
        // or paused meanwhile, words held for the human's approval, a door
        // claiming it): what is next of this queue is asked again, and nothing is
        // handed over unless it is this message. Nothing fails.
        let next = self.next_in_line(record)?;
        if next.is_none_or(|next| next.id != message.id) {
            return Ok(());
        }
        // Nor does another task's message go into a window that has a task's work
        // (`ownership`): the step closes it first.
        let participant = self.participant_of(record)?;
        if let Some(participant) = &participant {
            if self.barred(participant, record, &message).is_some() {
                return Ok(());
            }
        }
        let held = match ready {
            Readiness::Ready => {
                self.came_up(record);
                None
            }
            Readiness::Held(held) => Some(held),
            // A window that never will be ready is a launch that did not come up.
            Readiness::Unfit(why) => return self.give_up_unfit(record, &message, &why).await,
        };
        // Held for what the human typed and has not sent: the board says so.
        {
            let now = self.now();
            let mut part = record.delivery.borrow_mut();
            part.unsent = held.as_ref().is_some_and(Held::for_typing);
            part.unproven = unproven_words(&mut part, held.as_ref(), now);
            part.for_human = match &held {
                Some(Held::ForHuman(words)) => Some(words.clone()),
                _ => None,
            };
        }
        if let Some(held) = held {
            // Said once a reason, so a wait is in the trace, not a mystery.
            let reason = format!("the window is not ready for a paste: {}", held.sentence());
            return self.hold(record, message.id, &reason, Some(&held)).await;
        }
        // A paste whose Enter was withheld waits in the input box, where this one
        // would go in beside it, to be sent with it (both reviews of 2026-10-20,
        // round 10).
        let stale = record
            .delivery
            .borrow()
            .uncleared
            .clone()
            .filter(|stale| stale.pane == pane && stale.unentered.is_none());
        if let Some(stale) = &stale {
            // The human may have sent it from there: the window's record shows it
            // given since its Enter was withheld, and it arrived. Nothing of it is
            // pasted again, and nothing is pressed into a box emptied so (Calliope's
            // review of 2026-10-21, round 11). It is confirmed in one write, and the
            // mark goes only once the ledger has it: a write that failed leaves it,
            // for the next pass to ask again (the same, round 12).
            // An item the paste begins, as only a paste proves it arrived
            // (`is_paste_of`): a header quoted in other words proves nothing. A launch's
            // first message was pasted behind the brief its fresh window was given first,
            // and the item the human's Enter made begins with that (T-812).
            let found = self.seams.ledger.borrow().message(stale.message)?;
            let first = match &found {
                Some(found) => self.brief_given_first(found)?,
                None => None,
            };
            let copied = self
                .seams
                .ledger
                .borrow()
                .copied_items_since(record.id, Some(&marker_of(stale.message)), &stale.since)?
                .into_iter()
                .find(|(_, text)| is_paste_of(text, stale.message, first.as_deref()))
                .map(|(item, _)| item);
            if let Some(item) = copied {
                let receipt = json!({ "item": item });
                let tells = match &found {
                    Some(found) => self.tells_a_role(found)?,
                    None => None,
                };
                self.seams.ledger.borrow_mut().confirm_sent_by_hand(
                    stale.message,
                    &stale.carried,
                    &receipt,
                    tells == Some(true),
                )?;
                record.delivery.borrow_mut().uncleared = None;
                self.changed();
                return Ok(());
            }
            // The key that empties it goes, with the paste, only into a window whose screen held
            // still for a while and holds nothing the human typed, on the look it was read
            // ready by: a second Control-C in a row ends Claude Code (the same review, round 11).
            let attempt = record.delivery.borrow().looked.clone();
            let quiet = attempt.as_ref().is_some_and(|look| {
                !look.unsent()
                    && look
                        .screen_quiet_ms()
                        .is_some_and(|quiet| quiet >= cf_harness::SCREEN_QUIET_FOR_ENTER_MS)
            });
            if self.forgotten(record)
                || !self.in_open_project(message.project_id)?
                || self
                    .next_in_line(record)?
                    .is_none_or(|next| next.id != message.id)
            {
                return Ok(());
            }
            let now = self.now();
            let unquiet_since = {
                let mut part = record.delivery.borrow_mut();
                let Some(stale) = part.uncleared.as_mut().filter(|stale| stale.pane == pane) else {
                    return Ok(());
                };
                if quiet {
                    stale.unquiet_since = None;
                    stale.unquiet_last = None;
                    None
                } else {
                    let arrival_ms = self.seams.limits.arrival_ms;
                    if stale
                        .unquiet_last
                        .is_some_and(|last| now - last > arrival_ms)
                    {
                        stale.unquiet_since = None;
                    }
                    stale.unquiet_last = Some(now);
                    Some(*stale.unquiet_since.get_or_insert(now))
                }
            };
            if let Some(since) = unquiet_since {
                // A window that never goes quiet would hold its queue for good: once
                // the wait outlasts the arrival window, the delivery is begun and this
                // attempt fails, as a key the host did not take does, and the last
                // tells the human (the same review, round 12).
                if now - since <= self.seams.limits.arrival_ms {
                    return self.held_once(
                        record,
                        message.id,
                        "its input box may hold a paste whose Enter was withheld, and the window is not quiet, or holds what you typed, for the key that empties it",
                    )
                    .await;
                }
                if let Some(stale) = record.delivery.borrow_mut().uncleared.as_mut() {
                    stale.unquiet_since = None;
                    stale.unquiet_last = None;
                }
                let begun = self.seams.ledger.borrow_mut().begin_delivery(message.id)?;
                let carried = begun.carried.iter().map(|row| row.id).collect();
                let delivering = self.delivering(record, message.id, carried);
                return self.settle_failure(
                    delivering,
                    "its window never went quiet for the key that empties its input box of a paste whose Enter was withheld",
                    true,
                );
            }
        }
        // A fresh look just before the paste reads the window at rest on the last item
        // the look that let it go read, or nothing is handed over and nothing is spent
        // (`pacing`), and the wait says why; what it waited for is asked again after it.
        match self.still_at_rest(record, message.id).await? {
            Pace::Go => {}
            Pace::Wait(why) => return self.held_once(record, message.id, &why).await,
            Pace::Gone => return Ok(()),
        }
        if !self.in_open_project(message.project_id)?
            || self
                .next_in_line(record)?
                .is_none_or(|next| next.id != message.id)
        {
            return Ok(());
        }
        let (Some(window), Some(pane)) = self.window_of(record) else {
            return Ok(());
        };
        // The paste goes as the licence of the latest look says: the one pacing took just
        // before it, or the attempt's own. Nothing is begun, and nothing spent, on a wait.
        let latest = record.delivery.borrow().looked.clone();
        let licence = latest
            .as_ref()
            .map(|look| self.licence_of(record, &pane, &window, look));
        if let Some(PasteLicence::Wait(held)) = &licence {
            let reason = format!("the window is not ready for a paste: {}", held.sentence());
            return self.held_once(record, message.id, &reason).await;
        }
        // What is pasted is what the ledger says it is when delivery begins: the
        // message, and the rows it carries still waiting, which are the set from now.
        // Its `delivery.begun` says what the look that let it go read, where one did.
        // Whether that look showed the window's input box, where its harness reads one, is
        // recorded with it (`boxShown`) and gates nothing.
        let box_shown = latest.as_ref().and_then(|look| window.shows_box(look));
        let begun_look = match (self.paced_look(record, message.id), box_shown) {
            (Some(mut look), Some(shown)) => {
                look["boxShown"] = json!(shown);
                Some(look)
            }
            (None, Some(shown)) => Some(json!({ "boxShown": shown })),
            (look, None) => look,
        };
        // Where the copy stands, read before the delivery begins: a read that fails leaves the
        // message queued, never begun with nothing pasted (T-2657 finding 3).
        let boundary = self.seams.ledger.borrow().transcript_boundary(record.id)?;
        let begun = match begun_look {
            Some(look) => self
                .seams
                .ledger
                .borrow_mut()
                .begin_delivery_looked(message.id, &look)?,
            None => self.seams.ledger.borrow_mut().begin_delivery(message.id)?,
        };
        let at = self.seams.ledger.borrow_mut().now();
        {
            let mut part = record.delivery.borrow_mut();
            part.paced = None;
            part.begun_at = Some((message.id, at.clone()));
        }
        let owner = record.window.borrow().owner;
        if self.begins_a_turn(owner, &begun.message)? {
            let mut delivery = record.delivery.borrow_mut();
            delivery.lost_before = Some((message.id, delivery.lost));
        }
        if begun.message.kind == "task" {
            self.pay_with_words(record)?;
        }
        // A member's window that held no task's work holds this one's from now on.
        let member = participant.is_some_and(|participant| participant.seat().is_member());
        if let Some(number) = begun.message.task_number.filter(|_| member) {
            record.window.borrow_mut().owner.get_or_insert(number);
        }
        let text = self.delivery_text_of(&begun.message, &begun.carried)?;
        let carried: Vec<i64> = begun.carried.iter().map(|row| row.id).collect();
        // The conversation the window shows as it is handed over, which the paste goes
        // into: the ledger keeps it, for a start that finds it on its way still.
        let conversation = self.seams.ledger.borrow().current_conversation(record.id)?;
        if let Some(conversation) = &conversation {
            self.seams
                .ledger
                .borrow_mut()
                .paste_into(message.id, conversation.id)?;
        }
        let session = conversation.and_then(|conversation| conversation.native_session);
        // A turn begins with this message: what the window's tree runs now came before it,
        // and so did the rest the window was seen at, as every monitor of the turn will.
        self.mark_turn(record, &pane).await;
        record.held.borrow_mut().rests.pasted();
        // A paste that gets no Enter is marked with the look it went in on, and the pastes in a
        // row into this pane that got none before it.
        let unentered_before = self.unentered_before(record, &pane);
        let licensed_at = match &licence {
            Some(PasteLicence::Go { at, .. }) => Some(at.clone()),
            _ => None,
        };
        // The adapter asks the ledger at its hand-over whether the project is still
        // open and nothing of the paste was withdrawn since it was begun.
        let admitting = Admitting::handing(self, message.id, carried.clone());
        let awaiting_report = AwaitingBriefReport::new(record, &pane, message.id);
        let outcome = match self
            .hand_over(
                &*window,
                &admitting,
                &pane,
                &text,
                licence.as_ref(),
                message.id,
            )
            .await
        {
            Ok(admission) => admission,
            // An adapter that failed never handed it over, and its error must show.
            Err(error) => Admission::Refused {
                reason: format!("the delivery failed: {error}"),
            },
        };
        let reported = record
            .delivery
            .borrow()
            .brief_report
            .as_ref()
            .is_some_and(|(_, _, reported)| *reported);
        drop(awaiting_report);
        if let Some(cause) = admitting.report_failed.borrow_mut().take() {
            return Err(cause);
        }
        // The paste whose Enter was withheld is not in the box any more where this one went in:
        // its key went with this one's write, or the box was read empty (the human erased it), and
        // the replacement went in behind that look. Its mark goes with it, unless the host wrote
        // nothing: what the box held is not there to be pasted over, and the mark must not
        // outlive it to clear a later draft that is not ours.
        let wrote = !matches!(
            outcome,
            Admission::Refused { .. } | Admission::Busy { .. } | Admission::LookAgain { .. }
        );
        if wrote && matches!(&licence, Some(PasteLicence::Go { .. })) {
            let mut part = record.delivery.borrow_mut();
            if part
                .uncleared
                .as_ref()
                .is_some_and(|stale| stale.pane == pane)
            {
                part.uncleared = None;
            }
        }
        if self.forgotten(record) {
            return Ok(());
        }
        // Turned away before the hand-over: nothing went in, and the message waits
        // for the Resume, or goes again without what was withdrawn of its paste. One
        // withdrawn itself stays so.
        if let Some(failed) = admitting.turned_away() {
            self.give_back(message.id, admitting.because())?;
            return failed.map_or(Ok(()), Err);
        }
        // The paste went in and got no Enter, the window having drawn nothing of it: nothing was
        // sent, so it was not handed over. It goes back to its queue with no attempt spent, the
        // pane is marked, and it goes again at the window's next rest, with no key before it, only
        // on a screen as it was (`licence_paste`). One withdrawn or settled meanwhile is not given
        // back; the pane is marked all the same, for its box may come to hold the paste.
        if matches!(outcome, Admission::Unentered { .. }) {
            let tries = unentered_before.saturating_add(1);
            let why = unentered_words(tries);
            // The pane's mark first: its box may hold the paste whatever the ledger says next
            // (T-2654 finding 8).
            if let Some(licensed) = licensed_at {
                self.mark_unentered(
                    record,
                    &pane,
                    message.id,
                    carried,
                    (at, boundary),
                    licensed,
                    tries,
                );
            }
            self.rest_ends(record);
            self.changed();
            record.delivery.borrow_mut().unrefunded = Some((message.id, why));
            // Held for its window's reason only where it is back in its queue: one read whole
            // meanwhile, withdrawn or settled waits for nothing (T-2654 finding 5).
            if self.refund_unentered(record)? == Some(true) {
                let why = unentered_words(tries);
                self.held_once(record, message.id, &why).await?;
            }
            return Ok(());
        }
        let mut delivering = self.delivering(record, message.id, carried);
        let since = delivering.since;
        // The window was at rest when it was handed over, unless its harness holds what
        // it was given in the turn it is in (`arrival`).
        let free = (!window.held()).then_some(since);
        delivering.rested_since = free;
        delivering.free_since = free;
        delivering.turned = free.is_none();
        // The harness's own queue took it (a peer inbox, a broker, a plugin): it
        // shows when the harness gets to it, and sending it again would only make
        // a duplicate.
        delivering.queued = matches!(outcome, Admission::Admitted { queued: true, .. });
        delivering.pasted = match &outcome {
            Admission::Admitted { paste, .. } | Admission::Uncertain { paste, .. } => {
                Some(Pasted {
                    report: *paste,
                    seen: latest.as_ref().map(|look| look.at().seen),
                })
            }
            Admission::Refused { .. }
            | Admission::Busy { .. }
            | Admission::LookAgain { .. }
            | Admission::Unentered { .. } => None,
        };
        delivering.session = session;
        if let Admission::Refused { reason } = &outcome {
            return self.settle_failure(delivering, reason, true);
        }
        // The look that licensed the paste was no longer true where the host wrote (the box
        // changed, output was pending, or the human typed): nothing went in, no attempt is
        // spent, and the message waits for the next look. A delivery does not fail for it.
        if let Admission::LookAgain { reason } = &outcome {
            let why = format!("{CHANGED_AS_HANDED_OVER}: {reason}");
            {
                let mut ledger = self.seams.ledger.borrow_mut();
                ledger.retry_delivery(message.id, &why, true)?;
            }
            self.rest_ends(record);
            self.held_once(record, message.id, &why).await?;
            self.changed();
            return Ok(());
        }
        // Refused for being at work (Pi's extension, D9): nothing went in, so the
        // attempt is given back, and the message waits for the window's next rest.
        // Logged once a message: the same refusal said again is no news (T-842's P3).
        if let Admission::Busy { reason } = &outcome {
            let why = format!("its harness refused it for being at work: {reason}");
            let told = self
                .seams
                .ledger
                .borrow()
                .given_back_because(message.id, reason)?;
            {
                let mut ledger = self.seams.ledger.borrow_mut();
                if told {
                    ledger.requeue_unlogged(message.id, reason)?;
                } else {
                    ledger.retry_delivery(message.id, reason, true)?;
                }
            }
            self.rest_ends(record);
            self.held_once(record, message.id, &why).await?;
            self.changed();
            return Ok(());
        }
        if !reported
            && matches!(outcome, Admission::Admitted { queued: false, .. })
            && record.window.borrow().pane.as_ref() == Some(&pane)
        {
            self.seams
                .ledger
                .borrow_mut()
                .question_brief_handed_over(message.id)?;
        }
        // The window took the paste: its hold ends here, and not before, as a paste it
        // refused is no paste and keeps the hold's clock (Calliope's P3 on T-919).
        record.delivery.borrow_mut().held = None;
        // A window that closed while its harness took the message had nothing
        // on its way to settle when it went: the message goes again, unless the
        // harness's record shows it took it (`in_flight`).
        if record.window.borrow().pane.as_ref() != Some(&pane) {
            let this = Rc::clone(self);
            self.settle_gone(delivering, false, move |delivering| {
                this.settle_failure(
                    delivering,
                    "its window closed while it was handed over",
                    true,
                )
            })
            .await?;
            return Ok(());
        }
        record.delivery.borrow_mut().delivering = Some(delivering);
        self.changed();
        Ok(())
    }

    /// Hands a launch's first message to its window once the window is up
    /// ([`FirstMessage::Delivered`]): the step asks it of a window past any question
    /// of trusting its folder, drawn and at rest, its project open. It goes in as
    /// every later message does, by the window's own `deliver` (Claude Code's paste,
    /// Pi's inbox, Codex's broker), as the ledger admits it at that moment
    /// ([`Admitting::handing`]), and is watched for from then as a launch's first
    /// message is, its time counted from the hand-over (`arrival`). A window not
    /// ready for it yet is asked again at the next step, and says why to the trace
    /// once; one that never will be is given up as a launch that did not come up
    /// ([`Dispatcher::give_up_unfit`]); one that refused it is asked again at the
    /// next step, within the launch's time. Turned away (its project closed, or what
    /// its paste held withdrawn), it goes back to its queue and the window is given
    /// nothing, as a first message posted once up is.
    pub(crate) async fn hand_first(
        self: &Rc<Self>,
        record: &Rc<Record>,
        frontier: &Frontier,
    ) -> Result<(), EngineError> {
        let Some((first, text)) = self.owed_first(record) else {
            return Ok(());
        };
        let (Some(window), Some(pane)) = self.window_of(record) else {
            return Ok(());
        };
        if self.lift_unentered(record, &pane)? {
            return Ok(());
        }
        let ready = self.readiness_on_a_look(record, &window, &pane).await?;
        record.delivery.borrow_mut().input = window.human_input();
        // Forgotten, closed, handed or given up while the window got ready: nothing.
        if self.forgotten(record)
            || record.window.borrow().pane.as_ref() != Some(&pane)
            || self
                .owed_first(record)
                .is_none_or(|(owed, _)| owed.message != first.message)
        {
            return Ok(());
        }
        let Some(message) = self.seams.ledger.borrow().message(first.message)? else {
            return Ok(());
        };
        // Read whole by its recipient while it was held (its window drew nothing of a paste and
        // waits for the person, say): owed no more, and held for nothing. The pane's mark stays,
        // for the box may hold the paste still (T-2654 finding 5).
        if self
            .seams
            .ledger
            .borrow_mut()
            .owed_unless_read(first.message)?
            != Owed::Still
        {
            self.owe_nothing(record, first.message);
            return Ok(());
        }
        match ready {
            Readiness::Ready => self.came_up(record),
            Readiness::Held(held) => {
                let unsent = held.for_typing();
                // Held for the person over a paste the window drew nothing of (its screen changed
                // since, a key of theirs, or the last of the pastes): theirs to send or clear, as
                // what they typed is, and the launch's time is not spent on it; its held notice
                // tells them (T-2654 finding 6).
                let spared =
                    unsent || matches!(held, Held::ForHuman(_)) && self.unentered_in(record, &pane);
                {
                    let now = self.now();
                    let mut part = record.delivery.borrow_mut();
                    part.unsent = unsent;
                    part.unproven = unproven_words(&mut part, Some(&held), now);
                    part.for_human = match &held {
                        Held::ForHuman(words) => Some(words.clone()),
                        _ => None,
                    };
                    // What the human typed is theirs to send: the launch's time is not
                    // spent while it waits for them, as it is not while the window asks
                    // whether to trust its folder (`trust`).
                    if spared {
                        let now = self.now();
                        if let Some(delivering) = part
                            .delivering
                            .as_mut()
                            .filter(|delivering| delivering.message == first.message)
                        {
                            delivering.since = now;
                        }
                    }
                }
                self.not_ready(record, first.message, held.sentence());
                let reason = format!(
                    "the window is not ready for its first message: {}",
                    held.sentence()
                );
                return self.hold(record, first.message, &reason, Some(&held)).await;
            }
            Readiness::Unfit(reason) => return self.give_up_unfit(record, &message, &reason).await,
        }
        // A question its harness asks as it starts, drawn since the watch let the window go
        // (a dialog that comes late, or one after another): its Enter would answer it, so
        // nothing goes in and the watch takes it up again (`trust`).
        if self.asks_before_its_first_message(record, &pane).await? {
            self.not_ready(record, first.message, "it asks a question first");
            return self
                .held_once(
                    record,
                    first.message,
                    "the window is not ready for its first message: it asks a question first",
                )
                .await;
        }
        if self.forgotten(record)
            || record.window.borrow().pane.as_ref() != Some(&pane)
            || self
                .owed_first(record)
                .is_none_or(|(owed, _)| owed.message != first.message)
        {
            return Ok(());
        }
        // The last look every delivery takes before its paste: a window that began a turn while
        // it was made ready is handed nothing. The words stay owed, and go at its next rest.
        if let Some(why) = self.first_still_at_rest(record, frontier).await? {
            if self.forgotten(record)
                || record.window.borrow().pane.as_ref() != Some(&pane)
                || self
                    .owed_first(record)
                    .is_none_or(|(owed, _)| owed.message != first.message)
            {
                return Ok(());
            }
            let reason = format!("the window is not ready for its first message: {why}");
            return self.held_once(record, first.message, &reason).await;
        }
        {
            let mut part = record.delivery.borrow_mut();
            part.unsent = false;
            part.unproven = false;
        }
        // Served whole to its recipient while nothing of it was written (its window turned its
        // paste back, T-2639): the read receives it, and the window is given nothing.
        let owed = self
            .seams
            .ledger
            .borrow_mut()
            .owed_unless_read(first.message)?;
        if owed != Owed::Still {
            self.owe_nothing(record, first.message);
            return Ok(());
        }
        // The rest the window was seen at came before the turn this message begins, as
        // every monitor of that turn will (`deliver`).
        record.held.borrow_mut().rests.pasted();
        // The conversation the window shows as it is handed over, which the paste goes into:
        // the ledger keeps it, as `deliver` does, for a start that finds it on its way still.
        let conversation = self.seams.ledger.borrow().current_conversation(record.id)?;
        if let Some(conversation) = &conversation {
            self.seams
                .ledger
                .borrow_mut()
                .paste_into(first.message, conversation.id)?;
        }
        let session = conversation.and_then(|conversation| conversation.native_session);
        let admitting = Admitting::handing(self, first.message, first.carried.clone());
        let awaiting_report = AwaitingBriefReport::new(record, &pane, first.message);
        let licence = self.first_licence(record, &window, &pane);
        // The look that licensed this first paste, kept for the one look made if its record is
        // late (`boxChanged`).
        let licensing = record.delivery.borrow().looked.clone();
        let unentered_before = self.unentered_before(record, &pane);
        let pasted_at = self.seams.ledger.borrow_mut().now();
        let boundary = self.seams.ledger.borrow().transcript_boundary(record.id)?;
        let handed = self
            .hand_over(
                &*window,
                &admitting,
                &pane,
                &text,
                licence.as_ref(),
                first.message,
            )
            .await;
        let reported = record
            .delivery
            .borrow()
            .brief_report
            .as_ref()
            .is_some_and(|(_, _, reported)| *reported);
        drop(awaiting_report);
        // An adapter that failed says nothing of what it wrote: its error must show, and the
        // hand-over's marks are left as they are.
        let (outcome, failed) = match handed {
            Ok(admission) => (admission, false),
            Err(error) => (
                Admission::Refused {
                    reason: format!("the delivery failed: {error}"),
                },
                true,
            ),
        };
        if let Some(cause) = admitting.report_failed.borrow_mut().take() {
            return Err(cause);
        }
        if self.forgotten(record) {
            return Ok(());
        }
        // Turned away before the hand-over: nothing went in, and the message waits
        // for the Resume, or goes again without what was withdrawn of its paste. One
        // withdrawn itself stays so.
        if let Some(failed) = admitting.turned_away() {
            self.owe_nothing(record, first.message);
            self.give_back(first.message, admitting.because())?;
            return failed.map_or(Ok(()), Err);
        }
        // Every answer is read here, and none falls through to the hand-over below by being
        // left out: a refusal taken for a hand-over waits in a record that can never show it
        // (m-22651, `LookAgain`). Turned away with nothing written, the message is owed still,
        // handed to nobody till a later ready look admits it again, and held for its window's
        // reason, which says no word of the message.
        let (turned_away, not_ready) = match &outcome {
            Admission::Admitted { .. } | Admission::Uncertain { .. } => (None, None),
            Admission::Refused { reason } => (
                Some(format!("its window refused its first message: {reason}")),
                Some(format!("it refused it: {reason}")),
            ),
            // Refused for being at work (Pi's extension, D9): it goes at a later ready look
            // (Calliope's P3 on T-919).
            Admission::Busy { reason } => (
                Some(format!(
                    "its harness refused its first message for being at work: {reason}"
                )),
                None,
            ),
            // The look that licensed the paste was no longer true where the host wrote (the box
            // changed, output was pending, or the human typed): it goes at the next look, as a
            // later message does (`deliver`).
            Admission::LookAgain { reason } => {
                let why = format!("{CHANGED_AS_HANDED_OVER}: {reason}");
                (
                    Some(format!(
                        "the window is not ready for its first message: {why}"
                    )),
                    Some(why),
                )
            }
            // Written with no Enter, the window having drawn nothing of it: nothing was sent, so
            // nothing was handed over. The pane is marked, and it goes again at a later ready
            // look within the launch's time, as `deliver`'s does, with no key before it.
            Admission::Unentered { .. } => {
                let tries = unentered_before.saturating_add(1);
                if let Some(PasteLicence::Go { at, .. }) = &licence {
                    self.mark_unentered(
                        record,
                        &pane,
                        first.message,
                        first.carried.clone(),
                        (pasted_at, boundary),
                        at.clone(),
                        tries,
                    );
                }
                let why = unentered_words(tries);
                (
                    Some(format!(
                        "the window is not ready for its first message: {why}"
                    )),
                    Some(why),
                )
            }
        };
        if let Some(reason) = turned_away {
            // Nothing written: handed to nobody, and read where its recipient read it whole
            // meanwhile. One on its way no more (cancelled while the host answered) waits for
            // nothing, and is said to wait nowhere (T-2639).
            let owed = if failed {
                // Its marks are kept; one cancelled while the adapter ran waits for nothing.
                let found = self.seams.ledger.borrow().message(first.message)?;
                if found.is_some_and(|found| found.state == "delivering") {
                    Owed::Still
                } else {
                    Owed::Gone
                }
            } else {
                self.seams
                    .ledger
                    .borrow_mut()
                    .handed_to_nobody(first.message)?
            };
            if owed != Owed::Still {
                self.owe_nothing(record, first.message);
                return Ok(());
            }
            if let Some(why) = not_ready {
                self.not_ready(record, first.message, &why);
            }
            return self.held_once(record, first.message, &reason).await;
        }
        if !reported
            && matches!(outcome, Admission::Admitted { queued: false, .. })
            && record.window.borrow().pane.as_ref() == Some(&pane)
        {
            self.seams
                .ledger
                .borrow_mut()
                .question_brief_handed_over(first.message)?;
        }
        {
            // The paste went, its Enter with it: the box the last one lay in was sent or pasted
            // over, as `deliver`'s clears its mark. Kept, it would hold this window's next
            // Enter and its next paste for a box that holds nothing of ours (T-2654 finding 1).
            let mut part = record.delivery.borrow_mut();
            part.held = None;
            if matches!(
                outcome,
                Admission::Admitted { .. } | Admission::Uncertain { .. }
            ) && part
                .uncleared
                .as_ref()
                .is_some_and(|stale| stale.pane == pane)
            {
                part.uncleared = None;
            }
        }
        let now = self.now();
        if let Some(delivering) = record
            .delivery
            .borrow_mut()
            .delivering
            .as_mut()
            .filter(|delivering| delivering.message == first.message)
        {
            delivering.owed = None;
            delivering.late = true;
            delivering.since = now;
            delivering.session = session;
            // The harness's own queue took it (a peer inbox, a broker): it shows when
            // the harness gets to it, and sending it again would only make a duplicate.
            delivering.queued = matches!(outcome, Admission::Admitted { queued: true, .. });
            delivering.pasted = match &outcome {
                Admission::Admitted { paste, .. } | Admission::Uncertain { paste, .. } => {
                    Some(Pasted {
                        report: *paste,
                        seen: licensing.as_ref().map(|look| look.at().seen),
                    })
                }
                Admission::Refused { .. }
                | Admission::Busy { .. }
                | Admission::LookAgain { .. }
                | Admission::Unentered { .. } => None,
            };
        }
        self.changed();
        Ok(())
    }

    /// Gives back to its queue the message of a paste that got no Enter, where the ledger has not
    /// yet ([`DeliveryPart::unrefunded`]): with no attempt spent, if it is on its way still. True
    /// where it is queued now, false where it waits for nothing (read whole meanwhile, withdrawn,
    /// settled), none where nothing was owed. A failure of the ledger keeps it owed for the next
    /// look, and is the error.
    pub(crate) fn refund_unentered(&self, record: &Record) -> Result<Option<bool>, EngineError> {
        let Some((message, why)) = record.delivery.borrow().unrefunded.clone() else {
            return Ok(None);
        };
        let found = self.seams.ledger.borrow().message(message)?;
        let queued = match found {
            Some(found) if found.state == "delivering" => {
                let given = self
                    .seams
                    .ledger
                    .borrow_mut()
                    .retry_delivery(message, &why, true)?;
                given.state == "queued"
            }
            _ => false,
        };
        let mut part = record.delivery.borrow_mut();
        if part
            .unrefunded
            .as_ref()
            .is_some_and(|(owed, _)| *owed == message)
        {
            part.unrefunded = None;
        }
        Ok(Some(queued))
    }

    /// Whether a paste into `pane`, this window, got no Enter and its mark stands: no key goes into
    /// it but the paste's own.
    pub(crate) fn unentered_in(&self, record: &Record, pane: &Pane) -> bool {
        self.unentered_before(record, pane) > 0
    }

    /// Whether `delivering`, a launch's first message owed to its window, is held for the person
    /// over a paste of it the window drew nothing of: the window's wait is the person's, and its
    /// pane holds the mark of that paste ([`Dispatcher::hand_first`]).
    pub(crate) fn held_over_unentered(&self, record: &Record, delivering: &Delivering) -> bool {
        let held = {
            let part = record.delivery.borrow();
            delivering.owed.is_some() && part.for_human.is_some()
        };
        let pane = record.window.borrow().pane.clone();
        held && pane.is_some_and(|pane| self.unentered_in(record, &pane))
    }

    /// How many pastes in a row into `pane` got no Enter: none where its mark is not of one.
    fn unentered_before(&self, record: &Record, pane: &Pane) -> u8 {
        record
            .delivery
            .borrow()
            .uncleared
            .as_ref()
            .filter(|stale| &stale.pane == pane)
            .and_then(|stale| stale.unentered.as_ref())
            .map_or(0, |unentered| unentered.tries)
    }

    /// Marks `pane` with the paste of `message` that got no Enter: pasted at `since` on the ledger's
    /// clock, on the look `at`, the `tries`th in a row.
    #[allow(clippy::too_many_arguments)]
    fn mark_unentered(
        &self,
        record: &Record,
        pane: &Pane,
        message: i64,
        carried: Vec<i64>,
        since: (String, cf_ledger::TranscriptBoundary),
        at: cf_harness::At,
        tries: u8,
    ) {
        let (since, after) = since;
        let mut part = record.delivery.borrow_mut();
        let sent_before = part
            .sent_after_task
            .iter()
            .map(|sent| std::sync::Arc::clone(&sent.text))
            .collect();
        part.uncleared = Some(Uncleared {
            pane: pane.clone(),
            message,
            carried,
            since,
            unquiet_since: None,
            unquiet_last: None,
            unentered: Some(UnenteredMark {
                at,
                tries,
                after,
                sent_before,
                answered: self.seams.time.monotonic_ms(),
            }),
        });
    }

    /// The mark of a paste that got no Enter lifts once the window's record shows any message
    /// given to it since: a send empties the box. Where that message is the paste (an item it
    /// begins, so words of the person's typed behind it confirm it too), the person's Enter sent
    /// it: it is confirmed as sent by hand, and never pasted again; true where it was. A mark of
    /// another pane is left: the window opened since has a box of its own.
    pub(crate) fn lift_unentered(&self, record: &Record, pane: &Pane) -> Result<bool, EngineError> {
        let Some(stale) = record
            .delivery
            .borrow()
            .uncleared
            .clone()
            .filter(|stale| &stale.pane == pane && stale.unentered.is_some())
        else {
            return Ok(false);
        };
        let Some(mark) = stale.unentered.as_ref() else {
            return Ok(false);
        };
        let mut given = self
            .seams
            .ledger
            .borrow()
            .user_items_after(record.id, &mark.after)?;
        // A message given after the task's turn, which the copy never holds: a send of the
        // person's own all the same, and maybe the paste, by its words.
        given.extend(sent_since(
            &record.delivery.borrow().sent_after_task,
            &mark.sent_before,
        ));
        if given.is_empty() {
            return Ok(false);
        }
        let found = self.seams.ledger.borrow().message(stale.message)?;
        let first = match &found {
            Some(found) => self.brief_given_first(found)?,
            None => None,
        };
        let sent = given
            .into_iter()
            .find(|(_, text)| is_paste_of(text, stale.message, first.as_deref()))
            .map(|(item, _)| item);
        // The ledger first, the mark after, as the withheld Enter's (`deliver`): a write that
        // fails leaves the mark, and the next look confirms it then (T-2654 finding 8).
        let confirmed = match (sent, found) {
            (Some(item), Some(found)) => {
                let receipt = json!({ "item": item });
                match found.state.as_str() {
                    // Given back to its queue, as `deliver` gives one; or withdrawn or given up
                    // since, which arrived all the same and says so in its receipt.
                    "queued" | "cancelled" | "failed" => {
                        let tells = self.tells_a_role(&found)?;
                        self.seams.ledger.borrow_mut().confirm_sent_by_hand(
                            stale.message,
                            &stale.carried,
                            &receipt,
                            tells == Some(true),
                        )?;
                        true
                    }
                    // A launch's first message, owed to its window still (`hand_first`), or one
                    // whose giving back the ledger failed (`refund_unentered`).
                    "delivering" => {
                        self.confirm_delivered(&found, &receipt)?;
                        self.owe_nothing(record, stale.message);
                        true
                    }
                    _ => false,
                }
            }
            _ => false,
        };
        {
            let mut part = record.delivery.borrow_mut();
            part.uncleared = None;
            if confirmed
                && part
                    .unrefunded
                    .as_ref()
                    .is_some_and(|(owed, _)| *owed == stale.message)
            {
                part.unrefunded = None;
            }
        }
        self.changed();
        Ok(confirmed)
    }

    /// Why the window is not ready for `message`, its launch's first, which it is owed:
    /// what a launch given up for it says (`arrival`).
    fn not_ready(&self, record: &Record, message: i64, why: &str) {
        if let Some(delivering) = record
            .delivery
            .borrow_mut()
            .delivering
            .as_mut()
            .filter(|delivering| delivering.message == message)
        {
            delivering.not_ready = Some(why.to_owned());
        }
    }

    /// `message`, the window's first, is owed it no more (read, or on its way no more): nothing
    /// of it is on its way into the window, and nothing holds it.
    fn owe_nothing(&self, record: &Record, message: i64) {
        {
            let mut part = record.delivery.borrow_mut();
            let delivering = part
                .delivering
                .as_ref()
                .is_some_and(|delivering| delivering.message == message);
            let held = part
                .held
                .as_ref()
                .is_some_and(|held| held.message == message);
            if delivering {
                part.delivering = None;
            }
            // The wait its window's readiness said for it goes with it, as at a change of the
            // queue's head (`dispatcher`), which a hold cleared here never reaches (T-2644).
            if held || delivering {
                part.held = None;
                part.for_human = None;
                part.unsent = false;
                part.unproven = false;
                part.settling_since = None;
            }
        }
        self.changed();
    }

    /// The launch's first message the window is owed, and the text it goes in as.
    fn owed_first(&self, record: &Record) -> Option<(Delivering, String)> {
        let delivering = record.delivery.borrow().delivering.clone()?;
        let text = delivering.owed.clone()?;
        Some((delivering, text))
    }

    /// What one more Enter for `message`, the paste on its way into `record`'s
    /// window, does after the look at its screen: the Enter sends it, so it goes
    /// only as the paste's hand-over went, as the ledger admits it now, with the
    /// rows the paste was begun with (`cf_ledger`'s `admit`). Its project closed
    /// since, or what it held withdrawn since (a continuation whose task was
    /// paused or cancelled while the screen was looked at, or a row of its paste),
    /// no key goes: it goes back to its queue, to go again without what was
    /// withdrawn, or once its project is open, as a paste turned away at its
    /// hand-over does (both reviews of 2026-10-17, round 9). The paste stays in the
    /// input box, which the next paste empties first (`arrival`). A row of the
    /// paste its window has since (read, or delivered) says the window took it: no
    /// key goes, and it is confirmed with that row for its receipt (Sol's review of
    /// 2026-10-20, round 10: the words were taken for withdrawn and went twice).
    pub(crate) fn enter_admitted(
        &self,
        record: &Record,
        message: i64,
    ) -> Result<Enter, EngineError> {
        let carried = record
            .delivery
            .borrow()
            .delivering
            .as_ref()
            .filter(|delivering| delivering.message == message)
            .map(|delivering| delivering.carried.clone())
            .unwrap_or_default();
        let found = self.seams.ledger.borrow().message(message)?;
        let admitting = Admitting::handing(self, message, carried).again();
        if admitting.admits() {
            return Ok(Enter::Go);
        }
        if let Some(row) = admitting.received.get() {
            if let Some(found) = found.filter(|found| found.state == "delivering") {
                self.confirm_delivered(&found, &json!({ "read": row }))?;
            }
            record.delivery.borrow_mut().delivering = None;
            self.changed();
            return Ok(Enter::Arrived);
        }
        if let Some(Some(failed)) = admitting.turned_away() {
            return Err(failed);
        }
        let because = if admitting.withdrawn.get() {
            admitting.because()
        } else {
            "its project was closed before its Enter was pressed"
        };
        self.give_back(message, because)?;
        Ok(Enter::Withheld)
    }

    /// Hands `text`, message `message`, to `window`: its own `deliver_on`, with the licence of the
    /// look it goes in on. A window whose harness is
    /// handed a message once ([`Window::sent_once`]) is handed it once and never again, whatever
    /// gave it back to its queue after (a Close and Resume, a restart, any re-delivery): the
    /// second time nothing is written, and the message is waited for in the window's record as it
    /// was the first, where it is confirmed if it shows (T-1929, 7).
    async fn hand_over(
        &self,
        window: &dyn Window,
        host: &dyn PaneHost,
        pane: &Pane,
        text: &str,
        licence: Option<&PasteLicence>,
        message: i64,
    ) -> Result<Admission, String> {
        let once = window.sent_once();
        let noted = self
            .seams
            .ledger
            .borrow()
            .handed_once(message)
            .unwrap_or(false);
        // Handed over by this process though the ledger failed to note it (T-2644): it is not
        // handed again, and the note is written now if the ledger writes again.
        let handed_here = self.handed_into.borrow().contains_key(&message);
        if once && !noted && handed_here {
            let renoted = self
                .seams
                .ledger
                .borrow_mut()
                .note_handed_once(message, false, None);
            if let Err(cause) = renoted {
                self.write_down(&EngineError::from(cause));
            }
        }
        if once && (noted || handed_here) {
            // A hand-over into a window its recipient has no more (an earlier process's, or a
            // pane that ended) can write nothing more there: it is over, as the host's answer
            // would say (T-2587). One into this same pane is left as it is.
            let same_pane = self.handed_into.borrow().get(&message) == Some(pane);
            if !same_pane
                && self
                    .seams
                    .ledger
                    .borrow_mut()
                    .hand_over_ended(message)
                    .map_err(|error| error.to_string())?
            {
                self.seams.log.warn(&format!(
                    "m-{message} was handed into a window that has ended: its hand-over is over, and a whole read in its recipient's inbox can receive it"
                ));
            }
            self.seams.log.warn(&format!(
                "m-{message} was handed to its window once already: it is not pasted again, and is waited for in the window's record"
            ));
            return Ok(Admission::Admitted {
                queued: false,
                paste: None,
            });
        }
        let handed = returning(window.deliver_on(host, pane, text, licence)).await;
        if let Ok(Admission::Uncertain { reason, .. }) = &handed {
            if let Some(cause) = reason
                .strip_prefix("codex-diagnostic:")
                .and_then(|encoded| {
                    serde_json::from_str::<cf_proto::codex::DeliveryCause>(encoded).ok()
                })
                .map(cf_proto::codex::DeliveryCause::sanitized)
            {
                self.seams.log.warn(&format!(
                    "m-{message} Codex handover uncertain: {}",
                    cause.description()
                ));
                if let Some(record) = self.record_of_pane(pane) {
                    let _ = self
                        .trace_window(&record, WindowEvent::DeliveryUncertain { message, cause });
                }
            }
        }
        // How the paste went, said at the pane host's word: for every harness whose window is
        // pasted into, beside the ledger's note of the hand-over.
        let paste = match &handed {
            Ok(Admission::Admitted { paste, .. } | Admission::Uncertain { paste, .. }) => *paste,
            Ok(Admission::Unentered { paste, .. }) => Some(*paste),
            Ok(
                Admission::Refused { .. } | Admission::Busy { .. } | Admission::LookAgain { .. },
            )
            | Err(_) => None,
        };
        if let (Some(paste), Some(record)) = (paste, self.record_of_pane(pane)) {
            let _ = self.trace_window(&record, WindowEvent::Pasted { message, paste });
        }
        if once
            && matches!(
                handed,
                Ok(Admission::Admitted { .. } | Admission::Uncertain { .. })
            )
        {
            // What the host did stands, whatever comes of the ledger's note of it: a note that
            // failed is written down, and the hand-over is still the host's answer (T-2639: taken
            // for a refusal, a one-shot window's first message was handed to nobody, and its
            // window was pasted it a second time).
            let noted = self.seams.ledger.borrow_mut().note_handed_once(
                message,
                matches!(handed, Ok(Admission::Admitted { .. })),
                paste.as_ref(),
            );
            if let Err(cause) = noted {
                self.write_down(&EngineError::from(cause));
            }
            self.handed_into.borrow_mut().insert(message, pane.clone());
            if let Ok(Admission::Uncertain { reason, .. }) = &handed {
                self.seams.log.warn(&format!(
                    "m-{message} was handed to its window once and the host's answer was uncertain ({reason}): it is held until the window's record shows it, or the window ends"
                ));
            }
        }
        handed
    }

    /// `message`, begun with the rows `carried`, as it goes into `record`'s window
    /// now: handed over at this moment, the window at rest.
    fn delivering(&self, record: &Record, message: i64, carried: Vec<i64>) -> Delivering {
        let since = self.now();
        Delivering {
            message,
            since,
            rested_since: Some(since),
            free_since: Some(since),
            turned: false,
            launch: false,
            // What a chief's launch put ahead of its queue is its first messages.
            chief: self.begins(record, message),
            queued: false,
            entered_again: false,
            receipt_told: false,
            pasted: None,
            carried,
            session: None,
            owed: None,
            late: false,
            work: OnWork::default(),
            not_ready: None,
        }
    }

    /// The human is told of the message `held` holds at the head of `record`'s window's
    /// queue, once it has waited [`HELD_TOLD_MS`] from the first look that held it, whatever
    /// held it since (one clock a message: T-839 with Calliope's T-844, joined to the gate's
    /// holds, T-883). Told once, in the words of what holds it now, with what the window's
    /// box shows where that is words typed there and not sent (T-839: three results waited
    /// two hours for words the screen showed nowhere, told by the lane alone). A hold is the
    /// message's that `hold` was given, which its callers hold only at the head of the
    /// queue, so a message withdrawn while it was held is never told of, and lends no time
    /// to the next. One told already, by this engine or by one before a restart (its note
    /// to the human), is not told again.
    async fn tell_if_held_long(&self, record: &Record, held: HeldBack) -> Result<(), EngineError> {
        let waited = self.now() - held.since_ms;
        if waited < HELD_TOLD_MS {
            return Ok(());
        }
        // A reason that passes by itself in seconds (the settle of a window that has just
        // come to rest) is not what held it ten minutes: the next look tells, in the words
        // of a lasting one, or the message goes in. Past twice the bound it is told as it
        // is, so that a window whose rest never settles holds nothing silently (Calliope's
        // T-987).
        if crate::pacing::passing(&held.reason) && waited < 2 * HELD_TOLD_MS {
            return Ok(());
        }
        let Some(message) = self.seams.ledger.borrow().message(held.message)? else {
            return Ok(());
        };
        if self.held_told(&message)? {
            return Ok(());
        }
        let words = match self.window_of(record) {
            (Some(window), Some(pane)) if held.unsent && !held.unproven => {
                window.unsent_words(&*self.seams.host, &pane).await
            }
            _ => None,
        };
        self.tell_held(&message, waited, &held, words.as_deref())
    }

    /// Whether the human was told already that `message` waits at the head of its
    /// window's queue: a note of the engine's to them since, which says so.
    fn held_told(&self, message: &MessageView) -> Result<bool, EngineError> {
        let project = self.known_project(message.project_id)?;
        let Some(human) = project
            .participants
            .iter()
            .find(|participant| participant.handle == "human")
        else {
            return Ok(false);
        };
        let told = self.seams.ledger.borrow().note_since(
            human.id,
            message.id,
            &held_note_head(message),
        )?;
        Ok(told.is_some())
    }

    /// The human hears that `message` has waited `waited` milliseconds for its window, and
    /// why (`held`): for words typed there and not sent, what the window's box shows of
    /// them (`words`, none where it cannot be read). The requester of its task hears it
    /// too, unless that is the human or the window's own.
    fn tell_held(
        &self,
        message: &MessageView,
        waited: i64,
        held: &HeldBack,
        words: Option<&str>,
    ) -> Result<(), EngineError> {
        let project = self.known_project(message.project_id)?;
        // The human sees two characters of the box; a member's window, the count alone.
        // `whose` window: the human's own note speaks to them, the requester's of them.
        let why = |whose: &str, shown: &dyn Fn(&str) -> String| {
            if held.unproven {
                return format!(
                    "held: ConsensFlow can't tell that what {whose} typed there is gone"
                );
            }
            if !held.unsent {
                return format!("held: {}", held.reason);
            }
            let shows = match words.map(js::trim) {
                Some("") => "its input box shows nothing, though keys typed there count as not sent"
                    .to_owned(),
                Some(words) => format!("its input box shows {}", shown(words)),
                None => {
                    "its input box cannot be read on its screen, and keys typed there count as not sent"
                        .to_owned()
                }
            };
            format!("held for words typed there and not sent: {shows}")
        };
        let said = |whose: &str, shown: &dyn Fn(&str) -> String| {
            format!(
                "{} {} minutes for @{}'s window, {}",
                held_note_head(message),
                waited / 60_000,
                message.recipient,
                why(whose, shown)
            )
        };
        let note = |to: &str, body: String| {
            self.seams.ledger.borrow_mut().note(
                project.id,
                &NewNote {
                    from: None,
                    to: to.to_owned(),
                    task: message.task_number,
                    body,
                },
            )
        };
        let to_do = if held.unproven {
            " Press Ctrl+U in that window and it goes in."
        } else if held.unsent {
            " Send or erase them in that window and it goes in."
        } else {
            ""
        };
        note("human", format!("{}.{to_do}", said("you", &masked)))?;
        let requester = match message.task_number {
            Some(number) => self
                .seams
                .ledger
                .borrow()
                .task(project.id, number)?
                .map(|thread| thread.task.requester),
            None => None,
        };
        if let Some(requester) =
            requester.filter(|requester| requester != "human" && *requester != message.recipient)
        {
            let already_told = project
                .participants
                .iter()
                .find(|participant| participant.handle == requester)
                .map(|participant| self.resume_wait_was_told(message, participant.id))
                .transpose()?
                .unwrap_or(false);
            if !already_told {
                note(
                    &requester,
                    format!("{}. The human is told.", said("the human", &counted)),
                )?;
            }
        }
        Ok(())
    }

    /// A delivery waits this pass, `reason` said in the trace once a reason, and the human
    /// told of it once it has waited long (`hold`).
    pub(crate) async fn held_once(
        &self,
        record: &Record,
        message: i64,
        reason: &str,
    ) -> Result<(), EngineError> {
        self.hold(record, message, reason, None).await
    }

    /// [`Dispatcher::held_once`], where `held` is the window's readiness's hold, where that is
    /// what holds the message. The clock is the message's: a new reason for the
    /// same message keeps it, and only a message that went in (its paste), or that left
    /// the head of its queue (the step), ends it.
    pub(crate) async fn hold(
        &self,
        record: &Record,
        message: i64,
        reason: &str,
        by: Option<&Held>,
    ) -> Result<(), EngineError> {
        // A wait for a still screen that has lasted says what to press (N4).
        {
            let mut part = record.delivery.borrow_mut();
            let unproven =
                by == Some(&Held::Unproven) || (by == Some(&Held::Settling) && part.unproven);
            if let Some(held) = part
                .held
                .as_mut()
                .filter(|held| held.message == message && held.reason == reason)
            {
                held.unproven = unproven;
            }
        }
        let was = record.delivery.borrow().held.clone();
        let held = match was.filter(|held| held.message == message) {
            Some(held) if held.reason == reason && held.traced => held,
            was => {
                let held = HeldBack {
                    message,
                    reason: reason.to_owned(),
                    since_ms: was.map_or_else(|| self.now(), |was| was.since_ms),
                    unsent: by.is_some_and(Held::for_typing),
                    unproven: by == Some(&Held::Unproven)
                        || (by == Some(&Held::Settling) && record.delivery.borrow().unproven),
                    traced: true,
                };
                record.delivery.borrow_mut().held = Some(held.clone());
                self.trace_window(
                    record,
                    WindowEvent::DeliveryHeld {
                        message,
                        reason: reason.to_owned(),
                        input: record.delivery.borrow().input.clone(),
                    },
                )?;
                held
            }
        };
        self.tell_if_held_long(record, held).await
    }

    /// A chief's window not at rest at this look, its project open: the message at the head
    /// of its queue waits for it, on the clock every hold of that message runs on, and from
    /// [`HELD_TOLD_MS`] the trace says why and the human is told once (`hold`), as of a
    /// message held at a window at rest. Before then it is held quietly: a chief at work on
    /// a turn of its own holds its queue a while every day. Its words say what holds it: a
    /// screen not drawn, a dialog of the harness's own, or the window read at work, and then
    /// whether the window shows what a window at work on a turn does not, so that
    /// ConsensFlow may misread it: its record has answered since the message became the head
    /// (a user's words, and a whole answer after them, counted from a look that read the
    /// record: one that could not says nothing of what came since, Calliope's T-987), its
    /// record says the turn is over while its live status keeps it at work, or its harness
    /// says it waits at its prompt (Claude Code's status alone says so). T-958: the field's
    /// chief read at work for 54 hours while it answered the human, seven results queued,
    /// and nobody was told.
    pub(crate) async fn held_not_at_rest(
        &self,
        record: &Record,
        observed: &Observed,
        drawing: bool,
    ) -> Result<(), EngineError> {
        let Some(next) = self.next_in_line(record)? else {
            let mut part = record.delivery.borrow_mut();
            part.held = None;
            part.head_items = None;
            return Ok(());
        };
        let items = observed.items();
        let read = matches!(observed.reading.as_deref(), Some(Reading::Known(_)));
        let from = {
            let mut part = record.delivery.borrow_mut();
            match part.head_items {
                Some((message, from)) if message == next.id => Some(from),
                _ if read => {
                    part.head_items = Some((next.id, items.len()));
                    Some(items.len())
                }
                _ => None,
            }
        };
        // The inbox the human reads on the board: the chief's, or the lead's the window is.
        let whose = self
            .project_of(record.id)?
            .and_then(|project| project.participants.into_iter().find(|p| p.id == record.id))
            .filter(is_lead)
            .map_or_else(
                || "the chief's".to_owned(),
                |lead| format!("@{}'s", lead.handle),
            );
        let misread = |shows: &str| {
            format!("its window reads at work, though {shows}: ConsensFlow may be misreading it, and {whose} inbox on the board shows what waits")
        };
        let reason = if drawing {
            "its window has not drawn its screen".to_owned()
        } else if let Some(waiting) = &observed.waiting {
            let shows = waiting
                .reason
                .as_deref()
                .map_or_else(String::new, |reason| format!(": {reason}"));
            format!("its window shows a dialog of its own{shows}")
        } else if from
            .and_then(|from| items.get(from..))
            .is_some_and(answered)
        {
            misread("its record has answered since this message came")
        } else if observed.over == Over::Held {
            misread("its record says its turn is over")
        } else if observed.at_prompt {
            misread("its harness says it waits at its prompt")
        } else {
            "its window reads at work".to_owned()
        };
        {
            let mut part = record.delivery.borrow_mut();
            let was = part.held.clone().filter(|held| held.message == next.id);
            let since_ms = was.as_ref().map_or_else(|| self.now(), |was| was.since_ms);
            if self.now() - since_ms < HELD_TOLD_MS {
                part.held = Some(HeldBack {
                    message: next.id,
                    reason: reason.clone(),
                    since_ms,
                    unsent: false,
                    unproven: false,
                    traced: was.is_some_and(|was| was.traced && was.reason == reason),
                });
                return Ok(());
            }
        }
        self.held_once(record, next.id, &reason).await
    }

    /// The message at the head of `record`'s queue held [`HELD_TOLD_MS`] or longer, whatever
    /// holds it: what a chief's lane says while its window reads at work.
    pub(crate) fn held_long(&self, record: &Record) -> Option<i64> {
        let part = record.delivery.borrow();
        let held = part.held.as_ref()?;
        (self.now() - held.since_ms >= HELD_TOLD_MS).then_some(held.message)
    }

    /// A member's turn that failed while its task was not working (waiting on an
    /// answer, paused, done): whoever gave the task is told why, once, and the
    /// task stays as it is. Only a turn since the task's last message was pasted
    /// into the window is the task's, found as turn-end finds it
    /// ([`Dispatcher::delivered_at`]); nothing is said where the window was given
    /// no task.
    pub(crate) async fn tell_failed_turn(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        record: &Rc<Record>,
        observed: &Observed,
    ) -> Result<(), EngineError> {
        let Some(thread) = self.seams.ledger.borrow().last_task(participant.id)? else {
            return Ok(());
        };
        // A task held for a retry, or whose retry's Resume is on its way, is told its turn
        // failed once, at the first try: the failed end still in view tells nothing more.
        if thread.task.retry.is_some() {
            return Ok(());
        }
        if self
            .delivered_at(participant.id, &thread, observed.items())?
            .is_none()
        {
            return Ok(());
        }
        let requester = &thread.task.requester;
        let Some(given) = self.untold_failure(project, participant, record, requester)? else {
            return Ok(());
        };
        let why = self.why_it_failed(participant, record, observed).await?;
        if self.forgotten(record) {
            return Ok(());
        }
        if self.same_outage(record, &why.key) {
            self.settle_told(record, given, requester, &why.key);
            return Ok(());
        }
        // As the task is once the window was looked at.
        let task = self
            .seams
            .ledger
            .borrow()
            .task(project.id, thread.task.number)?;
        let Some(now) = task else {
            return Ok(());
        };
        let number = now.task.number;
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: requester.clone(),
                task: Some(number),
                body: format!(
                    "A turn of T-{number}'s window failed while T-{number} was {}, as it stays: {}.",
                    now.task.state, why.said
                ),
            },
        )?;
        // Settled once written: a note the ledger refused is told at the next look.
        self.settle_told(record, given, requester, &why.key);
        self.changed();
        Ok(())
    }

    /// The chief's turn that failed: the human is told why, once, on the board.
    /// Nothing else of the chief's changes, but where the failure is its harness saying it
    /// no longer has the model the chief's launch asked for: the window closes and the chief
    /// opens again at once on the harness's default (CHF-06), which its note says.
    pub(crate) async fn tell_chief_failed(
        self: &Rc<Self>,
        project: &ProjectView,
        participant: &ParticipantView,
        record: &Rc<Record>,
        observed: &Observed,
    ) -> Result<(), EngineError> {
        let Some(given) = self.untold_failure(project, participant, record, "human")? else {
            return Ok(());
        };
        let why = self.why_it_failed(participant, record, observed).await?;
        if self.forgotten(record) {
            return Ok(());
        }
        // Its record's own words, never the screen `why` falls back on (Calliope's P1, T-955).
        let refused = observed.failure().unwrap_or_default();
        if let Some(gone) = self.gone_model(participant, &Evidence::of_record(refused))? {
            let pane = record.window.borrow().pane.clone();
            if let Some(pane) = pane {
                if !self.close_own(record, &pane).await? {
                    return Ok(());
                }
            }
            self.settle_told(record, given, "human", &why.key);
            self.reopen_without(record, gone);
            return Ok(());
        }
        if self.same_outage(record, &why.key) {
            self.settle_told(record, given, "human", &why.key);
            return Ok(());
        }
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: "human".to_owned(),
                task: None,
                body: match is_lead(participant) {
                    true => format!("@{}'s turn failed: {}.", participant.handle, why.said),
                    false => format!("The chief's turn failed: {}.", why.said),
                },
            },
        )?;
        // Settled once written: a note the ledger refused is told at the next look.
        self.settle_told(record, given, "human", &why.key);
        self.changed();
        Ok(())
    }

    /// The message the window was last given, where its failed turn is still to be
    /// told `recipient`; none where it is told. A failed turn stays the window's
    /// last word until its next message arrives (a message still on its way is
    /// not given yet), look after look, and is told once: the record keeps which
    /// message's turn is settled, and after a restart the ledger says so, by a
    /// note to the recipient since that message that says the harness reported a
    /// failure, as each such note and a task's failure does. Both are read by id,
    /// whatever the number of messages since. One nobody can be told of counts as
    /// told.
    fn untold_failure(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        record: &Record,
        recipient: &str,
    ) -> Result<Option<i64>, EngineError> {
        let Some(to) = project.participants.iter().find(|p| p.handle == recipient) else {
            return Ok(None);
        };
        let given = self
            .seams
            .ledger
            .borrow()
            .last_given(participant.id)?
            .unwrap_or(0);
        let settled = (given, recipient.to_owned());
        if record.delivery.borrow().failure_settled.as_ref() == Some(&settled) {
            return Ok(None);
        }
        let said = format!("@{}'s harness reported a failure", participant.handle);
        let told = self.seams.ledger.borrow().note_since(to.id, given, &said)?;
        if told.is_some() {
            record.delivery.borrow_mut().failure_settled = Some(settled);
            return Ok(None);
        }
        Ok(Some(given))
    }

    /// Whether a failed turn of the window says what the failure last told of it
    /// said ([`Why::key`]), with no turn of it answered since: the same outage, its
    /// wake-ups failing as the first did, which is not told again.
    fn same_outage(&self, record: &Record, key: &str) -> bool {
        record.delivery.borrow().failure_told.as_deref() == Some(key)
    }

    /// The failed turn of the window, after the message `given`, settled as told
    /// `recipient`, and what it said kept as the outage's.
    fn settle_told(&self, record: &Record, given: i64, recipient: &str, key: &str) {
        let mut part = record.delivery.borrow_mut();
        part.failure_settled = Some((given, recipient.to_owned()));
        part.failure_told = Some(key.to_owned());
    }

    /// A look whose turn ended with the window's answer: the failure last told of
    /// it is over, and the same words are news again.
    pub(crate) fn answered_again(&self, record: &Record, observed: &Observed) {
        // Its last word, what the harness put after the reply itself aside.
        let answered = observed.settled
            && !observed.failed
            && observed
                .last_word()
                .is_some_and(|item| item.role == Role::Assistant && item.complete);
        if answered {
            record.delivery.borrow_mut().failure_told = None;
        }
    }

    /// Why a member's turn failed, as its note says it: in its harness's own
    /// words where its record has them, and otherwise in the last lines its
    /// window shows, which is where a harness that says nothing in its record
    /// says why (a crash, a model it does not know), or that it could not be read.
    /// Both are held to a quote's bounds ([`after_words`], [`Shown::after`]), and both follow
    /// the kind of failure the harness's record names in plain words, where it has a name for
    /// it (`Observed::failure_kind`). The
    /// lines ConsensFlow typed into the window itself, its last pastes as the
    /// screen shows them ([`Shown::without_pastes`]), are no reason of its own,
    /// and are neither quoted nor compared.
    pub(crate) async fn why_it_failed(
        &self,
        participant: &ParticipantView,
        record: &Record,
        observed: &Observed,
    ) -> Result<Why, EngineError> {
        let mut failed = format!("@{}'s harness reported a failure", participant.handle);
        // The kind its record names, where the harness has a plain name for it: ConsensFlow's
        // words, said before the harness's own so that a reader tells them apart (a safety
        // filter's refusal is not a crash, T-823).
        if let Some(kind) = observed.failure_kind() {
            failed.push_str(&format!(": {kind}"));
        }
        // Words with nothing of a word in them ("…") say nothing: the screen may.
        if let Some(words) = observed.failure() {
            crate::local_network::append_guidance(&mut failed, words, false);
            if let Some(said) = after_words(&failed, words) {
                return Ok(Why {
                    said,
                    key: words_key(words),
                });
            }
        }
        // A known kind is already a reason. In particular, a cut reply's
        // screen can contain its incomplete words, not a failure explanation.
        if observed.failure_kind().is_some() {
            return Ok(Why {
                said: failed,
                key: String::new(),
            });
        }
        let pastes = self.pastes_on_screen(participant.id)?;
        let pane = record.window.borrow().pane.clone();
        let shown = match pane {
            Some(pane) => self.look_at(&pane).await,
            None => Shown::default(),
        };
        // A host that refused the look, or answered it late, said nothing of the
        // screen: the note says so, not the bare words the field had.
        if !shown.is_known() {
            return Ok(Why {
                said: format!("{failed}; its screen could not be read"),
                key: String::new(),
            });
        }
        let shown = shown.without_pastes(&pastes);
        if let Some(line) = shown.last_quotable_line() {
            crate::local_network::append_guidance(&mut failed, line, true);
        }
        Ok(Why {
            said: shown.after(&failed),
            key: shown.outage_key(),
        })
    }

    /// What ConsensFlow last pasted into participant `participant_id`'s window, as many as
    /// a screen shows: lines of a screen that are these are no words of the window's own
    /// ([`Shown::without_pastes`]).
    pub(crate) fn pastes_on_screen(&self, participant_id: i64) -> Result<Vec<Paste>, EngineError> {
        self.seams
            .ledger
            .borrow()
            .last_pastes(participant_id, PASTES_ON_SCREEN)?
            .into_iter()
            .map(|begun| {
                // As it was pasted: sent again, or naming a note (Calliope's T-987), its
                // commands started by the window's own `cf` (`cf_for`).
                Ok(Paste {
                    id: begun.message.id,
                    text: self.delivery_text_of(&begun.message, &begun.carried)?,
                })
            })
            .collect()
    }

    /// What a window was to receive goes back to its queue with its attempt:
    /// the window went before it had the chance to land, or was handed nothing of
    /// it, its project closed first, and it waits for the Resume. One withdrawn
    /// meanwhile stays so; a pause note whose task was cancelled on its way says
    /// its warning again (the ledger's `retry_delivery`; both reviews of
    /// 2026-10-16, rounds 4 and 5).
    pub(crate) fn give_back(&self, message: i64, because: &str) -> Result<(), EngineError> {
        let found = self.seams.ledger.borrow().message(message)?;
        if found.is_none_or(|found| found.state != "delivering") {
            return Ok(());
        }
        self.seams
            .ledger
            .borrow_mut()
            .retry_delivery(message, because, true)?;
        Ok(())
    }

    /// A delivery that did not arrive: tried again while attempts remain
    /// (`retry`), or given up.
    pub(crate) fn settle_failure(
        &self,
        delivering: Delivering,
        because: &str,
        retry: bool,
    ) -> Result<(), EngineError> {
        self.settle_failure_looked(delivering, because, retry, None)
    }

    /// [`Dispatcher::settle_failure`], its retry or failure saying what the look that
    /// settled it read of the window (`look`, CMT-08), where one did.
    pub(crate) fn settle_failure_looked(
        &self,
        delivering: Delivering,
        because: &str,
        retry: bool,
        look: Option<&Value>,
    ) -> Result<(), EngineError> {
        let message = self.seams.ledger.borrow().message(delivering.message)?;
        let Some(message) = message.filter(|found| found.state == "delivering") else {
            return Ok(());
        };
        // A launch's first message that was never shown by a window whose project closed
        // meanwhile waits for the Resume, whatever gave it up (T-2274).
        if delivering.launch && !self.in_open_project(message.project_id)? {
            self.give_back(message.id, because)?;
            self.changed();
            return Ok(());
        }
        if retry && message.attempts < i64::from(self.seams.limits.max_attempts) {
            let mut ledger = self.seams.ledger.borrow_mut();
            match look {
                Some(look) => ledger.retry_delivery_looked(message.id, because, false, look)?,
                None => ledger.retry_delivery(message.id, because, false)?,
            };
        } else {
            self.fail_delivery(&message, because, look)?;
        }
        self.changed();
        Ok(())
    }

    /// A message that will not be delivered. A brief fails its task, and
    /// whoever gave it hears why; so do words told to the window while its
    /// task waits on it (`is_told`): an answer the window gave without them is
    /// no result, and whoever told them hears too (T-437). Whoever waits on any other kind would wait forever, so the
    /// human hears, once, what it was, for whom and why. Words told to the window
    /// that the ledger kept for their task's resume did not fail: its requester
    /// hears why and which words wait (the ledger's `tell_kept`), and the human,
    /// once, as of a failure, that they wait for the resume ([`Dispatcher::tell_kept`]).
    /// What the ledger withdrew did not fail, and nobody hears of it. The words that
    /// resume a paused task paused it again: its requester hears why in the note of the
    /// pause (the ledger's), and the human, once, that they did not reach the window.
    /// The ledger says which it did ([`GivenUp`]): no state is read for it. The tasks that
    /// wait for a task this failed are told last, after the words of the failure, and the
    /// requester's note names the ones it asked for (T-1148).
    fn fail_delivery(
        &self,
        message: &MessageView,
        because: &str,
        look: Option<&Value>,
    ) -> Result<(), EngineError> {
        // Whether the task was failed already, as a turn that failed fails it: the tasks that
        // wait for it were told then, and are not told again.
        let failed_before = self.task_failed(message)?;
        let (_, given_up) = {
            let mut ledger = self.seams.ledger.borrow_mut();
            match look {
                Some(look) => ledger.give_up_delivery_looked(message.id, because, look)?,
                None => ledger.give_up_delivery(message.id, because)?,
            }
        };
        match given_up {
            GivenUp::Failed => {}
            GivenUp::Kept => return self.tell_kept(message, because, false),
            GivenUp::Withdrawn => return Ok(()),
            GivenUp::Paused => {
                let project = self.known_project(message.project_id)?;
                if !self.given_by_the_human(&project, message)? {
                    self.tell_not_reached(&project, message, because, "")?;
                }
                let paused = match message.task_number {
                    Some(number) => self.seams.ledger.borrow().task(project.id, number)?,
                    None => None,
                };
                if let Some(thread) = paused {
                    let paused_because = resumed_in_vain(message, because);
                    self.tell_stall(&project, &thread.task, &paused_because, because, None)?;
                }
                return self.words_back(&project, message, because, true);
            }
        }
        let told_the_requester = self.tell_given_up(message, because, failed_before)?;
        // Last, what the failure left behind: the tasks that wait for the task it failed are
        // told to their requesters after the words of the failure, which the chief is given
        // first (it is given its notes one at a time, the oldest first), the human's
        // included. The requester of the task has them in its note, as the ledger's give-up
        // says them (the field board of 2026-11-02: T-303 waits for T-302, which failed,
        // reached the chief before T-302 failed; T-1148). Not where the requester was told
        // nothing of the failure (a message that is no brief and no told words), nor where
        // the task had failed before.
        if failed_before || !told_the_requester {
            return Ok(());
        }
        let Some(number) = message.task_number else {
            return Ok(());
        };
        let project = self.known_project(message.project_id)?;
        let task = self.seams.ledger.borrow().task(project.id, number)?;
        if let Some(thread) = task.filter(|thread| thread.task.state == "failed") {
            self.seams.ledger.borrow_mut().tell_waiting_for_failed(
                project.id,
                number,
                &thread.task.requester,
            )?;
        }
        Ok(())
    }

    /// Whether the task `message` is about has failed.
    fn task_failed(&self, message: &MessageView) -> Result<bool, EngineError> {
        let Some(number) = message.task_number else {
            return Ok(false);
        };
        let task = self
            .seams
            .ledger
            .borrow()
            .task(message.project_id, number)?;
        Ok(task.is_some_and(|thread| thread.task.state == "failed"))
    }

    /// The words of a delivery that failed for good: whoever gave the task and whoever told
    /// the words hear why, and the human, once, what it was. `failed_before` is whether the
    /// task had failed already, whose waiters were told then. Whether the task's requester
    /// was told of its failure.
    fn tell_given_up(
        &self,
        message: &MessageView,
        because: &str,
        failed_before: bool,
    ) -> Result<bool, EngineError> {
        let project = self.known_project(message.project_id)?;
        // The human's own words that wait for the reopen of the task this failed, where
        // the human is not its requester, said in the note of what did not reach the
        // window, in the ledger's words (Calliope's P3-1 of T-510: the ledger's give-up
        // told the human of them, and this note did not).
        let mut waiting = String::new();
        let mut told_back = false;
        let mut told_the_requester = false;
        if let Some(number) = message.task_number {
            let task = self.seams.ledger.borrow().task(project.id, number)?;
            let failed = task.filter(|thread| {
                thread.task.state == "failed"
                    && (message.kind == "task" || is_told(message, thread.task.assignee.as_deref()))
            });
            if let Some(thread) = failed {
                let because = if message.kind == "task" {
                    because.to_owned()
                } else {
                    format!(
                        "what @{} told its window, m-{}, did not reach it ({because})",
                        message.sender.as_deref().unwrap_or("null"),
                        message.id
                    )
                };
                // Whoever gave it hears which words told its window wait for the reopen,
                // which carries them (T-414 P3-4: they were left unsaid, as a cancel says
                // those it drops), and whoever told the words that failed hears as the
                // requester does, of its own: the human hears below, unless the task was
                // theirs.
                let told = self
                    .seams
                    .ledger
                    .borrow()
                    .told_unreceived(project.id, number)?;
                let task = &thread.task;
                // Whoever told the words that failed has them back in its note, word for
                // word: the reopen does not carry them (T-901).
                let teller = message
                    .sender
                    .as_deref()
                    .filter(|teller| message.kind != "task" && *teller != "human");
                let words = teller.map_or_else(String::new, |_| words_returned(message, ""));
                let theirs = |to: &str| {
                    if teller == Some(to) {
                        words.as_str()
                    } else {
                        ""
                    }
                };
                // The tasks that wait for it and were asked for by its requester are named
                // in the requester's note, after the words of the failure.
                let waits = if failed_before {
                    String::new()
                } else {
                    self.seams.ledger.borrow().waiting_for_it(
                        project.id,
                        number,
                        &task.requester,
                    )?
                };
                told_the_requester = true;
                self.tell_failed(
                    &project,
                    task,
                    &task.requester,
                    &because,
                    &told,
                    None,
                    &format!("{waits}{}", theirs(&task.requester)),
                )?;
                if let Some(teller) = teller.filter(|teller| *teller != task.requester) {
                    self.tell_failed(
                        &project,
                        task,
                        teller,
                        &because,
                        &told,
                        Some(teller),
                        &words,
                    )?;
                }
                told_back = teller.is_some();
                // A task the human gave: that note was theirs.
                if thread.task.requester == "human" {
                    return Ok(true);
                }
                waiting = waiting_for_the_reopen(&told, Some("human"));
            }
        }
        if !told_back {
            self.words_back(&project, message, because, false)?;
        }
        self.tell_not_reached(&project, message, because, &waiting)?;
        Ok(told_the_requester)
    }

    /// Words told to a task's window (the chief's tell, `cf tell`, or words told to it
    /// while its task waited) that will never reach it go back to whoever told them,
    /// word for word, so that nobody sends them again from memory (T-901: a tell into a
    /// window that was compacting failed, and its teller heard nothing of it, only the
    /// human did, without the words); and so do the words that `resumed` a paused task,
    /// which paused it again (Calliope's P3-5 of T-917). What the human told is theirs on
    /// the board already.
    fn words_back(
        &self,
        project: &ProjectView,
        message: &MessageView,
        because: &str,
        resumed: bool,
    ) -> Result<(), EngineError> {
        let (Some(sender), Some(number)) = (
            message
                .sender
                .as_deref()
                .filter(|sender| *sender != "human"),
            message.task_number,
        ) else {
            return Ok(());
        };
        let task = self.seams.ledger.borrow().task(project.id, number)?;
        let assignee = task.and_then(|thread| thread.task.assignee);
        let tell = message.kind == "question"
            && message.urgent
            && assignee.as_deref() == Some(message.recipient.as_str());
        if !resumed && !tell && !is_told(message, assignee.as_deref()) {
            return Ok(());
        }
        let lead = format!(
            "Your m-{} on T-{number} did not reach @{}'s window: {because}.",
            message.id, message.recipient
        );
        let body = words_returned(message, &lead);
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: sender.to_owned(),
                task: message.task_number,
                body,
            },
        )?;
        Ok(())
    }

    /// The human hears, once, that `message` did not reach its window, and why, and
    /// which of its own words told the window wait for the reopen (`waiting`, the clause
    /// of [`waiting_for_the_reopen`], or nothing).
    fn tell_not_reached(
        &self,
        project: &ProjectView,
        message: &MessageView,
        because: &str,
        waiting: &str,
    ) -> Result<(), EngineError> {
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: "human".to_owned(),
                task: message.task_number,
                body: format!(
                    "m-{}, {}, did not reach @{}: {because}{waiting}.",
                    message.id,
                    described(message),
                    message.recipient
                ),
            },
        )?;
        Ok(())
    }

    /// Whether `message` is about a task the human gave, whose notes are theirs already.
    fn given_by_the_human(
        &self,
        project: &ProjectView,
        message: &MessageView,
    ) -> Result<bool, EngineError> {
        let Some(number) = message.task_number else {
            return Ok(false);
        };
        let task = self.seams.ledger.borrow().task(project.id, number)?;
        Ok(task.is_some_and(|thread| thread.task.requester == "human"))
    }

    /// Words told to a window, kept for their task's resume as their paste failed or
    /// as its window went (`because`): the human hears it once, as main told it of
    /// words that did not reach the window, which these do at the resume; words held
    /// for the human wait for their word first; where the task's member runs on a harness
    /// whose windows ConsensFlow cannot open (`harness_gone`) no resume brings the window,
    /// and the words are said to reach nothing. A task the human gave was told of it
    /// already: that note was theirs.
    pub(crate) fn tell_kept(
        &self,
        message: &MessageView,
        because: &str,
        harness_gone: bool,
    ) -> Result<(), EngineError> {
        let Some(number) = message.task_number else {
            return Ok(());
        };
        let project = self.known_project(message.project_id)?;
        if self.given_by_the_human(&project, message)? {
            return Ok(());
        }
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: "human".to_owned(),
                task: Some(number),
                body: match (message.state == "gated", harness_gone) {
                    (true, true) => format!(
                        "m-{}, {}, waits for your approval, then cannot reach @{}, and goes with T-{number} if it is cancelled: {because}.",
                        message.id,
                        described(message),
                        message.recipient
                    ),
                    (false, true) => format!(
                        "m-{}, {}, cannot reach @{}, and goes with T-{number} if it is cancelled: {because}.",
                        message.id,
                        described(message),
                        message.recipient
                    ),
                    (true, false) => format!(
                        "m-{}, {}, waits for your approval, then T-{number}'s resume, to reach @{}: {because}.",
                        message.id,
                        described(message),
                        message.recipient
                    ),
                    (false, false) => format!(
                        "m-{}, {}, waits for T-{number}'s resume to reach @{}: {because}.",
                        message.id,
                        described(message),
                        message.recipient
                    ),
                },
            },
        )?;
        Ok(())
    }

    /// `task` fails `because`, as the failed turn of its window said it, which `cause` tells
    /// from another outage (empty where the screen could not be read). The ledger tells the
    /// requester, with the words that went (T-437), and of the windows that failed alike
    /// before it was given the first, in one note.
    pub(crate) fn fail_task(
        &self,
        project: &ProjectView,
        participant: i64,
        task: &TaskView,
        because: &str,
        cause: &str,
    ) -> Result<(), EngineError> {
        // The stop the window was asked for the task is settled by the give-up, which takes
        // the task out of its hands (T-1223's P2-4).
        let owed = self.owed_at_departure(participant, task.number)?;
        // The ledger tells the requester, with the words that went (T-437).
        self.seams.ledger.borrow_mut().give_up_task_for_cause(
            project.id,
            task.number,
            because,
            cause,
        )?;
        self.settled_at_departure(participant, owed);
        Ok(())
    }

    /// `to` hears that `task` failed, `because`, which of the words `told` its window
    /// wait for the reopen, `to`'s own where `of` names it (`waiting_for_the_reopen`,
    /// the words the ledger's give-up says them in: one fate, Calliope's P3-4 of T-414
    /// and of T-446), and how to reopen it or accept it (`reopen_or_accept`).
    #[allow(clippy::too_many_arguments)]
    fn tell_failed(
        &self,
        project: &ProjectView,
        task: &TaskView,
        to: &str,
        because: &str,
        told: &[MessageView],
        of: Option<&str>,
        words: &str,
    ) -> Result<(), EngineError> {
        let waiting = waiting_for_the_reopen(told, of);
        self.seams.ledger.borrow_mut().note(
            project.id,
            &NewNote {
                from: None,
                to: to.to_owned(),
                task: Some(task.number),
                body: format!(
                    "T-{0} failed: {because}{waiting}.{1}{words}",
                    task.number,
                    reopen_or_accept(task.number)
                ),
            },
        )?;
        Ok(())
    }
}

/// Why a window's turn failed: the words its note says, and what the failure
/// said for telling one outage from the next ([`words_key`], [`Shown::outage_key`]),
/// which is no other failure for a number that differs.
pub(crate) struct Why {
    pub(crate) said: String,
    pub(crate) key: String,
}

/// How long a message is held at the head of its window's queue, for whatever reason,
/// before the human is told: past any pause of someone writing a long message, under the
/// two hours the field case waited (T-839). The lane says it from the first look.
pub(crate) const HELD_TOLD_MS: i64 = 10 * 60_000;

/// How a note that `message` waits for its window begins: what finds it among the
/// human's notes again, after a restart.
fn held_note_head(message: &MessageView) -> String {
    format!("m-{}, {}, has waited", message.id, described(message))
}

/// What a window's box holds, as the requester of the message held is told of it:
/// how many characters, none of them.
fn counted(words: &str) -> String {
    format!("{} characters", words.chars().count())
}

/// What a window's box holds, as the human is told of it: its first two characters
/// and how many there are, never the rest, which may be anything the human pasted.
fn masked(words: &str) -> String {
    let shown: String = words.chars().take(2).collect();
    format!("\"{shown}…\" ({} characters)", words.chars().count())
}

/// Whether `items` hold a user's words and a whole answer after them: a turn taken.
fn answered(items: &[cf_harness::records::Item]) -> bool {
    items
        .iter()
        .position(|item| item.role == Role::User && !item.synthetic && !item.compaction)
        .is_some_and(|asked| {
            items[asked + 1..]
                .iter()
                .any(|item| item.role == Role::Assistant && item.complete && !item.synthetic)
        })
}

/// How many of the messages last pasted into a window are read for what
/// ConsensFlow typed into it: a key reads the last six lines with a word, which
/// hold no more pastes than that.
const PASTES_ON_SCREEN: i64 = 5;

/// What `message` is to the human: its kind, who wrote it, and its task
/// (`an answer from @chief on T-1`).
/// `lead`, then the words of `message`, which did not reach the window they were told,
/// for whoever told them to send again: as many as a note holds.
fn words_returned(message: &MessageView, lead: &str) -> String {
    let lead = format!(
        "{lead}\n\nIts words, m-{}, not delivered, so that you can send them again:\n\n",
        message.id
    );
    let room = MAX_BODY.saturating_sub(lead.len() + CUT_SHORT.len());
    let words = &message.body;
    if words.len() <= room {
        return format!("{lead}{words}");
    }
    let mut end = room;
    while !words.is_char_boundary(end) {
        end -= 1;
    }
    format!("{lead}{}{CUT_SHORT}", &words[..end])
}

pub(crate) fn described(message: &MessageView) -> String {
    let kind = if message.kind == "answer" {
        "an answer".to_owned()
    } else {
        format!("a {}", message.kind)
    };
    let from = message
        .sender
        .as_ref()
        .map_or_else(|| "ConsensFlow".to_owned(), |sender| format!("@{sender}"));
    let on = message
        .task_number
        .map_or_else(String::new, |number| format!(" on T-{number}"));
    format!("{kind} from {from}{on}")
}
