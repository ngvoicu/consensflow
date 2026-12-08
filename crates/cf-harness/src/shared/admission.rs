//! What a channel's answer to a send says of it: only a refusal before the
//! channel's hand-over (`admitted: false`) says nothing reached the harness.
//! Any other failure may have reached it, so it is uncertain, and the harness's
//! own record decides rather than a blind second send.

use cf_base::js;
use cf_proto::panes::{EnterReason, PasteReport};
use serde_json::Value;

use crate::contract::Admission;

/// A channel's answer to a send, as an adapter reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// `ok: true`.
    pub ok: bool,
    /// `admitted: false`: refused before the hand-over.
    pub refused: bool,
    /// `admitted: true`, a JSON true: the host says it handed the paste over. Only this, with
    /// the rest of its proof, reads a paste as written with no Enter ([`admission`]).
    pub admitted: bool,
    /// The channel's own words for what went wrong, then its code for it.
    pub cause: Option<String>,
    pub error: Option<String>,
    /// How the paste went, as the pane host saw it; none from a channel that is no paste and
    /// from a host older than the report, and none where the report is one this reads not.
    pub paste: Option<PasteReport>,
}

impl Sent {
    /// A channel's answer as JSON reads (`sent?.ok === true`, ...).
    pub(crate) fn from_reply(reply: &Value) -> Self {
        let text = |name: &str| {
            reply
                .get(name)
                .filter(|value| !value.is_null())
                .map(|value| js::text(Some(value)).into_owned())
        };
        let mut sent = Self {
            ok: reply.get("ok") == Some(&Value::Bool(true)),
            refused: reply.get("admitted") == Some(&Value::Bool(false)),
            admitted: reply.get("admitted") == Some(&Value::Bool(true)),
            cause: text("cause"),
            error: text("error"),
            paste: reply
                .get("paste")
                .and_then(|report| serde_json::from_value(report.clone()).ok()),
        };
        // An answer that speaks of a paste left with no Enter is read so only on the host's
        // literal words: `ok` the JSON false, `error` the JSON string `unechoed`, and a report
        // this reads. Anything less (an `ok` missing, null or of another type, a code that is not
        // a string, a report that says `unechoed` and is not one this reads) says neither that it
        // went nor that nothing did: it is uncertain (T-2657 finding 2).
        let speaks = sent.error.as_deref() == Some("unechoed")
            || reply.get("paste").and_then(|report| report.get("enter"))
                == Some(&Value::String("unechoed".to_owned()));
        let proven = reply.get("ok") == Some(&Value::Bool(false))
            && reply.get("error") == Some(&Value::String("unechoed".to_owned()))
            && sent.paste.is_some();
        if speaks && !proven {
            sent.ok = false;
            sent.refused = false;
            sent.admitted = false;
        }
        sent
    }
}

/// How `sent` reads as a delivery's outcome, `refusal` the sentence of a
/// failure that says none, `queued` whether a success went into the
/// harness's own queue.
pub(crate) fn admission(sent: &Sent, refusal: &str, queued: bool) -> Admission {
    // An answer that says the paste got no Enter and also says it went, or that nothing went in,
    // contradicts itself: it may have gone, and is uncertain (T-2654 finding 2).
    if (sent.ok || sent.refused) && says_unechoed(sent) {
        return Admission::Uncertain {
            reason: sent
                .cause
                .clone()
                .or_else(|| sent.error.clone())
                .unwrap_or_else(|| refusal.to_owned()),
            paste: sent.paste,
        };
    }
    if sent.ok {
        return Admission::Admitted {
            queued,
            paste: sent.paste,
        };
    }
    let reason = sent
        .cause
        .clone()
        .or_else(|| sent.error.clone())
        .unwrap_or_else(|| refusal.to_owned());
    if sent.refused {
        // The look that licensed the paste is no longer true of the window (the box changed,
        // output is pending, or the human typed): nothing went in, and the next look decides.
        if matches!(sent.error.as_deref(), Some("look-again" | "unsent-text")) {
            return Admission::LookAgain { reason };
        }
        Admission::Refused { reason }
    } else if let Some(paste) = unentered(sent) {
        Admission::Unentered { reason, paste }
    } else {
        Admission::Uncertain {
            reason,
            paste: sent.paste,
        }
    }
}

/// The report of a paste the host wrote with no Enter, the window having drawn nothing of it. All of
/// it must say so, each word as the host writes it: `admitted: true`, `ok: false`, the code
/// `unechoed`, a report of `enter: unechoed` and `entered: false`, nothing printed after the
/// admission nor while it was written, and `boxChanged: false` (the screen looked at, and the one
/// the paste was admitted on). Anything less, or anything else, is uncertain: the Enter may have
/// gone, or the window drawn the paste (T-2654 finding 2).
fn unentered(sent: &Sent) -> Option<PasteReport> {
    let paste = sent.paste?;
    (sent.admitted
        && !sent.ok
        && sent.error.as_deref() == Some("unechoed")
        && paste.enter == EnterReason::Unechoed
        && !paste.entered
        && paste.printed == 0
        && paste.printed_while_written == 0
        && paste.box_changed == Some(false))
    .then_some(paste)
}

/// Whether any part of `sent` says its paste got no Enter for being undrawn.
fn says_unechoed(sent: &Sent) -> bool {
    sent.error.as_deref() == Some("unechoed")
        || sent
            .paste
            .is_some_and(|paste| paste.enter == EnterReason::Unechoed)
}

#[cfg(test)]
mod tests;
