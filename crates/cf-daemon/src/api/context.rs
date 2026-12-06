//! What a handler of the agents' API is given. **Frozen**: one type, the
//! options Node's API was started with and the daemon's log and trace beside
//! them, and the engine's one answer (`finish`), a move of a task that Node's
//! API had no twin of, which only the engine can make: it reads the window.
//!
//! Everything in it is shared, and the daemon runs on one thread: a handler
//! borrows the ledger for one call at a time and never across a wait, copying
//! out what it still needs of what it read (`await_holding_refcell_ref` is
//! denied). A view read before a body is awaited is the view the handler goes
//! on with, as Node's was.

use std::cell::RefCell;
use std::rc::Rc;

use cf_base::refusal::Refusal;
use cf_engine::{Finished, LandAnswer};
use cf_harness::contract::Work;
use cf_ledger::{FeatureChange, Ledger, NewFeature};
use cf_proto::cf_word::CfWord;
use cf_proto::ledger::{FeatureLook, ParticipantView, ProjectView, TaskView};
use tokio::sync::watch;

use super::credentials::Credentials;
use crate::files::{Log, Trace};

/// Whether the daemon is stopping: a door still waiting for an answer is
/// answered at once, and no new wait begins.
#[derive(Clone)]
pub struct Closing {
    state: Rc<watch::Sender<bool>>,
}

impl Closing {
    /// A daemon that is not stopping.
    pub fn new() -> Self {
        Self {
            state: Rc::new(watch::Sender::new(false)),
        }
    }

    /// The daemon is stopping, which wakes whoever waits on it.
    pub fn set(&self) {
        self.state.send_replace(true);
    }

    /// Whether the daemon is stopping now.
    pub fn is_set(&self) -> bool {
        *self.state.borrow()
    }

    /// Ends once the daemon is stopping: at once if it is.
    pub async fn wait(&self) {
        let mut state = self.state.subscribe();
        // The sender is held by this: it is never dropped while it waits.
        let _ = state.wait_for(|stopping| *stopping).await;
    }
}

impl Default for Closing {
    fn default() -> Self {
        Self::new()
    }
}

/// What the API asks of the engine for the one move of a task that is its own to make:
/// `finish(project, number, by)`, which `by` (the chief's handle) asks so that what the
/// worker of a working task said last is its result, ending nothing. The engine reads the
/// window and answers with the task done and the jobs and agents its harness still
/// counted ([`Finished`]), or with why it is refused.
pub type Finishing = dyn Fn(i64, i64, String) -> Work<'static, Result<Finished, Refusal>>;

/// Where the project's specs are kept for its chief now (`specs_folder(project, chief)`), none
/// where the project has them off or before the engine exists: the board's guide tells a
/// chief with its own hands what the ordinary chief is told of specs and the board.
pub type Specing = dyn Fn(&ProjectView, &ParticipantView) -> Option<String>;

/// The ordinary chief's complete specs section, or why it could not be made.
pub type OrdinarySpecs = dyn Fn(&ProjectView, &ParticipantView) -> Result<Option<String>, Refusal>;

/// What the API asks of the engine of a participant's window: the task it holds in the
/// background, and the jobs and agents its turn left running (`held(participant)`), while
/// it holds one; none for any other, and before the engine exists.
pub type Holding = dyn Fn(i64) -> Option<(i64, usize, usize)>;

/// What the API asks of the engine before a question of fact goes to a member's window
/// (`fact_window(participant, number)`): the generation of the participant's window open on
/// T-`number` now; none where it has none, or one closing, or one on other work, and before the
/// engine exists.
pub type FactWindow = dyn Fn(i64, i64) -> Option<i64>;

/// Why a feature of project `project` can have no copy (`copies_because(project)`), none
/// where it can: what git says of the project's folder, which only the engine asks.
pub type CopiesBecause = dyn Fn(i64) -> Work<'static, Result<Option<String>, Refusal>>;

/// `cf feature open`, which only the engine can make: the ledger's rows and the feature's
/// copy (`opening(project, feature)`). It answers with the feature, or with why none was
/// opened, or with the one it opened and then failed.
pub type Opening = dyn Fn(i64, NewFeature) -> Work<'static, Result<TaskView, Refusal>>;

/// What git counts of a feature's change (`counting(project, number)`), for its one result:
/// none where it has no copy or git cannot say.
pub type Counting = dyn Fn(i64, i64) -> Work<'static, Result<Option<FeatureChange>, Refusal>>;

/// `cf task accept` of a task with work in a copy (`accepting(project, number, by, checked)`),
/// which only the engine can do: the work brought into its target, then the accept. It answers
/// with the task accepted, or with why nothing was. Begun apart from the request, so that a
/// `cf` that gives up stops no merge half way.
pub type Accepting =
    dyn Fn(i64, i64, String, Option<String>) -> Work<'static, Result<TaskView, Refusal>>;

/// A feature's look or landing, which only the engine can make (`landing(project, number,
/// by, step)`): the look it kept, the landing it made or held at the gate, or why not. Begun
/// apart from the request, so that a `cf` that gives up stops no fast-forward half way.
pub type Landing = dyn Fn(i64, i64, String, Step) -> Work<'static, Result<Stepped, Refusal>>;

/// A feature check, resolved by the engine before it is written.
pub type Checking = dyn Fn(
    i64,
    i64,
    Option<String>,
    cf_ledger::NewCheck,
) -> Work<'static, Result<TaskView, Refusal>>;

/// What a feature's owner asks: a look, or a landing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Look,
    Land,
}

/// What a look or a landing came to.
#[derive(Debug)]
pub enum Stepped {
    Looked(Box<FeatureLook>),
    Land(LandAnswer),
}

/// What every handler of the agents' API is given.
pub struct Context {
    /// The board's record: `borrow()` to read, `borrow_mut()` to write, for
    /// the one call.
    pub ledger: Rc<RefCell<Ledger>>,
    /// The tokens of the windows that are open, which a caller is told apart
    /// by ([`Credentials::resolve`]).
    pub credentials: Rc<Credentials>,
    /// A committed API write tells the page and wakes the dispatcher. The
    /// notification is throttled with the engine's; a pass is only scheduled.
    pub kick: Rc<dyn Fn()>,
    /// A committed write that needs no pass still tells the page.
    pub changed: Rc<dyn Fn()>,
    /// What the engine makes of a task the chief asks to finish ([`Finishing`]).
    pub finish: Rc<Finishing>,
    /// Why a project's features can have no copy ([`CopiesBecause`]).
    pub copies_because: Rc<CopiesBecause>,
    /// A feature opened with its copy made ([`Opening`]).
    pub opening: Rc<Opening>,
    /// A feature's change as git counts it ([`Counting`]).
    pub counting: Rc<Counting>,
    /// An accept that brings a copy's work in first ([`Accepting`]).
    pub accepting: Rc<Accepting>,
    /// A feature's look and landing ([`Landing`]).
    pub landing: Rc<Landing>,
    pub checking: Rc<Checking>,
    /// What the engine holds a window's task in the background for ([`Holding`]).
    pub held: Rc<Holding>,
    /// The window a question of fact may go to ([`FactWindow`]).
    pub fact_window: Rc<FactWindow>,
    pub closing: Closing,
    pub log: Rc<Log>,
    pub trace: Rc<Trace>,
    /// How a command starts in the window of a participant, as its pane was told
    /// (`seams::cf_word_of`): the words of a role are counted in parts as that window's
    /// `cf` prints them (T-1513).
    pub cf: Rc<dyn Fn(&ParticipantView) -> CfWord>,
    /// Where the specs of a project are kept for its chief now ([`Specing`]).
    pub specs_folder: Rc<Specing>,
    /// What the ordinary chief is told of its specs now, including the skill path.
    pub ordinary_specs: Rc<OrdinarySpecs>,
    /// Whether each request a window's token answered is written to the trace for the
    /// tooling ([`super::calls`]): only a test's daemon, started with
    /// [`super::calls::TOOLING_API_CALLS`], has it.
    pub tooling_calls: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn closing_wakes_what_waits_on_it_at_once_and_stays_set() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let closing = Closing::new();
                assert!(!closing.is_set());
                let waiting = closing.clone();
                let woken = tokio::task::spawn_local(async move { waiting.wait().await });
                tokio::time::sleep(Duration::from_secs(1)).await;
                assert!(!woken.is_finished(), "it waits while nothing stops");
                closing.set();
                woken.await.unwrap();
                assert!(closing.is_set());
                // Asked after it was set, it does not wait.
                closing.wait().await;
                closing.set();
            })
            .await;
    }
}
