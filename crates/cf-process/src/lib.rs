//! The one place a ConsensFlow program starts another process: how a
//! program starts here (Windows scripts and npm's shims included) and how a
//! window's program does, where a command is on PATH, running one to its end
//! (`execFile`) or beside this one a line at a time (`spawn`), handing one
//! something and letting it go (`hand_over`), starting one with a command of
//! the caller's own, its streams and its console (`start_owned`), ending one
//! (one it did not keep the handle of by its number and when it began:
//! `Started`), whether one is alive, which process started one and which hold
//! a file, and how much memory this one holds.

#![deny(unsafe_code)]
#![deny(clippy::undocumented_unsafe_blocks)]

mod alive;
mod began;
mod capture;
mod child;
mod cmd_word;
mod descriptors;
mod execute;
mod grants;
mod group;
mod hand_over;
mod holders;
mod job;
mod live;
mod memory;
// The cargo a test starts. Every crate that starts one includes this file by its path (a crate of
// ours may take no dependency for it); here it is held to its cases.
#[cfg(test)]
mod nested_cargo;
#[cfg(test)]
mod nested_cargo_tests;
mod owned;
mod parent;
mod runnable;
mod search;
mod spawning;
mod started;
#[cfg(unix)]
mod table;
mod terminate;
#[cfg(feature = "test-support")]
pub mod test_support;
#[cfg(test)]
mod testing;
mod unshared;

pub use alive::alive;
pub use began::began_after;
pub use capture::{capture, capture_whole, CaptureFailed, Captured, LEFT_RUNNING};
pub use child::{not_spawned, spawn, Child, Ender, Streams, SAID_KEPT};
pub use cmd_word::cmd_word;
pub use descriptors::{close_all_on_exec, hold_only_the_streams};
pub use execute::{execute, Failed, Limits};
pub use grants::{screen_grants, ScreenGrants};
pub use hand_over::{hand_over, Handed};
pub use holders::holders;
pub use job::with_required;
pub use memory::{megabytes, rss};
pub use owned::{start_owned, Owned};
pub use parent::parent;
pub use runnable::{pane_argv, runnable, Run};
pub use search::{find_in, on_path, on_search_path};
pub use started::Started;
pub use terminate::{terminate, Ending};
pub use unshared::{unshared, Unshared};
