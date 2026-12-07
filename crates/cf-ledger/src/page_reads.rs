//! What the page reads, each in the one frame the app's bridge carries an
//! answer in: the board, a task with its thread, a participant's messages and
//! what a task's window wrote. What does not fit is cut, marked and counted;
//! `cf` reads the same records whole. Sizes are of the JSON as the page
//! receives it, which serde writes byte for byte as `JSON.stringify` did.

use std::collections::{HashMap, HashSet};

use cf_base::text::utf16_len;
use cf_proto::ledger::{
    Cut, Lane, LatestMessages, LatestTranscript, MessageView, Resume, TaskCard, TaskThatFits,
    TaskView, TranscriptItem,
};
use rusqlite::params;
use serde::Serialize;

use crate::board::StaffMark;
use crate::conversations::{transcript, TRANSCRIPT_ITEM_MAX};
use crate::model::{cut, title_of, LedgerError, FINISHED_TASK_STATES, MAX_TITLE};
use crate::projects::project;
use crate::staff;
use crate::store::Store;
use crate::tasks::task;
use crate::views::{message_view, task_view, MESSAGE_SELECT, TASK_SELECT};
use crate::{Board, HoldKind};

/// How much of a list the page reads at once (the human's notes, what a
/// window wrote), as JSON: half the 1 MiB frame the app's bridge carries
/// each answer in. An item too long for it on its own is cut at
/// [`TRANSCRIPT_ITEM_MAX`] characters; at six bytes a character (a control
/// character, escaped) that is 384 KB, so the newest item always fits, and a
/// refresh that reads the notes stays well clear of the frame.
pub const PAGE_BYTES: usize = 512 * 1024;

/// How much of a message the human's bay on the board carries: two screens
/// of its strip. A message may run to a million characters; its task's
/// thread has it all.
const BAY_EXCERPT: usize = 2_000;

/// The size of `value` as the page receives it.
fn bytes(value: &impl Serialize) -> usize {
    serde_json::to_vec(value).map_or(0, |json| json.len())
}

/// What a list item's long text is, cut to fit a frame.
trait Text: Clone + Serialize {
    fn text(&self) -> &str;
    fn set_text(&mut self, text: String);

    /// The item cut to fit a frame on its own: its text at [`TRANSCRIPT_ITEM_MAX`] characters.
    fn cut_to_fit(&mut self) {
        let text = cut(self.text(), TRANSCRIPT_ITEM_MAX);
        self.set_text(text);
    }
}

impl Text for TranscriptItem {
    fn text(&self) -> &str {
        &self.text
    }
    fn set_text(&mut self, text: String) {
        self.text = text;
    }
}

impl Text for MessageView {
    fn text(&self) -> &str {
        &self.body
    }
    fn set_text(&mut self, text: String) {
        self.body = text;
    }

    /// A message cut in steps, each only while it is still too long for a frame on its own: its
    /// body at [`TRANSCRIPT_ITEM_MAX`] characters, a question's parts (`questions`) left as
    /// asked; then its body at half that, and the prompts and descriptions of its parts sharing
    /// the other half, headers and labels kept to pick; then every word of its parts at an even
    /// share where that keeps each a title's length ([`MAX_TITLE`]). A question whose parts
    /// still do not fit (thousands of options) has none: its body, the parts as text, is read.
    fn cut_to_fit(&mut self) {
        self.body = cut(&self.body, TRANSCRIPT_ITEM_MAX);
        if self.questions.is_null() || fits(self) {
            return;
        }
        let half = TRANSCRIPT_ITEM_MAX / 2;
        self.body = cut(&self.body, half);
        let prompts = each_word(&mut self.questions, None, is_prompt, &mut |_| {});
        let share = (half / prompts.max(1)).max(1);
        each_word(&mut self.questions, None, is_prompt, &mut |word| {
            *word = cut(word, share);
        });
        if fits(self) {
            return;
        }
        let words = each_word(&mut self.questions, None, |_| true, &mut |_| {});
        let share = half / words.max(1);
        if share >= MAX_TITLE {
            each_word(&mut self.questions, None, |_| true, &mut |word| {
                *word = cut(word, share);
            });
            if fits(self) {
                return;
            }
        }
        self.questions = serde_json::Value::Null;
    }
}

/// Whether `message` fits in a frame on its own, as a list of one.
fn fits(message: &MessageView) -> bool {
    2 + bytes(message) <= PAGE_BYTES
}

/// A question's prompt or an option's description: the words of its parts cut first.
fn is_prompt(field: Option<&str>) -> bool {
    matches!(field, Some("question" | "description"))
}

/// Each word (string) of a JSON value in a field `pick` takes, by the name of the field that
/// holds it (a list's items by the list's), given to `visit`; how many there are.
fn each_word(
    value: &mut serde_json::Value,
    field: Option<&str>,
    pick: fn(Option<&str>) -> bool,
    visit: &mut dyn FnMut(&mut String),
) -> usize {
    match value {
        serde_json::Value::String(word) if pick(field) => {
            visit(word);
            1
        }
        serde_json::Value::Array(items) => items
            .iter_mut()
            .map(|item| each_word(item, field, pick, visit))
            .sum(),
        serde_json::Value::Object(fields) => fields
            .iter_mut()
            .map(|(name, item)| each_word(item, Some(name), pick, visit))
            .sum(),
        _ => 0,
    }
}

/// The newest of `items` (newest first) that fit in [`PAGE_BYTES`] as a
/// JSON list, in that order: what the page reads of a list in one frame.
/// One too long to fit on its own is cut ([`Text::cut_to_fit`]: its text at
/// [`TRANSCRIPT_ITEM_MAX`] characters, a question's parts as far as they must be) and goes on;
/// the first that does not fit ends the list.
fn newest_that_fit<T: Text>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut fit = Vec::new();
    // A list of n items takes n + 1 bytes of its own: two brackets, n - 1 commas.
    let mut used = 1;
    for mut item in items {
        let mut size = bytes(&item) + 1;
        if 1 + size > PAGE_BYTES {
            item.cut_to_fit();
            size = bytes(&item) + 1;
        }
        if used + size > PAGE_BYTES {
            break;
        }
        used += size;
        fit.push(item);
    }
    fit
}

/// What the window that has a task wrote, as the page reads it in one frame:
/// the last items that fit, no more than `limit` of them, in order, with how
/// many there are and how many came.
pub(crate) fn latest_transcript(
    store: &Store,
    project_id: i64,
    number: i64,
    limit: Option<usize>,
) -> Result<LatestTranscript, LedgerError> {
    let written = transcript(store, project_id, number, limit)?;
    let mut items = newest_that_fit(written.items.into_iter().rev());
    items.reverse();
    Ok(LatestTranscript {
        shown: items.len(),
        items,
        total: written.total,
    })
}

/// The tasks on the board for a member of their tier, as the dispatcher
/// gives them out each pass: these alone, not the whole board with every
/// brief and result an aged project has.
pub(crate) fn open_tasks(store: &Store, project_id: i64) -> Result<Vec<TaskView>, LedgerError> {
    Ok(store
        .db
        .prepare(&format!(
            "{TASK_SELECT} WHERE t.project_id = ? AND t.state = 'open' AND t.assignee_id IS NULL
       ORDER BY t.number"
        ))?
        .query_map([project_id], task_view)?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The board: each task with the first line of its latest result, what its
/// card shows; its brief stays out, as the drawer reads it with the task. A
/// task sits on the lane of whoever has it: its assignee's or, once the
/// session that had it is off the board (the human deleted it), its
/// member's. A task no lane has is among the open ones, whatever its state:
/// one waiting for a member; one paused, called off or failed before any
/// member had it; one of a member who left the staff, finished or not. The
/// page draws each on its requester's row, in the column of its state, a
/// paused one in the backlog. A task the human deleted is on neither
/// (`tests/cancelled.rs` holds the board to Node's on one file).
pub(crate) fn board(store: &Store, project_id: i64) -> Result<Board, LedgerError> {
    let Some(project) = project(store, project_id)? else {
        return Err(LedgerError::refused_with(
            "unknown-project",
            format!("no project {project_id}"),
            404,
        ));
    };
    let mut results: HashMap<i64, String> = HashMap::new();
    let mut statement = store.db.prepare(
        "SELECT task_id, body FROM message WHERE project_id = ? AND kind = 'result' ORDER BY id",
    )?;
    let mut rows = statement.query([project_id])?;
    while let Some(row) = rows.next()? {
        if let Some(task) = row.get::<_, Option<i64>>("task_id")? {
            results.insert(task, row.get("body")?);
        }
    }
    // One scan of this project's event index for the whole board. Event id, not the
    // clock's order, says which move came last; the integer affinity lets SQLite
    // index the grouped task numbers for the join. A row with no readable move
    // event falls back to its creation time.
    let tasks = store
        .db
        .prepare(&format!(
            "WITH last_moves AS (
               SELECT CAST(json_extract(data, '$.task') AS INTEGER) AS number, max(id) AS event_id
               FROM event
               WHERE project_id = ?1
                 AND kind IN ('task.opened', 'task.created', 'task.assigned', 'task.released', 'task.state')
                 AND json_valid(data)
                 AND (kind IN ('task.opened', 'task.created')
                      OR json_extract(data, '$.from') IS NULL
                      OR json_extract(data, '$.to') IS NULL
                      OR json_extract(data, '$.from') != json_extract(data, '$.to'))
               GROUP BY CAST(json_extract(data, '$.task') AS INTEGER)
             )
             SELECT tasks.*, coalesce(move.at, tasks.created_at) AS state_since
             FROM ({TASK_SELECT} WHERE t.project_id = ?1 AND t.deleted_at IS NULL) tasks
             LEFT JOIN last_moves ON last_moves.number = tasks.number
             LEFT JOIN event move ON move.id = last_moves.event_id
             ORDER BY tasks.number"
        ))?
        .query_map([project_id], |row| {
            let task = task_view(row)?;
            let state_since: String = row.get("state_since")?;
            let left: Option<String> = row.get("assignee_left_at")?;
            let member: Option<String> = row.get("assignee_member")?;
            let lane = match member {
                Some(member) if left.is_some() => Some(member),
                _ => task.assignee.clone(),
            };
            Ok((task, lane, state_since))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cards: Vec<(TaskCard, Option<String>)> = tasks
        .into_iter()
        .map(|(task, lane, state_since)| {
            let result = results.get(&task.id).map(|body| title_of(body));
            (TaskCard::of(task, result, state_since), lane)
        })
        .collect();
    let gated = store
        .db
        .prepare(&format!(
            "{MESSAGE_SELECT} WHERE m.project_id = ? AND m.state = 'gated' ORDER BY m.id"
        ))?
        .query_map([project_id], message_view)?
        .map(|message| {
            message.map(|mut message| {
                message.body = cut(&message.body, BAY_EXCERPT);
                message
            })
        })
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // What a meeting with the chief holds, cut as a gated message is.
    let held = crate::meeting::held(store, project_id)?
        .into_iter()
        .map(|mut message| {
            message.body = cut(&message.body, BAY_EXCERPT);
            message
        })
        .collect();
    let handles: HashSet<&str> = project
        .participants
        .iter()
        .map(|participant| participant.handle.as_str())
        .collect();
    let has_lane = |lane: &Option<String>| {
        lane.as_deref()
            .is_some_and(|handle| handles.contains(handle))
    };
    // What a suspended project waits to start: its tasks not finished, and the
    // messages for its agents' windows that nothing delivers meanwhile.
    let resume = if project.state == "suspended" {
        Some(Resume {
            tasks: cards
                .iter()
                .filter(|(card, _)| !FINISHED_TASK_STATES.contains(&card.state.as_str()))
                .count()
                .try_into()
                .unwrap_or(i64::MAX),
            messages: store.db.query_row(
                "SELECT COUNT(*) FROM message m JOIN participant p ON p.id = m.recipient_id
                 WHERE m.project_id = ? AND m.state = 'queued' AND p.role != 'human'",
                [project_id],
                |row| row.get(0),
            )?,
        })
    } else {
        None
    };
    let marks = store
        .db
        .prepare(
            "SELECT id, backup_of, vacation_since, out_kind FROM participant
         WHERE project_id = ? AND left_at IS NULL
           AND (backup_of IS NOT NULL OR vacation_since IS NOT NULL OR out_kind IS NOT NULL)",
        )?
        .query_map([project_id], |row| {
            let kind: Option<String> = row.get("out_kind")?;
            Ok((
                row.get("id")?,
                StaffMark {
                    backup_of: row.get("backup_of")?,
                    vacation_since: row.get("vacation_since")?,
                    out_kind: HoldKind::read(kind.as_deref()),
                    out_form: None,
                },
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let marks = marks
        .into_iter()
        .map(|(id, mut mark)| {
            // Only an account's refusal made a hold with a form to say.
            if mark.out_kind == Some(HoldKind::Account) {
                mark.out_form = staff::hold_form(store, id)?;
            }
            Ok((id, mark))
        })
        .collect::<Result<HashMap<i64, StaffMark>, LedgerError>>()?;
    Ok(Board {
        // Every task no lane has; one given by name waits in its own lane.
        open: cards
            .iter()
            .filter(|(_, lane)| !has_lane(lane))
            .map(|(card, _)| card.clone())
            .collect(),
        lanes: project
            .participants
            .iter()
            .map(|participant| Lane {
                participant: participant.clone(),
                tasks: cards
                    .iter()
                    .filter(|(_, lane)| lane.as_deref() == Some(participant.handle.as_str()))
                    .map(|(card, _)| card.clone())
                    .collect(),
            })
            .collect(),
        project,
        gated,
        held,
        resume,
        marks,
    })
}

/// A part of a task's answer, in each form it may take: whole, then cut at
/// [`TRANSCRIPT_ITEM_MAX`] characters, at [`BAY_EXCERPT`], and to the line
/// saying how long it was, each with its size.
fn forms<T: Text>(part: &T) -> Vec<(Cut<T>, usize)> {
    let length = utf16_len(part.text());
    std::iter::once(Cut {
        view: part.clone(),
        body_cut: false,
    })
    .chain(
        [TRANSCRIPT_ITEM_MAX, BAY_EXCERPT, 0]
            .into_iter()
            .filter(|max| length > *max)
            .map(|max| {
                let mut view = part.clone();
                view.set_text(cut(part.text(), max));
                Cut {
                    view,
                    body_cut: true,
                }
            }),
    )
    .map(|form| {
        let size = bytes(&form);
        (form, size)
    })
    .collect()
}

impl Text for TaskView {
    fn text(&self) -> &str {
        &self.body
    }
    fn set_text(&mut self, text: String) {
        self.body = text;
    }
}

/// A task as the page reads it in one frame, none when there is no such
/// task: its brief first, then its thread from the newest message back,
/// each body whole while [`PAGE_BYTES`] allows. A body that does not fit is
/// cut at [`TRANSCRIPT_ITEM_MAX`] characters, at [`BAY_EXCERPT`], or to the
/// line saying how long it was, whichever fits, and marked `bodyCut`; the
/// earliest messages that do not fit even so are left out, and
/// `messagesLeftOut` says how many. A task message (a brief delivered, a
/// resume, a reopen) always stays, cut to its line at least: there are few,
/// and each is a round of the task's story in the drawer.
pub(crate) fn task_that_fits(
    store: &Store,
    project_id: i64,
    number: i64,
) -> Result<Option<TaskThatFits>, LedgerError> {
    let Some(thread) = task(store, project_id, number)? else {
        return Ok(None);
    };
    if bytes(&thread) <= PAGE_BYTES {
        return Ok(Some(TaskThatFits {
            task: Cut {
                view: thread.task,
                body_cut: false,
            },
            messages: thread
                .messages
                .into_iter()
                .map(|view| Cut {
                    view,
                    body_cut: false,
                })
                .collect(),
            messages_left_out: None,
        }));
    }
    let brief = forms(&thread.task);
    let parts: Vec<Vec<(Cut<MessageView>, usize)>> = thread.messages.iter().map(forms).collect();
    let stays = |at: usize| thread.messages[at].kind == "task";
    let least = |options: &[(Cut<MessageView>, usize)]| options.last().map_or(0, |(_, size)| *size);
    let (least_brief, least_brief_size) = brief
        .last()
        .map(|(form, size)| (form.clone(), *size))
        .unwrap_or_else(|| {
            (
                Cut {
                    view: thread.task.clone(),
                    body_cut: false,
                },
                0,
            )
        });
    // The least the answer takes: the brief and every task message cut to
    // its line, and room to say how many messages were left out.
    let mut used = bytes(&TaskThatFits {
        task: least_brief.clone(),
        messages: Vec::new(),
        messages_left_out: Some(thread.messages.len()),
    }) + parts
        .iter()
        .enumerate()
        .map(|(at, options)| if stays(at) { least(options) + 1 } else { 0 })
        .sum::<usize>();
    let shown = first_fit(&brief, &mut used, least_brief_size, 0)
        .map_or(least_brief, |chosen| brief[chosen].0.clone());
    let mut kept: Vec<Option<Cut<MessageView>>> = vec![None; parts.len()];
    let mut leaving = false;
    for at in (0..parts.len()).rev() {
        let options = &parts[at];
        if stays(at) {
            let chosen =
                first_fit(options, &mut used, least(options) + 1, 1).unwrap_or(options.len() - 1);
            kept[at] = options.get(chosen).map(|(form, _)| form.clone());
        } else if !leaving {
            kept[at] = first_fit(options, &mut used, 0, 1).map(|chosen| options[chosen].0.clone());
            leaving = kept[at].is_none();
        }
    }
    let left = kept.iter().filter(|kept| kept.is_none()).count();
    Ok(Some(TaskThatFits {
        task: shown,
        messages: kept.into_iter().flatten().collect(),
        messages_left_out: (left > 0).then_some(left),
    }))
}

/// The first of `options` that fits in the room `used` leaves, past what is
/// counted for it already (`counted`, and the comma before it when `comma`
/// is 1), with `used` grown by it.
fn first_fit<T>(
    options: &[(Cut<T>, usize)],
    used: &mut usize,
    counted: usize,
    comma: usize,
) -> Option<usize> {
    let chosen = options
        .iter()
        .position(|(_, size)| *used + size + comma - counted <= PAGE_BYTES)?;
    *used = *used + options[chosen].1 + comma - counted;
    Some(chosen)
}

/// What For you lists for a participant (`unread`), as one SQL predicate over the message `m`,
/// the same in the count and in the rows, so `total` and `shown` count one set:
///
/// - the notes still queued for it, whoever it is;
/// - for the human only, the questions put to them that still need an answer: no answer that
///   stands (`has_standing_answer`), never gated or withdrawn, and asked from a window that is
///   still there: a tracked binding still open in this run, its window in the project and, bound
///   to a task, still holding that task's brief on a task that takes an answer; an untracked
///   (older) question from an asker still in the project, on no task or on a task not deleted
///   and not over (`FINISHED_TASK_STATES`, as `Ledger::answer` refuses: a done task's question
///   still takes its answer). Queued or already read, in an open project: Answer takes nothing
///   in a closed one;
/// - for the human only, a lead's feature result still queued for them (its owner has a `lead`
///   row): one sent before a chief came stays theirs to open and mark read.
///
/// `?1` is the recipient, `?2` the question run of this start.
fn unread_predicate() -> String {
    let standing = crate::messages::has_standing_answer("m");
    format!(
        "((m.kind = 'note' AND m.state = 'queued')
          OR (EXISTS (SELECT 1 FROM participant hu WHERE hu.id = m.recipient_id AND hu.role = 'human')
              AND ((m.kind = 'question' AND m.state IN ('queued', 'read') AND NOT {standing}
                    AND EXISTS (SELECT 1 FROM project pr WHERE pr.id = m.project_id AND pr.state = 'open')
                    AND (EXISTS (SELECT 1 FROM question_binding b
                                  JOIN participant w ON w.id = b.participant_id
                                   AND w.project_id = m.project_id AND w.left_at IS NULL
                                 WHERE b.question_id = m.id AND b.closed = 0 AND b.run_id = ?2
                                   AND ((b.task_id IS NULL AND b.first_brief_id IS NULL)
                                        OR EXISTS (SELECT 1 FROM question_holding h
                                                     JOIN task t ON t.id = h.task_id
                                                    WHERE h.participant_id = b.participant_id
                                                      AND h.closed = 0 AND h.run_id = ?2
                                                      AND h.task_id = b.task_id
                                                      AND h.first_brief_id = b.first_brief_id
                                                      AND t.assignee_id = b.participant_id
                                                      AND t.deleted_at IS NULL
                                                      AND t.state NOT IN ('accepted', 'cancelled', 'failed'))))
                         OR (NOT EXISTS (SELECT 1 FROM question_binding b WHERE b.question_id = m.id)
                             AND EXISTS (SELECT 1 FROM participant s WHERE s.id = m.sender_id
                                           AND s.project_id = m.project_id AND s.left_at IS NULL)
                             AND (m.task_id IS NULL
                                  OR EXISTS (SELECT 1 FROM task t WHERE t.id = m.task_id
                                               AND t.deleted_at IS NULL
                                               AND t.state NOT IN ('accepted', 'cancelled', 'failed'))))))
                   OR (m.kind = 'result' AND m.state = 'queued'
                       AND EXISTS (SELECT 1 FROM feature f
                                     JOIN task t ON t.id = f.task_id
                                     JOIN lead l ON l.participant_id = t.assignee_id
                                    WHERE f.task_id = m.task_id)))))"
    )
}

/// A participant's messages as the page reads them in one frame, newest
/// first: those that fit, never what still waits for the human, with how
/// many there are and how many came. `unread` keeps to what For you lists
/// ([`unread_predicate`]): the queued notes, and for the human the questions
/// still to answer and a lead's feature results still queued.
pub(crate) fn latest_messages(
    store: &Store,
    participant_id: i64,
    unread: bool,
) -> Result<LatestMessages, LedgerError> {
    let run = store.question_run.as_str();
    // History binds the run as well, unread by its predicate, so both read the same parameters.
    let which = if unread {
        unread_predicate()
    } else {
        "(m.state != 'gated' AND ?2 = ?2)".to_owned()
    };
    // Whether any of them is other than a note, in the same count: only an unread list says.
    let (total, mixed): (i64, bool) = store.db.query_row(
        &format!(
            "SELECT COUNT(*) AS total, COALESCE(MAX(m.kind != 'note'), 0) AS mixed
               FROM message m WHERE m.recipient_id = ?1 AND {which}"
        ),
        params![participant_id, run],
        |row| Ok((row.get("total")?, row.get("mixed")?)),
    )?;
    let mut statement = store.db.prepare(&format!(
        "{MESSAGE_SELECT} WHERE m.recipient_id = ?1 AND {which} ORDER BY m.id DESC"
    ))?;
    // Read as far as the frame goes, not to the end.
    let mut failed = None;
    let rows = statement
        .query_map(params![participant_id, run], message_view)?
        .map_while(|row| row.map_err(|cause| failed = Some(cause)).ok());
    let messages = newest_that_fit(rows);
    if let Some(cause) = failed {
        return Err(cause.into());
    }
    Ok(LatestMessages {
        shown: messages.len(),
        messages,
        total,
        mixed: unread && mixed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: String) -> TranscriptItem {
        TranscriptItem {
            id: "i".into(),
            conversation: 1,
            role: "user".into(),
            text,
            complete: true,
            at: None,
            compaction: false,
            detail: None,
        }
    }

    #[test]
    fn a_list_fits_to_its_last_byte_and_no_further() {
        let first = item("first".into());
        // A list of two takes its two brackets and a comma besides its items.
        let room = PAGE_BYTES - 3 - bytes(&first) - bytes(&item(String::new()));
        let exactly = item("x".repeat(room));
        assert_eq!(bytes(&[first.clone(), exactly.clone()]), PAGE_BYTES);
        assert_eq!(newest_that_fit([first.clone(), exactly]).len(), 2);
        let over = item("x".repeat(room + 1));
        assert_eq!(newest_that_fit([first, over]).len(), 1);
    }

    #[test]
    fn an_item_too_long_for_a_list_of_its_own_is_cut_and_goes_on() {
        let long = item("x".repeat(PAGE_BYTES));
        let fit = newest_that_fit([long]);
        assert_eq!(
            fit[0].text,
            cut(&"x".repeat(PAGE_BYTES), TRANSCRIPT_ITEM_MAX)
        );
    }
}
