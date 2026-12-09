//! The copy's rows and the feature's (leads step 16: D1a's C04a with `into_copy_id`, the
//! feature, its landings and its checks), one migration and what the ledger does with it.
//! Nothing a person or a window can do makes a row of them yet: the tests write the switch,
//! a feature and what a task is under through the ledger's own connection.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod delete;
mod fixture;
mod migration;
mod needs;
mod of;
mod ops;
mod remove;
mod rows;
mod sessions;
mod views;
