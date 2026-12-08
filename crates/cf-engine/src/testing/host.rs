//! A pane host that opens nothing real and ends panes when told to: the twin of
//! `fakeHost` in Node's dispatcher suite. What a call does and reads, it does
//! when called, as the JavaScript fake's async functions did up to their first
//! wait; each answer comes a turn later, as their promises did, and a turn more
//! for each wait inside them (`open` waits on its hold, `kill` on each engine
//! told of the exit); and every call is written down in the Node traces' shape.
//! A test that held calls until it let them go (`hold`) says which, and when
//! ([`FakeHost::open_holds`], [`FakeHost::request_holds`]).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use cf_base::startup::StartRefusal;
use cf_harness::contract::{HostError, Pane, PaneHost, Work};
use cf_proto::panes::{BackgroundProcess, PaneExit, PossiblyLeft};
use serde_json::{json, Map, Value};

use super::executor::Gate;
use super::holds::{Holds, Wrapped};
use super::recorder::Recorder;
use crate::dispatcher::Dispatcher;
use crate::host::{EngineHost, Killed, OpenPane, Opened};
use crate::runtime::next_turn;

/// What the test's pane host does, and what it was asked.
#[derive(Default)]
pub struct FakeHost {
    recorder: Recorder,
    /// Where exits go: each engine made, in order (`host.onExit` of each).
    engines: RefCell<Vec<Weak<Dispatcher>>>,
    opened: RefCell<Vec<OpenPane>>,
    killed: RefCell<Vec<Pane>>,
    requests: RefCell<Vec<(String, Value)>>,
    /// The next open is refused.
    pub refuse: Cell<bool>,
    /// The words the next refused open is refused with, instead of "refused by the test": what
    /// a host says of a program it could not start (its path, for one).
    pub refused_with: RefCell<Option<String>>,
    /// The open is refused as a program that cannot be run as it is: the person's words and
    /// the kind of failure (`Opened::Unrunnable`), the next time `refuse` is set.
    pub unrunnable_with: RefCell<Option<StartRefusal>>,
    /// The next open is not answered by its deadline: its window opens all the same,
    /// as a loaded host's does after the daemon stopped waiting.
    pub unanswered: Cell<bool>,
    /// A kill is refused: the window stays, and no exit comes.
    pub refuse_kills: Cell<bool>,
    /// Keys (`pane.input`) are refused: they are asked, and none is taken.
    pub refuse_keys: Cell<bool>,
    /// A paste is refused without writing it.
    pub refuse_pastes: Cell<bool>,
    /// A paste is refused at the host's gate without writing it, with this code and cause
    /// (`look-again` and `box-changed`, or `unsent-text` and its words), as the pane host
    /// answers a paste whose licensing look is no longer true.
    pub paste_refused_as: RefCell<Option<(String, String)>>,
    /// The host cannot tell whether a paste reached the pane.
    pub uncertain_pastes: Cell<bool>,
    /// How a paste that went in is said to have gone (`paste` in the host's answer): a report
    /// as the pane host sends one.
    pub paste_report: RefCell<Option<Value>>,
    /// How many of the next pastes the host writes with no Enter, the window having drawn nothing
    /// of them: answered `unechoed` as the pane host answers a paste that asked for its echo.
    pub unechoed_pastes: Cell<usize>,
    /// An open waits for this gate.
    pub hold: RefCell<Option<Gate>>,
    /// The window of this handle exits as the next open is answered: the
    /// host sends the exit first, in the same read as its answer.
    pub exit_after_open: RefCell<Option<String>>,
    /// A kill of the window of this generation waits for the gate, and is
    /// made once it opens.
    pub hold_kill: RefCell<Option<(u64, Gate)>>,
    /// Kills held one by one, in the order they are asked: a kill of the window of a
    /// generation takes the first of these of its generation, waits for its gate, and
    /// is refused where it says `true` ([`FakeHost::hold_kills`]).
    held_kills: RefCell<Vec<(u64, Gate, bool)>>,
    /// A kill's exit is held until the test sends it.
    pub hold_exits: Cell<bool>,
    /// What `pane.snapshot` answers besides `ok` ([`FakeHost::set_snapshot`]).
    snapshot: RefCell<Map<String, Value>>,
    /// The panes the engine looked at for how long they had printed nothing
    /// ([`EngineHost::quiet`]), in order.
    quiet_looks: RefCell<Vec<Pane>>,
    /// The panes the engine looked at for a dialog of their harness
    /// ([`EngineHost::screen`]), in order.
    screen_looks: RefCell<Vec<Pane>>,
    /// The panes the engine took a look at the input box of ([`EngineHost::look`]), in order.
    looks: RefCell<Vec<Pane>>,
    /// The box the test says the window's screen shows ([`FakeHost::shows_box`]).
    shown_box: RefCell<Option<cf_harness::contract::InputBox>>,
    /// The host answers no look: a snapshot it did not give in time.
    pub looks_fail: Cell<bool>,
    /// How many alerts the system has on screen, as `pane.alerts` answers it
    /// ([`FakeHost::set_alerts`]): none said, unless the test says.
    alerts: Cell<Option<usize>>,
    /// How often the engine asked ([`EngineHost::alerts`]).
    alert_looks: Cell<usize>,
    /// What every exit says besides which pane ended
    /// ([`FakeHost::exits_showing`]): the program's code and signal, and the
    /// lines its screen ended with.
    exit_says: RefCell<ExitSays>,
    /// The window's process, when the test names one.
    pub pid: Cell<Option<u32>>,
    /// What a test's own `request` does first, given the request it wraps.
    pub on_request: RefCell<Option<OnRequest>>,
    /// Opens the test holds (`hold(host, 'open', ...)`): one let go is made,
    /// and the window of the handle the test named, if it did, exits before
    /// the open is answered.
    pub open_holds: Holds<String>,
    /// Requests the test holds.
    pub request_holds: Holds,
}

/// What a test's own `request` does before the host's, given the operation
/// asked and its body.
pub type OnRequest = Rc<dyn Fn(&str, &Value)>;

/// What the exits of a test's host say of how a program ended and what its
/// screen showed. The default says nothing, as the Node tests' host did.
#[derive(Debug, Clone, Default)]
struct ExitSays {
    code: Option<u32>,
    signal: Option<String>,
    tail: Option<Vec<String>>,
    background: Vec<BackgroundProcess>,
    possibly_left: Vec<PossiblyLeft>,
    survivor: Option<u32>,
}

impl FakeHost {
    /// The next kills of `pane`'s window, one gate each, in the order they are asked:
    /// each waits for its gate, and is refused where its `refused` says so. Gives the gates.
    pub fn hold_kills(&self, pane: &Pane, refused: &[bool]) -> Vec<Gate> {
        refused
            .iter()
            .map(|refuse| {
                let gate = Gate::default();
                self.held_kills
                    .borrow_mut()
                    .push((pane.generation, gate.clone(), *refuse));
                gate
            })
            .collect()
    }

    pub fn new(recorder: Recorder) -> Rc<Self> {
        Rc::new(Self {
            recorder,
            ..Self::default()
        })
    }

    /// Exits go to `engine` too (`host.onExit`).
    pub fn attach(&self, engine: &Rc<Dispatcher>) {
        self.engines.borrow_mut().push(Rc::downgrade(engine));
    }

    /// What `pane.snapshot` answers besides `ok` from now on
    /// (`host.snapshot = { screenQuietMs: 300 }`).
    pub fn set_snapshot(&self, answer: Value) {
        let Value::Object(fields) = answer else {
            panic!("a snapshot is an object");
        };
        *self.snapshot.borrow_mut() = fields;
    }

    /// What the screen shows of the window's input box from now on, as a Claude Code window draws
    /// it between its rules: nothing in it (`Empty`), words in it (`Holds`), or no box at all
    /// (`None`). It outlasts [`FakeHost::set_snapshot`], which sets what else the host says of the
    /// window; a snapshot that gives lines of its own gives them over this. The reader of the
    /// harness the fake answers for reads it so ([`cf_harness::Look::reads`]).
    pub fn shows_box(&self, shown: Option<cf_harness::contract::InputBox>) {
        *self.shown_box.borrow_mut() = shown;
    }

    /// The box the test says the screen shows, as lines and a cursor, where the snapshot the test
    /// set gives none of its own.
    fn put_the_box(&self, answer: &mut Map<String, Value>) {
        use cf_harness::contract::InputBox;
        let Some(shown) = *self.shown_box.borrow() else {
            return;
        };
        if answer.contains_key("bottom") {
            return;
        }
        let rule = "─".repeat(40);
        let (typed, plain) = match shown {
            InputBox::Empty => ("", 0),
            InputBox::Holds => (" a message the human typed", 26),
        };
        answer.insert(
            "bottom".to_owned(),
            json!([rule, format!("❯{typed}"), rule]),
        );
        answer.insert(
            "cursor".to_owned(),
            json!({ "line": 1, "col": 2, "shown": true, "plainAfter": plain }),
        );
    }

    /// How many alerts the system has on screen from now on, as the host says it: none where it
    /// does not say.
    pub fn set_alerts(&self, alerts: Option<usize>) {
        self.alerts.set(alerts);
    }

    /// How often the engine looked at the alerts on screen ([`EngineHost::alerts`]): no call of
    /// Node's host, so not among the requests.
    pub fn alert_looks(&self) -> usize {
        self.alert_looks.get()
    }

    /// What the exits from now on say: the program ended with `code` (or a
    /// `signal`), and its screen ended with `tail`, the empty one a screen
    /// that showed nothing. `None` says nothing of it, as a host that does not
    /// say.
    pub fn exits_showing(&self, code: Option<u32>, signal: Option<&str>, tail: Option<&[&str]>) {
        let mut says = self.exit_says.borrow_mut();
        says.code = code;
        says.signal = signal.map(str::to_owned);
        says.tail = tail.map(|lines| lines.iter().map(|line| (*line).to_owned()).collect());
    }

    /// What every exit from now on says of the window's program: that the host
    /// could not prove it gone, by its number.
    pub fn exits_with_a_survivor(&self, pid: u32) {
        self.exit_says.borrow_mut().survivor = Some(pid);
    }

    /// What every exit from now on says its window left running when it
    /// closed: these commands, which the close ended.
    pub fn exits_leaving(&self, commands: &[&str]) {
        self.exit_says.borrow_mut().background = commands
            .iter()
            .zip(1u32..)
            .map(|(command, pid)| BackgroundProcess {
                pid: 1000 + pid,
                command: (*command).to_owned(),
            })
            .collect();
    }

    /// What every exit from now on names as possibly its window's and not ended: these
    /// programs, by numbers of their own.
    pub fn exits_possibly_leaving(&self, programs: &[&str]) {
        self.exit_says.borrow_mut().possibly_left = programs
            .iter()
            .zip(1u32..)
            .map(|(program, pid)| PossiblyLeft {
                pid: 4000 + pid,
                program: (*program).to_owned(),
            })
            .collect();
    }

    /// The panes opened, in order.
    pub fn opened(&self) -> Vec<OpenPane> {
        self.opened.borrow().clone()
    }

    /// The panes killed, in order.
    pub fn killed(&self) -> Vec<Pane> {
        self.killed.borrow().clone()
    }

    /// How many times a window was asked for its screen's last lines (a
    /// `pane.snapshot` that asks for a tail).
    pub fn tails_asked(&self) -> usize {
        self.requests
            .borrow()
            .iter()
            .filter(|(op, body)| op == "pane.snapshot" && body.get("tail").is_some())
            .count()
    }

    /// Every request made of the host, in order: its operation and its body.
    pub fn requests(&self) -> Vec<(String, Value)> {
        self.requests.borrow().clone()
    }

    /// What was typed into panes, in order: the body of each `pane.input`, and each `pane.enter`
    /// (an Enter of a delivery, which the engine presses on a look) as the key it is.
    pub fn inputs(&self) -> Vec<Value> {
        self.requests
            .borrow()
            .iter()
            .filter_map(|(op, body)| match op.as_str() {
                "pane.input" => Some(body.clone()),
                "pane.enter" => Some(json!({
                    "id": body["id"], "generation": body["generation"], "bytes": [13],
                })),
                _ => None,
            })
            .collect()
    }

    /// How many `pane.snapshot` requests were made: the looks at a screen.
    pub fn snapshots(&self) -> usize {
        self.requests
            .borrow()
            .iter()
            .filter(|(op, _)| op == "pane.snapshot")
            .count()
    }

    /// The panes the engine looked at for how long they had printed nothing, in order: the
    /// looks before it closes the window of a task that is done. The look is no call of
    /// Node's host, so it is not among the requests ([`FakeHost::snapshots`]) nor in the
    /// trace.
    pub fn quiet_looks(&self) -> Vec<Pane> {
        self.quiet_looks.borrow().clone()
    }

    /// How many looks at a window's input box the engine took through [`EngineHost::look`]: no
    /// call of Node's host, so not among the requests.
    pub fn look_count(&self) -> usize {
        self.looks.borrow().len()
    }

    /// The panes the engine looked at for a dialog of their harness, in order
    /// ([`EngineHost::screen`]): no call of Node's host, so not among the requests.
    pub fn screen_looks(&self) -> Vec<Pane> {
        self.screen_looks.borrow().clone()
    }

    /// The last pane opened for `handle`'s window: its own, or one of its sessions'.
    pub fn last(&self, handle: &str) -> Option<OpenPane> {
        self.opened
            .borrow()
            .iter()
            .rev()
            .find(|open| window_of(&open.pane.id, handle))
            .cloned()
    }

    /// The last window of `handle` exits, as the pane host says it.
    pub async fn exit(&self, handle: &str) {
        if let Some(open) = self.last(handle) {
            self.exited(open.pane).await;
        }
    }

    /// Tells each engine `pane` ended, one after the other, and waits for
    /// what each does about it.
    pub async fn exited(&self, pane: Pane) {
        let engines: Vec<Rc<Dispatcher>> = self
            .engines
            .borrow()
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        let says = self.exit_says.borrow().clone();
        let exit = PaneExit {
            id: pane.id,
            generation: pane.generation,
            exit_code: says.code,
            signal: says.signal,
            tail: says.tail,
            background: says.background,
            possibly_left: says.possibly_left,
            survivor: says.survivor,
        };
        for engine in engines {
            if let Some(rest) = engine.pane_exited(exit.clone()) {
                rest.await;
            }
            // `await listener(...)`: the call returned a turn before the loop goes on.
            next_turn().await;
        }
    }

    /// What a request does when it is made: the test's own function first,
    /// then the host's own, which answers.
    fn requested(&self, op: &str, body: Value) -> Value {
        let own = self.on_request.borrow().clone();
        if let Some(own) = own {
            own(op, &body);
        }
        let drawn_asked = body.get("bottom").is_some();
        // The brackets and the body, as the host counts a paste's bytes.
        let paste_bytes = body["body"].as_str().map_or(0, str::len) + 12;
        self.requests.borrow_mut().push((op.to_owned(), body));
        let mut answer = Map::new();
        let refused = (op == "pane.input" && self.refuse_keys.get())
            || (op == "pane.write_paste" && self.refuse_pastes.get());
        let gated = (op == "pane.write_paste")
            .then(|| self.paste_refused_as.borrow().clone())
            .flatten();
        let refused = refused || gated.is_some();
        let uncertain = op == "pane.write_paste" && self.uncertain_pastes.get();
        let unechoed =
            op == "pane.write_paste" && !refused && !uncertain && self.unechoed_pastes.get() > 0;
        if unechoed {
            self.unechoed_pastes.set(self.unechoed_pastes.get() - 1);
            return json!({
                "ok": false, "admitted": true, "error": "unechoed",
                "cause": "the window drew nothing of the paste: no Enter was written",
                "paste": {"bytes": paste_bytes, "enter": "unechoed", "entered": false, "waitedMs": 5003,
                          "pendingMs": 0, "printedWhileWritten": 0, "printed": 0,
                          "firstPrintMs": null, "quietMs": 5003, "boxChanged": false,
                          "read": 1000},
            });
        }
        answer.insert("ok".to_owned(), json!(!refused && !uncertain));
        if op == "pane.write_paste" && refused {
            answer.insert("admitted".to_owned(), json!(false));
            answer.insert("bytesWritten".to_owned(), json!(0));
            if let Some((code, cause)) = gated {
                answer.insert("error".to_owned(), json!(code));
                answer.insert("cause".to_owned(), json!(cause));
            }
        }
        if uncertain {
            answer.insert("admitted".to_owned(), Value::Null);
        }
        if op == "pane.write_paste" && !refused && !uncertain {
            if let Some(report) = self.paste_report.borrow().clone() {
                answer.insert("paste".to_owned(), report);
            }
        }
        if op == "pane.snapshot" {
            answer.extend(self.snapshot.borrow().clone());
            // The screen's last lines as drawn go only to a request that asks for them, as the
            // pane host sends them (cf-panes' `pane.snapshot`): an engine that reads them from
            // a snapshot it asked none of reads none (T-946).
            if !drawn_asked {
                answer.remove("bottom");
            } else {
                self.put_the_box(&mut answer);
                name_what_is_shown(&mut answer);
            }
        }
        Value::Object(answer)
    }

    /// The host's own open, its call written down at `at`; the window of the
    /// handle `exits` names, if any, exits before the open is answered.
    async fn opening(
        &self,
        at: usize,
        open: OpenPane,
        exits: Option<String>,
    ) -> Result<Opened, HostError> {
        if self.refuse.replace(false) {
            next_turn().await;
            if let Some(refusal) = self.unrunnable_with.borrow_mut().take() {
                self.recorder
                    .answered(at, json!({ "ok": false, "error": refusal.words() }));
                return Ok(Opened::Unrunnable(refusal));
            }
            let error = self
                .refused_with
                .borrow_mut()
                .take()
                .unwrap_or_else(|| "refused by the test".to_owned());
            self.recorder
                .answered(at, json!({ "ok": false, "error": error }));
            return Ok(Opened::Refused { error });
        }
        let hold = self.hold.borrow().clone();
        match hold {
            Some(gate) => gate.wait().await,
            None => next_turn().await,
        }
        let pane = open.pane.clone();
        self.opened.borrow_mut().push(open);
        if self.unanswered.replace(false) {
            next_turn().await;
            self.recorder
                .answered(at, json!({ "ok": false, "error": "deadline" }));
            return Ok(Opened::Unanswered);
        }
        let pid = self.pid.get();
        let mut answer = json!({ "ok": true, "id": pane.id, "generation": pane.generation });
        if let Some(pid) = pid {
            answer["pid"] = json!(pid);
        }
        self.recorder.answered(at, answer);
        // The JavaScript fake waited on its hold, and its answer reached the
        // caller a turn after it returned.
        next_turn().await;
        let leaves = match exits {
            Some(handle) => Some(handle),
            None => self.exit_after_open.borrow_mut().take(),
        };
        if let Some(handle) = leaves {
            self.exit(&handle).await;
        }
        Ok(Opened::Open { pid })
    }
}

/// Whether a pane id is a window of `handle`: its own, or one of its sessions'.
pub fn window_of(id: &str, handle: &str) -> bool {
    if id.ends_with(&format!("-{handle}")) {
        return true;
    }
    let Some(rest) = id.strip_prefix('p') else {
        return false;
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0
        && rest[digits..]
            .strip_prefix('-')
            .is_some_and(|participant| participant.starts_with(&format!("{handle}-")))
}

/// What a host that gives the screen's lines also gives with them: the count of the human's keys,
/// and the name of what the lines show (`seen`), made of the lines and the cursor as the real
/// host's is.
fn name_what_is_shown(answer: &mut Map<String, Value>) {
    use std::hash::{Hash, Hasher};
    answer
        .entry("bottom")
        .or_insert_with(|| Value::Array(Vec::new()));
    answer.entry("typed").or_insert_with(|| json!(0));
    // A host that says nothing of whether it is current is read as current.
    answer
        .entry("outputCaughtUp")
        .or_insert_with(|| json!(true));
    if !answer.contains_key("seen") {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        answer["bottom"].to_string().hash(&mut hasher);
        answer
            .get("cursor")
            .map(ToString::to_string)
            .hash(&mut hasher);
        answer.insert(
            "seen".to_owned(),
            json!(format!("{:016x}", hasher.finish())),
        );
    }
}

/// A pane as the Node traces write it.
fn pane_json(pane: &Pane) -> Value {
    json!({ "id": pane.id, "generation": pane.generation })
}

/// An open as the Node traces write its body.
fn open_json(open: &OpenPane) -> Value {
    let env: Map<String, Value> = open
        .env
        .iter()
        .map(|(name, value)| (name.clone(), json!(value)))
        .collect();
    let mut body = json!({
        "id": open.pane.id,
        "generation": open.pane.generation,
        "cwd": open.cwd,
        "argv": open.argv,
        "env": env,
        "dropEnv": open.drop_env,
    });
    // As the daemon sends it: only for a harness that reads a paste silently.
    if let Some(silent) = open.silent_paste {
        body["silentPaste"] = json!(silent);
    }
    body
}

impl PaneHost for FakeHost {
    fn request<'a>(&'a self, op: &'a str, body: Value) -> Work<'a, Result<Value, HostError>> {
        let args = json!([op, body.clone()]);
        let at = self.recorder.call("host", Some("request"), args.clone());
        let wrapped = self.request_holds.wrap(&args);
        // Made when called, or once the test lets a held request go.
        let early =
            (!matches!(wrapped, Wrapped::Held { .. })).then(|| self.requested(op, body.clone()));
        Box::pin(async move {
            wrapped.before().await;
            let answer = early.unwrap_or_else(|| self.requested(op, body));
            next_turn().await;
            self.recorder.answered(at, answer.clone());
            wrapped.after().await;
            Ok(answer)
        })
    }
}

impl EngineHost for FakeHost {
    fn open(&self, open: OpenPane) -> Work<'_, Result<Opened, HostError>> {
        let args = json!([open_json(&open)]);
        let at = self.recorder.call("host", Some("open"), args.clone());
        let wrapped = self.open_holds.wrap(&args);
        Box::pin(async move {
            let exits = wrapped.before().await;
            let opened = self.opening(at, open, exits).await;
            wrapped.after().await;
            opened
        })
    }

    fn kill<'a>(&'a self, pane: &'a Pane) -> Work<'a, Result<Killed, HostError>> {
        let at = self
            .recorder
            .call("host", Some("kill"), json!([pane_json(pane)]));
        let mut refused = false;
        let one_by_one = {
            let mut kills = self.held_kills.borrow_mut();
            let at = kills
                .iter()
                .position(|(generation, _, _)| *generation == pane.generation);
            at.map(|at| kills.remove(at))
        };
        let held = match one_by_one {
            Some((_, gate, refuse)) => {
                refused = refuse;
                Some(gate)
            }
            None => self
                .hold_kill
                .borrow()
                .clone()
                .filter(|(generation, _)| *generation == pane.generation)
                .map(|(_, gate)| gate),
        };
        // What a kill does it does when called, unless the test holds it.
        if held.is_none() {
            self.killed.borrow_mut().push(pane.clone());
        }
        Box::pin(async move {
            if let Some(gate) = held {
                gate.wait().await;
                self.killed.borrow_mut().push(pane.clone());
            }
            if refused || self.refuse_kills.get() {
                next_turn().await;
                let error = "refused by the test".to_owned();
                self.recorder
                    .answered(at, json!({ "ok": false, "error": error }));
                return Ok(Killed::Refused { error });
            }
            // A killed process is gone before the next pass, so its exit
            // lands at once; a test that wants the gap holds it and sends it.
            if !self.hold_exits.get() {
                self.exited(pane.clone()).await;
            }
            next_turn().await;
            self.recorder.answered(at, json!({ "ok": true }));
            Ok(Killed::Killed)
        })
    }

    /// The `screenQuietMs` the test set ([`FakeHost::set_snapshot`]), none where it set
    /// none or null, which is a host that does not say. Answered at once, in no turn of its
    /// own, and written down nowhere: Node's host had no such look, and the traces hold
    /// every call the engine makes of it.
    fn quiet<'a>(&'a self, pane: &'a Pane) -> Work<'a, Result<Option<f64>, HostError>> {
        self.quiet_looks.borrow_mut().push(pane.clone());
        let quiet = self
            .snapshot
            .borrow()
            .get(cf_proto::panes::SCREEN_QUIET_MS)
            .and_then(Value::as_f64);
        Box::pin(async move { Ok(quiet) })
    }

    /// What the test set the screen to show ([`FakeHost::set_snapshot`]), its `ok` and all, as
    /// `pane.snapshot` answers it. Answered at once, in no turn of its own, and written down
    /// nowhere but [`FakeHost::screen_looks`]: Node's host had no such look.
    fn screen<'a>(&'a self, pane: &'a Pane) -> Work<'a, Result<Value, HostError>> {
        self.screen_looks.borrow_mut().push(pane.clone());
        let mut answer = Map::new();
        answer.insert("ok".to_owned(), Value::Bool(true));
        answer.extend(self.snapshot.borrow().clone());
        // The lines as drawn go only to a request that asks for them (`request`): this asks none.
        answer.remove("bottom");
        Box::pin(async move { Ok(Value::Object(answer)) })
    }

    /// One look at the screen the test set ([`FakeHost::set_snapshot`]), as a host that asks for
    /// the lines answers it. Answered at once, in no turn of its own, and written down nowhere
    /// but [`FakeHost::look_count`]: the traces have no such call.
    fn look<'a>(
        &'a self,
        pane: &'a Pane,
    ) -> Work<'a, Result<cf_harness::Look, cf_harness::NoLook>> {
        self.looks.borrow_mut().push(pane.clone());
        if self.looks_fail.get() {
            return Box::pin(async { Err(cf_harness::NoLook::NoAnswer) });
        }
        let mut answer = Map::new();
        answer.insert("ok".to_owned(), Value::Bool(true));
        answer.extend(self.snapshot.borrow().clone());
        self.put_the_box(&mut answer);
        name_what_is_shown(&mut answer);
        let look = cf_harness::Look::of(&Value::Object(answer));
        Box::pin(async move { look })
    }

    /// What the test set the alerts on screen to ([`FakeHost::set_alerts`]), answered at once and
    /// written down nowhere but [`FakeHost::alert_looks`]: Node's host had no such look.
    fn alerts(&self) -> Work<'_, Result<Option<usize>, HostError>> {
        self.alert_looks.set(self.alert_looks.get() + 1);
        let alerts = self.alerts.get();
        Box::pin(async move { Ok(alerts) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_is_a_window_of_its_participant_or_of_one_of_its_sessions() {
        assert!(window_of("p1-zeus", "zeus"));
        assert!(window_of("p1-zeus-amber-pine", "zeus"));
        assert!(window_of("p12-zeus-amber-pine", "zeus-amber-pine"));
        assert!(!window_of("p1-zeusx", "zeus"));
        assert!(!window_of("p1-diana", "zeus"));
        assert!(!window_of("x1-zeus-amber", "zeus-a"));
    }
}
