//! One message sent to a Codex window's broker: the pane is claimed, then the
//! text is handed to the broker for the thread the message is for, which admits
//! it only while the window's TUI still shows that thread. The broker is the
//! hand-over: a message refused before it, by the pane host (its claim, or its
//! word once the request's connection is up) or at the deadline, is known to have
//! reached nothing, and from it on the broker may have taken the message, so any
//! failure is uncertain and Codex's own record decides; the message is never
//! retried automatically.

use std::cell::Cell;

use cf_base::js;
use cf_proto::codex::{DeliveryCause, DeliveryFailureKind};
use serde_json::{json, Value};

use super::{is_thread, parse, Channel, BODY_LIMIT};
use crate::contract::{Pane, PaneHost, NOT_ADMITTED};
use crate::seams::loopback::Loopback;
use crate::seams::{arm, Time};
use crate::shared::admission::Sent;
use crate::shared::pane::claim;

/// How long the broker has to admit a message, after the pane claim succeeds.
const DEADLINE_MS: i64 = 10_000;
/// Time for the broker to return its verdict after its admission deadline.
const REPLY_GRACE_MS: i64 = 2_000;

/// The largest whole number JavaScript holds exactly.
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

/// Where a message goes and what it is for.
pub struct Target<'a> {
    pub channel: &'a Channel,
    /// The thread the message is for: none until the broker has named it.
    pub thread: Option<&'a str>,
    /// The pane the send is claimed through.
    pub pane: &'a Pane,
    pub host: &'a dyn PaneHost,
}

/// What a send answered (the object `send` returned): what the window's
/// broker did with the message, as far as the channel can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub ok: bool,
    /// Whether the broker took the message: its own word, or a refusal before
    /// the hand-over said so; none where it may have.
    pub admitted: Option<bool>,
    pub error: Option<String>,
    /// `bytesWritten: 0`: nothing reached Codex.
    pub zero_bytes: bool,
    pub cause: Option<String>,
}

impl Answer {
    fn admitted() -> Self {
        Self {
            ok: true,
            admitted: Some(true),
            error: None,
            zero_bytes: false,
            cause: None,
        }
    }

    /// Refused with nothing written (`zeroByteRefusal`).
    fn zero_bytes(error: &str, cause: Option<String>) -> Self {
        Self {
            ok: false,
            admitted: Some(false),
            error: Some(error.to_owned()),
            zero_bytes: true,
            cause,
        }
    }

    /// The deadline came before the message could be handed over.
    fn expired() -> Self {
        Self::zero_bytes("expired", None)
    }

    /// A claim the host refused, in the host's own words: its cause, else its
    /// error, else the claim itself where it is no more than a word.
    fn claim_refused(claimed: &Value) -> Self {
        let word = |name: &str| {
            claimed
                .get(name)
                .filter(|value| !value.is_null())
                .map(|value| js::text(Some(value)).into_owned())
        };
        let cause = word("cause")
            .or_else(|| word("error"))
            .or_else(|| claimed.as_str().map(str::to_owned))
            .unwrap_or_else(|| "claim-refused".to_owned());
        Self::zero_bytes("failed-with-zero-bytes", Some(cause))
    }

    /// The broker may or may not have taken the message.
    fn uncertain(cause: &str) -> Self {
        Self {
            ok: false,
            admitted: None,
            error: Some("uncertain".to_owned()),
            zero_bytes: false,
            cause: Some(cause.to_owned()),
        }
    }

    fn diagnostic(cause: DeliveryCause) -> Self {
        let Ok(encoded) = serde_json::to_string(&cause.sanitized()) else {
            return Self::uncertain("native-queue-admission");
        };
        Self::uncertain(&format!("codex-diagnostic:{encoded}"))
    }

    /// What the broker's reply says of the message: it took it, it refused it
    /// with nothing written, or it says something no verdict says. A refusal
    /// counts whatever the reply's status.
    fn from_reply(status: u16, reply: &Value, elapsed_ms: u64) -> Self {
        let invalid = || {
            Self::diagnostic(DeliveryCause {
                kind: DeliveryFailureKind::InvalidReply,
                method: None,
                code: None,
                elapsed_ms,
                start_code: None,
            })
        };
        let says = |name: &str, flag: bool| reply.get(name) == Some(&Value::Bool(flag));
        if (200..300).contains(&status) && says("ok", true) && says("admitted", true) {
            return Self::admitted();
        }
        let nothing_written = reply.get("bytesWritten").and_then(Value::as_f64) == Some(0.0);
        match reply.get("error") {
            Some(Value::String(error)) if says("admitted", false) && nothing_written => {
                Self::zero_bytes(error, None)
            }
            _ if reply.get("admitted").is_some_and(Value::is_null)
                && reply.get("error").and_then(Value::as_str) == Some("uncertain") =>
            {
                reply
                    .get("cause")
                    .cloned()
                    .and_then(|value| serde_json::from_value::<DeliveryCause>(value).ok())
                    .map_or_else(invalid, Self::diagnostic)
            }
            _ => invalid(),
        }
    }

    /// The answer as an adapter reads a send's (`admission`).
    pub(crate) fn reading(&self) -> Sent {
        Sent {
            ok: self.ok,
            refused: self.admitted == Some(false),
            admitted: self.admitted == Some(true),
            cause: self.cause.clone(),
            error: self.error.clone(),
            paste: None,
        }
    }
}

/// The pane a send can name: an id, and a generation that is a whole number
/// from 1, one JavaScript holds exactly.
fn pane_named(pane: &Pane) -> Result<(), String> {
    if !pane.id.is_empty() && (1..=MAX_SAFE_INTEGER).contains(&pane.generation) {
        Ok(())
    } else {
        Err("codex-queue delivery needs pane {id, generation}".to_owned())
    }
}

/// The thread a message is for, which must be a canonical id.
fn thread_named(thread: Option<&str>) -> Result<&str, String> {
    thread
        .filter(|thread| is_thread(thread))
        .ok_or_else(|| "codex-queue delivery needs a canonical native session UUID".to_owned())
}

/// The connection may open during the reply grace. The grace permits a
/// reply, not a late request: check the deadline before the host's handover.
struct DeadlineHost<'a> {
    host: &'a dyn PaneHost,
    time: &'a dyn Time,
    deadline: i64,
    expired: Cell<bool>,
}

impl PaneHost for DeadlineHost<'_> {
    fn request<'a>(
        &'a self,
        op: &'a str,
        body: Value,
    ) -> crate::contract::Work<'a, Result<Value, crate::contract::HostError>> {
        self.host.request(op, body)
    }

    fn hand_over_to_broker(&self) -> bool {
        if self.time.wall_ms() >= self.deadline {
            self.expired.set(true);
            return false;
        }
        self.host.hand_over_to_broker()
    }
}

/// Sends `text` to the window `target` names: what became of it, or why it
/// could not even be addressed (before the hand-over, nothing was asked of
/// anyone).
pub async fn send(
    time: &dyn Time,
    loopback: &dyn Loopback,
    target: &Target<'_>,
    text: &str,
) -> Result<Answer, String> {
    pane_named(target.pane)?;
    let thread = thread_named(target.thread)?;
    let claimed = claim(target.host, target.pane).await;
    if claimed.get("ok") != Some(&Value::Bool(true)) {
        return Ok(Answer::claim_refused(&claimed));
    }
    // Claim has the pane host's own bound. Its wait must not consume the
    // separate budget in which the broker may admit the message.
    let deadline = time.wall_ms().saturating_add(DEADLINE_MS);
    if deadline <= time.wall_ms() {
        return Ok(Answer::expired());
    }
    let answer = hand_over(time, loopback, target, thread, text, deadline).await;
    if answer.ok && answer.admitted == Some(true) {
        target.host.delivery_reported(target.pane);
    } else if answer.admitted == Some(false) {
        target.host.broker_send_failed();
    } else {
        target.host.send_admission_unknown();
    }
    Ok(answer)
}

/// The text handed to the broker, with what is left of the deadline to be
/// taken in, if the pane host admits it once its connection is up
/// ([`Loopback::hand_over`]): one it does not reached nothing. From the request
/// on the broker may be taking the message, so no failure is an error, and what
/// is not the broker's own word is uncertain.
async fn hand_over(
    time: &dyn Time,
    loopback: &dyn Loopback,
    target: &Target<'_>,
    thread: &str,
    text: &str,
    deadline: i64,
) -> Answer {
    if time.wall_ms() >= deadline {
        return Answer::expired();
    }
    let started = time.monotonic_ms();
    let diagnostic = |kind| {
        Answer::diagnostic(DeliveryCause {
            kind,
            method: None,
            code: None,
            elapsed_ms: u64::try_from(time.monotonic_ms().saturating_sub(started)).unwrap_or(0),
            start_code: None,
        })
    };
    let body = js::stringify(&json!({
        "launchId": target.channel.launch_id,
        "sessionId": thread,
        "text": text,
        "expiresAt": deadline,
    }));
    let Some(request) = target.channel.request("/deliver", Some(body)) else {
        return diagnostic(DeliveryFailureKind::RequestIo);
    };
    let left = u64::try_from(
        deadline
            .saturating_add(REPLY_GRACE_MS)
            .saturating_sub(time.wall_ms())
            .max(1),
    )
    .unwrap_or(1);
    let attempt = arm(time, left);
    let host = DeadlineHost {
        host: target.host,
        time,
        deadline,
        expired: Cell::new(false),
    };
    let mut reply = match attempt.bound(loopback.hand_over(request, &host)).await {
        Some(Ok(reply)) => reply,
        Some(Err(failed)) if failed == NOT_ADMITTED => {
            return if host.expired.get() {
                Answer::expired()
            } else {
                Answer::zero_bytes("failed-with-zero-bytes", Some(failed))
            };
        }
        Some(Err(failed)) if failed == crate::seams::loopback::CONNECT_FAILED => {
            return diagnostic(DeliveryFailureKind::Connect);
        }
        Some(Err(_)) => return diagnostic(DeliveryFailureKind::RequestIo),
        None => return diagnostic(DeliveryFailureKind::RequestTimeout),
    };
    let status = reply.status();
    let bytes = match attempt.bound(reply.body(BODY_LIMIT)).await {
        Some(Ok(bytes)) => bytes,
        Some(Err(_)) => return diagnostic(DeliveryFailureKind::BodyIo),
        None => return diagnostic(DeliveryFailureKind::BodyTimeout),
    };
    // Reading a field of a reply of `null` threw: that is a failure of the
    // transport, where any other reply is the broker's.
    match parse(&bytes) {
        Some(Value::Null) | None => diagnostic(DeliveryFailureKind::InvalidReply),
        Some(reply) => Answer::from_reply(
            status,
            &reply,
            u64::try_from(time.monotonic_ms().saturating_sub(started)).unwrap_or(0),
        ),
    }
}

#[cfg(test)]
mod tests;
