//! Whether a message handed over to a window arrived: its harness's record is
//! watched for the message's paste, an item the message's header begins as the
//! harness records a paste, which confirms it; a header quoted in other words
//! proves nothing (`is_paste_of`). A paste the window may not have sent is given
//! one more Enter (a paste only: what a harness takes over a channel of its own
//! gets none, its record alone saying whether it arrived; an Enter withheld leaves
//! its paste in the input box, which the next paste empties first, `deliveries`),
//! and one the record never showed is pasted again, by this rule:
//!
//! - **Taken.** A harness that says its own queue has the message, at the hand-over
//!   (`Admission::Admitted`'s `queued`) or after it (`Window::took`: Devin's store
//!   has the paste's history row, written at its Enter), has it: the message is waited for until its record
//!   shows it or the window closes, and never pasted again.
//! - **Held.** While the harness says the paste is in a turn it is in still
//!   (`Window::held`: the turn it went into, or the one the harness began with it),
//!   it is waited for, however long the turn and however at rest the window reads.
//!   The harness is asked at the hand-over too: a paste that went into a turn is
//!   held from then, whenever the next look comes.
//! - **Free.** Otherwise the paste's time runs from when it was last found free:
//!   the hand-over, where the harness did not hold it then, else the first look that
//!   found it held no longer. It is pasted again once the record has had a whole
//!   arrival window of the window's rest since then (a look that finds the window in
//!   a turn starts that again: the turn may hold what it was given), or at the
//!   window's first rest past [`RECONCILE_MS`] since then, however turns cut its
//!   rest, so no turns hold the queue behind it for good.
//! - **Left.** A paste whose window the human switched to another conversation
//!   (`/new`, `/resume`, `/clear`) before its record showed it went into the one left
//!   (`Delivering::session`): that record, read with no window open, confirms it, or
//!   gives it back to its queue, with its attempt, once it has read at rest without it
//!   for a whole arrival window (a record that cannot be read is at rest, as a look
//!   reads one), or has read a turn at work, unchanged, for [`RECONCILE_MS`]: the
//!   switch cut it, unless its harness said it took the paste. The harness's word on
//!   its queue was that conversation's.
//!
//! - **Unknown.** A read of the window that fails, or answers too late to say what
//!   the window does now ([`SLOW_READ_MS`]), is no look: what became of the paste
//!   since the last look that read the window is not known. Its rest begins again at
//!   the next look that reads the window at rest, and nothing is pressed or pasted
//!   again on it: a look whose record could not be read, or a snapshot for the Enter
//!   that failed or came late, or a host that says it is writing a paste still. Each
//!   is said in the daemon's log, at most once a minute for a message
//!   ([`UNREAD_TOLD_MS`]). Before a
//!   paste goes again, the window is read once more: the pane host must answer at
//!   once that nothing is going in, and that it wrote no paste into the window for a
//!   whole arrival window (one it held while it was slow is written when it catches
//!   up, and the record has had only that long to show it: its rest counts from
//!   then); and the record read after it must still not show it (one that does
//!   confirms it). Turn-end's rule for processes is the same
//!   (unreadable is unknown, and holds).
//!
//! So a paste the window did not drop goes once: a turn that holds it ends, Devin
//! runs it within seconds, and the first look after reads its prompt (taken), before
//! any arrival window of rest or half hour from the first free look can pass. And a
//! paste the window dropped goes again within half an hour of the first look after
//! the turn that held it, however the looks fall (`tests/dispatcher/schedules.rs`
//! explores both over generated schedules of looks, turns and sleeps). What a
//! chief's launch put ahead of its queue (the role it says first, and the message
//! that role displaced) is its first messages, as its handoff is on its command
//! line: waited for as those are, and never pasted again for being slow
//! (`Delivering::chief`).
//!
//! Limits. That a paste the window did not drop goes once rests on the arrival
//! window being longer than the seconds Devin takes to begin a paste it queued, once
//! the turn it waited behind ends (the schedules' model gives it 5 s, not measured):
//! a Devin that waited longer, or a shorter arrival window, could see it pasted again
//! before its prompt is read. A harness's word that its queue has the message is not
//! withdrawn: one that then loses it leaves the message waited for until the window
//! closes. A paste held in a turn that never ends waits with it, and the window's
//! queue behind it, until the human stops the turn or closes the window. The one Enter is pressed whatever the
//! window shows (a quiet dialog may take it), and the screen is looked at apart from
//! the press, so a human's typing in between can meet it. What the daemon's stop leaves
//! on its way is settled at the start by the record alone (`in_flight`): one it does not
//! show goes again, so a paste a window held queued when the daemon stopped, and ran
//! later, is read twice. Where Devin's store says its TUI took it, the paste that goes
//! again says in its header that it may be there already.
//! A paste whose window can no longer be read waits with no bound: while every look fails
//! or its pane host does not answer in time, no Enter is pressed, it is never pasted
//! again, and no attempt is counted. What ends that is a look that reads the window
//! again (then the arrival window of rest, or the half hour, as ever), the window's
//! exit, the message leaving its way (its task cancelled, the window taken back), or
//! the daemon's restart, which gives a message whose record cannot be read back to its
//! queue (`in_flight`).
//!
//! What a hand-over is and how it fails are `deliveries`'; the wait is the part of
//! the record's delivery part this owns.

use std::rc::Rc;

use cf_base::{js, time};
use cf_harness::contract::{Input, Observed, Pane};
use cf_harness::records::{Item, Reading, Role, Settlement};
use cf_harness::{after_wait, licence_enter, AfterWait, EnterFor, EnterLicence, Look};
use cf_ledger::{NewNote, ParticipantView, ProjectView, ReceiptHold};
use cf_proto::ledger::MessageView;
use cf_proto::panes::{SCREEN_QUIET_MS, TAIL_LINES};
use cf_proto::trace::WindowEvent;
use serde_json::{json, Value};

use crate::deliveries::{Delivering, Enter, Uncleared, Unread};
use crate::delivery_text::{arrival_boundary, arrived_among, header_shape, is_paste_of, marker_of};
use crate::dispatcher::Dispatcher;
use crate::record::Record;
use crate::runtime::{begin, returning};
use crate::seams::EngineError;
use crate::shown::Shown;
use crate::trust::Trusting;
use crate::windows::pane_body_drawn;

/// How long a read of the window may take and still say what the window does now:
/// a pane host answers a snapshot at once, so one that took longer stalled, and what
/// it says is as old as the stall.
pub(crate) const SLOW_READ_MS: i64 = 5_000;
/// Why a snapshot came to nothing.
const NO_ANSWER: &str = "its pane host did not answer in time";
/// How often at most the log says a message's window could not be read.
const UNREAD_TOLD_MS: i64 = 60_000;
/// An Enter, pressed once more for a paste its window did not send.
/// How long a paste may go unshown in the record before its window gets that Enter.
const ENTER_AGAIN_MS: i64 = 10_000;
/// How long after it was last found free (`Delivering::free_since`) a paste the
/// record never showed is pasted again at the window's next rest, however its rest
/// was cut by turns.
const RECONCILE_MS: i64 = 30 * 60_000;

/// What a look found of the window's rest since the message on its way was handed over.
#[derive(Debug, Default)]
struct Rest {
    /// How long the window has been at rest since the hand-over or since its last turn.
    rested: i64,
    /// A turn was found since the hand-over.
    turned: bool,
    /// The rest began again, with no turn, at a look after one that could not read
    /// the window.
    read_again: bool,
    /// Since when the paste has been free (`Delivering::free_since`): none while the
    /// harness holds it.
    free: Option<i64>,
}

/// What the looks at a window read while a message was on its way, for its retry or
/// failure to say (`look`, 3.0.7 chief-meeting CMT-08, T-760's F5): every retry
/// classifies itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Watched {
    message: i64,
    /// When the last look at it came, on the engine's clock.
    last: i64,
    /// The longest time between two looks at it: a loaded machine's.
    longest_pass: i64,
    /// How long what the window's screen showed had held still, as the pane host said
    /// before it was to go again.
    screen_quiet_ms: Option<i64>,
}

impl Dispatcher {
    /// Whether the message on its way shows in the window's record; it is
    /// confirmed if so. Only what the window was given counts: a tool's
    /// output that prints a header proves nothing arrived. One withdrawn on
    /// its way (its task cancelled, or taken back from the window) is waited
    /// for no longer, and stays withdrawn whether it shows or not.
    pub(crate) fn confirm_arrival(
        &self,
        record: &Record,
        observed: &Observed,
    ) -> Result<bool, EngineError> {
        let Some(delivering) = record.delivery.borrow().delivering.clone() else {
            return Ok(true);
        };
        let message = self.seams.ledger.borrow().message(delivering.message)?;
        let Some(message) = message.filter(|found| found.state == "delivering") else {
            record.delivery.borrow_mut().delivering = None;
            return Ok(true);
        };
        // Only a launch's first message goes in behind the brief its window received.
        let first = if delivering.launch {
            self.brief_given_first(&message)?
        } else {
            None
        };
        // A message taken back to be given again (a stall's relaunch) is received only by a
        // copy after the one its window's record held (its receipt's `before`): the old copy a
        // conversation kept proves nothing of the new delivery (T-1223's P2-2). Where the
        // record holds the old copy no more (a conversation opened afresh), any copy is new.
        let arrived = arrived_among(
            observed.items(),
            arrival_boundary(&message),
            |item| &item.id,
            |item| item.role == Role::User && is_paste_of(&item.text, message.id, first.as_deref()),
        );
        let Some(arrived) = arrived else {
            return Ok(false);
        };
        // A paste the window's harness queued behind a turn that the app's Stop then
        // cancelled is in its record all the same, and delivered: Devin keeps it in the
        // conversation, unanswered and never run, and its agent reads it in the next
        // turn (T-102, 3 of 3 runs on Devin 3000.11.92). The Stop is a pause, and every
        // resume sends words, so the next turn comes for a task that goes on; giving it
        // back would put it in the conversation twice.
        let receipt = json!({ "item": &*arrived.id });
        self.confirm_delivered(&message, &receipt)?;
        record.delivery.borrow_mut().delivering = None;
        // A relaunched window given its message again: its requester is told now, not before.
        self.tell_relaunched(record, &message)?;
        self.changed();
        Ok(true)
    }

    /// Watches the record for what is on its way: confirmed, waited for,
    /// pressed Enter for once, tried again or failed.
    pub(crate) async fn watch_arrival(
        self: &Rc<Self>,
        record: &Rc<Record>,
        observed: &Observed,
    ) -> Result<(), EngineError> {
        let launching = record
            .delivery
            .borrow()
            .delivering
            .as_ref()
            .is_some_and(|delivering| delivering.launch);
        if self.confirm_arrival(record, observed)? {
            // A launch's first message went in with the window, so the turn
            // it began is told by the record: its header showing is the
            // harness's own start of it.
            let pane = record.window.borrow().pane.clone();
            if let Some(pane) = pane.filter(|_| launching) {
                self.mark_turn(record, &pane).await;
            }
            return Ok(());
        }
        let Some(delivering) = record.delivery.borrow().delivering.clone() else {
            return Ok(());
        };
        self.watched(record, &delivering);
        // A window that is handed a message once is waited on for its record alone: never
        // pasted again, and never pressed Enter for again (T-1906).
        if delivering.owed.is_none() && self.sent_once(record) {
            return self.wait_for_receipt(record, observed, &delivering).await;
        }
        if delivering.launch {
            // A first message waits as long as its window asks one of the questions its
            // harness asks as it starts (its folder's trust, its folder's grants, the
            // project's new MCP servers), and has its whole time once it is past them
            // (`trust`). One still owed to a window that has neither asked nor shown its
            // prompt spends its time meanwhile: a window that shows neither is never ready
            // for it.
            let trust = record.window.borrow().trust;
            if trust.asks() || (trust == Trusting::Looking && delivering.owed.is_none()) {
                return Ok(());
            }
            let waited = self.now() - delivering.since;
            let at_work = self.reads_at_work(record, observed);
            // One handed over by a paste once its window was up is pressed Enter for
            // once more, as any paste is; one its window read as it opened never is, nor
            // one whose window is at work on it, or on what came before it. Bounded by
            // `launch_ms`, as a later paste's Enter is by `arrival_ms`: an Enter that does
            // not fire (empty box, unquiet screen, unread host) clears `entered_again`, and
            // past the launch limit the early return would keep the launch from giving up.
            if delivering.late
                && !delivering.entered_again
                && !at_work
                && waited > ENTER_AGAIN_MS
                && waited <= self.seams.limits.launch_ms
                && self.pasted(record)
            {
                return self
                    .enter_again(record, delivering.message, None, EnterFor::PasteNotSent)
                    .await;
            }
            // The chief's window is the human's own, and its wait is told of by itself (T-629).
            if at_work && !delivering.chief {
                self.watch_work(record, &delivering).await?;
            }
            // The chief's window is the human's: however long it takes to
            // show its first message (the handoff), it is never closed for that.
            if delivering.chief || waited <= self.seams.limits.launch_ms {
                return Ok(());
            }
            // A first message held for the person over a paste its window drew nothing of
            // (`hand_first`'s hold: the screen changed since, a key of theirs, or the last of the
            // pastes) is theirs to send or clear: the launch's time is not spent on it, however
            // long between two looks, and counts again from this one (T-2657 finding 6).
            if self.held_over_unentered(record, &delivering) {
                let now = self.now();
                if let Some(owed) = record
                    .delivery
                    .borrow_mut()
                    .delivering
                    .as_mut()
                    .filter(|owed| owed.message == delivering.message)
                {
                    owed.since = now;
                }
                return Ok(());
            }
            // What the window shows is asked before it closes: the screen goes with it.
            let pane = record.window.borrow().pane.clone();
            let shown = match pane.as_ref() {
                Some(pane) => self.look_at(pane).await,
                None => Shown::default(),
            };
            // An exit that came while the host answered settled the launch already.
            let on_its_way = record
                .delivery
                .borrow()
                .delivering
                .as_ref()
                .is_some_and(|now| now.message == delivering.message);
            if !on_its_way {
                return Ok(());
            }
            // A window at work, on it or on what came before it, did not lose it: its
            // harness compacting its conversation first (T-901), or a turn its record
            // reads in flight. It is given its whole time again, and told of once it has
            // waited long (`at_work`).
            let compacting = self.compacting(record, delivering.message, &shown);
            if compacting || at_work {
                return self.wait_on_work(record, delivering.message);
            }
            // A window whose record shows it took words and answered them since it opened
            // took its first message, whatever its harness kept of its words (T-1047).
            if self.answered_unproven(record, observed, delivering.message)? {
                return Ok(());
            }
            // Said of the window before it is closed.
            let because = self.never_ready(record, &delivering, trust);
            record.delivery.borrow_mut().delivering = None;
            let (this, held) = (Rc::clone(self), Rc::clone(record));
            let closing = begin(&*self.seams.spawn, async move { this.retire(&held).await }).await;
            self.settle_failure(
                delivering,
                &self.unstarted_because(record, &because, &shown),
                false,
            )?;
            closing.await?;
            return Ok(());
        }
        // The human switched the window away from the conversation it was pasted into:
        // that conversation's record says what came of it, the queued one's too.
        if let Some(left) = self.left(record, &delivering)? {
            return self.watch_left(record, delivering, &left).await;
        }
        // A paste that has waited long on a window at work is looked at for a
        // compaction that never ends (`at_work`), whoever's queue has it.
        if self.reads_at_work(record, observed) {
            self.watch_work(record, &delivering).await?;
            let on_its_way = record
                .delivery
                .borrow()
                .delivering
                .as_ref()
                .is_some_and(|now| now.message == delivering.message);
            if !on_its_way {
                return Ok(());
            }
        }
        if delivering.queued {
            return Ok(());
        }
        // The harness's own word, once it has one: its agent has the message.
        if self.took(record) {
            self.queued(record);
            return Ok(());
        }
        // A look that could not read the record says nothing of the paste.
        if observed
            .reading
            .as_deref()
            .is_some_and(Reading::read_failed)
        {
            self.unknown(record, "its record could not be read");
            return Ok(());
        }
        let now = self.now();
        let waited = now - delivering.since;
        let Rest {
            rested,
            turned,
            read_again,
            free,
        } = self.rested(record, observed, self.held(record));
        let at_rest = observed.settled && observed.waiting.is_none();
        let overdue = at_rest && free.is_some_and(|free| now - free > RECONCILE_MS);
        if rested <= self.seams.limits.arrival_ms && !overdue {
            // Only a paste waits in an input box for an Enter: what a harness took
            // over its own channel is reconciled by its record alone, however
            // uncertain its hand-over (Astra's review of 2026-10-20, round 10).
            if waited > ENTER_AGAIN_MS
                && waited <= self.seams.limits.arrival_ms
                && !delivering.entered_again
                && self.pasted(record)
            {
                self.enter_again(record, delivering.message, None, EnterFor::PasteNotSent)
                    .await?;
            }
            return Ok(());
        }
        // What went into the chief's window as its first messages (the role its
        // launch said, the handoff after it) is waited for as a first message is.
        if delivering.chief {
            return Ok(());
        }
        if !self.read_once_more(record, delivering.message).await? {
            return Ok(());
        }
        // A record that holds the message's header in an item the proof cannot match
        // has it, unproven: it is never pasted again (CMT-23).
        if self.arrived_unproven(record, observed, delivering.message)? {
            return Ok(());
        }
        // Nor does a paste go again that is still there for the window: on its way to
        // its record, in its input box, or on its screen (CMT-24).
        if self.paste_still_there(record, delivering.message).await? {
            return Ok(());
        }
        record.delivery.borrow_mut().delivering = None;
        // A paste the harness record never showed after the whole window, the
        // window at rest all of it, did not land: sending it again is how it
        // reaches the reader. (A message the harness queued itself waits for
        // the record, or for the window to close.)
        let because = if overdue && rested <= self.seams.limits.arrival_ms {
            let since = if free == Some(delivering.since) {
                "since it was handed over"
            } else {
                "since the turn that held it ended"
            };
            format!(
                "the harness record never showed it in the {} min {since}",
                RECONCILE_MS / 60_000
            )
        } else if turned {
            format!(
                "the harness record never showed it in the {} s its window was at rest since its last turn",
                self.seams.limits.arrival_ms / 1000
            )
        } else if read_again {
            format!(
                "the harness record never showed it in the {} s its window was at rest since it could be read again",
                self.seams.limits.arrival_ms / 1000
            )
        } else {
            "the harness record never showed it".to_owned()
        };
        let look = self.arrival_look(record, observed, delivering.message, rested);
        self.settle_failure_looked(delivering, &because, true, Some(&look))
    }

    /// Whether the paste of `message`, which the record never showed in its whole wait,
    /// is still there for the window (3.0.7 chief-meeting, CMT-24, T-760's F4: on a loaded
    /// Mac, m-3093 and m-4273 had no record of their paste for 177 s and 196 s, and were
    /// pasted again). It is where what the window's screen shows changed within the last
    /// [`ENTER_AGAIN_QUIET_MS`] (a window that draws is at work, or taking the paste in), and
    /// where its input box holds it: then an Enter is pressed once more, as the hand-over's
    /// is ([`Dispatcher::enter_again`], whose guards keep the human's own words from going
    /// with it). Either way its rest begins again, and nothing is pasted: a paste goes
    /// again only where it is gone from the screen as from the record. Only a paste is
    /// asked of: what a harness took through a channel of its own is its record's. Limit: a
    /// screen that drew nothing since the paste is no proof either way (a stopped program
    /// that has not read it, a TUI that dropped it: `devin_notes_twice`'s stand-in), so a
    /// paste whose window drew it in no box it reads goes again, as before.
    async fn paste_still_there(
        self: &Rc<Self>,
        record: &Rc<Record>,
        message: i64,
    ) -> Result<bool, EngineError> {
        if !self.pasted(record) {
            return Ok(false);
        }
        let (window, pane) = {
            let part = record.window.borrow();
            (part.window.clone(), part.pane.clone())
        };
        let (Some(window), Some(pane)) = (window, pane) else {
            return Ok(false);
        };
        // One look decides it all: no look, or a screen that changed within the last seconds, is
        // a window that waits once more (its rest begins again, and nothing is pasted); a box
        // that holds the paste gets an Enter, on that look; any other box says the paste went.
        let looked = self.look_quietly(&pane).await;
        let after = after_wait(looked.as_ref(), window.harness());
        let on_its_way = record
            .delivery
            .borrow()
            .delivering
            .as_ref()
            .is_some_and(|delivering| delivering.message == message);
        if self.forgotten(record) || !on_its_way {
            return Ok(true);
        }
        let held = matches!(after, AfterWait::EnterAgain(_));
        match after {
            AfterWait::PasteAgain => return Ok(false),
            AfterWait::EnterAgain(_) => {
                if let Ok(look) = looked.clone() {
                    self.enter_again(record, message, Some(look), EnterFor::PasteStillThere)
                        .await?;
                }
            }
            AfterWait::LookAgain | AfterWait::Printing => {}
        }
        let now = self.now();
        if let Some(delivering) = record
            .delivery
            .borrow_mut()
            .delivering
            .as_mut()
            .filter(|delivering| delivering.message == message)
        {
            // A whole wait from now, the half hour's too: the next ask comes no sooner.
            delivering.rested_since = Some(now);
            delivering.free_since = Some(now);
        }
        self.seams.log.warn(&format!(
            "m-{message} was to go again, its record never having shown it: its window {}; it waits once more, and is not pasted again",
            if held {
                "holds it in its input box, and Enter was pressed once more"
            } else if looked.is_err() {
                "could not be looked at"
            } else {
                "printed on its screen within the last seconds"
            }
        ));
        Ok(true)
    }

    /// A look at the window while `delivering` is on its way: the time since the last
    /// one, or since its hand-over, is a pass, the longest of which its retry says.
    fn watched(&self, record: &Record, delivering: &Delivering) {
        let (now, message) = (self.now(), delivering.message);
        let mut part = record.delivery.borrow_mut();
        let watched = part
            .watched
            .filter(|watched| watched.message == message)
            .map_or(
                Watched {
                    message,
                    last: now,
                    longest_pass: now - delivering.since,
                    screen_quiet_ms: None,
                },
                |watched| Watched {
                    last: now,
                    longest_pass: watched.longest_pass.max(now - watched.last),
                    ..watched
                },
            );
        part.watched = Some(watched);
    }

    /// What the looks read of the window as `message` is to go again, which its retry
    /// or failure says (CMT-08): how many of the record's items hold its header and
    /// where the first of them has it, the record's last item, how long the window
    /// rested, the longest pass and how long its screen printed nothing.
    fn arrival_look(
        &self,
        record: &Record,
        observed: &Observed,
        message: i64,
        rested: i64,
    ) -> Value {
        let marker = marker_of(message);
        let items = observed.items();
        let holding: Vec<_> = items
            .iter()
            .filter(|item| item.text.contains(&marker))
            .collect();
        let watched = record
            .delivery
            .borrow()
            .watched
            .filter(|watched| watched.message == message);
        json!({
            "markers": holding.len(),
            "first": holding.first().map(|item| json!({
                "role": item.role,
                "shape": header_shape(&item.text, message),
            })),
            "lastItem": items.last().map(|item| &*item.id),
            "restMs": rested,
            "longestPassMs": watched.map(|watched| watched.longest_pass),
            "screenQuietMs": watched.and_then(|watched| watched.screen_quiet_ms),
        })
    }

    /// Whether `message`, on its way, arrived unproven (3.0.7 chief-meeting, CMT-23): a
    /// user item its window's record was given since its delivery began holds its header, and
    /// the proof (`is_paste_of`) does not take it for its paste. It is then taken for
    /// arrived, never pasted again and never said not to have reached its window: its
    /// shape is logged for filing (`delivery.unproven`), and whoever can act on it is
    /// told once. A human who quoted the header there meanwhile is covered by that note.
    fn arrived_unproven(
        &self,
        record: &Record,
        observed: &Observed,
        message: i64,
    ) -> Result<bool, EngineError> {
        // The harness's own words (a notification, a compaction's summary) are no item
        // the window was given: one that quotes the header proves nothing (T-842's P3).
        let own = |item: &str| {
            observed
                .items()
                .iter()
                .any(|seen| &*seen.id == item && (seen.synthetic || seen.compaction))
        };
        if !self.take_unproven(record.id, message, &own)? {
            return Ok(false);
        }
        record.delivery.borrow_mut().delivering = None;
        Ok(true)
    }

    /// Whether a launch's first message, at the end of its time, arrived unproven by what
    /// its window did (T-1047): the window's record holds an item of the user's written
    /// since the window opened, none of the harness's own, and an answer of its agent's
    /// after it. Muse Code 1.4.14 keeps a long paste as its box's placeholder
    /// (`[Pasted Content 2184 chars]`, its reader takes the words the model was given now),
    /// and the window that answered its brief was closed as one that never showed it, its
    /// answer lost to the chief: a window that took words and answered them is never
    /// failed so, whatever its harness's record keeps of them. It is taken for arrived
    /// unproven as CMT-23's are ([`Dispatcher::take_unproven`]): the item's shape goes to
    /// `delivery.unproven` for filing, and whoever gave the task is told once. The window is
    /// told nothing, as CMT-23's window is: a note pasted into it would begin a turn whose
    /// answer, not the one it gave its brief, would be the task's result. (Limit: words the
    /// human typed into the window before the brief went in, answered, are taken for it; the
    /// requester's note is what says so.) An item whose time does not read, or reads before the window
    /// opened (the conversation a window opened again on), proves nothing. Only a launch's
    /// first message is taken so: a later one the record never showed is pasted again.
    fn answered_unproven(
        &self,
        record: &Record,
        observed: &Observed,
        message: i64,
    ) -> Result<bool, EngineError> {
        let Some(opened) = record.window.borrow().opened_at else {
            return Ok(false);
        };
        let items = observed.items();
        let since_open = |item: &Item| item_ms(item).is_some_and(|at| at >= opened);
        let Some(given) = items.iter().position(|item| {
            item.role == Role::User && !item.synthetic && !item.compaction && since_open(item)
        }) else {
            return Ok(false);
        };
        if !items[given + 1..]
            .iter()
            .any(|item| item.role == Role::Assistant && !item.synthetic)
        {
            return Ok(false);
        }
        let on_its_way = self.seams.ledger.borrow().message(message)?;
        let Some(on_its_way) = on_its_way.filter(|found| found.state == "delivering") else {
            return Ok(false);
        };
        let tell: Vec<NewNote> = self
            .unproven_notes(&on_its_way)?
            .into_iter()
            .filter(|note| note.to != on_its_way.recipient)
            .collect();
        let item = &items[given];
        self.seams.ledger.borrow_mut().confirm_unproven(
            message,
            &item.id,
            &header_shape(&item.text, message),
            &tell,
        )?;
        record.delivery.borrow_mut().delivering = None;
        self.changed();
        Ok(true)
    }

    /// Takes `message`, on its way to `participant`'s window, for arrived, unproven, where
    /// ConsensFlow's copy of the window's conversation holds, since the message's delivery
    /// began, a user's item with its header that is none of the harness's own (`own`, and
    /// no compaction's summary): the look's rule past the arrival window, and the window's
    /// end's (T-842's P3). The shape goes to `delivery.unproven`, and whoever can act is
    /// told once. False where no such item is, or the message is on its way no more.
    pub(crate) fn take_unproven(
        &self,
        participant: i64,
        message: i64,
        own: &dyn Fn(&str) -> bool,
    ) -> Result<bool, EngineError> {
        let found = {
            // Since its delivery began: the hand-over's own time moves with an Enter
            // pressed once more, which admits the paste again (Devin, 2026-10-27). The
            // record keeps it; a start asks the ledger's events.
            let kept = self
                .record(participant)
                .and_then(|record| record.delivery.borrow().begun_at.clone())
                .filter(|(of, _)| *of == message)
                .map(|(_, at)| at);
            let ledger = self.seams.ledger.borrow();
            let begun = match kept {
                Some(at) => Some(at),
                None => ledger.delivery_begun_at(message)?,
            };
            let Some(begun) = begun else {
                return Ok(false);
            };
            ledger
                .copied_items_since(participant, Some(&marker_of(message)), &begun)?
                .into_iter()
                .find(|(item, _)| !own(item))
        };
        let Some((item, text)) = found else {
            return Ok(false);
        };
        let on_its_way = self.seams.ledger.borrow().message(message)?;
        let Some(on_its_way) = on_its_way.filter(|found| found.state == "delivering") else {
            return Ok(false);
        };
        let tell = self.unproven_notes(&on_its_way)?;
        self.seams.ledger.borrow_mut().confirm_unproven(
            message,
            &item,
            &header_shape(&text, message),
            &tell,
        )?;
        self.changed();
        Ok(true)
    }

    /// The notes that say `message` arrived unproven: to its task's requester where that
    /// is another than its recipient; else to the recipient itself where it coordinates,
    /// and reads it there; else to the chief; and to a recipient's own window, which may
    /// not have it, where it is not the chief's and was not told (T-842's P3).
    fn unproven_notes(&self, message: &MessageView) -> Result<Vec<NewNote>, EngineError> {
        let requester = match message.task_number {
            Some(number) => self
                .seams
                .ledger
                .borrow()
                .task(message.project_id, number)?
                .map(|thread| thread.task.requester),
            None => None,
        };
        let to = match requester.filter(|requester| *requester != message.recipient) {
            Some(requester) => requester,
            None if message.recipient_seat().coordinates() => message.recipient.clone(),
            None => self.chief_or_human(message.project_id)?,
        };
        let mut notes = vec![NewNote {
            from: None,
            to: to.clone(),
            task: message.task_number,
            body: format!(
                "m-{id}'s arrival couldn't be proven from the record; it was not pasted again. @{who} can read it with `cf inbox read m-{id}`.",
                id = message.id,
                who = message.recipient,
            ),
        }];
        if !message.recipient_seat().is_chief() && message.recipient != to {
            notes.push(NewNote {
                from: None,
                to: message.recipient.clone(),
                task: message.task_number,
                body: format!(
                    "m-{id}'s arrival couldn't be proven from your window's record; it was not pasted again. Read it with `cf inbox read m-{id}`.",
                    id = message.id,
                ),
            });
        }
        Ok(notes)
    }

    /// Why a launch's first message is given up at the end of its time, its window at
    /// rest: its window never showed it, or, where it was never handed over, was never
    /// ready for it, in words that name what was waited for (T-863): the prompt its
    /// harness's reader knows, where the window has drawn neither it nor a question of
    /// its folder's trust (`trust`), else why its harness last said it was not ready.
    fn never_ready(&self, record: &Record, delivering: &Delivering, trust: Trusting) -> String {
        if delivering.owed.is_none() {
            return "the window never showed its first message".to_owned();
        }
        let sign = self
            .window_of(record)
            .0
            .and_then(|window| window.ready_sign().map(str::to_owned));
        match (sign, &delivering.not_ready) {
            (Some(sign), _) if trust == Trusting::Looking => format!(
                "the window never showed the prompt its first message waits for, \
                 a screen line with \"{sign}\""
            ),
            (_, Some(why)) => format!("the window was never ready for its first message: {why}"),
            // Never asked whether it is ready: it never drew its screen and held still.
            _ => "the window was never ready for its first message: it never came to rest \
                  with its screen drawn"
                .to_owned(),
        }
    }

    /// The conversation the message on its way was pasted into, where the window is on
    /// another now (the human ran `/new` or `/resume` in it, or `/clear`).
    fn left(
        &self,
        record: &Record,
        delivering: &Delivering,
    ) -> Result<Option<String>, EngineError> {
        let Some(pasted) = &delivering.session else {
            return Ok(None);
        };
        let now = self
            .seams
            .ledger
            .borrow()
            .current_conversation(record.id)?
            .and_then(|conversation| conversation.native_session);
        Ok(now.filter(|now| now != pasted).map(|_| pasted.clone()))
    }

    /// The message on its way went into the conversation `left`, which its window
    /// shows no longer: no look at the window reads its record again, and the harness's
    /// word of its own queue was of that conversation. Its record, read with no window
    /// open, confirms it where it shows it; one that has read at rest without it for a
    /// whole arrival window gives it back to its queue, with its attempt, for the
    /// conversation the window shows now (the reviews of 2026-10-18: a paste the
    /// harness had queued was waited for in the new conversation's record, which never
    /// shows it, and everything behind it waited for good). A record that cannot be
    /// read is at rest, with nothing in it, as a look at a window reads one (the review
    /// of c2e29f2d: Devin reads a session it holds no row of as unknown, and a paste into
    /// a conversation the human left before it ran waited for good). One that reads a
    /// turn at work is waited for, but no longer than [`RECONCILE_MS`] of reading the
    /// same: a turn the switch cut, which no end will close. Unless its harness said it
    /// took the paste (`queued`): Devin's `/new` cuts no turn, and runs the paste queued
    /// behind it in the conversation left once the turn ends, however long its step (the
    /// review of 6c8fc595), so its record is waited for as on the window's own path.
    async fn watch_left(
        &self,
        record: &Record,
        delivering: Delivering,
        left: &str,
    ) -> Result<(), EngineError> {
        let reading = self.record_left(record.id, left).await?;
        // The window may have gone, and another message gone on its way, while the
        // record was read: this one is settled no more here.
        let this = |record: &Record| {
            record
                .delivery
                .borrow()
                .delivering
                .as_ref()
                .is_some_and(|now| now.message == delivering.message)
        };
        if !this(record) {
            return Ok(());
        }
        let Some(message) = self.seams.ledger.borrow().message(delivering.message)? else {
            return Ok(());
        };
        if message.state != "delivering" {
            return Ok(());
        }
        let found = match reading.as_deref() {
            Some(Reading::Known(found)) => Some(found),
            _ => None,
        };
        let arrived = found.and_then(|found| {
            arrived_among(
                &found.items,
                arrival_boundary(&message),
                |item| &item.id,
                |item| item.role == Role::User && is_paste_of(&item.text, message.id, None),
            )
        });
        if let Some(arrived) = arrived {
            self.confirm_delivered(&message, &json!({ "item": &*arrived.id }))?;
            record.delivery.borrow_mut().delivering = None;
            self.changed();
            return Ok(());
        }
        let at_rest = found.is_none_or(|found| {
            found.settlement == Settlement::Settled
                || (found.settlement != Settlement::InFlight
                    && found.items.is_empty()
                    && !found.in_flight)
        });
        let items = found.map_or(0, |found| found.items.len());
        let now = self.now();
        let (rested, at_work) = {
            let mut part = record.delivery.borrow_mut();
            let held = part.left_at_work;
            let Some(on_its_way) = part.delivering.as_mut() else {
                return Ok(());
            };
            if at_rest {
                let rested = now - *on_its_way.rested_since.get_or_insert(now);
                part.left_at_work = None;
                (rested, 0)
            } else {
                on_its_way.rested_since = None;
                let since = match held {
                    Some((of, seen, since)) if of == delivering.message && seen == items => since,
                    _ => now,
                };
                part.left_at_work = Some((delivering.message, items, since));
                (0, now - since)
            }
        };
        let because = if rested > self.seams.limits.arrival_ms {
            "its window was switched to another conversation, whose record never showed it"
        } else if at_work > RECONCILE_MS && !delivering.queued {
            "its window was switched to another conversation, whose record read a turn at work, unchanged, and never showed it"
        } else {
            return Ok(());
        };
        record.delivery.borrow_mut().delivering = None;
        self.give_back(delivering.message, because)?;
        self.changed();
        Ok(())
    }

    /// Whether the window takes what it is handed pasted into its input box.
    fn pasted(&self, record: &Record) -> bool {
        matches!(record.window.borrow().input, Input::Pasted { .. })
    }

    /// Whether the window's harness is handed a message once, and never again.
    fn sent_once(&self, record: &Record) -> bool {
        self.window_of(record)
            .0
            .is_some_and(|window| window.sent_once())
    }

    /// The wait of a message handed once to a window whose record alone says whether it arrived
    /// (`Window::sent_once`): it is confirmed by that record whenever the record shows it (the
    /// look before this one asked), and until then it is neither pasted again nor pressed Enter
    /// for. Once the arrival window has passed with no receipt, whoever gave the task is told
    /// once; the message stays on its way, held, as a record that is late is.
    async fn wait_for_receipt(
        self: &Rc<Self>,
        record: &Rc<Record>,
        observed: &Observed,
        delivering: &Delivering,
    ) -> Result<(), EngineError> {
        // A look that could not read the record says nothing of the paste, and the deadline
        // runs all the same: a record that stays unreadable still ends in the one note.
        if observed
            .reading
            .as_deref()
            .is_some_and(Reading::read_failed)
        {
            self.unknown(record, "its record could not be read");
        }
        if self.now() - delivering.since <= self.seams.limits.arrival_ms {
            return Ok(());
        }
        let message = self.seams.ledger.borrow().message(delivering.message)?;
        let Some(message) = message.filter(|found| found.state == "delivering") else {
            return Ok(());
        };
        // A hand-over known to be over (the host's answer, or the end of the window it went
        // into) is held: a whole read in the recipient's inbox receives it from now on, and one
        // kept from before receives it now. A later snapshot or record read is not needed.
        if message.receipt.get("handoffFinished") == Some(&Value::Bool(true))
            && message.receipt.get("receiptHeld") != Some(&Value::Bool(true))
        {
            let hold = self
                .seams
                .ledger
                .borrow_mut()
                .hold_for_receipt(message.id)?;
            self.changed();
            if hold == ReceiptHold::Read {
                // The read it kept received it: it is the record's no more, nothing is told of
                // it, and the next message goes (T-2587).
                let mut part = record.delivery.borrow_mut();
                if part
                    .delivering
                    .as_ref()
                    .is_some_and(|now| now.message == message.id)
                {
                    part.delivering = None;
                }
                drop(part);
                self.handed_into.borrow_mut().remove(&message.id);
                self.seams.log.warn(&format!(
                    "m-{} was read whole in its recipient's inbox while its hand-over was on its way: it is read, and not pasted or entered again",
                    message.id
                ));
                return Ok(());
            }
        }
        if !delivering.receipt_told {
            let told = self.receipt_notes(&message)?;
            {
                let mut ledger = self.seams.ledger.borrow_mut();
                for note in &told {
                    ledger.note(message.project_id, note)?;
                }
            }
            if let Some(delivering) = record
                .delivery
                .borrow_mut()
                .delivering
                .as_mut()
                .filter(|now| now.message == message.id)
            {
                delivering.receipt_told = true;
            }
            // How the paste went, in the host's own numbers, in the warning's last words.
            let how = delivering
                .pasted
                .as_ref()
                .and_then(|pasted| pasted.report.as_ref())
                .map_or_else(String::new, |report| format!(" ({})", report.how_it_went()));
            self.seams.log.warn(&format!(
                "m-{} was handed over once and its window's record never showed it in {} s: it is held, and not pasted or entered again{}",
                message.id,
                self.seams.limits.arrival_ms / 1000,
                how
            ));
            // One look at the window, written to nothing in it, made off this step: what it
            // printed since the paste and whether its box changed, said in the trace. A host
            // that stalls on it holds no delivery.
            if delivering.pasted.is_some() {
                let (this, held, delivering) =
                    (Rc::clone(self), Rc::clone(record), delivering.clone());
                drop(
                    crate::runtime::begin(&*self.seams.spawn, async move {
                        this.look_unseen(&held, &delivering).await;
                    })
                    .await,
                );
            }
            self.changed();
        }
        Ok(())
    }

    /// The one look at the window of a message handed over once that its record never showed
    /// (`delivery.unseen`): a `pane.snapshot`, which writes nothing to the window, traced with
    /// what the paste's report and its licensing look say. A paste without a report (a host
    /// older than it) is traced with what the look says alone. Said again in the log, in fixed
    /// words, what the window printed since.
    async fn look_unseen(&self, record: &Rc<Record>, delivering: &Delivering) {
        let Some(pasted) = &delivering.pasted else {
            return;
        };
        let (window, pane) = self.window_of(record);
        let asked = self.now();
        let snapshot = match &pane {
            Some(pane) => returning(
                self.seams
                    .host
                    .request("pane.snapshot", pane_body_drawn(pane)),
            )
            .await
            .ok(),
            None => None,
        };
        // A project deleted while the look was pending: its purge is done, and nothing is
        // traced or logged for it after.
        if self.forgotten(record) {
            return;
        }
        let count = |name: &str| {
            snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.get(name))
                .and_then(Value::as_u64)
        };
        let printed_since = count("outputRead")
            .zip(pasted.report.as_ref())
            .map(|(read, report)| read.saturating_sub(report.read));
        let box_changed = snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.get("seen"))
            .and_then(Value::as_str)
            .zip(pasted.seen.as_deref())
            .map(|(now, then)| now != then);
        // Whether the box shows on the screen this look reads, not on the one that licensed the
        // paste (T-2630: that one's was copied here): none where this look is no look of it (no
        // answer, a host behind its output, an older host's), where it was answered after a stall
        // (it says what the window did, as `look_recorded` reads it), or where the window it was
        // asked of is not the one there now (closed, or replaced: T-2639). A wall clock stepped
        // back while it was asked leaves its time unknown, and it is no fresh look (T-2644).
        let fresh = (0..=SLOW_READ_MS).contains(&(self.now() - asked))
            && pane.is_some()
            && record.window.borrow().pane == pane;
        let box_shown = snapshot
            .as_ref()
            .filter(|_| fresh)
            .and_then(|snapshot| Look::of(snapshot).ok())
            .zip(window)
            .and_then(|(look, window)| window.shows_box(&look));
        let _ = self.trace_window(
            record,
            WindowEvent::Unseen {
                message: delivering.message,
                printed_since,
                output_quiet_ms: count("outputQuietMs"),
                screen_quiet_ms: count("screenQuietMs"),
                paste_quiet_ms: count("pasteQuietMs"),
                box_changed,
                box_shown,
            },
        );
        let since = match printed_since {
            Some(0) => "nothing since the paste",
            Some(_) => "it printed since the paste",
            None => return,
        };
        self.seams.log.warn(&format!(
            "m-{}'s window, looked at once: {since}",
            delivering.message
        ));
    }

    /// A harness's own end of a turn that its record cannot tie to a message (agy's Stop whose
    /// words match none of the record's messages), and a board message's turn another turn
    /// ended with no result (a line typed in the window while it was at work): nothing is pasted
    /// again, and whoever can act is told once for each (T-1906, round 2; T-2585):
    ///
    /// - a member at work on its own task: the task's requester, of either;
    /// - a chief or a lead, whatever task is its own, and a member with no task of its own: of a
    ///   turn ended with no result nobody (no result rests on that turn, or nothing was lost),
    ///   and of a Stop tied to no message the person, who can see the window. A coordinator is
    ///   never told of its own window: the note would queue behind the turn it tells of.
    pub(crate) fn tell_unmatched_end(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        observed: &Observed,
    ) -> Result<(), EngineError> {
        let (stops, unfinished) = match observed.reading.as_deref() {
            Some(Reading::Known(known)) => (
                known.lines.unmatched_stops.clone(),
                known.lines.ended_without_result.clone(),
            ),
            _ => return Ok(()),
        };
        if stops.is_empty() && unfinished.is_empty() {
            return Ok(());
        }
        let task = self
            .seams
            .ledger
            .borrow()
            .active_task(participant.id, false)?;
        // With no chief in the project, the person has no one to ask to give a task again: the
        // board's cancel and add, or a lead in its terminal, is the way on (leads step 23a).
        let (again, the_task_again) = if project.participants.iter().any(|p| p.seat().is_chief()) {
            (
                "ask your chief to give it again",
                "ask your chief to give the task again",
            )
        } else {
            (
                "cancel it on the board and add it again, or ask a lead in its terminal",
                "cancel the task on the board and add it again, or ask a lead in its terminal",
            )
        };
        let worker_task = !participant.seat().coordinates()
            && task.as_ref().is_some_and(|thread| {
                thread.task.assignee.as_deref() == Some(participant.handle.as_str())
            });
        let own = task
            .as_ref()
            .filter(|_| worker_task)
            .map(|thread| (thread.task.requester.clone(), thread.task.number));
        let who = &participant.handle;
        let recipient_of = |to: &str| {
            project
                .participants
                .iter()
                .find(|each| each.handle == to)
                .map(|each| each.id)
        };
        let mut told_now = false;
        if let Some((to, number)) = &own {
            if let Some(recipient) = recipient_of(to) {
                for message in unfinished {
                    let opening = format!("m-{message} got no result in @{who}'s window");
                    let ending = if to == "human" {
                        format!("What agy answered is in that window. The task cannot finish as it is: {again}.")
                    } else {
                        format!("What agy answered is in the window. The task has no result to finish with: cancel it with `cf task cancel T-{number}` and add it again with `cf task add`, so that it starts in a fresh window.")
                    };
                    let body = format!(
                        "{opening} on T-{number}: a line typed there was answered while the task was at work, and agy runs one turn at a time, so the task's turn is over. {ending}"
                    );
                    told_now |=
                        self.note_once(project.id, recipient, to, Some(*number), &opening, body)?;
                }
            }
        }
        let (to, number) = own
            .clone()
            .map_or(("human".to_owned(), None), |(to, number)| {
                (to, Some(number))
            });
        if let Some(recipient) = recipient_of(&to) {
            for stop in stops {
                // One note for each Stop, ever: the ledger holds the ones told (before a restart
                // too).
                let on = number.map_or_else(String::new, |number| format!(" on T-{number}"));
                let opening = format!(
                    "ConsensFlow cannot tell whether @{who}'s window is still at work{on} (agy's Stop {})",
                    stop_tag(&stop)
                );
                let said =
                    "agy said a turn ended there, in words that match no message of the window";
                let body = match number {
                    Some(number) if to != "human" => format!(
                        "{opening}: {said}. Nothing is pasted again. If the work is not done, cancel the task with `cf task cancel T-{number}` and add it again with `cf task add`, so that it starts in a fresh window."
                    ),
                    Some(_) => format!(
                        "{opening}: {said}. Nothing is pasted again. Open the window: if its work is not done, {the_task_again}."
                    ),
                    None => format!(
                        "{opening}: {said}, so the window reads as at work and is given nothing new. Open the window. If it is at rest, type a line in it (\"go on\" is enough): once agy has answered, ConsensFlow reads it as at rest again."
                    ),
                };
                told_now |= self.note_once(project.id, recipient, &to, number, &opening, body)?;
            }
        }
        if told_now {
            self.changed();
        }
        Ok(())
    }

    /// A note from ConsensFlow to `to` (participant `recipient`), unless one that opens with
    /// `opening` was written to it before. Whether it was written.
    fn note_once(
        &self,
        project: i64,
        recipient: i64,
        to: &str,
        task: Option<i64>,
        opening: &str,
        body: String,
    ) -> Result<bool, EngineError> {
        let told = self
            .seams
            .ledger
            .borrow()
            .newest_own_note(recipient, opening)?
            .is_some();
        if told {
            return Ok(false);
        }
        self.seams.ledger.borrow_mut().note(
            project,
            &NewNote {
                from: None,
                to: to.to_owned(),
                task,
                body,
            },
        )?;
        Ok(true)
    }

    /// The notes that say `message` is held with no receipt: to its task's requester where that
    /// is another than its recipient, else to the chief ([`Dispatcher::unproven_notes`]'s
    /// readers).
    fn receipt_notes(&self, message: &MessageView) -> Result<Vec<NewNote>, EngineError> {
        let task = match message.task_number {
            Some(number) => self
                .seams
                .ledger
                .borrow()
                .task(message.project_id, number)?
                .map(|thread| thread.task),
            None => None,
        };
        let requester = task.as_ref().map(|task| task.requester.clone());
        let to = match requester.filter(|requester| *requester != message.recipient) {
            Some(requester) => requester,
            None => self.chief_or_human(message.project_id)?,
        };
        // A note to the chief's own window would queue behind the very message it tells of: the
        // human is told (T-1989, 26).
        let to = if to == message.recipient && message.recipient_seat().is_chief() {
            "human".to_owned()
        } else {
            to
        };
        // The way on that never pastes twice: the task, called off and added again, begins in a
        // fresh window (a cancel stops the window a task's brief went into). Any other message
        // is received by its recipient's whole read once its hand-over is known to be over: by
        // the host's answer, or by the end of the window it went into (T-2587).
        let own_task = !message.recipient_seat().coordinates()
            && task
                .as_ref()
                .is_some_and(|task| task.assignee.as_deref() == Some(message.recipient.as_str()));
        let finished = message.receipt.get("handoffFinished") == Some(&Value::Bool(true));
        let (id, who) = (message.id, message.recipient.as_str());
        let opening =
            format!("m-{id} was pasted into @{who}'s window once and its record has not shown it");
        let body = match (to == "human", own_task, message.task_number) {
            (false, true, Some(number)) => format!(
                "{opening}; it is held, and is not pasted or entered again. It is confirmed when the record shows it. Look at the window. If the message did not go in, cancel the task with `cf task cancel T-{number}` and add it again with `cf task add`: it starts in a fresh window."
            ),
            (false, _, _) => {
                let unsure = if finished {
                    String::new()
                } else {
                    format!(" ConsensFlow could not confirm that its paste ended: the read is taken once @{who}'s window has been closed and opened again.")
                };
                format!(
                    "{opening}; it is held, and is not pasted or entered again. It is confirmed when the record shows it, or when @{who} reads it whole with `cf inbox read m-{id}`. Until then @{who}'s later messages wait behind it.{unsure}"
                )
            }
            (true, true, Some(number)) => format!(
                "{opening}. ConsensFlow does not paste it again. Open @{who}'s window. If the message waits unsent in its input box, press Enter. If it did not go in, {}.",
                if self.has_chief(message.project_id)? {
                    format!("ask your chief to give T-{number} again")
                } else {
                    format!("cancel T-{number} on the board and add it again, or ask a lead in its terminal")
                }
            ),
            (true, _, _) => {
                let (name, whose) = if message.recipient_seat().is_chief() {
                    ("the chief".to_owned(), "the chief's".to_owned())
                } else {
                    (format!("@{who}"), format!("@{who}'s"))
                };
                let way = if finished {
                    format!(
                        "If it is not there, type a line that asks {name} to run `cf inbox read m-{id}`: once {name} has read it, its later messages follow."
                    )
                } else {
                    format!(
                        "If it is not there, type a line that asks {name} to run `cf inbox read m-{id}`, then close {whose} window and open it again: ConsensFlow could not confirm that its paste into this window ended, and the window's close ends it. {} later messages follow.",
                        upper_first(&whose)
                    )
                };
                format!(
                    "{opening}. ConsensFlow does not paste it again, and {whose} later messages wait behind it. Open {whose} window. If the message waits unsent in its input box, press Enter. {way}"
                )
            }
        };
        Ok(vec![NewNote {
            from: None,
            to,
            task: message.task_number,
            body,
        }])
    }

    /// Whether the window's harness says its agent has the message on its way.
    fn took(&self, record: &Record) -> bool {
        self.window_of(record).0.is_some_and(|window| window.took())
    }

    /// The message on its way is the harness's own queue's from now on.
    fn queued(&self, record: &Record) {
        if let Some(delivering) = record.delivery.borrow_mut().delivering.as_mut() {
            delivering.queued = true;
        }
    }

    /// Whether the window's harness says the message on its way is in a turn it is
    /// in still.
    fn held(&self, record: &Record) -> bool {
        self.window_of(record).0.is_some_and(|window| window.held())
    }

    /// How long the window has been at rest since the message on its way was
    /// handed over, or since its last turn ended: the time its record has had
    /// to show it. A look after one that could not read the window starts the count
    /// again too ([`Dispatcher::unknown`]). A look that finds the window in a turn starts the count
    /// again, whatever the harness does with what came in meanwhile: it may
    /// hold it until it runs it, which is the record's wait, not its failure. A
    /// window waiting on a dialog is in its turn still. One whose harness `held` the
    /// message is in the turn it went into, and the paste is not free: its time
    /// starts again at the first look that finds it held no longer. And whether a
    /// turn was found since the hand-over.
    fn rested(&self, record: &Record, observed: &Observed, held: bool) -> Rest {
        let now = self.now();
        let mut part = record.delivery.borrow_mut();
        let Some(delivering) = part.delivering.as_mut() else {
            return Rest::default();
        };
        if held {
            delivering.rested_since = None;
            delivering.free_since = None;
            delivering.turned = true;
            return Rest {
                rested: 0,
                turned: true,
                read_again: false,
                free: None,
            };
        }
        let free = Some(*delivering.free_since.get_or_insert(now));
        if observed.settled && observed.waiting.is_none() {
            let since = *delivering.rested_since.get_or_insert(now);
            Rest {
                rested: now - since,
                turned: delivering.turned,
                read_again: since != delivering.since,
                free,
            }
        } else {
            delivering.rested_since = None;
            delivering.turned = true;
            Rest {
                rested: 0,
                turned: true,
                read_again: false,
                free,
            }
        }
    }

    /// One more Enter, for a paste its window has not sent: an Enter that
    /// came before the window had read the paste finds nothing to send, and
    /// the text waits in the input, where a second paste would only stack a
    /// copy beside it. Pressed once, and only into a window quiet for a
    /// while; the next look tries again.
    async fn enter_again(
        self: &Rc<Self>,
        record: &Rc<Record>,
        message: i64,
        taken: Option<Look>,
        needs: EnterFor,
    ) -> Result<(), EngineError> {
        let (Some(pane), Some(window)) = ({
            let part = record.window.borrow();
            (part.pane.clone(), part.window.clone())
        }) else {
            return Ok(());
        };
        self.entered_again(record, message, true);
        // A host that cannot say what the window does now says nothing of the paste.
        let look = match taken {
            Some(look) => look,
            None => match self.look_recorded(&pane).await {
                Ok(look) => look,
                Err(_) => {
                    self.entered_again(record, message, false);
                    self.unknown(record, NO_ANSWER);
                    return Ok(());
                }
            },
        };
        // What the human has typed since would go with it: they send both. And the box must
        // hold what the Enter is for, on this look, still for a while.
        let EnterLicence::Go(at) = licence_enter(&look, window.harness(), needs) else {
            self.entered_again(record, message, false);
            return Ok(());
        };
        // Enter sends what waits in the input box: only as the ledger admits the
        // paste now, its project open and nothing of it withdrawn while the screen
        // was looked at (`deliveries`). Withheld, the paste stays in the box, and
        // the next paste into the window empties it first: else it would go in
        // beside it, and its Enter send both (both reviews of 2026-10-20, round 10).
        match self.enter_admitted(record, message)? {
            Enter::Go => {}
            Enter::Withheld => {
                self.entered_again(record, message, false);
                let since = self.seams.ledger.borrow_mut().now();
                let mut part = record.delivery.borrow_mut();
                let carried = part
                    .delivering
                    .as_ref()
                    .filter(|delivering| delivering.message == message)
                    .map(|delivering| delivering.carried.clone())
                    .unwrap_or_default();
                part.uncleared = Some(Uncleared {
                    pane,
                    message,
                    carried,
                    since,
                    unquiet_since: None,
                    unquiet_last: None,
                    unentered: None,
                });
                return Ok(());
            }
            Enter::Arrived => return Ok(()),
        }
        // A key the host did not take (it checks the look again where it writes, and refuses
        // an Enter for a box that changed, output not drawn or a key typed since) is pressed
        // again at the next look's Enter, if any.
        if !self.enter(&pane, &at).await.ok {
            self.entered_again(record, message, false);
            return Ok(());
        }
        self.trace_window(record, WindowEvent::EnterAgain { message })
    }

    /// What became of the paste on its way since the window was last read is not
    /// known: a read of it failed, or came too late to say what it says. The rest the
    /// record has had to show it begins again at the next look that reads the window
    /// at rest.
    /// The daemon's log says so, `why` the read came to nothing, at most once in
    /// [`UNREAD_TOLD_MS`] for a message: which window, which message, and how many
    /// reads came to nothing in how long. Never what the window shows.
    pub(crate) fn unknown(&self, record: &Record, why: &str) {
        let now = self.now();
        let told = {
            let mut part = record.delivery.borrow_mut();
            let Some(delivering) = part.delivering.as_mut() else {
                return;
            };
            delivering.rested_since = None;
            let message = delivering.message;
            let unread = part
                .unread
                .take()
                .filter(|unread| unread.message == message)
                .unwrap_or(Unread {
                    message,
                    first: now,
                    reads: 0,
                    told: None,
                });
            let unread = part.unread.insert(Unread {
                reads: unread.reads + 1,
                ..unread
            });
            if unread.told.is_some_and(|told| now - told < UNREAD_TOLD_MS) {
                return;
            }
            unread.told = Some(now);
            (message, unread.reads, (now - unread.first) / 1000)
        };
        let (message, reads, secs) = told;
        let window = record.window.borrow().pane.as_ref().map_or_else(
            || "a window".to_owned(),
            |pane| format!("the window {}", pane.id),
        );
        self.seams.log.warn(&format!(
            "{window} could not be read ({why}): m-{message} waits, its rest begun again; \
             {reads} reads of it came to nothing in {secs} s"
        ));
    }

    /// The pane host's word on the window now: none where it failed, or came too late
    /// ([`SLOW_READ_MS`]) to say what the window does now.
    /// With `tail`, the screen's last lines too.
    pub(crate) async fn snapshot_now(&self, pane: &Pane, tail: bool) -> Option<Value> {
        let asked = self.now();
        let mut body = json!({ "id": pane.id, "generation": pane.generation });
        if tail {
            body["tail"] = json!(TAIL_LINES);
        }
        // `.catch(() => null)` made a promise of its own to wait on, a turn
        // after the host's answer.
        let snapshot = returning(self.seams.host.request("pane.snapshot", body))
            .await
            .ok()?;
        let in_time = self.now() - asked <= SLOW_READ_MS;
        (in_time && snapshot.get("ok") == Some(&Value::Bool(true))).then_some(snapshot)
    }

    /// Reads the window once more before `message`, which its record never showed,
    /// is pasted again: whether it is to go. The pane host must say at once that no
    /// paste is going in, and the record, read after that, must still not show it:
    /// one that does confirms it. A read that fails or comes late is unknown, and so
    /// is a host still writing a paste: the rest begins again, and nothing goes. So
    /// does a window that is in a turn by then. One no longer on its way is done with.
    async fn read_once_more(
        self: &Rc<Self>,
        record: &Rc<Record>,
        message: i64,
    ) -> Result<bool, EngineError> {
        let (window, pane) = {
            let part = record.window.borrow();
            (part.window.clone(), part.pane.clone())
        };
        let (Some(window), Some(pane)) = (window, pane) else {
            return Ok(true);
        };
        let Some(snapshot) = self.snapshot_now(&pane, true).await else {
            self.unknown(record, NO_ANSWER);
            return Ok(false);
        };
        if let Some(watched) = record
            .delivery
            .borrow_mut()
            .watched
            .as_mut()
            .filter(|watched| watched.message == message)
        {
            watched.screen_quiet_ms = snapshot
                .get(SCREEN_QUIET_MS)
                .and_then(Value::as_f64)
                .map(|quiet| quiet as i64);
        }
        if js::truthy(snapshot.get("pasteInFlight")) {
            self.unknown(record, "its pane host is writing a paste into it still");
            return Ok(false);
        }
        // A window whose harness compacts its conversation is at work, whatever its
        // record says (Pi's says nothing until it is done, T-901): its record has its
        // whole time from the compaction's end, and nothing goes again meanwhile.
        if self.compacting(record, message, &Shown::from_snapshot(&snapshot)) {
            if let Some(delivering) = record.delivery.borrow_mut().delivering.as_mut() {
                delivering.rested_since = None;
                delivering.turned = true;
            }
            self.tell_waits_on_work(record, message)?;
            return Ok(false);
        }
        // A paste the host held while it was slow, written only now: the record has
        // its whole time from then.
        let pasted = snapshot.get("pasteQuietMs").and_then(Value::as_f64);
        if let Some(pasted) = pasted.filter(|&pasted| pasted < self.seams.limits.arrival_ms as f64)
        {
            let written = self.now() - pasted as i64;
            if let Some(delivering) = record.delivery.borrow_mut().delivering.as_mut() {
                delivering.rested_since = Some(written);
            }
            self.seams.log.warn(&format!(
                "the window {} was written a paste {} ms ago, as m-{message} was to go again: \
                 its record has its whole time from then",
                pane.id, pasted as i64
            ));
            return Ok(false);
        }
        let Ok(looked) = returning(window.observe()).await else {
            self.unknown(record, "a look at it failed");
            return Ok(false);
        };
        let on_its_way = record
            .delivery
            .borrow()
            .delivering
            .as_ref()
            .is_some_and(|delivering| delivering.message == message);
        if self.forgotten(record) || !on_its_way {
            return Ok(false);
        }
        if looked.reading.as_deref().is_some_and(Reading::read_failed) {
            self.unknown(record, "its record could not be read");
            return Ok(false);
        }
        if self.confirm_arrival(record, &looked)? {
            return Ok(false);
        }
        if !(looked.settled && looked.waiting.is_none()) {
            if let Some(delivering) = record.delivery.borrow_mut().delivering.as_mut() {
                delivering.rested_since = None;
                delivering.turned = true;
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// Marks whether Enter was pressed again for `message`, while it is the one on its way.
    fn entered_again(&self, record: &Record, message: i64, pressed: bool) {
        if let Some(delivering) = record
            .delivery
            .borrow_mut()
            .delivering
            .as_mut()
            .filter(|delivering| delivering.message == message)
        {
            delivering.entered_again = pressed;
        }
    }
}

/// When an item was written, on the engine's clock, as its harness's record says: its time
/// as ISO text, or as milliseconds. None where it names none that reads.
fn item_ms(item: &Item) -> Option<i64> {
    match item.at.as_ref()? {
        Value::String(at) => time::parse(at),
        Value::Number(ms) => ms.as_i64(),
        _ => None,
    }
}

/// `text` with its first letter in upper case.
fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// A Stop's identity as a note says it: its launch's last eight characters and its line in that
/// launch's events (`launch:line`, as the reader gives it).
fn stop_tag(stop: &str) -> String {
    match stop.rsplit_once(':') {
        Some((launch, line)) => {
            let from = launch.len().saturating_sub(8);
            format!("{}:{line}", launch.get(from..).unwrap_or(launch))
        }
        None => stop.to_owned(),
    }
}
