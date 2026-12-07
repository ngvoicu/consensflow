//! agy, Google's Antigravity CLI: its windows, the folder that gives each launch its role text
//! and hooks, what `agy models` lists, and where it keeps what it knows.
//!
//! Written in T-1861 from agy 1.5.13's own help, its public documentation and runs in a
//! throwaway home, before any login could run a model: what only a signed-in agy shows (its
//! conversation records, its screens at work and in dialogs, what its hooks are sent) is not
//! read yet, and says so where it is not (`record`, `window`).

mod adapter;
pub(crate) mod declared;
pub(crate) mod install;
pub(crate) mod kept;
pub mod models;
pub mod record;
mod window;

pub use adapter::AgyAdapter;
