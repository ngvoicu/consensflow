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
        Self {
            ok: reply.get("ok") == Some(&Value::Bool(true)),
            refused: reply.get("admitted") == Some(&Value::Bool(false)),
            cause: text("cause"),
            error: text("error"),
            paste: reply
                .get("paste")
                .and_then(|report| serde_json::from_value(report.clone()).ok()),
        }
    }
}

/// How `sent` reads as a delivery's outcome, `refusal` the sentence of a
/// failure that says none, `queued` whether a success went into the
/// harness's own queue.
pub(crate) fn admission(sent: &Sent, refusal: &str, queued: bool) -> Admission {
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

/// The report of a paste the host wrote with no Enter, the window having drawn nothing of it: only
/// where its code says `unechoed` **and** its report says `enter: unechoed` and `entered: false`.
/// Either without the other is uncertain: the Enter may have gone.
fn unentered(sent: &Sent) -> Option<PasteReport> {
    let paste = sent.paste?;
    (sent.error.as_deref() == Some("unechoed")
        && paste.enter == EnterReason::Unechoed
        && !paste.entered)
        .then_some(paste)
}

#[cfg(test)]
mod tests;
