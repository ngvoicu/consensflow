//! What a look at a harness's own record of a conversation reads: the record's
//! items in its order, and what they say of the turn, written as Node wrote a
//! reading.

use std::sync::Arc;

use cf_base::js;
use serde::ser::{SerializeMap, Serializer};
use serde::Serialize;
use serde_json::Value;

use crate::shared::quota::Quota;
use crate::shared::record::calls::LastCall;
use crate::shared::record::drawn::{Detail, Kind};

/// A look's reading: what the record says, or that it could not say, with
/// the reason (`{unknown: true, reason}`).
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// The look could not read the record (it failed, or never answered): what
    /// the record holds is not known.
    Unknown(String),
    /// The record is not there: a conversation its harness has written nothing of
    /// yet. It was read, and holds nothing. Said as an unknown one is, its reason
    /// as written.
    Missing(String),
    Known(Record),
}

impl Reading {
    /// `unreadable`: a failure to read, said after `unreadable: `.
    pub(crate) fn unreadable(reason: &str) -> Self {
        Reading::Unknown(format!("unreadable: {reason}"))
    }

    /// The reading of a record that is not there, said `unreadable: no <what>`.
    pub(crate) fn missing(what: &str) -> Self {
        Reading::Missing(format!("unreadable: no {what}"))
    }

    /// Whether the look could not read the record at all, so what it holds is not
    /// known. A record that is not there ([`Reading::Missing`]) was read.
    pub fn read_failed(&self) -> bool {
        matches!(self, Reading::Unknown(_))
    }

    /// Why the record was not read, where it was not.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Reading::Unknown(reason) | Reading::Missing(reason) => Some(reason),
            Reading::Known(_) => None,
        }
    }
}

impl Serialize for Reading {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Reading::Unknown(reason) | Reading::Missing(reason) => {
                let mut map = serializer.serialize_map(Some(2))?;
                map.serialize_entry("unknown", &true)?;
                map.serialize_entry("reason", reason)?;
                map.end()
            }
            Reading::Known(record) => record.serialize(serializer),
        }
    }
}

/// What a record says (`resultBase`): its items, and what they say of the
/// turn. The quota is shared, as Node shared the object: the scheduler
/// tells an old refusal from a new one by the object it holds.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub items: Vec<Item>,
    pub in_flight: bool,
    /// Its own question dialog is open: the window waits for the human's answer.
    pub asking: bool,
    pub failed: bool,
    /// Why the turn failed, in the harness's own words where its record has
    /// them (an API's error, a provider's message): the reason the engine's
    /// note gives. None where the record says no more than that it failed. No
    /// reading Node wrote has it.
    #[serde(skip)]
    pub failure: Option<String>,
    /// What kind of failure the harness's record names, in plain words, where it names one it
    /// has a plain name for (Codex's `codex_error_info`: `cyber_policy` is its safety filter
    /// refusing the turn). The words of [`Record::failure`] are the harness's; these are
    /// ConsensFlow's, so the note says them apart. None where the record names no kind, or one
    /// with no plain name. No reading Node wrote has it.
    #[serde(skip)]
    pub failure_kind: Option<String>,
    /// The last tool call the record shows, in pieces: the tool, and its shell command or the
    /// file it works on. It is what a window was doing when it closed under its task, which no
    /// screen of it says (T-823: a Claude Code worker closed with exit 143 three seconds after
    /// its `cargo test --workspace` was killed). Whole as the record has it, within its bound:
    /// the engine decides whether a note may say it, and cuts it short. None where the record
    /// shows no call, or the reader cannot say. No reading Node wrote has it.
    #[serde(skip)]
    pub last_call: Option<Arc<LastCall>>,
    /// The turn was stopped before a word of it, and its harness put its message back in
    /// the input box, out of the conversation it answers from, though the items still
    /// hold it, as the record says (Muse's `run_retracted`). A reader whose record
    /// cannot say it leaves it false, and the window's look infers it where it can
    /// (`Observed::took_back`, Claude's from the interrupt it pressed). Never said: no
    /// reading Node wrote has it.
    #[serde(skip)]
    pub took_back: bool,
    /// The last turn the record shows ended in an abort its harness writes as a turn over
    /// (Pi's `stopReason: "aborted"`): whoever pressed Escape or ended the program leaves the
    /// same step, so no window's quit can be told from a pause by it. Never said.
    #[serde(skip)]
    pub aborted: bool,
    /// The model the window answers from moved to another that nobody the window answers
    /// to chose: its harness switched on its own (Muse after a refused turn, MUS-24). The
    /// latest such move the record shows, where its reader reads one. Never said: no
    /// reading Node wrote has it. A window is never used on it silently
    /// ([`ModelMoved::as_quota`]).
    #[serde(skip)]
    pub model_moved: Option<Arc<ModelMoved>>,
    /// The model the window answers from changed in its harness's records with none of
    /// the harness's own word for it: Claude Code's `message.model` drifts when an alias
    /// is repointed, when a window restarts on another model and at each flip of
    /// `opusplan`. Said to the human once and never held on (T-816). Never said.
    #[serde(skip)]
    pub model_drift: Option<Arc<ModelMoved>>,
    pub quota: Option<Arc<Quota>>,
    pub settlement: Settlement,
    /// What the settled turn left running that its harness wakes its agent for as
    /// each ends: said only for what there is, and no reading Node wrote has it.
    #[serde(flatten)]
    pub pending: Pending,
    /// The monitors among the jobs pending, as the harness's record says them (Claude
    /// Code's): said only where there are any, and no reading Node wrote has them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub monitors: Vec<Monitor>,
    /// The commands among the jobs pending (the jobs that are no monitors), as the
    /// harness's record says them: when each began and whether a time limit moved it into
    /// the background (Claude Code's reader). A reader that cannot say leaves it empty and
    /// the count of `pending.jobs` stands. Never said: no reading Node wrote has it.
    #[serde(skip)]
    pub commands: Vec<Command>,
    /// Where the record's lines stand: those torn and passed over, the record each item
    /// began in, and what the last of them leave in the harness's input box. Never said:
    /// no reading Node wrote has it.
    #[serde(skip)]
    pub lines: Box<Lines>,
    /// The items only the history shows (a model's thinking, a call still running, a
    /// compaction no item says), each with the place among [`Record::items`] it stands
    /// before ([`Timeline`](crate::shared::record::drawn::Timeline)): no reader of the conversation's words comes to one.
    /// Never said: no reading Node wrote has them.
    #[serde(skip)]
    pub beside: Vec<(usize, Item)>,
}

/// A harness that moved a window's model on its own: from the model the window answered
/// from to another, which no one the window answers to asked for (the human's own `/model`
/// is not one). Why a harness did, where it says: after a refusal, at a `/clear`. The
/// engine never goes on in such a window unasked (MUS-24).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelMoved {
    pub from: String,
    pub to: String,
    /// What the move came after, in plain words.
    pub because: String,
    /// When the record says it happened.
    pub at: Option<String>,
}

impl ModelMoved {
    /// The words the human and the requester are told it in.
    pub fn words(&self) -> String {
        format!(
            "its model moved from {} to {} on its own ({}), a model nobody chose",
            self.from, self.to, self.because
        )
    }

    /// The move as the engine holds on it ([`Quota::Moved`]): the window is marked out
    /// until the human says it may go on, and nothing is sent to it meanwhile, as to an
    /// account whose billing was refused ([`Quota::Unavailable`]), though no teammate's turn
    /// and no allowance releases it: only their word for that member.
    pub fn as_quota(&self) -> Quota {
        Quota::Moved {
            at: self.at.clone(),
            because: self.words(),
        }
    }
}

/// A message given to the window after its task's turn ([`Lines::sent_after_task`]): its item's
/// id, which a record written again may renumber, and its words, which say what was sent. Its
/// words are never printed: its `Debug` says only how many characters they are.
#[derive(Clone, PartialEq, Eq)]
pub struct SentAfterTask {
    pub id: Arc<str>,
    pub text: Arc<str>,
}

impl std::fmt::Debug for SentAfterTask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SentAfterTask")
            .field("id", &self.id)
            .field("chars", &self.text.chars().count())
            .finish()
    }
}

/// Where a record's lines stand, as its reader read them (T-223, T-290, T-483). Behind a box in
/// [`Record`], which a reader's `Err` holds too ([`crate::records::Open`]): a reading stays
/// as small as one without them (the merge with turn-end, T-494).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lines {
    /// The lines of the record that were torn and passed over, each by the
    /// place among the records it stood at, in order: records lost, which the
    /// items miss.
    pub lost: Vec<usize>,
    /// The place among the records of the record each item began in, one an
    /// item, which [`Lines::lost`] is counted in: none where the harness's
    /// items are not its record's lines (Devin's, from its store).
    pub places: Option<Vec<usize>>,
    /// The turn is over, and its harness put the command it began with back in its
    /// input box, where what is pasted next goes in after it: Claude Code's compaction
    /// cancelled with Escape (its reader, T-483).
    pub put_back: bool,
    /// The turn reads in flight only for the harness's own notices of background work it
    /// queued after the turn ended, with nothing of a turn for them begun (Claude Code's
    /// notifications, its reader): a turn is to begin for each while its program runs,
    /// and none began where it no longer does (T-814).
    pub held_by_notices: bool,
    /// The identity of each Stop of its harness's own end of a turn that the record cannot tie to
    /// any message it holds (or that names none), while a turn reads in flight (agy's Stop
    /// hook, T-1906): the turn stays in flight, and the engine tells whoever can act, once for
    /// each Stop, by its identity, ever (T-1929, 18).
    pub unmatched_stops: Vec<String>,
    /// The board message (its id) whose turn a later turn ended with no result of its own (a
    /// person's line typed while the task's turn was at work), where its harness runs one turn
    /// at a time (agy, T-1989, 22): the engine tells whoever can act once for the message
    /// (T-2585).
    pub ended_without_result: Vec<i64>,
    /// The messages given to the window that its record shows after the task's turn, which the
    /// reader leaves out of its items (agy's: a person's lines after the turn a board message
    /// began, T-1929), each by its item's id and its words, in order. They are no part of the
    /// task; the engine reads from them only that the window's input box was sent since (a send
    /// empties it, T-2654 finding 4), and whether the send was a paste of its own, by its words
    /// (T-2657 finding 4). Empty for a reader that leaves nothing out.
    pub sent_after_task: Vec<SentAfterTask>,
    /// The harness says the window is not free though no turn runs (Pi's word `busy`: it
    /// compacts, sums up a branch, or holds a prompt someone submitted): neither at rest nor at
    /// work ([`Record::neither`]).
    pub busy: bool,
    /// A turn the record ended reads at rest at this time (milliseconds since the epoch) if
    /// nothing is written before it, and until then neither at rest nor at work: Pi's record
    /// read by its quiet alone, with no word of its extension's.
    pub settles_at: Option<i64>,
    /// The turn reads at work by the harness's own word (Pi's extension says a run is on), not
    /// by what its record shows.
    pub said_at_work: bool,
    /// The harness says its window rests, and the record has not yet what the result is read
    /// from (Pi's word names a leaf the file as read lacks): a stop is paid, and no result is taken
    /// and no words go in until it has.
    pub rested: bool,
}

/// A monitor a turn armed that its harness has said no end of: its task's id, what its
/// agent called it, what it watches, the time of the record of the call that armed it
/// (milliseconds since the epoch, where the record says one), and the notice of its end
/// that came with no word of how it ended, where one did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    pub id: Arc<str>,
    pub description: Arc<str>,
    pub source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub called: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<Notice>,
}

/// A command a turn started in the background that its harness has said no end of: its
/// task's id, when it began running (milliseconds since the epoch, where the record says a
/// time), and the time limit it passed where that is what moved it into the background.
/// A command run in the background from its call began when the call returned. A command
/// that was run in the foreground with a time limit and passed it is moved by Claude Code
/// (`toolUseResult.timedOutAfterMs`) and goes on running: it began that limit before the
/// record that says so (T-1181; the field board's T-299, whose worker did not notice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub id: Arc<str>,
    pub since: Option<i64>,
    pub limit_ms: Option<i64>,
}

/// What a monitor watches, as the call that armed it says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    /// A command, which a process of the window runs: its call names one, not empty,
    /// and no other source.
    Command,
    /// A socket (`ws`), which no process of the window runs.
    Socket,
    /// Neither: no process of the window to look for. Claude Code 2.1.308 refuses such a
    /// call (its schema takes exactly one of `command` and `ws`), which starts no job, and
    /// an MCP server's own monitor is armed by no Monitor call: it is the safe reading of a
    /// call no version this reader knows writes (Calliope on 136a7158).
    Server,
}

/// A notice of a monitor's end as the record reports it, not verified: the line in
/// `<event>` with no status, which is Claude Code's own or a line of the watched
/// command's that says the same, and the time its record says it came, where it says
/// one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub end: End,
    pub at: Option<Arc<str>>,
}

/// How a monitor's notice says it ended, which may be a command's line that says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum End {
    /// It says its time ran out (`[Monitor expired after …]`, `[Monitor timed out …]`).
    Expired,
    /// It says it was stopped (`[Monitor stopped]`, `[Monitor stopped — too much output
    /// …]`).
    Stopped,
    /// It says its socket closed (`[WebSocket closed: …]`).
    Closed,
}

/// What a turn left running that its harness wakes its agent for as each ends (Claude
/// Code does). The window takes input between turns, and the end of one wakes a turn of
/// its own: a task whose turn ended so is not done. The jobs are known of a turn still
/// under way too; the agents only of a turn that is over.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    /// The background agents and workflows, as the harness counts them on the record
    /// that ends the turn, and again on the record of each turn after it: what it says
    /// last is how many run. Said as `agentsPending: true` where there are any, as it
    /// was before the count was kept.
    #[serde(
        rename = "agentsPending",
        serialize_with = "any",
        skip_serializing_if = "is_none"
    )]
    pub agents: usize,
    /// The jobs a tool call started in the background (a command, a monitor) and the
    /// harness has said no end of, as the reader counts them from the records that
    /// start and end each (`claude::record::jobs`).
    #[serde(rename = "jobsPending", skip_serializing_if = "is_none")]
    pub jobs: usize,
    /// The jobs of a process ConsensFlow saw gone before it opened the conversation
    /// again, of which no end was said: no longer waited on, and not known to have
    /// ended (a job its shell detached can outlive its window).
    #[serde(rename = "jobsRetired", skip_serializing_if = "is_none")]
    pub retired: usize,
    /// The monitors among the jobs that said they ended ([`Notice`]): pending all the same,
    /// as a line of a watched command's could say it. Where the notice is Claude Code's
    /// the monitor is over in Claude Code and wakes its agent no more (T-181); where it is
    /// a command's line, the monitor watches on. What runs in the window tells which of a
    /// command's ([`Record::monitors`] says which watch one).
    #[serde(rename = "monitorsNoticed", skip_serializing_if = "is_none")]
    pub noticed: usize,
}

impl Pending {
    /// How many it waits on, of agents and jobs: what keeps a task working.
    pub fn total(self) -> usize {
        self.agents.saturating_add(self.jobs)
    }
}

/// Whether a count is none, for a reading that leaves a count of none unsaid.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_none(count: &usize) -> bool {
    *count == 0
}

/// A count said as whether there are any.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn any<S: Serializer>(count: &usize, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_bool(*count > 0)
}

impl Record {
    /// `resultBase()`: no items, nothing in flight, settlement unknown.
    pub(crate) fn new() -> Self {
        Self {
            items: Vec::new(),
            in_flight: false,
            asking: false,
            failed: false,
            failure: None,
            failure_kind: None,
            last_call: None,
            took_back: false,
            aborted: false,
            model_moved: None,
            model_drift: None,
            quota: None,
            settlement: Settlement::Unknown,
            pending: Pending::default(),
            monitors: Vec::new(),
            commands: Vec::new(),
            lines: Box::default(),
            beside: Vec::new(),
        }
    }

    /// Whether the record says its window is neither at rest nor at work: its harness says it is
    /// busy with no turn ([`Lines::busy`]), or a turn it ended waits out its quiet
    /// ([`Lines::settles_at`]). No key is pressed into it, no stop is paid, nothing is taken as a
    /// result and nothing is sent until it says one or the other.
    pub fn neither(&self) -> bool {
        self.lines.busy || self.lines.settles_at.is_some()
    }
}

/// Whether the turn is over: `{state: 'unknown' | 'in-flight' | 'settled'}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settlement {
    Unknown,
    InFlight,
    Settled,
}

impl Serialize for Settlement {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let state = match self {
            Settlement::Unknown => "unknown",
            Settlement::InFlight => "in-flight",
            Settlement::Settled => "settled",
        };
        let mut map = serializer.serialize_map(Some(1))?;
        map.serialize_entry("state", state)?;
        map.end()
    }
}

/// Who an item is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    Tool,
    /// What the harness put in the conversation itself: an extension's
    /// message, a hook's context.
    Custom,
}

/// An item as a reading returns it (`emit`): its native id, who it is from,
/// its text, whether it is complete, and when, as the record had it (a
/// timestamp's text, or a number). Its id and text are shared, so a later
/// reading that keeps the item copies neither.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: Arc<str>,
    pub role: Role,
    pub text: Arc<str>,
    pub complete: bool,
    /// None where JavaScript held `undefined`: a column the store has not.
    /// A reading leaves it out, as `JSON.stringify` does.
    pub at: Option<Value>,
    /// A progress note, as Codex marks one: said only when true.
    pub commentary: bool,
    /// An assistant's item with nothing of the model's in it: Claude Code's close
    /// of a turn it found cut, and the step Pi writes of a run that failed or was aborted
    /// before the model's first token. No
    /// turn got through it. And a user's item with no human's words in it, the
    /// harness's own: Claude Code's `<task-notification>`. Never said: a reading is
    /// the one Node wrote.
    pub synthetic: bool,
    /// The summary a compaction writes in the user's place (Claude Code's
    /// `isCompactSummary`): the harness's own, and no message of the user's. Never
    /// said: a reading is the one Node wrote, which read it as the user's.
    pub compaction: bool,
    /// What the history draws of it besides its words ([`Detail`]): none where its reader
    /// says nothing more of it than its role does ([`Item::kind`]). Never said: a reading is
    /// the one Node wrote.
    pub detail: Option<Arc<Detail>>,
}

impl Item {
    /// What it is, as the history draws it: what its detail says, else what its role says
    /// (a compaction's summary is a compaction's).
    pub fn kind(&self) -> Kind {
        if let Some(detail) = &self.detail {
            return detail.kind;
        }
        if self.compaction {
            return Kind::Compaction;
        }
        match self.role {
            Role::User => Kind::Prompt,
            Role::Assistant => Kind::Text,
            Role::Tool => Kind::Tool,
            Role::Custom => Kind::Notice,
        }
    }
}

impl Serialize for Item {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("id", &*self.id)?;
        map.serialize_entry("role", &self.role)?;
        map.serialize_entry("text", &*self.text)?;
        map.serialize_entry("complete", &self.complete)?;
        if let Some(at) = &self.at {
            map.serialize_entry("at", at)?;
        }
        if self.commentary {
            map.serialize_entry("commentary", &true)?;
        }
        map.end()
    }
}

/// `nativeId`: an item's id as the record gave it, or the failure of a record
/// that gave none: `missing native <kind> id at record <seq>`.
pub(crate) fn native_id(
    value: Option<&Value>,
    kind: &str,
    seq: &Value,
) -> Result<Arc<str>, String> {
    match value {
        Some(Value::String(id)) if !id.is_empty() => Ok(Arc::from(id.as_str())),
        _ => Err(format!(
            "missing native {kind} id at record {}",
            js::text(Some(seq))
        )),
    }
}

/// Why a record that is JSON's `null` fails its look: Node read a field of
/// it, and V8 threw.
pub(crate) fn null_record(index: usize) -> String {
    format!("record {index} is null, where an object was read")
}

/// `visibleText`: what a value shows as text. Text is itself, nothing is
/// nothing, a list is its parts on lines of their own (see [`visible_part`]),
/// and anything else is its JSON.
pub(crate) fn visible_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        None | Some(Value::Null) => String::new(),
        Some(Value::Array(parts)) => parts
            .iter()
            .map(visible_part)
            .collect::<Vec<_>>()
            .join("\n"),
        Some(other) => js::stringify(other),
    }
}

/// A part of a list as [`visible_text`] shows it: text is itself, an object
/// its own `text` when it has one, anything else its JSON.
pub(crate) fn visible_part(part: &Value) -> String {
    match part {
        Value::String(text) => text.clone(),
        Value::Object(fields) => match fields.get("text") {
            Some(Value::String(text)) => text.clone(),
            _ => js::stringify(part),
        },
        other => js::stringify(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_reading_is_written_as_node_wrote_one() {
        let mut record = Record::new();
        record.items.push(Item {
            id: Arc::from("msg_1"),
            role: Role::Assistant,
            text: Arc::from("Done."),
            complete: true,
            at: Some(json!("2026-09-06T17:27:06.000Z")),
            commentary: false,
            synthetic: false,
            compaction: false,
            detail: None,
        });
        record.items.push(Item {
            id: Arc::from("msg_2"),
            role: Role::Assistant,
            text: Arc::from("Reading the diff"),
            complete: false,
            at: None,
            commentary: true,
            synthetic: false,
            compaction: false,
            detail: None,
        });
        // A compaction's summary is the user's item it was to Node.
        record.items.push(Item {
            id: Arc::from("u_1"),
            role: Role::User,
            text: Arc::from("Summary"),
            complete: true,
            at: None,
            commentary: false,
            synthetic: false,
            compaction: true,
            detail: None,
        });
        record.settlement = Settlement::InFlight;
        assert_eq!(
            serde_json::to_string(&Reading::Known(record)).unwrap(),
            r#"{"items":[{"id":"msg_1","role":"assistant","text":"Done.","complete":true,"at":"2026-09-06T17:27:06.000Z"},{"id":"msg_2","role":"assistant","text":"Reading the diff","complete":false,"commentary":true},{"id":"u_1","role":"user","text":"Summary","complete":true}],"inFlight":false,"asking":false,"failed":false,"quota":null,"settlement":{"state":"in-flight"}}"#
        );
        // What a settled turn left running is said only where there is some: agents as
        // they always were, the jobs, the retired jobs and the monitors noticed by their
        // counts, and the monitors.
        let mut pending = Record::new();
        pending.pending = Pending {
            agents: 2,
            jobs: 1,
            retired: 3,
            noticed: 1,
        };
        pending.monitors = vec![Monitor {
            id: Arc::from("b615qv2gd"),
            description: Arc::from("ticks"),
            source: Source::Command,
            called: None,
            notice: Some(Notice {
                end: End::Expired,
                at: Some(Arc::from("2026-10-21T23:03:10.329Z")),
            }),
        }];
        let written = serde_json::to_string(&Reading::Known(pending)).unwrap();
        assert!(
            written.ends_with(r#""agentsPending":true,"jobsPending":1,"jobsRetired":3,"monitorsNoticed":1,"monitors":[{"id":"b615qv2gd","description":"ticks","source":"command","notice":{"end":"expired","at":"2026-10-21T23:03:10.329Z"}}]}"#),
            "{written}"
        );
        assert_eq!(
            serde_json::to_string(&Reading::unreadable("no codex rollout for s")).unwrap(),
            r#"{"unknown":true,"reason":"unreadable: no codex rollout for s"}"#
        );
    }

    #[test]
    fn a_record_that_is_not_there_was_read_and_one_that_could_not_be_read_failed() {
        let missing = Reading::missing("claude transcript for s");
        assert_eq!(
            serde_json::to_string(&missing).unwrap(),
            r#"{"unknown":true,"reason":"unreadable: no claude transcript for s"}"#,
            "said as it was before it had a name of its own"
        );
        assert!(!missing.read_failed());
        assert!(Reading::unreadable("the records thread ended").read_failed());
        // A failure whose words begin as a missing record's do is a failure still:
        // SQLite's own, in Devin's store.
        assert!(Reading::unreadable("no such column: id").read_failed());
        assert!(Reading::Unknown("missing session id".to_owned()).read_failed());
        assert!(!Reading::Known(Record::new()).read_failed());
    }

    #[test]
    fn an_item_with_no_native_id_fails_its_record() {
        assert_eq!(
            native_id(Some(&json!("a")), "codex item", &json!(3))
                .unwrap()
                .as_ref(),
            "a"
        );
        for missing in [None, Some(json!("")), Some(json!(5)), Some(json!(null))] {
            assert_eq!(
                native_id(missing.as_ref(), "codex item", &json!(3)).unwrap_err(),
                "missing native codex item id at record 3"
            );
        }
    }

    #[test]
    fn visible_text_is_what_node_showed() {
        assert_eq!(visible_text(Some(&json!("x"))), "x");
        assert_eq!(visible_text(None), "");
        assert_eq!(visible_text(Some(&json!(null))), "");
        assert_eq!(
            visible_text(Some(
                &json!(["a", { "text": "b" }, { "type": "image" }, 2.0, null, ["c"]])
            )),
            "a\nb\n{\"type\":\"image\"}\n2\nnull\n[\"c\"]"
        );
        assert_eq!(visible_text(Some(&json!({ "a": 1.5 }))), r#"{"a":1.5}"#);
        assert_eq!(visible_text(Some(&json!(true))), "true");
    }
}
