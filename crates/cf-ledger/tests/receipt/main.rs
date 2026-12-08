//! The receipt and stop redesign in the ledger: what a pause keeps, what
//! rides in the paste of the words that resume it, what makes a message
//! received and what that does to its task, the doors and their claims, the
//! stops a window owes, the result a decision withdraws before it is pasted
//! (`queue.rs`), what each kind of word does at the human's gate
//! (`messages/gate.rs`), the notes of a task's wait that go when it moves on
//! (`messages/pauses.rs`, `messages/holds.rs`), the pauses a project's
//! suspension makes and its Resume ends (`suspended.rs`), the proof that a window's
//! program is gone, kept on its conversation (`program_gone.rs`), and what a ledger Node wrote
//! means to this one (the
//! rules are the docs of `messages/carrying.rs`, `messages/receipt.rs` and
//! `tasks/pausing.rs`). Each test is a sequence of what the callers do, on a
//! ticking clock, and asserts what the ledger then says.

// The tests' own scaffolding: a failure in it is the test's.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod accept_failed;
mod answered_again;
mod approval;
mod behind_work;
mod carrying;
mod cause_first;
mod closed_wait;
mod continuations;
mod decided;
mod doors;
mod edited_brief;
mod failed_batch_tells;
mod failed_briefs;
mod finished_questions;
mod fixture;
mod gate;
mod handed;
mod handover;
mod handover_work;
mod hold_table;
mod lead_deciders;
mod lead_edges;
mod lead_notices;
mod lead_questions;
mod legacy;
mod moved_answer_contract;
mod no_chief;
mod no_lead;
mod no_lead_views;
mod open_questions;
mod open_tells;
mod outage_notes;
mod own_words;
mod pause_notes;
mod program_gone;
mod questions;
mod queued_tells;
mod read_in_the_inbox;
mod review_round_two;
mod self_steps;
mod sessions;
mod shown_notes;
mod suspended;
mod taken_back;
mod task_plan;
mod told;
mod told_edges;
mod told_kept;
mod transfers;
mod waiting_after_failure;
mod waiting_notes;
