//! A lead's edit of its harness, model or effort from the page (leads step 11d, `[LEAD-22]`;
//! contracts section 2's `lead.switch`, with `when` and `note` since step 14):
//! `{ project, lead, harness, model, effort?, read?, when?, note? }`,
//! the pick checked as Add lead and Switch chief check one, in their words, before the lead's
//! window is touched; the answer is the lead as it runs now, the same participant. An id that is
//! no lead, a removed lead, a window that would not close, a field of the wrong type and a field
//! the operation does not take are refused, and the window stays. Red on main: the daemon had no
//! `lead.switch`.

use super::members::{recorded, staffing, Staffing, LISTED_PICKS};
use super::*;

impl Staffing {
    /// lead-1 on Claude Code, made from the page, and its id.
    async fn a_lead(&self) -> i64 {
        let made = self
            .driven(
                "lead.add",
                json!({ "project": self.project, "harness": "claude-code", "model": "claude-opus-5-5",
                        "effort": "high", "scope": "the reports", "ownHands": true }),
            )
            .await;
        assert_eq!(made["ok"], true, "{made}");
        self.rig.kit.settle();
        made["lead"]["id"].as_i64().unwrap()
    }

    async fn switch(&self, lead: i64, fields: Value) -> Value {
        let mut body = json!({ "project": self.project, "lead": lead });
        body.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        self.driven("lead.switch", body).await
    }

    fn launches_of(&self, handle: &str) -> Vec<Value> {
        self.rig.kit.settle();
        self.rig
            .kit
            .adapter
            .prepared()
            .into_iter()
            .filter(|launch| launch["participant"]["handle"] == handle)
            .collect()
    }

    fn switched_seat(&self, handle: &str) -> Option<cf_ledger::ParticipantView> {
        self.rig
            .kit
            .ledger
            .borrow()
            .project(self.project)
            .unwrap()
            .unwrap()
            .participants
            .into_iter()
            .find(|participant| participant.handle == handle)
    }

    fn kills(&self) -> usize {
        self.rig.kit.host.killed().len()
    }

    fn switched_events(&self) -> i64 {
        self.rig
            .kit
            .ledger
            .borrow()
            .sqlite()
            .query_row(
                "SELECT COUNT(*) FROM event WHERE kind = 'lead.switched'",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }
}

/// Each harness: the lead is held on the pick as Add lead holds one (the id its launch is given
/// beside the id its harness lists), keeps its id, handle, scope and own hands, and its window
/// is closed and opened afresh, on no session of the old one.
#[tokio::test]
async fn a_lead_switched_to_each_harness_keeps_its_seat_and_opens_afresh_on_the_pick() {
    LocalSet::new()
        .run_until(async {
            for (harness, model, effort, held, listed) in LISTED_PICKS {
                let staffing = staffing();
                let id = staffing.a_lead().await;
                let before = staffing.launches_of("lead-1").len();
                let answer = staffing
                    .switch(
                        id,
                        json!({ "harness": harness, "model": model, "effort": effort }),
                    )
                    .await;
                if harness == "claude-code" {
                    // The pick it runs on already: nothing moves.
                    assert_eq!(answer["ok"], true, "{answer}");
                    assert_eq!(staffing.kills(), 0, "{harness}");
                    assert_eq!(staffing.switched_events(), 0, "{harness}");
                    continue;
                }
                assert_eq!(answer["ok"], true, "{harness}: {answer}");
                let lead = &answer["lead"];
                assert_eq!(
                    (
                        lead["id"].as_i64(),
                        lead["handle"].as_str(),
                        lead["role"].as_str()
                    ),
                    (Some(id), Some("lead-1"), Some("lead")),
                    "{harness}"
                );
                assert_eq!(
                    lead["lead"],
                    json!({ "scope": "the reports", "ownHands": true }),
                    "{harness}"
                );
                assert_eq!(
                    (
                        lead["harness"].as_str(),
                        lead["model"].as_str(),
                        lead["modelName"].as_str(),
                        lead["effort"].as_str()
                    ),
                    (Some(harness), Some(held), Some(listed), Some(effort)),
                    "{harness}: {lead}"
                );
                assert_eq!(staffing.kills(), 1, "{harness}: its old window closed");
                let launches = staffing.launches_of("lead-1");
                assert_eq!(launches.len(), before + 1, "{harness}: opened afresh");
                let fresh = launches.last().unwrap();
                assert!(fresh["resume"].is_null(), "{harness}: {fresh}");
                assert!(
                    fresh["message"]
                        .as_str()
                        .is_some_and(|message| message.contains(cf_ledger::LEAD_HANDOVER)),
                    "{harness}: {fresh}"
                );
                assert_eq!(staffing.switched_events(), 1, "{harness}");
            }
        })
        .await;
}

/// A pick is refused in Switch chief's words, a pick made from a read that does not list it too,
/// and the window is not touched.
#[tokio::test]
async fn a_refused_pick_is_said_as_switch_chief_says_it_and_leaves_the_window() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let id = staffing.a_lead().await;
            let unlisted = json!({ "harness": "claude-code", "model": "claude-mythos-9", "effort": "high" });
            let mut chief_body = unlisted.clone();
            chief_body["project"] = json!(staffing.project);
            chief_body["when"] = json!("now");
            let chief = staffing.driven("chief.switch", chief_body).await;
            assert_eq!(chief["ok"], false, "{chief}");
            assert_eq!(staffing.switch(id, unlisted).await, chief, "the chief's words");

            let first = staffing.reads("devin").await;
            let shown = first["read"].as_str().unwrap().to_owned();
            let mut later = recorded("devin");
            later.models.retain(|model| model.id == "adaptive");
            staffing.lists_of("devin").set(later);
            let second = staffing.reads("devin").await;
            let last = second["read"].as_str().unwrap().to_owned();
            assert_ne!(shown, last);
            let stale = staffing
                .switch(
                    id,
                    json!({ "harness": "devin", "model": "claude-opus-5-5-fast", "effort": "medium", "read": last }),
                )
                .await;
            assert_eq!(
                stale,
                json!({ "ok": false, "error": "devin does not list claude-opus-5-5-fast: pick one of its models" })
            );
            assert_eq!(staffing.kills(), 0, "the window is not touched");
            assert_eq!(staffing.switched_events(), 0);
            assert_eq!(staffing.launches_of("lead-1").len(), 1);
        })
        .await;
}

/// No lead of the project (the chief, an unknown id) and a removed lead are refused in the
/// contracts' words, and nothing closes.
#[tokio::test]
async fn no_lead_and_a_removed_lead_are_refused_and_nothing_closes() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let id = staffing.a_lead().await;
            let chief = staffing.switched_seat("chief").unwrap().id;
            let pick = json!({ "harness": "codex", "model": "gpt-6.1-sol", "effort": "ultra" });
            assert_eq!(
                staffing.switch(chief, pick.clone()).await,
                json!({ "ok": false, "error": format!("no lead {chief} in this project") })
            );
            assert_eq!(
                staffing.switch(4242, pick.clone()).await,
                json!({ "ok": false, "error": "no lead 4242 in this project" })
            );
            assert_eq!(staffing.kills(), 0);
            staffing.rig.kit.exit("lead-1");
            staffing.rig.kit.settle();
            staffing
                .rig
                .kit
                .ledger
                .borrow()
                .sqlite()
                .execute(
                    "UPDATE participant SET left_at = '2026-12-08T10:00:00.000Z' WHERE id = ?",
                    [id],
                )
                .unwrap();
            assert_eq!(
                staffing.switch(id, pick).await,
                json!({ "ok": false, "error": "@lead-1 was removed" })
            );
            assert_eq!(staffing.switched_events(), 0);
        })
        .await;
}

/// A window the host will not close refuses the switch, `window-kept`, and the lead runs on as
/// it was.
#[tokio::test]
async fn a_window_that_would_not_close_refuses_the_switch() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let id = staffing.a_lead().await;
            staffing.rig.kit.host.refuse_kills.set(true);
            let refused = staffing
                .switch(id, json!({ "harness": "codex", "model": "gpt-6.1-sol", "effort": "ultra" }))
                .await;
            assert_eq!(
                refused,
                json!({ "ok": false, "error": "@lead-1's window would not close: close it and switch it again" })
            );
            staffing.rig.kit.host.refuse_kills.set(false);
            assert_eq!(
                staffing.switched_seat("lead-1").unwrap().harness.as_deref(),
                Some("claude-code")
            );
            assert_eq!(staffing.switched_events(), 0);
        })
        .await;
}

/// The body's fields are of their types, and a field `lead.switch` does not take is refused by
/// name: nothing is read past it and the window stays.
#[tokio::test]
async fn a_field_of_the_wrong_type_or_one_it_does_not_take_is_refused() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let id = staffing.a_lead().await;
            let pick = json!({ "harness": "codex", "model": "gpt-6.1-sol", "effort": "ultra" });
            for (body, said) in [
                (
                    json!({ "project": staffing.project, "lead": "1", "harness": "codex", "model": "gpt-6.1-sol" }),
                    "lead is a whole number, not 1",
                ),
                (
                    json!({ "lead": id, "harness": "codex", "model": "gpt-6.1-sol" }),
                    "project is a whole number, not undefined",
                ),
                (
                    json!({ "project": staffing.project, "lead": id, "harness": "codex", "model": "gpt-6.1-sol", "scope": "x" }),
                    "lead.switch takes project, lead, harness, model, effort, read, when and note, not scope",
                ),
                (
                    json!({ "project": staffing.project, "lead": id, "harness": "codex", "model": "gpt-6.1-sol", "read": 7 }),
                    "read is the token models.get answered with",
                ),
                (
                    json!({ "project": staffing.project, "lead": id, "harness": "codex", "model": "gpt-6.1-sol", "when": "later" }),
                    "when is now or turn",
                ),
                (
                    json!({ "project": staffing.project, "lead": id, "harness": "codex", "model": "gpt-6.1-sol", "when": 1 }),
                    "when is now or turn",
                ),
                (
                    json!({ "project": staffing.project, "lead": id, "harness": "codex", "model": "gpt-6.1-sol", "note": "yes" }),
                    "note is true or false",
                ),
                // The order the fields are checked in: an unknown field, `when`, `note`, then the
                // project and the lead.
                (
                    json!({ "lead": "x", "harness": "codex", "model": "gpt-6.1-sol", "when": "later", "note": 1, "scope": "x" }),
                    "lead.switch takes project, lead, harness, model, effort, read, when and note, not scope",
                ),
                (
                    json!({ "lead": "x", "harness": "codex", "model": "gpt-6.1-sol", "when": "later", "note": 1 }),
                    "when is now or turn",
                ),
                (
                    json!({ "lead": "x", "harness": "codex", "model": "gpt-6.1-sol", "note": 1 }),
                    "note is true or false",
                ),
            ] {
                let refused = staffing.driven("lead.switch", body.clone()).await;
                assert_eq!(refused, json!({ "ok": false, "error": said }), "{body}");
            }
            let mut no_model = pick.clone();
            no_model.as_object_mut().unwrap().remove("model");
            let refused = staffing.switch(id, no_model).await;
            assert_eq!(refused["ok"], false, "{refused}");
            assert_eq!(staffing.kills(), 0);
            assert_eq!(staffing.switched_events(), 0);
        })
        .await;
}

/// D5. `when` and `note` are read: `now` with no note switches at once, as 11d's page did; `turn`
/// with a note first asks the lead where things stand, and the lead runs as it did while the
/// switch waits.
#[tokio::test]
async fn when_and_note_say_how_the_switch_goes() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let id = staffing.a_lead().await;
            let now = staffing
                .switch(
                    id,
                    json!({ "harness": "codex", "model": "gpt-6.1-sol", "effort": "ultra", "when": "now", "note": false }),
                )
                .await;
            assert_eq!(now["ok"], true, "{now}");
            assert_eq!(now["lead"]["harness"], "codex", "{now}");
            assert_eq!(staffing.kills(), 1);
            assert_eq!(staffing.switched_events(), 1);
            let waits = staffing
                .switch(
                    id,
                    json!({ "harness": "claude-code", "model": "claude-opus-5-5", "effort": "high", "when": "turn", "note": true }),
                )
                .await;
            assert_eq!(waits["ok"], true, "{waits}");
            assert_eq!(waits["lead"]["harness"], "codex", "as it runs while it waits: {waits}");
            staffing.rig.kit.settle();
            assert_eq!(staffing.kills(), 1, "its window stays until it answers");
            assert_eq!(staffing.switched_events(), 1);
        })
        .await;
}
