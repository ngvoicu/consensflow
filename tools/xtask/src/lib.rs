//! `cargo xtask <command>`: what builds, stages, tests and drives ConsensFlow,
//! from the root of the checkout or from any folder below it. The alias is in
//! `.cargo/config.toml`; `cargo xtask --help` lists the commands.
//!
//! Every command runs in Rust. A module holds the commands it owns as a table,
//! and the tables are joined in `dispatch`. It depends on no crate of the
//! product, only on `cf-base` for the environment (read once, in `main`), on
//! `cf-process` to find a program on the PATH, on the release tools `cf-release`
//! and `cf-publish` (the order of releases, the feeds' manifest and its rule, and
//! the check of an update's signature), and on the
//! crate `cf-portable` that writes and reads the portable exe, so it
//! builds with no staged resources and no GUI toolchain.
//!
//! The modules, by what they do:
//!
//! - what the app's bundle is made of: `sidecar` (`build-cf`, `stage`, `conpty`),
//!   `portable` (the portable Windows exe) and `candidate` (this checkout built
//!   as another app, installed beside the live one), and what it is called:
//!   `identity` (`build-identity`, which refuses a build that would carry the
//!   release's bundle identifier anywhere but GitHub's runner);
//! - the gate, and what runs a part of it or a suite beside it: `check` (the whole
//!   gate), `app` and `clippy_windows` (the lint and the tests where the app or
//!   the platform cannot be built as it ships), `unreachable_pub` (a ceiling on
//!   the harnesses' crate's `pub` items that its crate does not export), `rust_version`
//!   (`rust-version`: the Rust in use is the one `.github/rust-version` names), `suites` (`test daemons`,
//!   `daemon-and-rig`, `integration`, `clis`, `agents`, `load`: the black-box
//!   suites of `crates/cf-e2e`), `departures` and `bench` (thin drivers of cargo);
//! - the app as built, run as a user would: `smoke` (the packaged smoke, and
//!   `smoke-updater`, which is `updater_smoke`);
//! - the mutation tests: `plants`, with their data in `tests/plants`;
//! - how long CI takes: `ci_times` (`ci-times`), which reads the jobs' and steps'
//!   times of CI's runs against the limits `ci.yml` gives them;
//! - the releases: `release` (`release alpha`, `release promote` of a tested
//!   alpha to its plain version, `release verify` of a published one, and
//!   `release offer` of one tagged by hand);
//! - the Windows runner: `windows`, and `stops`, which it shares with `plants`;
//! - `scrub_transcript` and `scrub_muse_session`: the fixtures that are made of a
//!   Claude transcript and of a Muse session log;
//! - `specmint`: the Specmint skills vendored in `skill/specmint`, refreshed from
//!   checkouts of their repositories;
//! - what every command shares: `dispatch` (the command line), `context` (where
//!   it works) and `process` (the one place a program starts).

#![forbid(unsafe_code)]

mod app;
mod bench;
mod candidate;
mod check;
mod ci_times;
mod clippy_windows;
pub mod context;
mod departures;
mod dispatch;
mod identity;
mod live;
mod pi_pin;
mod plants;
mod portable;
pub mod process;
mod release;
mod rust_version;
mod screen;
mod scrub_muse_session;
mod scrub_transcript;
mod sidecar;
mod smoke;
mod specmint;
mod stops;
mod suites;
mod unreachable_pub;
mod updater_smoke;
mod windows;

pub use dispatch::run;
