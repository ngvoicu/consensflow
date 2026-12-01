//! The release's publisher, `cf-publish`: how ConsensFlow publishes a release and its update
//! feeds, as the design in the brain's `architecture/update-feeds-publication.md` says.
//!
//! **A tag publishes its release; main offers it.** `release publish` (the tag's workflow) makes
//! the versioned release from the files built and nothing else. Moving a feed is a separate
//! operation, always run from main's publisher on the release as GitHub holds it:
//!
//! - the new feeds are two files on a branch (`feeds`), served raw. A feed moves by one
//!   fast-forward of that branch: a single call that either happened or did not, so its address
//!   always serves the old file or the new one ([`offer`], [`init`]);
//! - the old feeds (`update-alpha`, `feed-alpha`, `feed-stable`) are never written by a release.
//!   Each gets one last write, at its bridge, by a one-time command of its own ([`freeze`]);
//! - one invariant, derived from the API's state alone, is what every public address must serve
//!   after every operation ([`state`]); [`prove`] checks it, and is the only final proof.
//!
//! **How a decision reads.** Only through the API ([`api`]), and only by identity: a file of the
//! branch by its blob id, a release's file by its listed SHA-256 (or the SHA-256 of the bytes
//! read by id where the listing gives none), as bytes and never as text, releases from the
//! listing that shows drafts. A read that fails stops the operation before it writes. No public
//! download decides anything: [`read`] is how [`prove`] looks, as an app does.
//!
//! The modules follow that: [`manifest`] (`app/feeds.json`), [`version`], [`rule`] (which feeds a
//! release is offered on, and what must hold first), [`valid`] (a document as the installed app
//! requires it), [`assets`] (the release's files), [`sums`] (SHA256SUMS and signatures), [`gh`]
//! and [`api`] (GitHub), [`state`] and [`prove`], the operations [`publish`], [`init`], [`offer`]
//! and [`freeze`], and [`cli`], the command line. `testing` (behind `test-support`) is GitHub on
//! this machine, for the tests.
//!
//! It starts three programs, `curl` for what it reads, `gh` for GitHub and `tar` for the list of
//! an archive, all of them the runner's ([`process`] is the one place that does). The crate is
//! built with `serde_json`, `sha2` and `minisign-verify` and nothing else, which
//! `tests/closure.rs` holds to a list: the binary runs where the repository's write token is.

#![forbid(unsafe_code)]

pub mod api;
pub mod archive;
pub mod assets;
pub mod cli;
pub mod digest;
pub mod failure;
pub mod floor;
pub mod freeze;
pub mod gh;
pub mod init;
pub mod macho;
pub mod manifest;
pub mod offer;
mod process;
pub mod prove;
pub mod publish;
pub mod read;
mod record;
pub mod retained;
pub mod rule;
pub mod state;
pub mod sums;
pub mod valid;
pub mod version;

// GitHub on this machine, and what the tests build their worlds of: a failure
// in it is the test's.
#[cfg(any(test, feature = "test-support"))]
#[allow(clippy::expect_used, clippy::unwrap_used)]
pub mod testing;

pub use cli::{run, Environment};
