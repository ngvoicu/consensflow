//! Paced delivery (3.0.7 chief-meeting, CMT-03 to CMT-06): a message is typed into a
//! window only once its turn has ended, read from the harness's own word, and has
//! stayed ended: the owner's word of 2026-10-26 was to wait for the chief to do the
//! work before the next message goes. Each look at a window keeps its rest
//! ([`Dispatcher::note_rest`]): begun at the first look that reads it at rest from a
//! record that was read, and begun again by any look that reads otherwise, a record
//! that could not be read, a delivery on its way, or a new last item of the record. A
//! message goes ([`Dispatcher::paced`]) once that rest has held for the settle
//! ([`Limits::settle_ms`](crate::seams::Limits::settle_ms)) and the pane host says no
//! key of the human's came in that time; a fresh look just before the paste
//! ([`Dispatcher::still_at_rest`]) must read the window at rest on the same last item.
//! Otherwise nothing is typed, no delivery begins and no attempt is spent.
//!
//! - **Unknown is not rest.** A record that could not be read says nothing of the
//!   window, so nothing goes in on it, with a settle or without: an adapter's own
//!   reading may call such a look settled (`record_state`, Claude's `empty`), for its
//!   lane and its turn's end, and the pacing reads the record's kind itself.
//! - **The fallback.** A harness with no word of its own that its window is at rest
//!   (`Window::idle_word`) is read at rest only by its record's turn ended, its screen
//!   quiet and no key of the human's, each for the settle; its lane says so.
//! - **What is spared the settle**, and goes at the first look at rest: a launch's prelude
//!   (the role it says first, and what that displaced: a handoff, a brief, the note that a
//!   turn was cut) and an urgent row (the chief's `cf tell`). Spared the settle, never the
//!   rest nor the fresh look before the paste: a window whose harness says it is at work
//!   is given none of them (T-2690). A launch's first message is handed over by
//!   `hand_first`, which takes a last look of its own (`first_still_at_rest`).
//! - **No settle** (0, the kit's, and `CONSENSFLOW_SETTLE_MS=0`, which turns the pacing
//!   off) is no pacing: the gate asks the pane host nothing and looks no second time, so
//!   every case keeps the calls it was written with; only the rule that unknown is not rest
//!   holds, and a launch's prelude still takes the fresh look (T-2690). Its
//!   `delivery.begun` says no look, as no settle let it go.
//!
//! Limits. The settle shrinks the time in which a turn the window begins by itself (a
//! woken agent, a human's Enter the record shows late) can meet a paste; it cannot end
//! it: a paste can still land as such a turn begins, and the arrival's rules settle it
//! (`arrival`). The human's keys are the pane host's count, written by the app's own
//! terminal: keys typed into the window some other way are not seen.

use std::rc::Rc;
use std::sync::Arc;

use cf_base::js;
use cf_harness::contract::{Input, Observed, Readiness};
use cf_harness::records::Reading;
use cf_proto::ledger::MessageView;
use cf_proto::panes::{HumanInput, SCREEN_QUIET_MS};
use serde_json::{json, Value};

use crate::box_keys::no_look_wait;
use crate::dispatcher::Dispatcher;
use crate::record::Record;
use crate::runtime::returning;
use crate::seams::EngineError;
use crate::windows::{pane_body, Activity};

/// What the lane of a window read at rest by the fallback says, its screen quiet for the
/// settle ([`Dispatcher::fallback_lane`]).
pub(crate) const FALLBACK: &str =
    "at rest by its record and a quiet screen: its harness says nothing of its own";

/// How the pacing's wait for the screen of a window read by the fallback begins, and its lane
/// while it waits.
const SCREEN_CHANGED: &str = "what its screen shows changed within the last ";

/// How the gate's settle wait begins: a window that has just come to rest, which passes by
/// itself in seconds.
const NOT_RESTED: &str = "it has not rested ";

/// Whether `reason`, why a message is held, passes by itself in seconds: the settle of a
/// window that has just come to rest, which a hold is not told in (`tell_if_held_long`).
pub(crate) fn passing(reason: &str) -> bool {
    reason.starts_with(NOT_RESTED)
}

/// What the gate says of the message at the head of a window's queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pace {
    /// It goes now.
    Go,
    /// It waits, for this reason, which the trace and the board's reader of a window's
    /// held message are told (`Dispatcher::held_back`).
    Wait(String),
    /// The window or its participant went while the gate looked: nothing to say.
    Gone,
}

/// What a look read of a window at rest, which every look of its rest reads the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Frontier {
    /// The last item of its record: its id, and whether it was whole.
    last: Option<(Arc<str>, bool)>,
    /// How many items the record held.
    items: usize,
    /// The harness's own word that the window waits at its prompt.
    at_prompt: bool,
}

impl Frontier {
    pub(crate) fn of(observed: &Observed) -> Self {
        let items = observed.items();
        Self {
            last: items
                .last()
                .map(|item| (Arc::clone(&item.id), item.complete)),
            items: items.len(),
            at_prompt: observed.at_prompt,
        }
    }
}

/// The rest a window's looks have read since `since`, on one frontier, the last of
/// them the step's look `look`.
#[derive(Debug, Clone)]
pub(crate) struct Rest {
    since: i64,
    frontier: Frontier,
    look: u64,
}

/// What the look that let a message go read, for the fresh look before its paste to
/// read the same and for its `delivery.begun` to say (CMT-08).
#[derive(Debug, Clone)]
pub(crate) struct Paced {
    message: i64,
    frontier: Frontier,
    rest_ms: i64,
    typed_quiet_ms: Option<i64>,
    screen_quiet_ms: Option<i64>,
    /// How long the pane had printed nothing: not what let it go, said beside the screen's
    /// clock so a window that prints and shows the same is seen as one (T-1083).
    output_quiet_ms: Option<i64>,
    fallback: bool,
    /// Whether its `delivery.begun` says the look: not with no settle, which let it go on
    /// no look of the pacing's own.
    said: bool,
}

impl Paced {
    /// The evidence, as `delivery.begun` says it.
    pub(crate) fn look(&self) -> Value {
        json!({
            "status": if self.fallback { "idle by the fallback" } else { "idle" },
            "atPrompt": self.frontier.at_prompt,
            "lastItem": self.frontier.last.as_ref().map(|(id, _)| &**id),
            "items": self.frontier.items,
            "restMs": self.rest_ms,
            "typedQuietMs": self.typed_quiet_ms,
            "screenQuietMs": self.screen_quiet_ms,
            "outputQuietMs": self.output_quiet_ms,
        })
    }
}

/// Whether a look read the window's record: one not there was read, and holds
/// nothing; one that could not be read says nothing. A window with no record at all
/// is read where its harness says it is at rest and takes words: it has no
/// conversation yet, and nothing failed to be read (an agy window before its first
/// message, T-2606). Every other window with none is at work or starting, and waits.
fn read(observed: &Observed) -> bool {
    match observed.reading.as_deref() {
        Some(reading) => !Reading::read_failed(reading),
        None => observed.settled && observed.takes_words,
    }
}

/// Why a message waits for a window whose harness's live word is that it is at work.
/// Why a message waits while the window's screen lacks bytes the window printed.
const AT_WORK: &str = "its harness says it is at work";

/// Why a message waits for a window whose record could not be read: nothing is typed
/// into it until it can be (CMT-05), and the board says so.
pub(crate) fn unreadable(observed: &Observed) -> String {
    let why = observed
        .reading
        .as_deref()
        .and_then(Reading::reason)
        .unwrap_or("no reading");
    format!("its record cannot be read ({why}): nothing is typed into it until it can be")
}

/// A number of milliseconds the pane host said, none where it said none.
fn ms(snapshot: &Value, field: &str) -> Option<i64> {
    snapshot
        .get(field)
        .and_then(Value::as_f64)
        .map(|ms| ms as i64)
}

impl Dispatcher {
    /// The step's look at a window is the next: its number, for [`Dispatcher::note_rest`].
    pub(crate) fn looked(&self, record: &Record) -> u64 {
        let mut part = record.delivery.borrow_mut();
        part.looks += 1;
        part.looks
    }

    /// Whether the window's harness has a word of its own that it is at rest
    /// (`Window::idle_word`); a closed window has no harness to ask, and is taken as
    /// one that has.
    pub(crate) fn idle_word(&self, record: &Record) -> bool {
        record
            .window
            .borrow()
            .window
            .as_ref()
            .is_none_or(|window| window.idle_word())
    }

    /// The step's look `looked` at an open window: its rest goes on, begins, or ends.
    /// `idle` is the step's: nothing on its way, the harness at rest and not waiting,
    /// its screen drawn. A rest goes on only over looks that follow each other, each
    /// reading the same frontier.
    pub(crate) fn note_rest(&self, record: &Record, observed: &Observed, idle: bool, looked: u64) {
        // The harness's live word that its window is at work outranks a record that has
        // not caught up (Codex's broker).
        let at_work = record
            .window
            .borrow()
            .window
            .as_ref()
            .is_some_and(|window| window.at_work());
        let mut part = record.delivery.borrow_mut();
        if !(idle && read(observed)) || at_work {
            part.rest = None;
            part.unrest = if !read(observed) {
                Some(unreadable(observed))
            } else if at_work {
                Some(AT_WORK.to_owned())
            } else {
                None
            };
            return;
        }
        part.unrest = None;
        let frontier = Frontier::of(observed);
        if let Some(rest) = part
            .rest
            .as_mut()
            .filter(|rest| rest.frontier == frontier && rest.look + 1 == looked)
        {
            rest.look = looked;
            return;
        }
        part.rest = Some(Rest {
            since: self.now(),
            frontier,
            look: looked,
        });
    }

    /// Asks the window's harness its live word again where it has said the window is at
    /// work while the window's record has read its turn over for a whole settle (T-842's
    /// P2: a `turn/completed` Codex's broker never heard held the window at work for
    /// good). No clock decides: the harness's answer is the word from then on. Asked at
    /// most once a settle; never with no settle.
    pub(crate) async fn recheck_if_due(
        self: &Rc<Self>,
        record: &Rc<Record>,
        observed: &Observed,
        idle: bool,
    ) {
        let settle = self.seams.limits.settle_ms;
        let window = record.window.borrow().window.clone();
        let Some(window) = window.filter(|window| window.at_work() && idle && read(observed))
        else {
            record.delivery.borrow_mut().at_work_since = None;
            return;
        };
        let now = self.now();
        let since = *record
            .delivery
            .borrow_mut()
            .at_work_since
            .get_or_insert(now);
        if settle == 0 || now - since < settle {
            return;
        }
        record.delivery.borrow_mut().at_work_since = Some(now);
        returning(window.recheck()).await;
    }

    /// How long the window has read at rest, on the same last item, over looks that
    /// followed each other: none while it has not (`note_rest`).
    pub(crate) fn rested_for(&self, record: &Record) -> Option<i64> {
        record
            .delivery
            .borrow()
            .rest
            .as_ref()
            .map(|rest| self.now() - rest.since)
    }

    /// The rest of a window is over: a look at it failed, or it refused a message for
    /// being at work.
    pub(crate) fn rest_ends(&self, record: &Record) {
        let mut part = record.delivery.borrow_mut();
        part.rest = None;
        part.paced = None;
    }

    /// Whether the window has rested long enough for `message` to be typed into it
    /// now. What a launch put ahead of its queue and an urgent row go at its first
    /// rest; anything else waits for the settle, and for the human's keys to have
    /// been quiet as long. Every message that goes keeps what let it go, for the fresh
    /// look before its paste ([`Dispatcher::still_at_rest`]). A wait says why
    /// (`Pace::Wait`), which the step tells the trace once a reason (T-842's P2).
    pub(crate) async fn paced(
        self: &Rc<Self>,
        record: &Rc<Record>,
        message: &MessageView,
    ) -> Result<Pace, EngineError> {
        record.delivery.borrow_mut().paced = None;
        // What a launch put ahead of its queue and an urgent row are spared the settle,
        // never the rest: a window with none (its harness says it is at work, or its record
        // could not be read) waits, and says why (Calliope's re-check of `a93215905`, T-872;
        // a launch's prelude since T-2690).
        let first = self.put_first(record, message);
        let spared = first || self.urgent_waits(record)?;
        let rest = record.delivery.borrow().rest.clone();
        let Some(rest) = rest else {
            let unrest = record.delivery.borrow().unrest.clone();
            return Ok(Pace::Wait(
                unrest.unwrap_or_else(|| "it has not read at rest yet".to_owned()),
            ));
        };
        let settle = self.seams.limits.settle_ms;
        if settle == 0 && !first {
            return Ok(Pace::Go);
        }
        let rest_ms = self.now() - rest.since;
        // Spared the settle, not the fresh look: what the look before the paste reads is
        // this rest (Calliope's re-check of `a0aecd192`, T-854). A launch's prelude with no
        // settle too, though its `delivery.begun` says no look (T-2690).
        if spared {
            let fallback = record
                .window
                .borrow()
                .window
                .as_ref()
                .is_some_and(|window| !window.idle_word());
            record.delivery.borrow_mut().paced = Some(Paced {
                message: message.id,
                frontier: rest.frontier,
                rest_ms,
                typed_quiet_ms: None,
                screen_quiet_ms: None,
                output_quiet_ms: None,
                fallback,
                said: settle != 0,
            });
            return Ok(Pace::Go);
        }
        let seconds = settle as f64 / 1000.0;
        if rest_ms < settle && !self.seams.limits.settle_from_first_look {
            return Ok(Pace::Wait(format!(
                "{NOT_RESTED}{seconds} s since its last turn"
            )));
        }
        let (window, pane) = {
            let part = record.window.borrow();
            (part.window.clone(), part.pane.clone())
        };
        let (Some(window), Some(pane)) = (window, pane) else {
            return Ok(Pace::Gone);
        };
        // The pane host's word, however long it took: the bound `ready()` gives its own
        // snapshot (the bridge's), so a loaded host holds no message the window is ready
        // for (T-842's P2: the arrival's 5 s bound held every message under load).
        let asked = returning(self.seams.host.request("pane.snapshot", pane_body(&pane)))
            .await
            .ok()
            .filter(|snapshot| snapshot.get("ok") == Some(&Value::Bool(true)));
        if self.forgotten(record) {
            return Ok(Pace::Gone);
        }
        let Some(snapshot) = asked else {
            return Ok(Pace::Wait("its pane host did not answer".to_owned()));
        };
        record.delivery.borrow_mut().input = HumanInput::of(&snapshot);
        let typed_quiet_ms = ms(&snapshot, "typedQuietMs");
        // What the screen shows, not whether the pane prints: a harness can print without
        // end and change nothing a person sees (T-1083).
        let screen_quiet_ms = ms(&snapshot, SCREEN_QUIET_MS);
        // None is a window the human never typed in.
        if typed_quiet_ms.is_some_and(|quiet| quiet < settle) {
            return Ok(Pace::Wait(format!(
                "the human typed in it within the last {seconds} s"
            )));
        }
        let fallback = !window.idle_word();
        if fallback && screen_quiet_ms.is_none_or(|quiet| quiet < settle) {
            return Ok(Pace::Wait(format!(
                "{SCREEN_CHANGED}{seconds} s, and its harness says nothing of its own rest"
            )));
        }
        // A paste the host writes still is no rest of the window's.
        if js::truthy(snapshot.get("pasteInFlight")) {
            return Ok(Pace::Wait("a paste is being written into it".to_owned()));
        }
        record.delivery.borrow_mut().paced = Some(Paced {
            message: message.id,
            frontier: rest.frontier,
            rest_ms,
            typed_quiet_ms,
            screen_quiet_ms,
            output_quiet_ms: ms(&snapshot, "outputQuietMs"),
            fallback,
            said: true,
        });
        Ok(Pace::Go)
    }

    /// The lane `activity` of a window read at rest by the fallback ([`FALLBACK`]) says what
    /// the pacing will find of its screen: a quiet screen only where what it shows has held
    /// still for the settle, as the pane host says (`EngineHost::quiet`, a look that stays out
    /// of the Node traces). Else the window reads at rest by its record, and its lane says its
    /// screen has not held still, which holds a message for it: the lane said a quiet screen
    /// of a Muse window whose screen the pacing found printing for six minutes (T-1081,
    /// T-1083). Any other lane is as it was.
    pub(crate) async fn fallback_lane(&self, record: &Record, activity: Activity) -> Activity {
        if activity.reason.as_deref() != Some(FALLBACK) {
            return activity;
        }
        let settle = self.seams.limits.settle_ms;
        let Some(pane) = record.window.borrow().pane.clone() else {
            return activity;
        };
        let quiet = self.seams.host.quiet(&pane).await.ok().flatten();
        if settle == 0 || quiet.is_some_and(|quiet| quiet >= settle as f64) {
            return activity;
        }
        let seconds = settle as f64 / 1000.0;
        Activity::because(
            activity.state,
            format!("at rest by its record, but {SCREEN_CHANGED}{seconds} s: its harness says nothing of its own, and a message waits for its screen to hold still"),
        )
    }

    /// What a launch put ahead of the window's queue: spared the settle, it goes at the
    /// window's first rest, with the fresh look before its paste (T-2690).
    fn put_first(&self, record: &Record, message: &MessageView) -> bool {
        let prelude = record.delivery.borrow().prelude.clone();
        prelude.is_some_and(|prelude| {
            prelude.replacement == message.id || prelude.displaced == Some(message.id)
        })
    }

    /// An urgent row waits in the window's queue: it goes at the window's first rest, and
    /// so does the head, an urgent row itself or what goes before it, so that the urgent
    /// row is not held back behind a settle (T-842's P3: a member's question goes first).
    /// Spared the settle, not the fresh look before the paste.
    fn urgent_waits(&self, record: &Record) -> Result<bool, EngineError> {
        Ok(self
            .seams
            .ledger
            .borrow()
            .pending(record.id)?
            .iter()
            .any(|waiting| waiting.urgent && waiting.state == "queued"))
    }

    /// The last look before a launch's first message is handed to its window: the one every
    /// other delivery takes ([`Dispatcher::still_at_rest`]), with the rest the look that let it
    /// go read (`frontier`). The window must still read settled, not waiting on a question, not
    /// at work by its harness's word, on the same last item. Its record need not be there: a new
    /// window has none, and its first look asked none.
    /// Where it does not, nothing is handed over, the message stays owed, and the wait says why.
    /// A first message keeps `settled` and not `takes_words`, as its first look does (T-1985).
    pub(crate) async fn first_still_at_rest(
        self: &Rc<Self>,
        record: &Rc<Record>,
        frontier: &Frontier,
    ) -> Result<Option<String>, EngineError> {
        let Some(participant) = self.participant_of(record)? else {
            return Ok(Some("its participant is gone".to_owned()));
        };
        let fresh = self.observe(&participant, record).await;
        let at_work = record
            .window
            .borrow()
            .window
            .as_ref()
            .is_some_and(|window| window.at_work());
        Ok(match fresh {
            Err(_) => Some("a look at it failed as its first message was to go".to_owned()),
            Ok(fresh) if !fresh.settled || fresh.waiting.is_some() => {
                Some("it began a turn as its first message was to go".to_owned())
            }
            Ok(fresh) if Frontier::of(&fresh) != *frontier => {
                Some("its record changed as its first message was to go".to_owned())
            }
            Ok(_) if at_work => Some(String::from(AT_WORK)),
            Ok(_) => None,
        })
    }

    /// The fresh look just before `message`'s paste: the window must read at rest, from
    /// a record that was read, on the last item the look that let it go read, its harness
    /// must not say it is at work, and its input box, where its harness has one it reads,
    /// must hold no words. Where it does not, its rest is over, nothing is handed over,
    /// and the wait says why. Every message the gate let go is looked at so, one spared the
    /// settle too; with no settle, only a launch's prelude (T-2690).
    pub(crate) async fn still_at_rest(
        self: &Rc<Self>,
        record: &Rc<Record>,
        message: i64,
    ) -> Result<Pace, EngineError> {
        let paced = record.delivery.borrow().paced.clone();
        let Some(paced) = paced.filter(|paced| paced.message == message) else {
            return Ok(Pace::Go);
        };
        let Some(participant) = self.participant_of(record)? else {
            return Ok(Pace::Gone);
        };
        let fresh = self.observe(&participant, record).await;
        let (window, pane) = {
            let part = record.window.borrow();
            (part.window.clone(), part.pane.clone())
        };
        // A window that takes pastes is looked at once more as the message is to go: that look, and
        // nothing else, licenses the paste (`box_keys`). Its input box where its harness reads one
        // must hold no words, a paste whose Enter was withheld apart (which the paste empties
        // first), and its screen must show all that the window printed: no look, no paste, and
        // the wait says why.
        let pasted = matches!(record.window.borrow().input, Input::Pasted { .. });
        let looked = match (&pane, pasted) {
            (Some(pane), true) => Some(self.look_recorded(pane).await),
            _ => None,
        };
        // The adapter's readiness of that look, too: the look the paste carries is the one the
        // window's own `ready_on` approved, not an earlier one it has passed since.
        let box_wait = match (&looked, &window, &pane) {
            (Some(Err(no_look)), _, _) => Some(no_look_wait(*no_look)),
            (Some(Ok(look)), Some(window), Some(pane)) => {
                match self.readiness_of_look(record, window, pane, look).await? {
                    Readiness::Ready => None,
                    Readiness::Held(held) => Some(held.sentence().to_owned()),
                    Readiness::Unfit(why) => Some(why),
                }
            }
            _ => None,
        };
        if let Some(Ok(look)) = looked {
            record.delivery.borrow_mut().looked = Some(look);
        }
        if self.forgotten(record) {
            return Ok(Pace::Gone);
        }
        let at_work = window.as_ref().is_some_and(|window| window.at_work());
        let why = match fresh {
            Err(_) => Some("a look at it failed as the message was to go".to_owned()),
            Ok(fresh) if !read(&fresh) => Some(unreadable(&fresh)),
            Ok(fresh) if !fresh.takes_words || fresh.waiting.is_some() => {
                Some("it began a turn as the message was to go".to_owned())
            }
            Ok(fresh) if Frontier::of(&fresh) != paced.frontier => {
                Some("its record changed as the message was to go".to_owned())
            }
            Ok(_) if at_work => Some(AT_WORK.to_owned()),
            Ok(_) => box_wait,
        };
        let Some(why) = why else {
            return Ok(Pace::Go);
        };
        self.rest_ends(record);
        Ok(Pace::Wait(why))
    }

    /// What the look that let `message` go read, for its `delivery.begun`.
    pub(crate) fn paced_look(&self, record: &Record, message: i64) -> Option<Value> {
        record
            .delivery
            .borrow()
            .paced
            .as_ref()
            .filter(|paced| paced.message == message && paced.said)
            .map(Paced::look)
    }
}
