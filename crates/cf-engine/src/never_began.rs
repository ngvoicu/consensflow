//! A message its window's record shows and no turn began on (the field bug T-1130). A task
//! is working once its window's record shows its brief (`cf_ledger`'s `receipt`), and
//! every wait of the delivery's is over then (`arrival`): what a window does with what it
//! was given is its turn's to say. A window can keep the words and begin nothing on them:
//! Claude Code puts a message back in its input box when its turn is cut before a word
//! (its record ends on the message), Devin keeps a paste a Stop cancelled in its
//! conversation, Pi resumed on a conversation its quit cut waits at its prompt. Its reader
//! then reads a turn in flight for ever (Claude Code's, Codex's, Pi's) or the window at rest
//! with no answer (Devin's, Muse's), and a turn's end has nothing to take. The board said
//! "working" for an hour while nothing ran, and nobody was told.
//!
//! So the latest message of a working task's that went into a window
//! ([`Dispatcher::latest_message_at`]) is watched until something follows it in the record
//! (an answer, a call, a word of anyone's) or the harness counts work of its own, and is not
//! watched while its window says a turn of its own took it in and has not ended
//! ([`Observed::begun`]: Devin says the message back as its turn takes it, 3000.12 live and
//! 3000.11 just after its word that the turn works, and its model may then think minutes
//! with nothing in the record and its prompt box idle, T-1396, T-1417, T-1423). A message no
//! turn said back is watched as ever. One that
//! has stood alone for a whole arrival window, the window's screen quiet ([`QUIET_MS`]: a
//! harness at work draws, its spinner if nothing else), and no dialog open, is noticed:
//! - **Once**, Enter is pressed into a window that takes pastes. The record has the words:
//!   what it lacks is what sends them, and a window that holds them in its box sends them
//!   (the words the human typed since are never sent with it: the box's `unsent` holds the
//!   key). A harness that takes its messages over a channel of its own is pressed nothing.
//! - **Then**, a whole arrival window more with nothing begun, the task leaves `working`:
//!   ConsensFlow pauses it as a stall ([`Dispatcher::stall`]), and its requester is told
//!   once, in the pause note the board shows too, which message stood alone since when,
//!   what was pressed, and what the window's screen ends with (masked, as any quote of a
//!   screen: [`Shown::after`]). The pause asks the window's stop as any pause does: a window
//!   at rest (Devin's, Muse's) pays it at once and is kept, and `cf task resume` sends its
//!   words into it, where the brief is above them. One read in flight is pressed the stop's
//!   rounds: a Claude Code reads at rest by the engine's own Escape (`by_press`) and is kept;
//!   one that reads in flight still (Codex's, Pi's), running nothing, is relaunched on its
//!   conversation and its task resumed with its brief again, so that it goes on by itself
//!   (`stops`: the stop is ConsensFlow's own, marked on the window, and nothing of a brief
//!   never begun can be lost; a pause of the chief's or the human's never relaunches nor
//!   closes a window, T-1199). A stop paid with no key would keep that window reading in
//!   flight, and no words would go in.
//!
//! Limits. A window whose screen prints while it begins nothing (a status line that redraws
//! by itself) is waited for until its screen is quiet for [`QUIET_MS`] at a look past its
//! wait; a harness hung in a model request that draws its spinner is at work, and is the
//! stop's to settle. What is watched lives in the engine's memory: a restart watches again
//! from its first look. A read of the window that fails says nothing, and nothing is done
//! on it.

use std::rc::Rc;
use std::sync::Arc;

use cf_base::time;
use cf_harness::contract::{Input, Observed};
use cf_harness::records::{Reading, Role};
use cf_harness::{licence_enter, EnterFor, EnterLicence};
use cf_ledger::{ParticipantView, ProjectView};
use cf_proto::trace::WindowEvent;

use crate::delivery_text::header_id;
use crate::dispatcher::Dispatcher;
use crate::record::Record;
use crate::seams::EngineError;
use crate::shown::Shown;

/// How long a window's screen must have printed nothing to be taken for one that began
/// nothing: a harness at work draws within it (Claude Code's, Codex's, Pi's, Devin's and
/// Muse's spinners and timers every second or faster).
pub(crate) const QUIET_MS: f64 = 10_000.0;

/// A message standing alone in a record: its item, and the message by its header.
type Alone = (Arc<str>, Option<i64>);

/// A message of a working task's that its window's record shows with nothing after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unbegun {
    /// The record's item that is the message.
    item: Arc<str>,
    /// The message, by its header.
    message: Option<i64>,
    /// When a look first found it alone, on the engine's clock.
    since: i64,
    /// When its once was spent, and what it came to.
    entered: Option<(i64, Pressed)>,
    /// Its task was paused for it, and its requester told.
    told: bool,
}

/// What the once of a message standing alone came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pressed {
    /// Enter, pressed once more.
    Enter,
    /// None: the window's box held words the human typed and had not sent.
    Unsent,
    /// None: the window's screen was printing.
    Printing,
    /// None: its pane host did not answer in time.
    Unanswered,
    /// None: its harness takes its messages over a channel of its own.
    Channel,
}

impl Pressed {
    /// What a note says of it, `at` when it came.
    fn said(self, at: &str) -> String {
        match self {
            Self::Enter => format!("Enter was pressed once more at {at} UTC"),
            Self::Unsent => format!(
                "no Enter was pressed at {at} UTC, as its box held words the human had not sent"
            ),
            Self::Printing => {
                format!("no Enter was pressed at {at} UTC, as its screen was printing")
            }
            Self::Unanswered => {
                format!("no Enter was pressed at {at} UTC, as its pane host did not answer")
            }
            Self::Channel => "its harness takes no Enter".to_owned(),
        }
    }
}

impl Dispatcher {
    /// A look at a member's window whose turn came to nothing this pass (`turn_end`): the
    /// latest message of its working task, where its record shows nothing after it, is
    /// watched as this module says.
    pub(crate) async fn watch_begun(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        record: &Rc<Record>,
        observed: &Observed,
    ) -> Result<(), EngineError> {
        let Some((item, message)) = self.standing_alone(participant, record, observed)? else {
            *record.never_began.borrow_mut() = None;
            return Ok(());
        };
        let now = self.now();
        let unbegun = {
            let mut part = record.never_began.borrow_mut();
            let kept = part.take().filter(|unbegun| unbegun.item == item);
            part.insert(kept.unwrap_or(Unbegun {
                item,
                message,
                since: now,
                entered: None,
                told: false,
            }))
            .clone()
        };
        if unbegun.told {
            return Ok(());
        }
        let from = unbegun.entered.map_or(unbegun.since, |(at, _)| at);
        if now - from <= self.seams.limits.arrival_ms {
            return Ok(());
        }
        let Some(pane) = record.window.borrow().pane.clone() else {
            return Ok(());
        };
        // The screen's quiet, as the host says it: a look that changes nothing and that the
        // Node traces never held, awaited plainly. A host that cannot say says nothing of it.
        let quiet = self.seams.host.quiet(&pane).await.ok().flatten();
        if !quiet.is_some_and(|quiet| quiet >= QUIET_MS) {
            return Ok(());
        }
        // The window may have moved on while the host answered.
        if record.never_began.borrow().as_ref() != Some(&unbegun) || self.forgotten(record) {
            return Ok(());
        }
        // A paste of ours the window drew nothing of may lie in its box (`deliver`'s unentered
        // mark): the person's to send or clear, whatever else the box holds. The watch spends
        // nothing and pauses nothing while the mark of this window stands (T-2657 finding 1).
        if self.unentered_in(record, &pane) {
            return Ok(());
        }
        let Some((entered, pressed)) = unbegun.entered else {
            // Spent before the host is asked: no other look presses it meanwhile.
            self.spent(record, &unbegun.item, now, Pressed::Unanswered);
            match self.press_begun(record, &unbegun).await? {
                Some(pressed) => self.spent(record, &unbegun.item, now, pressed),
                // The once is not spent: no look came, or the host refused its Enter.
                None => {
                    if let Some(unbegun) = record
                        .never_began
                        .borrow_mut()
                        .as_mut()
                        .filter(|each| each.item == unbegun.item)
                    {
                        unbegun.entered = None;
                    }
                }
            }
            return Ok(());
        };
        // What it shows goes with the note: a snapshot of its screen.
        let Some(snapshot) = self.snapshot_now(&pane, true).await else {
            return Ok(());
        };
        if record.never_began.borrow().as_ref() != Some(&unbegun) || self.forgotten(record) {
            return Ok(());
        }
        if let Some(unbegun) = record.never_began.borrow_mut().as_mut() {
            unbegun.told = true;
        }
        let task = self
            .seams
            .ledger
            .borrow()
            .active_task(participant.id, false)?;
        let Some(thread) = task.filter(|thread| thread.task.state == "working") else {
            return Ok(());
        };
        // When it went in, as the ledger has it: its record's showing of it.
        let sent = match unbegun.message {
            Some(id) => self.seams.ledger.borrow().message(id)?,
            None => None,
        }
        .and_then(|message| message.delivered_at)
        .and_then(|at| time::parse(&at))
        .unwrap_or(unbegun.since);
        let because = never_began(&unbegun, sent, entered, pressed, now);
        let said = Shown::from_snapshot(&snapshot).after(&because);
        self.seams.log.warn(&format!(
            "@{}'s window began no turn on {}: T-{} is paused",
            participant.handle,
            unbegun
                .message
                .map_or_else(|| "its latest message".to_owned(), |id| format!("m-{id}")),
            thread.task.number
        ));
        self.stall(project, &thread.task, &said, &because, None, false)?;
        // The stop this pause asked is ConsensFlow's own: a window that ignores it with
        // nothing running is relaunched on its conversation (`stops`), as a pause's is not.
        let stop = self.seams.ledger.borrow().stop_of(participant.id)?;
        let generation = record
            .window
            .borrow()
            .pane
            .as_ref()
            .map(|pane| pane.generation);
        let stalled = match (stop, unbegun.message, generation) {
            (Some(stop), Some(message), Some(generation)) if stop.task_id == thread.task.id => {
                Some(crate::stops::Stalled {
                    task_id: stop.task_id,
                    number: stop.number,
                    seq: stop.seq,
                    message,
                    item: Arc::clone(&unbegun.item),
                    generation,
                })
            }
            // A message with no header of ours is no delivery to give again: no relaunch.
            _ => None,
        };
        record.window.borrow_mut().stalled = stalled;
        self.changed();
        Ok(())
    }

    /// The item of the latest message of `participant`'s working task that its record
    /// shows with nothing after it, and the message by its header: none where something
    /// follows it (an answer, a call, a word of anyone's), the harness counts work of its
    /// own, its window says a turn of its own took the message in and is open, a dialog
    /// waits, the turn failed, another program shares the record, or the look could not
    /// read it. A message still on its way is the delivery's.
    fn standing_alone(
        &self,
        participant: &ParticipantView,
        record: &Record,
        observed: &Observed,
    ) -> Result<Option<Alone>, EngineError> {
        if participant.seat().coordinates()
            || record.delivery.borrow().delivering.is_some()
            || record.window.borrow().retiring
            || observed.failed
            || observed.shared
            || observed.waiting.is_some()
            || observed.pending().total() > 0
            || observed
                .reading
                .as_deref()
                .is_some_and(Reading::read_failed)
        {
            return Ok(None);
        }
        let task = self
            .seams
            .ledger
            .borrow()
            .active_task(participant.id, false)?;
        let Some(thread) = task.filter(|thread| thread.task.state == "working") else {
            return Ok(None);
        };
        let items = observed.items();
        let replacements = self.seams.ledger.borrow().role_notes_to(participant.id)?;
        let Some(at) = self.latest_message_at(&thread, participant, items, &replacements)? else {
            return Ok(None);
        };
        // What the harness keeps beside a message (an image's sources) is no turn begun.
        if items[at + 1..].iter().any(|item| item.role != Role::Custom) {
            return Ok(None);
        }
        let item = &items[at];
        let message = header_id(&item.text);
        // A message its harness said back as a turn of the window's own took it in has begun,
        // for as long as that turn is open, however quiet its record and its screen (Devin
        // 3000.12, whose model may think minutes with its prompt box idle, T-1396, and says no
        // word of its own on a turn, T-1417). Tied to the message itself, by its header on the
        // window's own launch's log: not to a time, nor to a word an older launch left. One
        // the window never said back is watched as ever.
        if message.is_some_and(|message| observed.begun.contains(&message)) {
            return Ok(None);
        }
        Ok(Some((Arc::clone(&item.id), message)))
    }

    /// The once of `item`, standing alone, spent at `at` on what it came to.
    fn spent(&self, record: &Record, item: &Arc<str>, at: i64, pressed: Pressed) {
        if let Some(unbegun) = record
            .never_began
            .borrow_mut()
            .as_mut()
            .filter(|unbegun| unbegun.item == *item)
        {
            unbegun.entered = Some((at, pressed));
        }
    }

    /// The once of a message standing alone: Enter, into a window that takes pastes, quiet
    /// and holding none of the human's words unsent, on one look at it. A harness that takes its
    /// messages over a channel of its own is pressed nothing, and its once is spent all the
    /// same. No look, or one the host refuses the Enter for (the box changed, output pending,
    /// the human typed): none, and the once is not spent: the next pass looks again.
    async fn press_begun(
        &self,
        record: &Record,
        unbegun: &Unbegun,
    ) -> Result<Option<Pressed>, EngineError> {
        let (pane, window) = {
            let part = record.window.borrow();
            (part.pane.clone(), part.window.clone())
        };
        let pasted = matches!(record.window.borrow().input, Input::Pasted { .. });
        let (Some(pane), Some(window)) = (pane.filter(|_| pasted), window) else {
            return Ok(Some(Pressed::Channel));
        };
        let Ok(look) = self.look_recorded(&pane).await else {
            return Ok(None);
        };
        // What the human typed and has not sent would go with it; and what the screen shows held
        // still, not its output: a window that repaints the same at rest prints all the time
        // (Muse Code after a stopped command, T-1083).
        let at = match licence_enter(&look, window.harness(), EnterFor::TurnNeverBegan) {
            EnterLicence::Go(at) => at,
            EnterLicence::Wait(_) if look.unsent() => return Ok(Some(Pressed::Unsent)),
            EnterLicence::Wait(_) => return Ok(Some(Pressed::Printing)),
        };
        // A paste of ours the window drew nothing of may lie in its box still (`deliver`'s
        // unentered mark): an Enter would send it, and the paste that goes again would be a
        // second copy. No key while the mark of this window stands; the once is not spent, and
        // the next pass looks again (T-2654 finding 1).
        if self.unentered_in(record, &pane) {
            return Ok(None);
        }
        if !self.enter(&pane, &at).await.ok {
            return Ok(None);
        }
        self.seams.log.warn(&format!(
            "the window {} began no turn on {}, which its record shows: Enter was pressed once more",
            pane.id,
            unbegun
                .message
                .map_or_else(|| "its latest message".to_owned(), |id| format!("m-{id}")),
        ));
        if let Some(message) = unbegun.message {
            self.trace_window(record, WindowEvent::EnterAgain { message })?;
        }
        Ok(Some(Pressed::Enter))
    }
}

/// Why a task is paused for a message its window began no turn on: which message, when it
/// went in (`sent`), what was pressed and when, in UTC, as the engine's notes say times.
fn never_began(unbegun: &Unbegun, sent: i64, entered: i64, pressed: Pressed, now: i64) -> String {
    let clock = |at: i64| {
        let at = time::iso(at);
        at.get(11..16).map_or_else(|| at.clone(), str::to_owned)
    };
    let message = unbegun
        .message
        .map_or_else(|| "its latest message".to_owned(), |id| format!("m-{id}"));
    let again = pressed.said(&clock(entered));
    format!(
        "{}{message}: it went in at {} UTC and its record shows it with nothing after it, \
         {again}, and nothing began by {} UTC",
        cf_ledger::NEVER_BEGAN,
        clock(sent),
        clock(now)
    )
}
