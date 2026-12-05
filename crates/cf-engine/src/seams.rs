//! What the engine is made with (the options of Node's dispatcher): the ledger,
//! the pane host, an adapter for each harness, the records, the clock and the
//! launch ids, who a window's token is for, the environment a pane starts with,
//! what the app's settings say of specs, the role texts, the trace, the log and the launch files.
//! The daemon gives the real ones (3.6); the kit gives fakes that write down
//! what they were asked.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use cf_base::env::Env;
use cf_base::refusal::Refusal;
use cf_harness::contract::{Adapter, LaunchId, Pane, Records, Work};
use cf_harness::seams::Time;
use cf_ledger::{Ledger, LedgerError, ParticipantView, ProjectView};
use cf_proto::cf_word::CfWord;
use cf_proto::panes::{Background, Servers};
use cf_proto::specs::AppSpecs;
use cf_proto::trace::TraceLine;

use crate::host::EngineHost;
use crate::roles::ProjectSpecs;
use crate::runtime::Spawn;

/// Why one of the engine's operations did not happen: a refusal in the
/// engine's own words, or the ledger's, kept whole.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("{0}")]
    Refused(Refusal),
    #[error("{0}")]
    Ledger(#[from] LedgerError),
}

impl From<Refusal> for EngineError {
    fn from(refusal: Refusal) -> Self {
        EngineError::Refused(refusal)
    }
}

impl EngineError {
    /// A refusal of the engine's, said as `message` (JavaScript threw an
    /// `Error` with it).
    pub(crate) fn said(code: &'static str, message: impl Into<String>) -> Self {
        EngineError::Refused(Refusal::new(code, message))
    }

    /// As the API answers it: the refusal, or the ledger's file failing.
    pub fn refusal(&self) -> Refusal {
        match self {
            EngineError::Refused(refusal) | EngineError::Ledger(LedgerError::Refused(refusal)) => {
                refusal.clone()
            }
            EngineError::Ledger(other) => {
                Refusal::with_status("ledger-failed", other.to_string(), 500)
            }
        }
    }
}

/// What was already in the session when this window opened. A question can
/// distinguish a task this window held from an earlier window's history.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QuestionWindowStart {
    pub last_brief: Option<i64>,
    pub task_in_hand: Option<i64>,
    /// A task brief supplied in the new process's own launch arguments.
    pub launch_brief: Option<i64>,
}

impl QuestionWindowStart {
    /// Captures the session's task and last started brief before a window runs.
    pub fn from_ledger(ledger: &Ledger, participant: i64) -> Result<Self, LedgerError> {
        let holding = ledger.question_holding(participant)?;
        let task_in_hand = match holding {
            Some(h)
                if ledger.question_holding_matches(
                    participant,
                    Some(h.task_id),
                    Some(h.first_brief),
                )? =>
            {
                Some(h.task_id)
            }
            _ => None,
        };
        Ok(Self {
            last_brief: holding.map(|h| h.last_brief),
            task_in_hand,
            launch_brief: None,
        })
    }
}

/// A window's token, for the `cf` in it to act as its participant.
pub trait Credentials {
    /// A token for `participant`'s window in `project` (`credentials.issue`), or
    /// why the system would not make one: no window opens without a token.
    fn issue(&self, project: i64, participant: i64) -> Result<String, String>;
    /// Issues the same token with the ledger's view at this window's launch.
    fn issue_for_window(
        &self,
        project: i64,
        participant: i64,
        _start: QuestionWindowStart,
    ) -> Result<String, String> {
        self.issue(project, participant)
    }
    /// A window's token acts no longer (`credentials.revoke`).
    fn revoke(&self, token: &str);
}

/// The daemon's trace: a line for each change at a window and each project
/// deleted, and a deleted project's lines forgotten. A line is told where it
/// is said, inside a ledger write too, and never waits.
pub trait Trace {
    fn line(&self, line: TraceLine);
    /// Drops the project's lines, after every line told before it, then writes
    /// `notice`, the line that says the project was deleted, in the same job: a
    /// daemon that stops after this was called has the notice in the trace. The work
    /// ends with `Ok` only once the lines are gone from every file and that is on
    /// the disk, or says why some stayed.
    fn forget(&self, project: i64, notice: TraceLine) -> Work<'_, Result<(), String>>;
}

/// What the engine writes to the daemon's log: what failed apart from
/// anything that waits for it (`log.error`, a launch or a delivery that nobody
/// awaits), and what a window that did not come up showed (`log.warn`).
pub trait Log {
    fn error(&self, message: &str, cause: &str);
    /// What went its way and left no other trace, said in one line.
    fn info(&self, message: &str);
    /// Something that went wrong and was gone past, said in one line.
    fn warn(&self, message: &str);
}

/// The files a launch wrote, forgotten once no window will read them
/// (`launchFiles.forget`).
pub trait LaunchFiles {
    fn forget(&self, launch: &LaunchId);
}

/// What the app says (`app_settings`), read at each launch that asks it.
pub trait AppSettings {
    /// What the human says of specs for every project (the app's setting a project may
    /// say otherwise of): whether they are on, and the folder and the variant a project
    /// uses when it names none. Asked at the launch of a chief whose project does not say
    /// specs are off. Off, and naming neither, where the app's settings say nothing or
    /// cannot be read.
    fn app_specs(&self) -> AppSpecs {
        AppSpecs::default()
    }
}

/// The text each role's window starts with (`roles`), or why it has none,
/// which fails its launch. A chief whose project has specs on is given them
/// ([`ProjectSpecs`]), and with them the section its text has of them; every
/// other window is given none. A chief's text has the lines of the roles `held`, which are
/// those of its staff table, but for a text that says the roles a running chief holds now
/// beside the table its window launched with (`role_news`); a member's has no lines of
/// roles, whatever is given.
pub trait Roles {
    fn instructions(
        &self,
        participant: &ParticipantView,
        project: &ProjectView,
        held: &[&str],
        specs: Option<&ProjectSpecs<'_>>,
    ) -> Result<String, String>;

    /// How a command starts in the window of `participant`: the bundle's own `cf` by its
    /// whole path, as the window's shell takes it (`CfWord`). The role text starts every
    /// command with it, and so does each text ConsensFlow writes for the window to read
    /// ([`CfWord::in_text`]): another `cf` can come first on a shell's PATH.
    fn cf(&self, participant: &ParticipantView) -> CfWord;
}

/// The environment a window's pane starts with before its harness's own
/// (`paneEnv`), in order.
pub trait PaneEnv {
    fn env(&self, participant: &ParticipantView, project: &ProjectView) -> Vec<(String, String)>;
}

/// What ConsensFlow's own macOS permissions are: whether it may control the
/// computer (Accessibility) and see the screen (Screen & System Audio
/// Recording), which a program in its panes is given as its own (a pane's
/// Claude Code is attributed to ConsensFlow, as a terminal's is to the terminal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenPermissions {
    pub accessibility: bool,
    pub screen_recording: bool,
}

impl ScreenPermissions {
    /// Whether both are given.
    pub fn all(self) -> bool {
        self.accessibility && self.screen_recording
    }
}

/// What the machine says of a harness's computer use for the project's
/// windows: ConsensFlow's permissions, whether Claude Code's computer use is on
/// for a folder, and whether Codex's is set up (each read from the harness's own
/// configuration, never written).
pub trait ComputerUse {
    /// ConsensFlow's permissions; none on a system where no harness's computer
    /// use runs (Claude Code has none outside macOS). Asked of the system, which can
    /// wait for good: a call that never holds the engine's thread, and that says
    /// [`Waited`] where the system gave no answer in its limit (T-2203).
    fn permissions(&self) -> Work<'_, Result<Option<ScreenPermissions>, Waited>>;
    /// Whether Claude Code's computer use is on for a window opened in
    /// `directory`, and the folder it is kept under.
    fn claude<'a>(
        &'a self,
        directory: &'a str,
    ) -> Work<'a, Result<cf_harness::claude::computer_use::ComputerUse, Waited>>;
    /// Whether Codex's computer use is set up on the machine (the ChatGPT app's
    /// plugin, for every folder; its grants are its own app's).
    fn codex(&self) -> Work<'_, Result<cf_harness::codex::computer_use::ComputerUse, Waited>>;
}

/// A call of the system that gave no answer in the time it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waited(pub std::time::Duration);

/// The adapter for a harness's windows, by the word the ledger names the
/// harness with: none for one this build opens no windows of.
pub trait Adapters {
    fn adapter(&self, harness: &str) -> Option<Rc<dyn Adapter>>;
}

/// The launch ids, each new (`randomUUID`).
pub trait LaunchIds {
    /// A new id, or why the system would not give one: no launch is made without.
    fn draw(&self) -> Result<LaunchId, String>;
}

/// How long the engine waits on a window, and how often a delivery is tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// For a delivered message's header to show in the window's record.
    pub arrival_ms: i64,
    /// For a launch's first message to show. Every adapter is told it
    /// (`Launch::first_message_ms`): what its window waits for before that
    /// message can show ends by it.
    pub launch_ms: i64,
    /// For the pane host to answer a window's open (`pane.open`'s deadline on the
    /// daemon's bridge): an open it has not answered by then may still start its
    /// program, and the window is ended (`windows`).
    pub open_ms: i64,
    /// Attempts at a delivery before it fails.
    pub max_attempts: u32,
    /// How long a window's looks must read it at rest on the same last item of its
    /// record, with no key of the human's, before a message is typed into it
    /// (`pacing`). None at all (0) is no pacing: a message goes at the first look
    /// that reads the window at rest, as before 3.0.7.
    pub settle_ms: i64,
    /// The kit's paced mode alone (`CF_KIT_PACED`, `npm run test:kit-paced`): the settle
    /// counts as passed at the first look at rest, so a case that never moves the clock
    /// still meets every other rule of the gate (the human's keys, the fallback, the fresh
    /// look and its box). False in every daemon.
    pub settle_from_first_look: bool,
    /// The unit of the tries of a failed turn, in milliseconds (`turn_retry`): its first try
    /// is due after one unit, its second after four. None at all (0) is no retry: a failed
    /// turn fails its task at once, as before D3's N35.
    pub turn_retry_ms: i64,
}

impl Default for Limits {
    /// The daemon's (`arrivalTimeoutMs`, `launchTimeoutMs`, `maxAttempts`).
    fn default() -> Self {
        Self {
            arrival_ms: 60_000,
            launch_ms: 180_000,
            open_ms: 60_000,
            max_attempts: 3,
            settle_ms: 3_000,
            settle_from_first_look: false,
            turn_retry_ms: 30_000,
        }
    }
}

/// The variable that sets how long a window may take to show its first
/// message, in milliseconds. A test that waits for a window that never does
/// would otherwise wait three minutes; nothing in a person's environment sets it.
pub const LAUNCH_MS_VARIABLE: &str = "CONSENSFLOW_LAUNCH_TIMEOUT_MS";

/// The variable that sets how long a delivered message's header may take to show
/// in its window's record, in milliseconds. A test of the daemon's reading of a
/// record that comes late has to outlast it, so with the minute the daemon gives
/// it, each such case takes minutes; nothing in a person's environment sets it.
pub const ARRIVAL_MS_VARIABLE: &str = "CONSENSFLOW_ARRIVAL_TIMEOUT_MS";

/// The variable that sets how long a window must read at rest before a message is
/// typed into it, in milliseconds (`Limits::settle_ms`); 0 turns the pacing off. A
/// test that runs many deliveries back to back would otherwise wait the settle at
/// each; nothing in a person's environment sets it.
pub const SETTLE_MS_VARIABLE: &str = "CONSENSFLOW_SETTLE_MS";

/// The variable that sets the unit of the tries of a refused or failed turn, in milliseconds
/// (`Limits::turn_retry_ms`); 0 turns the tries off. A rig that fails a turn would otherwise
/// wait two and a half minutes for it to fail its task; nothing in a person's environment
/// sets it.
pub const TURN_RETRY_MS_VARIABLE: &str = "CONSENSFLOW_TURN_RETRY_MS";

/// The variable that sets how long the pane host has to answer a window's open, in
/// milliseconds. A test of an open the host answers late would otherwise hold it a
/// minute in each case; nothing in a person's environment sets it.
pub const OPEN_MS_VARIABLE: &str = "CONSENSFLOW_OPEN_DEADLINE_MS";

impl Limits {
    /// The daemon's limits, with the launch's wait and the arrival's what `env`
    /// says they are ([`LAUNCH_MS_VARIABLE`], [`ARRIVAL_MS_VARIABLE`]) where it
    /// names a number of milliseconds above zero; any other value is no value.
    pub fn of(env: &Env) -> Self {
        let named = |variable: &str| {
            env.text(variable)
                .and_then(|text| text.parse::<i64>().ok())
                .filter(|ms| *ms > 0)
        };
        let default = Self::default();
        Self {
            arrival_ms: named(ARRIVAL_MS_VARIABLE).unwrap_or(default.arrival_ms),
            launch_ms: named(LAUNCH_MS_VARIABLE).unwrap_or(default.launch_ms),
            open_ms: named(OPEN_MS_VARIABLE).unwrap_or(default.open_ms),
            // No settle is one a rig may ask for, so 0 is a value here.
            settle_ms: env
                .text(SETTLE_MS_VARIABLE)
                .and_then(|text| text.parse::<i64>().ok())
                .filter(|ms| *ms >= 0)
                .unwrap_or(default.settle_ms),
            turn_retry_ms: env
                .text(TURN_RETRY_MS_VARIABLE)
                .and_then(|text| text.parse::<i64>().ok())
                .filter(|ms| *ms >= 0)
                .unwrap_or(default.turn_retry_ms),
            ..default
        }
    }

    /// What the environment cut, in the words the daemon's log says it in at its
    /// start, so that a variable left in a shell is seen there; none where it cut
    /// nothing, the daemon of a person's.
    pub fn cut_by_the_environment(&self) -> Option<String> {
        let default = Self::default();
        let cuts: Vec<String> = [
            (
                "arrival wait",
                self.arrival_ms,
                default.arrival_ms,
                ARRIVAL_MS_VARIABLE,
            ),
            (
                "launch wait",
                self.launch_ms,
                default.launch_ms,
                LAUNCH_MS_VARIABLE,
            ),
            ("open wait", self.open_ms, default.open_ms, OPEN_MS_VARIABLE),
            (
                "settle",
                self.settle_ms,
                default.settle_ms,
                SETTLE_MS_VARIABLE,
            ),
            (
                "turn retry unit",
                self.turn_retry_ms,
                default.turn_retry_ms,
                TURN_RETRY_MS_VARIABLE,
            ),
        ]
        .into_iter()
        .filter(|(_, now, was, _)| now != was)
        .map(|(what, now, was, variable)| format!("{what} {now} ms, not {was} ({variable})"))
        .collect();
        (!cuts.is_empty()).then(|| format!("limits set by the environment: {}", cuts.join(", ")))
    }
}

/// What a worker's window started that outlives its turn, which only the pane
/// host can see: it keeps each pane's processes, and the daemon tells it where
/// a turn begins, so that what a window's close and its program's exit say it left
/// running is the turns' work and not the harness's. Nothing is asked to end: a
/// turn's end ends nothing (`turn_end`), and a close ends the window's tree. It
/// says nothing it cannot know: a host that does not answer has no background work
/// to tell of.
pub trait BackgroundWork {
    /// A turn is about to begin in `pane`: whatever its tree runs now came
    /// before it, and is no turn's work. `servers` says how the window's harness
    /// keeps its own processes (`Adapter::servers`) and `harness` which harness it
    /// is: what the host can tell is its own, and what that starts, is no turn's
    /// work either, however late it began.
    fn mark<'a>(&'a self, pane: &'a Pane, servers: Servers, harness: &'a str) -> Work<'a, ()>;

    /// How many commands of its harness `pane`'s tree runs now, less what ran at the rest
    /// `since` and what began before `after` (`pane.commands`), where the host can tell
    /// them ([`CommandsSeen`]).
    fn commands<'a>(
        &'a self,
        pane: &'a Pane,
        since: Option<u64>,
        after: Option<i64>,
    ) -> Work<'a, CommandsSeen>;

    /// `pane` is at rest: the host keeps what its tree runs now, under the number answered,
    /// for a look at its commands to leave out (`pane.rest`). None where it keeps none.
    /// The rests `keep` names, which monitors that run are left, are kept however many
    /// come after them.
    fn rest<'a>(&'a self, pane: &'a Pane, keep: &'a [u64]) -> Work<'a, Option<u64>>;

    /// What `pane`'s tree runs now that its turn left running, and what may be the window's
    /// outside its tree (`pane.background`), for a pause to name: none where the host gave
    /// no answer.
    fn left_running<'a>(&'a self, pane: &'a Pane) -> Work<'a, Option<Background>>;
}

/// What a look at the commands of a window's harness found (`pane.commands`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandsSeen {
    /// So many run in the window.
    Running(usize),
    /// The host answered that it cannot tell them: a harness that keeps its servers
    /// otherwise, or a platform whose tree the host does not read (a Windows job tells them
    /// by their chain since T-906).
    Untold,
    /// The host answered that a process of the window cannot be read (another user's):
    /// a later look may read them all.
    Unreadable,
    /// The host answered that the window's processes kept changing while it read them:
    /// a later look may read them whole.
    Unsettled,
    /// The host did not answer, or answered what is no answer.
    Unanswered,
}

/// What git answered: the code it ended with, and what it wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitSaid {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// What making a copy asks of the machine (`copies`): where copies are kept, git, and a
/// thread for what waits on the disk.
pub trait CopyHost {
    /// The folder every project's copies are kept under (`copies` in ConsensFlow's home);
    /// none where nothing names a home.
    fn root(&self) -> Option<PathBuf>;

    /// Runs git with `args` in `folder`, waited `limit` at most, with none of the variables
    /// that would aim it elsewhere and none that would have it write on a read. `Err` where
    /// it did not run or did not end in its time, with why, for the log.
    fn git<'a>(
        &'a self,
        folder: &'a Path,
        args: &'a [&'a str],
        limit: Duration,
    ) -> Work<'a, Result<GitSaid, String>>;

    /// Runs git with this operation's reflog action, without changing the daemon's environment.
    fn git_with_reflog<'a>(
        &'a self,
        folder: &'a Path,
        args: &'a [&'a str],
        action: &'a str,
        limit: Duration,
    ) -> Work<'a, Result<GitSaid, String>>;

    /// `job`, which waits on the disk, done off the engine's thread.
    fn off_thread(&self, job: Box<dyn FnOnce() + Send>) -> Work<'static, Result<(), String>>;
}

/// Everything the engine is made with: each seam shared, so a second
/// engine can be made with the same ones (a restart's).
#[derive(Clone)]
pub struct Seams {
    /// Shared with whoever else reads and writes the board (the API, the
    /// page): borrowed for one call at a time, never across a wait.
    pub ledger: Rc<RefCell<Ledger>>,
    pub host: Rc<dyn EngineHost>,
    pub background: Rc<dyn BackgroundWork>,
    pub adapters: Rc<dyn Adapters>,
    pub records: Rc<dyn Records>,
    pub time: Rc<dyn Time>,
    pub launch_ids: Rc<dyn LaunchIds>,
    pub credentials: Rc<dyn Credentials>,
    pub pane_env: Rc<dyn PaneEnv>,
    pub app_settings: Rc<dyn AppSettings>,
    pub roles: Rc<dyn Roles>,
    pub trace: Rc<dyn Trace>,
    pub log: Rc<dyn Log>,
    pub launch_files: Rc<dyn LaunchFiles>,
    pub spawn: Rc<dyn Spawn>,
    pub computer_use: Rc<dyn ComputerUse>,
    pub copies: Rc<dyn CopyHost>,
    pub limits: Limits,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settle_is_three_seconds_unless_the_environment_names_a_number_of_milliseconds_zero_among_them(
    ) {
        // The variable's name is written out, so that a rename shows here.
        let settle =
            |value: &str| Limits::of(&Env::from_vars([("CONSENSFLOW_SETTLE_MS", value)])).settle_ms;
        assert_eq!(SETTLE_MS_VARIABLE, "CONSENSFLOW_SETTLE_MS");
        assert_eq!(Limits::default().settle_ms, 3_000);
        assert_eq!(settle("1500"), 1_500);
        // No settle at all is a settle a rig may ask for: the pacing is off.
        assert_eq!(settle("0"), 0);
        for refused in ["", "-5", "soon", "1.5", "2s"] {
            assert_eq!(settle(refused), 3_000, "{refused:?}");
        }
        let named = Limits::of(&Env::from_vars([(SETTLE_MS_VARIABLE, "0")]));
        assert_eq!(
            named,
            Limits {
                settle_ms: 0,
                ..Limits::default()
            },
            "the rest is as it was"
        );
        assert_eq!(
            named.cut_by_the_environment().as_deref(),
            Some("limits set by the environment: settle 0 ms, not 3000 (CONSENSFLOW_SETTLE_MS)")
        );
    }

    #[test]
    fn the_open_wait_is_a_minute_unless_the_environment_names_a_number_of_milliseconds() {
        // The variable's name is written out, so that a rename shows here.
        let wait = |value: &str| {
            Limits::of(&Env::from_vars([("CONSENSFLOW_OPEN_DEADLINE_MS", value)])).open_ms
        };
        assert_eq!(OPEN_MS_VARIABLE, "CONSENSFLOW_OPEN_DEADLINE_MS");
        assert_eq!(wait("3000"), 3_000);
        for refused in ["", "0", "-5", "soon", "1.5", "2s"] {
            assert_eq!(wait(refused), 60_000, "{refused:?}");
        }
        let named = Limits::of(&Env::from_vars([(OPEN_MS_VARIABLE, "3000")]));
        assert_eq!(
            named,
            Limits {
                open_ms: 3_000,
                ..Limits::default()
            },
            "the rest is as it was"
        );
        assert_eq!(
            named.cut_by_the_environment().as_deref(),
            Some("limits set by the environment: open wait 3000 ms, not 60000 (CONSENSFLOW_OPEN_DEADLINE_MS)")
        );
    }

    #[test]
    fn the_launch_wait_is_three_minutes_unless_the_environment_names_a_number_of_milliseconds() {
        let wait =
            |value: &str| Limits::of(&Env::from_vars([(LAUNCH_MS_VARIABLE, value)])).launch_ms;
        assert_eq!(Limits::of(&Env::default()), Limits::default());
        assert_eq!(wait("1500"), 1_500);
        for refused in ["", "0", "-5", "soon", "1.5", "2s"] {
            assert_eq!(wait(refused), 180_000, "{refused:?}");
        }
        let named = Limits::of(&Env::from_vars([(LAUNCH_MS_VARIABLE, "1500")]));
        assert_eq!(
            (named.arrival_ms, named.max_attempts),
            (60_000, 3),
            "the rest is as it was"
        );
    }

    #[test]
    fn the_arrival_wait_is_a_minute_unless_the_environment_names_a_number_of_milliseconds() {
        // The variable's name is written out, so that a rename shows here.
        let wait = |value: &str| {
            Limits::of(&Env::from_vars([("CONSENSFLOW_ARRIVAL_TIMEOUT_MS", value)])).arrival_ms
        };
        assert_eq!(ARRIVAL_MS_VARIABLE, "CONSENSFLOW_ARRIVAL_TIMEOUT_MS");
        assert_eq!(wait("15000"), 15_000);
        for refused in ["", "0", "-5", "soon", "1.5", "2s"] {
            assert_eq!(wait(refused), 60_000, "{refused:?}");
        }
        let named = Limits::of(&Env::from_vars([
            (ARRIVAL_MS_VARIABLE, "15000"),
            (LAUNCH_MS_VARIABLE, "1500"),
        ]));
        assert_eq!(
            named,
            Limits {
                arrival_ms: 15_000,
                launch_ms: 1_500,
                open_ms: 60_000,
                max_attempts: 3,
                settle_ms: 3_000,
                settle_from_first_look: false,
                turn_retry_ms: 30_000,
            },
            "each variable sets its own wait and nothing else"
        );
    }

    #[test]
    fn a_limit_the_environment_cut_is_told_for_the_log_and_one_it_left_is_not() {
        let told = |vars: &[(&str, &str)]| {
            Limits::of(&Env::from_vars(vars.iter().copied())).cut_by_the_environment()
        };
        assert_eq!(told(&[]), None);
        // A value that is no number cuts nothing, and says nothing.
        assert_eq!(told(&[(ARRIVAL_MS_VARIABLE, "soon")]), None);
        assert_eq!(
            told(&[(ARRIVAL_MS_VARIABLE, "15000")]).as_deref(),
            Some("limits set by the environment: arrival wait 15000 ms, not 60000 (CONSENSFLOW_ARRIVAL_TIMEOUT_MS)")
        );
        assert_eq!(
            told(&[(LAUNCH_MS_VARIABLE, "8000")]).as_deref(),
            Some("limits set by the environment: launch wait 8000 ms, not 180000 (CONSENSFLOW_LAUNCH_TIMEOUT_MS)")
        );
        assert_eq!(
            told(&[(ARRIVAL_MS_VARIABLE, "15000"), (LAUNCH_MS_VARIABLE, "8000")]).as_deref(),
            Some("limits set by the environment: arrival wait 15000 ms, not 60000 (CONSENSFLOW_ARRIVAL_TIMEOUT_MS), launch wait 8000 ms, not 180000 (CONSENSFLOW_LAUNCH_TIMEOUT_MS)")
        );
    }
}
