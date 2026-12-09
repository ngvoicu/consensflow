//! A feature on the board (leads step 18): a coordinator's task with an owner and a branch,
//! opened by its owner or handed by the chief, with tasks under it that only its owner adds,
//! one result to its overseer, and the ways it can't be moved.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod accept;
mod add;
mod board;
mod coordinator_switch;
mod decide;
mod done;
mod fixture;
mod land;
mod lead_switch;
mod moves;
mod open;
mod oversight;
mod removal;
mod removal_guards;
mod removal_leftovers;
mod removed_history;
mod review;
