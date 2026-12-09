//! The dispatcher's tests (Node's dispatcher suite), ported under their
//! sentences, each held to the Node trace of the same test ([`traces`]). What
//! Node's dispatcher does not do has tests of its own, held to no trace: the
//! notes of a pause (`pause_notes`), and the receipt and stop redesign
//! (`carriers`, `launch_stops`, `receipts`, `stops` and `taken_back`), and what
//! a window that did not come up showed (`unstarted`), and the result a
//! decision withdraws before the chief is given it (`decided_results`), and the
//! notes of a task's wait that go when it moves on, and the word that follows a
//! hold (`waiting_notes`), and the result a turn's end is not while the work it
//! started still runs (`background`), and the same of the agents a turn left
//! running, which a window takes input beside (`pending_agents`), and the switch
//! after a chief's turn, which waits for them (`switching_agents`), and the time
//! a launch is told it has for its first message (`launch_wait`), and the
//! processes a harness keeps of its own, which are no work a turn left (`servers`),
//! and what a
//! window is given while the words that were for it wait at the human's gate
//! (`approval`), and the tester, which Node's staff never had (`testers`), and
//! the human's Resume of what a start suspended (`resume`), and of what a Close
//! suspended, whose windows are handed nothing meanwhile (`closed_given_nothing`), and in
//! which nothing on its way to a window fails (`close_while_delivering`), the conversation its
//! harness holds nothing of, which a window opened again does not resume
//! (`resumable`), and the arrival window counted in the time a window is at
//! rest, so that a record that is late while its window is in a turn is waited
//! for, as a message its harness says its own queue holds is (`slow_records`),
//! and the paste a window went with, which its harness's record may show it took
//! (`window_went_with_a_paste`), and the close of a window whose task is done, which
//! waits for its screen to be drawn (`close_when_drawn`), and a header quoted in a window's words, which is
//! no paste (`quoted_headers`), and the shapes a harness's record keeps a paste in
//! (`paste_shapes`), the quota wait that keeps a member's task with its
//! window whoever else is free (`quota_waits`), and an account's quota as every
//! window's on it, and what waits for a window out of quota said to the human
//! (`quota_accounts`), and a window whose turn is over, which no stop interrupts
//! or closes (`nothing_to_stop`), and a read of a window that fails or comes too late, which is
//! unknown, and a pass that leaves a window whose read hangs to it (`unknown_looks`), and
//! the window's own `cf` every text typed into it starts its commands with (`window_cf`), and a
//! setting the chief's role is built from that the human changes under its open window, which it is
//! told at its rest (`role_news`), and the copy a session's window opens in, which Node had
//! none of (`copies_launch`).

// The tests' own scaffolding: a failure in it is the test's.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod adapters_failing_at_once;
mod advisor_off;
mod agy_production;
mod approval;
mod assigning;
mod background;
mod backup_rule;
mod backups;
mod base_equal;
mod brief_never_began;
mod busy_models;
mod called_off_launches;
mod cancelled_task;
mod canonical_folder;
mod carriers;
mod chief_models;
mod chief_not_up;
mod chiefs;
mod close_for_compaction;
mod close_when_drawn;
mod close_while_delivering;
mod closed_given_nothing;
mod closing;
mod codex_role_replay;
mod compacting;
mod compaction_window;
mod computer_use;
mod coordinator_removal;
mod coordinator_switch;
mod copies_accept;
mod copies_changes;
mod copies_land;
mod copies_launch;
mod copies_remove;
mod decided_results;
mod deleted_sessions;
mod deliveries;
mod designer_images;
#[allow(dead_code)]
#[path = "../../../cf-harness/tests/launch/devin/fixtures.rs"]
mod devin_fixture;
mod devin_old_quota;
mod exit_keeps_answer;
mod exit_overdue;
mod exit_proof;
mod exit_unsettled;
mod facts;
mod failure_first;
mod failure_reasons;
mod features;
mod final_answer;
mod first_delivered;
mod fixtures;
mod follow_ups;
mod go_on_note;
mod harness_dialogs;
mod held_at_work;
mod held_route;
mod hold_notes;
mod interrupts;
mod lanes;
mod last_look;
mod later_quota_reset;
mod launch_stops;
mod launch_wait;
mod launched_harness;
mod lead_added;
mod lead_deciders;
mod lead_notices;
mod lead_questions;
mod lead_switch;
mod lead_texts;
mod lead_windows;
mod login_note_words;
mod login_retries;
mod looks;
mod looks_finished;
mod lost_lines;
mod meeting;
mod meeting_main;
mod moved_models;
mod n35_hold;
mod n35_model;
mod named_by_model;
mod new_roles;
mod no_adapter;
mod no_chief;
mod no_lead;
mod not_ready;
mod nothing_to_stop;
mod open_deadline;
mod open_question_invariant;
mod open_question_result;
mod out_of_quota;
mod outage_notes;
mod own_steps;
mod pacing;
mod participant_leaves;
mod paste_shapes;
mod pause_notes;
mod paused_answers;
mod paused_left;
mod pending_agents;
mod pi_length_stop;
mod pi_resume;
mod pi_turn_state;
mod plain_run;
mod privacy_prompts;
mod prompt_suggestion_off;
mod purge_and_entropy;
mod questions_not_results;
mod queued_tells;
mod quota;
mod quota_accounts;
mod quota_waits;
mod quoted_headers;
mod read_in_the_inbox;
mod receipts;
mod refusal_readers;
mod relaunch;
mod renewed_quota;
mod restart;
mod result_after_held_turn;
mod result_while_asking;
mod resumable;
mod resume;
mod resumed_at_work;
mod resumed_at_work_claims;
mod review;
mod role_change;
mod role_news;
mod schedules;
mod separate_callbacks;
mod servers;
mod session_windows;
mod sessions;
mod several_roles;
mod shared;
mod shown_notes;
mod sixth_role;
mod slot_router;
mod slow_records;
mod specs;
mod stale_box;
mod still_there;
mod stops;
mod switched_conversation;
mod switching;
mod switching_agents;
mod switching_deleted;
mod switching_handoffs;
mod switching_refused;
mod taken_back;
mod tasks;
mod tell_at_work;
mod testers;
mod the_dispatcher;
mod throws_early;
mod tier_fallback;
mod told_once;
mod trace_untold;
mod traces;
mod transcript_whole;
mod turn_end;
mod turns_at_seams;
mod unavailable_accounts;
mod undeliverable;
mod unfit;
mod unknown_looks;
mod unproven;
mod unsent;
mod unstarted;
mod untaken;
mod vacation;
mod waiting_notes;
mod wake_ups;
mod window_cf;
mod window_closes;
mod window_takes_long;
mod window_traces;
mod window_went_with_a_paste;
mod windows;
mod withdrawn;
mod withheld_enter;
mod work_in_flight;
mod work_in_flight_launches;
mod work_in_flight_pastes;

mod hold_rule;
