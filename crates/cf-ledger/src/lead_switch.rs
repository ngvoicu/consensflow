//! A lead's edit of its harness, model or effort (leads step 11d, `[LEAD-22]`; design `leads`
//! section 6, "Editing a lead"): the lead starts afresh. Its conversation ends, it runs on what
//! was picked, keeping its participant (id and handle) and everything that is its participant's
//! (features, tasks, queue), and one note of ConsensFlow's own waits as its first message: that
//! the person started it afresh, and where its work is. The window is the engine's to close
//! before and open after; this is the one write between.

use cf_base::text::utf16_len;
use cf_proto::ledger::{MessageView, ParticipantView};
use rusqlite::params;
use serde_json::json;

use crate::meeting::CHIEF_CUT;
use crate::model::{self, LedgerError, FINISHED_TASK_STATES};
use crate::store::Store;
use crate::views::{participant_view, ParticipantRow, TaskRow};

/// How every fresh-start note begins: what [`switch_lead`] knows an earlier, unread one by.
pub const LEAD_AFRESH: &str = "The person started you afresh";

/// The longest a title or a folder is quoted in the note before it is cut.
const QUOTE_MOST: usize = 400;

/// What the note says where it is cut.
const CUT: &str = "…";

/// What a note too long even with numbers alone ends with.
const NOTE_CUT: &str = "\n… (cut: the rest is on the board, cf task list)";

/// What a lead is switched to: a harness, the model of it the person picked, and its effort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeadSwitch {
    pub harness: String,
    pub model: String,
    /// The effort it runs its model at; none for its harness's own.
    pub effort: Option<String>,
    /// What the harness's list calls the model; none where the list was never read.
    pub model_name: Option<String>,
}

/// A lead's switch as it was written: the lead as it is now, and the note that waits as its
/// first message; none where the pick was what the lead already runs on, and nothing was written.
#[derive(Debug, Clone, PartialEq)]
pub struct LeadSwitched {
    pub lead: ParticipantView,
    pub note: Option<MessageView>,
}

/// Switches lead `lead` of `project` to `to` in one write: its harness, model and effort, its
/// conversation ended, its quota marks and model faults cleared (they were the old pick's), an
/// earlier fresh-start note it never read cancelled, one new note queued, and a `lead.switched`
/// event. A pick that is what it runs on now, of a lead that needs no edit, writes nothing.
/// An id that is no lead of the project is refused `no-lead`, a removed lead `lead-removed`.
pub(crate) fn switch_lead(
    store: &mut Store,
    project: i64,
    lead: i64,
    to: &LeadSwitch,
) -> Result<LeadSwitched, LedgerError> {
    let harness = model::require_harness(&to.harness)?;
    model::require_model_id(&to.model)?;
    model::parse_model_name(to.model_name.as_ref().map(|name| json!(name)).as_ref())?;
    store.write(|store| {
        store.project_row(project)?;
        crate::leads::present_lead(store, project, lead)?;
        let was = store.participant_row(lead)?;
        if same_pick(&was, harness, to) {
            return Ok(LeadSwitched {
                lead: participant_view(&was)?,
                note: None,
            });
        }
        store.db.execute(
            "UPDATE participant SET harness = ?, model = ?, effort = ?, model_name = ?, agent = NULL,
               launched_model = NULL, gone_model = NULL, out_until = NULL, out_kind = NULL,
               out_form = NULL, needs_edit = 0
             WHERE id = ?",
            params![harness, to.model, to.effort, to.model_name, lead],
        )?;
        let at = store.at();
        store.db.execute(
            "UPDATE conversation SET ended_at = ? WHERE participant_id = ? AND ended_at IS NULL",
            params![at, lead],
        )?;
        let earlier: Vec<i64> = store
            .db
            .prepare(
                "SELECT id FROM message
                  WHERE recipient_id = ?1 AND sender_id IS NULL AND kind = 'note'
                    AND task_id IS NULL AND state = 'queued' AND substr(body, 1, ?2) = ?3
                  ORDER BY id",
            )?
            .query_map(
                params![lead, LEAD_AFRESH.chars().count() as i64, LEAD_AFRESH],
                |row| row.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?;
        for id in earlier {
            crate::messages::cancel_message(store, id, "the lead was switched again")?;
        }
        // A note that its turn was cut speaks of the conversation that ended: the fresh window
        // had no such turn.
        let cut: Vec<i64> = store
            .db
            .prepare(
                "SELECT id FROM message
                  WHERE recipient_id = ?1 AND sender_id IS NULL AND kind = 'note'
                    AND state = 'queued' AND substr(body, 1, ?2) = ?3
                  ORDER BY id",
            )?
            .query_map(
                params![lead, CHIEF_CUT.chars().count() as i64, CHIEF_CUT],
                |row| row.get(0),
            )?
            .collect::<rusqlite::Result<_>>()?;
        for id in cut {
            crate::messages::cancel_message(store, id, "the lead was started afresh")?;
        }
        let now = store.participant_row(lead)?;
        let body = note_that_fits(store, &now, to)?;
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
        store.log(
            project,
            "lead.switched",
            json!({
                "participant": lead,
                "handle": was.handle,
                "from": { "harness": was.harness, "model": was.model, "effort": was.effort },
                "to": { "harness": harness, "model": to.model, "effort": to.effort },
                "note": note,
            }),
        )?;
        Ok(LeadSwitched {
            lead: participant_view(&now)?,
            note: store.message(note)?,
        })
    })
}

/// Whether `to` is what lead `was` runs on now, and it needs no edit: its harness, model and
/// effort alike, and its window last ran on its own model (no `ran_on` on its card: a window kept
/// on another model is switched back to its own afresh).
fn same_pick(was: &ParticipantRow, harness: &str, to: &LeadSwitch) -> bool {
    was.harness.as_deref() == Some(harness)
        && was.model.as_deref() == Some(to.model.as_str())
        && was
            .launched_model
            .as_ref()
            .is_none_or(|launched| Some(launched) == was.model.as_ref())
        && was.effort == to.effort
        && was.needs_edit == 0
        && was.gone_model.is_none()
}

/// The note within a message's bound: titles and folders cut to [`QUOTE_MOST`]; where that is
/// still too long, numbers alone; where even those are, cut, saying so.
fn note_that_fits(
    store: &Store,
    lead: &ParticipantRow,
    to: &LeadSwitch,
) -> Result<String, LedgerError> {
    let max = model::MAX_BODY;
    let body = note(store, lead, to, false)?;
    if utf16_len(&body) <= max {
        return Ok(body);
    }
    let bare = note(store, lead, to, true)?;
    if utf16_len(&bare) <= max {
        return Ok(bare);
    }
    let mut cut = clip(&bare, max - utf16_len(NOTE_CUT) + utf16_len(CUT));
    cut.truncate(cut.len() - CUT.len());
    cut.push_str(NOTE_CUT);
    Ok(cut)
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
    let held = crate::features::any_brief_held(store, task)?;
    if held && !crate::actor::sees_brief(store, task, crate::actor::Actor::Window(lead))? {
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

/// The fresh-start note: that the person started the lead afresh on what was picked, that its
/// conversation before is in its History, and where its work is, by number: its features with
/// their folder and branch, the tasks it gave by state, its own steps, the tasks given to it, the
/// questions to answer, and the results that wait for its decision. No word of a brief held for
/// another, and nothing of the conversation that ended. `bare`: numbers alone.
fn note(
    store: &Store,
    lead: &ParticipantRow,
    to: &LeadSwitch,
    bare: bool,
) -> Result<String, LedgerError> {
    let on = match &to.effort {
        Some(effort) => format!("{} ({}, {effort} effort)", to.harness, to.model),
        None => format!("{} ({})", to.harness, to.model),
    };
    let mut lines = vec![format!(
        "{LEAD_AFRESH} on {on}: your conversation before has ended, and the person reads it in your History. You are still @{}: your features, tasks and queue are as they were. The board has them (cf task list, cf task get T-n), and what waits for you is in cf inbox.",
        lead.handle
    )];
    let mut work = Vec::new();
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
        work.push(format!(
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
        work.push(format!(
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
        work.push(format!(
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
        work.push(format!(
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
        work.push(format!(
            "Questions to answer (each: cf inbox read m-N, then cf answer m-N \"…\"): {}.",
            listed.join(", ")
        ));
    }
    if !decide.is_empty() {
        let listed = decide
            .iter()
            .map(|task| named(store, task, lead, bare))
            .collect::<Result<Vec<_>, _>>()?;
        work.push(format!(
            "Results that wait for your decision (cf task get, then accept or reopen): {}.",
            listed.join(", ")
        ));
    }
    if work.is_empty() {
        lines.push("Nothing is open for you on the board.".to_owned());
    } else {
        lines.push("Where your work is:".to_owned());
        lines.extend(work);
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
