//! An agy window: the TUI in a pane, its words pasted, its conversation named by what its hooks
//! write down (`cf hook capture`).
//!
//! **A window opens on no prompt of ConsensFlow's** (T-2606). agy makes a fresh window's
//! conversation at its first message and names it to no one before: until then the window reads
//! as a conversation with nothing in it, at rest and taking words, and once a paste was handed in
//! it is at work on its first message until the first event of its hooks names the conversation
//! agy made ([`Window::began`]), which the engine binds in place. A resumed window is known at
//! once (its plan checked agy kept the transcript, and marked where the launch began): its turns
//! are history and it is at rest; the first event of its first message names the conversation
//! that message went into, and another than its own is followed ([`Held::ShowsAnother`]).
//!
//! **agy's own record decides** (T-1906): its transcript and its hooks say whether the window is
//! at work, whether a message arrived and whether a turn ended ([`super::record`]); the screen is
//! read for two things only: agy's folder trust dialog, on a fresh window before its box is
//! drawn, and whether its input box has been drawn at all, before any window's first paste. agy
//! drops what is pasted before its box is there (T-2495). Its delivery is one paste and one
//! Enter ([`Window::sent_once`]): the box's words are never read, and a paste the record never
//! showed is held, not sent again. A paste agy drew nothing of gets no Enter
//! ([`Window::enter_needs_echo`]): it was not handed over, and is pasted again with no key before
//! it, only on a screen as it was when it went in.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use cf_base::env::Env;
use cf_base::text::{console_text, window_text};
use cf_proto::agents::Harness;
use cf_proto::panes::HumanInput;
use serde_json::Value;

use super::record::board_message;
use crate::contract::{
    Admission, Held, Observed, Over, Pane, PaneHost, Question, Readiness, Records, Trusts, Window,
    Work,
};
use crate::records::{Options, Reading, Role};
use crate::seams::Services;
use crate::shared::admission::admission;
use crate::shared::directory::real_path;
use crate::shared::look::{Look, PasteLicence, NO_LOOK};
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

/// What a window is held for until its input box has been drawn.
const HOLD_UNDRAWN: &str = "agy has not drawn its input box yet";

/// What agy draws under its input box, at rest and at work (1.5.13, 1.5.20).
const BOX_FOOTERS: [&str; 2] = [REST_FOOTER, "esc to cancel"];

/// The footer agy draws under its input box at rest, where a paste and its Enter are a message.
const REST_FOOTER: &str = "? for shortcuts";

/// Whether the last thing `screen` shows is agy's input box: the footer under it, at rest or at
/// work, with no line of a dialog below. A line under the footer that is no dialog's is a passing
/// hint and holds nothing (a harness draws one there: Claude Code 2.1.335's "Image in clipboard ·
/// ctrl+v to paste", T-2542); a dialog drawn under the footer is the last thing shown, and an
/// Enter would answer it.
fn shows_box(screen: &[String]) -> bool {
    box_footer(screen).is_some()
}

/// [`shows_box`], at rest: the footer drawn last is the one of a box that takes a message
/// (T-2630: the footer of a turn at work was read as the box shown).
fn shows_box_at_rest(screen: &[String]) -> bool {
    box_footer(screen).is_some_and(|footer| footer.trim_start().starts_with(REST_FOOTER))
}

/// The footer under agy's input box drawn last on `screen`, where no dialog is drawn under it.
fn box_footer(screen: &[String]) -> Option<&String> {
    let footer = screen.iter().rposition(|line| {
        BOX_FOOTERS
            .iter()
            .any(|footer| line.trim_start().starts_with(footer))
    })?;
    (!screen[footer + 1..].iter().any(|line| of_a_dialog(line))).then(|| &screen[footer])
}

/// Whether `line` is a dialog's: a choice its cursor marks (`> `), or the dialog's own footer.
fn of_a_dialog(line: &str) -> bool {
    line.trim_start().starts_with('>') || line.contains(DIALOG_SIGN)
}

/// The conversation the events `text` (the hook's file) name first, at the top of a line or in
/// its payload.
pub(super) fn conversation_in(text: &str) -> Option<String> {
    let named = |object: &Value| {
        ID_KEYS.iter().find_map(|key| {
            let id = object
                .get(*key)
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())?;
            let root = object
                .get("rootConversationId")
                .or_else(|| object.get("root_conversation_id"))
                .and_then(Value::as_str)
                .filter(|root| !root.is_empty());
            // A child agent writes hooks into the same launch's events file. Its activity
            // does not change the conversation shown in the window.
            if root.is_some_and(|root| root != id) {
                return None;
            }
            Some(id.to_owned())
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

/// The line of a dialog's own footer, which closes it.
const DIALOG_SIGN: &str = "↑/↓ Navigate";

/// The line of a dialog that says what it is about to trust.
const WORKSPACE_SIGN: &str = "Accessing workspace:";

fn shows(screen: &[String], words: &str) -> bool {
    screen.iter().any(|line| line.contains(words))
}

/// The folder names agy's trust dialog may show for the project's folder `directory`: the folder
/// as named and its real path. Asks the disk, so a launch asks it off the engine's thread.
pub(super) fn trust_folders(directory: &str) -> Vec<String> {
    let mut folders = vec![directory.to_owned()];
    folders.extend(real_path(directory).ok().filter(|real| real != directory));
    folders
}

/// Where the trust dialog is on `screen`, where it is the live one: its question on a line of
/// its own, nothing under it but the choices and the dialog's own footer, which is the last
/// line drawn. It is read only before a conversation exists ([`AgyWindow::before_conversation`]),
/// so a dialog a conversation quotes is never taken for it.
fn trust_dialog(screen: &[String]) -> Option<usize> {
    let at = screen
        .iter()
        .rposition(|line| line.trim() == TRUST_QUESTION)?;
    let under = &screen[at + 1..];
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

/// An agy window, and what the engine told it of itself.
pub(super) struct AgyWindow {
    env: Env,
    records: Rc<dyn Records>,
    /// The conversation the window shows: the one it was resumed on, or the one agy made at its
    /// first message once the engine bound it; none before that.
    session: RefCell<Option<String>>,
    /// Where its hooks write the events agy sends.
    events: PathBuf,
    /// Whether the window was resumed on a conversation: it opens on it, and no conversation is
    /// made at its first message.
    resumed: bool,
    /// Whether the window's input box has been drawn once.
    drawn: Cell<bool>,
    /// Whether a message was handed in while the window had no conversation: agy makes one for
    /// it, and the window is at work on it until then.
    handed: Cell<bool>,
    pid: Cell<Option<u32>>,
    /// What a yes to its folder trust question trusts: the project's folder.
    trusts: Trusts,
    /// The folder names its trust dialog may show for the project's folder.
    folders: Vec<String>,
    /// What the host said of the human's input at the last readiness, for the trace.
    input: RefCell<Option<HumanInput>>,
}

impl AgyWindow {
    pub(super) fn new(
        services: &Services,
        session: Option<&str>,
        events: PathBuf,
        directory: &str,
        folders: Vec<String>,
    ) -> Self {
        Self {
            env: services.env.clone(),
            records: Rc::clone(&services.records),
            session: RefCell::new(session.map(str::to_owned)),
            resumed: session.is_some(),
            events,
            drawn: Cell::default(),
            handed: Cell::default(),
            pid: Cell::default(),
            input: RefCell::new(None),
            trusts: Trusts {
                folder: directory.to_owned(),
                inside: true,
                servers_above: None,
            },
            folders,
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

    /// The conversation the hooks have named, if they have.
    fn named(&self) -> Option<String> {
        conversation_in(&fs::read_to_string(&self.events).ok()?)
    }

    /// Whether the window may still be asked to trust its folder: a fresh launch (a resume's
    /// screen restores a conversation's own output) that has neither drawn its input box nor had
    /// a conversation named by its hooks. The only time its screen is read for the dialog: agy
    /// asks to trust the folder before its box is up (T-1929, 6).
    fn before_conversation(&self) -> bool {
        !self.resumed && !self.drawn.get() && self.named().is_none()
    }

    /// Whether the record of `session` holds the board message `text` is, as a user's message.
    async fn record_holds(&self, session: &str, text: &str) -> bool {
        let Some(message) = board_message(text) else {
            return false;
        };
        let reading = self
            .records
            .look(Harness::Agy, session, &Options::default())
            .await;
        match &*reading {
            Reading::Known(record) => record
                .items
                .iter()
                .any(|item| item.role == Role::User && board_message(&item.text) == Some(message)),
            _ => false,
        }
    }

    fn body(&self, text: &str) -> String {
        if self.env.on_windows() {
            console_text(&window_text(text))
        } else {
            window_text(text)
        }
    }
}

/// What a window with no conversation yet reads as: no record, and at rest taking words unless
/// it is at work on its first message.
fn with_no_conversation(at_work: bool) -> Observed {
    Observed {
        reading: None,
        settled: !at_work,
        takes_words: !at_work,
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
        self.before_conversation()
            .then(|| trust_question(screen, &self.folders))
            .flatten()
    }

    fn names_trust_choices(&self, screen: &[String]) -> bool {
        self.before_conversation()
            && trust_dialog(screen).is_some()
            && shows(screen, TRUST_YES)
            && shows(screen, TRUST_NO)
    }

    /// The window is past what it asks as it starts once its input box is drawn (the same read
    /// as the paste's gate), or once its hooks named a conversation.
    fn shows_prompt(&self, screen: &[String]) -> bool {
        if self.drawn.get() || self.named().is_some() {
            return true;
        }
        let drawn = shows_box(screen);
        if drawn {
            self.drawn.set(true);
        }
        drawn
    }

    fn harness(&self) -> Harness {
        Harness::Agy
    }

    fn sent_once(&self) -> bool {
        true
    }

    /// agy threw away a paste it drew nothing of and its Enter fell on an empty box (T-2630:
    /// m-22710, m-22790): its pastes ask the host for no Enter where it draws nothing of them.
    fn enter_needs_echo(&self) -> bool {
        true
    }

    /// No conversation is waited for: a fresh window has none before its first message, and a
    /// resumed one is on its own.
    fn started(&self) -> Work<'_, Result<Option<String>, String>> {
        Box::pin(async { Ok(None) })
    }

    /// The conversation agy made at a fresh window's first message: the first event of the
    /// launch's hooks that names one, until the engine has bound and followed it.
    fn began(&self) -> Option<String> {
        if self.resumed || self.session.borrow().is_some() {
            return None;
        }
        self.named()
    }

    fn ready_on<'a>(
        &'a self,
        _host: &'a dyn PaneHost,
        _pane: &'a Pane,
        look: Option<&'a Look>,
    ) -> Work<'a, Result<Readiness, String>> {
        Box::pin(async move {
            self.input.replace(None);
            if self.shows_another().is_some() {
                return Ok(Readiness::Held(Held::ShowsAnother));
            }
            let Some(look) = look else {
                return Ok(Readiness::Held(Held::Because(NO_LOOK.to_owned())));
            };
            self.input.replace(look.human_input());
            // No paste of the host's is on its way. The window has drawn its input box at least
            // once, fresh or resumed: agy drops what is pasted before. Nothing else of the screen
            // is read: the record says whether the window is at work.
            if look.paste_in_flight() {
                return Ok(Readiness::Held(Held::Unsaid));
            }
            if !self.drawn.get() {
                if !shows_box(look.lines()) {
                    return Ok(Readiness::Held(Held::Because(HOLD_UNDRAWN.to_owned())));
                }
                self.drawn.set(true);
            }
            Ok(Readiness::Ready)
        })
    }

    fn human_input(&self) -> Option<HumanInput> {
        self.input.borrow().clone()
    }

    fn shows_box(&self, look: &Look) -> Option<bool> {
        Some(shows_box_at_rest(look.lines()))
    }

    fn deliver_on<'a>(
        &'a self,
        host: &'a dyn PaneHost,
        pane: &'a Pane,
        text: &'a str,
        licence: Option<&'a PasteLicence>,
    ) -> Work<'a, Result<Admission, String>> {
        Box::pin(async move {
            if self.shows_another().is_some() {
                return Ok(Admission::Refused {
                    reason: "the window shows another conversation".to_owned(),
                });
            }
            // A message the record holds already is delivered: nothing is pasted a second time,
            // whatever gave it back to be delivered again (T-1929, 7). A window with no
            // conversation yet has no record to look into.
            let session = self.session.borrow().clone();
            if let Some(session) = session {
                if self.record_holds(&session, text).await {
                    return Ok(Admission::Admitted {
                        queued: false,
                        paste: None,
                    });
                }
            }
            let licence = licence.ok_or("a window that takes pastes was given no licence")?;
            let sent = pane::write_paste(host, pane, &self.body(text), licence).await;
            let admitted = admission(&sent, "agy refused the paste", false);
            if matches!(admitted, Admission::Admitted { .. }) {
                self.handed.set(true);
            }
            Ok(admitted)
        })
    }

    fn observe(&self) -> Work<'_, Result<Observed, String>> {
        Box::pin(async move {
            let session = self.session.borrow().clone();
            let Some(session) = session else {
                // No conversation yet: at rest with nothing in it, until a message was handed in
                // or a person's line made one (the hooks named it, the engine binds it next).
                return Ok(with_no_conversation(
                    self.handed.get() || self.named().is_some(),
                ));
            };
            let reading = self
                .records
                .look(Harness::Agy, &session, &Options::default())
                .await;
            // A conversation whose transcript is not written yet is a window at work on its
            // first message: it is at rest only by agy's own Stop.
            let unwritten = matches!(&*reading, Reading::Missing(_));
            let observed = record_state(reading);
            let observed = Observed {
                settled: observed.settled && !unwritten,
                takes_words: observed.takes_words && !unwritten,
                ..observed
            };
            Ok(match self.shows_another() {
                Some(shown) => switched_to(observed, shown),
                None => observed,
            })
        })
    }
}

#[cfg(test)]
mod tests;
