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

use super::input_box;
use crate::contract::{
    Admission, Held, InputBox, Observed, Over, Pane, PaneHost, Question, Readiness, Records,
    Trusts, Window, Work,
};
use crate::records::Options;
use crate::seams::{Services, Time};
use crate::shared::admission::admission;
use crate::shared::directory::real_path;
use crate::shared::input_box::{is_rule, Cursor};
use crate::shared::pane;
use crate::shared::record_state::{record_state, switched_to};
use crate::shared::trust::{DOWN, ENTER};

/// The keys of a payload that name the conversation, in the order they are tried.
pub(super) const ID_KEYS: [&str; 4] = [
    "conversation_id",
    "conversationId",
    "session_id",
    "sessionId",
];

/// What a window that has not said which conversation it shows is held for.
const HOLD: &str = "agy has not said yet which conversation its window shows";

/// What a window resumed on a conversation is held for until its hook has named the one it shows:
/// agy ignores a resume id it does not know and opens another conversation, so the id on the
/// command line is no proof (T-1885, 8).
const HOLD_RESUMED: &str =
    "agy has not said yet whether its window shows the conversation it was resumed on";

/// What a window whose input box holds words that were not sent is held for.
const HOLD_UNSENT: &str = "agy's input box holds words that were not sent";

/// What a window whose pane has drawn nothing is held for.
const STARTING: &str = "agy has not shown its prompt at rest yet";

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

/// The conversation the last event of `text` that names one names: the one the window shows now
/// (a SessionStart says it when a conversation opens, and again for a new one).
pub(super) fn latest_in(text: &str) -> Option<String> {
    text.lines().rev().find_map(conversation_in)
}

/// What agy's folder trust dialog asks (`tests/fixtures/agy/live/trust`): it opens a first start
/// in a folder not in its `trustedWorkspaces`, whatever the permission flag says.
const TRUST_QUESTION: &str = "Do you trust the contents of this project?";

/// The choice of that dialog that says yes, and the one that quits.
const TRUST_YES: &str = "Yes, I trust this folder";
const TRUST_NO: &str = "No, exit";

/// What its footer says at rest, and at work (`live/ok`: `? for shortcuts` and `esc to cancel`).
const REST_SIGN: &str = "? for shortcuts";
const WORK_SIGN: &str = "esc to cancel";

/// The line of a dialog's own footer, which closes it.
const DIALOG_SIGN: &str = "↑/↓ Navigate";

/// The line of a dialog that says what it is about to trust.
const WORKSPACE_SIGN: &str = "Accessing workspace:";

fn shows(screen: &[String], words: &str) -> bool {
    screen.iter().any(|line| line.contains(words))
}

/// Whether `screen` draws `words` as its footer (`live/ok`): the last line drawn, or the line
/// right under a rule across the screen (the input box's lower one; a tail of the screen the
/// engine reads may begin below the rule's row). A line of a conversation that quotes the
/// words, or begins with them, is above the box and is no footer.
fn footer(screen: &[String], words: &str) -> bool {
    let mut rows = screen.iter().filter(|line| !line.trim().is_empty());
    let mut above = rows.next();
    let mut last = above;
    for line in rows {
        if above.is_some_and(|rule| is_rule(rule)) && line.trim_start().starts_with(words) {
            return true;
        }
        above = Some(line);
        last = Some(line);
    }
    last.is_some_and(|line| line.trim_start().starts_with(words))
}

/// Where the trust dialog is on `screen`, where it is the live one: its question on a line of
/// its own, nothing under it but the choices and the dialog's own footer, which is the last
/// line drawn. A dialog quoted above the prompt's rule and footer is a conversation's words.
fn trust_dialog(screen: &[String]) -> Option<usize> {
    let at = screen
        .iter()
        .rposition(|line| line.trim() == TRUST_QUESTION)?;
    let under = &screen[at + 1..];
    if footer(under, REST_SIGN) || footer(under, WORK_SIGN) {
        return None;
    }
    let last = under.iter().rev().find(|line| !line.trim().is_empty())?;
    last.trim_start().starts_with(DIALOG_SIGN).then_some(at)
}

/// The folder the dialog at line `at` says it trusts: the line under `Accessing workspace:`.
fn dialog_folder(screen: &[String], at: usize) -> Option<&str> {
    let mut above = screen[..at]
        .iter()
        .rev()
        .filter(|line| !line.trim().is_empty());
    let folder = above.next()?.trim();
    above
        .next()
        .is_some_and(|line| line.trim() == WORKSPACE_SIGN)
        .then_some(folder)
}

/// That dialog on `screen`, and the key toward yes: Enter where the choice is on yes, Down where
/// it is on the other (`> ` marks the choice). A dialog that does not name one of the
/// `folders` (the window's own) is the human's: no key.
pub(super) fn trust_question(screen: &[String], folders: &[String]) -> Option<Question> {
    let at = trust_dialog(screen)?;
    if !dialog_folder(screen, at).is_some_and(|shown| folders.iter().any(|own| own == shown)) {
        return Some(Question::Unplaced);
    }
    let chosen = |words: &str| {
        screen[at..]
            .iter()
            .any(|line| line.trim_start().starts_with('>') && line.contains(words))
    };
    Some(if chosen(TRUST_YES) {
        Question::Toward(ENTER)
    } else if chosen(TRUST_NO) {
        Question::Toward(DOWN)
    } else {
        Question::Unplaced
    })
}

/// Whether `screen` is agy's prompt at rest.
pub(super) fn at_rest(screen: &[String]) -> bool {
    footer(screen, REST_SIGN) && !footer(screen, WORK_SIGN) && trust_dialog(screen).is_none()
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
    /// Whether the window was resumed on a conversation: its hook must name the one it shows
    /// before anything is pasted ([`HOLD_RESUMED`]).
    resumed: bool,
    /// How long a fresh window has to name its conversation.
    first_message_ms: i64,
    pid: Cell<Option<u32>>,
    /// What a yes to its folder trust question trusts: the project's folder.
    trusts: Trusts,
    /// The folder names its trust dialog may show for the project's folder.
    folders: Vec<String>,
}

impl AgyWindow {
    pub(super) fn new(
        services: &Services,
        session: Option<&str>,
        events: PathBuf,
        first_message_ms: i64,
        directory: &str,
    ) -> Self {
        Self {
            env: services.env.clone(),
            records: Rc::clone(&services.records),
            time: Rc::clone(&services.time),
            session: RefCell::new(session.map(str::to_owned)),
            resumed: session.is_some(),
            events,
            first_message_ms,
            pid: Cell::default(),
            trusts: Trusts {
                folder: directory.to_owned(),
                inside: true,
                servers_above: None,
            },
            folders: {
                let mut folders = vec![directory.to_owned()];
                folders.extend(real_path(directory).ok().filter(|real| real != directory));
                folders
            },
        }
    }

    /// The conversation the latest event of the hooks names: the one the window shows now.
    fn shown(&self) -> Option<String> {
        latest_in(&fs::read_to_string(&self.events).ok()?)
    }

    /// Whether the window shows another conversation than the one it is known on: a resume of
    /// a conversation agy does not know opens a new one, and a new conversation in the window
    /// says its own id.
    fn shows_another(&self) -> Option<String> {
        let known = self.session.borrow().clone()?;
        self.shown().filter(|shown| *shown != known)
    }

    /// Whether the window's conversation is established: a fresh window's is, once it has one;
    /// a resumed window's, once its hook has named the conversation it shows.
    fn identified(&self) -> bool {
        self.session.borrow().is_some() && (!self.resumed || self.named().is_some())
    }

    /// The conversation the hooks have named, if they have.
    fn named(&self) -> Option<String> {
        conversation_in(&fs::read_to_string(&self.events).ok()?)
    }

    /// Whether the window's input box holds words, as its screen draws it now.
    async fn box_holds(&self, host: &dyn PaneHost, pane: &Pane) -> bool {
        crate::shared::input_box::on_screen(host, pane, Harness::Agy).await == Some(InputBox::Holds)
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

    fn trusts(&self) -> Option<&Trusts> {
        Some(&self.trusts)
    }

    fn toward_trust(&self, screen: &[String]) -> Option<Question> {
        trust_question(screen, &self.folders)
    }

    fn names_trust_choices(&self, screen: &[String]) -> bool {
        trust_dialog(screen).is_some() && shows(screen, TRUST_YES) && shows(screen, TRUST_NO)
    }

    fn shows_prompt(&self, screen: &[String]) -> bool {
        at_rest(screen)
    }

    fn ready_sign(&self) -> Option<&str> {
        Some(REST_SIGN)
    }

    fn started(&self) -> Work<'_, Result<Option<String>, String>> {
        Box::pin(async move {
            if !self.resumed && self.session.borrow().is_some() {
                return Ok(None);
            }
            let deadline = self.time.wall_ms() + self.first_message_ms;
            while self.time.wall_ms() < deadline {
                if let Some(named) = self.named() {
                    let known = self.session.borrow().clone();
                    *self.session.borrow_mut() = Some(named.clone());
                    // A resumed window the hook names on the conversation it was resumed on
                    // has nothing new to say; on another it is followed there.
                    return Ok((known.as_deref() != Some(&named)).then_some(named));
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
            if !self.resumed && self.session.borrow().is_some() {
                return None;
            }
            let named = self.named()?;
            let known = self.session.borrow().clone();
            *self.session.borrow_mut() = Some(named.clone());
            Some((known.as_deref() != Some(&named)).then_some(named))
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
            if !self.identified() {
                return Ok(Readiness::Held(Held::Because(HOLD_RESUMED.to_owned())));
            }
            if self.shows_another().is_some() {
                return Ok(Readiness::Held(Held::ShowsAnother));
            }
            let snapshot = pane::snapshot_drawn(host, pane)
                .await
                .map_err(|failed| failed.message)?;
            if snapshot.get("ok") != Some(&Value::Bool(true))
                || js::truthy(snapshot.get("pasteInFlight"))
            {
                return Ok(Readiness::Held(Held::Unsaid));
            }
            let lines: Vec<String> = snapshot
                .get("bottom")
                .and_then(Value::as_array)
                .map(|lines| {
                    lines
                        .iter()
                        .filter_map(|line| line.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            if !lines.is_empty() && !at_rest(&lines) {
                return Ok(Readiness::Held(Held::Because(STARTING.to_owned())));
            }
            // Never paste behind words in the box that were not sent: the human's, or a paste
            // of ConsensFlow's whose Enter did not take (the delivery is reconciled by its own
            // path, which presses it once more).
            if input_box::read(&lines, Cursor::of(snapshot.get("cursor"))) == Some(InputBox::Holds)
            {
                return Ok(Readiness::Held(Held::Unsent));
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
            if !self.identified() {
                return Ok(Admission::Refused {
                    reason: HOLD_RESUMED.to_owned(),
                });
            }
            if self.shows_another().is_some() {
                return Ok(Admission::Refused {
                    reason: "the window shows another conversation".to_owned(),
                });
            }
            if self.box_holds(host, pane).await {
                return Ok(Admission::Refused {
                    reason: HOLD_UNSENT.to_owned(),
                });
            }
            let sent = pane::write_paste(host, pane, &self.body(text), None).await;
            Ok(admission(&sent, "agy refused the paste", false))
        })
    }

    fn observe(&self) -> Work<'_, Result<Observed, String>> {
        Box::pin(async move {
            let session = self.session.borrow().clone().filter(|_| self.identified());
            let Some(session) = session else {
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
            let observed = record_state(reading);
            Ok(match self.shows_another() {
                Some(shown) => switched_to(observed, shown),
                None => observed,
            })
        })
    }

    fn input_box<'a>(
        &'a self,
        host: &'a dyn PaneHost,
        pane: &'a Pane,
    ) -> Work<'a, Option<InputBox>> {
        Box::pin(crate::shared::input_box::on_screen(
            host,
            pane,
            Harness::Agy,
        ))
    }
}

#[cfg(test)]
mod tests;
