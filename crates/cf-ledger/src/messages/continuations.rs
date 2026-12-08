//! Continuations: what ConsensFlow tells a member's window whose turn a quit or
//! a Close cut, when the human's Resume brings it back: the task it was working
//! on, and to go on. It is a `note` of ConsensFlow's own, told by its words
//! ([`continuation_tasks`]), as a pause note is.
//!
//! A continuation is about the one task its window holds, and lives only while
//! that task is at work as it was written for: a pause, a cancel, a release, a
//! reassignment or an end of the task withdraws it, in the write that moves the
//! task, unless its window was handed it already ([`withdraw_continuations`]); a
//! reassignment never carries it into the next window's brief
//! ([`drop_continuations`]). One its window was handed runs its course; if it
//! comes back (its paste refused, the window gone, a restart, a carrier given up
//! or taken back), it goes on only while its task is still at work, and is
//! withdrawn in that write otherwise, as the transport's admission withdraws it
//! ([`withdrawn_if_stale`]; Astra's review of 2026-10-17: a continuation handed
//! over, its task paused while the paste waited, came back after a refusal and was
//! read as a word to go on). The next Resume writes one anew from the task as it
//! is then. A window that holds several tasks (a session a ledger wrote before the
//! rule of one, or a member's own lane) is told to go on with none: the Resume
//! leaves its work paused, for the chief to resume task by task (`tasks`'
//! `resume_with_project`), and withdraws what an earlier build left queued telling
//! it to go on with several ([`withdraw_stale`]). Four rounds of reviews of
//! 2026-10-16 found a continuation naming several tasks escaping one check or
//! another; none is written now.

use cf_proto::ledger::MessageView;
use rusqlite::{params, OptionalExtension};
use serde_json::json;

use crate::model::LedgerError;
use crate::queue::withdraw;
use crate::store::Store;
use crate::tasks::RESUME_WORDS;
use crate::views::TaskRow;

/// How a continuation begins, before the tasks it names.
const STOPPED: &str = "ConsensFlow stopped while you were working on ";

/// How 3.0.5 and the builds before it began one, which a ledger may still hold
/// queued for a window that never came.
const QUIT: &str = "ConsensFlow quit while you were working on ";

/// What a note of ConsensFlow's says of the turn its window was cut in, after the
/// task it names: the turn ([`cut_turn`]).
const IN_THE_TURN: &str = ", in ";

/// The words of a continuation of task `number`.
pub fn continuation(number: i64) -> String {
    format!("{STOPPED}{}. {RESUME_WORDS}", named(&[number]))
}

/// The words of a continuation of task `number` whose window was cut in `turn`
/// ([`cut_turn`]), so that the window can tell whether that turn was one of its.
pub fn continuation_in(number: i64, turn: &str) -> String {
    format!(
        "{STOPPED}{}{IN_THE_TURN}{turn}. {RESUME_WORDS}",
        named(&[number])
    )
}

/// The turn a window was cut in, as ConsensFlow's notes name it where a delivery of ConsensFlow's
/// began it: when it came, where its record says, and the ledger's record of that delivery, its
/// id, what it was, whom it was from and the task it is about (T-814: a chief told only that its
/// turn was cut could not tell a false note from a true one). **Nothing the window showed is in
/// it** (T-1328): it is written from `delivery`, the row of the ledger, never from the words the
/// record of the window holds, since a quote of free text kept leaking a secret (the joint
/// review T-1322, twice).
pub fn cut_turn(at: Option<&str>, delivery: &MessageView) -> String {
    let from = delivery
        .sender
        .as_ref()
        .map_or_else(|| "ConsensFlow".to_owned(), |sender| format!("@{sender}"));
    let task = delivery
        .task_number
        .map_or_else(String::new, |number| format!(", T-{number}"));
    let of = format!(
        "delivery m-{} ({} from {from}{task})",
        delivery.id, delivery.kind
    );
    match at {
        Some(at) => format!("the turn that began at {at} with {of}"),
        None => format!("the turn that began with {of}"),
    }
}

/// The turn of any other opening: a human's typed words, a first line that names no delivery of
/// the ledger's, an id it does not hold. It names the turn by when it began, and says why it
/// quotes none (T-830, item 1; T-1328: no opening is quoted).
pub fn cut_turn_unquoted(at: Option<&str>) -> String {
    match at {
        Some(at) => format!(
            "the turn that began at {at} with words that may hold a secret, so they are not quoted"
        ),
        None => "the turn that began with words that may hold a secret, so they are not quoted"
            .to_owned(),
    }
}

/// The tasks a continuation names, in its words or in those of 3.0.5 and the
/// builds before it, which named every task a window held; none for any other
/// text. Only the words those builds and [`continuation`] write are read, so no
/// other note is taken for one.
pub fn continuation_tasks(body: &str) -> Option<Vec<i64>> {
    let (start, rest) = [STOPPED, QUIT]
        .into_iter()
        .find_map(|start| Some((start, body.strip_prefix(start)?)))?;
    let said = rest.strip_suffix(&format!(". {RESUME_WORDS}"))?;
    // The turn comes after the tasks, in this build's words alone: no task's name
    // holds the words that lead it.
    let (list, turn) = match said.split_once(IN_THE_TURN) {
        Some((list, turn)) if start == STOPPED && turn.starts_with("the turn that began ") => {
            (list, Some(turn))
        }
        _ => (said, None),
    };
    let tasks = list
        .split(", ")
        .map(|task| task.strip_prefix("T-")?.parse().ok())
        .collect::<Option<Vec<i64>>>()?;
    let turn = turn
        .map(|turn| format!("{IN_THE_TURN}{turn}"))
        .unwrap_or_default();
    let written = format!("{start}{}{turn}. {RESUME_WORDS}", named(&tasks));
    (written == body).then_some(tasks)
}

/// Withdraws `message` where it is a note of ConsensFlow's own still queued, with
/// `reason`, as the log says: whether it was.
pub(crate) fn withdraw_queued_note(
    store: &mut Store,
    message: &MessageView,
    reason: &str,
) -> Result<bool, LedgerError> {
    store.write(|store| {
        let Some(now) = store.message(message.id)? else {
            return Ok(false);
        };
        if now.kind != "note" || now.sender.is_some() || now.state != "queued" {
            return Ok(false);
        }
        // A removal's summary is withdrawn by nothing but its recipient's own removal.
        if store
            .db
            .prepare("SELECT 1 FROM handover WHERE note_id = ?")?
            .exists([now.id])?
        {
            return Ok(false);
        }
        withdraw_each(store, now.project_id, &[now.id], reason)?;
        Ok(true)
    })
}

/// The tasks as a continuation names them.
fn named(tasks: &[i64]) -> String {
    let tasks: Vec<String> = tasks.iter().map(|number| format!("T-{number}")).collect();
    tasks.join(", ")
}

/// The continuations that `states` holds about `task`, oldest first, each with
/// the window it is for: ConsensFlow's own notes in their words, tied to the task
/// or naming it to the window that has it (an earlier build's may be tied to no
/// task, or to another it names).
fn continuations_of(
    store: &Store,
    task: &TaskRow,
    states: &str,
) -> Result<Vec<(i64, i64)>, LedgerError> {
    let found: Vec<(i64, i64, Option<i64>, String)> = store
        .db
        .prepare(&format!(
            "SELECT id, recipient_id, task_id, body FROM message
             WHERE project_id = ?1 AND sender_id IS NULL AND kind = 'note' AND ({states})
               AND (task_id = ?2 OR recipient_id = ?3)
             ORDER BY id"
        ))?
        .query_map(params![task.project_id, task.id, task.assignee_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(found
        .into_iter()
        .filter(|(_, _, tied, body)| {
            continuation_tasks(body)
                .is_some_and(|named| *tied == Some(task.id) || named.contains(&task.number))
        })
        .map(|(id, recipient, _, _)| (id, recipient))
        .collect())
}

/// Withdraws each of `ids` with `reason`, as the log says.
pub(crate) fn withdraw_each(
    store: &mut Store,
    project_id: i64,
    ids: &[i64],
    reason: &str,
) -> Result<(), LedgerError> {
    for id in ids {
        if withdraw(store, *id, reason)? {
            store.log(
                project_id,
                "delivery.cancelled",
                json!({ "message": id, "reason": reason }),
            )?;
        }
    }
    Ok(())
}

/// `task` moves on from the work its window was told to go on with (it is
/// paused, cancelled, released, reassigned or ended; `to` is its state now): what
/// told the window to go on and was not handed to it is withdrawn, in the write
/// that moves the task. That is one still queued, on its own or riding in another's
/// paste, and one on its way that the transport has not let go yet (`handed_at`,
/// [`super::delivery::admit`]), whose hand-over the transport then refuses. One
/// handed over is the window's already, as any message is.
pub(crate) fn withdraw_continuations(
    store: &mut Store,
    task: &TaskRow,
    to: &str,
) -> Result<(), LedgerError> {
    let unsent: Vec<i64> = continuations_of(
        store,
        task,
        "state = 'queued' OR (state = 'delivering' AND handed_at IS NULL)",
    )?
    .into_iter()
    .map(|(id, _)| id)
    .collect();
    withdraw_each(
        store,
        task.project_id,
        &unsent,
        &format!("T-{} is {to} now", task.number),
    )
}

/// `task` goes from `window` to another (it is reassigned, or taken back to the
/// board): whatever told `window` to go on with it is withdrawn, handed or not, as
/// what the task takes on from the window is carried into its next brief
/// (`carrying`'s `transfer`). A continuation is no part of that: it is about a
/// turn of the window's own, and would tell the next window to go on with work it
/// never began (both reviews of 2026-10-16, round 7).
pub(crate) fn drop_continuations(
    store: &mut Store,
    task: &TaskRow,
    window: i64,
) -> Result<(), LedgerError> {
    let pending: Vec<i64> = continuations_of(store, task, "state IN ('queued', 'delivering')")?
        .into_iter()
        .filter(|(_, recipient)| *recipient == window)
        .map(|(id, _)| id)
        .collect();
    withdraw_each(
        store,
        task.project_id,
        &pending,
        &format!("T-{} went from its window", task.number),
    )
}

/// Why `message`, a continuation, is no longer to be given to its window: its
/// task is not at work there (working, or waiting for an answer), or it names
/// several tasks, as 3.0.5 and the builds before it wrote them. None while its
/// task is at work there, for one no longer to be given at all (given already,
/// or withdrawn), and for any other message.
fn stale(store: &Store, message: &MessageView) -> Result<Option<String>, LedgerError> {
    if message.kind != "note"
        || message.sender.is_some()
        || !matches!(message.state.as_str(), "queued" | "delivering")
    {
        return Ok(None);
    }
    if crate::waiting_questions::stale_reminder(store, message.id)? {
        return Ok(Some("its question no longer waits".to_owned()));
    }
    if message.task_number.is_some_and(|number| {
        message.body.starts_with(&format!(
            "T-{number} has been working in the background for "
        ))
    }) && crate::tasks::returned_background_reminder(store, message.id)?
    {
        return Ok(Some("its background-hold stretch ended".to_owned()));
    }
    let Some(named) = continuation_tasks(&message.body) else {
        return Ok(None);
    };
    let [number] = named.as_slice() else {
        return Ok(Some("it names several tasks".to_owned()));
    };
    let task: Option<(String, Option<i64>)> = store
        .db
        .query_row(
            "SELECT state, assignee_id FROM task WHERE project_id = ? AND number = ?",
            params![message.project_id, number],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match task {
        Some((state, Some(window))) if window == message.recipient_id => {
            (!matches!(state.as_str(), "working" | "waiting"))
                .then(|| format!("T-{number} is {state} now"))
        }
        _ => Some(format!("T-{number} went from its window")),
    })
}

/// `message`, about to be handed to its window or back in its queue, withdrawn in
/// this write if it is a continuation whose task is no longer at work there
/// ([`stale`]): whether it was. The transport's admission asks it of what it is to
/// let go (`delivery`'s `admit`), and every way a message comes back to its queue
/// asks it of what comes back: a delivery tried again or given up, a carrier
/// given up, cancelled or taken back, what a restart lets go of.
pub(crate) fn withdrawn_if_stale(
    store: &mut Store,
    message: &MessageView,
) -> Result<bool, LedgerError> {
    let Some(reason) = stale(store, message)? else {
        return Ok(false);
    };
    withdraw_each(store, message.project_id, &[message.id], &reason)?;
    Ok(true)
}

/// Each of `ids` that came back to its queue, withdrawn if it is a continuation
/// whose task is no longer at work in its window ([`withdrawn_if_stale`]).
pub(crate) fn withdraw_stale_among(store: &mut Store, ids: &[i64]) -> Result<(), LedgerError> {
    for id in ids {
        if let Some(message) = store.message(*id)? {
            withdrawn_if_stale(store, &message)?;
        }
    }
    Ok(())
}

/// The human's Resume of a project, in the write that opens it: what an earlier
/// build or an earlier Resume left queued telling a window to go on goes unless it
/// names the one task its window holds, at work. A continuation that names several
/// is 3.0.5's or an earlier build's, and this one tells a window that holds
/// several to go on with none; one whose task stands otherwise is for work as it was. Of several
/// left for the same task, the oldest stays and the others go: the window is told
/// once (Sol's review of 2026-10-17). The Resume writes one anew where it is due.
pub(crate) fn withdraw_stale(store: &mut Store, project_id: i64) -> Result<(), LedgerError> {
    let queued: Vec<(i64, i64, String)> = store
        .db
        .prepare(
            "SELECT id, recipient_id, body FROM message
             WHERE project_id = ? AND sender_id IS NULL AND kind = 'note' AND state = 'queued'
             ORDER BY id",
        )?
        .query_map([project_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut stale = Vec::new();
    let mut kept: Vec<(i64, i64)> = Vec::new();
    for (id, recipient, body) in queued {
        let Some(named) = continuation_tasks(&body) else {
            continue;
        };
        let held: Vec<(i64, String)> = store
            .db
            .prepare(
                "SELECT number, state FROM task
                 WHERE assignee_id = ? AND state IN ('queued', 'working', 'waiting', 'paused')",
            )?
            .query_map(params![recipient], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let at_work = match (named.as_slice(), held.as_slice()) {
            ([number], [(holds, state)])
                if number == holds && matches!(state.as_str(), "working" | "waiting") =>
            {
                Some(*number)
            }
            _ => None,
        };
        match at_work {
            Some(number) if !kept.contains(&(recipient, number)) => kept.push((recipient, number)),
            _ => stale.push(id),
        }
    }
    withdraw_each(
        store,
        project_id,
        &stale,
        "the Resume tells its window to go on with its work as it is now",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ledger's row of a delivery, as far as a cut turn's name reads it.
    fn delivery(id: i64, kind: &str, sender: Option<&str>, task: Option<i64>) -> MessageView {
        MessageView {
            role: false,
            id,
            project_id: 1,
            recipient: "zeus".to_owned(),
            recipient_id: 2,
            recipient_role: "worker".to_owned(),
            sender: sender.map(str::to_owned),
            kind: kind.to_owned(),
            task_number: task,
            reply_to: None,
            body: "a body that is never named".to_owned(),
            state: "delivered".to_owned(),
            attempts: 1,
            reason: None,
            receipt: serde_json::Value::Null,
            questions: serde_json::Value::Null,
            choices: serde_json::Value::Null,
            urgent: false,
            created_at: String::new(),
            delivered_at: None,
        }
    }

    #[test]
    fn what_is_written_reads_back_and_the_words_of_older_builds_are_read_too() {
        assert_eq!(continuation_tasks(&continuation(7)), Some(vec![7]));
        for tasks in [vec![1], vec![2, 10, 3]] {
            let quit = format!("{QUIT}{}. {RESUME_WORDS}", named(&tasks));
            assert_eq!(continuation_tasks(&quit), Some(tasks.clone()));
            let stopped = format!("{STOPPED}{}. {RESUME_WORDS}", named(&tasks));
            assert_eq!(continuation_tasks(&stopped), Some(tasks));
        }
    }

    #[test]
    fn a_continuation_that_names_the_turn_it_was_cut_in_reads_back_whatever_that_turn_s_words() {
        for turn in [
            cut_turn(
                Some("2026-10-15 20:41 UTC"),
                &delivery(3, "task", Some("chief"), Some(9)),
            ),
            cut_turn(None, &delivery(3, "note", None, None)),
            cut_turn_unquoted(Some("2026-10-15 20:41 UTC")),
            cut_turn_unquoted(None),
        ] {
            let body = continuation_in(7, &turn);
            assert_eq!(continuation_tasks(&body), Some(vec![7]), "{body}");
        }
        assert_eq!(
            continuation_in(
                7,
                &cut_turn(Some("2026-10-15 20:41 UTC"), &delivery(3, "task", Some("chief"), Some(7)))
            ),
            "ConsensFlow stopped while you were working on T-7, in the turn that began at 2026-10-15 20:41 UTC with delivery m-3 (task from @chief, T-7). Go on where you stopped."
        );
        assert_eq!(
            cut_turn(None, &delivery(12, "note", None, None)),
            "the turn that began with delivery m-12 (note from ConsensFlow)"
        );
    }

    #[test]
    fn a_cut_turn_is_named_from_the_row_alone_and_never_from_its_body() {
        let said = cut_turn(
            None,
            &delivery(3, "result", Some("zeus-amber-pine"), Some(4)),
        );
        assert_eq!(
            said,
            "the turn that began with delivery m-3 (result from @zeus-amber-pine, T-4)"
        );
        assert!(!said.contains("never named"), "{said}");
    }

    #[test]
    fn no_other_note_is_taken_for_a_continuation() {
        for body in [
            "",
            "ConsensFlow stopped in the middle of your turn, which was cut. Go on where you stopped.",
            "ConsensFlow stopped while you were working on T-1.",
            "ConsensFlow stopped while you were working on T-01. Go on where you stopped.",
            "ConsensFlow stopped while you were working on T-1,T-2. Go on where you stopped.",
            "ConsensFlow stopped while you were working on . Go on where you stopped.",
            "Heads up. ConsensFlow stopped while you were working on T-1. Go on where you stopped.",
            "ConsensFlow stopped while you were working on T-1, in a hurry. Go on where you stopped.",
            "ConsensFlow quit while you were working on T-1, in the turn that began with \"x\". Go on where you stopped.",
        ] {
            assert_eq!(continuation_tasks(body), None, "{body:?}");
        }
    }
}
