//! Pause notes: what ConsensFlow tells a task's requester when it pauses the
//! task because its window went away. The tasks that stall together are told
//! in one note: the first stall of a pass queues it, and the others join it.
//!
//! It is a `note` like any other of ConsensFlow's own, told by its words
//! ([`read`]), which are written here and nowhere else: a kind of its own
//! would be a migration, and the schema is held byte for byte by Node's. A
//! note names its tasks, and while it is queued they come and go. One that is
//! resumed or cancelled leaves it ([`leave_pause_notes`]), and a note with
//! none left is withdrawn. A note already pasted into a window has been read,
//! and stays as it was. The same goes for the other notes of a task's wait that
//! ConsensFlow writes (a hold's, a release's, that it waits for a free member):
//! they go when the task moves on, whichever way it does.
//!
//! But for a warning: a pause whose words say that its window's program could
//! not be ended and may still run ([`MAY_STILL_RUN`]), or that its window closed
//! with no proof its program was gone ([`NOT_PROVEN_GONE`]), warns of a program
//! that outlives the pause, and whoever is told next opens a window beside it. When
//! its note goes, the warning stays, in a note of its own. A note already on its
//! way runs its course whatever its tasks do meanwhile (a cancel, a resume, a
//! release, a reassignment), and only one that does not arrive says its warning
//! again ([`withdrawn_on_its_way`]).
//!
//! A follow-up that cannot go on in the conversation of the task it follows is held
//! for the chief's word, paused (`hold_for_context`), and its note is one of these
//! ([`note_held_for_context`]), with a way on of its own: rewrite the brief if it counts on the
//! window before, then send the task on. It is read, withdrawn when the task moves
//! on, and its warning kept, as every other.

use cf_proto::ledger::MessageView;
use rusqlite::params;
use serde_json::json;

use super::holds::goes_on;
use super::paused_answers::{keep_moved, prefixes as answer_prefixes};
use super::told::keep_waiting;
use crate::model::LedgerError;
use crate::queue::{send, withdraw, Sent};
use crate::store::Store;
use crate::views::TaskRow;

/// What a pause note says of a task: its number, why it stopped, and the way on.
#[derive(Debug, PartialEq)]
struct Paused {
    number: i64,
    because: String,
    way: Way,
}

/// The way on a pause note gives.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Way {
    /// Resume the task: its window comes back on its conversation.
    Resume,
    /// The member's harness is one this build opens no window on, so that no resume
    /// brings its window back.
    Gone,
    /// The task is held for the chief's word: it was not given to a window of its own,
    /// which would not remember the window before.
    Held,
}

impl Way {
    /// The way of a stall: its member's harness is gone or it is not.
    fn of_stall(harness_gone: bool) -> Self {
        if harness_gone {
            Way::Gone
        } else {
            Way::Resume
        }
    }
}

/// What the words of a pause say of a window's program the pane host could not
/// end, after naming the program: the engine writes them into the pause, and a
/// pause that says them is one whose warning stays when its note goes.
pub const MAY_STILL_RUN: &str = "could not be ended and may still run";

/// What the words of a hold say of the window before, whose conversation a follow-up
/// would have gone on in: it closed and the host did not prove its program gone, which
/// may still write there. A pause that says them is one whose warning stays when its
/// note goes, as for [`MAY_STILL_RUN`].
pub const NOT_PROVEN_GONE: &str = "closed with no proof its program was gone";

/// Whether the words of a pause warn of a program that outlives it.
fn warns(because: &str) -> bool {
    because.contains(MAY_STILL_RUN) || because.contains(NOT_PROVEN_GONE)
}

/// What follows the one task a note names.
const ONE_TAIL: &str = "; its window comes back on its own conversation.";

/// The last line of a note that names several.
const MANY_TAIL: &str = "Each window comes back on its own conversation.";

/// How a note says that a task is paused, and the way on: its resume, or, where its
/// member's harness is gone, to cancel it and add it again for another member, or to
/// finish it.
fn clause(paused: &Paused) -> String {
    format!(
        "T-{0} is paused: {1}. {2}",
        paused.number,
        paused.because,
        way_on(paused.number, paused.way)
    )
}

/// The way on a note gives for T-`number`, after why it stopped.
fn way_on(number: i64, way: Way) -> String {
    match way {
        Way::Gone => format!(
            "Its member runs on a harness whose windows ConsensFlow cannot open: cancel it with cf task cancel T-{number} and add it again with cf task add once a member on another harness is on the staff, or finish it with cf task finish T-{number}"
        ),
        Way::Resume => format!("Resume it with: cf task resume T-{number} \"…\""),
        Way::Held => format!(
            "It does not go on in that conversation, and a window of its own would not remember it: if its brief counts on that, rewrite it with cf task edit T-{number} \"…\" first, then send it to a window of its own with: cf task resume T-{number} \"…\", or cancel it"
        ),
    }
}

/// The words of a note naming `paused`: a sentence for one task, a line each
/// for several, in the order given, and a last line for the windows that come
/// back where any does.
fn render(paused: &[Paused]) -> String {
    match paused {
        [one] if one.way == Way::Resume => format!("{}{ONE_TAIL}", clause(one)),
        [one] => format!("{}.", clause(one)),
        many => {
            let mut lines: Vec<String> = many.iter().map(clause).collect();
            if many.iter().any(|paused| paused.way == Way::Resume) {
                lines.push(MANY_TAIL.to_owned());
            }
            lines.join("\n")
        }
    }
}

/// The tasks a note names, or none when it is no pause note. Only the words
/// [`render`] writes are read, so no other note is taken for one.
fn read(body: &str) -> Option<Vec<Paused>> {
    let one = |text: Option<&str>| text.and_then(read_clause).map(|paused| vec![paused]);
    let lines = body
        .strip_suffix(MANY_TAIL)
        .and_then(|lines| lines.strip_suffix('\n'))
        .unwrap_or(body);
    let many = lines
        .split('\n')
        .map(read_clause)
        .collect::<Option<Vec<_>>>();
    [
        one(body.strip_suffix(ONE_TAIL)),
        one(body.strip_suffix('.')),
        many,
    ]
    .into_iter()
    .flatten()
    .find(|paused| render(paused) == body)
}

/// The task a [`clause`] names.
fn read_clause(text: &str) -> Option<Paused> {
    let (number, rest) = text.strip_prefix("T-")?.split_once(" is paused: ")?;
    let number: i64 = number.parse().ok()?;
    [Way::Resume, Way::Gone, Way::Held]
        .into_iter()
        .find_map(|way| {
            let because = rest.strip_suffix(&format!(". {}", way_on(number, way)))?;
            Some(Paused {
                number,
                because: because.to_owned(),
                way,
            })
        })
}

/// Tells `to` that T-`number` is paused and why: a note of the task alone,
/// as ConsensFlow's note of a stall always was, which the other stalls of its
/// pass join.
pub(crate) fn note_pause(
    store: &mut Store,
    project_id: i64,
    to: &str,
    number: i64,
    because: &str,
    harness_gone: bool,
) -> Result<MessageView, LedgerError> {
    tell_paused(
        store,
        project_id,
        to,
        number,
        because,
        Way::of_stall(harness_gone),
    )
}

/// Tells `to` that T-`number` is held for the chief's word, and why: the pause note of a
/// follow-up that was not given a window of its own ([`Way::Held`]).
pub(crate) fn note_held_for_context(
    store: &mut Store,
    project_id: i64,
    to: &str,
    number: i64,
    because: &str,
) -> Result<MessageView, LedgerError> {
    tell_paused(store, project_id, to, number, because, Way::Held)
}

/// The note of a task paused, with the way on it gives.
fn tell_paused(
    store: &mut Store,
    project_id: i64,
    to: &str,
    number: i64,
    because: &str,
    way: Way,
) -> Result<MessageView, LedgerError> {
    let body = render(&[Paused {
        number,
        because: because.to_owned(),
        way,
    }]);
    send(
        store,
        project_id,
        &Sent {
            to,
            body: &body,
            task: Some(number),
            kind: "note",
            ..Sent::default()
        },
    )
}

/// Adds T-`number` to the pause note `id`, whose words then name it as they
/// name the others. None when the note cannot take it: it is no longer queued
/// (its reader has it, or it was withdrawn) or it is no pause note, and the
/// caller tells with a note of its own. A task the note names already stays
/// as it is.
pub(crate) fn join_pause_note(
    store: &mut Store,
    id: i64,
    number: i64,
    because: &str,
    harness_gone: bool,
) -> Result<Option<MessageView>, LedgerError> {
    store.write(|store| {
        let Some(note) = store
            .message(id)?
            .filter(|note| note.kind == "note" && note.sender.is_none() && note.state == "queued")
        else {
            return Ok(None);
        };
        let Some(mut paused) = read(&note.body) else {
            return Ok(None);
        };
        if paused.iter().all(|named| named.number != number) {
            paused.push(Paused {
                number,
                because: because.to_owned(),
                way: Way::of_stall(harness_gone),
            });
            paused.sort_by_key(|named| named.number);
            set(store, id, note.project_id, &paused)?;
        }
        store.message(id)
    })
}

/// ConsensFlow paused T-`number` as its window went away (`because`): its requester
/// is told in a note of the pause, `join` (the note of the stalls before it in the
/// same burst) where that can take it, or one of its own; and the words told to its
/// window that wait for it still are named in it, as waiting for the resume, `why`
/// said once ([`keep_waiting`]), but `except` (what the give-up that closed the
/// window settles itself, and names as it does): the teller is never left to think
/// they went in, however the window went (the chief, T-77). The note, and the words
/// named, for the engine to tell the human of.
#[allow(clippy::too_many_arguments)]
pub(crate) fn note_stall(
    store: &mut Store,
    project_id: i64,
    number: i64,
    because: &str,
    why: &str,
    harness_gone: bool,
    join: Option<i64>,
    except: Option<i64>,
) -> Result<(MessageView, Vec<MessageView>), LedgerError> {
    store.write(|store| {
        let joined = match join {
            Some(id) => join_pause_note(store, id, number, because, harness_gone)?,
            None => None,
        };
        let note = match joined {
            Some(note) => note,
            None => {
                let task = store.task_row(project_id, number)?;
                let requester = store.participant_row(task.requester_id)?.handle;
                note_pause(store, project_id, &requester, number, because, harness_gone)?
            }
        };
        let kept = keep_waiting(store, project_id, number, why, except)?;
        Ok((note, kept))
    })
}

/// What a pause note says, after why its task stopped, of the words told to the
/// task's window that are kept for its resume (`told.rs`): their ids.
const KEPT: &str = "; the words told its window wait for the resume: ";

/// What it says of the words told to the window that are held for the human still
/// (`gated`): they wait for the human's word, and then for the resume.
const HELD: &str = "; the words told its window wait for the human, then the resume: ";

/// What a note says of the same words where the task's member runs on a harness whose
/// windows ConsensFlow cannot open (`harness_gone`): no resume brings the window, so
/// they reach nothing, and are dropped with the task if it is cancelled.
const KEPT_GONE: &str =
    "; the words told its window cannot reach it, and go with the task if it is cancelled: ";

/// And of those held for the human, where the harness is gone.
const HELD_GONE: &str = "; the words told its window wait for the human, then cannot reach it, and go with the task if it is cancelled: ";

/// The ids `clause` names in `rest`, the clauses after why a task stopped: none
/// where it is not there.
fn named_in(rest: &str, clause: &str) -> Vec<i64> {
    let Some(at) = rest.find(clause) else {
        return Vec::new();
    };
    rest[at + clause.len()..]
        .split(';')
        .next()
        .unwrap_or_default()
        .split(", ")
        .filter_map(|named| named.strip_prefix("m-")?.parse().ok())
        .collect()
}

/// What `because` says once told words `id`, kept for the resume (`why`, on one
/// line, so a note of several tasks still reads back), are named in it: the why
/// and the words, the why said once (a `because` that says it already, or that
/// names words already, is not told it again), and the words in the order they
/// were told. Words `held` for the human are named apart, as waiting for the
/// human first. Where the task's harness is gone (`harness_gone`) no resume is
/// named: the words reach nothing.
fn with_kept(because: &str, id: i64, why: &str, held: bool, harness_gone: bool) -> String {
    let (kept_words, held_words) = if harness_gone {
        (KEPT_GONE, HELD_GONE)
    } else {
        (KEPT, HELD)
    };
    let why = why.lines().collect::<Vec<_>>().join(" ");
    let at = [because.find(kept_words), because.find(held_words)]
        .into_iter()
        .flatten()
        .min();
    let (head, rest) = at.map_or((because, ""), |at| because.split_at(at));
    let (mut kept, mut waiting) = (named_in(rest, kept_words), named_in(rest, held_words));
    let mut head = head.to_owned();
    if kept.is_empty() && waiting.is_empty() && !head.contains(&why) {
        head = format!("{head}: {why}");
    }
    let list = if held { &mut waiting } else { &mut kept };
    if !list.contains(&id) {
        list.push(id);
        list.sort_unstable();
    }
    let ids = |ids: &[i64]| {
        ids.iter()
            .map(|id| format!("m-{id}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for (clause, named) in [(kept_words, &kept), (held_words, &waiting)] {
        if !named.is_empty() {
            head = format!("{head}{clause}{}", ids(named));
        }
    }
    head
}

/// Told words `message`, kept for `task`'s resume as their paste failed (`why`):
/// its requester hears why, and which words wait, once. In the note that says the
/// task is paused, while that is queued (ConsensFlow paused the task as its window
/// closed: a window given up as unfit for work); otherwise in a note of its own
/// about the task (that note given already, or a pause of the human's, which
/// writes none). Main told the human only, that the words "did not reach" the
/// window; they reach it at the resume. Words held for the human (`gated`) wait
/// for the human's word first, and are said to. Where the pause note says the task's
/// member runs on a harness whose windows ConsensFlow cannot open (`harness_gone`) they
/// wait for no resume: they reach nothing, and go with the task if it is cancelled.
pub(crate) fn tell_kept(
    store: &mut Store,
    task: &TaskRow,
    message: &MessageView,
    why: &str,
) -> Result<(), LedgerError> {
    let held = message.state == "gated";
    let queued = store
        .db
        .prepare(
            "SELECT id, body FROM message
       WHERE project_id = ? AND recipient_id = ? AND sender_id IS NULL AND kind = 'note'
         AND state = 'queued' AND (task_id = ? OR task_id IS NULL) ORDER BY id DESC",
        )?
        .query_map(
            params![task.project_id, task.requester_id, task.id],
            |row| Ok((row.get::<_, i64>("id")?, row.get::<_, String>("body")?)),
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, body) in queued {
        let Some(mut paused) = read(&body) else {
            continue;
        };
        let Some(named) = paused.iter_mut().find(|named| named.number == task.number) else {
            continue;
        };
        named.because = with_kept(
            &named.because,
            message.id,
            why,
            held,
            named.way == Way::Gone,
        );
        return set(store, id, task.project_id, &paused);
    }
    let requester = store.participant_row(task.requester_id)?.handle;
    let waits = if held {
        format!("waits for the human, then T-{}'s resume", task.number)
    } else {
        format!("waits for T-{}'s resume", task.number)
    };
    let body = format!(
        "m-{0}, what @{1} told T-{2}'s window, {waits}: {why}.",
        message.id,
        message.sender.as_deref().unwrap_or("null"),
        task.number
    );
    send(
        store,
        task.project_id,
        &Sent {
            to: &requester,
            body: &body,
            task: Some(task.number),
            kind: "note",
            ..Sent::default()
        },
    )?;
    Ok(())
}

/// Where a task goes as it leaves a wait: on (resumed, taken back to the board, taken by a
/// member), or it stays paused, as a window that holds several tasks leaves one at a Resume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Afterwards {
    MovesOn,
    StaysPaused,
}

/// A task that no longer waits (it was resumed, called off, taken back to the
/// board, or taken by a member) is told no more. What its requester was told
/// of it and has not been given yet is withdrawn, if it was told of the task
/// alone, or loses the task if it was told of several. What it was given
/// stays. Only ConsensFlow's own notes, still queued, are looked at: whatever
/// else was said of the task is not about its wait. A pause that said its
/// window's program may still run is said again, as what came before (`why`),
/// in a note of its own that no wait of the task's takes back.
pub(crate) fn leave_pause_notes(
    store: &mut Store,
    task: &TaskRow,
    why: &str,
    afterwards: Afterwards,
) -> Result<(), LedgerError> {
    let reason = format!("T-{} {why}", task.number);
    // The answer of a paused task's window is not a word of its wait: it is what the task's
    // window said, and it stays for whoever has not read it. Where the task moves on, in words
    // true of a task that has; where it stays paused, as it was (`paused_answers`).
    if afterwards == Afterwards::MovesOn {
        keep_moved(store, task)?;
    }
    let mut warnings: Vec<String> = Vec::new();
    let mut warn_of = |body: &str| warnings.extend(warning_in(body, task.number));
    // Whatever note of its own is queued for the requester about the task: a
    // stall's, a hold's, a refusal's, each says something about the pause. A
    // pause leaves what is queued for the task as it is, so one written
    // before the pause goes with the rest. All but the news that the task went
    // on after a hold: that corrects what its requester was given, and a pause
    // that comes after it does not take it back.
    let [paused, moved] = answer_prefixes(task.number);
    // A question's reminder says nothing of a pause, whichever task it is about: its
    // own wait decides whether it still goes (`waiting_questions`), and one a
    // project's Close held comes back with the Resume.
    // And the note of where the task fell (`T-n asked for …`): it says where it went, not why
    // it waits, so the pass that gives the task out does not take it back.
    let fell = format!("T-{} asked for ", task.number);
    // A gate withdrawal needs the requester's decision even after reassignment.
    let taken = format!("T-{} was taken back from @", task.number);
    let withdrawn: Vec<String> = store
        .db
        .prepare(
            "UPDATE message SET state = 'cancelled', reason = ?
       WHERE task_id = ? AND recipient_id = ? AND sender_id IS NULL AND kind = 'note'
         AND id NOT IN (SELECT message_id FROM question_reminder_sent)
         AND state = 'queued' AND body != ? AND substr(body, 1, length(?)) != ?
         AND substr(body, 1, length(?)) != ? AND substr(body, 1, length(?)) != ?
         AND NOT (substr(body, 1, length(?)) = ? AND instr(body, ' Withdrawn with it, still waiting for the human: ') > 0)
         RETURNING body",
        )?
        .query_map(
            params![
                reason,
                task.id,
                task.requester_id,
                goes_on(task.number),
                paused,
                paused,
                moved,
                moved,
                fell,
                fell,
                taken,
                taken
            ],
            |row| row.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?;
    for body in &withdrawn {
        warn_of(body);
    }
    let several = store
        .db
        .prepare(
            "SELECT id, body FROM message
       WHERE project_id = ? AND recipient_id = ? AND sender_id IS NULL AND kind = 'note'
         AND task_id IS NULL AND state = 'queued' ORDER BY id",
        )?
        .query_map(params![task.project_id, task.requester_id], |row| {
            Ok((row.get::<_, i64>("id")?, row.get::<_, String>("body")?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, body) in several {
        let Some(mut paused) = read(&body) else {
            continue;
        };
        let before = paused.len();
        paused.retain(|named| named.number != task.number);
        if paused.len() == before {
            continue;
        }
        warn_of(&body);
        if paused.is_empty() {
            withdraw(store, id, &reason)?;
        } else {
            set(store, id, task.project_id, &paused)?;
        }
    }
    say_again(store, task, why, warnings)
}

/// What a pause note says of task `number` that is a warning: that its window's
/// program may still run. None where the note does not name the task, or names it
/// with no such words.
fn warning_in(body: &str, number: i64) -> Option<String> {
    read(body)?
        .into_iter()
        .find(|paused| paused.number == number)
        .map(|paused| paused.because)
        .filter(|because| warns(because))
}

/// The warnings the pause notes of `task` alone still queued for its requester
/// say, for an operation that withdraws them before it leaves its pause notes
/// ([`leave_pause_notes`]): a cancel takes every message of its task back first
/// (both reviews of 2026-10-16, round 3).
pub(crate) fn warnings_queued(store: &Store, task: &TaskRow) -> Result<Vec<String>, LedgerError> {
    let bodies: Vec<String> = store
        .db
        .prepare(
            "SELECT body FROM message
             WHERE kind = 'note' AND sender_id IS NULL AND state = 'queued'
               AND recipient_id = ? AND task_id = ? ORDER BY id",
        )?
        .query_map(params![task.requester_id, task.id], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(bodies
        .iter()
        .filter_map(|body| warning_in(body, task.number))
        .collect())
}

/// The pause notes of `task` on their way to its requester (being pasted, or the
/// first message of its window's launch) that say a warning of it. A cancel of the
/// task leaves them on their way: the window may have one already, and only its
/// arrival says it was given. One that does not arrive says its warning again
/// ([`withdrawn_on_its_way`]): a warning a cancel withdraws is owed until a
/// delivery of it is known to have arrived (both reviews of 2026-10-16, round 5).
pub(crate) fn warnings_on_their_way(
    store: &Store,
    task: &TaskRow,
) -> Result<Vec<i64>, LedgerError> {
    let notes: Vec<(i64, String)> = store
        .db
        .prepare(
            "SELECT id, body FROM message
             WHERE kind = 'note' AND sender_id IS NULL AND state = 'delivering'
               AND recipient_id = ? AND task_id = ? ORDER BY id",
        )?
        .query_map(params![task.requester_id, task.id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(notes
        .into_iter()
        .filter(|(_, body)| warning_in(body, task.number).is_some())
        .map(|(id, _)| id)
        .collect())
}

/// `message`, on its way and not to arrive (it goes back to its queue, or is
/// given up), if it is a pause note naming a task that moved on while it was on
/// its way: one cancelled (a cancel leaves on their way the notes of its task
/// alone that say a warning, [`warnings_on_their_way`], and every note that names
/// others too), or resumed, taken back to the board or reassigned, which leave a
/// note on its way as it is. Each such task leaves the note, as it leaves a note
/// still queued, and a warning the note said of it is said again, in a note of its
/// own: the warning is owed until a delivery of it is known to have arrived, and
/// outlives the words of a pause that went stale, which would tell the requester
/// to resume a task that is paused no more (both reviews of 2026-10-16, rounds 6
/// and 7). What moved is what the log says moved since the note's delivery began
/// ([`moved_on_its_way`]), not the state a task is in now: a resume and another
/// pause leave it paused, the note's pause over and its words stale (both reviews
/// of 2026-10-17). A note with no task left is withdrawn, which this says; one
/// with tasks left names those, and goes back or is given up as any message
/// does. Nothing is written for any other message.
pub(crate) fn withdrawn_on_its_way(
    store: &mut Store,
    message: &MessageView,
) -> Result<bool, LedgerError> {
    if message.kind != "note" || message.sender.is_some() {
        return Ok(false);
    }
    let Some(paused) = read(&message.body) else {
        return Ok(false);
    };
    let mut left: Vec<Paused> = Vec::new();
    let mut gone: Vec<(TaskRow, String)> = Vec::new();
    for named in paused {
        let task = store.task_row(message.project_id, named.number)?;
        if task.state == "paused" && !moved_on_its_way(store, message, named.number)? {
            left.push(named);
        } else {
            gone.push((task, named.because));
        }
    }
    if gone.is_empty() {
        return Ok(false);
    }
    for (task, because) in &gone {
        if warns(because) {
            say_again(store, task, &moved_on(task), vec![because.clone()])?;
        }
    }
    if !left.is_empty() {
        set(store, message.id, message.project_id, &left)?;
        return Ok(false);
    }
    let numbers: Vec<String> = gone
        .iter()
        .map(|(task, _)| format!("T-{} {}", task.number, moved_on(task)))
        .collect();
    let reason = numbers.join(", ");
    withdraw(store, message.id, &reason)?;
    store.log(
        message.project_id,
        "delivery.cancelled",
        json!({ "message": message.id, "reason": reason }),
    )?;
    Ok(true)
}

/// Whether task `number` moved while `message` was on its way: a move of it is
/// logged after the message's last delivery began (a resume, a pause, a cancel,
/// a release, an assignment: `task.state`, `task.released`, `task.assigned`).
/// A note is begun only with tasks paused still: one that moved while it was
/// queued left it then (`leave_pause_notes`).
fn moved_on_its_way(
    store: &Store,
    message: &MessageView,
    number: i64,
) -> Result<bool, LedgerError> {
    Ok(store
        .db
        .prepare(
            "SELECT 1 FROM event e
             WHERE e.project_id = ?1
               AND e.kind IN ('task.state', 'task.released', 'task.assigned')
               AND CASE WHEN json_valid(e.data) THEN json_extract(e.data, '$.task') END = ?3
               AND e.id > (SELECT b.id FROM event b
                           WHERE b.project_id = ?1 AND b.kind = 'delivery.begun'
                             AND CASE WHEN json_valid(b.data)
                                      THEN json_extract(b.data, '$.message') END = ?2
                           ORDER BY b.id DESC LIMIT 1)",
        )?
        .exists(params![message.project_id, message.id, number])?)
}

/// What became of a task a pause note named that moved on, in the words its
/// requester is told of it ([`say_again`]), as the operations that moved it say
/// them when they leave a note still queued: the state it is in now, whichever
/// it is, failure and the end of its work included (Astra's review of
/// 2026-10-17: a task resumed, whose words were then given up, was said to be
/// resumed). Each state the schema has is said in words of its own
/// ([`moved_on_from`]); one it does not have is said as it is.
fn moved_on(task: &TaskRow) -> String {
    said_of(&task.state)
}

/// The words [`moved_on`] says of a task in `state`.
fn said_of(state: &str) -> String {
    moved_on_from(state).map_or_else(|| format!("is {state} now"), str::to_owned)
}

/// The words [`moved_on`] says of a task in `state`, a state of the schema's.
fn moved_on_from(state: &str) -> Option<&'static str> {
    Some(match state {
        "queued" | "working" | "waiting" => "resumed",
        "paused" => "was paused again",
        "open" => "was taken back",
        "done" => "was done",
        "accepted" => "was accepted",
        "failed" => "failed",
        "cancelled" => "cancelled",
        _ => return None,
    })
}

/// Says each of `warnings` again to the task's requester, as what came before
/// `why`, in a note of its own that no wait of the task's takes back.
pub(crate) fn say_again(
    store: &mut Store,
    task: &TaskRow,
    why: &str,
    warnings: Vec<String>,
) -> Result<(), LedgerError> {
    let requester = store.participant_row(task.requester_id)?.handle;
    for because in warnings {
        send(
            store,
            task.project_id,
            &Sent {
                to: &requester,
                body: &format!("T-{} {why}. Before that, {because}.", task.number),
                kind: "note",
                ..Sent::default()
            },
        )?;
    }
    Ok(())
}

/// Writes the words of a note naming `paused`. A note naming one task is tied
/// to it, as a note of the task alone is; one naming several is tied to none.
fn set(store: &Store, id: i64, project_id: i64, paused: &[Paused]) -> Result<(), LedgerError> {
    let task_id = match paused {
        [one] => Some(store.task_row(project_id, one.number)?.id),
        _ => None,
    };
    store.db.execute(
        "UPDATE message SET body = ?, task_id = ? WHERE id = ?",
        params![render(paused), task_id, id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The states the schema lets a task be in, as its check names them.
    fn task_states() -> Vec<String> {
        use crate::schema::{migrate, MIGRATIONS};
        let db = rusqlite::Connection::open_in_memory().unwrap();
        migrate(&db, &MIGRATIONS).unwrap();
        let table: String = db
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'task'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let check = table
            .split("task_state_check CHECK (")
            .nth(1)
            .and_then(|rest| rest.split_once("state IN (")?.1.split_once(')'))
            .map(|(states, _)| states)
            .unwrap();
        check
            .split(',')
            .map(|state| state.trim().trim_matches('\'').to_owned())
            .collect()
    }

    /// Astra's review of 2026-10-17: every state a task can be in has words of its
    /// own, so a new one is not said as a resume, and a failure is said as one.
    #[test]
    fn every_state_a_task_can_be_in_is_said_in_words_of_its_own() {
        let states = task_states();
        assert_eq!(states.len(), 9, "{states:?}");
        for state in &states {
            assert!(moved_on_from(state).is_some(), "{state}");
        }
        assert_eq!(said_of("failed"), "failed");
        assert_eq!(said_of("done"), "was done");
        assert_eq!(said_of("accepted"), "was accepted");
        assert_eq!(
            said_of("archived"),
            "is archived now",
            "a state the schema does not have is said as it is"
        );
    }

    fn paused(number: i64, because: &str) -> Paused {
        Paused {
            number,
            because: because.to_owned(),
            way: Way::Resume,
        }
    }

    fn gone(number: i64, because: &str) -> Paused {
        Paused {
            way: Way::Gone,
            ..paused(number, because)
        }
    }

    fn held(number: i64, because: &str) -> Paused {
        Paused {
            way: Way::Held,
            ..paused(number, because)
        }
    }

    #[test]
    fn a_task_alone_is_told_in_the_words_a_stall_always_used() {
        assert_eq!(
            render(&[paused(1, "@zeus's window is gone")]),
            "T-1 is paused: @zeus's window is gone. Resume it with: cf task resume T-1 \"…\"; its window comes back on its own conversation."
        );
    }

    #[test]
    fn several_tasks_are_a_line_each_and_a_last_line_for_all() {
        assert_eq!(
            render(&[
                paused(3, "@zeus's window is gone"),
                paused(5, "@diana's window closed"),
            ]),
            "T-3 is paused: @zeus's window is gone. Resume it with: cf task resume T-3 \"…\"\n\
             T-5 is paused: @diana's window closed. Resume it with: cf task resume T-5 \"…\"\n\
             Each window comes back on its own conversation."
        );
    }

    #[test]
    fn a_task_whose_member_s_harness_is_gone_is_told_the_way_on_and_no_resume() {
        let way = |number: i64| {
            format!(
                "Its member runs on a harness whose windows ConsensFlow cannot open: cancel it with cf task cancel T-{number} and add it again with cf task add once a member on another harness is on the staff, or finish it with cf task finish T-{number}"
            )
        };
        assert_eq!(
            render(&[gone(1, "@zeus's window is gone")]),
            format!("T-1 is paused: @zeus's window is gone. {}.", way(1))
        );
        assert_eq!(
            render(&[gone(3, "a"), gone(5, "b")]),
            format!("T-3 is paused: a. {}\nT-5 is paused: b. {}", way(3), way(5))
        );
        assert_eq!(
            render(&[gone(3, "a"), paused(5, "b")]),
            format!(
                "T-3 is paused: a. {}\nT-5 is paused: b. Resume it with: cf task resume T-5 \"…\"\n\
                 Each window comes back on its own conversation.",
                way(3)
            )
        );
    }

    #[test]
    fn a_task_held_for_the_chiefs_word_is_told_the_way_on_that_rewrites_its_brief_and_no_window_comes_back(
    ) {
        let way = |number: i64| {
            format!(
                "It does not go on in that conversation, and a window of its own would not remember it: if its brief counts on that, rewrite it with cf task edit T-{number} \"…\" first, then send it to a window of its own with: cf task resume T-{number} \"…\", or cancel it"
            )
        };
        assert_eq!(
            render(&[held(2, "@zeus's window closed with no proof")]),
            format!(
                "T-2 is paused: @zeus's window closed with no proof. {}.",
                way(2)
            ),
            "no window comes back on its own conversation: it has none yet"
        );
        assert_eq!(
            render(&[held(2, "a"), held(4, "b")]),
            format!("T-2 is paused: a. {}\nT-4 is paused: b. {}", way(2), way(4))
        );
        assert_eq!(
            render(&[held(2, "a"), paused(3, "b")]),
            format!(
                "T-2 is paused: a. {}\nT-3 is paused: b. Resume it with: cf task resume T-3 \"…\"\n\
                 Each window comes back on its own conversation.",
                way(2)
            ),
            "the last line is for the windows that come back"
        );
    }

    #[test]
    fn a_pause_that_says_a_window_closed_with_no_proof_is_a_warning_as_one_that_says_it_may_still_run_is(
    ) {
        assert!(warns(
            "@zeus's window closed, but its program could not be ended and may still run"
        ));
        assert!(warns(&format!(
            "@zeus's window that worked on T-1 {NOT_PROVEN_GONE}, which may still write there"
        )));
        assert!(!warns(
            "@zeus's harness holds nothing of the conversation of T-1 any more"
        ));
        assert!(!warns("@zeus's window is gone"));
    }

    #[test]
    fn what_is_written_reads_back() {
        for tasks in [
            vec![paused(1, "@zeus's window is gone")],
            vec![paused(2, "a"), paused(10, "b. Resume it with: not this")],
            vec![
                paused(1, "x"),
                paused(2, "y"),
                paused(30, "@zeus's window closed"),
            ],
            vec![gone(1, "@zeus's window is gone")],
            vec![gone(1, "x"), gone(4, "y")],
            vec![gone(1, "x"), paused(2, "y"), gone(7, "z")],
            vec![paused(1, "x. Its member runs on: not this")],
            vec![held(
                2,
                "@zeus's window that worked on T-1 closed with no proof",
            )],
            vec![held(2, "a"), paused(3, "b"), gone(5, "c")],
            vec![
                held(2, "x. Send it to a window of its own with: not this"),
                held(4, "y"),
            ],
        ] {
            assert_eq!(read(&render(&tasks)), Some(tasks));
        }
    }

    #[test]
    fn the_words_kept_for_a_resume_are_named_after_the_why_said_once_and_read_back() {
        let first = with_kept("@zeus's window closed", 2, "unfit\nfor work", false, false);
        assert_eq!(
            first,
            "@zeus's window closed: unfit for work; the words told its window wait for the resume: m-2"
        );
        let second = with_kept(&first, 3, "unfit for work", false, false);
        assert_eq!(
            second,
            "@zeus's window closed: unfit for work; the words told its window wait for the resume: m-2, m-3"
        );
        for tasks in [
            vec![paused(1, &second)],
            vec![paused(1, &first), paused(4, "@diana's window closed")],
        ] {
            assert_eq!(read(&render(&tasks)), Some(tasks));
        }
    }

    #[test]
    fn the_words_kept_where_the_harness_is_gone_name_no_resume_and_read_back() {
        let first = with_kept("@zeus's window closed", 2, "unfit\nfor work", false, true);
        assert_eq!(
            first,
            "@zeus's window closed: unfit for work; the words told its window cannot reach it, and go with the task if it is cancelled: m-2"
        );
        let second = with_kept(&first, 3, "unfit for work", false, true);
        assert_eq!(
            second,
            "@zeus's window closed: unfit for work; the words told its window cannot reach it, and go with the task if it is cancelled: m-2, m-3"
        );
        let held = with_kept(&second, 4, "unfit for work", true, true);
        assert_eq!(
            held,
            "@zeus's window closed: unfit for work; the words told its window cannot reach it, and go with the task if it is cancelled: m-2, m-3; the words told its window wait for the human, then cannot reach it, and go with the task if it is cancelled: m-4"
        );
        assert!(!held.contains("resume"), "{held}");
        for tasks in [
            vec![gone(1, &second)],
            vec![gone(1, &held), paused(4, "@diana's window closed")],
        ] {
            let said = render(&tasks);
            assert!(!said.lines().next().unwrap().contains("cf task resume"));
            assert_eq!(read(&said), Some(tasks));
        }
    }

    #[test]
    fn no_other_note_is_taken_for_a_pause_note() {
        for body in [
            "",
            "T-1 is paused: for a reason.",
            "T-1 waits with @zeus: out of quota until 2026-10-07T18:00:00.000Z; it goes on by itself then.",
            "T-1 stays paused: it could not go on when its hold ended. It waits for your decision.",
            // The words of one task, with the last line of several.
            "T-1 is paused: a. Resume it with: cf task resume T-1 \"…\"\nEach window comes back on its own conversation.",
            // A number the words do not write the same way.
            "T-+1 is paused: a. Resume it with: cf task resume T-+1 \"…\"; its window comes back on its own conversation.",
            "T-01 is paused: a. Resume it with: cf task resume T-01 \"…\"; its window comes back on its own conversation.",
            // Another task's number in the command.
            "T-1 is paused: a. Resume it with: cf task resume T-2 \"…\"; its window comes back on its own conversation.",
            // Words added to a pause note.
            "Heads up. T-1 is paused: a. Resume it with: cf task resume T-1 \"…\"; its window comes back on its own conversation.",
        ] {
            assert_eq!(read(body), None, "{body:?}");
        }
    }
}
