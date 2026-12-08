//! One window of the fake adapter: its agent, by its launch, and the
//! conversation the window is followed on (the launch bag's
//! `nativeSession`), asked as the engine asks a harness's window. Every call
//! is written down in the Node traces' shape, its launch bag as the
//! JavaScript fake's was: the launch, its conversation, and the window's
//! process once the pane host named it.
//!
//! The turn an `await` of a call costs is the engine's. The one exception is
//! `ready`, which the JavaScript fake does not have unless a test gives it
//! one, where the engine awaits none: a `ready` of the test's own takes that
//! turn here, since the engine cannot tell it is there.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use cf_harness::contract::{
    Admission, CompactionWord, Decline, Dialog, DialogSign, Held, Observed, Over, Pane, PaneHost,
    Question, Readiness, Trusts, Waiting, Window, Work, NOT_ADMITTED,
};
use cf_harness::records::{Item, Lines, Reading, Record, Settlement};
use cf_harness::{Look, PasteLicence};
use cf_proto::agents::Harness;
use serde_json::{json, Value};

use super::adapter::{FakeAdapter, FakeAgent, Taking};
use super::holds::Wrapped;
use crate::runtime::next_turn;

/// What a screen holds that is the question about trusting the folder, for a
/// window whose adapter asks one ([`FakeAdapter::asks_to_trust`]), and what it holds
/// that is the harness's prompt, once it is past the question.
pub const TRUST_QUESTION: &str = "Do you trust this folder? (a test's question)";
pub const TRUST_PROMPT: &str = "Ready for work (a test's prompt)";
/// The question with its choice where the reader cannot place it, and a line that
/// names the question's choices without asking it: a conversation that quotes them.
pub const TRUST_UNPLACED: &str = "Do you trust this folder? (a test's question, its choice lost)";
pub const TRUST_QUOTED: &str = "Yes, I trust this folder / No, exit (a test's quote of them)";
/// The question of a folder's grants ([`Question::Grants`]) and the dialog of new servers of
/// `.mcp.json` ([`Question::Servers`]), each its choice placed.
pub const TRUST_GRANTS: &str = "Let this folder's settings apply? (a test's question of grants)";
pub const TRUST_SERVERS: &str = "Use this MCP server? (a test's dialog of servers)";
/// The line a test window's screen shows while its harness compacts its conversation.
pub const COMPACTING: &str = "• Compacting the conversation (a test's compaction)";
/// The question of the one dialog on a test window's list of safe declines, as Claude Code's
/// offer to install an LSP plugin asks it, and its choice that declines it ([`Window::safe_decline`]).
pub const DECLINED_OFFER: &str = "Would you like to install this LSP plugin?";
pub const DECLINE_CHOICE: &str = "No, not now";
/// The question of a hook's ask on a test window's list, whose words above it begin "Hook ":
/// answered "No" once nobody answered it for [`HOOK_ASK_MS`], and the window told
/// [`HOOK_ASK_THEN`] once it rests, as Claude Code's is (T-1198).
pub const HOOK_ASK_QUESTION: &str = "Do you want to proceed?";
pub const HOOK_ASK_MS: i64 = 600_000;
pub const HOOK_ASK_THEN: &str =
    "Nobody answered the hook; go on without that call (a test's words)";
/// Why a test window waits where its harness says a dialog of its own is open, as Claude
/// Code's status says one ([`DialogSign::Open`]); any other reason is its own question's.
pub const DIALOG_OPEN: &str = "dialog open (a test's harness dialog)";
/// A dialog whose test harness says it closes by itself, independent of a safe decline.
pub const SELF_ENDING_DIALOG: &str = "Will this test dialog close by itself?";

pub(super) struct FakeWindow {
    /// The harness the fake answers for, as its kind says it.
    harness: Harness,
    seam: String,
    launch: String,
    session: RefCell<String>,
    pid: Cell<Option<u32>>,
    fake: Rc<FakeAdapter>,
    /// What a yes to its question would trust, where its adapter asks one.
    trusts: Option<Trusts>,
}

impl FakeWindow {
    pub(super) fn new(
        harness: Harness,
        seam: String,
        launch: String,
        session: String,
        directory: &str,
        fake: Rc<FakeAdapter>,
    ) -> Self {
        let trusts = fake.trusts.borrow().clone().map(|trusts| {
            if fake.trusts_own_folder.get() {
                let named = fake.trusts_own_folder_as.get();
                Trusts {
                    folder: named.map_or_else(|| directory.to_owned(), |named| named(directory)),
                    ..trusts
                }
            } else {
                trusts
            }
        });
        Self {
            harness,
            seam,
            launch,
            session: RefCell::new(session),
            pid: Cell::new(None),
            fake,
            trusts,
        }
    }

    fn call(&self, method: &str, args: Value) -> usize {
        self.fake.recorder.call(&self.seam, Some(method), args)
    }

    /// The launch bag as the engine holds it: the launch, the conversation
    /// it is on, and the window's process.
    fn bag(&self) -> Value {
        let mut bag = json!({
            "launchId": self.launch,
            "nativeSession": *self.session.borrow(),
        });
        if let Some(pid) = self.pid.get() {
            bag["pid"] = json!(pid);
        }
        bag
    }

    /// What a look at the agent's window finds, its launch on `session`.
    fn look(&self, session: &str) -> Observed {
        self.fake
            .of_launch(&self.launch, |agent| looked(agent, session))
    }
}

/// Whether some line of `screen` holds `words`.
fn holds(screen: &[String], words: &str) -> bool {
    screen.iter().any(|line| line.contains(words))
}

impl Window for FakeWindow {
    fn opened(&self, pid: Option<u32>) {
        self.pid.set(pid);
    }

    fn dialog(&self, screen: &[String]) -> Option<Dialog> {
        let mut dialog =
            cf_harness::testing::read_dialog(screen, |below| self.shows_prompt(below))?;
        if dialog.question == SELF_ENDING_DIALOG {
            dialog.closes_after_s = Some(17);
        }
        Some(dialog)
    }

    fn trusts(&self) -> Option<&Trusts> {
        self.trusts.as_ref()
    }

    /// Down is the key toward a yes, whatever the screen: it is only asked where
    /// the question is.
    fn toward_trust(&self, screen: &[String]) -> Option<Question> {
        self.trusts.as_ref()?;
        if holds(screen, "synthetic added directory") && !screen.iter().any(|line| line == "---") {
            Some(Question::Added(Some(b"\x1b[B")))
        } else if holds(screen, TRUST_GRANTS) {
            Some(Question::Grants(Some(b"\x1b[B")))
        } else if holds(screen, TRUST_SERVERS) {
            Some(Question::Servers(Some(b"\x1b[B")))
        } else if holds(screen, TRUST_QUESTION) {
            Some(Question::Toward(b"\x1b[B"))
        } else if holds(screen, TRUST_UNPLACED) {
            Some(Question::Unplaced)
        } else {
            None
        }
    }

    fn needs_trust_context(&self, screen: &[String]) -> bool {
        holds(screen, "synthetic added choices")
    }

    /// The harness the fake answers for: its box is read as that harness's reader reads it, on
    /// the lines a test's host shows.
    fn harness(&self) -> Harness {
        self.harness
    }

    /// Its prompt is a line of the screen that holds [`TRUST_PROMPT`], the screen the engine
    /// read: past the trust question, where its windows ask one.
    fn shows_prompt(&self, screen: &[String]) -> bool {
        holds(screen, TRUST_PROMPT)
            && (self.trusts.is_none() || self.toward_trust(screen).is_none())
    }

    fn names_trust_choices(&self, screen: &[String]) -> bool {
        self.trusts.is_some()
            && [TRUST_QUESTION, TRUST_UNPLACED, TRUST_QUOTED]
                .iter()
                .any(|words| holds(screen, words))
    }

    fn ready_sign(&self) -> Option<&str> {
        self.trusts.is_some().then_some(TRUST_PROMPT)
    }

    fn compacting(&self, screen: &[String]) -> bool {
        holds(screen, COMPACTING)
    }

    fn compaction_asked(&self) -> CompactionWord {
        self.fake.of_launch(&self.launch, |agent| {
            if agent.compaction_unreadable {
                CompactionWord::Unreadable
            } else {
                agent
                    .compaction_asked
                    .map_or(CompactionWord::Absent, CompactionWord::Asked)
            }
        })
    }

    /// Its harness tells a dialog from another read of its screen as Claude Code's window does,
    /// which is the real window's own rule (the countdown in Claude Code's warning line, the LSP
    /// offer from its title down; a time in a command, a hook's reason or a question is the
    /// request's own, T-1273): the engine's tests hold the real identity, not a copy of it.
    fn dialog_identity(&self, dialog: &Dialog) -> Dialog {
        cf_harness::testing::claude_dialog_identity(dialog)
    }

    /// Its list of safe declines holds [`DECLINED_OFFER`], declined by the digit of
    /// [`DECLINE_CHOICE`] in its choices.
    fn safe_decline(&self, dialog: &Dialog) -> Option<Decline> {
        if dialog.question == HOOK_ASK_QUESTION
            && dialog.detail.iter().any(|line| line.starts_with("Hook "))
        {
            let at = dialog.options.iter().position(|option| option == "No")?;
            return Some(Decline {
                choice: "No".to_owned(),
                key: vec![b'0' + u8::try_from(at + 1).ok()?],
                after_ms: Some(HOOK_ASK_MS),
                then_tell: Some(HOOK_ASK_THEN.to_owned()),
                what: "hook prompt on its call".to_owned(),
                listed: true,
                members_only: false,
            });
        }
        // Claude Code's Computer Use permission prompt: the real window's own decline (T-1300).
        if let Some(decline) = cf_harness::testing::claude_computer_use_decline(dialog) {
            return Some(decline);
        }
        if dialog.question != DECLINED_OFFER {
            return None;
        }
        let at = dialog
            .options
            .iter()
            .position(|option| option == DECLINE_CHOICE)?;
        let digit = u8::try_from(at + 1).ok()?;
        Some(Decline {
            choice: DECLINE_CHOICE.to_owned(),
            key: vec![b'0' + digit],
            after_ms: None,
            then_tell: None,
            what: "offer".to_owned(),
            listed: true,
            members_only: false,
        })
    }

    /// Its harness says a dialog of its own is open where the window waits for
    /// [`DIALOG_OPEN`]; any other wait is its own question's, and no wait leaves it to the
    /// screen.
    fn dialog_sign(&self, observed: &Observed) -> DialogSign {
        match &observed.waiting {
            Some(waiting) if waiting.reason.as_deref() == Some(DIALOG_OPEN) => DialogSign::Open,
            Some(_) => DialogSign::Shut,
            None => DialogSign::Screen,
        }
    }

    fn follow(&self, session: &str) {
        *self.session.borrow_mut() = session.to_owned();
    }

    fn greeted(&self, session: &str) -> bool {
        self.fake.of_launch(&self.launch, |agent| {
            !agent.ungreeted.iter().any(|ungreeted| ungreeted == session)
        })
    }

    fn started(&self) -> Work<'_, Result<Option<String>, String>> {
        let args = json!([{ "launch": self.bag() }]);
        let at = self.call("started", args.clone());
        let wrapped = self.fake.start_holds.wrap(&args);
        let started = self.fake.started.borrow().clone();
        // Made when called, or once the test lets a held start go.
        let early = (!matches!(wrapped, Wrapped::Held { .. }))
            .then(|| started.as_ref().map_or(Ok(()), |started| started()));
        Box::pin(async move {
            // A start the test named a conversation for gives it.
            if let Some(native) = wrapped.before().await {
                self.fake
                    .recorder
                    .answered(at, json!({ "nativeSession": native }));
                return Ok(Some(native));
            }
            let answer = early.unwrap_or_else(|| started.map_or(Ok(()), |started| started()));
            let answered = match answer {
                Ok(()) => {
                    self.fake.recorder.answered(at, json!({}));
                    Ok(None)
                }
                Err(reason) => {
                    self.fake
                        .recorder
                        .answered(at, json!({ "$error": { "message": reason } }));
                    Err(reason)
                }
            };
            wrapped.after().await;
            answered
        })
    }

    /// The test's word, where it gave one: no call of Node's fake.
    fn came_up(&self) -> Work<'_, Option<Option<String>>> {
        let came_up = self.fake.came_up.borrow().clone();
        Box::pin(async move { came_up.and_then(|came_up| came_up()) })
    }

    /// The test's word of what the pane host said of the human's input: no call of Node's
    /// fake.
    fn human_input(&self) -> Option<cf_proto::panes::HumanInput> {
        self.fake.human_input.borrow().clone()
    }

    /// The test's word of what the box shows: no call of Node's fake.
    fn unsent_words<'a>(
        &'a self,
        _host: &'a dyn PaneHost,
        _pane: &'a Pane,
    ) -> Work<'a, Option<String>> {
        let words = self.fake.box_words.borrow().clone();
        Box::pin(async move { words })
    }

    fn ready_on<'a>(
        &'a self,
        _host: &'a dyn PaneHost,
        pane: &'a Pane,
        look: Option<&'a Look>,
    ) -> Work<'a, Result<Readiness, String>> {
        let judged = self.fake.ready_on_look.borrow().clone();
        if let Some(said) = look.zip(judged).and_then(|(look, judged)| judged(look)) {
            return Box::pin(async move { Ok(said) });
        }
        let ready = self.fake.ready.borrow().clone();
        let Some(ready) = ready else {
            return Box::pin(async { Ok(Readiness::Ready) });
        };
        let args = json!([{
            "launch": self.bag(),
            "pane": { "id": pane.id, "generation": pane.generation },
        }]);
        let at = self.call("ready", args.clone());
        let wrapped = self.fake.ready_holds.wrap(&args);
        // Made when called, or once the test lets a held call go.
        let early = (!matches!(wrapped, Wrapped::Held { .. })).then(|| ready());
        Box::pin(async move {
            wrapped.before().await;
            let answer = early.unwrap_or_else(|| ready());
            next_turn().await;
            let written = match &answer {
                Ok(Readiness::Ready) => json!(true),
                // A window that said no more than "not yet": the JavaScript fake answered `false`.
                Ok(Readiness::Held(Held::Unsaid)) => json!(false),
                Ok(Readiness::Held(held)) => json!(held.sentence()),
                Ok(Readiness::Unfit(why)) => json!({ "unfit": why }),
                Err(error) => json!({ "$error": { "message": error } }),
            };
            self.fake.recorder.answered(at, written);
            wrapped.after().await;
            answer
        })
    }

    fn deliver_on<'a>(
        &'a self,
        host: &'a dyn PaneHost,
        pane: &'a Pane,
        text: &'a str,
        licence: Option<&'a PasteLicence>,
    ) -> Work<'a, Result<Admission, String>> {
        // Whether the paste goes with the key that empties the box first.
        self.fake.clear_firsts.borrow_mut().push(matches!(
            licence,
            Some(PasteLicence::Go {
                clear_first: Some(_),
                ..
            })
        ));
        let args = json!([{
            "launch": self.bag(),
            "pane": { "id": pane.id, "generation": pane.generation },
            "text": text,
        }]);
        let at = self.call("deliver", args.clone());
        let wrapped = self.fake.deliver_holds.wrap(&args);
        let fake = Rc::clone(&self.fake);
        let (launch, given) = (self.launch.clone(), text.to_owned());
        let taking: Taking<'a> = Box::new(move || {
            let admission = fake.take(&launch, &given);
            if matches!(admission, Admission::Admitted { queued: false, .. }) {
                host.delivery_reported(pane);
            }
            admission
        });
        let own = self.fake.deliver.borrow().clone();
        // What a delivery does is done when it is called, as the JavaScript
        // fake's was, or once the test lets a held one go; a test's own
        // `deliver` does what it does in its place. Its hand-over, after any
        // wait the test holds it in, as every adapter's after its own waits
        // (Claude's keys that clear its input box, a native send's claim), goes
        // only if the host admits it then.
        let deliver = move || -> Work<'a, Result<Admission, String>> {
            if !host.admits() {
                return Box::pin(async {
                    Ok(Admission::Refused {
                        reason: NOT_ADMITTED.to_owned(),
                    })
                });
            }
            match own {
                Some(own) => own(taking),
                None => {
                    let admission = taking();
                    Box::pin(async move { Ok(admission) })
                }
            }
        };
        // `Err` is a delivery not made yet.
        let made = if matches!(wrapped, Wrapped::Held { .. }) {
            Err(deliver)
        } else {
            Ok(deliver())
        };
        Box::pin(async move {
            wrapped.before().await;
            let outcome = match made {
                Ok(now) => now.await,
                Err(later) => later().await,
            };
            let written = match &outcome {
                Ok(Admission::Admitted { queued: true, .. }) => {
                    json!({ "admitted": true, "queued": true })
                }
                Ok(Admission::Admitted { queued: false, .. }) => json!({ "admitted": true }),
                Ok(Admission::Refused { reason }) => json!({ "admitted": false, "reason": reason }),
                // No Node fake was ever busy: said as its refusals were, and why.
                Ok(Admission::Busy { reason }) => {
                    json!({ "admitted": false, "busy": true, "reason": reason })
                }
                // No Node fake was ever turned back by a look either.
                Ok(Admission::LookAgain { reason }) => {
                    json!({ "admitted": false, "lookAgain": true, "reason": reason })
                }
                Ok(Admission::Uncertain { reason, .. }) => {
                    json!({ "admitted": null, "reason": reason })
                }
                // Nor written with no Enter.
                Ok(Admission::Unentered { reason, .. }) => {
                    json!({ "admitted": true, "unentered": true, "reason": reason })
                }
                Err(error) => json!({ "$error": { "message": error } }),
            };
            self.fake.recorder.answered(at, written);
            wrapped.after().await;
            outcome
        })
    }

    fn observe(&self) -> Work<'_, Result<Observed, String>> {
        // JavaScript handed the fake the participant's conversation, which
        // this window follows: its session.
        let session = self.session.borrow().clone();
        let args = json!([{
            "launch": self.bag(),
            "conversation": { "nativeSession": session },
        }]);
        let at = self.call("observe", args.clone());
        let wrapped = self.fake.observe_holds.wrap(&args);
        // Made when called, or once the test lets a held look go.
        let early = (!matches!(wrapped, Wrapped::Held { .. })).then(|| self.look(&session));
        Box::pin(async move {
            // A look the test made fail fails once it is let go, as the
            // wrapper's throw did.
            if let Some(reason) = wrapped.before().await {
                return Err(reason);
            }
            let observed = early.unwrap_or_else(|| self.look(&session));
            self.fake.recorder.answered(at, observed_json(&observed));
            wrapped.after().await;
            Ok(observed)
        })
    }

    /// Not written down: the JavaScript fake was never asked.
    fn at_work(&self) -> bool {
        self.fake.of_launch(&self.launch, |agent| agent.at_work)
    }

    /// Not written down: the JavaScript fake was never asked.
    fn recheck(&self) -> Work<'_, ()> {
        self.fake.of_launch(&self.launch, |agent| {
            agent.rechecked += 1;
            if let Some(at_work) = agent.at_work_after_recheck {
                agent.at_work = at_work;
            }
        });
        Box::pin(async {})
    }

    /// Not written down: the JavaScript fake was never asked.
    fn idle_word(&self) -> bool {
        self.fake.idle_word.get()
    }

    /// Not written down: the JavaScript fake was never asked.
    fn ready_while_drawing(&self) -> bool {
        self.fake.ready_while_drawing.get()
    }

    /// Not written down: the JavaScript fake was never asked, so the Node
    /// traces have no such call.
    fn took(&self) -> bool {
        self.fake.of_launch(&self.launch, |agent| agent.took)
    }

    /// Not written down, as `took` is not.
    fn held(&self) -> bool {
        self.fake.of_launch(&self.launch, |agent| agent.held)
    }

    fn sent_once(&self) -> bool {
        self.fake.of_launch(&self.launch, |agent| agent.sent_once)
    }

    /// What the agent says its harness keeps running; not written down, as no Node
    /// trace asked it.
    fn kept_commands(&self) -> Work<'_, Option<Vec<String>>> {
        let kept = self
            .fake
            .of_launch(&self.launch, |agent| agent.kept_commands.clone());
        Box::pin(async move { kept })
    }

    /// Counted on the agent, and not written down: the JavaScript fake was
    /// never told, so the Node traces have no such call.
    fn interrupted(&self) {
        self.fake.of_launch(&self.launch, |agent| {
            agent.interrupted += 1;
            if agent.stops_when_interrupted {
                agent.settled = true;
                agent.took_back = agent.takes_back;
            }
            if agent.busy_when_interrupted {
                agent.over = Over::Held;
            }
        });
    }
}

/// What a look at `agent`'s window finds, its launch on `session`.
fn looked(agent: &FakeAgent, session: &str) -> Observed {
    let reading = |items: Vec<Item>| {
        if let Some(reason) = &agent.unreadable {
            return Some(Arc::new(Reading::Unknown(reason.clone())));
        }
        let places = agent.says_places.then(|| (0..items.len()).collect());
        if let Some(record) = &agent.record {
            let mut record = record.clone();
            record.lines.places = record
                .lines
                .places
                .is_some()
                .then(|| (0..items.len()).collect());
            record.items = items;
            return Some(Arc::new(Reading::Known(record)));
        }
        Some(Arc::new(Reading::Known(Record {
            items,
            in_flight: false,
            asking: false,
            failed: false,
            failure: agent.failure.clone(),
            failure_kind: agent.failure_kind.clone(),
            last_call: agent.last_call.clone(),
            took_back: false,
            aborted: false,
            model_moved: None,
            model_drift: agent.model_drift.clone(),
            quota: None,
            settlement: if agent.settlement_unknown {
                Settlement::Unknown
            } else if agent.settled {
                Settlement::Settled
            } else {
                Settlement::InFlight
            },
            pending: agent.pending,
            monitors: agent.monitors.clone(),
            commands: agent.commands.clone(),
            lines: Box::new(Lines {
                lost: agent.lost.clone(),
                places,
                ..Lines::default()
            }),
            beside: Vec::new(),
        })))
    };
    // A window that shows another conversation than its launch's: that
    // record's last look, and which session it shows now.
    if let Some(shows) = agent.shows.as_ref().filter(|shows| *shows != session) {
        return Observed {
            reading: reading(agent.records.get(session).cloned().unwrap_or_default()),
            settled: false,
            takes_words: false,
            over: Over::No,
            waiting: None,
            failed: agent.failed,
            quota: agent.quota.clone(),
            switched: Some(shows.clone()),
            unnamed: false,
            took_back: false,
            at_prompt: false,
            shared: false,
            begun: Vec::new(),
        };
    }
    let waiting = match &agent.unnamed {
        Some(reason) => Some(Waiting {
            reason: Some(reason.clone()),
        }),
        None => agent.waiting.clone(),
    };
    Observed {
        reading: reading(agent.items.clone()),
        settled: agent.settled,
        // As Claude's adapter says it (`claude::adapter`): the Mac's window whose turn an
        // interrupt ended while background work keeps its status busy takes words once the
        // interrupt's end has stood, though it is not settled.
        takes_words: agent.takes_words.unwrap_or(agent.settled)
            || (cfg!(target_os = "macos")
                && agent.busy_when_interrupted
                && !agent.interrupted_in_generation
                && !agent.shared
                && agent.over == Over::Held),
        over: agent.over,
        waiting,
        failed: agent.failed,
        quota: agent.quota.clone(),
        switched: None,
        unnamed: agent.unnamed.is_some(),
        took_back: agent.took_back,
        at_prompt: agent.at_prompt,
        shared: agent.shared,
        begun: agent.begun.clone(),
    }
}

/// A look as the Node traces write the fake's answer.
fn observed_json(observed: &Observed) -> Value {
    let mut written = json!({
        "items": observed.items(),
        "settled": observed.settled,
        "waiting": observed.waiting.as_ref().map(|waiting| json!({ "reason": waiting.reason })),
        "quota": observed.quota.as_deref(),
        "failed": observed.failed,
    });
    if let Some(session) = &observed.switched {
        written["switched"] = json!({ "nativeSession": session });
    }
    if observed.unnamed {
        written["unnamed"] = json!(true);
    }
    if observed.took_back {
        written["tookBack"] = json!(true);
    }
    // No trace of Node's has it: written only where it is said.
    if observed.at_prompt {
        written["atPrompt"] = json!(true);
    }
    written
}
