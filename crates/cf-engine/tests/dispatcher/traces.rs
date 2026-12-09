//! Each ported test held to the Node trace of the same test
//! (`crates/cf-engine/tests/traces/`, recorded from Node and fixed since): what
//! the engine did at its seams, in order, and the database it left.
//!
//! Both sides are read through one projection, which keeps what is the
//! engine's behaviour and drops what is how it got there:
//! - kept: where each operation the test calls begins (by name; the
//!   engine's calls of its own operations are its insides, unmarked), with
//!   what it answered, whole (the project as the ledger had it when it
//!   answered, or none), or the words it failed with; each
//!   event the ledger logs, whole; each call of the pane host, with what it
//!   was given and answered; each call of an adapter by its method and what
//!   names it (the launch, the message, the text, the conversation resumed or
//!   read, and the pane a `ready` or a delivery is for), and each launch with
//!   what it was given (the participant's
//!   handle, its project, role, folder and role text, its agent's
//!   settings); each
//!   token issued, with whom for, and revoked; each launch's files
//!   forgotten; each line of the trace, each project it forgot, and each
//!   line of the log, a failure by its words;
//! - dropped: the ledger's own calls (its events and the final database say
//!   what they changed, and reads are no behaviour), the roster, the role
//!   texts and the pane environment (lookups), a revoke or a forget of
//!   nothing (JavaScript made them for a window that had no token yet);
//! - read as absent: a field JavaScript held `undefined`, as `JSON.stringify`
//!   leaves it out.
//!
//! Both kits number a test's conversation items from `i-1`, so the ids are
//! held as they are.
//!
//! A limit: a transcript's copy logs no event, so where its writes fall
//! among the other effects is held only by the database each side left.
//!
//! The effects are held in order, but for the tests named in [`INTERLEAVED`],
//! which may differ by how independent windows interleave, and only so
//! ([`lanes`]). The database each side left is held equal whole, table by
//! table, each value as SQLite quotes it, the test's temporary folder
//! written «dir», but for the four columns of migration 0011 that only this
//! ledger writes (`cf_ledger::testing`), held apart on both sides.
//!
//! A test of the receipt and stop redesign has no Node trace: its rule is Node's
//! no more, so it is not held to one (`held_to` panics for a test with none)
//! and asserts what it holds directly.
//!
//! A test whose rule is Node's still, but whose trace the engine departs from
//! on purpose (the notes that tell a requester its task is paused or waits go
//! once it is resumed, taken back or taken by a member; a hold note says the
//! member may be back before its reset, and the requester is told when the
//! task goes on; a result the chief decides on before it is given it is
//! withdrawn, not pasted after the decision; a window that did not come up is
//! asked what it shows before it is closed; the human's Resume of a project has
//! the work its Close paused at work again; the note that a task failed offers the
//! chief the accept as well as the reopen), is named in [`DEPARTED`], with
//! what it does that Node does not. It is held to a trace of its own, recorded
//! from the engine (`tests/departures/`, `npm run departures`), and fails when
//! Node's trace is the engine's again, so the departure is taken off once Node
//! does it too.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use cf_base::env::Env;
use cf_engine::testing::Closed;
use cf_ledger::testing::{
    hold_apart_the_resume_mark, hold_apart_the_resume_mark_in_tables,
    hold_apart_what_node_never_logs, hold_apart_what_node_never_writes,
};

use crate::lanes;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};

/// A test's suites and sentence: what names its trace.
type Key = (Vec<String>, String);

/// A recorded trace, and the file it is in.
struct Recorded {
    file: OsString,
    trace: Value,
}

/// The traces in `folder`, by each test's suites and sentence; none when
/// there is no folder.
fn load(folder: &Path) -> HashMap<Key, Recorded> {
    let mut traces = HashMap::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return traces;
    };
    for entry in entries {
        let path = entry.expect("a trace").path();
        // The folder's README says what the traces are; it is no trace.
        if path.extension().is_none_or(|extension| extension != "gz") {
            continue;
        }
        let mut text = String::new();
        GzDecoder::new(fs::File::open(&path).expect("a trace's file"))
            .read_to_string(&mut text)
            .expect("a trace gunzipped");
        let trace: Value = serde_json::from_str(&text).expect("a trace's JSON");
        let suites = trace["test"]["suites"]
            .as_array()
            .expect("a test's suites")
            .iter()
            .map(|suite| suite.as_str().expect("a suite's name").to_owned())
            .collect();
        let name = trace["test"]["name"]
            .as_str()
            .expect("a test's name")
            .to_owned();
        let file = path.file_name().expect("a trace's name").to_owned();
        traces.insert((suites, name), Recorded { file, trace });
    }
    traces
}

fn folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(name)
}

/// The Node traces, by each test's suites and sentence.
static TRACES: LazyLock<HashMap<Key, Recorded>> = LazyLock::new(|| {
    let traces = load(&folder("traces"));
    assert!(
        !traces.is_empty(),
        "no traces: they are fixed recordings (tests/traces/README.md)"
    );
    traces
});

/// The engine's own traces of the tests it departs from Node's in.
static DEPARTURES: LazyLock<HashMap<Key, Recorded>> = LazyLock::new(|| load(&folder("departures")));

/// The tests whose effects may come in another order than Node's where two
/// windows' interleave, and only there: JavaScript's microtask hops through
/// nested async functions let a worker's launch overtake the chief's look.
/// Each is one an exception is counted for. None is now: the kit's fakes and
/// the engine wait the turns JavaScript's awaits waited (`runtime::returning`,
/// the fakes' own), so each ported test's effects come in Node's order.
const INTERLEAVED: &[&str] = &[];

/// What the engine does when the chief sends back a task whose result it has
/// not been given: the result is withdrawn, where Node pastes it into the
/// chief's window after the decision it asked for.
const SENT_BACK_BEFORE_GIVEN: &str = "the chief sends T-1 back while its result is still queued for it: the result is withdrawn, where Node pastes it into the chief's window after the decision; and the window the session opens again resumes a record the copy of it has more of, and the copy puts the record's new items after the ones it kept (`seq`; T-1118), where Node's took the older ones' places and sorted among them";

/// What a start does now: it settles what was on its way into a window and
/// opens nothing, and the human's Resume brings the project back; Node resumed
/// the projects that were open at the start, by itself.
const SUSPENDED_AT_START: &str = "the restart settles what was on its way into a window and opens no window (`settleAfterRestart`), where Node's `resumeAfterRestart` resumed the chief at once: the project waits suspended for the human's Resume (`resumeProject`), which brings the chief back";

/// What the engine does when the human resumes a project whose chief's turn
/// was cut (its record has a turn with no end): it is told so first.
const CUT_CHIEF: &str = "the window closes as its harness takes the paste, which its record shows: the paste is confirmed as the window goes, where Node gave it back to its queue; and when the human resumes the project the chief's turn was cut: the chief is given a note from ConsensFlow that says so as its first message, and not the paste again, where Node opens it with the paste alone";

/// What the engine does with a paste on its way into a window that went (its program
/// ended, or it was closed) after its harness took it: the window's record is read
/// for it, and it is confirmed where the record shows it (`in_flight`, 2026-10-16).
const TAKEN_AS_IT_WENT: &str = "the window goes with a paste on its way into it that its harness took and its record shows: the record is read (`record`) and the paste confirmed, where Node gave it back to its queue to be pasted again into the conversation that held it";

/// What the engine does with the chief's first message (a handoff, most often) on its
/// way into a chief's window that went: the window's record is read for it too, and it
/// goes back to its queue only where the record does not show it (a review of
/// 2026-10-16: a Codex chief that recorded its handoff was given it again).
const CHIEF_FIRST_READ: &str = "the chief's window goes with its first message on its way, which its record does not show: the record is read first (`record`), where Node gave the message back to its queue unread";

/// The same, where the record shows it.
const CHIEF_FIRST_TAKEN: &str = "the human closes the project as the chief's handoff, which no look confirmed, shows in its record: the record is read (`record`) and the handoff confirmed, and the Resume brings the chief back on its conversation without it, where Node gave it back to its queue and the Resume gave it again into the conversation that held it";

/// What the engine says in a hold note, where Node's said the task goes on at
/// the reset.
const HOLD_WORDS: &str = "the note that T-1 is held says the member may be back before its reset and the task then goes on by itself (`, or sooner if its account has quota again; it goes on by itself.`), where Node's says it goes on at the reset (`; it goes on by itself then.`)";

/// The same, and what the engine does once a task whose requester was given
/// the hold note goes on.
const HOLD_THEN_GOES_ON: &str = "the note that T-1 is held says the member may be back before its reset and the task then goes on by itself, where Node's says it goes on at the reset; and the chief, who was given that note, is told `T-1 goes on: its account has quota again.` once a turn of the window gets through after the words that resumed T-1 (T-96), which these tests do not reach, so it is told nothing as the daemon resumes T-1, where Node tells it nothing either";

/// What the engine does with the task of a member that runs out of quota while
/// another of its tier is free (dip-agentos, 2026-10-19): it waits with its
/// window, where its work is; and what it says when the words that resumed the
/// task at the reset are refused again (the review of the quota wait, T-88).
const QUOTA_REFUSED_AGAIN: &str = "zeus runs out of quota mid-task with diana free and its reset an hour away: T-1 is held with zeus's window until the reset, where Node took it back to the board for diana; and when the words that resumed it at the reset are refused again, T-1 is held again and the human is told once that zeus's account may need them, where the requester would be told again that T-1 waits";

/// What the engine does when the human resumes a project whose Close paused its
/// work (Gabriel, 2026-10-16: "on resume tasks should resume").
const CLOSE_RESUMED: &str = "the human resumes the project the Close suspended: T-1, which the Close paused, is at work again in the same write, and its window comes back after the chief's on its own conversation, told its turn was cut, with the note that T-1 is paused, which the chief had not been given, withdrawn (`T-1 resumed`), where Node leaves T-1 paused for the chief to resume and the note queued for the chief";

/// What the engine does when the human reassigns a paused task whose stall
/// has been told to its requester in a note not yet given.
const STALL_LEFT: &str = "the human reassigns T-1 while the note that T-1 is paused is still queued for the chief: the note is withdrawn (`T-1 was taken back`), where Node pastes it into the chief's window; and the note that T-1 was taken back and waits for another worker asks the chief nothing: it is shown on T-1's line, not typed (RS-25), where Node pastes it into the chief's window";

/// A resumed window's record is copied after the items the copy kept (T-1118).
const RESUMED_COPY: &str = "the window the session opens again resumes a record the copy of it has more of, and the copy puts the record's new items after the ones it kept (`seq`; T-1118), where Node's took the older ones' places and sorted among them";
/// A follow-up of a task whose result is in waits for the acceptance (T-1118), and its
/// window resumes its record.
const FOLLOW_UP_DECIDED_RESUMED: &str = "the chief accepts T-1 before it gives the follow-up of T-1 (`--after`), which waits for T-1 to be accepted as a follow-up of a task at work does (T-1118), where Node's went into the window at once; and the window the session opens again resumes a record the copy of it has more of, and the copy puts the record's new items after the ones it kept (`seq`; T-1118), where Node's took the older ones' places and sorted among them";
/// What waits for a chief out of quota is said to the human (the field report of
/// 2026-10-22, T-254).
const OUT_WITH_WORK_WAITING: &str = "the chief is out of quota with a task queued for it: the human is told once that it waits (`@chief is out of quota until …, and m-2 (the words of T-1) waits for it`), where Node says nothing and the task waits for the reset";

/// What the engine does before a paste its record never showed goes again: the
/// window is read once more (`arrival`, T-269, 2026-10-22).
const READ_ONCE_MORE: &str = "before the paste its record never showed goes again, the window is read once more: the pane host is asked what the window does now and shows (`pane.snapshot` with `tail`: a window whose harness compacts is at work, T-901) and the record looked at again (`observe`), where Node pasted it again on the look that found it overdue";

/// What the engine gives as a worker's result: its final answer alone, what it wrote after
/// its last tool call (the owner's decision of 2026-10-15), where Node's is everything the
/// member wrote in its turn, in order.
const FINAL_ANSWER: &str = "the member wrote a report, ran a command and ended with `Committed.`: the result is `Committed.`, the final answer, where Node's is the report and `Committed.`, everything it wrote in the turn";

/// A task failed, said to its requester (T-1111).
const ACCEPT_IN_THE_FAIL_NOTE: &str = "the note that T-1 failed says how to reopen it and then `, or accept it with what you checked: cf task accept T-1 \"…\"`, where Node's ends at the reopen: a failed task whose work is done is accepted by the chief on its word, with the words of what it checked as its result";

/// The tests the engine departs from Node's trace in on purpose, each with
/// what the engine does that Node does not. Node never withdraws a note that
/// told a requester a task was paused, so the notes the engine withdraws when
/// the task is resumed or taken back to the board are in Node's traces still
/// queued, and pasted; nor a note that told it the task waits (taken back,
/// waiting for a free member) when another member takes the task; nor a
/// task's result when the chief accepts or sends back the task before it is
/// given the result, so Node pastes it after the decision it asked for. Node's
/// hold note names the reset as the time the task goes on and never tells the
/// requester it did. Node says nothing to the human of what waits for a window
/// out of quota.
/// A chief is a harness and a model, never a saved agent (CHF-04, T-729): asked for with
/// no model, the words say what to pick now.
const NO_CHIEF_MODEL: &str = "a chief asked for with no model is refused with `pick a harness for the chief, and one of its models`, where Node's said to pick one of the human's saved agents; and one named by no model's id is refused as no model (`not a model id`), where Node's refused an agent not among the human's";

/// A chief runs on no saved agent (CHF-04, T-729): the roster is never read for it.
const CHIEF_ON_NO_AGENT: &str = "the chief's saved agent is deleted after a Switch chief to it: the chief opens on its model when the project is resumed, and the human is told nothing, where Node kept the chief closed and told the human its agent was no longer among theirs";

/// A launch that did not start is told by its stage and the kind of failure its producer typed,
/// never by the words of an adapter, a host or a program (T-1328, after the joint review T-1322
/// found a secret in them by one route after another): a reason says `the launch failed`, `the
/// window did not open` or `the window never came up`, with the kind and its code beside it where
/// there is one, and `(its cause is in ConsensFlow's log)` where there is none, where Node's reason
/// quoted what the adapter or the host said. The words go to the log, masked, one line more than
/// Node wrote.
const NO_CAUSE_QUOTED: &str = "a launch that did not start is told by its stage (`the launch failed`, `the window did not open`, `the window never came up`) and the kind of failure its producer typed, and no word of the adapter's or the host's, which the log holds, masked, in a line of its own; where Node's reason quoted them";

/// [`NO_CAUSE_QUOTED`] in a test that [`ACCEPT_IN_THE_FAIL_NOTE`] already departs in.
const ACCEPT_AND_NO_CAUSE: &str = "the note that T-1 failed says how to reopen it and then `, or accept it with what you checked: cf task accept T-1 \"…\"`, where Node's ends at the reopen (a failed task whose work is done is accepted by the chief on its word); and the reason of the launch that did not start says its stage and the kind of failure its producer typed, and no word of the adapter's or the host's, which the log holds, masked, in a line of its own, where Node's reason quoted them (T-1328)";

/// [`NO_CAUSE_QUOTED`] in a test that already departs from Node's trace because a member runs on
/// its own model, with no saved agent to lose (harness-models).
const NO_AGENT_AND_NO_CAUSE: &str = "a member runs on its own model, with no saved agent the human could delete: a session's window opened again opens, where Node's said its agent was gone; and the reason of a window that did not open says its stage and the kind of failure, and no word of the host's, which the log holds, masked, where Node's reason quoted them (T-1328)";

/// [`NO_CAUSE_QUOTED`] in the test that already departs from Node's trace in the follow-up it
/// waits to give and in the note that T-2 failed.
const FOLLOW_UP_AND_NO_CAUSE: &str = "the chief accepts T-1 before it gives the follow-up of T-1 (`--after`), which waits for T-1 to be accepted as a follow-up of a task at work does (T-1118), where Node's went into the window at once; the note that T-2 failed says how to reopen it and then `, or accept it with what you checked`, where Node's ends at the reopen (T-1111); and the reason of a launch that did not start says its stage and the kind of failure its producer typed, and no word of the adapter's or the host's, which the log holds, masked, in a line of its own, where Node's reason quoted them (T-1328)";

/// [`NO_CAUSE_QUOTED`] in the tests that depart in asking the pane host what a window shows
/// before it is closed.
const SNAPSHOT_AND_NO_CAUSE: &str = "the engine asks the pane host what the window shows (`pane.snapshot` with `tail`) before it closes a window whose harness could not take its first message, to tell it in the failure, where Node closes it unasked; and the reason of a launch that did not start says its stage and the kind of failure its producer typed, and no word of the adapter's or the host's, which the log holds, masked, in a line of its own, where Node's reason quoted them (T-1328)";

/// The same, where the handoff is read back before it is given again.
const HANDOFF_AND_NO_CAUSE: &str = "before it closes the chief's window, whose harness could not take its handoff, the engine asks the pane host what the window shows (`pane.snapshot` with `tail`), to tell it in the failure, where Node closes it unasked; before it gives the handoff back it reads the conversation's record (`record`), where one the window took is confirmed and not given again (the reviews of round 1 of the chief's restart), where Node gives it back unread; and the reason of a launch that did not start says its stage and the kind of failure its producer typed, and no word of the adapter's or the host's, which the log holds, masked, in a line of its own, where Node's reason quoted them (T-1328)";

/// The same, where the note falls among other effects.
const NOTE_TURNS_AND_NO_CAUSE: &str = "the engine asks the pane host what the window shows (`pane.snapshot` with `tail`) before it closes a window whose harness could not take its first message, which takes the turns the host's answer takes: the note falls among other effects than in Node's trace; and the reason of a launch that did not start says its stage and the kind of failure its producer typed, and no word of the adapter's or the host's, which the log holds, masked, in a line of its own, where Node's reason quoted them (T-1328)";

const ANSWER_ON_ITS_WAY: &str = "an answer queued for its window moves the task from waiting to working at once, where Node waits for receipt; the answer is delivered as before; and a delivery takes one look at the window's screen (`pane.snapshot` with `bottom`) before its paste and is licensed by it (N17), so the effects of other work fall before or after the delivery's begun line, where Node's trace has them the other way";

/// The exit of a window whose task works looks at its harness's record before it settles, to keep
/// the final answer the harness wrote just before the window went.
const EXIT_LOOKS: &str = "a window that exits with its task working is looked at once more (`observe` of its harness's record) before the exit settles, so a final answer written just before it is the task's result, where Node's exit paused the task at once";

const LOOKS_BEFORE_HAND_OVER: &str = "a delivery takes one look at the window's screen (`pane.snapshot` with `bottom`) before its paste and is licensed by it (N17): the hand-over takes the turns the host's answer takes, so the effects of other work fall before or after the delivery's begun line, where Node's trace has them the other way";

/// Switch chief gives back what was on its way into the old window only once that window went
/// (leads step 14, the open issue "Switch chief gives back a delivery before its window closes"):
/// a window that would not close keeps it on its way, where Node gave it back before the kill.
const GIVEN_BACK_AFTER_THE_CLOSE: &str = "a switch gives back what was on its way into the old window once the window closed (`delivery.retried` after the host's kill), so a window that would not close keeps it, where Node gave it back before the kill";

/// [`CHIEF_FIRST_READ`] in the test that also departs in [`GIVEN_BACK_AFTER_THE_CLOSE`].
const CHIEF_FIRST_READ_AND_GIVEN_BACK_AFTER_THE_CLOSE: &str = concat!(
    "the chief's window goes with its first message on its way, which its record does not show: the record is read first (`record`), where Node gave the message back to its queue unread; and ",
    "a switch gives back what was on its way into the old window once the window closed (`delivery.retried` after the host's kill), so a window that would not close keeps it, where Node gave it back before the kill"
);

const DEPARTED: &[(&str, &str)] = &[
    (
        "gives a delivery that had not landed back to the queue with its attempt, and keeps one that had",
        GIVEN_BACK_AFTER_THE_CLOSE,
    ),
    (
        "takes a handoff titled for the lead, as a ledger from before 2026-10-03 holds it, as the handoff: it goes first, no other is written, and a switch replaces it",
        GIVEN_BACK_AFTER_THE_CLOSE,
    ),
    ("closes a window the human never opened as its task ends, though its agent is at work, and one they hid only after its turn", LOOKS_BEFORE_HAND_OVER),
    ("a note written 3 turns after a pass whose delivery the harness refuses", LOOKS_BEFORE_HAND_OVER),
    ("a note written 4 turns after a pass whose delivery the harness refuses", LOOKS_BEFORE_HAND_OVER),
    ("pauses the task and tells the requester when the worker window closes mid-task, and resumes it on its conversation", EXIT_LOOKS),
    ("keeps a task with its window when the window would not stop, and reassigns it once it does", EXIT_LOOKS),
    ("stops the window of a task the human reassigns before the task leaves it, even one the human opened", EXIT_LOOKS),
    ("leaves a task waiting on a question alone, and resumes it with the answer", ANSWER_ON_ITS_WAY),
    ("carries an advisor’s and a reviewer’s question to the chief and the answer back to their own window", ANSWER_ON_ITS_WAY),
    ("is handed nothing when it was withdrawn while its window got ready, and fails nothing", "the answer moves the waiting task to working as soon as it is queued; the later cancel withdraws the window's delivered question and returns the unreceived answer's words to the chief, where Node leaves the question delivered and gives no notice"),
    (
        "leaves the window alone once the chief's tell reaches it, answered or not, until the task goes on",
        "an answer to a tell while its task is still paused tells the chief both ways on, and its delivery records that footer so it can be recognised after the task moves; Node's answer did neither",
    ),
    (
        "tells the human why a session's window they opened did not start",
        NO_AGENT_AND_NO_CAUSE,
    ),
    (
        "switches no chief to a harness's own default model: it names a saved agent",
        NO_CHIEF_MODEL,
    ),
    (
        "opens a project whose chief runs on its saved agent, and none whose chief names no agent or one not among the agents",
        NO_CHIEF_MODEL,
    ),
    (
        "keeps a chief whose agent was deleted closed, tells the human, and holds what it was to receive",
        CHIEF_ON_NO_AGENT,
    ),
    (
        "brings a tell to a task whose window is gone on that window's own conversation, still paused",
        "the chief's tell takes over the pause ConsensFlow made when the window went, as the chief's own (a move to paused by the chief), and asks its stop of whatever window holds the task by then, where Node's left the pause ConsensFlow's (T-1199, T-1223's P2-3: a window the human brought back was never stopped for the tell); and a window that exits with its task working is looked at once more (`observe` of its harness's record) before the exit settles, so a final answer written just before it is the task's result, where Node's exit paused the task at once",
    ),
    (
        "gives a member on it no work, says why, and every pass goes on",
        "the note that T-1 waits for a free worker names the way out for a member on a harness ConsensFlow cannot open (`remove @hera from the staff and add a member on another harness`), where Node's named none (T-569, from Calliope's review of T-566)",
    ),
    (
        "reaches the chief again once the human says it is back before its reset",
        OUT_WITH_WORK_WAITING,
    ),
    (
        "keeps everything a member wrote in its turn, not only its last message",
        FINAL_ANSWER,
    ),
    (
        "closes the project when its chief window closes by itself, as Close does: every window goes and the work in them pauses",
        "the chief's window closes by itself and the worker's goes with the project: the note that T-1 is paused says so (`@zeus-amber-pine's window closed with the project when @chief's window closed`), where Node's says `@zeus-amber-pine's window closed`, as a worker's own crash does (the report of 2026-10-15, B2)",
    ),
    (
        "tells the requester once when nobody of the tier is free, and assigns when one frees up",
        "the daemon gives T-3 to @zeus while the note that T-3 waits for a free standard worker, which the chief had not been given, is queued: the note is withdrawn (`T-3 was taken by @zeus`), where Node leaves it queued to be pasted after the task was taken; and the chief's window, at work through the two hours, holds @diana's result on T-2 (m-4) at the head of its queue, which the human is told of at ten minutes and the chief's lane says (T-958), where Node said nothing; and nobody is free because both workers are out of quota for an hour (`mark_out`), the note saying `@zeus is out of quota until …; @diana is out of quota until …`, where Node's test made them low on quota (`adapter.quota`, 97 and 96 percent) and its note said `is low on quota`: a member works to the end of its allowance now, held only for being out (T-1356); and the note ends with what to press if the quota was renewed early (`If the quota was renewed early, the human presses Try again now on @zeus or @diana.`, T-1357), where Node's has nothing",
    ),
    (
        "closes the old window of a task the human reassigned and gives the task to another member",
        "the note that T-1 was taken back and waits for another worker asks the chief nothing: it is shown on T-1's line, not typed (RS-25), where Node pastes it into the chief's window, so it is never typed whoever takes T-1 (the daemon gives T-1 to @diana meanwhile)",
    ),
    (
        "stops the window of a task the human reassigns before the task leaves it, even one the human opened",
        STALL_LEFT,
    ),
    (
        "keeps a task with its window when the window would not stop, and reassigns it once it does",
        STALL_LEFT,
    ),
    (
        "holds the task when nobody else of its tier is free, whatever the reset",
        HOLD_WORDS,
    ),
    (
        "keeps a member out only until its reset, though its harness still shows the old refusal",
        QUOTA_REFUSED_AGAIN,
    ),
    (
        "holds the task with its window when the reset is near, and goes on by itself when it passes",
        HOLD_THEN_GOES_ON,
    ),
    (
        "keeps a held task paused, its hold cleared, when the member it was given to by name left the staff, and says what the ledger refused",
        HOLD_WORDS,
    ),
    (
        "holds the task of every one of a member's windows that runs into its quota, not only the first one's",
        HOLD_WORDS,
    ),
    (
        "takes a member back once one of its windows gets a turn through, and what was held for it goes on",
        HOLD_THEN_GOES_ON,
    ),
    (
        "steps no session with no window and nothing for it, and steps it again once something is",
        "the chief accepts T-1 while its result is still queued for it, and no window is open after the restart: the result is withdrawn, so no window is opened for the chief, where Node opens it with the result as its first message",
    ),
    (
        "brings a deleted session back when its task is reopened: its window opens on its own conversation",
        SENT_BACK_BEFORE_GIVEN,
    ),
    (
        "fails a deleted session's follow-up as any launch fails when its harness has lost the conversation, and the task goes to its tier instead",
        FOLLOW_UP_AND_NO_CAUSE,
    ),
    (
        "continues a finished task's session with --after: the same window comes back on its conversation",
        FOLLOW_UP_DECIDED_RESUMED,
    ),
    (
        "brings a deleted session back when a follow-up comes with --after: its window opens on its own conversation, and a busy session still refuses",
        "the chief accepts T-1 while its result is still queued for it: the result is withdrawn, where Node pastes it into the chief's window after the decision; and the window the session opens again resumes a record the copy of it has more of, and the copy puts the record's new items after the ones it kept (`seq`; T-1118), where Node's took the older ones' places and sorted among them",
    ),
    (
        "reopens a finished task on its own session, resumed with the follow-up and nothing else",
        SENT_BACK_BEFORE_GIVEN,
    ),
    (
        "keeps a window the human hid while its agent is at work, and closes it once the turn ends",
        RESUMED_COPY,
    ),
    (
        "makes a window the human hid theirs again when they show it while it still works",
        RESUMED_COPY,
    ),
    (
        "pauses the task and tells the requester when the worker window closes mid-task, and resumes it on its conversation",
        RESUMED_COPY,
    ),
    (
        "brings a tell to a task whose window is gone on that window's own conversation, still paused",
        RESUMED_COPY,
    ),
    (
        "closes a project: its windows go, work in them pauses, and Resume brings the chief back",
        CLOSE_RESUMED,
    ),
    (
        "opens the chief again when the human resumes a project that is still closing",
        "the human resumes the project while its Close still waits for its windows' kills: the Resume waits for the Close to end, every kill answered, and opens the chief after it, where Node's Resume opened the project while the Close went on (both reviews of 2026-10-16, round 3)",
    ),
    (
        "fails the Close that made its exit, which nothing logs: the exit it settles is its own",
        "the human resumes the project the Close suspended: T-1, which the Close paused, is at work again in the same write, and its window comes back after the chief's, told its turn was cut, where Node leaves T-1 paused for the chief to resume; and when the chief's next window closes by itself, the note that T-1 is paused says the worker's window went with the project (`@zeus's window closed with the project when @chief's window closed`), where Node's says `@zeus's window closed`, as a worker's own crash does (the report of 2026-10-15, B2); and the window goes with a paste on its way into it that its harness took and its record shows: the record is read (`record`) and the paste confirmed, where Node gave it back to its queue to be pasted again into the conversation that held it; and the window the session opens again resumes a record the copy of it has more of, and the copy puts the record's new items after the ones it kept (`seq`; T-1118), where Node's took the older ones' places and sorted among them",
    ),
    (
        "keeps a held task paused, its hold cleared, when its session was deleted before the hold ended, and tells its requester once while every other task goes on",
        "the daemon resumes T-3 when its hold ends, and the note that said T-3 waits, which the chief had not been given, is withdrawn, where Node leaves it queued; and the hold notes say the member may be back before its reset, where Node's say the task goes on at the reset; and the chief accepts T-1 before it gives the follow-up of T-1 (`--after`), which waits for T-1 to be accepted as a follow-up of a task at work does (T-1118), where Node's went into the window at once; and the window the session opens again resumes a record the copy of it has more of, and the copy puts the record's new items after the ones it kept (`seq`; T-1118), where Node's took the older ones' places and sorted among them",
    ),
    (
        "fails a launch whose first message never arrives",
        "before it closes a window whose first message never showed, the engine asks the pane host what the window shows (`pane.snapshot` with `tail`), to tell it in the failure, where Node closes it unasked",
    ),
    (
        "is killed once when its launch never showed its first message, though its exit comes late",
        "before it closes a window whose first message never showed, the engine asks the pane host what the window shows (`pane.snapshot` with `tail`), to tell it in the failure, where Node closes it unasked",
    ),
    (
        "fails the first message at once when the harness cannot take it after the window opens",
        SNAPSHOT_AND_NO_CAUSE,
    ),
    (
        "keeps the project open when the new chief cannot take its handoff, and opens it again with it",
        HANDOFF_AND_NO_CAUSE,
    ),
    (
        "a note written 5 turns after a pass whose launch cannot take its first message",
        NOTE_TURNS_AND_NO_CAUSE,
    ),
    (
        "a note written 6 turns after a pass whose launch cannot take its first message",
        "the engine asks the pane host what the window shows (`pane.snapshot` with `tail`) before it closes a window whose harness could not take its first message, which takes the turns the host's answer takes: the note falls among other effects than in Node's trace",
    ),
    (
        "gives a message its window never showed back to the queue with its attempt, and the chief comes back to it and to what follows",
        SUSPENDED_AT_START,
    ),
    (
        "sends nothing again that its harness took, though the copy of its window missed it",
        SUSPENDED_AT_START,
    ),
    (
        "confirms a message whose header the copy of its window already shows",
        SUSPENDED_AT_START,
    ),
    (
        "opens a member's session again on its own conversation with the brief it was opened for",
        SUSPENDED_AT_START,
    ),
    (
        "gives a paste back to the queue when its window closes while the harness takes it",
        CUT_CHIEF,
    ),
    (
        "brings back the projects that were open before a restart, on their own conversations",
        SUSPENDED_AT_START,
    ),
    (
        "after a release drops the agent of a working member, a restart sends its task back to the board",
        SUSPENDED_AT_START,
    ),
    (
        "switches a chief that had a message on its way when the daemon stopped",
        SUSPENDED_AT_START,
    ),
    (
        "a note written 2 turns after a restart that finds a message in its harness's record",
        SUSPENDED_AT_START,
    ),
    (
        "a note written 3 turns after a restart that finds a message in its harness's record",
        SUSPENDED_AT_START,
    ),
    // And its member is never free on a harness no window opens on (a member has no saved agent to lose).
    (
        "tells the requester of a waiting task, though a deleted project's waiting task was told before it",
        TAKEN_AS_IT_WENT,
    ),
    (
        "lets go of its participant: its next step runs, the failure is written down, and an operation waiting on it ends",
        "the window goes with a paste on its way into it that its harness took and its record shows: the record is read (`record`) and the paste confirmed, where Node gave it back to its queue to be pasted again into the conversation that held it; and the Close comes while the session's window holds T-2's brief, read as the window opened and not confirmed yet: the window closed with its project, so its record is read and the brief, which it shows, is confirmed, and T-2 pauses with the Close (T-1076), where Node failed the brief and T-2 and told the chief (`@zeus-amber-pine's window closed`), as the alpha.1 release check saw a Devin worker's task fail at a Close; and the chief accepts T-1 before it gives the follow-up of T-1 (`--after`), which waits for T-1 to be accepted as a follow-up of a task at work does (T-1118), where Node's went into the window at once",
    ),
    (
        "gives the new chief its handoff again when its first window closes before showing it",
        CHIEF_FIRST_READ,
    ),
    (
        "notices a chief window that exits before its open is answered",
        CHIEF_FIRST_READ,
    ),
    (
        "replaces a handoff still on its way, and Resume of a closed project brings the chief back with the handoff it had not shown",
        CHIEF_FIRST_READ_AND_GIVEN_BACK_AFTER_THE_CLOSE,
    ),
    (
        "answers New project, Switch chief, Resume and a session’s Open once the ledger has the change; the window opens after",
        CHIEF_FIRST_TAKEN,
    ),
    (
        "closes a window only once the paste its harness is taking is over, and that message goes again",
        "the human closes the project as the chief's harness takes a paste, which its record shows: the window closes once the harness has taken it, and the paste is confirmed (the name is Node's, which sent it again), where Node gave it back to its queue",
    ),
    ("retries a delivery whose arrival never shows in the harness record", READ_ONCE_MORE),
    ("pastes again, once its arrival window passes, when one more Enter did not bring it", READ_ONCE_MORE),
    ("tries an uncertain handover again once its arrival window passes with no sign of it", READ_ONCE_MORE),
    ("waits on a message a harness queued itself, and re-sends only a paste the record never showed", READ_ONCE_MORE),
    (
        "first asks the chief where things stand, when the human wants that, and switches once it has answered",
        "the note that asks the chief where things stand is written only when the engine pastes it, with the chief at rest, so no `cf inbox read` in the chief's turn can receive it and let the switch go without its answer (T-351): its `message.sent` comes in the pass after the switch was asked, where Node wrote the note when the switch was asked",
    ),
    (
        "never gives the new chief the note that asked the old one where things stand",
        "the note that asks the chief where things stand is written only when the engine pastes it, with the chief at rest, so no `cf inbox read` in the chief's turn can receive it and let the switch go without its answer (T-351): its `message.sent` comes in the pass after the switch was asked, where Node wrote the note when the switch was asked",
    ),
    (
        "hands nothing to an old chief whose switch waited for its turn's end once its project is deleted, nor switches a project created meanwhile",
        "the note that asks the chief where things stand is written only when the engine pastes it, with the chief at rest, so no `cf inbox read` in the chief's turn can receive it and let the switch go without its answer (T-351): its `message.sent` comes in the pass after the switch was asked, where Node wrote the note when the switch was asked",
    ),
    (
        "begins the preparation of every launch of a pass before it writes the failure of the first",
        ACCEPT_AND_NO_CAUSE,
    ),
    (
        "fails what was given to a member on it by name, and its requester hears why",
        ACCEPT_AND_NO_CAUSE,
    ),
    (
        "tells the human once when a task they gave fails",
        ACCEPT_IN_THE_FAIL_NOTE,
    ),
    (
        "fails the task when the worker window cannot open",
        ACCEPT_AND_NO_CAUSE,
    ),
    (
        "forgets the files a launch wrote when its window never opens: refused by the host, or its adapter failed",
        ACCEPT_AND_NO_CAUSE,
    ),
    (
        "a chief whose launch keeps failing: its handoff waits, no other is written, it is tried ever more slowly, and the human hears once",
        NO_CAUSE_QUOTED,
    ),
    (
        "keeps what was queued for a first chief whose window does not open",
        "a failed project Resume also puts the reason on the chief's closed-window activity; the failure is still withheld",
    ),
    (
        "tells nobody of a launch that failed once its project was deleted, not a project created meanwhile",
        NO_CAUSE_QUOTED,
    ),
];

/// The variable that asks for the departures to be recorded again, which `npm
/// run departures` sets.
const RERECORD: &str = "CF_RERECORD_DEPARTED";

/// Holds a closed test to the Node trace of the test named `name` in `suites`,
/// or, if the engine departs from Node's in it, to the trace of its own.
pub fn held_to(closed: Closed, suites: &[&str], name: &str) {
    // The paced mode's gate looks and asks the pane host where Node's never did: what such
    // a case holds is its own assertions (`cf_engine::testing::PACED_VARIABLE`).
    if cf_engine::testing::paced_mode() {
        return;
    }
    let key = (
        suites.iter().map(|suite| (*suite).to_owned()).collect(),
        name.to_owned(),
    );
    let node = TRACES.get(&key).unwrap_or_else(|| {
        panic!("no Node trace of {suites:?} › {name}: the traces are fixed recordings (tests/traces/README.md)")
    });
    let Some((_, departure)) = DEPARTED.iter().find(|(departed, _)| *departed == name) else {
        if let Some(difference) = first_difference(&closed, &node.trace, name) {
            panic!("{difference}");
        }
        return;
    };
    if Env::from_process().text(RERECORD).is_some() {
        return rerecord(&closed, node);
    }
    let kept = DEPARTURES
        .get(&key)
        .unwrap_or_else(|| panic!("{name}: no trace of its departure: npm run departures"));
    if let Some(difference) = first_difference(&closed, &kept.trace, name) {
        panic!("{difference}");
    }
    assert!(
        first_difference(&closed, &node.trace, name).is_some(),
        "{name}: the engine does what Node's trace has again (it departed: {departure}): \
         take it off DEPARTED and delete its departure"
    );
}

/// Where the test's effects or the database it left first differ from
/// `trace`'s, or none when they are the same.
fn first_difference(closed: &Closed, trace: &Value, name: &str) -> Option<String> {
    // The mark of a project that comes back by itself is Node's alone.
    let mut recorded = trace["events"].clone();
    hold_apart_the_resume_mark(&mut recorded);
    let node = projected(recorded.as_array().expect("its events"));
    let rust = projected(&logged(closed));
    if INTERLEAVED.contains(&name) {
        if let Some(difference) = lanes::first_difference(&node, &rust) {
            return Some(format!("{name}: the engine's effects differ {difference}"));
        }
    } else if let Some(at) =
        (0..node.len().max(rust.len())).find(|&at| node.get(at) != rust.get(at))
    {
        let around = |events: &[Value]| {
            events[at.saturating_sub(3)..(at + 3).min(events.len())]
                .iter()
                .map(|event| format!("    {event}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        return Some(format!(
            "{name}: the engine's effects differ at {at}\n  node:\n{}\n  rust:\n{}",
            around(&node),
            around(&rust)
        ));
    }
    let left = dump(&closed.file, closed.dir.path());
    // What Node's ledger never writes is held apart on both sides, so a
    // recording made before the migration and one made after it are the same.
    let held = trace["finals"]
        .as_array()
        .and_then(|finals| finals.last())
        .cloned()
        .map(|mut held| {
            if let Value::Object(tables) = &mut held {
                hold_apart_what_node_never_writes(tables);
                hold_apart_the_resume_mark_in_tables(tables);
            }
            held
        });
    let held = held.as_ref();
    (Some(&left) != held).then(|| {
        let table = left
            .as_object()
            .into_iter()
            .flatten()
            .find(|(table, rows)| held.and_then(|held| held.get(table.as_str())) != Some(*rows));
        let words = table.map_or_else(String::new, |(table, rows)| {
            format!(
                " in {table}:\n  engine: {rows}\n  trace: {}",
                held.and_then(|held| held.get(table.as_str()))
                    .map_or_else(|| "none".to_owned(), ToString::to_string)
            )
        });
        format!("{name}: the database the engine left differs{words}")
    })
}

/// What the engine did at its seams in a closed test, as Node's trace says
/// it: the stop a pause counted is in the ledger's event, and Node's never
/// says it.
fn logged(closed: &Closed) -> Vec<Value> {
    let mut logged = closed.events.clone();
    for line in &mut logged {
        if let Some(event) = line.get_mut("event") {
            hold_apart_what_node_never_logs(std::slice::from_mut(event));
        }
    }
    logged
}

/// Writes the trace of a departed test from this run of the engine, in the
/// shape of Node's: its `test`, what the engine did at its seams, and the
/// database it left.
fn rerecord(closed: &Closed, node: &Recorded) {
    let trace = json!({
        "test": node.trace["test"],
        "events": logged(closed),
        "finals": [dump(&closed.file, closed.dir.path())],
    });
    let mut gzip = GzEncoder::new(Vec::new(), Compression::best());
    gzip.write_all(trace.to_string().as_bytes())
        .expect("the trace gzipped");
    let departures = folder("departures");
    fs::create_dir_all(&departures).expect("the departures' folder");
    fs::write(
        departures.join(&node.file),
        gzip.finish().expect("the trace gzipped"),
    )
    .expect("the departure written");
}

/// What a trace's events are the engine's behaviour, as both sides write it.
fn projected(events: &[Value]) -> Vec<Value> {
    events.iter().filter_map(project).map(defined).collect()
}

fn project(event: &Value) -> Option<Value> {
    if let Some(op) = event.get("op") {
        let mut kept = Map::new();
        kept.insert("op".to_owned(), op.clone());
        if let Some(answer) = event.get("answer") {
            let mut answer = answer.clone();
            hold_apart_what_members_run_on(&mut answer);
            kept.insert("answer".to_owned(), answer);
        }
        if let Some(threw) = event.get("threw") {
            kept.insert("threw".to_owned(), said(threw));
        }
        return Some(Value::Object(kept));
    }
    let seam = event["seam"].as_str()?;
    let method = event.get("method").and_then(Value::as_str);
    let args = &event["args"];
    match seam {
        "event" => Some(json!({ "event": event["event"] })),
        "host" => Some(host_call(method, args, &event["answer"])),
        "credentials" => match method {
            Some("issue") => Some(json!({
                "issue": event["answer"],
                "participant": args[0]["participant"]["id"],
                "handle": args[0]["participant"]["handle"],
                "project": args[0]["project"]["id"],
            })),
            _ => (!args[0].is_null()).then(|| json!({ "revoke": args[0] })),
        },
        "launchFiles" => (!args[0].is_null()).then(|| json!({ "forget": args[0] })),
        "trace" => Some(match method {
            Some("forget") => json!({ "trace forgets": args[0] }),
            _ => json!({ "trace": args[0] }),
        }),
        "log" => Some(json!({ "log": args[0], "cause": said(&args[1]) })),
        adapter if adapter.starts_with("adapter:") => Some(adapter_call(adapter, method, &args[0])),
        _ => None,
    }
}

/// A call of the pane host as both sides write it. N17 (T-2164): a delivery's decisions on the
/// input box are made on a look, the `pane.snapshot` that asks for the screen's last lines and
/// answers them with the name of what they show (`seen`) and the count of the human's keys; and
/// an Enter that is not a paste's first is `pane.enter`, checked again at the host with the look
/// it was licensed by. The Node traces hold neither, so the projection reads the first as the
/// snapshot it is, and the second as the `pane.input` of the Enter it replaces.
fn host_call(method: Option<&str>, args: &Value, answer: &Value) -> Value {
    let (mut args, mut answer) = (args.clone(), answer.clone());
    match args[0].as_str() {
        Some("pane.snapshot") => {
            if let Some(body) = args[1].as_object_mut() {
                body.shift_remove("bottom");
            }
            if let Some(answer) = answer.as_object_mut() {
                for looked in ["bottom", "typed", "seen", "outputCaughtUp"] {
                    answer.shift_remove(looked);
                }
            }
        }
        Some("pane.enter") => {
            let body =
                json!({ "id": args[1]["id"], "generation": args[1]["generation"], "bytes": [13] });
            args = json!(["pane.input", body]);
        }
        Some("pane.write_paste") => {
            if let Some(body) = args[1].as_object_mut() {
                for looked in ["at", "typed", "clearFirst"] {
                    body.shift_remove(looked);
                }
            }
        }
        _ => {}
    }
    json!({ "host": method, "args": args, "answer": answer })
}

/// What a participant of an answer runs on, held apart on both sides: Node's member named
/// the ready-made agent it ran on, this engine's names its model, its effort and its
/// model's name (harness-models); what a launch runs on is held by the launch's own
/// settings. A chief's model, which the recordings were moved to (CHF-09), is compared.
fn hold_apart_what_members_run_on(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            if fields.contains_key("handle") && fields.contains_key("role") {
                for key in ["agent", "effort", "modelName"] {
                    fields.shift_remove(key);
                }
                if fields.get("role") != Some(&json!("chief")) {
                    fields.shift_remove("model");
                }
            }
            fields.values_mut().for_each(hold_apart_what_members_run_on);
        }
        Value::Array(items) => items.iter_mut().for_each(hold_apart_what_members_run_on),
        _ => {}
    }
}

/// An adapter's call by what names it; a launch with what it was given.
fn adapter_call(adapter: &str, method: Option<&str>, given: &Value) -> Value {
    let launch = given.get("launchId").or_else(|| {
        given
            .get("launch")
            .and_then(|launch| launch.get("launchId"))
    });
    let mut named = Map::new();
    named.insert("adapter".to_owned(), json!(adapter));
    named.insert("method".to_owned(), json!(method));
    for (key, value) in [
        ("launch", launch),
        ("message", given.get("message")),
        ("text", given.get("text")),
        ("resume", given.get("resume")),
        (
            "session",
            given
                .get("conversation")
                .and_then(|conversation| conversation.get("nativeSession")),
        ),
    ] {
        if let Some(value) = value {
            named.insert(key.to_owned(), value.clone());
        }
    }
    // The pane a window is asked about or given a message in: the window's own.
    if matches!(method, Some("ready" | "deliver")) {
        named.insert("pane".to_owned(), given["pane"].clone());
    }
    if method == Some("prepare") {
        named.insert("handle".to_owned(), given["participant"]["handle"].clone());
        named.insert("project".to_owned(), given["project"]["id"].clone());
        for key in ["role", "directory", "instructions"] {
            named.insert(key.to_owned(), given[key].clone());
        }
        named.insert("agent".to_owned(), settings(&given["agent"]));
    }
    Value::Object(named)
}

/// A saved agent as the adapters read it: its model, effort, thinking and
/// whether it is an image agent; none for a chief from before every chief
/// had one.
fn settings(agent: &Value) -> Value {
    if agent.is_null() {
        return Value::Null;
    }
    let read = |key: &str| match &agent[key] {
        Value::Object(tagged) if tagged.contains_key("$undefined") => Value::Null,
        value => value.clone(),
    };
    json!({
        "model": read("model"),
        "effort": read("effort"),
        "thinking": read("thinking"),
        "designer": agent["designer"] == json!(true),
    })
}

/// A failure by its words: JavaScript logged an `Error`, Rust its message.
fn said(cause: &Value) -> Value {
    cause
        .get("$error")
        .and_then(|error| error.get("message"))
        .unwrap_or(cause)
        .clone()
}

/// `value` with each field JavaScript held `undefined` left out.
fn defined(value: Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.into_iter().map(defined).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .filter(|(_, item)| *item != json!({ "$undefined": true }))
                .map(|(key, item)| (key, defined(item)))
                .collect(),
        ),
        other => other,
    }
}

/// The database `file` holds, as the Node recorder dumped its own: each
/// table by name, its columns, and its rows in rowid order, each value as
/// SQLite quotes it; `folder` written «dir».
fn dump(file: &Path, folder: &Path) -> Value {
    let db = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .expect("the ledger's file");
    let mut tables = Map::new();
    let names: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .expect("the tables")
        .query_map([], |row| row.get(0))
        .expect("the tables read")
        .collect::<Result<_, _>>()
        .expect("each table");
    for name in names {
        let columns: Vec<String> = db
            .prepare(&format!("PRAGMA table_info(\"{name}\")"))
            .expect("the columns")
            .query_map([], |row| row.get(1))
            .expect("the columns read")
            .collect::<Result<_, _>>()
            .expect("each column");
        let quoted: Vec<String> = columns
            .iter()
            .map(|column| format!("quote(\"{column}\")"))
            .collect();
        let rows: Vec<Value> = db
            .prepare(&format!(
                "SELECT {} FROM \"{name}\" ORDER BY rowid",
                quoted.join(", ")
            ))
            .expect("the rows")
            .query_map([], |row| {
                (0..columns.len())
                    .map(|at| row.get::<_, String>(at).map(Value::String))
                    .collect::<Result<Vec<_>, _>>()
                    .map(Value::Array)
            })
            .expect("the rows read")
            .collect::<Result<_, _>>()
            .expect("each row");
        tables.insert(name, json!({ "columns": columns, "rows": rows }));
    }
    hold_apart_what_node_never_writes(&mut tables);
    hold_apart_the_resume_mark_in_tables(&mut tables);
    let text = Value::Object(tables).to_string();
    let folder = serde_json::to_string(&folder.to_string_lossy()).expect("the folder as JSON");
    serde_json::from_str(&text.replace(&folder[1..folder.len() - 1], "«dir»"))
        .expect("the dump read again")
}

#[test]
fn a_field_javascript_held_undefined_is_absent_and_a_failure_is_its_words() {
    let node = [
        json!({ "seam": "host", "method": "open", "args": [{ "id": "p1-chief" }], "answer": { "ok": true, "pid": { "$undefined": true } } }),
        json!({ "seam": "log", "method": "error", "args": ["a launch failed", { "$error": { "name": "Error", "code": null, "status": null, "message": "refused" } }] }),
    ];
    let rust = [
        json!({ "seam": "host", "method": "open", "args": [{ "id": "p1-chief" }], "answer": { "ok": true } }),
        json!({ "seam": "log", "method": "error", "args": ["a launch failed", "refused"] }),
    ];
    assert_eq!(projected(&node), projected(&rust));
    let kept = [
        json!({ "seam": "host", "method": "open", "args": [{ "id": "p1-chief" }], "answer": { "ok": true, "pid": 4242 } }),
    ];
    assert_ne!(projected(&kept), projected(&rust), "a pid is kept");
}

#[test]
fn a_launch_is_held_with_what_it_was_given() {
    let node = json!({ "seam": "adapter:claude-code", "method": "prepare", "args": [{
        "launchId": "l", "participant": { "id": 2, "handle": "chief", "createdAt": "then" },
        "role": "chief", "project": { "id": 1, "name": "app" }, "directory": "/work/app",
        "resume": null, "message": null,
        "agent": { "id": "apollo", "model": "claude-opus-5", "profile": { "modelKey": "claude-opus-5" } },
        "instructions": "instructions for chief",
    }] });
    let rust = json!({ "seam": "adapter:claude-code", "method": "prepare", "args": [{
        "launchId": "l", "participant": { "handle": "chief" }, "role": "chief",
        "project": { "id": 1 }, "directory": "/work/app", "resume": null, "message": null,
        "agent": { "model": "claude-opus-5", "effort": null, "thinking": null, "designer": false },
        "instructions": "instructions for chief",
    }] });
    assert_eq!(
        projected(std::slice::from_ref(&node)),
        projected(std::slice::from_ref(&rust))
    );
    let mut other = rust.clone();
    other["args"][0]["agent"]["model"] = json!("gpt-6-astra");
    assert_ne!(
        projected(std::slice::from_ref(&node)),
        projected(std::slice::from_ref(&other)),
        "the model is held"
    );
    let mut other = rust.clone();
    other["args"][0]["project"]["id"] = json!(2);
    assert_ne!(
        projected(std::slice::from_ref(&node)),
        projected(std::slice::from_ref(&other)),
        "the project is held"
    );
    let mut other = rust;
    other["args"][0]["instructions"] = json!("instructions for worker");
    assert_ne!(
        projected(std::slice::from_ref(&node)),
        projected(std::slice::from_ref(&other)),
        "the role text is held"
    );
}

#[test]
fn a_lookup_and_a_ledger_call_are_no_behaviour_and_a_revoke_of_nothing_is_none() {
    let events = [
        json!({ "op": "pass", "args": [] }),
        json!({ "seam": "roster", "args": ["zeus"], "answer": {} }),
        json!({ "seam": "ledger", "method": "project", "args": [1], "answer": null }),
        json!({ "seam": "credentials", "method": "revoke", "args": [null] }),
        json!({ "seam": "credentials", "method": "revoke", "args": ["token-zeus"] }),
        json!({ "seam": "launchFiles", "method": "forget", "args": [null] }),
        json!({ "seam": "adapter:codex", "method": "observe", "args": [{ "launch": { "launchId": "l" }, "host": "$host" }] }),
        json!({ "seam": "trace", "method": "forget", "args": [1], "answer": 1 }),
    ];
    assert_eq!(
        projected(&events),
        [
            json!({ "op": "pass" }),
            json!({ "revoke": "token-zeus" }),
            json!({ "adapter": "adapter:codex", "method": "observe", "launch": "l" }),
            json!({ "trace forgets": 1 }),
        ]
    );
}
