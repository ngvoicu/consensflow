//! An agy window: the TUI in a pane, its words pasted, its conversation named by what its
//! SessionStart hook writes down (`cf hook capture`).
//!
//! **What is not proven here** (T-1861 step 1, before a login could run agy): that agy's
//! SessionStart payload carries the conversation's id under one of [`ID_KEYS`] (a fresh window
//! learns its conversation from nothing else: `--conversation` resumes, and agy names no id on
//! its command line), what its screen shows at rest, at work and in a dialog, and how it reads
//! a paste. The window therefore holds until it knows its conversation and its pane has drawn,
//! and pastes as every window does; its record reads as unknown ([`super::record`]) until a
//! signed-in run is recorded.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use cf_base::env::Env;
use cf_base::js;
use cf_base::text::{console_text, window_text};
use cf_proto::agents::Harness;
use serde_json::Value;

use crate::contract::{
    Admission, Held, Observed, Over, Pane, PaneHost, Readiness, Records, Window, Work,
};
use crate::records::Options;
use crate::seams::{Services, Time};
use crate::shared::admission::admission;
use crate::shared::pane;
use crate::shared::record_state::record_state;

/// The keys of a payload that name the conversation, in the order they are tried.
pub(super) const ID_KEYS: [&str; 4] = [
    "conversation_id",
    "conversationId",
    "session_id",
    "sessionId",
];

/// What a window that has not said which conversation it shows is held for.
const HOLD: &str = "agy has not said yet which conversation its window shows";

/// What a window whose pane has drawn nothing is held for.
const STARTING: &str = "agy has not drawn its window yet";

/// How often a window that names no conversation yet is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(250);

/// The conversation the events `text` (the hook's file) name first, at the top of a line or in
/// its payload.
pub(super) fn conversation_in(text: &str) -> Option<String> {
    let named = |object: &Value| {
        ID_KEYS.iter().find_map(|key| {
            object
                .get(*key)
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
        })
    };
    text.lines().find_map(|line| {
        let line: Value = serde_json::from_str(line).ok()?;
        named(&line).or_else(|| named(line.get("payload")?))
    })
}

/// An agy window, and what the engine told it of itself.
pub(super) struct AgyWindow {
    env: Env,
    records: Rc<dyn Records>,
    time: Rc<dyn Time>,
    /// The conversation the window shows: its launch's, or the one its hook named.
    session: RefCell<Option<String>>,
    /// Where its hooks write the events agy sends.
    events: PathBuf,
    /// How long a fresh window has to name its conversation.
    first_message_ms: i64,
    pid: Cell<Option<u32>>,
}

impl AgyWindow {
    pub(super) fn new(
        services: &Services,
        session: Option<&str>,
        events: PathBuf,
        first_message_ms: i64,
    ) -> Self {
        Self {
            env: services.env.clone(),
            records: Rc::clone(&services.records),
            time: Rc::clone(&services.time),
            session: RefCell::new(session.map(str::to_owned)),
            events,
            first_message_ms,
            pid: Cell::default(),
        }
    }

    /// The conversation the hooks have named, if they have.
    fn named(&self) -> Option<String> {
        conversation_in(&fs::read_to_string(&self.events).ok()?)
    }

    fn body(&self, text: &str) -> String {
        if self.env.on_windows() {
            console_text(&window_text(text))
        } else {
            window_text(text)
        }
    }
}

impl Window for AgyWindow {
    fn opened(&self, pid: Option<u32>) {
        if pid.is_some() {
            self.pid.set(pid);
        }
    }

    fn follow(&self, session: &str) {
        *self.session.borrow_mut() = Some(session.to_owned());
    }

    fn started(&self) -> Work<'_, Result<Option<String>, String>> {
        Box::pin(async move {
            if self.session.borrow().is_some() {
                return Ok(None);
            }
            let deadline = self.time.wall_ms() + self.first_message_ms;
            while self.time.wall_ms() < deadline {
                if let Some(session) = self.named() {
                    *self.session.borrow_mut() = Some(session.clone());
                    return Ok(Some(session));
                }
                self.time.sleep(LOOK_EVERY).await;
            }
            Err(
                "agy never said which conversation it opened (its SessionStart hook wrote none)"
                    .to_owned(),
            )
        })
    }

    fn came_up(&self) -> Work<'_, Option<Option<String>>> {
        Box::pin(async move {
            if self.session.borrow().is_some() {
                return None;
            }
            let session = self.named()?;
            *self.session.borrow_mut() = Some(session.clone());
            Some(Some(session))
        })
    }

    fn ready<'a>(
        &'a self,
        host: &'a dyn PaneHost,
        pane: &'a Pane,
    ) -> Work<'a, Result<Readiness, String>> {
        Box::pin(async move {
            if self.session.borrow().is_none() {
                return Ok(Readiness::Held(Held::Because(HOLD.to_owned())));
            }
            let snapshot = pane::snapshot_drawn(host, pane)
                .await
                .map_err(|failed| failed.message)?;
            if snapshot.get("ok") != Some(&Value::Bool(true))
                || js::truthy(snapshot.get("pasteInFlight"))
            {
                return Ok(Readiness::Held(Held::Unsaid));
            }
            let drawn = snapshot
                .get("bottom")
                .and_then(Value::as_array)
                .is_some_and(|lines| {
                    lines
                        .iter()
                        .any(|line| line.as_str().is_some_and(|l| !l.trim().is_empty()))
                });
            if !drawn {
                return Ok(Readiness::Held(Held::Because(STARTING.to_owned())));
            }
            Ok(Readiness::Ready)
        })
    }

    fn deliver<'a>(
        &'a self,
        host: &'a dyn PaneHost,
        pane: &'a Pane,
        text: &'a str,
    ) -> Work<'a, Result<Admission, String>> {
        Box::pin(async move {
            if self.session.borrow().is_none() {
                return Ok(Admission::Refused {
                    reason: HOLD.to_owned(),
                });
            }
            let sent = pane::write_paste(host, pane, &self.body(text), None).await;
            Ok(admission(&sent, "agy refused the paste", false))
        })
    }

    fn observe(&self) -> Work<'_, Result<Observed, String>> {
        Box::pin(async move {
            let Some(session) = self.session.borrow().clone() else {
                return Ok(Observed {
                    reading: None,
                    settled: false,
                    over: Over::No,
                    waiting: None,
                    failed: false,
                    quota: None,
                    switched: None,
                    unnamed: false,
                    took_back: false,
                    at_prompt: false,
                    shared: false,
                    begun: Vec::new(),
                });
            };
            let reading = self
                .records
                .look(Harness::Agy, &session, &Options::default())
                .await;
            Ok(record_state(reading))
        })
    }
}

#[cfg(test)]
mod tests;
