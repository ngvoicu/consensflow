//! Fakes of what the engine gives an adapter, which a test drives by hand:
//! a clock that moves only when told, randomness from a known stream, the
//! records, a pane host and a peer on loopback (`peer`) whose answers can
//! be held, programs whose answers are scripted (`children`), and a driver
//! that
//! runs begun work until it waits on one of them. Nothing here starts a
//! runtime: a wait an adapter makes on anything but these never ends, and
//! the driver says so. The one thing here that is not a fake is `server`: a
//! server on real sockets, for a test that holds a channel against the
//! system's own clock, loopback and processes, and which runs in the runtime
//! that test starts.
//!
//! Unit tests in `src/` name these `crate::testing::…`; the crate's own
//! `tests/` and other crates reach them through the `test-support` feature.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use cf_base::env::Env;
use cf_proto::agents::Harness;
use jiff::tz::TimeZone;
use serde_json::Value;

use crate::contract::{HostError, Pane, PaneHost, Records, Work};
use crate::records::{self, Boundary, Cache, Options, Reading, IDLE_MS};
use crate::seams::{Bundle, Entropy, Loopback, Ports, Probes, Processes, Services, Time};

mod admin;
pub mod base_dialog;
mod children;
pub mod corpus;
mod paste;
mod peer;
pub mod screens;
pub mod server;

/// Claude Code's window's identity of a dialog ([`crate::contract::Window::dialog_identity`]),
/// for a test window that stands in for it, so that the engine's tests hold the real rules.
pub fn claude_dialog_identity(dialog: &crate::contract::Dialog) -> crate::contract::Dialog {
    crate::claude::dialog_identity::identity(dialog)
}

/// The shared screen reader for a test window that supplies its own dialog properties.
pub fn read_dialog(
    screen: &[String],
    shows_prompt: impl FnOnce(&[String]) -> bool,
) -> Option<crate::contract::Dialog> {
    crate::shared::dialog::read(screen).map(|shown| crate::contract::Dialog {
        prompt_below: shows_prompt(&shown.below),
        ..shown.dialog
    })
}

/// Claude Code's decline of its Computer Use permission prompt
/// ([`crate::contract::Window::safe_decline`]), for a test window that stands in for it, so that
/// the engine's tests hold the real key, words and guards (T-1300).
pub fn claude_computer_use_decline(
    dialog: &crate::contract::Dialog,
) -> Option<crate::contract::Decline> {
    crate::claude::computer_use_prompt::decline(dialog)
}

pub use admin::{
    Asked, BodyEnding, CaptureAsProcesses, Delivery, Response, Said, ScriptedCapture,
    ScriptedLatest, ScriptedNetwork, Told,
};
pub use children::{called, name, named, ChildScript, Ends, ScriptedProcesses};
pub use paste::paste_answers;
pub use peer::{route, ScriptedLoopback, Sent, Served};

thread_local! {
    /// The work the driver polls now, which a wait made meanwhile belongs to.
    static POLLING: Cell<Option<usize>> = const { Cell::new(None) };
}

/// The work a wait made now belongs to: the work the driver polls.
fn polling() -> Option<usize> {
    POLLING.with(Cell::get)
}

/// The end of a wait, which a test or a fake brings about, and the work that
/// waits for it, woken then. The driver polls all its work again anyway; an
/// executor that runs only the work it is told of (tokio's, the engine's
/// kit) needs the telling.
#[derive(Default)]
pub(crate) struct Latch {
    open: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

impl Latch {
    /// Ends the wait, waking the work that waits.
    pub(crate) fn open(&self) {
        self.open.set(true);
        let waker = self.waker.borrow_mut().take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open.get()
    }

    /// Ready once open; until then the work polling is the one woken.
    pub(crate) fn poll_open(&self, context: &Context<'_>) -> Poll<()> {
        if self.open.get() {
            Poll::Ready(())
        } else {
            *self.waker.borrow_mut() = Some(context.waker().clone());
            Poll::Pending
        }
    }
}

/// A value a test gives later, and the work that waits for it, woken when it
/// comes.
pub(crate) struct Later<T> {
    value: RefCell<Option<T>>,
    waker: RefCell<Option<Waker>>,
}

impl<T> Default for Later<T> {
    fn default() -> Self {
        Self {
            value: RefCell::new(None),
            waker: RefCell::new(None),
        }
    }
}

impl<T> Later<T> {
    /// Gives the value, waking the work that waits for it.
    pub(crate) fn give(&self, value: T) {
        *self.value.borrow_mut() = Some(value);
        let waker = self.waker.borrow_mut().take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// The value once given; until then the work polling is the one woken.
    pub(crate) fn poll_take(&self, context: &Context<'_>) -> Poll<T> {
        let value = self.value.borrow_mut().take();
        match value {
            Some(value) => Poll::Ready(value),
            None => {
                *self.waker.borrow_mut() = Some(context.waker().clone());
                Poll::Pending
            }
        }
    }
}

/// `work`, which waits until `release` ends its wait: the release wakes it,
/// once, as an executor that runs only woken work needs.
#[cfg(test)]
pub(crate) fn woken_by<T>(mut work: Work<'_, T>, release: impl FnOnce()) -> T {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::Wake;

    /// A waker that counts how often it is woken.
    struct Counting(AtomicUsize);

    impl Wake for Counting {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    let count = Arc::new(Counting(AtomicUsize::new(0)));
    let waker = Waker::from(Arc::clone(&count));
    let mut context = Context::from_waker(&waker);
    assert!(
        work.as_mut().poll(&mut context).is_pending(),
        "it waits first"
    );
    release();
    assert_eq!(count.0.load(Ordering::SeqCst), 1, "the release woke it");
    match work.as_mut().poll(&mut context) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("woken and still waiting"),
    }
}

/// A wait that ends once its latch is open.
struct Flagged(Rc<Latch>);

impl Future for Flagged {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        self.0.poll_open(context)
    }
}

/// A clock that moves only when the test moves it, from a time of day it
/// starts at, and the sleeps armed on it, in the order they were armed. A
/// sleep given up (dropped) is no longer armed.
pub struct ManualTime {
    now: Cell<i64>,
    sleepers: RefCell<Vec<Sleeper>>,
}

/// A sleep armed: when it is due, the work it belongs to, and its latch.
struct Sleeper {
    due: i64,
    work: Option<usize>,
    flag: Weak<Latch>,
}

impl ManualTime {
    pub fn new(wall_ms: i64) -> Self {
        Self {
            now: Cell::new(wall_ms),
            sleepers: RefCell::new(Vec::new()),
        }
    }

    /// Ends the sleep due first, if one is due by `until`, the one armed
    /// first of those due together, moving the clock to when it was due:
    /// whether there was one. A test runs its work between one firing and
    /// the next, file work included, as Rust does file work where it is
    /// asked for. The Node recorder fires its timers the same way, and
    /// refuses a scenario where Node itself would not: timers of different
    /// lengths due together, which Node orders by its timer lists, or a
    /// work's file request or turn of Node's loop landing while a timer due
    /// with the one fired last waits, which Node would have fired first.
    pub fn fire_next(&self, until: i64) -> bool {
        let mut sleepers = self.sleepers.borrow_mut();
        sleepers.retain(|sleeper| sleeper.flag.strong_count() > 0);
        let Some(due) = sleepers.iter().map(|sleeper| sleeper.due).min() else {
            return false;
        };
        if due > until {
            return false;
        }
        self.now.set(due.max(self.now.get()));
        if let Some(first) = sleepers.iter().position(|sleeper| sleeper.due == due) {
            let fired = sleepers.remove(first).flag.upgrade();
            drop(sleepers);
            if let Some(flag) = fired {
                flag.open();
            }
        }
        true
    }

    /// How long until each sleep `work` waits on is due, in the order armed.
    pub fn waits(&self, work: usize) -> Vec<i64> {
        let now = self.now.get();
        self.sleepers
            .borrow()
            .iter()
            .filter(|sleeper| sleeper.work == Some(work) && sleeper.flag.strong_count() > 0)
            .map(|sleeper| sleeper.due - now)
            .collect()
    }

    /// Moves the clock to `until` with nothing more to fire.
    pub fn settle_at(&self, until: i64) {
        self.now.set(until.max(self.now.get()));
    }

    /// Sets the clock to `to`, back too: the machine's time being set, which the clock
    /// that does not step ([`Time::monotonic_ms`]) does not see. A test's.
    pub fn set_wall(&self, to: i64) {
        self.now.set(to);
    }
}

impl Time for ManualTime {
    fn wall_ms(&self) -> i64 {
        self.now.get()
    }

    fn sleep(&self, duration: Duration) -> Work<'_, ()> {
        let flag = Rc::new(Latch::default());
        let millis = i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
        let due = self.now.get().saturating_add(millis);
        self.sleepers.borrow_mut().push(Sleeper {
            due,
            work: polling(),
            flag: Rc::downgrade(&flag),
        });
        Box::pin(Flagged(flag))
    }
}

/// Randomness from a known stream, the bytes the Node recorder hands out
/// too (`(index * 7 + 3) % 256`), and the size of every draw, in order.
#[derive(Default)]
pub struct ScriptedEntropy {
    next: Cell<usize>,
    draws: RefCell<Vec<usize>>,
}

impl ScriptedEntropy {
    /// The size of every draw since the last time they were taken.
    pub fn take_draws(&self) -> Vec<usize> {
        std::mem::take(&mut self.draws.borrow_mut())
    }
}

impl Entropy for ScriptedEntropy {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), String> {
        let start = self.next.get();
        for (offset, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::try_from(((start + offset) * 7 + 3) % 256).unwrap_or_default();
        }
        self.next.set(start + bytes.len());
        self.draws.borrow_mut().push(bytes.len());
        Ok(())
    }
}

/// Ports handed out from a list, in order.
pub struct FixedPorts(pub RefCell<VecDeque<u16>>);

impl Ports for FixedPorts {
    fn free_loopback(&self) -> Result<u16, String> {
        self.0
            .borrow_mut()
            .pop_front()
            .ok_or_else(|| "could not choose a loopback port".to_owned())
    }
}

/// The records as the engine serves them, read here on the test's own
/// thread through a cache of readers, at the time `time` says. A look can
/// be held: it then reads the record only when released, as it is then.
pub struct LocalRecords {
    env: Env,
    time: Rc<dyn Time>,
    cache: RefCell<Cache>,
    /// The scanner of Claude's statuses, as the worker's is (it keeps nothing between looks).
    scanner: RefCell<crate::claude::Scanner>,
    hold: Cell<bool>,
    held: RefCell<VecDeque<HeldLook>>,
    /// The answers of the holders' scan wait here once taken, as a worker's pending reply does.
    holders_held: RefCell<Option<Rc<Latch>>>,
}

/// A look held: the work it belongs to, and the latch that releases it.
struct HeldLook {
    work: Option<usize>,
    flag: Rc<Latch>,
}

impl LocalRecords {
    /// Records of `env`'s harnesses; a reset named by a time of day alone
    /// is read in UTC.
    pub fn new(env: Env, time: Rc<dyn Time>) -> Self {
        let cache = Cache::new(records::open(TimeZone::UTC), IDLE_MS, time.wall_ms());
        Self {
            env,
            time,
            cache: RefCell::new(cache),
            scanner: RefCell::default(),
            hold: Cell::new(false),
            held: RefCell::new(VecDeque::new()),
            holders_held: RefCell::new(None),
        }
    }

    /// The holders' scans to come take their answer at once and hand it over only when
    /// [`LocalRecords::release_holders`] says: a worker's reply that is on its way.
    pub fn hold_holders(&self) {
        *self.holders_held.borrow_mut() = Some(Rc::new(Latch::default()));
    }

    /// Hands over the answers held, and holds no more.
    pub fn release_holders(&self) {
        if let Some(latch) = self.holders_held.borrow_mut().take() {
            latch.open();
        }
    }

    /// Whether the looks to come wait to be released.
    pub fn hold(&self, hold: bool) {
        self.hold.set(hold);
    }

    /// Releases the look held longest: whether one was.
    pub fn release(&self) -> bool {
        let look = self.held.borrow_mut().pop_front();
        look.is_some_and(|look| {
            look.flag.open();
            true
        })
    }

    /// How many held looks `work` waits on.
    pub fn waits(&self, work: usize) -> usize {
        self.held
            .borrow()
            .iter()
            .filter(|look| look.work == Some(work))
            .count()
    }
}

impl Records for LocalRecords {
    fn claude_statuses<'a>(
        &'a self,
        folder: &'a str,
    ) -> Work<'a, Vec<(u32, crate::contract::ProcessStatus)>> {
        Box::pin(async move { self.scanner.borrow_mut().statuses(folder) })
    }

    fn claude_holders<'a>(
        &'a self,
        folder: &'a str,
        session: &'a str,
    ) -> Work<'a, Option<Vec<u32>>> {
        let held = self.holders_held.borrow().clone();
        Box::pin(async move {
            let answer = self.scanner.borrow_mut().holders(folder, session);
            if let Some(latch) = held {
                Flagged(latch).await;
            }
            answer
        })
    }

    fn look<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
        options: &'a Options,
    ) -> Work<'a, Arc<Reading>> {
        let held = self.hold.get().then(|| {
            let flag = Rc::new(Latch::default());
            self.held.borrow_mut().push_back(HeldLook {
                work: polling(),
                flag: Rc::clone(&flag),
            });
            Flagged(flag)
        });
        Box::pin(async move {
            if let Some(released) = held {
                released.await;
            }
            let now = self.time.wall_ms();
            self.cache
                .borrow_mut()
                .look(harness, session, &self.env, options, now)
        })
    }

    fn has_transcript<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
    ) -> Work<'a, Result<bool, String>> {
        Box::pin(async move { records::has_transcript(harness, session, &self.env) })
    }

    fn transcript_boundary<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
    ) -> Work<'a, Result<Option<Boundary>, String>> {
        Box::pin(async move { records::transcript_boundary(harness, session, &self.env) })
    }

    fn transcript_left<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
    ) -> Work<'a, Result<Option<Boundary>, String>> {
        Box::pin(async move { records::transcript_left(harness, session, &self.env) })
    }
}

/// A host's answer to a request, or why it never came.
type Reply = Result<Value, HostError>;

/// Where a held request's answer is put when it is released.
type Hold = Rc<Later<Reply>>;

/// What a scripted host answers a request with.
#[derive(Debug, Clone)]
pub enum Answer {
    /// At once.
    Now(Reply),
    /// When the test releases it.
    Held,
}

/// A pane host that answers each request with the next answer scripted for
/// its operation, at once or when released, and keeps what it was asked.
/// A request with no answer left fails, as Node's scripted host threw. It
/// admits every hand-over until the test says it admits none
/// ([`ScriptedHost::refuse_hand_overs`]), as the engine's host does once a
/// project closes, and counts how often it was asked.
#[derive(Default)]
pub struct ScriptedHost {
    answers: RefCell<HashMap<String, VecDeque<Answer>>>,
    asked: RefCell<Vec<(String, Value)>>,
    held: RefCell<VecDeque<HeldRequest>>,
    refusing: Cell<bool>,
    admissions: Cell<usize>,
    broker_handovers: Cell<usize>,
    broker_failures: Cell<usize>,
    pub reports: Cell<usize>,
}

/// A request held: its operation, the work it belongs to, and where its
/// answer is put.
struct HeldRequest {
    op: String,
    work: Option<usize>,
    hold: Hold,
}

impl ScriptedHost {
    /// From now on the host admits no hand-over ([`PaneHost::admits`]).
    pub fn refuse_hand_overs(&self) {
        self.refusing.set(true);
    }

    /// How often the host was asked whether it admits a hand-over.
    pub fn admissions(&self) -> usize {
        self.admissions.get()
    }

    pub fn broker_handovers(&self) -> usize {
        self.broker_handovers.get()
    }

    pub fn broker_failures(&self) -> usize {
        self.broker_failures.get()
    }

    /// Scripts the next answers to `op`, after those scripted already.
    pub fn answer(&self, op: &str, answers: impl IntoIterator<Item = Answer>) {
        self.answers
            .borrow_mut()
            .entry(op.to_owned())
            .or_default()
            .extend(answers);
    }

    /// The requests asked since the last time they were taken.
    pub fn take_asked(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.asked.borrow_mut())
    }

    /// The operations with answers scripted and not yet asked for.
    pub fn unused(&self) -> Vec<String> {
        let mut unused: Vec<String> = self
            .answers
            .borrow()
            .iter()
            .filter(|(_, left)| !left.is_empty())
            .map(|(op, _)| op.clone())
            .collect();
        unused.sort();
        unused
    }

    /// Answers the request to `op` held longest: whether one was.
    pub fn release(&self, op: &str, answer: Reply) -> bool {
        let mut held = self.held.borrow_mut();
        let Some(at) = held.iter().position(|request| request.op == op) else {
            return false;
        };
        let request = held.remove(at);
        drop(held);
        if let Some(request) = request {
            request.hold.give(answer);
        }
        true
    }

    /// The operations of the held requests `work` waits on, in the order asked.
    pub fn waits(&self, work: usize) -> Vec<String> {
        self.held
            .borrow()
            .iter()
            .filter(|request| request.work == Some(work))
            .map(|request| request.op.clone())
            .collect()
    }
}

/// A held request's answer, once given.
struct Slot(Hold);

impl Future for Slot {
    type Output = Reply;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        self.0.poll_take(context)
    }
}

impl PaneHost for ScriptedHost {
    fn request<'a>(&'a self, op: &'a str, body: Value) -> Work<'a, Result<Value, HostError>> {
        self.asked.borrow_mut().push((op.to_owned(), body));
        let next = self
            .answers
            .borrow_mut()
            .get_mut(op)
            .and_then(VecDeque::pop_front);
        match next {
            Some(Answer::Now(answer)) => Box::pin(async move { answer }),
            Some(Answer::Held) => {
                let slot = Rc::new(Later::default());
                self.held.borrow_mut().push_back(HeldRequest {
                    op: op.to_owned(),
                    work: polling(),
                    hold: Rc::clone(&slot),
                });
                Box::pin(Slot(slot))
            }
            None => {
                let message = format!("no answer for {op}");
                Box::pin(async move {
                    Err(HostError {
                        error: None,
                        message,
                    })
                })
            }
        }
    }

    fn admits(&self) -> bool {
        self.admissions.set(self.admissions.get() + 1);
        !self.refusing.get()
    }

    fn hand_over_to_broker(&self) -> bool {
        self.broker_handovers.set(self.broker_handovers.get() + 1);
        self.admits()
    }

    fn broker_send_failed(&self) {
        self.broker_failures.set(self.broker_failures.get() + 1);
    }

    fn delivery_reported(&self, _pane: &Pane) {
        self.reports.set(self.reports.get() + 1);
    }
}

/// A pane host that answers each request as `answer` says, at once, and
/// keeps what it was asked.
pub struct AnsweringHost<F> {
    answer: F,
    pub asked: RefCell<Vec<(String, Value)>>,
    pub reports: Cell<usize>,
    pub handovers: Cell<usize>,
    pub send_failures: Cell<usize>,
    pub send_unknowns: Cell<usize>,
}

impl<F: Fn(&str) -> Result<Value, HostError>> AnsweringHost<F> {
    pub fn new(answer: F) -> Self {
        Self {
            answer,
            asked: RefCell::new(Vec::new()),
            reports: Cell::new(0),
            handovers: Cell::new(0),
            send_failures: Cell::new(0),
            send_unknowns: Cell::new(0),
        }
    }
}

impl<F: Fn(&str) -> Result<Value, HostError>> PaneHost for AnsweringHost<F> {
    fn request<'a>(&'a self, op: &'a str, body: Value) -> Work<'a, Result<Value, HostError>> {
        self.asked.borrow_mut().push((op.to_owned(), body));
        let answer = (self.answer)(op);
        Box::pin(async move { answer })
    }

    fn delivery_reported(&self, _pane: &Pane) {
        self.reports.set(self.reports.get() + 1);
    }

    fn hand_over_to_broker(&self) -> bool {
        self.handovers.set(self.handovers.get() + 1);
        true
    }
    fn broker_send_failed(&self) {
        self.send_failures.set(self.send_failures.get() + 1);
    }
    fn send_admission_unknown(&self) {
        self.send_unknowns.set(self.send_unknowns.get() + 1);
    }
}

/// Whether a launch's plan is being made on a thread of its own (`shared::off_thread`) and is
/// still waited for on this thread.
pub fn plans_under_way() -> bool {
    crate::shared::off_thread::under_way()
}

/// `work`, done: it must not wait on anything a test did not give it, and a test that gave it
/// something to wait on uses a [`Driver`]. What a launch's plan makes on a thread of its own
/// (`shared::off_thread`) is waited for, as the engine's thread waits for it: the work is polled
/// again only once it was woken, and one that is pending with no call of its own outstanding and
/// no wake fails at once.
pub fn finished<T>(mut work: Work<'_, T>) -> T {
    let woken = std::sync::Arc::new(Woken::new());
    let waker = Waker::from(std::sync::Arc::clone(&woken));
    let mut context = Context::from_waker(&waker);
    loop {
        crate::shared::off_thread::took_awaiting();
        if let Poll::Ready(value) = work.as_mut().poll(&mut context) {
            return value;
        }
        assert!(
            woken.wait(crate::shared::off_thread::took_awaiting()),
            "work that waited on nothing it was given"
        );
    }
}

/// How long a wake of work that waits on a thread of its own is waited for.
const WOKEN_WITHIN: std::time::Duration = std::time::Duration::from_secs(20);

/// A wake, remembered: the thread that polls waits for it and for nothing else.
struct Woken {
    thread: std::thread::Thread,
    woken: std::sync::atomic::AtomicBool,
}

impl Woken {
    fn new() -> Self {
        Self {
            thread: std::thread::current(),
            woken: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Whether a wake came since the last look, which takes it.
    fn took(&self) -> bool {
        self.woken.swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    /// Waits for the next wake, one already there is taken: whether one came. None is waited
    /// for where the polls found no call of theirs outstanding (`awaiting`), which a wake could
    /// come from; a call that does not end in [`WOKEN_WITHIN`] fails the test.
    fn wait(&self, awaiting: bool) -> bool {
        let began = std::time::Instant::now();
        loop {
            if self.took() {
                return true;
            }
            if !awaiting {
                return false;
            }
            assert!(
                began.elapsed() < WOKEN_WITHIN,
                "a call made off the thread did not end in its time"
            );
            std::thread::park_timeout(std::time::Duration::from_millis(10));
        }
    }
}

impl std::task::Wake for Woken {
    fn wake(self: std::sync::Arc<Self>) {
        self.woken.store(true, std::sync::atomic::Ordering::SeqCst);
        self.thread.unpark();
    }
}

/// What a prepared window is launched with (its arguments, the variables it
/// adds and the ones it drops), with `root`, the throwaway home it was made
/// in, taken out of every word, and the hash of a bundle published under it
/// (which is named by what its files say of that home): two homes of one make,
/// with fakes of one make, give two launches that read the same where nothing
/// differs between them.
pub fn unrooted(
    plan: &crate::contract::Prepared,
    root: &str,
) -> (Vec<String>, Vec<(String, String)>, Vec<String>) {
    let hash = regex::Regex::new("[0-9a-f]{64}").expect("a pattern");
    let without = |text: &String| {
        hash.replace_all(&text.replace(root, "<home>"), "<hash>")
            .into_owned()
    };
    (
        plan.argv.iter().map(without).collect(),
        plan.env
            .iter()
            .map(|(name, value)| (name.clone(), without(value)))
            .collect(),
        plan.drop_env.clone(),
    )
}

/// Work begun, as the driver holds it.
type Begun<T> = Pin<Box<dyn Future<Output = T>>>;

/// Work begun and not yet settled, run by hand: each is polled until it
/// waits on something a test releases, or settles.
pub struct Driver<T> {
    begun: Vec<(usize, Begun<T>)>,
}

impl<T> Default for Driver<T> {
    fn default() -> Self {
        Self { begun: Vec::new() }
    }
}

impl<T> Driver<T> {
    /// Begins `work`, named `id`.
    pub fn begin(&mut self, id: usize, work: impl Future<Output = T> + 'static) {
        self.begun.push((id, Box::pin(work)));
    }

    /// Runs every begun work until none moves: what settled, in the order
    /// it was begun. What waits on a thread of its own (`shared::off_thread`) is waited
    /// for, by its wake: nothing else wakes work polled by hand.
    pub fn run(&mut self) -> Vec<(usize, T)> {
        let woken = std::sync::Arc::new(Woken::new());
        let waker = Waker::from(std::sync::Arc::clone(&woken));
        let mut context = Context::from_waker(&waker);
        let mut settled = Vec::new();
        loop {
            let mut moved = false;
            let mut index = 0;
            crate::shared::off_thread::took_awaiting();
            while index < self.begun.len() {
                POLLING.with(|polling| polling.set(Some(self.begun[index].0)));
                let polled = self.begun[index].1.as_mut().poll(&mut context);
                POLLING.with(|polling| polling.set(None));
                if let Poll::Ready(value) = polled {
                    let (id, _) = self.begun.remove(index);
                    settled.push((id, value));
                    moved = true;
                } else {
                    index += 1;
                }
            }
            let awaiting = crate::shared::off_thread::took_awaiting();
            if moved || woken.took() {
                continue;
            }
            // What was polled waits on no call of its own: nothing here will wake it.
            if !woken.wait(awaiting) {
                return settled;
            }
        }
    }

    /// The work begun and still waiting, by name.
    pub fn pending(&self) -> Vec<usize> {
        self.begun.iter().map(|(id, _)| *id).collect()
    }
}

/// When a scenario's clock starts: 2026-09-19T12:00:00Z, as the Node
/// recorder's does.
pub const EPOCH_MS: i64 = 1_789_819_200_000;

/// A look long after any file a test writes was written: whatever the file's
/// time, it is settled ([`cf_base::file::settled`]).
pub const LONG_AFTER_MS: i64 = i64::MAX;

/// How long a launch given in a test has for its first message: what the
/// daemon allows by default, three minutes (`Limits::default` of the engine).
pub const FIRST_MESSAGE_MS: i64 = 180_000;

/// The fakes a test drives, and the services an adapter is built with of
/// them.
pub struct Fakes {
    pub time: Rc<ManualTime>,
    pub entropy: Rc<ScriptedEntropy>,
    pub records: Rc<LocalRecords>,
    pub ports: Rc<FixedPorts>,
    pub loopback: Rc<ScriptedLoopback>,
    pub processes: Rc<ScriptedProcesses>,
}

impl Fakes {
    /// Fakes for windows that run with `env`, the clock at [`EPOCH_MS`],
    /// the ports from 41_000 up.
    pub fn new(env: &Env) -> Self {
        let time = Rc::new(ManualTime::new(EPOCH_MS));
        let records = Rc::new(LocalRecords::new(
            env.clone(),
            Rc::clone(&time) as Rc<dyn Time>,
        ));
        Self {
            time,
            entropy: Rc::new(ScriptedEntropy::default()),
            records,
            ports: Rc::new(FixedPorts(RefCell::new((41_000..41_100).collect()))),
            loopback: Rc::new(ScriptedLoopback::default()),
            processes: Rc::new(ScriptedProcesses::default()),
        }
    }

    /// The services of these fakes, for windows that run with `env`, the
    /// bundle under `root`.
    pub fn services(&self, env: &Env, root: &Path) -> Services {
        Services {
            env: env.clone(),
            records: Rc::clone(&self.records) as Rc<dyn Records>,
            time: Rc::clone(&self.time) as Rc<dyn Time>,
            entropy: Rc::clone(&self.entropy) as Rc<dyn Entropy>,
            ports: Rc::clone(&self.ports) as Rc<dyn Ports>,
            loopback: Rc::clone(&self.loopback) as Rc<dyn Loopback>,
            processes: Rc::clone(&self.processes) as Rc<dyn Processes>,
            probes: Rc::new(Probes::default()),
            bundle: bundle(root),
            // Node's recorder runs in the machine's zone, so no scenario can
            // name a time of day without one: any zone serves.
            zone: TimeZone::UTC,
        }
    }
}

/// A bundle under `root` (`$ROOT/bundle`), as the Node recorder names its own.
pub fn bundle(root: &Path) -> Bundle {
    let bin = root.join("bundle").join("bin");
    let cf = bin.join(if cfg!(windows) { "cf.exe" } else { "cf" });
    let pane_cf = cf.to_string_lossy().replace('\\', "/");
    Bundle { bin, cf, pane_cf }
}

/// A stand-in CLI at `file` (`fakeExecutable`, tests/helpers.mjs): a shell
/// script on POSIX, a `.cmd` on Windows. The path it is found at.
pub fn fake_executable(file: &Path) -> PathBuf {
    if cfg!(windows) {
        let mut shim = file.as_os_str().to_owned();
        shim.push(".cmd");
        fs::write(&shim, "@echo off\r\nexit /b 0\r\n").expect("a stand-in written");
        return PathBuf::from(shim);
    }
    fs::write(file, "#!/bin/sh\nexit 0\n").expect("a stand-in written");
    #[cfg(unix)]
    fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o755))
        .expect("a stand-in made executable");
    file.to_path_buf()
}

/// A stand-in a window can open on: on Windows the shape of an npm shim
/// ([`npm_shim_stand_in`]); elsewhere [`fake_executable`]'s script.
pub fn fake_window_executable(file: &Path) -> PathBuf {
    if cfg!(windows) {
        npm_shim_stand_in(file)
    } else {
        fake_executable(file)
    }
}

/// The shape of an npm shim, written wherever the test runs so that what opens
/// a window on it is held on every system: naming node and a script beside
/// it, the only `.cmd` `pane_argv` opens (a bare one is refused as no window
/// could run it), as Node's rig writes its stand-in. A shim that names node
/// runs on the one beside it, else the one on the PATH: ConsensFlow bundles
/// none and no variable names one, so the stand-in brings its own, an empty
/// `node.exe` that nothing runs (a test that opens a window answers for the
/// pane host itself). The path of the `.cmd`.
pub fn npm_shim_stand_in(file: &Path) -> PathBuf {
    let script = file.with_extension("js");
    fs::write(&script, "").expect("a stand-in's script written");
    fs::write(file.with_file_name("node.exe"), "").expect("a stand-in's node written");
    let name = script
        .file_name()
        .expect("a stand-in's script has a name")
        .to_string_lossy()
        .into_owned();
    let mut shim = file.as_os_str().to_owned();
    shim.push(".cmd");
    fs::write(
        &shim,
        format!("@echo off\r\n\"%_prog%\" \"%dp0%\\{name}\" %*\r\n"),
    )
    .expect("a stand-in written");
    PathBuf::from(shim)
}

/// A live process of the test's own besides the test, ended with it.
pub struct OtherProcess(std::process::Child);

impl OtherProcess {
    /// Started as every program here is, holding nothing of the test's but its streams: a
    /// test that opens a socket on another thread meanwhile is not left it for ten minutes.
    pub fn start() -> Self {
        let (program, args) = if cfg!(windows) {
            ("ping", vec!["-n", "600", "127.0.0.1"])
        } else {
            ("sleep", vec!["600"])
        };
        let run = cf_process::Run {
            program: program.into(),
            args: args.into_iter().map(Into::into).collect(),
            verbatim: false,
        };
        let mut command = run.command();
        cf_process::hold_only_the_streams(&mut command);
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null());
        Self(command.spawn().expect("a second process started"))
    }

    pub fn pid(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for OtherProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A look at `pane` taken from what a test's scripted `host` answers to `pane.snapshot`: where
/// the answer names no `seen`, `typed` or `bottom`, they are given (a `seen` made of the lines and
/// the cursor, as the real host's is), so that an answer a test wrote before looks existed reads
/// as the look it stands for. A host that does not answer, or says not ok, gives none.
pub async fn look_of_scripted(
    host: &dyn PaneHost,
    pane: &Pane,
) -> Result<crate::Look, crate::NoLook> {
    use std::hash::{Hash, Hasher};
    let request = serde_json::json!({
        "id": pane.id, "generation": pane.generation, "bottom": cf_proto::panes::BOTTOM_LINES,
    });
    let mut snapshot = host
        .request("pane.snapshot", request)
        .await
        .map_err(|_| crate::NoLook::NoAnswer)?;
    if let Some(answer) = snapshot.as_object_mut() {
        answer
            .entry("bottom")
            .or_insert_with(|| serde_json::json!([]));
        answer
            .entry("typed")
            .or_insert_with(|| serde_json::json!(0));
        // A host that says nothing of whether it is current is read as current.
        answer
            .entry("outputCaughtUp")
            .or_insert_with(|| serde_json::json!(true));
        // A host that says nothing of its screen's quiet is read as one long still.
        answer
            .entry("screenQuietMs")
            .or_insert_with(|| serde_json::json!(60_000));
        if !answer.contains_key("seen") {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            answer["bottom"].to_string().hash(&mut hasher);
            answer
                .get("cursor")
                .map(ToString::to_string)
                .hash(&mut hasher);
            answer.insert(
                "seen".to_owned(),
                serde_json::json!(format!("{:016x}", hasher.finish())),
            );
        }
    }
    crate::Look::of(&snapshot)
}

/// What a prepared launch is to the window it opens, as one line each: its arguments, what its
/// environment adds and drops, the conversation it opens on, and the whole of each file those
/// name. A launch of `role` and one of another have the role's name in a path
/// (`consensflow-<role>`) and nowhere else where they are the same window, so the name is
/// said as `ROLE` and the home it is made in `HOME`, and two launches that differ in nothing else read the same: the proof that
/// a harness's adapter opens a lead's window as the chief's and never as a member's.
pub fn shape_of(plan: &crate::contract::Prepared, role: &str, home: &str) -> Vec<String> {
    // The role's name in a path and in the sentence a sub-agent is told (`ConsensFlow <role>`),
    // and a session's token, which each launch draws anew.
    let said = |text: &str| {
        let canonical = fs::canonicalize(home).map_or_else(
            |_| home.to_owned(),
            |home| home.to_string_lossy().into_owned(),
        );
        // A Windows home is also written with forward slashes, and inside JSON with its
        // backslashes doubled.
        let mut text = text.to_owned();
        for spelled in [canonical.as_str(), home] {
            for form in [
                spelled.to_owned(),
                spelled.replace('\\', "/"),
                spelled.replace('\\', "\\\\"),
            ] {
                text = text.replace(&form, "HOME");
            }
        }
        let text = text
            .replace(&format!("consensflow-{role}"), "consensflow-ROLE")
            .replace(&format!("ConsensFlow {role};"), "ConsensFlow ROLE;");
        let mut said = String::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find("\"token\":\"") {
            let from = at + "\"token\":\"".len();
            said.push_str(&rest[..from]);
            said.push('…');
            rest = &rest[from..];
            rest = rest.find('"').map_or("", |end| &rest[end..]);
        }
        said + rest
    };
    let mut shape = Vec::new();
    let files = |value: &str, shape: &mut Vec<String>| {
        let path = Path::new(value);
        if path.is_file() {
            if let Ok(content) = fs::read_to_string(path) {
                shape.push(format!("file {}: {}", said(value), said(&content)));
            }
        }
    };
    for word in &plan.argv {
        shape.push(format!("arg {}", said(word)));
        files(word, &mut shape);
    }
    for (name, value) in &plan.env {
        shape.push(format!("env {name}={}", said(value)));
        files(value, &mut shape);
    }
    for name in &plan.drop_env {
        shape.push(format!("drop {name}"));
    }
    shape.push(format!("session {:?}", plan.native_session));
    shape
}

/// Panics naming each line of `shape` that `other` lacks and the reverse, where the two differ.
#[track_caller]
pub fn assert_same_shape(shape: &[String], other: &[String]) {
    if shape == other {
        return;
    }
    let lacks = |from: &[String], to: &[String]| {
        from.iter()
            .filter(|line| !to.contains(line))
            .cloned()
            .collect::<Vec<_>>()
    };
    panic!(
        "the two launches differ:\n only in the first: {:#?}\n only in the second: {:#?}",
        lacks(shape, other),
        lacks(other, shape)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A future that is pending with nobody to wake it must fail at once, never be polled again
    /// and pass (T-2232, finding 8).
    #[test]
    #[should_panic(expected = "work that waited on nothing it was given")]
    fn work_pending_with_no_wake_fails_though_it_would_be_ready_when_polled_again() {
        let mut polls = 0;
        finished(Box::pin(std::future::poll_fn(move |_| {
            polls += 1;
            if polls == 1 {
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })));
    }

    #[test]
    fn a_sleep_ends_when_the_clock_reaches_it_and_one_given_up_is_forgotten() {
        let time = Rc::new(ManualTime::new(1_000));
        let mut driver = Driver::default();
        let clock = Rc::clone(&time);
        driver.begin(0, async move {
            clock.sleep(Duration::from_millis(20)).await;
            clock.wall_ms()
        });
        let given_up = time.sleep(Duration::from_millis(10));
        drop(given_up);
        assert!(driver.run().is_empty());
        assert_eq!(time.waits(0), [20], "the 10 ms sleep given up is no wait");
        assert!(
            time.fire_next(1_050),
            "the 20 ms sleep, the 10 ms one forgotten"
        );
        assert_eq!(driver.run(), [(0, 1_020)]);
        assert!(!time.fire_next(1_050));
    }

    #[test]
    fn sleeps_due_together_end_one_at_a_time_in_the_order_armed() {
        let time = Rc::new(ManualTime::new(0));
        let order = Rc::new(RefCell::new(Vec::new()));
        let mut driver = Driver::default();
        for (id, name) in [(0, "first"), (1, "second")] {
            let (clock, order) = (Rc::clone(&time), Rc::clone(&order));
            driver.begin(id, async move {
                clock.sleep(Duration::from_millis(10)).await;
                order.borrow_mut().push(name);
            });
        }
        assert!(driver.run().is_empty());
        assert!(time.fire_next(10));
        assert_eq!(driver.run(), [(0, ())]);
        assert_eq!(*order.borrow(), ["first"], "the second still armed");
        assert!(time.fire_next(10));
        assert_eq!(driver.run(), [(1, ())]);
    }

    #[test]
    fn a_scenario_s_clock_starts_at_the_instant_node_s_does() {
        assert_eq!(cf_base::time::parse("2026-09-19T12:00:00Z"), Some(EPOCH_MS));
    }

    #[test]
    fn the_stream_is_known_and_every_draw_counted() {
        let entropy = ScriptedEntropy::default();
        let mut bytes = [0; 3];
        entropy.fill(&mut bytes).unwrap();
        assert_eq!(bytes, [3, 10, 17]);
        entropy.fill(&mut [0; 16]).unwrap();
        assert_eq!(entropy.take_draws(), [3, 16]);
        assert!(entropy.take_draws().is_empty());
    }

    #[test]
    fn a_sleep_a_held_request_and_a_held_look_wake_the_work_that_waits_when_they_end() {
        let time = ManualTime::new(1_000);
        woken_by(time.sleep(Duration::from_millis(5)), || {
            assert!(time.fire_next(i64::MAX));
        });
        let host = ScriptedHost::default();
        host.answer("pane.claim", [Answer::Held]);
        let answered = woken_by(host.request("pane.claim", serde_json::json!({})), || {
            assert!(host.release("pane.claim", Ok(serde_json::json!(1))));
        });
        assert_eq!(answered.ok(), Some(serde_json::json!(1)));
        let records = LocalRecords::new(
            Env::from_vars([("HOME", "/nowhere")]),
            Rc::new(ManualTime::new(0)),
        );
        records.hold(true);
        let options = Options::default();
        woken_by(records.look(Harness::Claude, "s", &options), || {
            assert!(records.release());
        });
    }

    #[test]
    fn a_held_request_waits_for_its_answer() {
        let host = Rc::new(ScriptedHost::default());
        host.answer("pane.claim", [Answer::Held]);
        let mut driver = Driver::default();
        let asking = Rc::clone(&host);
        driver.begin(4, async move {
            asking
                .request("pane.claim", serde_json::json!({}))
                .await
                .unwrap()
        });
        assert!(driver.run().is_empty());
        assert_eq!(driver.pending(), [4]);
        assert!(host.release("pane.claim", Ok(serde_json::json!({ "ok": true }))));
        assert_eq!(driver.run(), [(4, serde_json::json!({ "ok": true }))]);
    }

    #[test]
    fn a_window_opens_on_the_npm_shim_stand_in_in_an_environment_with_only_its_folder_on_the_path()
    {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path();
        let shim = npm_shim_stand_in(&folder.join("claude"));
        // The daemons of the tests are given a Windows environment of this
        // shape: no Node named anywhere, and no other folder to look in.
        let env = Env::from_vars([("OS", "Windows_NT"), ("PATH", folder.to_str().unwrap())]);
        let argv = [shim.to_string_lossy().into_owned(), "--x".to_owned()];
        let text = |file: &str| folder.join(file).to_string_lossy().into_owned();
        assert_eq!(
            cf_process::pane_argv(&argv, &env),
            Ok(vec![text("node.exe"), text("claude.js"), "--x".to_owned()])
        );
    }
}
