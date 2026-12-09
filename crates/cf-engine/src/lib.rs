//! ConsensFlow's engine: the dispatcher, which steps every window on each pass
//! and answers the human's operations, and the owners of what it orchestrates.
//! Like Node's, it runs on one thread: its work interleaves where it waits,
//! each participant held by one piece of work at a time ([`runtime`]), and a
//! window's pane is opened, killed and ended through the pane host ([`host`]).
//!
//! What it writes into windows is text alone, apart: how a message reads in
//! its recipient's pane ([`delivery_text`]), what a chief the human switched
//! in is first told and can read of the chiefs before it ([`handoff`]), and
//! the instructions each role's window starts with ([`roles`]). Those touch
//! no window, ledger or file the daemon owns: the ledger's rows come in as
//! `cf_proto::ledger`'s views, and what a text is made of that is not in them
//! (a message by its id, a role's card) is handed in.

#![forbid(unsafe_code)]

mod arrival;
mod at_work;
mod background;
mod box_keys;
mod chief_model;
mod chief_switch;
pub mod computer_use;
mod copies;
mod deliveries;
pub mod delivery_text;
mod dialogs;
pub mod dispatcher;
mod facts;
mod git;
pub mod handoff;
pub mod host;
mod image_facts;
mod in_flight;
mod lead_switch;
mod local_network;
mod never_began;
mod ownership;
mod pacing;
mod privacy;
mod record;
mod removal;
mod resume;
mod resume_wait;
mod resumed_at_work;
mod role_change;
mod role_news;
pub mod roles;
pub mod runtime;
mod scheduler;
pub mod seams;
mod shown;
mod specs;
mod stalls;
mod startup;
pub mod steps;
mod stops;
mod taken_back;
mod transcripts;
mod trust;
mod turn_end;
mod turn_retry;
mod unstarted;
mod untaken;
mod waiting_questions;
mod wake_ups;
mod windows;

pub use chief_switch::SwitchTo;
pub use copies::LandAnswer;
pub use deliveries::{HeldBack, CHANGED_AS_HANDED_OVER};
pub use dispatcher::{require_chief_model, require_open, Dispatcher, SwitchWhen};
pub use shown::{busy_reason, quotable, WORDS_WITHHELD};
pub use stops::Unstopped;
pub use turn_end::{Finished, Hold};
pub use windows::{Activity, ActivityState};

// The kit other crates' tests run the engine with: a failure in it is the
// test's.
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::expect_used, clippy::unwrap_used)]
pub mod testing;
