//! What stands between the daemon and the pane host: every frame one writes is
//! read here, kept for the case to look at, and passed on to the other, as the
//! app's own bridge does. A frame is kept before it is passed on, so that a
//! case that has seen the effect of a frame can find the frame.
//!
//! The rig is also a page and a terminal. A request the case makes of the
//! daemon is the page's (`r-test-N`), one it makes of the pane host the
//! desktop app's own (`n-test-N`), and the answers to them stop here: they
//! were asked by no one on the other side. A program may ask where the cursor
//! is (a ConPTY made to inherit its cursor asks before a program may print at
//! all; the pane host's are not); the page's xterm answers, and with no page
//! the rig does. And the page takes each frame a pane printed and says so
//! (`pane.ack`), which frees the pane to print on: the host reads no more of a
//! window whose unread output fills its budget (`backlogBytes`, 1 MiB unless the
//! open names one). The rig says so too, as it gathers the frames, of the latest once
//! [`ACK_EVERY`] bytes of them are taken (the host's answer to each ack shares its way
//! out with the frames, and one to each frame filled it: `bridge writer queue is
//! full`); till T-139 it said nothing, and every window of a rig froze once it had
//! printed 1 MiB. A window opened with a budget under [`ACK_EVERY`] would freeze: the
//! rig opens none.
//!
//! What a window printed is kept as its last [`KEPT`] bytes or so, and how much was let
//! go of before them: a window may print for hours.
//!
//! And a case can catch one paste of the daemon's ([`Catch`]): passed to the pane
//! host or kept from it, its answer never reaches the daemon, which goes on
//! waiting for it, as a daemon stopped between a paste and its receipt left it.
//! Or stall the pane host at one ([`Stall`]): the paste and every frame after it
//! between the two wait here for a while, then go on in the order they came.
//! Or hold one window's open ([`OpenHold`]): the daemon's `pane.open`, or the pane
//! host's answer to it, waits here until the case lets it go, as an open the loaded
//! Mac took longer than its deadline over, while every other frame goes on.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::cursor::CursorQueries;
use super::report::plain;
use crate::live::members::{Identity, Machine, ThisMachine};
use crate::process::Sink;
use crate::wire::{self, Pending};

/// How much of what a window printed is kept: its last 8 MiB, give or take a line.
pub(super) const KEPT: usize = 8 * 1024 * 1024;

/// How much more a window prints before what it printed first is let go of.
const SLACK: usize = 2 * 1024 * 1024;

/// How much of a window's output the rig takes before it says so to the pane host.
pub(super) const ACK_EVERY: usize = 32 * 1024;

/// What the page's xterm answers: the cursor is at row 1, column 1.
const CURSOR_REPLY: [u8; 6] = [0x1b, b'[', b'1', b';', b'1', b'R'];

/// The prefix of the id of a request the case makes of the daemon.
pub(super) const PAGE: &str = "r-test-";

/// The prefix of the id of a request the case makes of the pane host.
pub(super) const HOST: &str = "n-test-";

/// A key the daemon pressed into a window: a `pane.input` request it made of
/// the pane host, and when the rig saw it sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Press {
    /// The window's id.
    pub pane: String,
    /// The bytes of the key (Escape is `[27]`).
    pub bytes: Vec<u8>,
    /// When it was seen, in milliseconds since the epoch: the clock the daemon's
    /// event file and a harness's status file keep their times by.
    pub at_ms: i64,
}

/// A window the pane host said it opened (`id`, `generation`), and which process its
/// program is: read once, as the host answered the open, and kept. A live check holds
/// what it finds of the window to this: a window whose process has gone has nothing that
/// descends from it, whatever has its number since (Astra and Sol on round 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Root {
    pub id: Value,
    pub generation: Value,
    /// None where the host said no process, or it had gone by the time it was read.
    pub identity: Option<Identity>,
    /// The name of the window's job, where the host said one (Windows').
    pub job: Option<String>,
}

/// What a window printed: the last [`KEPT`] bytes of it or so, from the start of a line,
/// and how many characters of its screen the bytes let go of before them made; and how
/// many bytes were taken since the rig last said so to the pane host.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Printed {
    pub kept: Vec<u8>,
    pub dropped: usize,
    untold: usize,
}

impl Printed {
    /// `bytes` taken: whether that makes [`ACK_EVERY`] since the rig last said so.
    fn taken(&mut self, bytes: usize) -> bool {
        self.untold += bytes;
        let due = self.untold >= ACK_EVERY;
        if due {
            self.untold = 0;
        }
        due
    }

    /// `bytes`, printed after what is kept: once what is kept is past `kept` and `slack`
    /// more, what came first is let go of, up to the start of a line at least `kept` from
    /// the end and no more than `slack` before that (a line's start ends no character and
    /// no control sequence of a screen's text), else to `kept` from the end; and the text
    /// it made is counted.
    fn push(&mut self, bytes: &[u8], kept: usize, slack: usize) {
        self.kept.extend_from_slice(bytes);
        if self.kept.len() <= kept + slack {
            return;
        }
        let from = self.kept.len() - kept;
        let earliest = from.saturating_sub(slack);
        let cut = self.kept[earliest..from]
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(from, |at| earliest + at + 1);
        self.dropped += plain(&self.kept[..cut]).chars().count();
        self.kept.drain(..cut);
    }
}

/// The window a frame of the pane host's says it opened, its process read by `read` as it
/// says so: none for any other frame.
fn root_of(frame: &Value, read: impl FnOnce(u32) -> Option<Identity>) -> Option<Root> {
    if frame["kind"] != "res" || frame["op"] != "pane.open" || frame["body"]["id"].is_null() {
        return None;
    }
    let body = &frame["body"];
    let pid = body["pid"].as_u64().and_then(|pid| u32::try_from(pid).ok());
    Some(Root {
        id: body["id"].clone(),
        generation: body["generation"].clone(),
        identity: pid.and_then(read),
        job: body["job"].as_str().map(str::to_owned),
    })
}

/// What the frames showed so far. A frame is kept for what a case reads of it and
/// no more: windows may print for hours, and every frame kept whole (a
/// window's output is a list of numbers, one to a byte) would hold gigabytes.
#[derive(Debug, Default)]
pub(super) struct Seen {
    /// How many frames the daemon wrote, and how many the pane host wrote.
    pub daemon: usize,
    pub host: usize,
    /// The body of each `pane.open` the daemon asked, in order.
    pub opened: Vec<Value>,
    /// The `pane.open` requests the pane host has not answered yet, by the
    /// request's id: the window each is for.
    opening: HashMap<String, Value>,
    /// The key a `pane.write_paste` asks the host to press first (`clearFirst`), by the request's
    /// id, until the host answers: it is pressed once the host admits the paste (N10).
    clears: HashMap<String, (String, Vec<u8>)>,
    /// The process each window was opened on, as the pane host answered its
    /// `pane.open`: `{ id, generation, pid }`, in the order they were answered.
    pub pids: Vec<Value>,
    /// The body of each `pane.kill` the daemon asked, in order: the windows it
    /// closed itself.
    pub kills: Vec<Value>,
    /// Every key the daemon pressed into a window, in order.
    pub presses: Vec<Press>,
    /// When the daemon told the page the board moved (`state.changed`, its reason
    /// `core`), in milliseconds since the epoch, in order.
    pub moves: Vec<i64>,
    /// What each pane printed, the end of it ([`Printed`]), by the pane's id.
    pub printed: HashMap<String, Printed>,
    /// Unfinished cursor queries, isolated by window and generation.
    cursor_queries: HashMap<(String, u64), CursorQueries>,
    /// The body of each `pane.exit` the pane host told.
    pub exits: Vec<Value>,
    /// When the rig saw each of `exits`, in milliseconds since the epoch: a
    /// window's end as the host told it, not when a case next looked.
    pub exit_times: Vec<i64>,
    /// Each window the pane host answered the open of, and its process ([`Root`]).
    pub roots: Vec<Root>,
    /// Lines a program wrote that are no frame, which a failure shows.
    pub stray: Vec<String>,
    /// Each window the rig refused to open, by the daemon's request or the case's, and why: its
    /// environment broke the seal, or its program needs a door of its own.
    pub refused: Vec<(Value, String)>,
}

/// Where the paste a case catches goes ([`crate::rig::Rig::catch_paste`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pasted {
    /// To the pane host, which pastes it into the window.
    IntoTheWindow,
    /// Nowhere: the window never has it.
    Nowhere,
}

/// The paste a case set out to catch: what it holds and where it goes, until one
/// is caught, and the request caught, whose answer stops here.
#[derive(Debug, Default)]
pub(super) struct Catch {
    armed: Option<(String, Pasted)>,
    caught: Option<String>,
}

/// A stall of the pane host a case set out ([`crate::rig::Rig::stall_host_at_paste`]):
/// armed for the daemon's next paste that holds some words, it holds that paste and every
/// frame between the daemon and the pane host after it, both ways, until it has lasted its
/// time; they then go on in the order they came, as from a host that answered nothing
/// meanwhile, and whose window was given nothing.
#[derive(Debug, Default)]
pub(super) struct Stall {
    armed: Option<(String, Duration)>,
    /// The words of the paste it holds the frames since, while it does.
    holding_for: Option<String>,
    /// Whether it holds the frames now.
    holding: bool,
    /// Whether it held a paste and let it go.
    over: bool,
    to_host: Vec<String>,
    to_daemon: Vec<String>,
}

impl Stall {
    /// Lets what it held go, in order, and holds nothing more.
    fn release(&mut self, host: &Sink, daemon: &Sink) {
        for line in self.to_host.drain(..) {
            host.send(line);
        }
        for line in self.to_daemon.drain(..) {
            daemon.send(line);
        }
        self.holding = false;
        self.holding_for = None;
        self.over = true;
    }
}

/// What of a window's open a case holds ([`crate::rig::Rig::hold_open`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// The daemon's `pane.open`, before the pane host has it: the window's program is
    /// not started until it goes on, and whatever the daemon asks meanwhile (a kill of
    /// that window) reaches the host first.
    TheRequest,
    /// The pane host's answer to it: the program is started, and the daemon is not
    /// told so until it goes on.
    TheAnswer,
}

/// An open a case set out to hold: armed for the daemon's next `pane.open` of a window
/// whose id begins with some words, it holds that frame or the host's answer to it
/// until the case lets it go, and keeps the host's answer to it, held or not.
#[derive(Debug, Default)]
pub(super) struct OpenHold {
    armed: Option<(String, Held)>,
    /// The open held, once there is one: its request's id and what of it is held.
    request: Option<(String, Held)>,
    /// The window held (`id`, `generation`), once one is.
    window: Option<Value>,
    /// The frame held, and the side it goes to.
    frame: Option<(String, Held)>,
    /// The host's answer to the open, once it came: the body of its `res`.
    answer: Option<Value>,
}

/// What the routers share with the case.
#[derive(Debug, Default)]
pub(crate) struct Shared {
    seen: Mutex<Seen>,
    pub pending: Pending,
    /// The numbers of the requests made of the daemon and of the pane host.
    pages: AtomicU64,
    hosts: AtomicU64,
    catch: Mutex<Catch>,
    stall: Arc<Mutex<Stall>>,
    /// The daemon's looks at a window's screen are refused here while it is set.
    refusing_snapshots: AtomicBool,
    open_hold: Mutex<OpenHold>,
    /// The pane host's whole environment, as the door gave it: every window it opens is judged
    /// over it before the host is asked ([`crate::door::window_admitted`]). None for routers a
    /// test makes without a host, which judge nothing.
    host_env: Option<Vec<(std::ffi::OsString, std::ffi::OsString)>>,
    /// Where the names the account's registry stores are read from: the door's own
    /// ([`crate::door::stored_names`]) but in a test, which says its own.
    names: Option<StoredNames>,
    /// The run's own Pi this rig seats, which its Pi windows are held to (K4); none where it seats
    /// none, and then no Pi window opens.
    pi: Option<std::sync::Arc<crate::live::own_pi::OwnPi>>,
    /// How many refreshes of Pi's catalogs a case asked of a rig of the run's Pi.
    pi_refreshes: AtomicU64,
}

/// A read of the names the account's registry stores.
pub(crate) type StoredNames = fn() -> std::result::Result<Vec<std::ffi::OsString>, String>;

impl Shared {
    /// The routers of a rig whose pane host has `host_env`.
    pub fn over(host_env: Vec<(std::ffi::OsString, std::ffi::OsString)>) -> Shared {
        Shared {
            host_env: Some(host_env),
            ..Shared::default()
        }
    }

    /// One more refresh of Pi's catalogs asked ([`crate::rig::Rig::page`]).
    pub fn asked_pi_refresh(&self) {
        self.pi_refreshes.fetch_add(1, Ordering::Relaxed);
    }

    /// How many refreshes of Pi's catalogs were asked.
    pub fn pi_refreshes(&self) -> u64 {
        self.pi_refreshes.load(Ordering::Relaxed)
    }

    /// These routers in a rig that seats the run's Pi `pi` (none where it seats none).
    pub fn seating(self, pi: Option<std::sync::Arc<crate::live::own_pi::OwnPi>>) -> Shared {
        Shared { pi, ..self }
    }

    /// These routers reading the registry's names from `names`, for a test of what a window is
    /// sent (T-2119 B1-b: the Mac's registry stores none).
    #[cfg(all(test, unix))]
    pub(crate) fn naming(self, names: StoredNames) -> Shared {
        Shared {
            names: Some(names),
            ..self
        }
    }

    /// How many windows the rig refused to open.
    #[cfg(all(test, unix))]
    pub(crate) fn refused_count(&self) -> usize {
        self.seen().refused.len()
    }

    /// The environment the window `body` asks for is judged on: the pane host's, the request's
    /// `env` over it, its `dropEnv` out ([`crate::door::spawn::pane_environment`]). None for
    /// routers a test makes without a host.
    pub fn judged_environment(
        &self,
        body: &Value,
    ) -> Option<std::result::Result<Vec<(std::ffi::OsString, std::ffi::OsString)>, String>> {
        self.host_env
            .as_ref()
            .map(|host| crate::door::spawn::pane_environment(host, body, cfg!(windows)))
    }

    /// The window `body` asks for, as this rig's pane host is sent it, where it may open: why not,
    /// where not ([`crate::door::window_to_send`], over the names the account's registry stores
    /// now, [`crate::door::stored_names`]).
    pub fn window_to_send(&self, body: &Value) -> std::result::Result<Value, String> {
        match &self.host_env {
            Some(host) => {
                let stored = match self.names {
                    Some(read) => read()?,
                    None => crate::door::stored_names()?,
                };
                crate::door::window_to_send(host, body, &stored, self.pi.as_ref())
            }
            None => Ok(body.clone()),
        }
    }

    pub(super) fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The id for the next request of the page's.
    pub fn next_page_id(&self) -> String {
        format!("{PAGE}{}", self.pages.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// The id for the next request of the pane host's.
    pub fn next_host_id(&self) -> String {
        format!("{HOST}{}", self.hosts.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// The daemon's next paste that holds `words` is caught, and goes as `pasted`
    /// says; a catch set before replaces one not yet made.
    pub fn catch_paste(&self, words: &str, pasted: Pasted) {
        let mut catch = self.catch.lock().unwrap_or_else(PoisonError::into_inner);
        catch.armed = Some((words.to_owned(), pasted));
        catch.caught = None;
    }

    /// The pane host stalls at the daemon's next paste that holds `words`, for
    /// `lasting`, or until the daemon pastes those words again; one set before and not
    /// yet begun is replaced.
    pub fn stall_at_paste(&self, words: &str, lasting: Duration) {
        let mut stall = self.stall();
        stall.armed = Some((words.to_owned(), lasting));
        stall.over = false;
    }

    /// Whether the stall set out held a paste and is over.
    pub fn stall_over(&self) -> bool {
        self.stall().over
    }

    fn stall(&self) -> MutexGuard<'_, Stall> {
        self.stall.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `line`, a frame of the daemon's, is held by the stall: the paste it is
    /// armed for begins it, and what comes while it holds waits with it. The stall ends
    /// on a thread of its own once it has lasted, whatever frames come.
    fn stalls_daemon(&self, frame: &Value, line: &str, host: &Sink, daemon: &Sink) -> bool {
        let mut stall = self.stall();
        let paste = frame["kind"] == "req" && frame["op"] == "pane.write_paste";
        let holds = |words: &str| {
            paste
                && frame["body"]["body"]
                    .as_str()
                    .is_some_and(|body| body.contains(words))
        };
        // A second paste of the same words while it holds is what a daemon that took
        // the first for lost does: the stall has held what it was for, and ends.
        if stall.holding && stall.holding_for.as_deref().is_some_and(holds) {
            stall.to_host.push(line.to_owned());
            stall.release(host, daemon);
            return true;
        }
        if let Some((words, lasting)) = stall.armed.take_if(|(words, _)| holds(words)) {
            stall.holding = true;
            stall.holding_for = Some(words);
            let (held, host, daemon) = (Arc::clone(&self.stall), host.clone(), daemon.clone());
            let until = Instant::now() + lasting;
            thread::spawn(move || {
                thread::sleep(until.saturating_duration_since(Instant::now()));
                let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
                if held.holding {
                    held.release(&host, &daemon);
                }
            });
        }
        if stall.holding {
            stall.to_host.push(line.to_owned());
        }
        stall.holding
    }

    /// Whether `line`, a frame of the pane host's, is held by the stall.
    fn stalls_host(&self, line: &str) -> bool {
        let mut stall = self.stall();
        if stall.holding {
            stall.to_daemon.push(line.to_owned());
        }
        stall.holding
    }

    /// The daemon's next `pane.open` of a window whose id begins with `pane` is held as
    /// `held` says, until [`Shared::let_open_go`]; one set before and not yet begun is
    /// replaced.
    pub fn hold_open(&self, pane: &str, held: Held) {
        *self.open_hold() = OpenHold {
            armed: Some((pane.to_owned(), held)),
            ..OpenHold::default()
        };
    }

    /// The window whose open is held (`id`, `generation`), once one is.
    pub fn open_held(&self) -> Option<Value> {
        let hold = self.open_hold();
        hold.frame.as_ref().and(hold.window.clone())
    }

    /// The pane host's answer to the open held, once it came (and whether or not the
    /// answer itself is held): its body.
    pub fn open_answer(&self) -> Option<Value> {
        self.open_hold().answer.clone()
    }

    /// Lets the frame of the open held go on to the side it was for: whether one was
    /// held. Nothing is held after it.
    pub fn let_open_go(&self, host: &Sink, daemon: &Sink) -> bool {
        let mut hold = self.open_hold();
        hold.armed = None;
        let Some((line, held)) = hold.frame.take() else {
            return false;
        };
        drop(hold);
        match held {
            // A held request is judged again at its release: what it names (its folder above all)
            // may have changed while it was held (K4 section 2).
            Held::TheRequest => match self.judged_at_release(&line) {
                Ok(line) => host.send(line),
                Err((id, why)) => {
                    let refused = json!({ "ok": false, "error": format!("the rig refused the window: {why}") });
                    daemon.send(wire::response(&id, "pane.open", &refused));
                }
            },
            Held::TheAnswer => daemon.send(line),
        }
        true
    }

    /// The held request `line` as it is sent at its release: judged again, and refused (its id and
    /// why) where it may no longer open.
    fn judged_at_release(&self, line: &str) -> std::result::Result<String, (String, String)> {
        let Ok(mut frame) = serde_json::from_str::<Value>(line) else {
            return Ok(line.to_owned());
        };
        let id = frame["id"].as_str().unwrap_or_default().to_owned();
        match self.window_to_send(&frame["body"]) {
            Ok(body) => {
                frame["body"] = body;
                Ok(format!("{frame}\n"))
            }
            Err(why) => {
                let mut seen = self.seen();
                seen.refused.push((frame["body"].clone(), why.clone()));
                Err((id, why))
            }
        }
    }

    fn open_hold(&self) -> MutexGuard<'_, OpenHold> {
        self.open_hold
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether `line`, a frame of the daemon's, is the open held, or the request whose
    /// answer is to be: the first is kept here, the second goes on.
    fn holds_open_request(&self, frame: &Value, line: &str) -> bool {
        if frame["kind"] != "req" || frame["op"] != "pane.open" {
            return false;
        }
        let mut hold = self.open_hold();
        let is_for = |pane: &str| {
            frame["body"]["id"]
                .as_str()
                .is_some_and(|id| id.starts_with(pane))
        };
        let Some((_, held)) = hold.armed.take_if(|(pane, _)| is_for(pane)) else {
            return false;
        };
        hold.window =
            Some(json!({ "id": frame["body"]["id"], "generation": frame["body"]["generation"] }));
        hold.request = frame["id"].as_str().map(|id| (id.to_owned(), held));
        if held == Held::TheRequest {
            hold.frame = Some((line.to_owned(), held));
        }
        held == Held::TheRequest
    }

    /// Whether `line`, a frame of the pane host's, is the answer held: the host's
    /// answer to the open is kept whatever is held of it.
    fn holds_open_answer(&self, frame: &Value, line: &str) -> bool {
        let mut hold = self.open_hold();
        let Some((_, held)) = hold
            .request
            .clone()
            .filter(|(id, _)| frame["kind"] == "res" && frame["id"] == id.as_str())
        else {
            return false;
        };
        hold.request = None;
        hold.answer = Some(frame["body"].clone());
        if held == Held::TheAnswer {
            hold.frame = Some((line.to_owned(), held));
        }
        held == Held::TheAnswer
    }

    /// From now on, while `refused`, the daemon's every `pane.snapshot` is answered
    /// here, not ok, as a host that could not read the screen answers it.
    pub fn refuse_snapshots(&self, refused: bool) {
        self.refusing_snapshots.store(refused, Ordering::Relaxed);
    }

    /// Whether the paste set out to be caught was.
    pub fn paste_caught(&self) -> bool {
        self.catch
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .caught
            .is_some()
    }

    /// Whether `frame`, a frame of the daemon's, is the paste set out to be caught:
    /// where it goes, once it is caught.
    fn caught(&self, frame: &Value) -> Option<Pasted> {
        if frame["kind"] != "req" || frame["op"] != "pane.write_paste" {
            return None;
        }
        let mut catch = self.catch.lock().unwrap_or_else(PoisonError::into_inner);
        let holds = |words: &str| {
            frame["body"]["body"]
                .as_str()
                .is_some_and(|body| body.contains(words))
        };
        let (_, pasted) = catch.armed.take_if(|(words, _)| holds(words))?;
        catch.caught = frame["id"].as_str().map(str::to_owned);
        Some(pasted)
    }

    /// Whether `frame`, a frame of the pane host's, answers the paste caught.
    fn answers_the_caught(&self, frame: &Value) -> bool {
        let catch = self.catch.lock().unwrap_or_else(PoisonError::into_inner);
        frame["kind"] == "res"
            && catch
                .caught
                .as_deref()
                .is_some_and(|caught| frame["id"] == caught)
    }

    /// A line the daemon wrote: kept, and passed to the pane host unless it is
    /// the answer to a request of the case's, a paste caught to go nowhere, a
    /// look at a screen refused, which is answered to the `daemon` here, or held by
    /// a stall of the host's until it is over.
    pub fn route_daemon(&self, line: &str, host: &Sink, daemon: &Sink) {
        let Ok(frame) = serde_json::from_str::<Value>(line) else {
            self.seen().stray.push(line.to_owned());
            return;
        };
        let id = frame["id"].as_str().unwrap_or_default();
        // The daemon's windows are judged as the case's are, before the pane host has them: one
        // that breaks the seal is not opened, and the daemon is answered as refused.
        let mut sent: Option<String> = None;
        if frame["kind"] == "req" && frame["op"] == "pane.open" {
            match self.window_to_send(&frame["body"]) {
                Err(why) => {
                    let mut seen = self.seen();
                    seen.daemon += 1;
                    seen.refused.push((frame["body"].clone(), why.clone()));
                    drop(seen);
                    let refused = json!({ "ok": false, "error": format!("the rig refused the window: {why}") });
                    daemon.send(wire::response(id, "pane.open", &refused));
                    return;
                }
                // The host is sent the window as the door made it, not as the daemon asked it.
                Ok(body) if body != frame["body"] => {
                    let mut rewritten = frame.clone();
                    rewritten["body"] = body;
                    sent = Some(rewritten.to_string());
                }
                Ok(_) => {}
            }
        }
        let line = sent.as_deref().unwrap_or(line);
        {
            let mut seen = self.seen();
            seen.daemon += 1;
            if frame["kind"] == "req" && frame["op"] == "pane.open" {
                seen.opened.push(frame["body"].clone());
                seen.opening.insert(
                    id.to_owned(),
                    json!({ "id": frame["body"]["id"], "generation": frame["body"]["generation"] }),
                );
            }
            if frame["kind"] == "req" && frame["op"] == "pane.kill" {
                seen.kills.push(frame["body"].clone());
            }
            if frame["kind"] == "evt"
                && frame["op"] == "state.changed"
                && frame["body"]["reason"] == "core"
            {
                seen.moves.push(jiff::Timestamp::now().as_millisecond());
            }
            if frame["kind"] == "req" && frame["op"] == "pane.input" {
                if let Some(bytes) = bytes_of(&frame["body"]["bytes"]) {
                    seen.presses.push(Press {
                        pane: frame["body"]["id"].as_str().unwrap_or_default().to_owned(),
                        bytes,
                        at_ms: jiff::Timestamp::now().as_millisecond(),
                    });
                }
            }
            // The key that empties the box a stale paste is in goes with the paste, as its
            // `clearFirst` (N17), and is a press as `pane.input`'s are (N5).
            if frame["kind"] == "req" && frame["op"] == "pane.write_paste" {
                if let Some(keys) = frame["body"]["clearFirst"].as_str() {
                    let pane = frame["body"]["id"].as_str().unwrap_or_default().to_owned();
                    seen.clears
                        .insert(id.to_owned(), (pane, keys.as_bytes().to_vec()));
                }
            }
            // An Enter of a delivery that is not a paste's first goes as `pane.enter` (N17): the
            // key it presses, once the host has checked the look it was licensed by.
            if frame["kind"] == "req" && frame["op"] == "pane.enter" {
                seen.presses.push(Press {
                    pane: frame["body"]["id"].as_str().unwrap_or_default().to_owned(),
                    bytes: vec![13],
                    at_ms: jiff::Timestamp::now().as_millisecond(),
                });
            }
        }
        if frame["kind"] == "res"
            && (self.pending.answer(id, &frame["body"]) || id.starts_with(PAGE))
        {
            return;
        }
        if self.caught(&frame) == Some(Pasted::Nowhere) {
            return;
        }
        let line = format!("{line}\n");
        if self.holds_open_request(&frame, &line) {
            return;
        }
        if self.stalls_daemon(&frame, &line, host, daemon) {
            return;
        }
        if frame["kind"] == "req"
            && frame["op"] == "pane.snapshot"
            && self.refusing_snapshots.load(Ordering::Relaxed)
        {
            let refused = json!({ "ok": false, "error": "the rig refused the snapshot" });
            daemon.send(wire::response(id, "pane.snapshot", &refused));
            return;
        }
        host.send(line);
    }

    /// A line the pane host wrote: kept, a pane's output gathered and the
    /// cursor query answered, and passed to the daemon unless it is the answer
    /// to a request of the case's, or to the paste caught, or held by a stall.
    pub fn route_host(&self, line: &str, host: &Sink, daemon: &Sink) {
        let Ok(frame) = serde_json::from_str::<Value>(line) else {
            self.seen().stray.push(line.to_owned());
            return;
        };
        let id = frame["id"].as_str().unwrap_or_default();
        let mut reply = None;
        let mut taken = None;
        // The window's process, read as the host says it opened it, before the answer goes on.
        let root = root_of(&frame, |pid| ThisMachine.identity(pid).ok().flatten());
        {
            let mut seen = self.seen();
            seen.host += 1;
            if let Some(root) = root {
                // The window's job is what proves a process of it on Windows: a reading of the
                // machine's table asks it (`descent::with_jobs`). A window whose answer named no
                // job is recorded too, and nothing under it is proved.
                if let Some(identity) = root.identity {
                    crate::live::members::saw_window(identity, root.job.as_deref());
                }
                seen.roots.push(root);
            }
            if frame["kind"] == "res" {
                // The paste's clearing key is pressed once the host has admitted the paste, not
                // when the daemon asks (N10): one it refused pressed nothing.
                if let Some((pane, bytes)) = seen.clears.remove(id) {
                    if frame["body"]["ok"] == true {
                        seen.presses.push(Press {
                            pane,
                            bytes,
                            at_ms: jiff::Timestamp::now().as_millisecond(),
                        });
                    }
                }
                if let Some(mut window) = seen.opening.remove(id) {
                    if let Some(pid) = frame["body"]["pid"].as_u64() {
                        window["pid"] = json!(pid);
                        seen.pids.push(window);
                    }
                }
            }
            if frame["op"] == "pane.output" {
                if let Some(bytes) = bytes_of(&frame["body"]["bytes"]) {
                    let pane = frame["body"]["id"].as_str().unwrap_or_default().to_owned();
                    if let Some(generation) = frame["body"]["generation"].as_u64() {
                        let key = (pane.clone(), generation);
                        let mut queries = seen.cursor_queries.remove(&key).unwrap_or_default();
                        let count = queries.take(&bytes);
                        if queries.unfinished() {
                            seen.cursor_queries.insert(key, queries);
                        }
                        if count > 0 {
                            reply = Some((
                                count,
                                json!({
                                    "id": frame["body"]["id"],
                                    "generation": frame["body"]["generation"],
                                    "bytes": CURSOR_REPLY,
                                }),
                            ));
                        }
                    }
                    let printed = seen.printed.entry(pane).or_default();
                    printed.push(&bytes, KEPT, SLACK);
                    let due = printed.taken(bytes.len());
                    taken = frame["body"]["seq"]
                        .as_u64()
                        .filter(|seq| due && *seq > 0)
                        .map(|seq| {
                            json!({
                                "id": frame["body"]["id"],
                                "generation": frame["body"]["generation"],
                                "seq": seq,
                            })
                        });
                }
            }
            if frame["op"] == "pane.exit" {
                if let (Some(id), Some(generation)) = (
                    frame["body"]["id"].as_str(),
                    frame["body"]["generation"].as_u64(),
                ) {
                    seen.cursor_queries.remove(&(id.to_owned(), generation));
                }
                seen.exits.push(frame["body"].clone());
                seen.exit_times
                    .push(jiff::Timestamp::now().as_millisecond());
            }
        }
        if let Some((count, body)) = reply {
            // Each query gets a reply. Nobody waits for the answers, which stop
            // at the next frames' checks.
            for _ in 0..count {
                host.send(wire::request(&self.next_host_id(), "pane.reply", &body));
            }
        }
        if let Some(body) = taken {
            // The frame is taken, as the page says once it drew it; nor is this answer waited for.
            host.send(wire::request(&self.next_host_id(), "pane.ack", &body));
        }
        if frame["kind"] == "res"
            && (self.pending.answer(id, &frame["body"]) || id.starts_with(HOST))
        {
            return;
        }
        if self.answers_the_caught(&frame) {
            return;
        }
        let line = format!("{line}\n");
        if self.holds_open_answer(&frame, &line) {
            return;
        }
        if self.stalls_host(&line) {
            return;
        }
        daemon.send(line);
    }
}

/// The bytes a frame carries as a list of numbers.
fn bytes_of(list: &Value) -> Option<Vec<u8>> {
    list.as_array()?
        .iter()
        .map(|byte| byte.as_u64().and_then(|byte| u8::try_from(byte).ok()))
        .collect()
}

/// The tests start `cat` for the programs on the other side of the rig.
/// Routers over a pane host whose environment is `host_env`, with the two sinks of
/// `tests::sinks` and what each was sent: for the door's tests of the relay's seal.
#[cfg(all(test, unix))]
pub(crate) fn sinks_over(
    host_env: Vec<(std::ffi::OsString, std::ffi::OsString)>,
) -> (
    Shared,
    Sink,
    std::sync::mpsc::Receiver<String>,
    Sink,
    std::sync::mpsc::Receiver<String>,
) {
    let (host, host_lines, daemon, daemon_lines) = tests::sinks();
    (
        Shared::over(host_env),
        host,
        host_lines,
        daemon,
        daemon_lines,
    )
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    use crate::process::Run;

    /// Two sinks whose lines come out of a `cat` each, which the test reads.
    pub(super) fn sinks() -> (Sink, mpsc::Receiver<String>, Sink, mpsc::Receiver<String>) {
        fn cat() -> (Sink, mpsc::Receiver<String>, crate::process::Spawned) {
            let mut process = Run::new("/bin/cat").spawn().unwrap();
            let sink = process.sink().unwrap();
            let output = process.take_output().unwrap();
            let (sender, lines) = mpsc::channel();
            wire::read_each(
                output,
                move |line| {
                    let _ = sender.send(line);
                    true
                },
                || {},
            );
            (sink, lines, process)
        }
        let (host, host_lines, host_process) = cat();
        let (daemon, daemon_lines, daemon_process) = cat();
        // The programs live as long as the test.
        std::mem::forget(host_process);
        std::mem::forget(daemon_process);
        (host, host_lines, daemon, daemon_lines)
    }

    #[test]
    fn a_look_at_a_screen_is_refused_while_the_case_says_so_and_passed_on_after() {
        let shared = Shared::default();
        let (host, host_lines, daemon, daemon_lines) = sinks();
        let look = r#"{"v":1,"id":"d-4","kind":"req","op":"pane.snapshot","body":{"id":"p1-worker","generation":1,"tail":12}}"#;
        shared.refuse_snapshots(true);
        shared.route_daemon(look, &host, &daemon);
        let refused: Value =
            serde_json::from_str(&daemon_lines.recv_timeout(Duration::from_secs(10)).unwrap())
                .unwrap();
        assert_eq!(
            (&refused["id"], &refused["kind"], &refused["body"]["ok"]),
            (&json!("d-4"), &json!("res"), &json!(false))
        );
        // Any other request goes on.
        let key = r#"{"v":1,"id":"d-5","kind":"req","op":"pane.input","body":{"id":"p1-worker","generation":1,"bytes":[13]}}"#;
        shared.route_daemon(key, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            key
        );
        shared.refuse_snapshots(false);
        shared.route_daemon(look, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            look
        );
        assert!(daemon_lines
            .recv_timeout(Duration::from_millis(100))
            .is_err());
    }

    #[test]
    fn a_frame_the_daemon_wrote_is_kept_and_passed_to_the_pane_host() {
        let shared = Shared::default();
        let (host, host_lines, daemon, _) = sinks();
        let open = r#"{"v":1,"id":"n-1","kind":"req","op":"pane.open","body":{"id":"p1-chief","argv":["x"]}}"#;
        shared.route_daemon(open, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            open
        );
        let seen = shared.seen();
        assert_eq!(seen.daemon, 1);
        assert_eq!(seen.opened, [json!({"id": "p1-chief", "argv": ["x"]})]);
    }

    #[test]
    fn a_word_to_the_page_that_the_board_moved_is_kept_with_its_time_and_passed_on() {
        let shared = Shared::default();
        let (host, host_lines, daemon, _daemon_lines) = sinks();
        let before = jiff::Timestamp::now().as_millisecond();
        let moved =
            r#"{"v":1,"id":"e-1","kind":"evt","op":"state.changed","body":{"reason":"core"}}"#;
        shared.route_daemon(moved, &host, &daemon);
        // A window's work written is no move of the board.
        let written = r#"{"v":1,"id":"e-2","kind":"evt","op":"state.changed","body":{"reason":"transcript"}}"#;
        shared.route_daemon(written, &host, &daemon);
        let moves = shared.seen().moves.clone();
        assert!(moves.len() == 1 && moves[0] >= before, "{moves:?}");
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            moved
        );
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            written
        );
    }

    #[test]
    fn the_process_a_window_was_opened_on_and_the_windows_the_daemon_closed_are_kept() {
        let shared = Shared::default();
        let (host, _host_lines, daemon, _daemon_lines) = sinks();
        let open = |frame: &str, pane: &str| {
            json!({
                "v": 1, "id": frame, "kind": "req", "op": "pane.open",
                "body": {"id": pane, "generation": 2, "argv": ["claude"]},
            })
            .to_string()
        };
        shared.route_daemon(&open("d-7", "p1-worker-a"), &host, &daemon);
        shared.route_daemon(&open("d-8", "p1-worker-b"), &host, &daemon);
        // The host answers the second first, and the first with no process (it failed).
        let answer = |frame: &str, body: Value| {
            json!({ "v": 1, "id": frame, "kind": "res", "op": "pane.open", "body": body })
                .to_string()
        };
        shared.route_host(
            &answer(
                "d-8",
                json!({"ok": true, "id": "p1-worker-b", "generation": 2, "pid": 4242}),
            ),
            &host,
            &daemon,
        );
        shared.route_host(
            &answer("d-7", json!({"ok": false, "error": "no such program"})),
            &host,
            &daemon,
        );
        let kill = json!({
            "v": 1, "id": "d-9", "kind": "req", "op": "pane.kill",
            "body": {"id": "p1-worker-b", "generation": 2},
        });
        shared.route_daemon(&kill.to_string(), &host, &daemon);
        let seen = shared.seen();
        assert_eq!(
            seen.pids,
            [json!({"id": "p1-worker-b", "generation": 2, "pid": 4242})]
        );
        assert!(seen.opening.is_empty(), "every open was answered");
        assert_eq!(seen.kills, [json!({"id": "p1-worker-b", "generation": 2})]);
        assert_eq!((seen.daemon, seen.host), (3, 2));
    }

    #[test]
    fn a_key_the_daemon_pressed_is_kept_with_the_time_it_was_seen_sent() {
        let shared = Shared::default();
        let (host, host_lines, daemon, _) = sinks();
        let before = jiff::Timestamp::now().as_millisecond();
        let key = |id: &str, bytes: &str| {
            format!(
                r#"{{"v":1,"id":"n-1","kind":"req","op":"pane.input","body":{{"id":"{id}","generation":1,"bytes":{bytes}}}}}"#
            )
        };
        for line in [
            key("p1-chief", "[27]"),
            key("p1-worker", "[3]"),
            key("p1-chief", "[27]"),
        ] {
            shared.route_daemon(&line, &host, &daemon);
            // Each is passed on, as every frame is.
            assert_eq!(
                host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
                line
            );
        }
        // Another request of the daemon's is no key, and nor is an answer.
        shared.route_daemon(
            r#"{"v":1,"id":"n-2","kind":"req","op":"pane.write_paste","body":{"id":"p1-chief","bytes":[27]}}"#,
            &host, &daemon,
        );
        let after = jiff::Timestamp::now().as_millisecond();
        let seen = shared.seen();
        let kept: Vec<(&str, &[u8])> = seen
            .presses
            .iter()
            .map(|press| (press.pane.as_str(), press.bytes.as_slice()))
            .collect();
        assert_eq!(
            kept,
            [
                ("p1-chief", &[27][..]),
                ("p1-worker", &[3][..]),
                ("p1-chief", &[27][..])
            ]
        );
        assert!(seen
            .presses
            .iter()
            .all(|press| (before..=after).contains(&press.at_ms)));
        assert!(seen.presses[0].at_ms <= seen.presses[2].at_ms);
    }

    /// N5: the key that empties a box a stale paste is in goes with the paste, as its
    /// `clearFirst`; the rig counts it as the key it presses, as it does `pane.input`'s.
    #[test]
    fn the_key_that_goes_with_a_paste_as_its_clear_first_is_kept_as_a_press_once_the_host_admits_it(
    ) {
        let shared = Shared::default();
        let (host, host_lines, daemon, _daemon_lines) = sinks();
        for (id, body) in [
            (
                "n-3",
                json!({"id":"p1-zeus","generation":1,"body":"words","clearFirst":"\u{3}"}),
            ),
            (
                "n-4",
                json!({"id":"p1-zeus","generation":1,"body":"words","clearFirst":"\u{3}"}),
            ),
            ("n-5", json!({"id":"p1-zeus","generation":1,"body":"words"})),
        ] {
            let line =
                json!({"v":1,"id":id,"kind":"req","op":"pane.write_paste","body":body}).to_string();
            shared.route_daemon(&line, &host, &daemon);
            assert_eq!(
                host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
                line
            );
        }
        assert!(
            shared.seen().presses.is_empty(),
            "nothing is pressed until the host admits the paste"
        );
        // The host admits the first and refuses the second; the third had no key.
        for (id, ok) in [("n-3", true), ("n-4", false), ("n-5", true)] {
            let answer =
                json!({"v":1,"id":id,"kind":"res","op":"pane.write_paste","body":{"ok":ok}})
                    .to_string();
            shared.route_host(&answer, &host, &daemon);
        }
        let seen = shared.seen();
        let kept: Vec<(&str, &[u8])> = seen
            .presses
            .iter()
            .map(|press| (press.pane.as_str(), press.bytes.as_slice()))
            .collect();
        assert_eq!(
            kept,
            [("p1-zeus", &[3][..])],
            "one press, of the paste the host admitted"
        );
    }

    #[test]
    fn the_answer_to_a_request_of_the_cases_stops_where_it_is_read() {
        let shared = Shared::default();
        let (host, host_lines, daemon, _) = sinks();
        let id = shared.next_page_id();
        assert_eq!(id, "r-test-1");
        let answer = shared.pending.expect(&id);
        shared.route_daemon(
            &format!(r#"{{"v":1,"id":"{id}","kind":"res","op":"ping","body":{{"ok":true}}}}"#),
            &host,
            &daemon,
        );
        assert_eq!(
            answer.recv_timeout(Duration::from_secs(10)).unwrap(),
            json!({"ok": true})
        );
        // One that nobody waits for any more stops too.
        shared.route_daemon(
            r#"{"v":1,"id":"r-test-9","kind":"res","op":"ping","body":{"ok":true}}"#,
            &host,
            &daemon,
        );
        // An answer to the host's own request goes on.
        let theirs = r#"{"v":1,"id":"n-7","kind":"res","op":"pane.open","body":{"ok":true}}"#;
        shared.route_daemon(theirs, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            theirs
        );
        assert!(host_lines.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn a_stall_holds_its_paste_and_every_frame_after_it_both_ways_until_it_has_lasted() {
        let shared = Shared::default();
        let (host, host_lines, daemon, daemon_lines) = sinks();
        let lasting = Duration::from_millis(600);
        shared.stall_at_paste("m-9", lasting);
        let frame = |id: &str, kind: &str, op: &str, body: Value| {
            json!({ "v": 1, "id": id, "kind": kind, "op": op, "body": body }).to_string()
        };
        let pane = json!({ "id": "p1-chief", "generation": 5 });
        // A paste of other words goes on.
        let other = frame(
            "d-1",
            "req",
            "pane.write_paste",
            json!({ "id": "p1-chief", "generation": 5, "body": "m-8" }),
        );
        shared.route_daemon(&other, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            other
        );
        // The paste it is set for begins it: that paste, what the daemon asks after it,
        // and what the host says, wait.
        let begun = Instant::now();
        let paste = frame(
            "d-2",
            "req",
            "pane.write_paste",
            json!({ "id": "p1-chief", "generation": 5, "body": "m-9" }),
        );
        let snapshot = frame("d-3", "req", "pane.snapshot", pane.clone());
        let answer = frame("d-1", "res", "pane.write_paste", json!({ "ok": true }));
        shared.route_daemon(&paste, &host, &daemon);
        shared.route_daemon(&snapshot, &host, &daemon);
        shared.route_host(&answer, &host, &daemon);
        assert!(host_lines.recv_timeout(Duration::from_millis(200)).is_err());
        assert!(daemon_lines
            .recv_timeout(Duration::from_millis(10))
            .is_err());
        assert!(!shared.stall_over());
        // Once it has lasted, they go on in the order they came.
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            paste
        );
        assert!(begun.elapsed() >= lasting);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            snapshot
        );
        assert_eq!(
            daemon_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            answer
        );
        assert!(shared.stall_over());
        // And what comes after goes on at once.
        let after = frame("d-4", "req", "pane.snapshot", pane);
        shared.route_daemon(&after, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            after
        );
    }

    #[test]
    fn a_stall_ends_at_a_second_paste_of_its_words_which_it_holds_with_the_rest() {
        let shared = Shared::default();
        let (host, host_lines, daemon, _daemon_lines) = sinks();
        shared.stall_at_paste("m-9", Duration::from_secs(600));
        let paste = |id: &str| {
            json!({ "v": 1, "id": id, "kind": "req", "op": "pane.write_paste",
                    "body": { "id": "p1-chief", "generation": 5, "body": "m-9" } })
            .to_string()
        };
        shared.route_daemon(&paste("d-1"), &host, &daemon);
        assert!(host_lines.recv_timeout(Duration::from_millis(200)).is_err());
        shared.route_daemon(&paste("d-2"), &host, &daemon);
        assert!(shared.stall_over());
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            paste("d-1")
        );
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            paste("d-2")
        );
    }

    #[test]
    fn what_a_pane_prints_is_gathered_its_exit_kept_and_the_cursor_asked_for_is_told() {
        let shared = Shared::default();
        let (host, host_lines, daemon, daemon_lines) = sinks();
        let printed = json!({
            "v": 1, "id": "e-1", "kind": "evt", "op": "pane.output",
            "body": {"id": "p1-chief", "generation": 5, "bytes": [104, 105, 0x1b, 91, 54, 110]},
        });
        shared.route_host(&printed.to_string(), &host, &daemon);
        let more = json!({
            "v": 1, "id": "e-2", "kind": "evt", "op": "pane.output",
            "body": {"id": "p1-chief", "generation": 5, "bytes": [33]},
        });
        shared.route_host(&more.to_string(), &host, &daemon);
        let exit = json!({
            "v": 1, "id": "e-3", "kind": "evt", "op": "pane.exit",
            "body": {"id": "p1-chief", "generation": 5, "code": 0},
        });
        let before = jiff::Timestamp::now().as_millisecond();
        shared.route_host(&exit.to_string(), &host, &daemon);
        let after = jiff::Timestamp::now().as_millisecond();
        {
            let seen = shared.seen();
            // When the host told it, which a look that comes later reads.
            assert_eq!(seen.exit_times.len(), 1);
            assert!((before..=after).contains(&seen.exit_times[0]));
            assert_eq!(
                seen.printed["p1-chief"].kept,
                [104, 105, 0x1b, 91, 54, 110, 33]
            );
            assert_eq!(
                seen.exits,
                [json!({"id": "p1-chief", "generation": 5, "code": 0})]
            );
            assert_eq!(seen.host, 3);
        }
        // The page's reply to the query goes to the pane host, as a request of the rig's.
        let reply: Value =
            serde_json::from_str(&host_lines.recv_timeout(Duration::from_secs(10)).unwrap())
                .unwrap();
        assert_eq!(reply["op"], "pane.reply");
        assert_eq!(reply["id"], "n-test-1");
        assert_eq!(
            reply["body"],
            json!({"id": "p1-chief", "generation": 5, "bytes": [27, 91, 49, 59, 49, 82]})
        );
        // Every frame went on to the daemon, in order.
        let passed: Vec<String> = (0..3)
            .map(|_| daemon_lines.recv_timeout(Duration::from_secs(10)).unwrap())
            .collect();
        assert_eq!(
            passed,
            [printed.to_string(), more.to_string(), exit.to_string()]
        );
    }

    #[test]
    fn every_cursor_query_in_a_joined_frame_gets_a_reply() {
        let shared = Shared::default();
        let (host, host_lines, daemon, _) = sinks();
        let printed = json!({
            "v": 1, "id": "e-1", "kind": "evt", "op": "pane.output",
            "body": {"id": "p1-chief", "generation": 5, "bytes": [27, 91, 54, 110, 27, 91, 54, 110]},
        });
        shared.route_host(&printed.to_string(), &host, &daemon);
        for _ in 0..2 {
            let line = host_lines
                .recv_timeout(Duration::from_secs(2))
                .expect("one reply per query");
            let reply: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(reply["op"], "pane.reply");
            assert_eq!(
                reply["body"],
                json!({"id": "p1-chief", "generation": 5, "bytes": [27, 91, 49, 59, 49, 82]})
            );
        }
        assert!(host_lines.recv_timeout(Duration::from_millis(100)).is_err());
    }

    #[test]
    fn a_split_cursor_query_is_kept_for_its_own_window_and_generation() {
        let shared = Shared::default();
        let (host, host_lines, daemon, _) = sinks();
        let printed = |id: &str, generation: u64, bytes: &[u8]| {
            json!({
                "v": 1, "id": "e-1", "kind": "evt", "op": "pane.output",
                "body": {"id": id, "generation": generation, "bytes": bytes},
            })
        };
        for frame in [
            printed("p1-chief", 5, b"\x1b["),
            printed("p1-other", 5, b"6n"),
            printed("p1-chief", 6, b"6n"),
            printed("p1-chief", 5, b"6n"),
        ] {
            shared.route_host(&frame.to_string(), &host, &daemon);
        }
        let line = host_lines
            .recv_timeout(Duration::from_secs(2))
            .expect("reply to split query");
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["op"], "pane.reply");
        assert_eq!(
            reply["body"],
            json!({"id": "p1-chief", "generation": 5, "bytes": [27, 91, 49, 59, 49, 82]})
        );
        assert!(host_lines.recv_timeout(Duration::from_millis(100)).is_err());

        shared.route_host(
            &printed("p1-chief", 5, b"\x1b[").to_string(),
            &host,
            &daemon,
        );
        let exit = json!({"v": 1, "id": "e-2", "kind": "evt", "op": "pane.exit", "body": {"id": "p1-chief", "generation": 5}});
        shared.route_host(&exit.to_string(), &host, &daemon);
        shared.route_host(&printed("p1-chief", 5, b"6n").to_string(), &host, &daemon);
        assert!(
            host_lines.recv_timeout(Duration::from_millis(100)).is_err(),
            "a retired prefix was reused"
        );
    }

    #[test]
    fn each_frame_a_pane_printed_is_taken_and_said_so_to_the_host_as_the_page_says_it() {
        // T-139: the host reads no more of a window whose unread output fills its budget,
        // and the rig said of none that it was read: every window of a rig froze at 1 MiB.
        let shared = Shared::default();
        let (host, host_lines, daemon, daemon_lines) = sinks();
        // A frame of half the bytes the rig takes before it says so, one of a quarter.
        let printed = |seq: u64, bytes: usize| {
            json!({
                "v": 1, "id": format!("e-{seq}"), "kind": "evt", "op": "pane.output",
                "body": {"id": "p1-zeus", "generation": 2, "seq": seq, "bytes": vec![104; bytes]},
            })
        };
        let frames = [
            printed(1, ACK_EVERY / 2),
            printed(2, ACK_EVERY / 4),
            printed(3, ACK_EVERY / 4),
            printed(4, ACK_EVERY / 2),
            printed(5, ACK_EVERY / 2),
        ];
        for frame in &frames {
            shared.route_host(&frame.to_string(), &host, &daemon);
        }
        // Said of the third, the latest of the first ACK_EVERY bytes, and of the fifth.
        for seq in [3, 5] {
            let ack: Value =
                serde_json::from_str(&host_lines.recv_timeout(Duration::from_secs(10)).unwrap())
                    .unwrap();
            assert_eq!(ack["kind"], "req");
            assert_eq!(ack["op"], "pane.ack");
            assert_eq!(
                ack["body"],
                json!({"id": "p1-zeus", "generation": 2, "seq": seq})
            );
        }
        assert!(host_lines.recv_timeout(Duration::from_millis(100)).is_err());
        // The host's answer to an ack is the rig's own, and goes no further.
        let answer = json!({"v": 1, "id": "n-test-1", "kind": "res", "op": "pane.ack", "body": {"ok": true}});
        shared.route_host(&answer.to_string(), &host, &daemon);
        let passed: Vec<String> = (0..frames.len())
            .map(|_| daemon_lines.recv_timeout(Duration::from_secs(10)).unwrap())
            .collect();
        let frames: Vec<String> = frames.iter().map(Value::to_string).collect();
        assert_eq!(passed, frames);
        assert!(daemon_lines
            .recv_timeout(Duration::from_millis(100))
            .is_err());
        assert_eq!(shared.seen().printed["p1-zeus"].kept.len(), 2 * ACK_EVERY);
    }

    #[test]
    fn what_a_window_printed_is_kept_as_its_end_from_the_start_of_a_line_and_what_went_counted() {
        // T-139: every byte a window printed was kept for the rig's life.
        let mut printed = Printed::default();
        for line in 1..=10 {
            printed.push(format!("line {line:02}\r\n").as_bytes(), 20, 10);
        }
        // Nine bytes a line: kept to 30 at most, then let go of to a line's start 20 or
        // more from the end.
        assert_eq!(printed.kept, b"line 08\r\nline 09\r\nline 10\r\n");
        assert_eq!(printed.dropped, plain(b"line 01\r\n").chars().count() * 7);
        // A line longer than what is kept is cut where the bound falls.
        let mut long = Printed::default();
        long.push(&[b'x'; 40], 20, 10);
        assert_eq!(long.kept, [b'x'; 20]);
        assert_eq!(long.dropped, 20);
    }

    #[test]
    fn what_a_window_printed_through_the_router_is_kept_to_its_bound_and_what_went_counted() {
        // T-139: `Printed::push` held the bound, and the call that keeps what the router
        // sees of a window gave it none: a window that printed for hours was kept whole.
        let shared = Shared::default();
        let (host, _host_lines, daemon, _daemon_lines) = sinks();
        // A line of 100 bytes, 655 of them to a frame, so that a cut falls at a line's start.
        let frame = format!("{}\r\n", "x".repeat(98)).repeat(655).into_bytes();
        let frames = (KEPT + SLACK) / frame.len() + 2;
        for seq in 1..=frames {
            let printed = json!({
                "v": 1, "id": format!("e-{seq}"), "kind": "evt", "op": "pane.output",
                "body": {"id": "p1-zeus", "generation": 2, "seq": seq, "bytes": frame},
            });
            shared.route_host(&printed.to_string(), &host, &daemon);
        }
        let seen = shared.seen();
        let printed = &seen.printed["p1-zeus"];
        assert!(
            (KEPT..=KEPT + SLACK).contains(&printed.kept.len()),
            "kept {} bytes of {} printed",
            printed.kept.len(),
            frames * frame.len()
        );
        assert!(printed.dropped > 0, "and what went was counted");
        assert!(printed.kept.starts_with(b"xxx"), "from a line's start");
    }

    /// A `pane.write_paste` of the daemon's, numbered `id`, of `body`, and the host's
    /// answer to it.
    fn paste(id: &str, body: &str) -> (String, String) {
        (
            json!({"v":1,"id":id,"kind":"req","op":"pane.write_paste","body":{"id":"p1-zeus","generation":1,"body":body}}).to_string(),
            json!({"v":1,"id":id,"kind":"res","op":"pane.write_paste","body":{"ok":true}}).to_string(),
        )
    }

    #[test]
    fn a_paste_caught_into_the_window_goes_to_the_host_and_its_answer_never_to_the_daemon() {
        let shared = Shared::default();
        let (host, host_lines, daemon, daemon_lines) = sinks();
        shared.catch_paste("Resumed:", Pasted::IntoTheWindow);
        // A paste that does not hold the words goes, and its answer comes back.
        let (other, answered) = paste("n-1", "[ConsensFlow m-3]\nhello");
        shared.route_daemon(&other, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            other
        );
        shared.route_host(&answered, &host, &daemon);
        assert_eq!(
            daemon_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            answered
        );
        assert!(!shared.paste_caught());

        let (caught, answer) = paste("n-2", "[ConsensFlow m-4]\nResumed: Go on");
        shared.route_daemon(&caught, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            caught
        );
        assert!(shared.paste_caught());
        shared.route_host(&answer, &host, &daemon);
        assert!(daemon_lines
            .recv_timeout(Duration::from_millis(100))
            .is_err());

        // It is caught once: the next that holds the words goes, answer and all.
        let (again, answered) = paste("n-3", "[ConsensFlow m-5]\nResumed: Go on");
        shared.route_daemon(&again, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            again
        );
        shared.route_host(&answered, &host, &daemon);
        assert_eq!(
            daemon_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            answered
        );
    }

    #[test]
    fn a_paste_caught_to_go_nowhere_never_reaches_the_host() {
        let shared = Shared::default();
        let (host, host_lines, daemon, _) = sinks();
        shared.catch_paste("Resumed:", Pasted::Nowhere);
        let (caught, _) = paste("n-1", "[ConsensFlow m-4]\nResumed: Go on");
        shared.route_daemon(&caught, &host, &daemon);
        assert!(shared.paste_caught());
        assert!(host_lines.recv_timeout(Duration::from_millis(100)).is_err());
        assert_eq!(shared.seen().daemon, 1, "it is counted, as every frame is");
    }

    /// An open frame of the daemon's, for the window `pane` at `generation`.
    fn open_of(id: &str, pane: &str, generation: u64) -> String {
        json!({ "v": 1, "id": id, "kind": "req", "op": "pane.open", "body": { "id": pane, "generation": generation } })
            .to_string()
    }

    #[test]
    fn an_open_held_before_the_host_waits_until_it_is_let_go_and_what_comes_meanwhile_goes_on() {
        let shared = Shared::default();
        let (host, host_lines, daemon, daemon_lines) = sinks();
        shared.hold_open("p1-worker", Held::TheRequest);
        // Another window's open is not held.
        let chief = open_of("d-1", "p1-chief", 1);
        shared.route_daemon(&chief, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            chief
        );
        let held = open_of("d-2", "p1-worker-amber-pine", 7);
        shared.route_daemon(&held, &host, &daemon);
        assert_eq!(
            shared.open_held(),
            Some(json!({ "id": "p1-worker-amber-pine", "generation": 7 }))
        );
        let kill = r#"{"v":1,"id":"d-3","kind":"req","op":"pane.kill","body":{"id":"p1-worker-amber-pine","generation":7}}"#;
        shared.route_daemon(kill, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            kill
        );
        assert!(shared.let_open_go(&host, &daemon));
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            held
        );
        assert_eq!(shared.open_held(), None);
        assert!(!shared.let_open_go(&host, &daemon), "one is held, once");
        // The host's answer to it goes on to the daemon, and is kept.
        assert_eq!(shared.open_answer(), None);
        let refused = r#"{"v":1,"id":"d-2","kind":"res","op":"pane.open","body":{"ok":false,"error":"closed"}}"#;
        shared.route_host(refused, &host, &daemon);
        assert_eq!(
            daemon_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            refused
        );
        assert_eq!(
            shared.open_answer(),
            Some(json!({ "ok": false, "error": "closed" }))
        );
        // The next open of the window goes on.
        let again = open_of("d-4", "p1-worker-amber-pine", 8);
        shared.route_daemon(&again, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            again
        );
    }

    #[test]
    fn the_answer_to_an_open_held_waits_until_it_is_let_go() {
        let shared = Shared::default();
        let (host, host_lines, daemon, daemon_lines) = sinks();
        shared.hold_open("p1-worker", Held::TheAnswer);
        let open = open_of("d-2", "p1-worker-amber-pine", 7);
        shared.route_daemon(&open, &host, &daemon);
        assert_eq!(
            host_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            open
        );
        assert_eq!(
            shared.open_held(),
            None,
            "nothing is held until the answer comes"
        );
        let answer = r#"{"v":1,"id":"d-2","kind":"res","op":"pane.open","body":{"ok":true,"id":"p1-worker-amber-pine","generation":7}}"#;
        shared.route_host(answer, &host, &daemon);
        assert!(daemon_lines
            .recv_timeout(Duration::from_millis(100))
            .is_err());
        assert!(shared.open_held().is_some());
        assert_eq!(shared.open_answer().unwrap()["ok"], true);
        assert!(shared.let_open_go(&host, &daemon));
        assert_eq!(
            daemon_lines.recv_timeout(Duration::from_secs(10)).unwrap(),
            answer
        );
    }

    #[test]
    fn a_windows_process_is_read_as_the_host_answers_its_open_and_kept() {
        let shared = Shared::default();
        let (host, _, daemon, _) = sinks();
        let own = std::process::id();
        let opened = |id: &str, pid: Option<u32>| {
            let mut body = json!({ "ok": true, "id": id, "generation": 1 });
            if let Some(pid) = pid {
                body["pid"] = json!(pid);
            }
            json!({ "v": 1, "id": "n-3", "kind": "res", "op": "pane.open", "body": body })
                .to_string()
        };
        shared.route_host(&opened("p1-chief", Some(own)), &host, &daemon);
        shared.route_host(&opened("p1-zeus", None), &host, &daemon);
        // Another answer is no window's open.
        shared.route_host(
            r#"{"v":1,"id":"n-4","kind":"res","op":"pane.snapshot","body":{"id":"p1-chief","generation":1,"pid":7}}"#,
            &host,
            &daemon,
        );
        let seen = shared.seen();
        assert_eq!(
            seen.roots,
            [
                Root {
                    id: json!("p1-chief"),
                    generation: json!(1),
                    identity: ThisMachine.identity(own).unwrap(),
                    job: None,
                },
                Root {
                    id: json!("p1-zeus"),
                    generation: json!(1),
                    identity: None,
                    job: None,
                },
            ]
        );
        assert!(seen.roots[0].identity.is_some());
    }

    #[test]
    fn the_answer_to_a_request_of_the_cases_to_the_pane_host_stops_there_and_a_stray_line_is_kept()
    {
        let shared = Shared::default();
        let (host, _, daemon, daemon_lines) = sinks();
        let id = shared.next_host_id();
        assert_eq!(id, "n-test-1");
        let answer = shared.pending.expect(&id);
        shared.route_host(
            &format!(
                r#"{{"v":1,"id":"{id}","kind":"res","op":"pane.input","body":{{"ok":true}}}}"#
            ),
            &host,
            &daemon,
        );
        assert_eq!(
            answer.recv_timeout(Duration::from_secs(10)).unwrap(),
            json!({"ok": true})
        );
        shared.route_host("not a frame", &host, &daemon);
        assert_eq!(shared.seen().stray, ["not a frame"]);
        assert!(daemon_lines
            .recv_timeout(Duration::from_millis(100))
            .is_err());
    }
}
