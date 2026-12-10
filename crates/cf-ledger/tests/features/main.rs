//! The leads on the board: a coordinator's tasks on the board's cards, its switch, its history
//! and its removal, which hands all of its open work to one inheritor.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod board;
mod coordinator_switch;
mod fixture;
mod lead_switch;
mod removal;
mod removal_guards;
mod removal_leftovers;
mod removed_history;
