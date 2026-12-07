//! How the ledger's rows read: the SELECTs that join a row to the handles it
//! refers to, and the views every operation hands back.

use cf_base::json::from_slice_lossy;
use cf_proto::ledger::{
    BroughtView, ConversationView, MessageView, Need, ParticipantView, TaskView,
};
use rusqlite::types::Type;
use rusqlite::Row;
use serde_json::Value;

use crate::model::LedgerError;

/// A message with its recipient's handle and role, its sender's handle and its task's number.
pub(crate) const MESSAGE_SELECT: &str = "
  SELECT m.*, (m.role_text IS NOT NULL) AS role_note, r.handle AS recipient, r.role AS recipient_role, s.handle AS sender,
         t.number AS task_number
  FROM message m
  JOIN participant r ON r.id = m.recipient_id
  LEFT JOIN participant s ON s.id = m.sender_id
  LEFT JOIN task t ON t.id = m.task_id";

/// A copy's row, joined as `$copy`, as the JSON its view reads; NULL where there is none.
macro_rules! copy_json {
    ($copy:literal) => {
        concat!(
            "CASE WHEN ",
            $copy,
            ".id IS NULL THEN NULL ELSE json_object('task', ",
            $copy,
            ".task_number, 'folder', ",
            $copy,
            ".folder, 'branch', ",
            $copy,
            ".branch, 'base', ",
            $copy,
            ".base, 'madeAt', ",
            $copy,
            ".made_at, 'removedAt', ",
            $copy,
            ".removed_at) END"
        )
    };
}

/// A task with its requester's and assignee's handles, the assignee's member
/// when it is a session, and the tasks it needs with their states.
pub(crate) const TASK_SELECT: &str = concat!(
    "
  SELECT t.*, q.handle AS requester, a.handle AS assignee,
         am.handle AS assignee_member, a.left_at AS assignee_left_at,
         (SELECT json_group_array(json_object('number', d.number, 'state', d.state))
            FROM (SELECT d.number, d.state FROM task_need n JOIN task d ON d.id = n.needs_id
                  WHERE n.task_id = t.id ORDER BY d.number) d) AS needs,
         COALESCE((SELECT json_extract(s.receipt, '$.shown') FROM message s
           WHERE s.task_id = t.id AND s.state = 'read' AND s.sender_id IS NULL
             AND s.kind = 'note' AND json_valid(s.receipt)
             AND json_extract(s.receipt, '$.shown') IS NOT NULL
             AND json_extract(s.receipt, '$.over') IS NULL
           ORDER BY s.id DESC LIMIT 1),
           (SELECT 'with @' || backup.handle || ', the backup of @' || owner.handle
              FROM participant backup JOIN participant owner ON owner.id = backup.backup_of
             WHERE backup.id = coalesce(a.member_id, a.id))) AS aside,
         (SELECT json_object('kind', r.kind,
                  'which', CASE WHEN t.state = 'paused' THEN t.turn_retries + 1
                                ELSE max(t.turn_retries, 1) END,
                  'of', 2,
                  'dueAt', CASE WHEN t.state = 'paused' THEN t.held_until END)
            FROM turn_retry r
           WHERE r.task_id = t.id
             AND ((t.state = 'paused' AND t.held_until IS NOT NULL AND r.id = t.retry_hold)
               OR (r.message_id IS NOT NULL AND t.state IN ('queued', 'working', 'waiting')
                   AND EXISTS (SELECT 1 FROM message w WHERE w.id = r.message_id
                                AND w.state IN ('queued', 'delivering'))))
           ORDER BY r.id DESC LIMIT 1) AS retry,
         (SELECT h.body FROM message h JOIN participant hp ON hp.id = h.recipient_id
           WHERE t.held_until IS NOT NULL AND h.task_id = t.id AND h.sender_id IS NULL
             AND h.kind = 'note' AND hp.role IN ",
    cf_proto::coordinator_roles_sql!(),
    "
             AND h.state IN ('queued', 'delivering', 'delivered', 'read')
             AND NOT (json_valid(h.receipt) AND json_extract(h.receipt, '$.shown') IS NOT NULL)
             AND h.body LIKE 'T-' || t.number || ' waits with @%'
             AND t.retry_hold IS NULL
             AND h.id > coalesce((SELECT max(s.id) FROM message s
                   WHERE s.task_id = t.id AND s.state = 'read' AND s.sender_id IS NULL
                     AND s.kind = 'note' AND json_valid(s.receipt)
                     AND json_extract(s.receipt, '$.shown') IS NOT NULL
                     AND json_extract(s.receipt, '$.over') IS NULL), 0)
           ORDER BY h.id DESC LIMIT 1) AS hold_typed,
         ab.handle AS added_by,
         CASE WHEN t.state = 'paused'
               AND coalesce(am.left_at, CASE WHEN a.member_id IS NULL THEN a.left_at END)
                   IS NOT NULL
              THEN coalesce(am.handle, a.handle) END AS member_left,
         ",
    copy_json!("c"),
    " AS copy_view,
         CASE WHEN u.number IS NULL THEN NULL ELSE 'T-' || u.number END AS under,
         CASE WHEN t.state = 'open' THEN
           (SELECT u.number FROM feature wf JOIN copy wc ON wc.id = wf.copy_id
             WHERE wf.task_id = u.id AND wc.made_at IS NULL
               AND u.requester_id IS NOT u.assignee_id
               AND u.state IN ('open', 'queued', 'paused')) END AS awaits_copy,
         (SELECT json_object('owner', a.handle,
                  'overseer', coalesce(
                    (SELECT o.handle FROM participant o
                      WHERE o.project_id = t.project_id AND o.left_at IS NULL AND o.role = ",
    cf_proto::chief_role_sql!(),
    "
                        AND o.id IS NOT t.assignee_id ORDER BY o.id DESC LIMIT 1),
                    (SELECT h.handle FROM participant h
                      WHERE h.project_id = t.project_id AND h.role = 'human')),
                  'copy', json(",
    copy_json!("fc"),
    "),
                  'noCopyBecause', f.no_copy_because,
                  'looked', json(CASE WHEN f.looked_head IS NULL THEN NULL
                     ELSE json_object('head', f.looked_head, 'target', f.looked_target,
                                      'branch', f.looked_branch, 'at', f.looked_at) END),
                  'landed', json((SELECT json_group_array(json_object('head', l.head,
                                    'branch', l.branch, 'targetWas', l.target_was, 'by', l.handle,
                                    'at', l.at))
                               FROM (SELECT fl.*, lp.handle FROM feature_landing fl
                                       JOIN participant lp ON lp.id = fl.by_id
                                      WHERE fl.feature_id = t.id ORDER BY fl.id) l)),
                  'checked', json((SELECT json_group_array(json_object(
                    'head', x.head, 'result', x.result, 'by', x.checker,
                    'task', x.evidence, 'words', x.words, 'recordedBy', x.recorder,
                    'at', x.at, 'independent', json(CASE WHEN x.independent THEN 'true' ELSE 'false' END)))
                    FROM (SELECT ck.*, coalesce(cm.handle, cp.handle) AS checker,
                          coalesce(rm.handle, rp.handle) AS recorder,
                          CASE WHEN ev.number IS NULL THEN NULL ELSE 'T-' || ev.number END AS evidence,
                          (coalesce(cp.member_id, cp.id) IS NOT coalesce(a.member_id, a.id)
                           AND NOT EXISTS (SELECT 1 FROM task work
                             JOIN participant worker ON worker.project_id = work.project_id AND (worker.id = work.assignee_id OR EXISTS
                               (SELECT 1 FROM message wm WHERE wm.task_id = work.id AND wm.kind = 'task' AND wm.recipient_id = worker.id))
                             WHERE work.feature_id = t.id
                               AND coalesce(work.pool, worker.role) IN ('worker', 'frontend', 'architect', 'integrator')
                               AND coalesce(worker.member_id, worker.id) = coalesce(cp.member_id, cp.id))) AS independent
                          FROM feature_check ck JOIN participant cp ON cp.id = ck.by_id
                          LEFT JOIN participant cm ON cm.id = cp.member_id
                          JOIN participant rp ON rp.id = ck.recorded_by_id
                          LEFT JOIN participant rm ON rm.id = rp.member_id
                          LEFT JOIN task ev ON ev.id = ck.evidence_task_id
                          WHERE ck.feature_id = t.id ORDER BY ck.id) x)))
            FROM feature f LEFT JOIN copy fc ON fc.id = f.copy_id
           WHERE f.task_id = t.id) AS feature_view
  FROM task t
  JOIN participant q ON q.id = t.requester_id
  LEFT JOIN participant a ON a.id = t.assignee_id
  LEFT JOIN participant am ON am.id = a.member_id
  LEFT JOIN participant ab ON ab.id = t.added_by_id
  LEFT JOIN copy c ON c.id = t.copy_id
  LEFT JOIN task u ON u.id = t.feature_id"
);

/// A participant with its member's handle, when it is a member's session.
pub(crate) const PARTICIPANT_SELECT: &str = concat!(
    "
  SELECT p.*, m.handle AS member_handle, l.scope AS lead_scope, l.own_hands AS lead_own_hands,
         ",
    copy_json!("pc"),
    " AS copy_view
  FROM participant p
  LEFT JOIN participant m ON m.id = p.member_id
  LEFT JOIN lead l ON l.participant_id = p.id
  LEFT JOIN copy pc ON pc.id = p.copy_id"
);

/// A participant's row, as `PARTICIPANT_SELECT` reads it.
#[derive(Clone)]
pub(crate) struct ParticipantRow {
    pub(crate) id: i64,
    pub(crate) project_id: i64,
    pub(crate) handle: String,
    pub(crate) role: String,
    pub(crate) roles: String,
    pub(crate) agent: Option<String>,
    pub(crate) harness: Option<String>,
    pub(crate) tier: Option<String>,
    pub(crate) member_id: Option<i64>,
    pub(crate) out_until: Option<String>,
    pub(crate) out_since: Option<String>,
    pub(crate) out_kind: Option<String>,
    pub(crate) backup_of: Option<i64>,
    pub(crate) vacation_since: Option<String>,
    pub(crate) created_at: String,
    pub(crate) left_at: Option<String>,
    pub(crate) switched_from_harness: Option<String>,
    pub(crate) switched_from_model: Option<String>,
    /// The saved agent an old chief ran on when it was switched (a chief from before a
    /// chief was a model): what the handoff names where no model was picked.
    pub(crate) switched_from_agent: Option<String>,
    pub(crate) switched_from_cut: i64,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) model_name: Option<String>,
    /// The names it left, oldest first: a JSON list of words.
    pub(crate) former_handles: String,
    pub(crate) needs_edit: i64,
    pub(crate) launched_model: Option<String>,
    pub(crate) gone_model: Option<String>,
    pub(crate) designer: i64,
    pub(crate) member_handle: Option<String>,
    /// What a lead leads and its own-hands flag; none for every other participant.
    pub(crate) lead_scope: Option<String>,
    pub(crate) lead_own_hands: Option<i64>,
    /// The copy a session's window works in, and what its view reads of it.
    pub(crate) copy_id: Option<i64>,
    pub(crate) copy_view: Option<String>,
}

impl ParticipantRow {
    /// The seat it holds on the board.
    pub(crate) fn seat(&self) -> cf_proto::seat::Seat {
        cf_proto::seat::Seat::of(&self.role)
    }
}

impl ParticipantRow {
    pub(crate) fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            project_id: row.get("project_id")?,
            handle: row.get("handle")?,
            role: row.get("role")?,
            roles: row.get("roles")?,
            agent: row.get("agent")?,
            harness: row.get("harness")?,
            tier: row.get("tier")?,
            member_id: row.get("member_id")?,
            out_until: row.get("out_until")?,
            out_since: row.get("out_since")?,
            out_kind: row.get("out_kind")?,
            backup_of: row.get("backup_of")?,
            vacation_since: row.get("vacation_since")?,
            created_at: row.get("created_at")?,
            left_at: row.get("left_at")?,
            switched_from_harness: row.get("switched_from_harness")?,
            switched_from_model: row.get("switched_from_model")?,
            switched_from_agent: row.get("switched_from_agent")?,
            switched_from_cut: row.get("switched_from_cut")?,
            model: row.get("model")?,
            effort: row.get("effort")?,
            model_name: row.get("model_name")?,
            former_handles: row.get("former_handles")?,
            needs_edit: row.get("needs_edit")?,
            launched_model: row.get("launched_model")?,
            gone_model: row.get("gone_model")?,
            designer: row.get("designer")?,
            member_handle: row.get("member_handle")?,
            lead_scope: row.get("lead_scope")?,
            lead_own_hands: row.get("lead_own_hands")?,
            copy_id: row.get("copy_id")?,
            copy_view: row.get("copy_view")?,
        })
    }
}

pub(crate) fn participant_view(row: &ParticipantRow) -> Result<ParticipantView, LedgerError> {
    // A member handle that says something makes this a session: its own name
    // is what follows the member's handle and its hyphen.
    let session = row
        .member_handle
        .as_ref()
        .filter(|handle| !handle.is_empty())
        .map(|handle| {
            row.handle
                .chars()
                .skip(handle.chars().count() + 1)
                .collect()
        });
    // An image designer draws with Codex's image tool and its window is launched on Codex's
    // own default model at no effort: the Codex adapter drops the model and effort its row
    // holds, which an Add member before this asked of it. What it is read as running on is
    // what it runs on (designer P2, T-1280).
    let designer = row.designer == 1;
    let (model, effort, model_name) = if designer {
        (None, None, None)
    } else {
        (
            row.model.clone(),
            row.effort.clone(),
            row.model_name.clone(),
        )
    };
    Ok(ParticipantView {
        id: row.id,
        project_id: row.project_id,
        handle: row.handle.clone(),
        role: row.role.clone(),
        agent: row.agent.clone(),
        harness: row.harness.clone(),
        // A member's name, or a window's, that holds its model: the card says no more of it.
        name_apart: row.seat().is_member()
            && !crate::handles::names_its_model(
                &row.handle,
                model_name.as_deref(),
                model.as_deref(),
                effort.as_deref(),
            ),
        model,
        effort,
        model_name,
        former_handles: serde_json::from_str(&row.former_handles)?,
        needs_edit: row.needs_edit == 1,
        launched_model: row.launched_model.clone(),
        gone_model: row.gone_model.clone(),
        ran_on: row
            .launched_model
            .clone()
            .filter(|launched| Some(launched) != row.model.as_ref()),
        designer,
        created_at: row.created_at.clone(),
        left_at: row.left_at.clone(),
        tier: row.tier.clone(),
        roles: serde_json::from_str(&row.roles)?,
        out_until: row.out_until.clone(),
        out_since: row.out_since.clone(),
        backup_of: row.backup_of,
        vacation_since: row.vacation_since.clone(),
        member_id: row.member_id,
        member: row.member_handle.clone(),
        session,
        lead: row
            .lead_scope
            .clone()
            .map(|scope| cf_proto::ledger::LeadView {
                scope,
                own_hands: row.lead_own_hands == Some(1),
            }),
        copy: row
            .copy_view
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?,
    })
}

/// A task's row, as `SELECT * FROM task` reads it: what the operations go by.
pub(crate) struct TaskRow {
    pub(crate) id: i64,
    pub(crate) project_id: i64,
    pub(crate) number: i64,
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) requester_id: i64,
    /// Who added the task, where its requester has changed since; none where it never did.
    pub(crate) added_by_id: Option<i64>,
    pub(crate) assignee_id: Option<i64>,
    pub(crate) state: String,
    pub(crate) pool: Option<String>,
    pub(crate) tier: Option<String>,
    pub(crate) purpose: Option<String>,
    pub(crate) taken_from_id: Option<i64>,
    pub(crate) deleted_at: Option<String>,
    pub(crate) paused_at: Option<String>,
    /// How many stops its pauses have asked of its window.
    pub(crate) stop_seq: i64,
    /// The copy whose work its accept brings in.
    pub(crate) copy_id: Option<i64>,
    /// Whether it was asked to work in the project's folder.
    pub(crate) here: i64,
    /// The task whose copy it works in.
    pub(crate) of_task: Option<i64>,
    /// The feature it is under.
    pub(crate) feature_id: Option<i64>,
}

impl TaskRow {
    pub(crate) fn read(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            project_id: row.get("project_id")?,
            number: row.get("number")?,
            title: row.get("title")?,
            body: row.get("body")?,
            requester_id: row.get("requester_id")?,
            added_by_id: row.get("added_by_id")?,
            assignee_id: row.get("assignee_id")?,
            state: row.get("state")?,
            pool: row.get("pool")?,
            tier: row.get("tier")?,
            purpose: row.get("purpose")?,
            taken_from_id: row.get("taken_from_id")?,
            deleted_at: row.get("deleted_at")?,
            paused_at: row.get("paused_at")?,
            stop_seq: row.get("stop_seq")?,
            copy_id: row.get("copy_id")?,
            here: row.get("here")?,
            of_task: row.get("of_task")?,
            feature_id: row.get("feature_id")?,
        })
    }
}

/// A conversation's row.
pub(crate) fn conversation_view(row: &Row<'_>) -> rusqlite::Result<ConversationView> {
    Ok(ConversationView {
        id: row.get("id")?,
        participant_id: row.get("participant_id")?,
        harness: row.get("harness")?,
        native_session: row.get("native_session")?,
        started_at: row.get("started_at")?,
        ended_at: row.get("ended_at")?,
    })
}

/// A row `TASK_SELECT` read.
pub(crate) fn task_view(row: &Row<'_>) -> rusqlite::Result<TaskView> {
    let needs: Vec<Need> = serde_json::from_value(stored_json(row, "needs")?)
        .map_err(|cause| unreadable(row, "needs", cause))?;
    let assignee: Option<String> = row.get("assignee")?;
    // A session is the assignee whose member's handle says something.
    let member: Option<String> = row.get("assignee_member")?;
    Ok(TaskView {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        number: row.get("number")?,
        title: row.get("title")?,
        body: row.get("body")?,
        state: row.get("state")?,
        requester: row.get("requester")?,
        session: member
            .filter(|member| !member.is_empty())
            .and(assignee.clone()),
        assignee,
        pool: row.get("pool")?,
        tier: row.get("tier")?,
        purpose: row.get("purpose")?,
        blocked_by: needs
            .iter()
            .filter(|need| need.state != "accepted")
            .map(|need| need.number)
            .collect(),
        needs,
        held_until: row.get("held_until")?,
        paused_at: row.get("paused_at")?,
        deleted_at: row.get("deleted_at")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        added_by: row.get("added_by")?,
        copy: stored_view(row, "copy_view")?,
        here: row.get::<_, i64>("here")? == 1,
        brought: match row.get::<_, Option<String>>("brought_head")? {
            Some(head) => Some(BroughtView {
                head,
                into: row.get("brought_into")?,
                at: row.get("brought_at")?,
            }),
            None => None,
        },
        under: row.get("under")?,
        awaits_copy: row.get("awaits_copy")?,
        feature: stored_view(row, "feature_view")?,
        // A paused task whose member left the staff says so, as a new chief's handoff does,
        // never a hold with that member, though its hold is kept to its end (T-1517's note).
        // A hold's first note is typed to the chief, not shown: its line says the hold all
        // the same while the task is held, unless a newer note is shown (RS-25).
        retry: row
            .get::<_, Option<String>>("retry")?
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|retry| {
                Some(cf_proto::ledger::TaskRetry {
                    kind: retry.get("kind")?.as_str()?.to_owned(),
                    which: retry.get("which")?.as_i64()?,
                    of: retry.get("of")?.as_i64()?,
                    due_at: retry
                        .get("dueAt")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned),
                })
            }),
        aside: match row.get::<_, Option<String>>("member_left")? {
            Some(member) => Some(format!("its member @{member} has left the staff")),
            None => row
                .get::<_, Option<String>>("hold_typed")?
                .and_then(|body| crate::messages::hold_said(row.get("number").ok()?, &body))
                .map_or_else(|| row.get("aside"), |said| Ok(Some(said)))?,
        },
    })
}

/// A row `MESSAGE_SELECT` read.
pub(crate) fn message_view(row: &Row<'_>) -> rusqlite::Result<MessageView> {
    // What a column holds as JSON text; none (SQL NULL) is null.
    let json = |column: &str| -> rusqlite::Result<Value> {
        match row.get::<_, Option<String>>(column)? {
            None => Ok(Value::Null),
            Some(_) => stored_json(row, column),
        }
    };
    Ok(MessageView {
        role: row.get::<_, i64>("role_note")? != 0,
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        recipient: row.get("recipient")?,
        recipient_id: row.get("recipient_id")?,
        recipient_role: row.get("recipient_role")?,
        sender: row.get("sender")?,
        kind: row.get("kind")?,
        task_number: row.get("task_number")?,
        reply_to: row.get("reply_to")?,
        body: row.get("body")?,
        state: row.get("state")?,
        attempts: row.get("attempts")?,
        reason: row.get("reason")?,
        receipt: json("receipt")?,
        questions: json("questions")?,
        choices: json("choices")?,
        urgent: row.get::<_, i64>("urgent")? == 1,
        created_at: row.get("created_at")?,
        delivered_at: row.get("delivered_at")?,
    })
}

/// A view the SELECT built as JSON; NULL is none.
fn stored_view<T: serde::de::DeserializeOwned>(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<Option<T>> {
    row.get::<_, Option<String>>(column)?
        .map(|text| {
            from_slice_lossy(text.as_bytes())
                .and_then(serde_json::from_value)
                .map_err(|cause| unreadable(row, column, cause))
        })
        .transpose()
}

/// A column's JSON text, read as the ledger wrote it: a lone surrogate
/// `JSON.stringify` escaped reads as U+FFFD.
fn stored_json(row: &Row<'_>, column: &str) -> rusqlite::Result<Value> {
    let text: String = row.get(column)?;
    from_slice_lossy(text.as_bytes()).map_err(|cause| unreadable(row, column, cause))
}

/// A column whose JSON does not read as the view needs it.
fn unreadable(row: &Row<'_>, column: &str, cause: serde_json::Error) -> rusqlite::Error {
    let index = row.as_ref().column_index(column).unwrap_or_default();
    rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(cause))
}
