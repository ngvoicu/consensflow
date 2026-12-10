//! A copy 3.0.7 left marked busy (an accept, a Remove or a landing under way when it stopped):
//! nothing reads the mark now (no-git §5.1), so it blocks nothing, and its rows and its folder
//! stay as they were.

use cf_ledger::Handover;

use super::{world, LEAD};

#[test]
fn copy_rows_of_every_busy_mark_block_nothing() {
    for busy in ["accept", "remove", "land"] {
        let mut w = world(false);
        let done = w.task();
        let session = w
            .ledger
            .assign_task(w.project, done, w.zeus)
            .unwrap()
            .task
            .assignee
            .unwrap();
        let session = w.id(&session);
        let brief = w
            .ledger
            .task(w.project, done)
            .unwrap()
            .unwrap()
            .messages
            .iter()
            .find(|m| m.kind == "task")
            .unwrap()
            .id;
        w.ledger.begin_delivery(brief).unwrap();
        w.ledger.confirm_delivery(brief, None).unwrap();
        w.ledger
            .record_result_by(w.project, done, session, "Built")
            .unwrap();
        let open = w.task();
        // An idle session of the copy era, whose last task is gone.
        let (idle, copy, folder) = w.copy_session("amber-pine", done);
        w.ledger
            .sqlite()
            .execute(
                "INSERT INTO task (project_id, number, title, body, requester_id, assignee_id,
                                   state, created_at, updated_at, deleted_at)
                 SELECT ?1, 900, 'Finished', 'Finished', id, ?2, 'accepted', 'x', 'x', 'x'
                   FROM participant WHERE project_id = ?1 AND role = 'chief'",
                rusqlite::params![w.project, idle],
            )
            .unwrap();
        // The mark, begun by the lead, on the copy of the task that waits for its accept.
        w.ledger
            .sqlite()
            .execute(
                "UPDATE copy SET busy = ?1, busy_task = ?2, busy_by = ?3, busy_since = 'x'
                  WHERE id = ?4",
                rusqlite::params![busy, done, LEAD, copy],
            )
            .unwrap();
        if busy == "land" {
            w.ledger
                .sqlite()
                .execute(
                    "INSERT INTO landing_attempt (copy_id, owner, head, target, branch)
                     VALUES (?1, ?2, 'x1', 'h0', 'main')",
                    rusqlite::params![copy, LEAD],
                )
                .unwrap();
        }
        let (copies, attempts) = (w.rows("copy"), w.rows("landing_attempt"));

        assert!(w.ledger.retire_idle_sessions(&[]).unwrap() >= 1, "{busy}");
        assert_eq!(
            w.count(&format!(
                "SELECT count(*) FROM participant WHERE id = {idle} AND left_at IS NOT NULL"
            )),
            1,
            "{busy}: the idle session retires"
        );
        let accepted = w.ledger.accept_task(w.project, done, "chief").unwrap();
        assert_eq!(accepted.state, "accepted", "{busy}");
        let cancelled = w.ledger.cancel_task(w.project, open, "chief").unwrap();
        assert_eq!(cancelled.state, "cancelled", "{busy}");
        let lead = w.id(LEAD);
        w.ledger
            .remove_coordinator(
                w.project,
                lead,
                &Handover {
                    features: Vec::new(),
                    rest: Some("chief".to_owned()),
                },
            )
            .unwrap_or_else(|failed| panic!("{busy}: {failed}"));

        assert_eq!(w.rows("copy"), copies, "{busy}");
        assert_eq!(w.rows("landing_attempt"), attempts, "{busy}");
        super::still_there(&folder);
    }
}
