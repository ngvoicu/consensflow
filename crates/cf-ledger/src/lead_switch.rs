//! A lead's hand-over (leads step 14, `[LEAD-25]`; design `leads` section 6, "Editing a lead"):
//! a lead the person switched to another harness, model or effort goes on in a fresh
//! conversation, keeping its participant (id and handle) and everything that is its
//! participant's (features, tasks, queue), and one note of ConsensFlow's own waits as its first
//! message: the engine's opening of the hand-over, then where its work is, by number. The
//! switch itself is the ledger's `switch_coordinator`, one write for either seat.

use cf_base::text::utf16_len;
use cf_proto::ledger::MessageView;
use rusqlite::params;

use crate::model::{self, LedgerError, FINISHED_TASK_STATES};
use crate::store::Store;
use crate::views::{ParticipantRow, TaskRow};

/// How the fresh-start note of leads step 11d began. None is written any more: a ledger from
/// that build may still hold one queued, which goes first and which a switch takes back.
pub const LEAD_AFRESH: &str = "The person started you afresh";

/// How every lead's hand-over begins: what a switch, a removal and the queue know one by.
pub const LEAD_HANDOVER: &str = "The person switched you to";

/// How the note that asks a lead where things stand, before its switch, begins.
pub const LEAD_SWITCH_ASKED: &str = "The person is switching you to";

/// The hand-over's last line, which a cut never takes.
const LEAD_HANDOVER_LAST: &str =
    "Then tell the person, in one line, that you have taken over and what you see as next.";

/// The longest a title or a folder is quoted in the note before it is cut.
const QUOTE_MOST: usize = 400;

/// What the note says where it is cut.
const CUT: &str = "…";

/// What a note too long even with numbers alone ends with.
const NOTE_CUT: &str = "\n… (cut: the rest is on the board, cf task list)";

/// Lead `lead`'s hand-over, queued as its first message, from no one, on no task, and never
/// held for approval: `head`, the engine's opening (it begins with [`LEAD_HANDOVER`]), then where
/// the lead's work is, then [`LEAD_HANDOVER_LAST`]. Within a message's bound: titles and folders
/// cut to [`QUOTE_MOST`]; where that is still too long, numbers alone; where even those are, the
/// work cut, saying so, the last line always kept.
pub(crate) fn lead_handover(
    store: &mut Store,
    project: i64,
    lead: i64,
    head: &str,
) -> Result<MessageView, LedgerError> {
    store.write(|store| {
        store.project_row(project)?;
        crate::leads::present_lead(store, project, lead)?;
        let row = store.participant_row(lead)?;
        let body = handover_that_fits(store, &row, head)?;
        let note = crate::queue::queue(
            store,
            project,
            &crate::queue::Queued {
                to: lead,
                kind: "note",
                body: &body,
                ..crate::queue::Queued::default()
            },
        )?;
        store.message(note)?.ok_or_else(|| {
            LedgerError::refused_with("unknown-message", format!("no message {note}"), 404)
        })
    })
}

/// The hand-over's body within a message's bound ([`lead_handover`]).
fn handover_that_fits(
    store: &Store,
    lead: &ParticipantRow,
    head: &str,
) -> Result<String, LedgerError> {
    let max = model::MAX_BODY;
    let whole = |work: &str| format!("{head}\n\n{work}\n\n{LEAD_HANDOVER_LAST}");
    let body = whole(&work(store, lead, false)?);
    if utf16_len(&body) <= max {
        return Ok(body);
    }
    let bare = work(store, lead, true)?;
    let body = whole(&bare);
    if utf16_len(&body) <= max {
        return Ok(body);
    }
    let room = max.saturating_sub(utf16_len(&whole("")) + utf16_len(NOTE_CUT));
    let mut cut = clip(&bare, room + utf16_len(CUT));
    cut.truncate(cut.len() - CUT.len());
    cut.push_str(NOTE_CUT);
    Ok(whole(&cut))
}

/// Whether `to` is what lead `was` runs on now, and it needs no edit: its harness, model and
/// effort alike, and its window last ran on its own model (no `ran_on` on its card: a window kept
/// on another model is switched back to its own in a fresh conversation).
pub(crate) fn same_pick(
    was: &ParticipantRow,
    harness: &str,
    model: &str,
    effort: Option<&str>,
) -> bool {
    was.harness.as_deref() == Some(harness)
        && was.model.as_deref() == Some(model)
        && was
            .launched_model
            .as_ref()
            .is_none_or(|launched| Some(launched) == was.model.as_ref())
        && was.effort.as_deref() == effort
        && was.needs_edit == 0
        && was.gone_model.is_none()
}

/// `text` within `most` UTF-16 units, ending in [`CUT`] where it was cut.
fn clip(text: &str, most: usize) -> String {
    if utf16_len(text) <= most {
        return text.to_owned();
    }
    let room = most.saturating_sub(utf16_len(CUT));
    let mut used = 0;
    let mut kept = String::new();
    for c in text.chars() {
        used += c.len_utf16();
        if used > room {
            break;
        }
        kept.push(c);
    }
    kept.push_str(CUT);
    kept
}

/// Whether `task`'s brief is still held for another author (at the gate, or for the Resume: one
/// inherited from a removed coordinator) and `who` may not read it: a hand-over names such a
/// task by its number only.
pub(crate) fn brief_held_from(
    store: &Store,
    task: &TaskRow,
    who: &ParticipantRow,
) -> Result<bool, LedgerError> {
    Ok(crate::features::any_brief_held(store, task)?
        && !crate::actor::sees_brief(store, task, crate::actor::Actor::Window(who))?)
}

/// How a task is named to the lead: its number, and its title where the lead may read its
/// brief. A brief still held for another author (at the gate, or for the Resume: one it
/// inherited from a removed coordinator) is named by number only, and so is every task of a
/// `bare` note.
fn named(
    store: &Store,
    task: &TaskRow,
    lead: &ParticipantRow,
    bare: bool,
) -> Result<String, LedgerError> {
    if bare {
        return Ok(format!("T-{}", task.number));
    }
    if brief_held_from(store, task, lead)? {
        return Ok(format!("T-{}", task.number));
    }
    Ok(format!(
        "T-{} {}",
        task.number,
        clip(&task.title, QUOTE_MOST)
    ))
}

/// Tasks of the project by `sql`'s condition on `t`, oldest first, with `lead` as `?2`.
fn tasks(
    store: &Store,
    lead: &ParticipantRow,
    condition: &str,
) -> Result<Vec<TaskRow>, LedgerError> {
    let finished = model::sql_list(&FINISHED_TASK_STATES);
    Ok(store
        .db
        .prepare(&format!(
            "SELECT t.* FROM task t WHERE t.project_id = ?1 AND t.deleted_at IS NULL
               AND t.state NOT IN ({finished}) AND {condition} ORDER BY t.number"
        ))?
        .query_map(params![lead.project_id, lead.id], TaskRow::read)?
        .collect::<rusqlite::Result<_>>()?)
}

const FEATURE: &str = "EXISTS (SELECT 1 FROM feature f WHERE f.task_id = t.id)";

/// Where a lead's work is, by number: its features with their folder and branch, the tasks it
/// gave by state, its own steps, the tasks given to it, the questions to answer, and the results
/// that wait for its decision; or that nothing is open. No word of a brief held for another.
/// `bare`: numbers alone.
fn work(store: &Store, lead: &ParticipantRow, bare: bool) -> Result<String, LedgerError> {
    let mut lines = Vec::new();
    let mut open = Vec::new();
    let mut features = Vec::new();
    for task in tasks(store, lead, &format!("t.assignee_id = ?2 AND {FEATURE}"))? {
        let copy: Option<(Option<String>, Option<String>)> =
            rusqlite::OptionalExtension::optional(store.db.query_row(
                "SELECT c.folder, c.branch FROM feature f JOIN copy c ON c.id = f.copy_id
                  WHERE f.task_id = ?",
                [task.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            ))?;
        let place = match copy {
            _ if bare => String::new(),
            Some((Some(folder), Some(branch))) => format!(
                " (its folder {}, branch {})",
                clip(&folder, QUOTE_MOST),
                clip(&branch, QUOTE_MOST)
            ),
            _ => " (no folder of its own yet)".to_owned(),
        };
        features.push(format!(
            "{}{place}, {}",
            named(store, &task, lead, bare)?,
            task.state
        ));
    }
    if !features.is_empty() {
        open.push(format!(
            "Your features: {}. Work on each in its own folder.",
            features.join("; ")
        ));
    }
    let gave = tasks(
        store,
        lead,
        &format!(
            "t.requester_id = ?2 AND t.assignee_id IS NOT ?2 AND t.state != 'done' AND NOT {FEATURE}"
        ),
    )?;
    if !gave.is_empty() {
        open.push(format!(
            "Tasks you gave, at work: {}.",
            by_state(store, &gave, lead, bare)?
        ));
    }
    // A result that waits for its decision is said once, there.
    let decide = to_decide(store, lead)?;
    let undecided = |task: &TaskRow| !decide.iter().any(|d| d.id == task.id);
    let mut steps = tasks(
        store,
        lead,
        &format!("t.requester_id = ?2 AND t.assignee_id = ?2 AND NOT {FEATURE}"),
    )?;
    steps.retain(undecided);
    if !steps.is_empty() {
        open.push(format!(
            "Your own steps: {}.",
            by_state(store, &steps, lead, bare)?
        ));
    }
    let mut given = tasks(
        store,
        lead,
        &format!("t.assignee_id = ?2 AND t.requester_id != ?2 AND NOT {FEATURE}"),
    )?;
    given.retain(undecided);
    if !given.is_empty() {
        open.push(format!(
            "Tasks given to you: {}.",
            by_state(store, &given, lead, bare)?
        ));
    }
    let questions = open_questions(store, lead)?;
    if !questions.is_empty() {
        let listed: Vec<String> = questions
            .iter()
            .map(|(id, task)| match task {
                Some(number) => format!("m-{id} on T-{number}"),
                None => format!("m-{id}"),
            })
            .collect();
        open.push(format!(
            "Questions to answer (each: cf inbox read m-N, then cf answer m-N \"…\"): {}.",
            listed.join(", ")
        ));
    }
    if !decide.is_empty() {
        let listed = decide
            .iter()
            .map(|task| named(store, task, lead, bare))
            .collect::<Result<Vec<_>, _>>()?;
        open.push(format!(
            "Results that wait for your decision (cf task get, then accept or reopen): {}.",
            listed.join(", ")
        ));
    }
    if open.is_empty() {
        lines.push("Nothing is open for you on the board.".to_owned());
    } else {
        lines.push("Where your work is:".to_owned());
        lines.extend(open);
    }
    Ok(lines.join("\n"))
}

/// Tasks named and grouped by their state, in the order they are listed.
fn by_state(
    store: &Store,
    tasks: &[TaskRow],
    lead: &ParticipantRow,
    bare: bool,
) -> Result<String, LedgerError> {
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for task in tasks {
        let name = named(store, task, lead, bare)?;
        match groups.iter_mut().find(|(state, _)| *state == task.state) {
            Some((_, names)) => names.push(name),
            None => groups.push((task.state.clone(), vec![name])),
        }
    }
    Ok(groups
        .into_iter()
        .map(|(state, names)| format!("{state}: {}", names.join(", ")))
        .collect::<Vec<_>>()
        .join("; "))
}

/// The questions put to the lead that wait for its answer, by id and the task each is on: as
/// the chief's hand-over counts them (`chief_open_work`), one whose task is over waits no more.
fn open_questions(
    store: &Store,
    lead: &ParticipantRow,
) -> Result<Vec<(i64, Option<i64>)>, LedgerError> {
    let finished = model::sql_list(&FINISHED_TASK_STATES);
    let standing_answer = crate::messages::has_standing_answer("m");
    let waiting_task = format!(
        "COALESCE({}, m.task_id)",
        crate::holding::task_for_question_sql("m")
    );
    Ok(store
        .db
        .prepare(&format!(
            "SELECT m.id, q.number FROM message m LEFT JOIN task q ON q.id = {waiting_task}
              WHERE m.project_id = ?1 AND m.recipient_id = ?2 AND m.kind = 'question'
                AND m.state NOT IN ('gated', 'cancelled')
                AND NOT {standing_answer}
                AND (q.id IS NULL OR q.state NOT IN ({finished}))
              ORDER BY m.id"
        ))?
        .query_map(params![lead.project_id, lead.id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The finished tasks that wait for the lead's decision: done, no feature, and the lead their
/// decider.
fn to_decide(store: &Store, lead: &ParticipantRow) -> Result<Vec<TaskRow>, LedgerError> {
    Ok(store
        .db
        .prepare(concat!(
            "SELECT t.* FROM task t
              WHERE t.project_id = ?1 AND t.state = 'done' AND t.deleted_at IS NULL
                AND NOT EXISTS (SELECT 1 FROM feature f WHERE f.task_id = t.id)
                AND ",
            crate::actor::decider_sql!(),
            " = ?2 ORDER BY t.number"
        ))?
        .query_map(params![lead.project_id, lead.id], TaskRow::read)?
        .collect::<rusqlite::Result<_>>()?)
}
