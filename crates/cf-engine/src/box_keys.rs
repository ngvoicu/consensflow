//! The engine's acts on a window's input box, and the one observation each is licensed by (N17).
//!
//! A delivery decides what it does to the box (paste into it, press an Enter that sends what it
//! holds) on one look at the window ([`cf_harness::Look`]): the pane host's snapshot of its
//! screen's last lines, read whole and current. **Another snapshot may say wait; only a look says
//! go.** The look's `seen` goes with the act and the host checks it again where it writes, with
//! the window's writer held, so a box that changed between the look and the write is refused
//! there and not written to.
//!
//! This is the one place a delivery's Enter goes out ([`Dispatcher::enter`]). `pane.input`'s
//! callers are a dialog's answer, a trust question's and an interrupt's: a test holds the list.

use std::rc::Rc;

use cf_harness::contract::{Held, Input, Pane, Readiness, Window};
use cf_harness::{licence_paste, BoxState, Look, NoLook, PasteLicence, Sent, Unentered, NO_LOOK};
use serde_json::Value;

use crate::arrival::SLOW_READ_MS;
use crate::deliveries::UNENTERED_PASTES;
use crate::dispatcher::Dispatcher;
use crate::record::Record;
use crate::runtime::returning;
use crate::seams::EngineError;
use crate::windows::pane_body_drawn;

/// What a paste waits for after one into the same window got no Enter, for the settle.
pub(crate) const UNENTERED_SETTLING: &str =
    "its last paste got no Enter: the window is given the settle to draw it";

/// What a delivery waits for where it has no look.
pub(crate) fn no_look_wait(no_look: NoLook) -> String {
    no_look.words().to_owned()
}

impl Dispatcher {
    /// What `look` licenses of a paste into `pane`'s window: the human's unsent text, a key of
    /// theirs too young to be drawn, a box that holds words and a stale paste the screen cannot
    /// show hold it ([`licence_paste`]); a paste of ours left in the box (one whose Enter was
    /// withheld, one an interrupt put back) is emptied first, by the key that goes with the paste.
    pub(crate) fn licence_of(
        &self,
        record: &Record,
        pane: &Pane,
        window: &Rc<dyn Window>,
        look: &Look,
    ) -> PasteLicence {
        let Input::Pasted { clear } = record.window.borrow().input else {
            return PasteLicence::Wait(Held::Because(
                "its window takes its messages through a channel".to_owned(),
            ));
        };
        // The mark of this pane: a paste whose Enter was withheld (its box holds it, emptied by the
        // key), or one the window drew nothing of (licensed again only on a screen as it was).
        let mark = record
            .delivery
            .borrow()
            .uncleared
            .clone()
            .filter(|stale| &stale.pane == pane);
        let uncleared = mark.as_ref().is_some_and(|stale| stale.unentered.is_none());
        // When the host said the last paste got no Enter, on the clock that does not step, where
        // the mark is one of that.
        let answered = mark
            .as_ref()
            .and_then(|stale| stale.unentered.as_ref())
            .filter(|unentered| unentered.tries < UNENTERED_PASTES)
            .map(|unentered| unentered.answered);
        let unentered = mark
            .and_then(|stale| stale.unentered)
            .map(|unentered| Unentered {
                at: unentered.at,
                out: unentered.tries >= UNENTERED_PASTES,
            });
        // The person's count of keys at the first look that saw our stop's put-back, kept until
        // the put-back is gone.
        let put_back = window.put_back_by_our_stop();
        let typed_at_put_back = {
            let mut part = record.delivery.borrow_mut();
            if put_back {
                Some(*part.put_back_typed.get_or_insert(look.at().typed))
            } else {
                part.put_back_typed = None;
                None
            }
        };
        let state = BoxState {
            stale_paste: uncleared || window.stale_paste(),
            put_back_by_our_stop: put_back,
            typed_at_put_back,
            enter_needs_echo: window.enter_needs_echo(),
            unentered,
        };
        let licence = licence_paste(look, window.harness(), state, clear);
        // A window that drew nothing of the last paste may only be slow to read it (stopped, or
        // busy after its turn): a paste the look licenses waits the settle from the host's
        // answer, lest the two be drawn together and sent as one. Only a go waits: a screen
        // changed since, a key of the person's or the last of the pastes holds the window for
        // the person at once (T-2654 finding 7). Counted on the clock that does not step, so a
        // wall clock set back holds nothing longer, and one set forward sends nothing early.
        let limits = &self.seams.limits;
        if let (PasteLicence::Go { .. }, Some(answered)) = (&licence, answered) {
            if !limits.settle_from_first_look
                && self.seams.time.monotonic_ms() - answered < limits.settle_ms
            {
                return PasteLicence::Wait(Held::Because(UNENTERED_SETTLING.to_owned()));
            }
        }
        licence
    }

    /// Whether the window of `record` in `pane` may take a delivery now, on one look at it where it
    /// takes pastes: the adapter's readiness of that look, and what the look licenses of a
    /// paste ([`Dispatcher::licence_of`]). No look is a wait for one, never a go; a window with a
    /// channel of its own is given none. The look is kept for the attempt's licence
    /// ([`crate::deliveries::DeliveryPart::looked`]).
    pub(crate) async fn readiness_on_a_look(
        &self,
        record: &Record,
        window: &Rc<dyn Window>,
        pane: &Pane,
    ) -> Result<Readiness, EngineError> {
        let host: &dyn cf_harness::contract::PaneHost = &*self.seams.host;
        let pasted = matches!(record.window.borrow().input, Input::Pasted { .. });
        let looked = if pasted {
            Some(self.look_quietly(pane).await)
        } else {
            None
        };
        let look = looked.as_ref().and_then(|looked| looked.as_ref().ok());
        record.delivery.borrow_mut().looked = look.cloned();
        match (look, &looked) {
            (Some(look), _) => self.readiness_of_look(record, window, pane, look).await,
            (None, looked) => {
                let ready = window
                    .ready_on(host, pane, None)
                    .await
                    .map_err(|error| EngineError::said("not-ready", error))?;
                match (ready, looked) {
                    // What the host said of why there is no look is the wait's words.
                    (Readiness::Held(Held::Because(why)), Some(Err(no_look))) if why == NO_LOOK => {
                        Ok(Readiness::Held(Held::Because(no_look_wait(*no_look))))
                    }
                    (ready, _) => Ok(ready),
                }
            }
        }
    }

    /// Whether `window` may take a paste on `look`: its adapter's readiness of that look, and then
    /// what the look licenses of a paste ([`Dispatcher::licence_of`]). Every look a paste may
    /// carry has passed both, the one the paste is licensed on included: a look taken after the
    /// readiness was asked (the pacing's, as the message is to go) is asked again.
    pub(crate) async fn readiness_of_look(
        &self,
        record: &Record,
        window: &Rc<dyn Window>,
        pane: &Pane,
        look: &Look,
    ) -> Result<Readiness, EngineError> {
        let host: &dyn cf_harness::contract::PaneHost = &*self.seams.host;
        let ready = window
            .ready_on(host, pane, Some(look))
            .await
            .map_err(|error| EngineError::said("not-ready", error))?;
        Ok(match ready {
            Readiness::Ready => match self.licence_of(record, pane, window, look) {
                PasteLicence::Wait(held) => Readiness::Held(held),
                PasteLicence::Go { .. } => Readiness::Ready,
            },
            other => other,
        })
    }

    /// The licence of the look the attempt kept, for the paste of a launch's first message;
    /// none for a window with a channel.
    pub(crate) fn first_licence(
        &self,
        record: &Record,
        window: &Rc<dyn Window>,
        pane: &Pane,
    ) -> Option<PasteLicence> {
        let look = record.delivery.borrow().looked.clone()?;
        Some(self.licence_of(record, pane, window, &look))
    }

    /// A look at `pane` through a request the Node traces hold (a `pane.snapshot` that asks for
    /// the lines): where the old engine asked the host for a snapshot at the point of decision,
    /// that request is the look.
    pub(crate) async fn look_recorded(&self, pane: &Pane) -> Result<Look, NoLook> {
        let asked = self.now();
        let answer: Result<Value, _> = returning(
            self.seams
                .host
                .request("pane.snapshot", pane_body_drawn(pane)),
        )
        .await;
        match answer {
            // An answer that came after a stall says what the window did, not what it does.
            Ok(_) if self.now() - asked > SLOW_READ_MS => Err(NoLook::NoAnswer),
            Ok(answer) => Look::of(&answer),
            Err(_) => Err(NoLook::NoAnswer),
        }
    }

    /// A look at `pane` through the engine's own seam ([`crate::host::EngineHost::look`]), which
    /// the Node traces hold no call of: where the old engine asked the host nothing.
    pub(crate) async fn look_quietly(&self, pane: &Pane) -> Result<Look, NoLook> {
        let asked = self.now();
        let looked = returning(self.seams.host.look(pane)).await;
        // A look that came after a stall says what the window did, not what it does.
        match looked {
            Ok(_) if self.now() - asked > SLOW_READ_MS => Err(NoLook::NoAnswer),
            looked => looked,
        }
    }

    /// An Enter that sends what waits in `pane`'s input box, on the look that licensed it: the
    /// host writes it only if the box on its screen is still the look's, nothing of the output
    /// it read is undrawn, and the human has typed nothing since. A refusal wrote nothing.
    pub(crate) async fn enter(&self, pane: &Pane, at: &cf_harness::At) -> Sent {
        returning(cf_harness::enter(&*self.seams.host, pane, at)).await
    }
}
