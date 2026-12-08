//! Removing a coordinator from the page (leads step 10c, `[LEAD-18]`; contracts section 2's
//! page operations): `coordinator.leaving` reads what a removal would hand over and wakes
//! nothing; `coordinator.remove` takes a handover only of its shape, refuses with nothing written,
//! and answers the coordinator as it left. The chief's removal is proven with a chief added
//! after it: two participants, the old one's token revoked and its handle archived, the new one
//! with a window of its own and none of the old one's mail.

use super::members::{staffing, Staffing};
use super::*;

const PICK: (&str, &str, &str) = ("claude-code", "claude-opus-5-5", "high");

impl Staffing {
    fn seat_now(&self, handle: &str) -> Option<cf_ledger::ParticipantView> {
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

    fn count(&self, sql: &str) -> i64 {
        self.rig
            .kit
            .ledger
            .borrow()
            .sqlite()
            .query_row(sql, [], |row| row.get(0))
            .unwrap()
    }

    /// What a removal writes: `handover` rows, and its `coordinator.removed` events.
    fn removal_rows(&self) -> (i64, i64) {
        (
            self.count("SELECT COUNT(*) FROM handover"),
            self.count("SELECT COUNT(*) FROM event WHERE kind = 'coordinator.removed'"),
        )
    }

    /// The person makes lead-1 from the page; every window comes up.
    async fn with_a_lead(&self) -> i64 {
        let (harness, model, effort) = PICK;
        let made = self
            .driven(
                "lead.add",
                json!({ "project": self.project, "harness": harness, "model": model,
                        "effort": effort, "scope": "the reports", "ownHands": false }),
            )
            .await;
        assert_eq!(made["ok"], true, "{made}");
        self.up();
        made["lead"]["id"].as_i64().unwrap()
    }

    /// Passes of the engine, each window answering what it was given.
    fn up(&self) {
        for _ in 0..4 {
            for _ in 0..4 {
                self.rig.kit.pass().unwrap();
            }
            for handle in ["chief", "lead-1"] {
                if self.rig.kit.adapter.try_agent(handle).is_some() {
                    self.rig.kit.adapter.answer(handle, "Read.");
                }
            }
        }
        self.rig.kit.settle();
    }

    fn revoked(&self, token: &str) -> usize {
        self.rig
            .kit
            .recorder
            .calls("credentials", &["revoke"])
            .into_iter()
            .filter(|(_, args)| args[0] == token)
            .count()
    }
}

/// `coordinator.leaving`: what a removal would hand over, in the page's names, and nothing
/// written or woken; refused as the removal is, and for no project or no whole number.
#[tokio::test]
async fn coordinator_leaving_reads_what_would_be_handed_over_and_wakes_nothing() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let chief = staffing.seat_now("chief").unwrap().id;
            let kicks = staffing.rig.kicks.get();
            let alone = staffing
                .driven("coordinator.leaving", json!({ "project": staffing.project, "who": chief }))
                .await;
            assert_eq!(
                alone,
                json!({ "ok": false, "error": "a project keeps one coordinator: add another first" })
            );
            let lead = staffing.with_a_lead().await;
            let kicks_after_lead = staffing.rig.kicks.get();
            assert!(kicks_after_lead > kicks);
            let read = staffing
                .driven("coordinator.leaving", json!({ "project": staffing.project, "who": lead }))
                .await;
            assert_eq!(
                read,
                json!({ "ok": true, "features": [], "tasks": 0, "ownSteps": 0, "questions": 0,
                        "toDecide": 0, "default": "chief" })
            );
            let chief_leaving = staffing
                .driven("coordinator.leaving", json!({ "project": staffing.project, "who": chief }))
                .await;
            assert_eq!(chief_leaving["default"], "lead-1", "{chief_leaving}");
            for (body, error) in [
                (json!({ "project": 999, "who": lead }), "no project 999".to_owned()),
                (
                    json!({ "project": staffing.project, "who": "lead-1" }),
                    "who is a whole number, not lead-1".to_owned(),
                ),
                (
                    json!({ "project": staffing.project }),
                    "who is a whole number, not undefined".to_owned(),
                ),
            ] {
                let refused = staffing.driven("coordinator.leaving", body.clone()).await;
                assert_eq!(refused, json!({ "ok": false, "error": error }), "{body}");
            }
            assert_eq!(staffing.rig.kicks.get(), kicks_after_lead, "a read wakes nothing");
            assert_eq!(staffing.removal_rows(), (0, 0));
        })
        .await;
}

/// `coordinator.remove` takes a handover only of its shape; a handover the ledger refuses
/// (an inheritor that is no coordinator, itself, a feature not its own) is refused too. Each
/// refusal writes nothing, closes no window and wakes nothing.
#[tokio::test]
async fn coordinator_remove_takes_a_handover_only_of_its_shape_and_a_refusal_writes_nothing() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let lead = staffing.with_a_lead().await;
            let task = staffing
                .rig
                .kit
                .give(staffing.project, "chief", "Not lead-1's feature")
                .task
                .number;
            let shape = "handover is { features: { \"T-9\": \"lead-2\" }, rest: \"lead-1\" }, each part left out or given";
            let malformed: Vec<(Value, String)> = vec![
                (json!(null), format!("{shape}, not null")),
                (json!("chief"), format!("{shape}, not \"chief\"")),
                (json!([]), format!("{shape}, not []")),
                (json!({ "heir": "chief" }), format!("{shape}: heir is no part of it")),
                (json!({ "rest": 5 }), format!("{shape}: rest names a coordinator, not 5")),
                (json!({ "rest": "" }), format!("{shape}: rest names a coordinator, not \"\"")),
                (json!({ "rest": null }), format!("{shape}: rest names a coordinator, not null")),
                (json!({ "features": [] }), format!("{shape}: features is an object, not []")),
                (json!({ "features": { "9": "chief" } }), format!("{shape}: 9 is no task, as T-9 is")),
                (json!({ "features": { "T-09": "chief" } }), format!("{shape}: T-09 is no task, as T-9 is")),
                (json!({ "features": { "T-": "chief" } }), format!("{shape}: T- is no task, as T-9 is")),
                (json!({ "features": { "t-9": "chief" } }), format!("{shape}: t-9 is no task, as T-9 is")),
                (json!({ "features": { "T-9": null } }), format!("{shape}: T-9 goes to a coordinator, not null")),
                (json!({ "features": { "T-9": 3 } }), format!("{shape}: T-9 goes to a coordinator, not 3")),
                (json!({ "rest": "lead-7" }), "@lead-7 can't inherit: it is no coordinator of this project".to_owned()),
                (json!({ "rest": "lead-1" }), "@lead-1 can't inherit: it is no coordinator of this project".to_owned()),
                (
                    json!({ "features": { format!("T-{task}"): "chief" } }),
                    format!("T-{task} is no feature of @lead-1's"),
                ),
            ];
            let kicks = staffing.rig.kicks.get();
            let killed = staffing.rig.kit.host.killed().len();
            for (handover, error) in malformed {
                let refused = staffing
                    .driven(
                        "coordinator.remove",
                        json!({ "project": staffing.project, "who": lead, "handover": handover }),
                    )
                    .await;
                assert_eq!(refused, json!({ "ok": false, "error": error }), "{handover}");
            }
            for (body, error) in [
                (json!({ "project": staffing.project, "who": null }), "who is a whole number, not null"),
                (json!({ "project": "one", "who": lead }), "project is a whole number, not one"),
                (json!({ "project": 999, "who": lead }), "no project 999"),
            ] {
                let refused = staffing.driven("coordinator.remove", body.clone()).await;
                assert_eq!(refused, json!({ "ok": false, "error": error }), "{body}");
            }
            assert_eq!(staffing.rig.kicks.get(), kicks, "a refusal wakes nothing");
            assert_eq!(staffing.rig.kit.host.killed().len(), killed, "no window closed");
            assert_eq!(staffing.removal_rows(), (0, 0));
            assert!(staffing.seat_now("lead-1").is_some());
        })
        .await;
}

/// A lead removed from the page: answered as it left, its window closed, its token revoked,
/// one wake; a second removal is refused as one removed, and `coordinator.leaving` too.
#[tokio::test]
async fn a_lead_removed_from_the_page_is_answered_as_it_left_and_a_second_removal_is_refused() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let lead = staffing.with_a_lead().await;
            let kicks = staffing.rig.kicks.get();
            let removed = staffing
                .driven(
                    "coordinator.remove",
                    json!({ "project": staffing.project, "who": lead, "handover": { "rest": "chief" } }),
                )
                .await;
            assert_eq!(removed["ok"], true, "{removed}");
            assert_eq!(removed["who"]["id"], lead);
            assert_eq!(removed["who"]["handle"], "lead-1");
            assert_eq!(removed["who"]["role"], "lead");
            assert!(removed["who"]["leftAt"].is_string(), "{removed}");
            assert_eq!(staffing.rig.kicks.get(), kicks + 1, "woken once");
            assert_eq!(staffing.revoked("token-lead-1"), 1);
            assert!(staffing.rig.kit.dispatcher.pane(lead).is_none());
            assert_eq!(staffing.removal_rows(), (1, 1));
            for operation in ["coordinator.remove", "coordinator.leaving"] {
                let again = staffing
                    .driven(operation, json!({ "project": staffing.project, "who": lead }))
                    .await;
                assert_eq!(
                    again,
                    json!({ "ok": false, "error": "@lead-1 was removed" }),
                    "{operation}"
                );
            }
            assert_eq!(staffing.removal_rows(), (1, 1));
        })
        .await;
}

/// The review bar's blocker for the chief (`leads-removal-handover` section 7.9): the chief of a
/// project with a lead is removed, and a chief is added after it, all through the page. Two
/// participants; the old one's handle archived as `chief-1`, its token revoked and its id out of
/// the project; the new one `@chief`, with a window of its own, reading none of the old one's
/// mail; the lead that inherits told once, by its summary.
#[tokio::test]
async fn the_chief_removed_then_a_chief_added_are_two_and_the_new_one_has_nothing_of_the_old() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let lead = staffing.with_a_lead().await;
            let old = staffing.seat_now("chief").unwrap();
            // Mail the old chief's window had: kept as history, its own.
            let had = staffing.rig.kit.note(staffing.project, "human", "chief", "The totals are wrong.");
            staffing.up();
            assert_eq!(staffing.rig.kit.message(had.id).state, "delivered");
            let leaving = staffing
                .driven("coordinator.leaving", json!({ "project": staffing.project, "who": old.id }))
                .await;
            assert_eq!(leaving["default"], "lead-1", "{leaving}");
            let removed = staffing
                .driven("coordinator.remove", json!({ "project": staffing.project, "who": old.id }))
                .await;
            assert_eq!(removed["ok"], true, "{removed}");
            assert_eq!(removed["who"]["id"], old.id);
            assert_eq!(removed["who"]["handle"], "chief-1", "its handle given back");
            assert!(removed["who"]["leftAt"].is_string());
            assert_eq!(staffing.revoked("token-chief"), 1, "the old chief's token revoked");
            assert!(staffing.seat_now("chief").is_none(), "no @chief now");
            assert!(
                staffing
                    .rig
                    .kit
                    .ledger
                    .borrow()
                    .project(staffing.project)
                    .unwrap()
                    .unwrap()
                    .participants
                    .iter()
                    .all(|p| p.id != old.id),
                "its id is in the project no more: a window of it is refused (401)"
            );
            staffing.up();
            let summary = staffing.count(&format!(
                "SELECT COUNT(*) FROM handover WHERE left_id = {} AND to_id = {lead} AND note_id IS NOT NULL",
                old.id
            ));
            assert_eq!(summary, 1, "lead-1 inherits, told by one summary");

            let issued = staffing.rig.kit.recorder.calls("credentials", &["issue"]).len();
            let (harness, model, effort) = PICK;
            let added = staffing
                .driven(
                    "chief.add",
                    json!({ "project": staffing.project, "harness": harness, "model": model, "effort": effort }),
                )
                .await;
            assert_eq!(added["ok"], true, "{added}");
            let new = added["chief"]["id"].as_i64().unwrap();
            assert_ne!(new, old.id, "two participants");
            assert_eq!(added["chief"]["handle"], "chief");
            staffing.up();
            let issued_now = staffing.rig.kit.recorder.calls("credentials", &["issue"]);
            assert!(
                issued_now[issued..]
                    .iter()
                    .any(|(_, args)| args[0]["participant"]["id"] == new),
                "the new chief's window opens with a token of its own"
            );
            assert!(staffing.rig.kit.dispatcher.pane(new).is_some(), "its own window");
            let ledger = staffing.rig.kit.ledger.borrow();
            assert!(
                !ledger.may_read(staffing.project, new, had.id).unwrap(),
                "the new chief reads none of the old chief's mail"
            );
            assert!(
                ledger
                    .pending(new)
                    .unwrap()
                    .iter()
                    .all(|message| message.id != had.id),
                "nor is it given it"
            );
            drop(ledger);
            assert_eq!(staffing.seat_now("chief").unwrap().id, new, "@chief is the new one");
        })
        .await;
}
