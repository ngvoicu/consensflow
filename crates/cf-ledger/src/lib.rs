//! The ledger: the one durable record of every project, participant, task and
//! inbox message, in `<home>/consensflow.db`. The board and every inbox are
//! views of it. A port of Node's ledger, file for file; its rules are the long
//! comment of its index, each with a test, and every ledger the Node suite
//! opened is a trace this crate replays (`tests/replay.rs`).
//!
//! The daemon is the only process that opens the file. The connection runs
//! in SQLite's exclusive locking mode and takes the write lock when it opens,
//! so the lock is the instance lock: a second opener, in this process or
//! another, is refused with `ledger-locked`, and the operating system
//! releases the lock when the holder closes or dies. Every operation is one
//! transaction: it validates, writes and logs, or it is refused and writes
//! nothing. This crate never reads the environment and never logs: the file
//! and the clock are arguments, and every refusal has a stable code.

#![forbid(unsafe_code)]

mod actor;
mod board;
mod conversations;
mod copies;
mod features;
pub mod handles;
mod handover;
mod holding;
mod lead_switch;
mod leads;
mod ledger;
mod meeting;
mod messages;
/// The ledger's vocabulary: the words its records hold, their limits, and
/// the parsers a caller reading JSON (the API, the page) checks a request with.
pub mod model;
mod model_lists;
mod names;
mod page_reads;
mod projects;
mod questions;
mod queue;
mod removal;
pub mod roles;
mod rollback;
mod saved_agents;
mod schema;
mod specs;
mod staff;
mod store;
mod tasks;
/// What the players of Node's recordings share, and the tests of this crate use.
#[cfg(feature = "test-support")]
pub mod testing;
mod text;
mod views;
mod waiting_questions;
mod wake_ups;

pub use board::Board;
pub use cf_proto::ledger::{
    Begun, ChiefConversation, ChiefOpenWork, Claim, ConversationView, Cut, DeletedProject,
    EventView, HeldTask, HistoryFrom, HistoryItem, HistoryKey, HistoryRead, HistoryRow, ItemDetail,
    Lane, LastSwitch, LatestMessages, LatestTranscript, LeadView, Links, MemberView,
    MessageParties, MessageView, ParticipantView, ProjectView, Question, QuestionOption,
    RemovedMember, Resume, Scanned, Stop, TaskCard, TaskCreated, TaskEdit, TaskEdited, TaskMoved,
    TaskPlaced, TaskReleased, TaskRetiered, TaskThatFits, TaskThread, TaskTranscript, TaskView,
    TextCut, TextPart,
};
pub use cf_proto::wake_ups::WakeUpView;
pub use conversations::{
    ChiefSwitch, HistoryAsk, TranscriptBoundary, FIELD_MAX, HISTORY_FIND_MAX, HISTORY_PART,
    HISTORY_SCAN_BYTES, ID_SHOWN, NATIVE_SESSION_MAX, TRANSCRIPT_ITEM_MAX,
};
pub use copies::ChangesBasis;
pub use copies::{
    AcceptPlan, ApprovedLanding, Bring, Brought, Carried, CopyDelivery, CopyRow, CopyWords, Freed,
    Kept, Landed, LandingAttempt, LandingPlan, Look, Named, RemovePlan, RemovedCopy, Seen,
    StoppedRemove, ToLook, KEPT_PAGE, LANDING,
};
pub use features::{ChangeBasis, FeatureChange, NewCheck, NewFeature};
pub use handover::{SummaryOf, SummaryState};
pub use holding::{QuestionStamp, WindowHolding};
pub use lead_switch::{LEAD_AFRESH, LEAD_HANDOVER, LEAD_SWITCH_ASKED};
pub use leads::{NewLead, MOST_LEADS};
#[cfg(feature = "test-support")]
pub use ledger::Watcher;
pub use ledger::{
    hold_ledger, make_ledger, open_existing_ledger, open_ledger, Event, Held, Ledger, Options,
};
pub use meeting::{CHIEF_CUT, HANDOFF_TITLE, LEAD_HANDOFF_TITLE, SWITCH_ASKED};
pub use messages::{
    bound_backup_guidance, continuation, continuation_in, continuation_tasks, cut_turn,
    cut_turn_unquoted, fact_closed_words, gave_result_reason, is_busy_note, is_told, sent_at_work,
    told_at_work, waiting_for_the_reopen, Address, BoundHoldNote, GivenUp, HandOver, NewNote,
    NewQuestion, Owed, QuestionTo, Read, ReceiptHold, FACT, MAY_STILL_RUN, MOVED_QUESTION,
    NOT_PROVEN_GONE, TURN_ON_OPEN_QUESTION, WITHDRAWN_AFTER_HANDED,
};
pub use model::LedgerError;
pub use page_reads::PAGE_BYTES;
pub use projects::{
    launch_size, parse_advisor_tool, parse_build_folders, parse_compaction, parse_description,
    parse_name, parse_own_hands, parse_prompt_suggestion, parse_staff_rules, works_with_own_hands,
    NewChief, NewMember, NewProject, BUILD_FOLDERS_MOST, COMPACTION_DEFAULT, COMPACTION_MAX,
    COMPACTION_MIN, STAFF_RULES_MAX_BYTES, STAFF_RULES_MAX_LINES,
};
pub use queue::{OVER, SHOWN};
pub use removal::{Handover, Leaving, Removed};
#[cfg(feature = "test-support")]
pub use rollback::refuse_next_rollback;
pub use schema::{migrate, MIGRATIONS, SCHEMA_VERSION};
pub use specs::SpecsChange;
pub use staff::MemberEdit;
pub use staff::{BackupCandidate, Candidate, HoldKind, StaffMember};
pub use tasks::{
    asked_role, lead_takes_new_work, reopen_or_accept, window_closed, NewTask, PlanCreated,
    PlanSection, PlanTask, OF_TAKES_A_NEW_WINDOW, RESUME_WORDS, SAME_ERROR_WITHIN_MS,
};
pub use tasks::{resumed_in_vain, RetryFact, RetryHold, RetryPlan, NEVER_BEGAN};
pub use waiting_questions::{Expected, QuestionWait, Withheld};
pub use wake_ups::{NewWakeUp, WakeUpSetting, WakeUpUnit, DEFAULT_WAKE_UP_TEXT, WAKE_UP_FLOOR_MS};
