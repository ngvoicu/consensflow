//! An agy window: the TUI in a pane, its words pasted, its conversation named by what its
//! SessionStart hook writes down (`cf hook capture`).
//!
//! **agy's own record decides** (T-1906): its transcript and its hooks say whether the window is
//! at work, whether a message arrived and whether a turn ended ([`super::record`]); the screen is
//! read for two things only, both on a fresh window: agy's folder trust dialog, before any
//! conversation exists, and whether its input box has been drawn at all, before its first paste.
//! A window therefore takes no paste until its hook has named the conversation it shows, and a
//! fresh one none until its box is there: on a first start in a folder agy answers its opening
//! prompt while the screen still shows the answered dialog, and drops what is pasted then
//! (T-2495). Its delivery is one paste and one Enter ([`Window::sent_once`]): the box's words are
//! never read, and a paste the record never showed is held, not sent again.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use cf_base::env::Env;
use cf_base::text::{console_text, window_text};
use cf_proto::agents::Harness;
use cf_proto::panes::HumanInput;
use serde_json::Value;

use super::record::board_message;
use crate::contract::{
    Admission, Held, LaunchId, Observed, Over, Pane, PaneHost, Question, Readiness, Records,
    Trusts, Window, Work,
};
use crate::records::{Options, Reading, Role};
use crate::seams::{Services, Time};
use crate::shared::admission::admission;
use crate::shared::directory::real_path;
use crate::shared::launch_files::integrations_path;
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

/// What a window that has not said which conversation it shows is held for.
const HOLD: &str = "agy has not said yet which conversation its window shows";

/// What a window resumed on a conversation is held for until its hook has named the one it shows:
/// agy ignores a resume id it does not know and opens another conversation, so the id on the
/// command line is no proof (T-1885, 8).
const HOLD_RESUMED: &str =
    "agy has not said yet whether its window shows the conversation it was resumed on";

/// What a fresh window is held for until its input box has been drawn.
const HOLD_UNDRAWN: &str = "agy has not drawn its input box yet";

/// What agy draws under its input box, at rest and at work (1.5.13, 1.5.20).
const BOX_FOOTERS: [&str; 2] = ["? for shortcuts", "esc to cancel"];

/// Whether the last thing `screen` shows is agy's input box: the footer under it, with no line of
/// a dialog below. A line under the footer that is no dialog's is a passing hint and holds
/// nothing (a harness draws one there: Claude Code 2.1.335's "Image in clipboard · ctrl+v to
/// paste", T-2542); a dialog drawn under the footer is the last thing shown, and an Enter would
/// answer it.
fn shows_box(screen: &[String]) -> bool {
    let footer = screen.iter().rposition(|line| {
        BOX_FOOTERS
            .iter()
            .any(|footer| line.trim_start().starts_with(footer))
    });
    footer.is_some_and(|at| !screen[at + 1..].iter().any(|line| of_a_dialog(line)))
}

/// Whether `line` is a dialog's: a choice its cursor marks (`> `), or the dialog's own footer.
fn of_a_dialog(line: &str) -> bool {
    line.trim_start().starts_with('>') || line.contains(DIALOG_SIGN)
}

/// How often a window that names no conversation yet is looked at.
const LOOK_EVERY: Duration = Duration::from_millis(250);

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

/// The working folder (`cwd`) of the first event of `text` that names a conversation: the one
/// [`conversation_in`] reads.
fn cwd_in(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        conversation_in(line)?;
        let line: Value = serde_json::from_str(line).ok()?;
        let cwd = |object: &Value| object.get("cwd")?.as_str().map(str::to_owned);
        cwd(&line).or_else(|| cwd(line.get("payload")?))
    })
}

/// The name of a launch's own folder that agy works in (`integrations/agy/<launch>/role`).
const ROLE_FOLDER: &str = "role";

/// One part of a path as it is compared: on Windows, whose file names do not tell case, in
/// lower case.
fn part(component: Component<'_>, windows: bool) -> String {
    let text = component.as_os_str().to_string_lossy();
    if windows {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

/// The launch `cwd` is the role folder of, where it is, part by part, exactly
/// `<launches>/<a launch id>/role`, `launches` spelled as given or by its real path.
fn launch_of_role(launches: &Path, cwd: &Path, windows: bool) -> Option<LaunchId> {
    let parts: Vec<Component<'_>> = cwd.components().collect();
    let spellings = [
        Some(launches.to_path_buf()),
        fs::canonicalize(launches).ok(),
    ];
    spellings.into_iter().flatten().find_map(|base| {
        let base: Vec<Component<'_>> = base.components().collect();
        if parts.len() != base.len() + 2
            || !base
                .iter()
                .zip(&parts)
                .all(|(a, b)| part(*a, windows) == part(*b, windows))
        {
            return None;
        }
        let (Component::Normal(launch), Component::Normal(role)) =
            (parts[base.len()], parts[base.len() + 1])
        else {
            return None;
        };
        let role_named = if windows {
            role.to_string_lossy().eq_ignore_ascii_case(ROLE_FOLDER)
        } else {
            role == ROLE_FOLDER
        };
        role_named
            .then(|| LaunchId::new(launch.to_str()?))
            .flatten()
    })
}

/// Makes one folder, owner-only, where nothing is: never a level above it, and never through a
/// link. Whether the folder is there now.
fn make_one(folder: &Path) -> bool {
    match fs::symlink_metadata(folder) {
        Ok(found) => return found.is_dir(),
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return false,
        Err(_) => {}
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    #[cfg(not(unix))]
    let _ = &mut builder;
    builder.create(folder).is_ok()
}

/// A resumed conversation keeps for life the working folder it was made in, which is the role
/// folder of the launch that made it (agy sorts its folders and works in the first), and that
/// folder goes with its window: where `cwd` is, part by part, a launch's role folder under
/// ConsensFlow's agy launches and it is gone, it is made again, empty and owner-only, so that
/// agy's commands run. No other path is ever made: the launches' folder is never made, the
/// launch's own only where it is gone, and nothing through a link (T-2585).
pub(super) fn mend_working_folder(env: &Env, cwd: &str) -> Option<PathBuf> {
    let launches = PathBuf::from(integrations_path(env, &["agy"]).ok()?);
    let launch = launch_of_role(&launches, Path::new(cwd), env.on_windows())?;
    if !launches.is_dir() {
        return None;
    }
    let folder = launches.join(launch.as_str());
    let role = folder.join(ROLE_FOLDER);
    if fs::symlink_metadata(&role).is_ok() {
        return None;
    }
    (make_one(&folder) && make_one(&role)).then_some(role)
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
    /// Whether a fresh window's input box has been drawn once.
    drawn: Cell<bool>,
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
        first_message_ms: i64,
        directory: &str,
        folders: Vec<String>,
    ) -> Self {
        Self {
            env: services.env.clone(),
            records: Rc::clone(&services.records),
            time: Rc::clone(&services.time),
            session: RefCell::new(session.map(str::to_owned)),
            resumed: session.is_some(),
            events,
            first_message_ms,
            drawn: Cell::default(),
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

    /// Whether the window's conversation is established: a fresh window's is, once it has one;
    /// a resumed window's, once its hook has named the conversation it shows.
    fn identified(&self) -> bool {
        self.session.borrow().is_some() && (!self.resumed || self.named().is_some())
    }

    /// The conversation the hooks have named, if they have.
    fn named(&self) -> Option<String> {
        conversation_in(&fs::read_to_string(&self.events).ok()?)
    }

    /// A resumed window's working folder made again where it went with an earlier launch
    /// ([`mend_working_folder`]): read from the event that named its conversation, before any
    /// command of agy's can run there.
    fn mend(&self) {
        if !self.resumed {
            return;
        }
        let Some(cwd) = fs::read_to_string(&self.events)
            .ok()
            .and_then(|text| cwd_in(&text))
        else {
            return;
        };
        mend_working_folder(&self.env, &cwd);
    }

    /// Whether no conversation exists yet for the window: it is a fresh launch (not a resume,
    /// whose screen restores a conversation's own output) and its hook has named none. The only
    /// time its screen is read: agy asks to trust the folder before it opens one, on what this
    /// launch drew (T-1929, 6).
    fn before_conversation(&self) -> bool {
        !self.resumed && self.named().is_none()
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

    /// The window is past what it asks as it starts once its hook has named its conversation:
    /// agy opens none before its folder is trusted.
    fn shows_prompt(&self, _screen: &[String]) -> bool {
        self.named().is_some()
    }

    fn harness(&self) -> Harness {
        Harness::Agy
    }

    fn sent_once(&self) -> bool {
        true
    }

    fn started(&self) -> Work<'_, Result<Option<String>, String>> {
        Box::pin(async move {
            if !self.resumed && self.session.borrow().is_some() {
                return Ok(None);
            }
            let deadline = self.time.wall_ms() + self.first_message_ms;
            while self.time.wall_ms() < deadline {
                if let Some(named) = self.named() {
                    self.mend();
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
            self.mend();
            let known = self.session.borrow().clone();
            *self.session.borrow_mut() = Some(named.clone());
            Some((known.as_deref() != Some(&named)).then_some(named))
        })
    }

    fn ready_on<'a>(
        &'a self,
        _host: &'a dyn PaneHost,
        _pane: &'a Pane,
        look: Option<&'a Look>,
    ) -> Work<'a, Result<Readiness, String>> {
        Box::pin(async move {
            self.input.replace(None);
            if self.session.borrow().is_none() {
                return Ok(Readiness::Held(Held::Because(HOLD.to_owned())));
            }
            if !self.identified() {
                return Ok(Readiness::Held(Held::Because(HOLD_RESUMED.to_owned())));
            }
            if self.shows_another().is_some() {
                return Ok(Readiness::Held(Held::ShowsAnother));
            }
            let Some(look) = look else {
                return Ok(Readiness::Held(Held::Because(NO_LOOK.to_owned())));
            };
            self.input.replace(look.human_input());
            // No paste of the host's is on its way. A fresh window has drawn its input box at
            // least once. Nothing else of the screen is read: the record says whether the window
            // is at work.
            if look.paste_in_flight() {
                return Ok(Readiness::Held(Held::Unsaid));
            }
            if !self.resumed && !self.drawn.get() {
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
        Some(shows_box(look.lines()))
    }

    fn deliver_on<'a>(
        &'a self,
        host: &'a dyn PaneHost,
        pane: &'a Pane,
        text: &'a str,
        licence: Option<&'a PasteLicence>,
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
            // A message the record holds already is delivered: nothing is pasted a second time,
            // whatever gave it back to be delivered again (T-1929, 7).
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
                    takes_words: false,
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
            // A conversation the hook named whose transcript is not written yet is a window at
            // work on its first message: it is at rest only by agy's own Stop.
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
