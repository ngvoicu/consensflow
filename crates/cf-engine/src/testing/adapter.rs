//! A harness adapter whose agents do exactly what the test tells them: the twin
//! of `fakeAdapter` in Node's dispatcher suite. One adapter answers for any
//! harness the test names it under ([`super::FakeAdapters`]); each window is an
//! agent, found by its launch, and by the handle it is for. What a call does
//! and reads, it does when called, as the JavaScript fake's async functions
//! did, and is written down in the Node traces' shape, under the harness it was
//! asked as. The turn an `await` of the call costs is the engine's, whether or
//! not the call waited ([`crate::runtime::returning`]); the fake takes only the
//! turns of its own promises. A test that replaced one of the fake's functions,
//! or set what it reads, says what it did in its place
//! ([`FakeAdapter::prepare`], [`FakeAdapter::after_prepare`],
//! [`FakeAdapter::started`], [`FakeAdapter::deliver`], [`FakeAdapter::ready`],
//! [`FakeAdapter::interrupt`]); one that held calls until it let them go
//! (`hold`) says which, and when ([`FakeAdapter::prepare_holds`],
//! [`FakeAdapter::observe_holds`], [`FakeAdapter::start_holds`],
//! [`FakeAdapter::ready_holds`], [`FakeAdapter::deliver_holds`],
//! [`FakeAdapter::resumable_holds`], [`FakeAdapter::record_holds`],
//! [`FakeAdapter::cut_holds`], [`FakeAdapter::last_call_holds`]).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use cf_harness::contract::{
    Adapter, Admission, FirstMessage, Input, Interrupt, Launch, LaunchId, NoDefault, Opening, Over,
    Prepared, Readiness, Skill, Specs, Trusts, TurnLeft, Used, Waiting, Window, Work,
};
use cf_harness::records::{
    Command, Item, LastCall, ModelMoved, Monitor, Pending, Quota, Record, Role,
};
use cf_harness::Look;
use cf_proto::panes::{Servers, SilentPaste};
use cf_proto::specs::{Variant, DEFAULT_FOLDER};
use serde_json::{json, Value};

use super::holds::{Holds, Wrapped};
use super::recorder::Recorder;
use super::window::FakeWindow;
use crate::runtime::next_turn;

/// An agent's window, as the test tells it to be.
#[derive(Debug, Clone)]
pub struct FakeAgent {
    pub launch: String,
    pub handle: String,
    /// The conversation its launch opened on.
    pub native: String,
    pub items: Vec<Item>,
    pub settled: bool,
    /// The settled turn left background agents or jobs running (the reading says so).
    pub pending: Pending,
    /// The monitors among those jobs, as the reading says them.
    pub monitors: Vec<Monitor>,
    /// The commands among those jobs, as the reading says them (Claude Code's reader says
    /// when each began and whether a time limit moved it into the background).
    pub commands: Vec<Command>,
    /// The lines of its record torn and passed over, by their places (the reading says so).
    pub lost: Vec<usize>,
    /// Its reading says the record each item is of, as every harness's but
    /// Devin's does: each item a record of its own, at its place.
    pub says_places: bool,
    pub waiting: Option<Waiting>,
    pub quota: Option<Arc<Quota>>,
    /// The model its harness's records say changed with no word of the harness's own
    /// for it (Claude Code's drift): said to the human, never held on.
    pub model_drift: Option<Arc<ModelMoved>>,
    /// Whether a delivery is taken.
    pub admit: bool,
    /// Whether a delivery taken shows in the record.
    pub arrive: bool,
    /// Whether the harness's own queue takes a delivery.
    pub queued: bool,
    /// The harness says, after the hand-over, that it put the delivery to its
    /// agent (`Window::took`).
    pub took: bool,
    /// The harness holds the delivery in a turn it is in still (`Window::held`).
    pub held: bool,
    /// Its harness takes a message once and shows it only in its record (agy's): `Window::sent_once`.
    pub sent_once: bool,
    pub failed: bool,
    /// Why the turn failed, in the harness's words, where its record says.
    pub failure: Option<String>,
    /// What kind of failure it was, in the harness's plain words, where its record names one.
    pub failure_kind: Option<String>,
    /// The last tool call the record shows, as a command line.
    pub last_call: Option<Arc<LastCall>>,
    /// The conversation the window shows, when the human switched it.
    pub shows: Option<String>,
    /// The conversations the window was switched to that no hook of its harness greeted
    /// with its role text (`Window::greeted`, Muse's `/clear`).
    pub ungreeted: Vec<String>,
    /// Each conversation's record, once the window switched away from it.
    pub records: HashMap<String, Vec<Item>>,
    /// Whether each of those records, read with no window open, reads at rest: as the
    /// window was when it switched away, unless the test says otherwise.
    pub records_settled: HashMap<String, bool>,
    /// What the harness's own store says each conversation's window took, read with no
    /// window open (`Records::took`, Devin's history rows): a conversation it holds no
    /// list of cannot tell, as every harness but Devin.
    pub stored: HashMap<String, Vec<String>>,
    /// Those of them that cannot be read: Devin's of a session its store holds no row of.
    pub records_unreadable: Vec<String>,
    /// The lines each of those records lost, as its last look had them.
    pub lost_records: HashMap<String, Vec<usize>>,
    /// Why the window has not said which conversation it shows yet.
    pub unnamed: Option<String>,
    /// When its extension said it asked its harness to compact the conversation for the
    /// project's size, and has not said it over (`Window::compaction_asked`, Pi's).
    pub compaction_asked: Option<i64>,
    /// Its word is there and cannot be read this time (`CompactionWord::Unreadable`): it
    /// says so whatever `compaction_asked` is.
    pub compaction_unreadable: bool,
    /// How often the engine told the window it pressed the interrupt keys.
    pub interrupted: u32,
    /// The window stops where it is when it is interrupted, writing nothing:
    /// a harness that wrote no record of a turn stopped before its first word.
    pub stops_when_interrupted: bool,
    /// What it stops by being interrupted, it also takes back: the message of
    /// its turn is out of the conversation it answers from (Claude's input box).
    pub takes_back: bool,
    /// The latest look found the window taken back so, until a message
    /// arrives that begins another turn.
    pub took_back: bool,
    /// Its harness says its window waits at its prompt, whatever its record says of the
    /// turn ([`Observed::at_prompt`]): set by [`FakeAdapter::answer_never_over`].
    pub at_prompt: bool,
    /// Its harness's live word says its window is at work, whatever its record says
    /// (`Window::at_work`: Codex's broker).
    pub at_work: bool,
    /// The record its harness's own reader read, given whole (Pi's): the look's reading is it, its
    /// items those of `items`, in place of one made from the fields here.
    pub record: Option<Record>,
    /// Whether its prompt takes words, where its harness says so apart from `settled` (Pi's
    /// look): none takes `settled`'s answer.
    pub takes_words: Option<bool>,
    /// What its harness says of `at_work` when asked again (`Window::recheck`): none
    /// leaves the word as it was.
    pub at_work_after_recheck: Option<bool>,
    /// How many times its harness was asked again.
    pub rechecked: u32,
    /// Another program than the window's has shown its conversation since it opened
    /// ([`Observed::shared`]): a Claude Code the human started outside ConsensFlow.
    pub shared: bool,
    /// The deliveries its harness said back as taken into a turn of the window's own that has
    /// not ended ([`Observed::begun`]): Devin 3000.12's message said back.
    pub begun: Vec<i64>,
    /// Whether its record says its turn is over though its status kept the look
    /// from reading it settled (`Observed::over`): Claude's busy while a background
    /// agent runs, after a turn an interrupt or a refusal ended.
    pub over: Over,
    /// Interrupted, its turn ends in its record and its status stays busy: the
    /// look reads it over, not settled (a Claude whose background agents run).
    pub busy_when_interrupted: bool,
    /// The interrupt that ended it was the in-generation one, not the tool-use one:
    /// its prompt is not recorded taking words, so the words wait (`busy_when_interrupted`).
    pub interrupted_in_generation: bool,
    /// Its record, read with no window open, cannot tell whether its turn was
    /// cut: Devin's, which reads a turn as going on only while its window shows it.
    pub cannot_tell_a_cut: bool,
    /// Its last turn ended in an abort its harness writes as a turn over (`Record::aborted`),
    /// as a quit and an Escape both leave it: read with no window open through the rule of the
    /// harness contract.
    pub ended_in_abort: bool,
    /// The message its record shows a turn with no end began with, read with no
    /// window open: none where it shows none.
    pub opening: Option<Opening>,
    /// What its harness says of going on with the conversation, as its own record
    /// tells it: it holds it (`Some(true)`, as every harness did before it was
    /// asked), it holds nothing (`Some(false)`: Codex's thread before its first
    /// turn), or the record cannot tell (none).
    pub resumable: Option<bool>,
    /// What its record says the conversation ran on last (`Adapter::last_used`): none,
    /// as a harness whose record names no model, unless a test says one.
    pub used: Option<Used>,
    /// Why its record cannot be read now: each look reads none (`Reading::Unknown`),
    /// as when the reader's read of the transcript fails.
    pub unreadable: Option<String>,
    /// The commands its harness says it keeps running (`Window::kept_commands`): none
    /// unless a test says, and none where it says the harness could not tell.
    pub kept_commands: Option<Vec<String>>,
    /// Its record says nothing of whether the turn is over (Codex's end with no proven
    /// answer: `Settlement::Unknown`): otherwise a window not at rest reads in flight and one at
    /// rest reads settled.
    pub settlement_unknown: bool,
}

/// What a test makes `ready` answer, where it gives the adapter one.
pub type Ready = Rc<dyn Fn() -> Result<Readiness, String>>;

/// What a test makes `ready_on` say of a look it is given, where it gives the adapter one: a
/// readiness of its own, or none, which leaves the answer to [`Ready`] (a real adapter reads the
/// look it is asked about and no other).
pub type ReadyOnLook = Rc<dyn Fn(&Look) -> Option<Readiness>>;

/// What a test makes `started` answer, where it gives the adapter one: why
/// the window could not take its first message, if it could not.
pub type Started = Rc<dyn Fn() -> Result<(), String>>;

/// What a test makes `came_up` answer, where it gives the adapter one: the
/// conversation a window that came up after its `started` gave up says it is on
/// (`Some(None)` where it says none). Without one, none came up.
pub type CameUp = Rc<dyn Fn() -> Option<Option<String>>>;

/// What a test makes `prepare` do, where it gives the adapter one: told the
/// launch as asked, it may fail it, before any window is made.
pub type Prepare = Rc<dyn Fn(&Value) -> Result<(), String>>;

/// What a test's own `prepare` does with a window once the fake's has
/// prepared it, given the window's handle.
pub type AfterPrepare = Rc<dyn Fn(&str)>;

/// What the fake does with a delivery when it takes it: the agent refuses
/// it, or takes it and shows it in its record. A test that replaced
/// `deliver` runs it where it did (`deliver(request)` in the replacement).
pub type Taking<'a> = Box<dyn FnOnce() -> Admission + 'a>;

/// What a test's own `deliver` does with a delivery in place of the fake's.
pub type Deliver = Rc<dyn for<'a> Fn(Taking<'a>) -> Work<'a, Result<Admission, String>>>;

/// The test's adapter, and its agents.
pub struct FakeAdapter {
    pub(super) recorder: Recorder,
    agents: RefCell<Vec<FakeAgent>>,
    /// Each launch prepared, as asked, in the shape of the JavaScript
    /// fake's `prepared`: its launch id, participant's handle, role,
    /// project, folder, resume, message, agent and instructions.
    prepared: RefCell<Vec<Value>>,
    /// The time each of those launches was given for its first message, in
    /// milliseconds: kept apart from `prepared`, which is what Node's fake
    /// was asked and is held to Node's traces.
    first_message_ms: RefCell<Vec<i64>>,
    /// Whether each of those launches was told its window before was proven
    /// gone, kept apart for the same reason.
    previous_gone: RefCell<Vec<bool>>,
    /// How many windows in a row before each of those launches were given up for
    /// not coming up, kept apart for the same reason.
    starts_given_up: RefCell<Vec<u32>>,
    /// Each `last_used` asked of it, kept apart for the same reason: its session and the
    /// model the conversation's last launch asked for.
    asked_used: RefCell<Vec<(String, Option<String>)>>,
    /// How many times a launch asked the harness's default model.
    defaults_asked: Cell<usize>,
    /// The words its harness says a model it does not have in (`Adapter::model_gone`): none,
    /// as a harness ConsensFlow has not heard say it, unless a test says them.
    pub gone_words: RefCell<Option<String>>,
    /// The model its harness starts on where none is named (`Adapter::default_model`):
    /// left to the harness, unless a test says one, or that there is none.
    pub default: RefCell<Result<Option<String>, NoDefault>>,
    /// The test's items are numbered across its adapters.
    items: Rc<Cell<u64>>,
    /// A `ready` of the test's own; without one a window is ready, and
    /// nothing is asked (the JavaScript fake had none).
    pub ready: RefCell<Option<Ready>>,
    /// A judgment of the test's own of each look `ready_on` is given.
    pub ready_on_look: RefCell<Option<ReadyOnLook>>,
    /// What its windows' input boxes show (`unsent_words`): none, as an adapter
    /// with no reader of its harness's box.
    pub box_words: RefCell<Option<String>>,
    /// What its windows' last `ready` read of the human's input (`human_input`): none, as
    /// an adapter that reads no snapshot of the pane.
    pub human_input: RefCell<Option<cf_proto::panes::HumanInput>>,
    /// A `started` of the test's own, that fails some windows.
    pub started: RefCell<Option<Started>>,
    /// A `came_up` of the test's own, that says a window came up after all.
    pub came_up: RefCell<Option<CameUp>>,
    /// A `prepare` of the test's own, that fails some launches.
    pub prepare: RefCell<Option<Prepare>>,
    /// A `prepare` that does something with the window once the fake's own
    /// has prepared it (`await original(request)`), its answer a turn later
    /// still, as the replacement's promise settled after the original's.
    pub after_prepare: RefCell<Option<AfterPrepare>>,
    /// A `deliver` of the test's own, in place of the fake's.
    pub deliver: RefCell<Option<Deliver>>,
    /// The keys that interrupt a turn in its windows (`adapter.interrupt`):
    /// Escape once, as an adapter that says no more.
    pub interrupt: Cell<Interrupt>,
    /// How its windows' harness keeps its servers (`adapter.servers`): not known,
    /// as an adapter that says no more.
    pub servers: Cell<Servers>,
    /// How its windows' harness reads a human's paste (`adapter.silent_paste`, which no
    /// trace of Node's has): as one that declares nothing.
    pub silent_paste: Cell<Option<SilentPaste>>,
    /// Whether its windows' harness keeps the instructions a resumed
    /// conversation began with (`adapter.keeps_first_instructions`, which no
    /// trace of Node's has): not, as an adapter that says no more.
    pub keeps_first_instructions: Cell<bool>,
    /// Whether every window of its harness is logged into the one account
    /// (`adapter.one_account`, which no trace of Node's has): not, as an
    /// adapter that says no more.
    pub one_account: Cell<bool>,
    /// Whether the machine has one login for its harness, whichever its windows do with a
    /// login changed under them (`adapter.one_login`, T-1357): not, as an adapter that says
    /// no more. A harness with `one_account` has one as well.
    pub one_login: Cell<bool>,
    /// Whether its windows are asked whether they are ready before they have
    /// drawn their screens too, as Devin's are: not, as an adapter that says no more.
    pub ready_while_drawing: Cell<bool>,
    /// Launches the test holds (`hold(adapter, 'prepare', ...)`): one let go
    /// fails with the reason, where the test gave one.
    pub prepare_holds: Holds<String>,
    /// Whether a launch held and let go fails as production's steps do where the launch was
    /// called off while it waited: by what [`cf_harness::launch_wanted`] says then.
    pub honors_call_off: Cell<bool>,
    /// Looks the test holds: one let go fails with the reason, where the test
    /// gave one.
    pub observe_holds: Holds<String>,
    /// Starts the test holds: one let go names the conversation its window
    /// opened, where the test gave one.
    pub start_holds: Holds<String>,
    /// Calls of `ready` the test holds: the test gives a `ready` of its own
    /// too, as the JavaScript fake had none to wrap.
    pub ready_holds: Holds,
    /// Deliveries the test holds.
    pub deliver_holds: Holds,
    /// How its windows take their first message: as they open, as Devin's does
    /// from its file (as the fake of Node's suite took it); or delivered once they
    /// are up as any later message is, as Claude Code's, Pi's and Codex's are.
    pub first: Cell<FirstMessage>,
    /// Where its harness has the Specmint variant installed, when the test says
    /// it has: the `SKILL.md` it answers, for a project whose specs are in the folder
    /// that copy names (`.specs`). Without, or for any other folder, the copy
    /// ConsensFlow would keep for it, which is the same for every launch.
    pub specmint_installed: RefCell<Option<String>>,
    /// The variants it was asked where its harness has them, in order: a launch
    /// that is given no specs asks none.
    pub specmint_asked: RefCell<Vec<Variant>>,
    /// The folder of each of those asks, in the same order: where the project keeps
    /// its specs.
    pub specmint_folders: RefCell<Vec<String>>,
    /// The copies of the skill it was asked to put in place for a chief whose window
    /// was open (`adapter.place_specmint`), in order: the variant, the folder and the
    /// `SKILL.md` each named.
    pub specmint_placed: RefCell<Vec<(Variant, String, String)>>,
    /// Why putting a copy in place fails, while the test says so.
    pub place_fails: RefCell<Option<String>>,
    /// Asks of whether a conversation can be gone on with that the test holds,
    /// told the conversation as `[session]`: what the harness says is its own
    /// when the ask is let go. Node's dispatcher asked nothing of the kind.
    pub resumable_holds: Holds,
    /// Whether each delivery, in order, went with the key that empties the window's input box
    /// of a paste of ours left in it first (`PasteLicence`'s `clear_first`). Not written down in
    /// the traces: Node's dispatcher pressed that key on its own, before the paste.
    pub clear_firsts: RefCell<Vec<bool>>,
    /// Looks at a record with no window open that the test holds, told the
    /// conversation as `[session]`: one let go reads the record as it is then.
    /// Node's dispatcher suite held none.
    pub record_holds: Holds,
    /// Asks of whether a conversation's record ends in a turn that was cut, with no
    /// window open, that the test holds, told the conversation as `[session]`: one
    /// let go reads the record as it is then. Node's dispatcher asked nothing of the
    /// kind.
    pub cut_holds: Holds,
    /// Asks of the last tool call a conversation's record shows, with no window open, that the
    /// test holds, told the conversation as `[session]`: one let go reads the call as it is
    /// then. Node's dispatcher asked nothing of the kind, and `look` is not held by it, so no
    /// recorded trace moves (T-823).
    pub last_call_holds: Holds,
    /// Its windows' record holds a paste in the wrapper Claude Code 2.1.296 puts it
    /// in (`<pasted_content id="…">`), and a launch's first message as it was
    /// given: not, as the fake of Node's suite, which recorded both as given.
    pub wraps_pastes: Cell<bool>,
    /// Its windows' record holds a paste as Claude Code records one that reached it in
    /// pieces, under load (the field bug of 2026-10-25, T-763): each whole piece of a
    /// thousand characters in the wrapper, and the last, shorter piece bare after the last
    /// closing tag. A paste of fewer than a piece is recorded as it was given.
    pub splits_pastes: Cell<bool>,
    /// Its windows' record holds a paste whose lines are paths of images as Claude Code
    /// 2.1.308 keeps one (the field bug T-215): a `[Image #N]` for each at the head of
    /// the message, those lines gone, and the sources as an item of their own after it.
    /// A line is an image's path here when it is an absolute path ending in `.png`.
    pub attaches_images: Cell<bool>,
    /// With `attaches_images`: its windows' paste handler is Claude Code 2.1.314 to
    /// 2.1.317's, read in the binary. It takes the paths of the pictures out of the paste
    /// and drops every blank line of what is left, and only then is the rest of the words
    /// pasted as any paste is (in the wrapper where `wraps_pastes` says), behind the
    /// placeholders: `[Image #1]`, a blank line, the wrapper. Off, the lines are taken
    /// out of the paste as it is recorded, blank lines and wrapper and all.
    pub drops_blanks: Cell<bool>,
    /// Its windows' record holds nothing of the first message a launch gives them:
    /// each goes before its harness takes it, where the fake of Node's suite recorded
    /// it as it prepared the launch.
    pub forgets_first_messages: Cell<bool>,
    /// A window resumed on a conversation reads that conversation's record as the
    /// last window on it left it, as a harness's `--resume` does: not, as the fake of
    /// Node's suite, whose every window began with an empty record.
    pub resumes_records: Cell<bool>,
    /// What a yes to its windows' question about trusting their folder would trust,
    /// where its harness may ask one ([`FakeAdapter::asks_to_trust`]): none, as an
    /// adapter that never asks, which the fake of Node's suite was.
    pub trusts: RefCell<Option<Trusts>>,
    /// A yes to its windows' question trusts each window's own folder, the one it was launched
    /// in, as agy's does ([`FakeAdapter::asks_to_trust_its_own_folder`]): not `trusts`' folder.
    pub trusts_own_folder: Cell<bool>,
    /// How the window's own folder is named in its question, where not as the launch gave it.
    pub trusts_own_folder_as: Cell<Option<FolderNamed>>,
    /// The readings of the windows opened from now on say the record each item
    /// is of: every harness's but Devin's, whose items are its store's.
    pub says_places: Cell<bool>,
    /// Its windows' harness has a word of its own that the window is at rest
    /// (`Window::idle_word`): every harness's but one with no such word, whose
    /// windows are read at rest by the pacing's fallback.
    pub idle_word: Cell<bool>,
    /// A window opened again on a conversation reads what the one before it ended in, as a
    /// harness's record keeps it: the failure of its last turn and the quota it said (a
    /// refusal stays in the record a Resume reads, T-841). Nothing of either, as Node's
    /// suite, where each window began clean.
    pub rereads_failures: Cell<bool>,
    /// Its windows record what they are given, a launch's first message too, and begin
    /// no turn on it: the message stays the last item of their record, and the window
    /// reads at rest (`Some(true)`: Devin and Muse past their first moments) or in flight
    /// (`Some(false)`: Claude Code, Codex and Pi, whose readers take a record that ends on
    /// a message of the user's for a turn begun). None: a message that arrives begins a
    /// turn, as the fake of Node's suite's did (the field bug T-1130).
    pub never_begins: Cell<Option<bool>>,
}

/// How a window's own folder is named in its trust question ([`FakeAdapter::trusts_own_folder_as`]).
pub type FolderNamed = fn(&str) -> String;

impl FakeAdapter {
    /// From now on its windows' harness may ask whether to trust their folder
    /// before it starts, as Claude Code does in a git repository: a yes would
    /// trust `folder`, and `inside` says it is the project's folder or below it.
    /// A window reads its screen as the question where a line holds
    /// `TRUST_QUESTION` (or `TRUST_UNPLACED`: the question, its choice not placed), as
    /// its prompt where a line holds `TRUST_PROMPT` and it shows no question, and as
    /// naming the question's choices where a line holds one of the three or
    /// `TRUST_QUOTED`: a conversation that quotes them.
    pub fn asks_to_trust(&self, folder: &str, inside: bool) {
        self.asks_to_trust_below(folder, inside, None);
    }

    /// The same, a folder above the window's (`servers_above`) naming servers of its own
    /// in its `.mcp.json`, which the dialog of new servers asks of with the project's
    /// ([`TRUST_SERVERS`](super::TRUST_SERVERS)).
    pub fn asks_to_trust_below(&self, folder: &str, inside: bool, servers_above: Option<&str>) {
        self.trusts_own_folder.set(false);
        self.trusts_own_folder_as.set(None);
        *self.trusts.borrow_mut() = Some(Trusts {
            folder: folder.to_owned(),
            inside,
            servers_above: servers_above.map(str::to_owned),
        });
    }

    /// The same, a yes trusting the window's own folder, whatever it is, as agy's does:
    /// its dialog asks of the folder it was started in, a copy's folder in a copy.
    pub fn asks_to_trust_its_own_folder(&self, inside: bool) {
        self.asks_to_trust("", inside);
        self.trusts_own_folder.set(true);
    }

    pub fn new(recorder: Recorder) -> Rc<Self> {
        Self::numbering(recorder, Rc::new(Cell::new(0)))
    }

    /// Another adapter of the same test, with agents of its own: Codex's
    /// own fake (`fakeAdapter('codex')`), its items numbered with this one's.
    pub fn another(&self) -> Rc<Self> {
        Self::numbering(self.recorder.clone(), Rc::clone(&self.items))
    }

    fn numbering(recorder: Recorder, items: Rc<Cell<u64>>) -> Rc<Self> {
        Rc::new(Self {
            recorder,
            agents: RefCell::new(Vec::new()),
            prepared: RefCell::new(Vec::new()),
            first_message_ms: RefCell::new(Vec::new()),
            previous_gone: RefCell::new(Vec::new()),
            starts_given_up: RefCell::new(Vec::new()),
            asked_used: RefCell::new(Vec::new()),
            defaults_asked: Cell::new(0),
            gone_words: RefCell::new(None),
            default: RefCell::new(Ok(None)),
            items,
            ready: RefCell::new(None),
            ready_on_look: RefCell::new(None),
            box_words: RefCell::new(None),
            human_input: RefCell::new(None),
            started: RefCell::new(None),
            came_up: RefCell::new(None),
            prepare: RefCell::new(None),
            after_prepare: RefCell::new(None),
            deliver: RefCell::new(None),
            interrupt: Cell::new(Interrupt {
                presses: 1,
                close_after: None,
            }),
            servers: Cell::new(Servers::Unknown),
            silent_paste: Cell::new(None),
            keeps_first_instructions: Cell::new(false),
            one_account: Cell::new(false),
            one_login: Cell::new(false),
            ready_while_drawing: Cell::new(false),
            prepare_holds: Holds::default(),
            honors_call_off: Cell::new(false),
            observe_holds: Holds::default(),
            start_holds: Holds::default(),
            ready_holds: Holds::default(),
            deliver_holds: Holds::default(),
            first: Cell::new(FirstMessage::Opened),
            specmint_installed: RefCell::new(None),
            specmint_asked: RefCell::new(Vec::new()),
            specmint_placed: RefCell::new(Vec::new()),
            place_fails: RefCell::new(None),
            specmint_folders: RefCell::new(Vec::new()),
            resumable_holds: Holds::default(),
            clear_firsts: RefCell::new(Vec::new()),
            record_holds: Holds::default(),
            cut_holds: Holds::default(),
            last_call_holds: Holds::default(),
            wraps_pastes: Cell::new(false),
            splits_pastes: Cell::new(false),
            attaches_images: Cell::new(false),
            drops_blanks: Cell::new(false),
            forgets_first_messages: Cell::new(false),
            resumes_records: Cell::new(false),
            trusts: RefCell::new(None),
            trusts_own_folder: Cell::new(false),
            trusts_own_folder_as: Cell::new(None),
            says_places: Cell::new(true),
            idle_word: Cell::new(true),
            rereads_failures: Cell::new(false),
            never_begins: Cell::new(None),
        })
    }

    /// The launches prepared, in order.
    pub fn prepared(&self) -> Vec<Value> {
        self.prepared.borrow().clone()
    }

    /// The time each launch prepared was given for its first message, in
    /// milliseconds, in the order they were prepared.
    pub fn first_message_waits(&self) -> Vec<i64> {
        self.first_message_ms.borrow().clone()
    }

    /// Whether each launch prepared was told the program of the window before
    /// it was proven gone, in the order they were prepared.
    pub fn previous_gone(&self) -> Vec<bool> {
        self.previous_gone.borrow().clone()
    }

    /// How many windows in a row before each launch prepared were given up for not
    /// coming up, in the order they were prepared.
    pub fn starts_given_up(&self) -> Vec<u32> {
        self.starts_given_up.borrow().clone()
    }

    /// An item of a conversation, numbered as the test's own: `i-1`, `i-2`…
    pub fn item(&self, role: Role, text: &str) -> Item {
        self.items.set(self.items.get() + 1);
        Item {
            id: Arc::from(format!("i-{}", self.items.get())),
            role,
            text: Arc::from(text),
            complete: role == Role::Assistant,
            at: None,
            commentary: false,
            synthetic: false,
            compaction: false,
            detail: None,
        }
    }

    /// The items the window of `handle` records of `paste`, which its human sent from the
    /// window's input box: what `deliver` would make of it in this window, so the words
    /// as the harness keeps them and, where it attaches images (`attaches_images`), the
    /// sources as the item after them. Nothing is added to the window's record.
    pub fn recorded_as_sent(&self, handle: &str, paste: &str) -> Vec<Item> {
        let earlier: Vec<String> = self
            .agent(handle)
            .items
            .iter()
            .map(|item| item.text.to_string())
            .collect();
        let (words, sources) = self.recorded_text(paste, earlier.iter().map(String::as_str));
        let mut items = vec![self.item(Role::User, &words)];
        items.extend(sources.map(|sources| self.item(Role::Custom, &sources)));
        items
    }

    /// Changes the latest window of `handle`: its own, or its newest session's.
    pub fn with<T>(&self, handle: &str, change: impl FnOnce(&mut FakeAgent) -> T) -> T {
        let mut agents = self.agents.borrow_mut();
        // A window of that very name first: `zeus-coral-canyon` is not `zeus-coral-canyon-2`'s.
        let at = agents
            .iter()
            .rposition(|agent| agent.handle == handle)
            .or_else(|| {
                agents
                    .iter()
                    .rposition(|agent| agent.handle.starts_with(&format!("{handle}-")))
            })
            .unwrap_or_else(|| panic!("no window of {handle}"));
        change(&mut agents[at])
    }

    /// The latest window of `handle` (or of a session of its name), where it has had one.
    pub fn try_agent(&self, handle: &str) -> Option<FakeAgent> {
        let agents = self.agents.borrow();
        agents
            .iter()
            .rfind(|agent| agent.handle == handle)
            .or_else(|| {
                agents
                    .iter()
                    .rfind(|agent| agent.handle.starts_with(&format!("{handle}-")))
            })
            .cloned()
    }

    /// The latest window of `handle`, as it is now.
    pub fn agent(&self, handle: &str) -> FakeAgent {
        self.with(handle, |agent| agent.clone())
    }

    /// Changes the window of `launch`, whichever participant it is for: the
    /// test kept the agent it got (`agent(handle)` of JavaScript was the
    /// object itself) while another project's window took the handle.
    pub fn with_launch<T>(&self, launch: &str, change: impl FnOnce(&mut FakeAgent) -> T) -> T {
        self.of_launch(launch, change)
    }

    /// The agent answers: its turn ends with `text`.
    pub fn answer(&self, handle: &str, text: &str) {
        let item = self.item(Role::Assistant, text);
        self.with(handle, |agent| {
            agent.items.push(item);
            agent.settled = true;
            agent.over = Over::No;
            agent.pending = Pending::default();
            agent.monitors.clear();
            agent.commands.clear();
            agent.took_back = false;
            agent.at_prompt = false;
        });
    }

    /// The agent answers, and its window waits at its prompt, though its record never reads
    /// the turn as over (T-526: a conversation opened again with no proof that the program
    /// before was gone keeps what that program had queued).
    pub fn answer_never_over(&self, handle: &str, text: &str) {
        let item = self.item(Role::Assistant, text);
        self.with(handle, |agent| {
            agent.items.push(item);
            agent.settled = false;
            agent.over = Over::No;
            agent.at_prompt = true;
            agent.pending = Pending::default();
            agent.monitors.clear();
            agent.commands.clear();
        });
    }

    /// The agent answers, and its turn ends with `pending` still running: its
    /// harness lets it take input, and the end of each wakes a turn.
    pub fn answer_leaving(&self, handle: &str, text: &str, pending: Pending) {
        self.answer(handle, text);
        self.with(handle, |agent| agent.pending = pending);
    }

    /// The agent answers, and its turn ends with `pending` still running, `monitors` among
    /// it as the reading says them.
    pub fn answer_leaving_monitors(
        &self,
        handle: &str,
        text: &str,
        pending: Pending,
        monitors: Vec<Monitor>,
    ) {
        self.answer_leaving(handle, text, pending);
        self.with(handle, |agent| agent.monitors = monitors);
    }

    /// The agent answers, and its turn ends with `pending` still running, `commands` among
    /// it as the reading says them.
    pub fn answer_leaving_commands(
        &self,
        handle: &str,
        text: &str,
        pending: Pending,
        commands: Vec<Command>,
    ) {
        self.answer_leaving(handle, text, pending);
        self.with(handle, |agent| agent.commands = commands);
    }

    /// The agent answers, and its turn ends with a background agent still running.
    pub fn answer_leaving_agents(&self, handle: &str, text: &str) {
        self.answer_leaving(
            handle,
            text,
            Pending {
                agents: 1,
                ..Pending::default()
            },
        );
    }

    /// The agent answers, and its turn ends with a job it started in the background
    /// (a command, a monitor) still running.
    pub fn answer_leaving_a_job(&self, handle: &str, text: &str) {
        self.answer_leaving(
            handle,
            text,
            Pending {
                jobs: 1,
                ..Pending::default()
            },
        );
    }

    /// The harness wakes the agent for the end of a job or an agent it left running: a
    /// turn of its own begins with the harness's notification, `said`, as the user's item
    /// Claude Code writes it as.
    pub fn wake(&self, handle: &str, said: &str) {
        let item = self.item(Role::User, said);
        self.with(handle, |agent| {
            agent.items.push(item);
            agent.settled = false;
            agent.over = Over::No;
            agent.pending = Pending::default();
            agent.monitors.clear();
            agent.commands.clear();
            agent.took_back = false;
            agent.at_prompt = false;
        });
    }

    /// A line of the agent's record is torn and passed over, where its next
    /// record goes: its reading says so from now on. The place it stood at.
    pub fn loses_a_line(&self, handle: &str) -> usize {
        self.with(handle, |agent| {
            let place = agent.items.len();
            agent.lost.push(place);
            place
        })
    }

    /// The agent is at work on a turn.
    pub fn busy(&self, handle: &str) {
        self.with(handle, |agent| {
            agent.settled = false;
            agent.over = Over::No;
            agent.pending = Pending::default();
            agent.monitors.clear();
            agent.commands.clear();
            agent.took_back = false;
            agent.at_prompt = false;
        });
    }

    /// The agent's record cannot be read from now on (`unreadable`), or can again: its
    /// window is as it was.
    pub fn unread(&self, handle: &str, unread: bool) {
        self.with(handle, |agent| {
            agent.unreadable = unread.then(|| "the transcript could not be read".to_owned());
        });
    }

    /// The agent is at work on a turn it stops, at once and writing nothing,
    /// when the engine presses the interrupt keys into its window.
    pub fn busy_until_interrupted(&self, handle: &str) {
        self.with(handle, |agent| {
            agent.settled = false;
            agent.stops_when_interrupted = true;
        });
    }

    /// The agent is at work on a turn that an interrupt ends in its record while
    /// its status stays busy: Claude's, with background agents running, whose
    /// interrupted turn writes no count of them (T-604). The look reads it over,
    /// never settled.
    pub fn busy_with_agents_until_interrupted(&self, handle: &str) {
        self.busy(handle);
        self.with(handle, |agent| agent.busy_when_interrupted = true);
    }

    /// As [`Self::busy_with_agents_until_interrupted`], but the interrupt is the one that
    /// cuts the model's writing: no recording shows the prompt taking words with background
    /// work, so on every platform the words wait for the window to rest.
    pub fn busy_with_agents_until_interrupted_in_generation(&self, handle: &str) {
        self.busy_with_agents_until_interrupted(handle);
        self.with(handle, |agent| agent.interrupted_in_generation = true);
    }

    /// The harness refuses the turn as `refuse` says, and the look still does not
    /// read the window settled: its record reads the turn in flight past the
    /// refusal, as Claude's reader read T-502's (a queued message of a process the
    /// window's reopen was not told had gone), or its status says busy.
    pub fn refuse_unsettled(&self, handle: &str, quota: Quota) {
        self.refuse(handle, quota);
        self.with(handle, |agent| agent.settled = false);
    }

    /// Its last turn ended in an abort (`Record::aborted`).
    pub fn ended_in_abort(&self, handle: &str) {
        self.with(handle, |agent| agent.ended_in_abort = true);
    }

    /// Whether the latest window on `session` ended its turn in an abort.
    pub(super) fn aborted_of(&self, session: &str) -> bool {
        let agents = self.agents.borrow();
        agents
            .iter()
            .rev()
            .find(|agent| agent.native == session)
            .is_some_and(|agent| agent.ended_in_abort)
    }

    /// Its record cannot tell, with no window open, whether its turn was cut,
    /// as Devin's cannot.
    pub fn cannot_tell_a_cut(&self, handle: &str) {
        self.with(handle, |agent| agent.cannot_tell_a_cut = true);
    }

    /// Its record, read with no window open, shows the turn it is in begun by the
    /// message of `words`, which came at `at`, where a time is given. The harness reads the
    /// opening from the words as it reads a record's ([`Opening::began_with`]): of them it keeps
    /// the delivery whose header begins them, and no word.
    pub fn turn_began_with(&self, handle: &str, at: Option<&str>, words: &str) {
        let opening = Opening::began_with(words, at.map(str::to_owned));
        self.with(handle, |agent| agent.opening = Some(opening.clone()));
    }

    /// Its harness holds nothing of the window's conversation, as Codex holds
    /// nothing of a thread before its first turn.
    pub fn holds_nothing(&self, handle: &str) {
        self.with(handle, |agent| agent.resumable = Some(false));
    }

    /// Its record cannot tell whether its harness holds the window's
    /// conversation: the engine goes on with it, as it did before it asked.
    pub fn cannot_tell_a_resume(&self, handle: &str) {
        self.with(handle, |agent| agent.resumable = None);
    }

    /// The same, and what it stops it takes back: Claude, stopped before a
    /// word of its answer, has the message of its turn in its input box again
    /// and out of its conversation.
    pub fn busy_until_taken_back(&self, handle: &str) {
        self.busy_until_interrupted(handle);
        self.with(handle, |agent| agent.takes_back = true);
    }

    /// What the window's harness says of its quota.
    pub fn quota(&self, handle: &str, quota: Option<Quota>) {
        self.with(handle, |agent| agent.quota = quota.map(Arc::new));
    }

    /// The window's records say its model changed from `from` to `to` at `at`, with no word
    /// of its harness's own for it.
    pub fn drifts(&self, handle: &str, from: &str, to: &str, at: Option<&str>) {
        let drift = ModelMoved {
            from: from.to_owned(),
            to: to.to_owned(),
            because: "its records name another model with no word of Claude Code's own for it"
                .to_owned(),
            at: at.map(str::to_owned),
        };
        self.with(handle, |agent| agent.model_drift = Some(Arc::new(drift)));
    }

    /// The harness refuses the turn, as Claude Code writes its limit: the
    /// turn ends on the refusal, which the record reads as a failure.
    pub fn refuse(&self, handle: &str, quota: Quota) {
        let mut item = self.item(Role::Assistant, "You've hit your weekly limit");
        if let Quota::Exhausted { at: Some(at), .. }
        | Quota::Unavailable { at: Some(at), .. }
        | Quota::Moved { at: Some(at), .. }
        | Quota::Busy { at: Some(at), .. } = &quota
        {
            item.at = Some(json!(at));
        }
        self.with(handle, |agent| {
            agent.items.push(item);
            agent.quota = Some(Arc::new(quota));
            agent.failed = true;
            agent.settled = true;
            agent.over = Over::No;
            agent.at_prompt = false;
            agent.pending = Pending::default();
            agent.monitors.clear();
            agent.commands.clear();
        });
    }

    /// The window begins a turn of its own, with words nobody pasted (Claude
    /// Code's meta prompt once its limit resets, or what the human typed into
    /// it), dated `at`: in it still.
    pub fn begins_its_own_turn(&self, handle: &str, prompt: &str, at: &str) {
        let mut said = self.item(Role::User, prompt);
        said.at = Some(json!(at));
        self.with(handle, |agent| {
            agent.items.push(said);
            agent.settled = false;
            agent.over = Over::No;
            agent.pending = Pending::default();
            agent.failed = false;
            agent.took_back = false;
            agent.at_prompt = false;
        });
    }

    /// The window's own turn gets through and ends with `text`, dated `at`: as a
    /// harness reads a turn that got through, the refusal before it is no longer
    /// its last word.
    pub fn ends_its_own_turn(&self, handle: &str, text: &str, at: &str) {
        let mut item = self.item(Role::Assistant, text);
        item.at = Some(json!(at));
        self.with(handle, |agent| {
            agent.items.push(item);
            agent.settled = true;
            agent.failed = false;
            agent.quota = None;
        });
    }

    /// A turn gets through: the record writes the agent's words, with their time.
    pub fn writes(&self, handle: &str, text: &str, at: &str) {
        let mut item = self.item(Role::Assistant, text);
        item.at = Some(json!(at));
        item.complete = false;
        self.with(handle, |agent| agent.items.push(item));
    }

    /// The window, opened again on a conversation the app's quit cut in a turn, is
    /// given `prompt`: Claude Code closes the cut turn with a message of its own
    /// (`No response requested.`, no model behind it, dated `at`), the harness's
    /// commentary and synthetic, as its reader reads it while `prompt`, just after
    /// it, is in flight.
    pub fn closes_a_cut_turn(&self, handle: &str, prompt: &str, at: &str) {
        let mut close = self.item(Role::Assistant, "No response requested.");
        close.at = Some(json!(at));
        close.complete = false;
        close.commentary = true;
        close.synthetic = true;
        let mut said = self.item(Role::User, prompt);
        said.at = Some(json!(at));
        self.with(handle, |agent| {
            agent.items.extend([close, said]);
            agent.settled = false;
            agent.failed = false;
            agent.quota = None;
        });
    }

    /// The human switches the window to another conversation: from then on
    /// it writes that one's record, idle at first.
    pub fn switch_to(&self, handle: &str, native: &str) {
        self.with(handle, |agent| {
            let shown = agent.shows.clone().unwrap_or_else(|| agent.native.clone());
            let items = std::mem::take(&mut agent.items);
            let lost = std::mem::take(&mut agent.lost);
            agent.records_settled.insert(shown.clone(), agent.settled);
            agent.records.insert(shown.clone(), items);
            agent.lost_records.insert(shown, lost);
            agent.items = agent.records.get(native).cloned().unwrap_or_default();
            agent.lost = agent.lost_records.get(native).cloned().unwrap_or_default();
            agent.shows = Some(native.to_owned());
            agent.settled = true;
            agent.pending = Pending::default();
            agent.monitors.clear();
            agent.commands.clear();
        });
    }

    pub(super) fn of_launch<T>(&self, launch: &str, read: impl FnOnce(&mut FakeAgent) -> T) -> T {
        let mut agents = self.agents.borrow_mut();
        let agent = agents
            .iter_mut()
            .find(|agent| agent.launch == launch)
            .unwrap_or_else(|| panic!("no window of launch {launch}"));
        read(agent)
    }

    /// Whether the turn `session`'s record ends in was cut, as a harness reads it
    /// with no window open: none where no window had it, or its record cannot tell.
    pub(super) fn cut_of(&self, session: &str) -> Option<TurnLeft> {
        let agents = self.agents.borrow();
        agents
            .iter()
            .rev()
            .find(|agent| agent.native == session)
            .filter(|agent| !agent.cannot_tell_a_cut)
            .map(|agent| match agent.settled {
                true => TurnLeft::AtRest,
                false => TurnLeft::Cut(agent.opening.clone()),
            })
    }

    /// Whether the store of `session` says its window took a paste that begins with
    /// `pasted` (`Records::took`): none where the test gave it no store.
    pub(super) fn took_of(&self, session: &str, pasted: &str) -> Option<bool> {
        let agents = self.agents.borrow();
        agents
            .iter()
            .rev()
            .find_map(|agent| agent.stored.get(session))
            .map(|rows| rows.iter().any(|row| row.starts_with(pasted)))
    }

    /// What the harness says of going on with `session`: what the latest window
    /// that opened on it, or shows it now, is set to say, and that it holds it where
    /// no window had it, as every harness did before it was asked.
    pub(super) fn resumable_of(&self, session: &str) -> Option<bool> {
        let agents = self.agents.borrow();
        agents
            .iter()
            .rev()
            .find(|agent| agent.native == session || agent.shows.as_deref() == Some(session))
            .map_or(Some(true), |agent| agent.resumable)
    }

    /// What the record of `session` says it ran on last, as the latest window on it is set
    /// to say; and the model each ask said the conversation's last launch asked for.
    pub(super) fn used_of(&self, session: &str, asked: Option<&str>) -> Option<Used> {
        self.asked_used
            .borrow_mut()
            .push((session.to_owned(), asked.map(str::to_owned)));
        let agents = self.agents.borrow();
        agents
            .iter()
            .rev()
            .find(|agent| agent.native == session)
            .and_then(|agent| agent.used.clone())
    }

    /// Each `last_used` asked, its session and the model the last launch asked for.
    pub fn asked_used(&self) -> Vec<(String, Option<String>)> {
        self.asked_used.borrow().clone()
    }

    /// How many times the harness's default model was asked for.
    pub fn defaults_asked(&self) -> usize {
        self.defaults_asked.get()
    }

    /// The lines the record of `session` lost, as its last window's reading had them.
    fn lost_of(&self, session: &str) -> Vec<usize> {
        let agents = self.agents.borrow();
        agents
            .iter()
            .rev()
            .find(|agent| agent.native == session)
            .map(|agent| agent.lost.clone())
            .unwrap_or_default()
    }

    /// What the last window on `session` ended in: its failure, with its words, and the quota
    /// it said.
    fn failure_of(&self, session: &str) -> Option<(bool, Option<String>, Option<Arc<Quota>>)> {
        self.agents
            .borrow()
            .iter()
            .rev()
            .find(|agent| agent.native == session)
            .map(|agent| (agent.failed, agent.failure.clone(), agent.quota.clone()))
    }

    /// The last tool call the record of `session` shows, as the latest window on it set it.
    pub(super) fn last_call_of(&self, session: &str) -> Option<Arc<LastCall>> {
        self.agents
            .borrow()
            .iter()
            .rev()
            .find(|agent| agent.native == session)
            .and_then(|agent| agent.last_call.clone())
    }

    /// What the record of `session` holds (`adapter.record`): the latest
    /// window's on it, none where no window had it, and whether the turn it
    /// ends in is over (an agent that was never answered is in one still, as a
    /// window the app's quit cut).
    pub(super) fn record_of(&self, session: &str) -> Option<(Vec<Item>, bool)> {
        let agents = self.agents.borrow();
        agents
            .iter()
            .rev()
            .find(|agent| agent.native == session)
            .filter(|agent| !agent.records_unreadable.iter().any(|left| left == session))
            .map(
                |agent| match agent.shows.as_ref().filter(|shows| *shows != session) {
                    // A conversation the window switched away from is its record as it was left.
                    Some(_) => (
                        agent.records.get(session).cloned().unwrap_or_default(),
                        agent.records_settled.get(session).copied().unwrap_or(true),
                    ),
                    None => (agent.items.clone(), agent.settled),
                },
            )
    }

    /// What this fake's windows record of `paste`, and the sources item that follows it
    /// where pictures were attached: the paste shaped as `splits_pastes` and `wraps_pastes`
    /// say, and its pictures taken out of it as `attaches_images` says; with `drops_blanks`
    /// the pictures and the blank lines first, and the rest shaped.
    fn recorded_text<'a>(
        &self,
        paste: &str,
        earlier: impl Iterator<Item = &'a str>,
    ) -> (String, Option<String>) {
        let shaped = |words: &str| {
            if self.splits_pastes.get() {
                in_pieces(words)
            } else if self.wraps_pastes.get() {
                format!(
                    "\n\n<pasted_content id=\"b118\">\n{words}\n</pasted_content id=\"b118\">\n"
                )
            } else {
                words.to_owned()
            }
        };
        if !self.attaches_images.get() {
            return (shaped(paste), None);
        }
        if self.drops_blanks.get() {
            let (marks, words, sources) = attached_first(paste, earlier);
            return (format!("{marks}{}", shaped(&words)), sources);
        }
        attached(&shaped(paste), earlier)
    }

    /// A delivery into `launch`'s window, as the fake takes it.
    pub(super) fn take(&self, launch: &str, text: &str) -> Admission {
        self.of_launch(launch, |agent| {
            if !agent.admit {
                return Admission::Refused {
                    reason: "refused by the test".to_owned(),
                };
            }
            // Pi's extension sends nothing into a window while the compaction it asked for is at
            // work, whatever the word (its own `compacting` flag): refused busy, no attempt spent.
            if agent.compaction_asked.is_some() || agent.compaction_unreadable {
                return Admission::Busy {
                    reason: "Pi is at work: its extension sends nothing until it is idle"
                        .to_owned(),
                };
            }
            if agent.arrive {
                let (recorded, sources) =
                    self.recorded_text(text, agent.items.iter().map(|item| &*item.text));
                agent.items.push(self.item(Role::User, &recorded));
                if let Some(sources) = sources {
                    // The harness's own words, as the reader makes of the companion.
                    agent.items.push(self.item(Role::Custom, &sources));
                }
                agent.settled = self.never_begins.get().unwrap_or(false);
                agent.pending = Pending::default();
                agent.monitors.clear();
                agent.commands.clear();
                // A message that arrives starts a turn: the one before it ended as it did.
                agent.failed = false;
                agent.failure = None;
                agent.failure_kind = None;
                agent.took_back = false;
                agent.at_prompt = false;
            }
            Admission::Admitted {
                queued: agent.queued,
                paste: None,
            }
        })
    }
}

/// What a window that records a paste it was given in pieces holds of `paste`
/// (`splits_pastes`): Claude Code 2.1.30x under load, the field's items. Each piece of
/// `PIECE` characters is in the wrapper (`\n\n<pasted_content id="…">`, the piece, and the
/// tag closed on a line of its own), three line breaks between two, and the last piece,
/// under a piece, bare after a blank line. A paste of fewer than a piece is recorded as
/// it was given.
fn in_pieces(paste: &str) -> String {
    const PIECE: usize = 1_000;
    let characters: Vec<char> = paste.chars().collect();
    let whole = characters.len() / PIECE;
    if whole == 0 {
        return paste.to_owned();
    }
    let wrapped: Vec<String> = characters
        .chunks(PIECE)
        .take(whole)
        .map(|piece| {
            format!(
                "<pasted_content id=\"b118\">\n{}\n</pasted_content id=\"b118\">",
                piece.iter().collect::<String>()
            )
        })
        .collect();
    let bare: String = characters[whole * PIECE..].iter().collect();
    let tail = if bare.is_empty() {
        "\n".to_owned()
    } else {
        format!("\n\n{bare}")
    };
    format!("\n\n{}{tail}", wrapped.join("\n\n\n"))
}

/// What a window that attaches images records of `paste` (`attaches_images`): the words
/// with a `[Image #N]` for each path on a line of its own at the head, a space between,
/// and no line break before the rest, and the sources as the item that follows, one line
/// to a picture; the words as they are, and none, where the paste names none. The
/// numbers go on from those `earlier` items already hold.
fn attached<'a>(paste: &str, earlier: impl Iterator<Item = &'a str>) -> (String, Option<String>) {
    let (images, rest): (Vec<&str>, Vec<&str>) = paste
        .lines()
        .partition(|line| line.starts_with('/') && line.ends_with(".png"));
    if images.is_empty() {
        return (paste.to_owned(), None);
    }
    let first = earlier
        .map(|text| text.matches("[Image #").count())
        .sum::<usize>()
        + 1;
    let marks: Vec<String> = (first..first + images.len())
        .map(|number| format!("[Image #{number}]"))
        .collect();
    let sources: Vec<String> = images
        .iter()
        .map(|path| format!("[Image: source: {path}]"))
        .collect();
    (
        format!("{}{}", marks.join(" "), rest.join("\n")),
        Some(sources.join("\n")),
    )
}

/// What a window whose paste handler is Claude Code 2.1.314 to 2.1.317's makes of `paste`
/// before the rest of it is pasted (`drops_blanks`): the placeholders (a `[Image #N]` for each
/// path on a line of its own, a space between, numbered on from those `earlier` items
/// already hold), the words that are left with every blank line gone, and the sources item.
/// The paste as it is, and no placeholders, where it names no picture.
fn attached_first<'a>(
    paste: &str,
    earlier: impl Iterator<Item = &'a str>,
) -> (String, String, Option<String>) {
    let (images, rest): (Vec<&str>, Vec<&str>) = paste
        .lines()
        .partition(|line| line.starts_with('/') && line.ends_with(".png"));
    if images.is_empty() {
        return (String::new(), paste.to_owned(), None);
    }
    let first = earlier
        .map(|text| text.matches("[Image #").count())
        .sum::<usize>()
        + 1;
    let marks: Vec<String> = (first..first + images.len())
        .map(|number| format!("[Image #{number}]"))
        .collect();
    let sources: Vec<String> = images
        .iter()
        .map(|path| format!("[Image: source: {path}]"))
        .collect();
    let words: Vec<&str> = rest
        .into_iter()
        .filter(|line| !line.trim().is_empty())
        .collect();
    (marks.join(" "), words.join("\n"), Some(sources.join("\n")))
}

/// The adapter as the engine asks it for one harness.
pub(super) struct Asked {
    harness: String,
    fake: Rc<FakeAdapter>,
}

impl Asked {
    pub(super) fn new(harness: &str, fake: Rc<FakeAdapter>) -> Self {
        Self {
            harness: harness.to_owned(),
            fake,
        }
    }

    /// The launch as the fake prepares it, its call written down at `at`:
    /// what the fake's function does it does when it is made, as far as its
    /// first wait.
    fn made<'a>(
        &'a self,
        launch: &'a Launch<'a>,
        asked: Value,
        at: usize,
    ) -> Work<'a, Result<Prepared, String>> {
        let fake = &self.fake;
        let seam = format!("adapter:{}", self.harness);
        // A test's own `prepare` fails before the real one runs: nothing is
        // prepared and no window made, as where it threw in JavaScript.
        let own = fake.prepare.borrow().clone();
        let overridden = own.is_some();
        if let Some(Err(reason)) = own.map(|own| own(&asked)) {
            return Box::pin(async move {
                fake.recorder
                    .answered(at, json!({ "$error": { "message": reason } }));
                Err(reason)
            });
        }
        // What a test sees of a launch holds the advisor switch where it is on, which is every
        // member's of a project that has not ticked "Advisor tool"; the call written down above
        // does not, so no recorded trace moves for a key Node's never had.
        let mut seen = asked;
        if launch.advisor_off {
            seen["advisorOff"] = json!(true);
        }
        // The prompt suggestion is off in every window of a project that has not ticked it, the
        // chief's too (2026-11-11), so it is on every launch a test sees of such a project; the
        // call written down above does not hold it, so no recorded trace moves.
        if launch.suggestion_off {
            seen["suggestionOff"] = json!(true);
        }
        fake.prepared.borrow_mut().push(seen);
        fake.first_message_ms
            .borrow_mut()
            .push(launch.first_message_ms);
        fake.previous_gone.borrow_mut().push(launch.previous_gone);
        fake.starts_given_up
            .borrow_mut()
            .push(launch.starts_given_up);
        let id = launch.id.as_str().to_owned();
        let native = launch
            .resume
            .map_or_else(|| format!("native-{id}"), str::to_owned);
        let resumed = launch
            .resume
            .filter(|_| fake.resumes_records.get())
            .and_then(|session| fake.record_of(session))
            .map(|(items, _)| items);
        // A window opened again on a conversation reads its record again, lost lines and all.
        let lost = launch
            .resume
            .map(|session| fake.lost_of(session))
            .unwrap_or_default();
        let (failed, failure, quota) = launch
            .resume
            .filter(|_| fake.rereads_failures.get())
            .and_then(|session| fake.failure_of(session))
            .unwrap_or((false, None, None));
        let mut agent = FakeAgent {
            launch: id.clone(),
            handle: launch.handle.to_owned(),
            native: native.clone(),
            items: resumed.unwrap_or_default(),
            settled: true,
            pending: Pending::default(),
            monitors: Vec::new(),
            commands: Vec::new(),
            lost,
            says_places: fake.says_places.get(),
            waiting: None,
            quota,
            model_drift: None,
            admit: true,
            arrive: true,
            queued: false,
            took: false,
            held: false,
            sent_once: false,
            failed,
            failure,
            failure_kind: None,
            last_call: None,
            shows: None,
            ungreeted: Vec::new(),
            records: HashMap::new(),
            records_settled: HashMap::new(),
            stored: HashMap::new(),
            records_unreadable: Vec::new(),
            lost_records: HashMap::new(),
            unnamed: None,
            compaction_asked: None,
            compaction_unreadable: false,
            interrupted: 0,
            stops_when_interrupted: false,
            takes_back: false,
            took_back: false,
            at_prompt: false,
            at_work: false,
            record: None,
            takes_words: None,
            at_work_after_recheck: None,
            rechecked: 0,
            shared: false,
            begun: Vec::new(),
            over: Over::No,
            busy_when_interrupted: false,
            interrupted_in_generation: false,
            cannot_tell_a_cut: false,
            ended_in_abort: false,
            opening: None,
            resumable: Some(true),
            used: None,
            unreadable: None,
            kept_commands: Some(Vec::new()),
            settlement_unknown: false,
        };
        if let Some(message) = launch
            .message
            .filter(|_| !fake.forgets_first_messages.get())
        {
            agent.items.push(fake.item(Role::User, message));
            agent.settled = fake.never_begins.get().unwrap_or(false);
        }
        fake.agents.borrow_mut().push(agent);
        let handle = launch.handle.to_owned();
        let window: Rc<dyn Window> = Rc::new(FakeWindow::new(
            cf_proto::agents::Harness::from_kind(&self.harness)
                .unwrap_or(cf_proto::agents::Harness::Claude),
            seam,
            id.clone(),
            native.clone(),
            launch.directory,
            Rc::clone(fake),
        ));
        Box::pin(async move {
            // A test's own `prepare` is an async function that returns the
            // real one's promise: its answer takes two turns to settle.
            if overridden {
                next_turn().await;
                next_turn().await;
            }
            fake.recorder.answered(
                at,
                json!({
                    "argv": ["/bin/fake-agent", handle],
                    "env": { "FAKE_AGENT": handle },
                    "dropEnv": [],
                    "nativeSession": native,
                    "launch": { "launchId": id, "nativeSession": native },
                }),
            );
            let after = fake.after_prepare.borrow().clone();
            if let Some(after) = after {
                after(&handle);
                next_turn().await;
            }
            Ok(Prepared {
                argv: vec!["/bin/fake-agent".to_owned(), handle.clone()],
                env: vec![("FAKE_AGENT".to_owned(), handle)],
                drop_env: Vec::new(),
                native_session: Some(native),
                window,
            })
        })
    }
}

impl Adapter for Asked {
    /// The fake of Codex ends its window as Codex's does: with the status of why when the
    /// supervisor could not start Codex.
    fn never_ran(&self, status: u32) -> Option<cf_base::startup::StartFailure> {
        (self.harness == "codex")
            .then(|| cf_base::startup::StartKind::of_exit_status(i64::from(status)))
            .flatten()
            .map(cf_base::startup::StartFailure::of)
    }

    fn prepare<'a>(&'a self, launch: &'a Launch<'a>) -> Work<'a, Result<Prepared, String>> {
        let seam = format!("adapter:{}", self.harness);
        let mut asked = json!({
            "launchId": launch.id.as_str(),
            "participant": { "handle": launch.handle },
            "role": launch.role,
            "project": { "id": launch.project },
            "directory": launch.directory,
            "resume": launch.resume,
            "message": launch.message,
            "agent": launch.agent.map(|agent| json!({
                "model": agent.model,
                "effort": agent.effort,
                "thinking": agent.thinking,
                "designer": agent.designer,
            })),
            "instructions": launch.instructions,
        });
        // Said only where a window was given further folders, which no trace of Node's has.
        if !launch.also.is_empty() {
            asked["also"] = json!(launch.also);
        }
        // Said only where the project chose a size for its members' windows to compact
        // at, which no trace of Node's has.
        if let Some(size) = launch.compaction {
            asked["compaction"] = json!(size);
        }
        // Said only where specs were given, which no trace of Node's has.
        if let Some(specs) = launch.specs {
            asked["specs"] = json!({
                "variant": specs.variant.as_str(),
                "folder": specs.folder,
                "skill": specs.skill.path(),
                "installed": matches!(specs.skill, Skill::Global(_)),
            });
        }
        let args = json!([asked.clone()]);
        let at = self
            .fake
            .recorder
            .call(&seam, Some("prepare"), args.clone());
        let wrapped = self.fake.prepare_holds.wrap(&args);
        let Wrapped::Held { .. } = wrapped else {
            let made = self.made(launch, asked, at);
            return Box::pin(async move {
                let prepared = made.await;
                wrapped.after().await;
                prepared
            });
        };
        // A call held is made once the test lets it go, or, where the test
        // gave a reason, fails in its place, as the wrapper's throw did.
        Box::pin(async move {
            if let Some(reason) = wrapped.before().await {
                return Err(reason);
            }
            if self.fake.honors_call_off.get() && !cf_harness::launch_wanted() {
                return Err(cf_harness::CALLED_OFF.to_owned());
            }
            let prepared = self.made(launch, asked, at).await;
            wrapped.after().await;
            prepared
        })
    }

    /// Asked where Node's dispatcher asked nothing, so it is no call of the adapter
    /// in a trace. Its words name the model as Pi's provider would: the id after a provider's slash,
    /// which is the whole of an id with none.
    fn model_gone(&self, words: &str, asked: &str) -> bool {
        let id = asked.split_once('/').map_or(asked, |(_, id)| id);
        self.fake
            .gone_words
            .borrow()
            .as_deref()
            .is_some_and(|gone| words.contains(gone) && words.contains(id))
    }

    /// Asked where Node's dispatcher asked nothing, so it is no call of the adapter
    /// in a trace.
    fn default_model(&self) -> Work<'_, Result<Option<String>, NoDefault>> {
        self.fake
            .defaults_asked
            .set(self.fake.defaults_asked.get() + 1);
        let default = self.fake.default.borrow().clone();
        Box::pin(async move { default })
    }

    /// Asked where Node's dispatcher asked nothing, so it is no call of the adapter
    /// in a trace.
    fn last_used<'a>(&'a self, session: &'a str, asked: Option<&'a str>) -> Work<'a, Option<Used>> {
        Box::pin(async move { self.fake.used_of(session, asked) })
    }

    /// Asked where Node's dispatcher asked nothing, so it is no call of the adapter
    /// in a trace.
    fn resumable<'a>(&'a self, session: &'a str) -> Work<'a, Option<bool>> {
        let wrapped = self.fake.resumable_holds.wrap(&json!([session]));
        Box::pin(async move {
            wrapped.before().await;
            let answer = self.fake.resumable_of(session);
            wrapped.after().await;
            answer
        })
    }

    fn interrupt(&self) -> Interrupt {
        self.fake.interrupt.get()
    }

    fn servers(&self) -> Servers {
        self.fake.servers.get()
    }

    /// Not a call of Node's adapter: nothing is written down of it in the traces.
    fn silent_paste(&self) -> Option<SilentPaste> {
        self.fake.silent_paste.get()
    }

    /// Not a call of Node's adapter: nothing is written down of it in the
    /// traces.
    fn keeps_first_instructions(&self) -> bool {
        self.fake.keeps_first_instructions.get()
    }

    /// Not a call of Node's adapter: nothing is written down of it in the
    /// traces.
    fn one_account(&self) -> bool {
        self.fake.one_account.get()
    }

    /// Not a call of Node's adapter: nothing is written down of it in the
    /// traces.
    fn one_login(&self) -> bool {
        self.fake.one_login.get() || self.fake.one_account.get()
    }

    /// Not a call of Node's adapter: nothing is written down of it in the
    /// traces. As the test says its windows take it ([`FakeAdapter::first`]).
    fn first_message(&self) -> FirstMessage {
        self.fake.first.get()
    }

    /// Not a call of Node's adapter: nothing is written down of it in the
    /// traces. As the harness it answers for takes it: Claude Code and Devin
    /// pasted, their boxes emptied with Control-C, the others over a channel.
    fn input(&self) -> Input {
        match self.harness.as_str() {
            "claude-code" | "devin" => Input::Pasted {
                clear: Some(&[0x03]),
            },
            _ => Input::Channel,
        }
    }

    /// Not a call of Node's adapter: nothing is written down of it in the
    /// traces. What the fake says is where the test says its harness has the
    /// variant installed, else the copy ConsensFlow would keep for it: at a
    /// place that no launch is in, as the adapters' is.
    fn specmint(&self, variant: Variant, folder: &str) -> Result<Skill, String> {
        self.fake.specmint_asked.borrow_mut().push(variant);
        self.fake
            .specmint_folders
            .borrow_mut()
            .push(folder.to_owned());
        let installed = self.fake.specmint_installed.borrow().clone();
        Ok(match (installed, folder == DEFAULT_FOLDER) {
            // An installed copy names the default folder, and serves only a project that
            // keeps its specs there.
            (Some(file), true) => Skill::Global(file),
            (None, true) => Skill::Own(format!(
                "/consensflow/integrations/specmint/fake/{}/.claude/skills/{}/SKILL.md",
                variant.as_str(),
                variant.skill_name()
            )),
            // Another folder is a copy of its own, in a place of its own.
            (_, false) => Skill::Own(format!(
                "/consensflow/integrations/specmint/fake/{}-{}/.claude/skills/{}/SKILL.md",
                variant.as_str(),
                folder.replace('/', "-"),
                variant.skill_name()
            )),
        })
    }

    /// Not a call of Node's adapter: nothing is written down of it in the
    /// traces. What the fake does is write down what it was asked, or fail as the
    /// test says.
    fn place_specmint(&self, specs: &Specs<'_>, _id: &LaunchId) -> Result<(), String> {
        if let Some(cause) = self.fake.place_fails.borrow().clone() {
            return Err(cause);
        }
        self.fake.specmint_placed.borrow_mut().push((
            specs.variant,
            specs.folder.to_owned(),
            specs.skill.path().to_owned(),
        ));
        Ok(())
    }
}
