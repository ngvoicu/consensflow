//! What the pane host says of a window's end and of its screen, beyond which
//! pane it is: the exit code a program ended with and the last lines its
//! screen showed. The host sends them with `pane.exit`, and answers them to a
//! `pane.snapshot` that asks; the daemon keeps them for the failure note of a
//! window that did not come up.
//!
//! Every field is optional on the wire, and a body without one is a host that
//! does not say (an older one, or a test's): "does not say" is not "said
//! nothing". A screen that showed nothing is an empty `tail`.
//!
//! The host also says what a window's program started and left running: the
//! processes of the window's tree that began after the turn did and that it can
//! tell are the turn's work, which `pane.mark` fixes the start of
//! ([`MarkRequest`]) and `pane.background` answers ([`BackgroundProcess`]), and
//! which `pane.exit` lists for a window that closed with some of it running: the window's
//! close ends them, and nothing else does (a turn ends nothing it left running). It chooses
//! what it names itself, from the whole of what it can tell: the daemon names no process.
//! A process it cannot tell the turn's from the harness's it says nothing of, nor does it
//! name what it cannot prove the turn's by a chain of processes that run to a shell the
//! harness started. It says too which commands of the window's harness run in its tree
//! now, where it can tell them (`pane.commands`, answered by [`Background`] or by nothing).

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The field of a `pane.snapshot` answer that says how long, in milliseconds, what the
/// pane's screen shows has not changed: null where its screen has shown nothing yet. This,
/// not how long the pane has printed nothing (`outputQuietMs`), is how a window's screen is
/// read at rest or still being drawn: a harness can print without end and change nothing a
/// person sees (Muse Code 1.4.14 at rest after a command it ran in the background was
/// stopped, T-1083). What still asks for the output's own quiet is a paste's Enter, which
/// waits for the window to have done with the paste, and a reader of an input box asking
/// whether the window answered the human's last key at all.
pub const SCREEN_QUIET_MS: &str = "screenQuietMs";

/// The kinds of bytes a write of the human's path into a pane can hold, as the host
/// names them in a snapshot's `humanWrites`: characters typed; a bracketed paste; Enter;
/// Backspace or Ctrl+U; another control key; an escape sequence (an arrow, a function key,
/// Alt with a key); a terminal string (OSC, DCS, APC, PM, SOS); a mouse report; a focus
/// report.
pub const HUMAN_WRITE_CLASSES: [&str; 9] = [
    "text", "paste", "enter", "erase", "control", "escape", "string", "mouse", "focus",
];

/// What the pane host said of the human's input into a window (`pane.snapshot`), for the
/// trace of a delivery held at that look: how many writes of their keys it took, how long
/// since the last, whether it counts words typed and not sent, and its last writes as how
/// long ago, how many bytes and of what kinds (T-839, Calliope's T-844). Read field by
/// field and nothing else of the snapshot, a kind only by its known name: never a byte of
/// what was typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HumanInput {
    pub typed: Option<u64>,
    pub typed_quiet_ms: Option<u64>,
    pub unsent: Option<bool>,
    pub writes: Vec<HumanWrite>,
}

/// One of the human's last writes into a pane ([`HumanInput`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HumanWrite {
    pub ago_ms: u64,
    pub length: u64,
    pub classes: Vec<&'static str>,
}

impl HumanInput {
    /// What `snapshot`, a host's answer to `pane.snapshot`, says of the human's input;
    /// none where it did not answer.
    pub fn of(snapshot: &Value) -> Option<Self> {
        if snapshot.get("ok") != Some(&Value::Bool(true)) {
            return None;
        }
        let write = |write: &Value| {
            Some(HumanWrite {
                ago_ms: write.get("agoMs")?.as_u64()?,
                length: write.get("length")?.as_u64()?,
                classes: write
                    .get("classes")?
                    .as_array()?
                    .iter()
                    .filter_map(|class| {
                        HUMAN_WRITE_CLASSES
                            .into_iter()
                            .find(|known| class.as_str() == Some(known))
                    })
                    .collect(),
            })
        };
        Some(Self {
            typed: snapshot.get("typed").and_then(Value::as_u64),
            typed_quiet_ms: snapshot.get("typedQuietMs").and_then(Value::as_u64),
            unsent: snapshot.get("unsent").and_then(Value::as_bool),
            writes: snapshot
                .get("humanWrites")
                .and_then(Value::as_array)
                .map(|writes| writes.iter().filter_map(write).collect())
                .unwrap_or_default(),
        })
    }
}

/// The evidence a box read empty sets the host's count of the person's keys aside on (N17):
/// the screen the host kept at one of those keys, which the harness's reader read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Evidence {
    /// At the first key the count cannot follow after their last character the box held text,
    /// they typed no character since, and the box now reads empty.
    Erased,
    /// Every character the count holds came in one write, into a screen that showed a dialog
    /// or a picker and not the box.
    Elsewhere,
}

/// What a `pane.write_paste` that goes over the count says of why (`readEmpty`): the look's
/// count of the person's keys and the evidence the look's reader read. The host admits it only
/// where it holds that screen itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadEmpty {
    pub typed: u64,
    pub by: Evidence,
}

/// Why a paste's Enter went when it did ([`PasteReport::enter`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EnterReason {
    /// The window echoed the paste and went quiet.
    Echo,
    /// The host's cap for the paste came.
    Cap,
    /// The cap and its grace were over, with the window's output still not drawn.
    Overdue,
    /// No Enter: the paste asked for its echo (`enterNeedsEcho`) and the window drew nothing of
    /// it. [`PasteReport::entered`] is false with it, and nothing of the paste was sent.
    Unechoed,
}

impl EnterReason {
    /// The fixed words a warning says it in.
    pub fn words(self) -> &'static str {
        match self {
            Self::Echo => "Enter after the window's echo",
            Self::Cap => "Enter at the cap",
            Self::Overdue => "Enter overdue, the window's output still not drawn",
            Self::Unechoed => "no Enter, the window drew nothing of the paste",
        }
    }
}

impl PasteReport {
    /// How the paste went, in fixed words, for a warning: why the Enter went (or that its write
    /// failed) and what the window printed, from the numbers alone.
    pub fn how_it_went(&self) -> String {
        // A withheld Enter is no failed write: it says why none was written.
        let enter = if self.entered || self.enter == EnterReason::Unechoed {
            self.enter.words()
        } else {
            "the Enter's write failed"
        };
        let printed = if self.printed > 0 {
            "the window printed after the paste"
        } else if self.printed_while_written > 0 {
            "the window printed while the paste was written, and nothing after"
        } else {
            "the window printed nothing during or after the paste"
        };
        format!("{enter}; {printed}")
    }
}

fn is_true(value: &bool) -> bool {
    *value
}

fn yes() -> bool {
    true
}

/// How a paste went, as the pane host saw it between the paste and its Enter (`pane.write_paste`'s
/// `paste`): numbers and fixed words only, never a byte of the body or of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PasteReport {
    /// Bytes written for the paste (the clearing key, the brackets, the body).
    pub bytes: u64,
    /// Why the Enter's wait ended.
    pub enter: EnterReason,
    /// Paste written to Enter written.
    pub waited_ms: u64,
    /// Of that, how long the Enter was held for output not drawn.
    pub pending_ms: u64,
    /// Bytes the window printed from the paste's admission to the end of its write.
    pub printed_while_written: u64,
    /// Bytes it printed from the end of the write to the Enter. Both zero is no echo.
    pub printed: u64,
    /// End of the write to the first byte printed after it; none where none came.
    pub first_print_ms: Option<u64>,
    /// How long it had printed nothing when the Enter went (at the most `waitedMs`).
    pub quiet_ms: u64,
    /// Whether the screen's last lines and cursor at the Enter differ from those at admission;
    /// none where the host did not look at the Enter (the window not current, or its screen busy).
    pub box_changed: Option<bool>,
    /// The window's output count at the Enter.
    pub read: u64,
    /// False where the paste went in and the Enter's write failed.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub entered: bool,
}

/// The most lines of a screen the host sends as its tail, and so the most a
/// request for it gets. Empty lines are not counted: they are not sent.
pub const TAIL_LINES: usize = 12;

/// The most lines of a screen as drawn (`bottom`) a snapshot sends.
pub const BOTTOM_LINES: usize = 40;

/// The last `max` of `lines` that say something, the oldest first: no empty line, and no line that is
/// only drawing (a border, a rule, a prompt's `$`) with no letter or digit in it. A pane host's tail of
/// its screen (`Screen::tail` of cf-panes), and so what the engine reads of a window's screen: the
/// dialog reader's corpus cuts its screens with it too (T-1243), for a screen is not the same one with
/// its empty lines and its rules in.
pub fn word_tail<I>(lines: I, max: usize) -> Vec<String>
where
    I: IntoIterator<Item = String>,
{
    let mut lines: Vec<String> = lines
        .into_iter()
        .filter(|line| line.chars().any(char::is_alphanumeric))
        .collect();
    lines.drain(..lines.len().saturating_sub(max));
    lines
}

/// How long the host gives a window's programs, once asked to end, before what is left
/// of them is killed: a close that finds them all gone sooner does not wait, and on
/// Windows, where nothing is asked, there is no grace (`cf-panes`' `close`). A kill is
/// answered only after it, and the engine waits for that answer no longer than three
/// times this before a member's give-up goes on without the window's exit (its
/// `KILL_ANSWER_WAIT`, derived from this: T-414 P3-6).
pub const CLOSE_GRACE: Duration = Duration::from_secs(10);

/// The most processes the host names when it says what a window left running
/// (it says how many there are besides): a note quotes a few, and a frame is
/// no place for a build's hundred processes.
pub const BACKGROUND_PROCESSES: usize = 16;
/// The most characters of a process's command line the host sends, a mark of
/// where it was cut at the end: a frame is no place for a build's whole one.
pub const COMMAND_CHARS: usize = 512;

/// How a window's harness keeps its own processes (its MCP servers, its helpers)
/// apart from the commands its agent starts, which the host cannot tell by
/// anything the processes are: a server and a recording run are both children of
/// the harness. The harness's adapter says it of its windows and every
/// `pane.mark` carries it. Each shape says what is the harness's, and so no turn's
/// work, however late it began, and the host ends none of it: what it lists and
/// ends as the turn's is what a shell the harness started started, and what that
/// started, and these are told apart from it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Servers {
    /// In the process group of the window's program, which leads it: the harness
    /// starts them whenever it likes (Claude Code, as it takes its first message),
    /// and runs every command its agent starts in a group of its own. What the
    /// group holds besides the window's program, and what any process in it starts
    /// (a browser a server launches, in a group of its own too), is the harness's.
    /// What the window's program itself starts is the agent's.
    InGroup,
    /// What the window had outside that group when its first turn began: the
    /// harness starts them with the window, each in a group of its own (Codex's
    /// plugins), and the agent's commands are started by the harness's own
    /// process, which is in the window's group. What any of them starts later is
    /// the harness's.
    AtLaunch,
    /// Where the platform has no process groups to keep them in (a Windows job object,
    /// which holds the window's processes whole): the harness runs every command of its
    /// agent in a shell it starts for that command (Claude Code's Git Bash `bash.exe`, or
    /// PowerShell), and starts its servers as the programs they are (`node`, `uvx`, npm's
    /// `cmd.exe /c npx …`), never in a shell of its own. No process is the harness's by
    /// where it is; a command is such a shell, and what runs under it while it runs
    /// (`cf-panes`' `background`). Claude Code on Windows (T-906).
    ByShell,
    /// Not known: no process is told for the harness's by where it is, so only what
    /// the host can prove the harness's by its program (a program named for it
    /// that is beside its own binary, and what descends from one) is left alone, and
    /// only what it can prove the turn's (a shell the harness started after the
    /// mark and what the shell started, by a chain of processes that run) is the
    /// turn's: what it can tell neither it leaves alone, and does not name. What a
    /// harness is until someone has looked at what a window's tree holds with a
    /// command of its agent running; and what a word this host does not know reads
    /// as.
    #[default]
    #[serde(other)]
    Unknown,
}

impl Servers {
    /// Whether it is not known how the harness keeps them: what a request says
    /// by saying nothing.
    pub fn is_unknown(&self) -> bool {
        *self == Servers::Unknown
    }
}

/// A `pane.mark` request: a turn is about to begin in the pane, and what its
/// tree has now came before it. `servers` says how the window's harness keeps its
/// own processes, and `harness` which harness it is (`claude`, `codex`…), by whose
/// name the host knows the programs of its own; a request without either (an older
/// daemon's) is one that does not say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MarkRequest {
    pub id: String,
    pub generation: u64,
    #[serde(default, skip_serializing_if = "Servers::is_unknown")]
    pub servers: Servers,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
}

/// A process the window's program started and left running past its turn: its
/// number, and the command line it was started with, as far as the host could
/// read it (`COMMAND_CHARS` at most; the program alone where it could read no more).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackgroundProcess {
    pub pid: u32,
    pub command: String,
}

/// A process that may be a window's and was not ended when the window closed: its number
/// and the name the system gives its program, nothing of its command line or environment.
/// Only the environment the window gave its program, read where the process runs, says it
/// may be the window's, which is no proof (another program can hand that environment on to
/// work that is none of the window's), so the host names it and never signals it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PossiblyLeft {
    pub pid: u32,
    pub program: String,
}

/// `pane.background`'s answer: what the window's tree has running that began
/// after the window's last `pane.mark` and that the host can tell is the turn's
/// work, or work detached from it that the window's close ends (a job whose shell has gone:
/// `nohup … &`, `Start-Process`), `total` of it and the first `processes` of it by how long ago
/// they began.
/// A window with no mark has none: nothing says where its turn began. And what may be
/// the window's and runs outside its tree (`possiblyLeft`, as `pane.exit` names it at a
/// close), which the host names and never signals: a pause leaves both running (T-487).
/// A look at the commands of the window's harness names none of that.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Background {
    pub total: usize,
    pub processes: Vec<BackgroundProcess>,
    #[serde(
        default,
        rename = "possiblyLeft",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub possibly_left: Vec<PossiblyLeft>,
}

/// `pane.commands`' answer, under `commands`: the commands of the window's harness that
/// run in its tree now, listed as `pane.background` lists its answer, where the host can
/// tell them; `null` where it cannot, which is not "none". A command is what the window's
/// program started in a process group of its own: Claude Code runs each command of its
/// agent so (a Bash call, a Monitor's, a background job's, in the foreground or not, and
/// what one `exec`s keeps the group), and its hooks and status line, a moment each; its
/// MCP servers and helpers stay in the window's group. The host tells them only of a
/// window whose harness keeps its servers in the window's group ([`Servers::InGroup`]), on
/// a platform with groups, and of one whose harness runs each command in a shell of its
/// own where there are none ([`Servers::ByShell`], a Windows job object): there a command
/// is such a shell the harness started after the rest the request names, or the window's
/// launch, and what runs under it while it runs (T-906). It is
/// `null` too where a process of the window cannot be read (another user's, as a command
/// that `exec`s `sudo` becomes), which may be a command: the answer says so then
/// ([`CommandsAnswer`]). What ran at the rest the request
/// names (`since`, a number `pane.rest` answered) is left out, and what the host proves
/// began before the time it names (`after`; the host's clock watch): a server or helper
/// that left the window's group.
pub type Commands = Option<Background>;

/// A `pane.commands` request: the pane, the rest whose processes are no command (`since`),
/// where the daemon names one, and the time before which a process began is no command
/// (`after`, milliseconds since the epoch), where it names one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CommandsRequest {
    pub id: String,
    pub generation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<i64>,
}

/// `pane.commands`' answer: the commands ([`Commands`]), and, where they are `null`
/// because a process of the window cannot be read (another user's), `unreadable`, or
/// because the window's processes kept changing while the host read them, `unsettled`
/// (Calliope on 136a7158, Astraeus on 02a6cd4f: on a platform that tells them, neither is a
/// "cannot tell", and a later look may read them all).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandsAnswer {
    pub commands: Commands,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unreadable: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsettled: bool,
}

/// A `pane.rest` request: the pane, and the rests the daemon still names (`keep`), which
/// the host keeps however many come after them (Astraeus on 136a7158).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RestRequest {
    pub id: String,
    pub generation: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keep: Vec<u64>,
}

/// `pane.rest`'s answer, under `rest`: the number the host keeps the window's processes
/// under, now that the daemon says the window is at rest, for a later `pane.commands` to
/// name; `null` where it tells no commands of the window.
pub type Rest = Option<u64>;

/// `pane.exit`'s body: the pane that ended, and what the host kept of its end.
/// The pane must be named; a field of the rest that is not what it should be
/// is a field the host did not say, and the exit is the exit all the same.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaneExit {
    pub id: String,
    pub generation: u64,
    /// The program's exit code, when the host could read it before it sent
    /// this. A program ended by a signal has the code 1 and its `signal`.
    #[serde(
        default,
        deserialize_with = "or_unsaid",
        skip_serializing_if = "Option::is_none"
    )]
    pub exit_code: Option<u32>,
    /// The signal that ended the program, by the name the system gives it.
    #[serde(
        default,
        deserialize_with = "or_unsaid",
        skip_serializing_if = "Option::is_none"
    )]
    pub signal: Option<String>,
    /// The last lines the window's screen showed, the empty ones left out, the
    /// oldest first.
    #[serde(
        default,
        deserialize_with = "or_unsaid",
        skip_serializing_if = "Option::is_none"
    )]
    pub tail: Option<Vec<String>>,
    /// What the window's program started and left running when the window
    /// closed, which the close ended: the processes of its tree that began after
    /// its last `pane.mark`. Empty for a window with none, and for a host that
    /// does not say.
    #[serde(
        default,
        deserialize_with = "or_none_said",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub background: Vec<BackgroundProcess>,
    /// What may be the window's and runs on, not ended, as the exit is told: on macOS, a
    /// process that carries the window's marker, began after its program, and is in a
    /// session whose leader has gone, which the close may not signal (a job a tool shell
    /// detached, and what a server the window started hands its environment to). Empty
    /// for a window with none, and for a host that does not say.
    #[serde(
        default,
        deserialize_with = "or_none_said",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub possibly_left: Vec<PossiblyLeft>,
    /// The window's program, by its process number, where the host could not prove it
    /// gone when it sent this, though it had begun to end it and waited a while for the
    /// end (0 where its number was not known): it may still run. None where it has gone.
    #[serde(
        default,
        deserialize_with = "or_unsaid",
        skip_serializing_if = "Option::is_none"
    )]
    pub survivor: Option<u32>,
}

/// The event the pane host sends when a process of the app waits on a macOS privacy dialog
/// (`pane.tcc`, [`TccPrompt`]): on a Mac, every window's process has the app as its
/// responsible process, so a gated folder or library that a worker's command touches is asked
/// in the app's name, on the Mac's screen, and the command waits for an answer (T-1194).
pub const TCC_PROMPT_EVENT: &str = "pane.tcc";

/// The event the host sends once when it cannot read the system's log of those dialogs
/// (`pane.tcc_unreadable`, [`TccUnreadable`]): none is then told of.
pub const TCC_UNREADABLE_EVENT: &str = "pane.tcc_unreadable";

/// `pane.tcc`'s body: a process of the app is waiting on a privacy dialog. The system's log
/// names the process and the service; the host says which window's tree the process is in,
/// where it is in one. A body without `service`, `pid` or `program` is no prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TccPrompt {
    /// The window whose tree holds the process: none for a process of the app's that is
    /// no window's (a job a shell detached, or the app's own).
    #[serde(
        default,
        deserialize_with = "or_unsaid",
        skip_serializing_if = "Option::is_none"
    )]
    pub id: Option<String>,
    #[serde(
        default,
        deserialize_with = "or_unsaid",
        skip_serializing_if = "Option::is_none"
    )]
    pub generation: Option<u64>,
    /// The service the system asks about, as it names it without its `kTCCService`
    /// (`MediaLibrary`, `Photos`, `SystemPolicyDocumentsFolder`).
    pub service: String,
    /// The process that waits, by its number.
    pub pid: u32,
    /// The program it runs, by its file's name (`ls`, `find`, `claude`).
    pub program: String,
}

/// `pane.tcc_unreadable`'s body: the host could not read the system's log of privacy dialogs,
/// and says why in the words the reader printed. `id` and `generation` name a window that was
/// open, so the daemon can tell its project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TccUnreadable {
    #[serde(
        default,
        deserialize_with = "or_unsaid",
        skip_serializing_if = "Option::is_none"
    )]
    pub id: Option<String>,
    #[serde(
        default,
        deserialize_with = "or_unsaid",
        skip_serializing_if = "Option::is_none"
    )]
    pub generation: Option<u64>,
    /// What the reader said before it ended (empty where it said nothing).
    pub said: String,
}

/// A list as it should be, or an empty one: what is not a list of `T` was not said.
fn or_none_said<'de, D, T>(field: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    Ok(or_unsaid(field)?.unwrap_or_default())
}

/// A field as it should be, or none: what is not a `T` was not said.
fn or_unsaid<'de, D, T>(field: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = serde_json::Value::deserialize(field)?;
    Ok(serde_json::from_value(value).ok())
}

/// A `pane.snapshot` request. Without `tail` the answer is what it has always
/// been; with it, the answer also holds the screen's last `tail` lines, which
/// a snapshot polled every few moments does not carry unasked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotRequest {
    pub id: String,
    pub generation: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail: Option<usize>,
    /// The screen's last lines as drawn, its rules and empty prompt among
    /// them: the answer's `bottom`, where an adapter reads its harness's
    /// input box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<usize>,
}

/// The part of a `pane.snapshot` answer a request for the tail adds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotTail {
    #[serde(
        default,
        deserialize_with = "or_unsaid",
        skip_serializing_if = "Option::is_none"
    )]
    pub tail: Option<Vec<String>>,
}

/// How a harness's window reads a human's paste where it reads the paste's keys without drawing
/// anything until it has read them all (`pane.open`'s `silentPaste`, from the adapter). On Windows
/// the console hands a paste on to the program as key presses, and such a harness takes an Enter
/// that comes while they are still coming for a line break in the paste. Where a window declares
/// it, the pane host holds the human's keys after their paste until the window has drawn it:
/// never sooner than `pace` says it could have read it, by output that came `drawn_after_ms` or
/// more after the paste (its reaction to the first key comes sooner), then `quiet_ms` of nothing,
/// and at the most `most_ms` and `most_us_per_character` for each character, whatever it drew. A
/// window that declares nothing has the human's keys written as they come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SilentPaste {
    /// How long the window takes to read each character, in microseconds.
    pub pace_us_per_character: u64,
    pub drawn_after_ms: u64,
    pub quiet_ms: u64,
    pub most_ms: u64,
    pub most_us_per_character: u64,
}

impl SilentPaste {
    /// How long a paste of `characters` takes the window to read, at its pace.
    pub fn read_ms(&self, characters: usize) -> u64 {
        per_character_ms(self.pace_us_per_character, characters)
    }

    /// The longest the human's keys wait after a paste of `characters`.
    pub fn most_ms(&self, characters: usize) -> u64 {
        self.most_ms
            .saturating_add(per_character_ms(self.most_us_per_character, characters))
    }
}

/// `characters` at `us` microseconds each, in milliseconds.
fn per_character_ms(us: u64, characters: usize) -> u64 {
    us.saturating_mul(u64::try_from(characters).unwrap_or(u64::MAX)) / 1_000
}

#[cfg(test)]
mod tests {
    /// What the pane host sends as a screen's tail: the lines that say something, the last twelve, the
    /// oldest first; the empty lines and the rules are not in it, and no line is cut.
    #[test]
    fn a_tail_keeps_the_last_lines_that_hold_a_letter_or_a_digit() {
        let drawn =
            |lines: &[&str]| -> Vec<String> { lines.iter().map(|l| (*l).to_owned()).collect() };
        let screen = drawn(&[
            "",
            "  Worked for 5s • 16:00",
            "",
            "────────────────────",
            "› Ask Codex to do anything",
            "› ",
            "  ? for shortcuts",
            "⏵⏵ ───",
            "  42",
        ]);
        assert_eq!(
            word_tail(screen.clone(), 12),
            [
                "  Worked for 5s • 16:00",
                "› Ask Codex to do anything",
                "  ? for shortcuts",
                "  42"
            ]
        );
        assert_eq!(
            word_tail(screen, 2),
            ["  ? for shortcuts", "  42"],
            "the last lines, the oldest first"
        );
        assert!(word_tail(drawn(&["", "───", "▌"]), 12).is_empty());
    }

    /// A silent paste's wait is its pace and its cap for the paste's length, and goes on the
    /// wire in the words the pane host reads.
    #[test]
    fn a_silent_paste_says_its_read_time_and_its_cap_for_a_pastes_length() {
        let silent = SilentPaste {
            pace_us_per_character: 600,
            drawn_after_ms: 50,
            quiet_ms: 120,
            most_ms: 1_000,
            most_us_per_character: 1_000,
        };
        assert_eq!(silent.read_ms(7_775), 4_665);
        assert_eq!(silent.most_ms(7_775), 8_775);
        assert_eq!(silent.most_ms(0), 1_000);
        let wire = serde_json::to_value(silent).unwrap();
        assert_eq!(
            wire,
            serde_json::json!({
                "paceUsPerCharacter": 600, "drawnAfterMs": 50, "quietMs": 120,
                "mostMs": 1000, "mostUsPerCharacter": 1000,
            })
        );
        assert_eq!(serde_json::from_value::<SilentPaste>(wire).unwrap(), silent);
    }

    use serde_json::json;

    use super::*;

    /// A paste's report goes on the wire in the host's words, says the Enter failed only where
    /// it did, and refuses a word it does not know.
    #[test]
    fn a_paste_report_says_in_fixed_words_what_was_printed_and_how_the_enter_went() {
        let report = |entered, printed_while_written, printed| PasteReport {
            bytes: 10,
            enter: EnterReason::Cap,
            waited_ms: 2000,
            pending_ms: 0,
            printed_while_written,
            printed,
            first_print_ms: (printed > 0).then_some(5),
            quiet_ms: 100,
            box_changed: None,
            read: 1,
            entered,
        };
        assert_eq!(
            report(true, 0, 0).how_it_went(),
            "Enter at the cap; the window printed nothing during or after the paste"
        );
        assert_eq!(
            report(true, 7, 0).how_it_went(),
            "Enter at the cap; the window printed while the paste was written, and nothing after"
        );
        assert_eq!(
            report(true, 0, 7).how_it_went(),
            "Enter at the cap; the window printed after the paste"
        );
        assert_eq!(
            report(false, 0, 0).how_it_went(),
            "the Enter's write failed; the window printed nothing during or after the paste"
        );
    }

    /// A paste whose Enter the host withheld for want of an echo says so, never that the Enter's
    /// write failed, and goes on the wire as `unechoed` with `entered: false`.
    #[test]
    fn an_unechoed_paste_says_no_enter_was_written_and_never_that_one_failed() {
        let report = PasteReport {
            bytes: 7302,
            enter: EnterReason::Unechoed,
            waited_ms: 5003,
            pending_ms: 0,
            printed_while_written: 0,
            printed: 0,
            first_print_ms: None,
            quiet_ms: 5003,
            box_changed: Some(false),
            read: 48213377,
            entered: false,
        };
        assert_eq!(
            report.how_it_went(),
            "no Enter, the window drew nothing of the paste; the window printed nothing during or after the paste"
        );
        let wire = serde_json::to_value(report).unwrap();
        assert_eq!(wire["enter"], json!("unechoed"));
        assert_eq!(wire["entered"], json!(false));
        assert_eq!(serde_json::from_value::<PasteReport>(wire).unwrap(), report);
    }

    #[test]
    fn a_paste_report_goes_on_the_wire_in_numbers_and_fixed_words() {
        let report = PasteReport {
            bytes: 603,
            enter: EnterReason::Cap,
            waited_ms: 2003,
            pending_ms: 0,
            printed_while_written: 0,
            printed: 0,
            first_print_ms: None,
            quiet_ms: 2003,
            box_changed: Some(false),
            read: 48213377,
            entered: true,
        };
        let wire = serde_json::to_value(report).unwrap();
        assert_eq!(
            wire,
            json!({
                "bytes": 603, "enter": "cap", "waitedMs": 2003, "pendingMs": 0,
                "printedWhileWritten": 0, "printed": 0, "firstPrintMs": null,
                "quietMs": 2003, "boxChanged": false, "read": 48213377,
            })
        );
        assert_eq!(
            serde_json::from_value::<PasteReport>(wire.clone()).unwrap(),
            report
        );
        let mut failed = wire.clone();
        failed["entered"] = json!(false);
        assert!(
            !serde_json::from_value::<PasteReport>(failed)
                .unwrap()
                .entered
        );
        let mut unknown = wire;
        unknown["body"] = json!("x");
        assert!(serde_json::from_value::<PasteReport>(unknown).is_err());
    }

    #[test]
    fn an_exit_of_an_older_host_names_its_pane_and_says_nothing_else() {
        let exit: PaneExit =
            serde_json::from_value(json!({ "id": "p1-zeus", "generation": 4 })).unwrap();
        assert_eq!(
            exit,
            PaneExit {
                id: "p1-zeus".to_owned(),
                generation: 4,
                exit_code: None,
                signal: None,
                tail: None,
                background: Vec::new(),
                possibly_left: Vec::new(),
                survivor: None,
            }
        );
        assert_eq!(
            serde_json::to_value(&exit).unwrap(),
            json!({ "id": "p1-zeus", "generation": 4 }),
            "what is not said is not written"
        );
    }

    #[test]
    fn an_exit_carries_its_code_its_signal_and_the_lines_its_screen_ended_with() {
        let body = json!({
            "id": "p1-zeus",
            "generation": 4,
            "exitCode": 3,
            "signal": "Hangup: 1",
            "tail": ["No API key found", "Use /login"],
        });
        let exit: PaneExit = serde_json::from_value(body.clone()).unwrap();
        assert_eq!(exit.exit_code, Some(3));
        assert_eq!(exit.signal.as_deref(), Some("Hangup: 1"));
        assert_eq!(
            exit.tail,
            Some(vec!["No API key found".to_owned(), "Use /login".to_owned()])
        );
        assert_eq!(serde_json::to_value(&exit).unwrap(), body);
    }

    #[test]
    fn an_exit_lists_what_the_window_left_running_and_an_older_host_lists_nothing() {
        let body = json!({
            "id": "p1-zeus",
            "generation": 4,
            "background": [{ "pid": 4242, "command": "python3 lock.py record --run 7" }],
        });
        let exit: PaneExit = serde_json::from_value(body.clone()).unwrap();
        assert_eq!(
            exit.background,
            vec![BackgroundProcess {
                pid: 4242,
                command: "python3 lock.py record --run 7".to_owned()
            }]
        );
        assert_eq!(serde_json::to_value(&exit).unwrap(), body);
        // Not a list of processes: not said, and the exit stands.
        let unsaid: PaneExit = serde_json::from_value(
            json!({ "id": "p", "generation": 1, "background": [{ "pid": "4242" }] }),
        )
        .unwrap();
        assert_eq!(unsaid.background, Vec::new());
    }

    #[test]
    fn an_exit_names_what_may_be_the_windows_and_was_not_ended_and_an_older_host_names_nothing() {
        let body = json!({
            "id": "p1-zeus",
            "generation": 4,
            "possiblyLeft": [{ "pid": 4242, "program": "node" }],
        });
        let exit: PaneExit = serde_json::from_value(body.clone()).unwrap();
        assert_eq!(
            exit.possibly_left,
            vec![PossiblyLeft {
                pid: 4242,
                program: "node".to_owned()
            }]
        );
        assert_eq!(serde_json::to_value(&exit).unwrap(), body);
        let older: PaneExit =
            serde_json::from_value(json!({ "id": "p1-zeus", "generation": 4 })).unwrap();
        assert_eq!(older.possibly_left, Vec::new());
        // Not a list of processes: not said, and the exit stands.
        let unsaid: PaneExit = serde_json::from_value(
            json!({ "id": "p", "generation": 1, "possiblyLeft": [{ "pid": -1 }] }),
        )
        .unwrap();
        assert_eq!(unsaid.possibly_left, Vec::new());
    }

    #[test]
    fn a_mark_says_how_the_harness_keeps_its_servers_only_when_it_is_known_and_an_older_daemons_says_nothing(
    ) {
        let older: MarkRequest =
            serde_json::from_value(json!({ "id": "p1-zeus", "generation": 4 })).unwrap();
        assert_eq!(
            older,
            MarkRequest {
                id: "p1-zeus".to_owned(),
                generation: 4,
                servers: Servers::Unknown,
                harness: None,
            }
        );
        assert_eq!(
            serde_json::to_value(&older).unwrap(),
            json!({ "id": "p1-zeus", "generation": 4 }),
            "the request is what it was for a harness that says no more"
        );

        for (word, servers) in [
            ("inGroup", Servers::InGroup),
            ("atLaunch", Servers::AtLaunch),
            ("byShell", Servers::ByShell),
        ] {
            let body = json!({ "id": "p1-zeus", "generation": 4, "servers": word });
            let said: MarkRequest = serde_json::from_value(body.clone()).unwrap();
            assert_eq!(said.servers, servers);
            assert_eq!(serde_json::to_value(&said).unwrap(), body);
        }
    }

    #[test]
    fn a_mark_names_the_harness_only_where_the_daemon_knows_which_it_is() {
        let body =
            json!({ "id": "p1-zeus", "generation": 4, "servers": "atLaunch", "harness": "codex" });
        let said: MarkRequest = serde_json::from_value(body.clone()).unwrap();
        assert_eq!(said.harness.as_deref(), Some("codex"));
        assert_eq!(serde_json::to_value(&said).unwrap(), body);

        let alone: MarkRequest =
            serde_json::from_value(json!({ "id": "p1-zeus", "generation": 4, "harness": "pi" }))
                .unwrap();
        assert_eq!(alone.servers, Servers::Unknown);
        assert_eq!(
            serde_json::to_value(&alone).unwrap(),
            json!({ "id": "p1-zeus", "generation": 4, "harness": "pi" })
        );
    }

    #[test]
    fn a_way_of_keeping_servers_this_host_does_not_know_is_not_known_and_the_mark_stands() {
        // A newer daemon's word: the window is marked, told by time alone.
        let said: MarkRequest = serde_json::from_value(
            json!({ "id": "p1-zeus", "generation": 4, "servers": "inTheMoon" }),
        )
        .unwrap();
        assert_eq!(said.servers, Servers::Unknown);
        assert!(said.servers.is_unknown());
        assert!(!Servers::InGroup.is_unknown() && !Servers::AtLaunch.is_unknown());
        assert!(!Servers::ByShell.is_unknown());
    }

    #[test]
    fn a_mark_names_its_pane_and_refuses_what_it_does_not_know() {
        for refused in [
            json!({ "generation": 4 }),
            json!({ "id": "p", "generation": "4" }),
            json!({ "id": "p", "generation": 4, "servers": 7 }),
            json!({ "id": "p", "generation": 4, "harness": 7 }),
            json!({ "id": "p", "generation": 4, "group": true }),
            // What the field was called before the second way was known.
            json!({ "id": "p", "generation": 4, "harnessGroup": true }),
        ] {
            assert!(
                serde_json::from_value::<MarkRequest>(refused.clone()).is_err(),
                "{refused}"
            );
        }
    }

    #[test]
    fn a_screen_that_showed_nothing_is_an_empty_tail_and_not_an_absent_one() {
        let said: PaneExit =
            serde_json::from_value(json!({ "id": "p", "generation": 1, "tail": [] })).unwrap();
        assert_eq!(said.tail, Some(Vec::new()));
        assert_eq!(serde_json::to_value(&said).unwrap()["tail"], json!([]));
    }

    #[test]
    fn a_field_that_is_not_what_it_should_be_was_not_said_and_the_exit_stands() {
        let exit: PaneExit = serde_json::from_value(json!({
            "id": "p1-zeus",
            "generation": 4,
            "exitCode": "3",
            "signal": 9,
            "tail": ["a", 7],
            "survivor": "4242",
        }))
        .unwrap();
        assert_eq!(
            exit,
            PaneExit {
                id: "p1-zeus".to_owned(),
                generation: 4,
                exit_code: None,
                signal: None,
                tail: None,
                background: Vec::new(),
                possibly_left: Vec::new(),
                survivor: None,
            }
        );
        let survived: PaneExit = serde_json::from_value(json!({
            "id": "p1-zeus", "generation": 4, "survivor": 4242,
        }))
        .unwrap();
        assert_eq!(survived.survivor, Some(4242));
        // The pane is the one thing an exit must name.
        assert!(serde_json::from_value::<PaneExit>(json!({ "generation": 4 })).is_err());
        assert!(
            serde_json::from_value::<PaneExit>(json!({ "id": "p", "generation": "4" })).is_err()
        );
        let answer: SnapshotTail =
            serde_json::from_value(json!({ "ok": true, "tail": "not a list" })).unwrap();
        assert_eq!(answer, SnapshotTail::default());
    }

    #[test]
    fn a_snapshot_asks_for_the_tail_only_when_it_wants_it() {
        let plain = SnapshotRequest {
            id: "p1-zeus".to_owned(),
            generation: 2,
            tail: None,
            bottom: None,
        };
        assert_eq!(
            serde_json::to_value(&plain).unwrap(),
            json!({ "id": "p1-zeus", "generation": 2 }),
            "the request the adapters make is as it was"
        );
        let asking = SnapshotRequest {
            tail: Some(TAIL_LINES),
            ..plain
        };
        assert_eq!(
            serde_json::to_value(&asking).unwrap(),
            json!({ "id": "p1-zeus", "generation": 2, "tail": TAIL_LINES })
        );
        assert!(serde_json::from_value::<SnapshotRequest>(
            json!({ "id": "p", "generation": 1, "lines": 3 })
        )
        .is_err());
    }

    #[test]
    fn a_snapshot_asks_for_the_screen_as_drawn_only_when_it_wants_it() {
        let asking = SnapshotRequest {
            id: "p1-zeus".to_owned(),
            generation: 2,
            tail: None,
            bottom: Some(BOTTOM_LINES),
        };
        let body = json!({ "id": "p1-zeus", "generation": 2, "bottom": BOTTOM_LINES });
        assert_eq!(serde_json::to_value(&asking).unwrap(), body);
        assert_eq!(
            serde_json::from_value::<SnapshotRequest>(body).unwrap(),
            asking
        );
    }

    #[test]
    fn a_tcc_prompt_names_the_window_when_the_host_found_one_and_none_when_it_did_not() {
        let held = TccPrompt {
            id: Some("p1-zeus".to_owned()),
            generation: Some(2),
            service: "MediaLibrary".to_owned(),
            pid: 22913,
            program: "ls".to_owned(),
        };
        let body = json!({
            "id": "p1-zeus", "generation": 2, "service": "MediaLibrary", "pid": 22913,
            "program": "ls"
        });
        assert_eq!(serde_json::to_value(&held).unwrap(), body);
        assert_eq!(serde_json::from_value::<TccPrompt>(body).unwrap(), held);
        // A process of the app that no window holds says no window.
        let loose = TccPrompt {
            id: None,
            generation: None,
            ..held
        };
        let body = json!({ "service": "MediaLibrary", "pid": 22913, "program": "ls" });
        assert_eq!(serde_json::to_value(&loose).unwrap(), body);
        assert_eq!(serde_json::from_value::<TccPrompt>(body).unwrap(), loose);
        // A body that says no service is no prompt.
        assert!(serde_json::from_value::<TccPrompt>(json!({ "pid": 1, "program": "ls" })).is_err());
    }

    #[test]
    fn an_unreadable_log_says_what_the_reader_printed() {
        let said = TccUnreadable {
            id: None,
            generation: None,
            said: "log: Must be admin to run 'stream' command".to_owned(),
        };
        let body = json!({ "said": "log: Must be admin to run 'stream' command" });
        assert_eq!(serde_json::to_value(&said).unwrap(), body);
        assert_eq!(serde_json::from_value::<TccUnreadable>(body).unwrap(), said);
    }

    #[test]
    fn an_answer_without_a_tail_is_a_host_that_did_not_say() {
        let answer: SnapshotTail =
            serde_json::from_value(json!({ "ok": true, "unsent": false })).unwrap();
        assert_eq!(answer, SnapshotTail::default());
        let shown: SnapshotTail =
            serde_json::from_value(json!({ "ok": true, "tail": ["a"] })).unwrap();
        assert_eq!(shown.tail, Some(vec!["a".to_owned()]));
    }
}
