//! Making a lead from the page, and its pane (leads step 13a; contracts section 2's page
//! operations): `lead.add` checks its pick as Add member and Switch chief check one, holds what
//! it leads and its own hands, and launches its window; `lead.change` changes what it leads and
//! its own hands; `lead.reopen` opens its window again; `member.back` brings a lead out of quota
//! back as it brings the chief; `copies.because` says, before a lead is made, why its features
//! could have no branch and folder of their own. A removed lead is refused `lead-removed`.

use super::members::{staffing, Staffing, LISTED_PICKS};
use super::*;

impl Staffing {
    fn lead(&self, handle: &str) -> Option<cf_ledger::ParticipantView> {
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

    fn launched(&self, handle: &str) -> usize {
        self.rig.kit.settle();
        self.rig
            .kit
            .adapter
            .prepared()
            .into_iter()
            .filter(|launch| launch["participant"]["handle"] == handle)
            .count()
    }

    async fn add_lead(&self, fields: Value) -> Value {
        let mut body = json!({ "project": self.project });
        body.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        self.driven("lead.add", body).await
    }

    fn remove_by_hand(&self, id: i64) {
        self.rig
            .kit
            .ledger
            .borrow()
            .sqlite()
            .execute(
                "UPDATE participant SET left_at = '2026-12-02T10:00:00.000Z' WHERE id = ?",
                [id],
            )
            .expect("removed by hand, as only step 10c's removal will");
    }
}

/// Each harness: the lead holds its pick as a chief holds one (the id its launch is given
/// beside the id its harness lists), what it leads and its own hands, and its window is
/// launched with it.
#[tokio::test]
async fn a_lead_added_on_each_harness_holds_its_pick_what_it_leads_and_its_own_hands_and_opens() {
    LocalSet::new()
        .run_until(async {
            for (at, (harness, model, effort, held, listed)) in LISTED_PICKS.iter().enumerate() {
                let staffing = staffing();
                let own_hands = at % 2 == 0;
                let answer = staffing
                    .add_lead(json!({
                        "harness": harness, "model": model, "effort": effort,
                        "scope": "  The reports, and the exports beside them.  ",
                        "ownHands": own_hands,
                    }))
                    .await;
                assert_eq!(answer["ok"], true, "{harness}: {answer}");
                assert_eq!(answer["lead"]["handle"], "lead-1", "{harness}");
                assert_eq!(answer["lead"]["role"], "lead", "{harness}");
                assert_eq!(
                    answer["lead"]["lead"],
                    json!({ "scope": "The reports, and the exports beside them.", "ownHands": own_hands }),
                    "{harness}"
                );
                let lead = staffing.lead("lead-1").expect("the lead");
                assert_eq!(
                    (
                        lead.harness.as_deref(),
                        lead.model.as_deref(),
                        lead.model_name.as_deref(),
                        lead.effort.as_deref()
                    ),
                    (Some(*harness), Some(*held), Some(*listed), Some(*effort)),
                    "{harness}"
                );
                assert_eq!(staffing.launched("lead-1"), 1, "{harness}: launched with it");
            }
        })
        .await;
}

/// What a pick is refused for is said as Switch chief says it, and a blank scope and a fourth
/// lead in the contracts' words; nothing is made.
#[tokio::test]
async fn lead_add_is_refused_in_the_words_of_a_chief_s_pick_and_of_the_contracts() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let unlisted = json!({ "harness": "claude-code", "model": "claude-mythos-9", "effort": "high" });
            let chief = staffing
                .driven(
                    "chief.switch",
                    json!({ "project": staffing.project, "when": "now", "harness": "claude-code", "model": "claude-mythos-9", "effort": "high" }),
                )
                .await;
            assert_eq!(chief["ok"], false, "{chief}");
            let mut fields = unlisted.clone();
            fields["scope"] = json!("docs");
            let lead = staffing.add_lead(fields).await;
            assert_eq!(lead, chief, "the pick's words are the chief's");
            let blank = staffing
                .add_lead(json!({ "harness": "claude-code", "model": "claude-opus-5-5", "effort": "high", "scope": "  " , "ownHands": false }))
                .await;
            assert_eq!(
                blank,
                json!({ "ok": false, "error": "a lead needs its scope: what it leads" })
            );
            assert!(staffing.lead("lead-1").is_none(), "nothing made");
            for scope in ["a", "b", "c"] {
                let made = staffing
                    .add_lead(json!({ "harness": "claude-code", "model": "claude-opus-5-5", "effort": "high", "scope": scope , "ownHands": false }))
                    .await;
                assert_eq!(made["ok"], true, "{made}");
            }
            let fourth = staffing
                .add_lead(json!({ "harness": "claude-code", "model": "claude-opus-5-5", "effort": "high", "scope": "d" , "ownHands": false }))
                .await;
            assert_eq!(
                fourth,
                json!({ "ok": false, "error": "a project has at most 3 leads: remove one first" })
            );
            assert!(staffing.lead("lead-4").is_none());
        })
        .await;
}

#[tokio::test]
async fn lead_change_changes_what_it_leads_and_its_own_hands_and_refuses_a_removed_lead() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let made = staffing
                .add_lead(json!({ "harness": "codex", "model": "gpt-6.1-sol", "effort": "ultra", "scope": "docs" , "ownHands": false }))
                .await;
            let id = made["lead"]["id"].as_i64().unwrap();
            let scope = staffing
                .driven("lead.change", json!({ "project": staffing.project, "lead": id, "scope": "docs and site" }))
                .await;
            assert_eq!(scope["ok"], true, "{scope}");
            assert_eq!(scope["lead"]["lead"], json!({ "scope": "docs and site", "ownHands": false }));
            let hands = staffing
                .driven("lead.change", json!({ "project": staffing.project, "lead": id, "ownHands": true }))
                .await;
            assert_eq!(hands["lead"]["lead"], json!({ "scope": "docs and site", "ownHands": true }));
            // The chief's own hands are the project's, untouched.
            assert!(!staffing.rig.kit.project(staffing.project).own_hands);
            let unknown = staffing
                .driven("lead.change", json!({ "project": staffing.project, "lead": 999, "ownHands": true }))
                .await;
            assert_eq!(unknown, json!({ "ok": false, "error": "no lead 999 in this project" }));
            staffing.remove_by_hand(id);
            let removed = staffing
                .driven("lead.change", json!({ "project": staffing.project, "lead": id, "scope": "x" }))
                .await;
            assert_eq!(removed, json!({ "ok": false, "error": "@lead-1 was removed" }));
        })
        .await;
}

#[tokio::test]
async fn lead_change_accepts_a_full_long_unicode_scope() {
    LocalSet::new().run_until(async {
        let staffing = staffing();
        let made = staffing.add_lead(json!({ "harness": "codex", "model": "gpt-6.1-sol", "effort": "ultra", "scope": "docs", "ownHands": false })).await;
        let id = made["lead"]["id"].as_i64().unwrap();
        let scope = "🐝".repeat(5_000);
        let answer = staffing.driven("lead.change", json!({ "project": staffing.project, "lead": id, "scope": format!(" \n{scope}  ") })).await;
        assert_eq!(answer["ok"], true, "{answer}");
        assert_eq!(answer["lead"]["lead"]["scope"], scope);
        assert_eq!(staffing.lead("lead-1").unwrap().lead.unwrap().scope, scope);
    }).await;
}

#[tokio::test]
async fn lead_reopen_opens_a_closed_lead_s_window_and_refuses_a_removed_one() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let made = staffing
                .add_lead(json!({ "harness": "pi", "model": "anthropic/claude-fable-5", "effort": "max", "scope": "docs" , "ownHands": false }))
                .await;
            let id = made["lead"]["id"].as_i64().unwrap();
            assert_eq!(staffing.launched("lead-1"), 1);
            staffing.rig.kit.exit("lead-1");
            staffing.rig.kit.settle();
            let reopened = staffing
                .driven("lead.reopen", json!({ "project": staffing.project, "lead": id }))
                .await;
            assert_eq!(reopened, json!({ "ok": true }));
            assert_eq!(staffing.launched("lead-1"), 2, "opened again");
            staffing.rig.kit.exit("lead-1");
            staffing.rig.kit.settle();
            staffing.remove_by_hand(id);
            let removed = staffing
                .driven("lead.reopen", json!({ "project": staffing.project, "lead": id }))
                .await;
            assert_eq!(removed, json!({ "ok": false, "error": "@lead-1 was removed" }));
            assert_eq!(staffing.launched("lead-1"), 2, "nothing opened");
        })
        .await;
}

/// `chief.reopen`: where the project has a lead the chief's window that closed by itself opens
/// again on its conversation; with no lead it is refused (a Resume opens the chief), and with
/// no chief it is refused `no-chief`.
#[tokio::test]
async fn chief_reopen_opens_a_closed_chief_beside_a_lead_and_is_refused_otherwise() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let chief = "chief";
            let alone = staffing
                .driven("chief.reopen", json!({ "project": staffing.project }))
                .await;
            assert_eq!(
                alone["ok"], false,
                "a solo chief's window opens with the Resume: {alone}"
            );
            assert!(
                alone["error"].as_str().unwrap().contains("no lead"),
                "{alone}"
            );
            let opened = staffing.launched(chief);
            staffing
                .add_lead(json!({ "harness": "pi", "model": "anthropic/claude-fable-5", "effort": "max", "scope": "docs" , "ownHands": false }))
                .await;
            staffing.rig.kit.exit(chief);
            staffing.rig.kit.settle();
            assert_eq!(staffing.launched(chief), opened, "nothing is due to it");
            let reopened = staffing
                .driven("chief.reopen", json!({ "project": staffing.project }))
                .await;
            assert_eq!(reopened, json!({ "ok": true }));
            assert_eq!(staffing.launched(chief), opened + 1, "opened again");
            staffing.rig.kit.exit(chief);
            staffing.rig.kit.settle();
            let id = staffing.lead(chief).unwrap().id;
            staffing.remove_by_hand(id);
            let none = staffing
                .driven("chief.reopen", json!({ "project": staffing.project }))
                .await;
            assert_eq!(
                none,
                json!({ "ok": false, "error": format!("no chief in project {}", staffing.project) })
            );
            assert_eq!(staffing.launched(chief), opened + 1, "nothing opened");
        })
        .await;
}

/// The page's Try again now on a lead's card that is out is `member.back` with its handle, as
/// the chief's card's is: the lead is back.
#[tokio::test]
async fn member_back_brings_a_lead_that_is_out_back_as_it_brings_the_chief() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let made = staffing
                .add_lead(json!({ "harness": "claude-code", "model": "claude-opus-5-5", "effort": "high", "scope": "docs" , "ownHands": false }))
                .await;
            let id = made["lead"]["id"].as_i64().unwrap();
            staffing
                .rig
                .kit
                .ledger
                .borrow_mut()
                .mark_out(id, "2099-01-01T00:00:00.000Z", "out of quota")
                .unwrap();
            assert!(staffing.lead("lead-1").unwrap().out_until.is_some());
            let back = staffing
                .driven("member.back", json!({ "project": staffing.project, "participant": "lead-1" }))
                .await;
            assert_eq!(back["ok"], true, "{back}");
            assert_eq!(back["member"]["handle"], "lead-1");
            assert!(staffing.lead("lead-1").unwrap().out_until.is_none(), "back");
        })
        .await;
}

/// Before a lead is made the dialog says where its features will be built: a project whose
/// folder is no git repository's root can have no copy, and `copies.because` says why in the
/// feature record's words; one that can answers nothing.
#[tokio::test]
async fn copies_because_says_why_a_project_s_features_can_have_no_branch_of_their_own() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let answer = staffing
                .driven("copies.because", json!({ "project": staffing.project }))
                .await;
            assert_eq!(answer["ok"], true, "{answer}");
            let because = answer["noCopyBecause"].as_str().unwrap_or_default();
            assert!(!because.is_empty(), "{answer}");
            assert_eq!(
                Some(because.to_owned()),
                staffing
                    .rig
                    .kit
                    .dispatcher
                    .copies_because(staffing.project)
                    .await
                    .unwrap(),
                "the engine's own words"
            );
        })
        .await;
}

/// What a lead leads is words: a scope left out, null, a number or an object is refused in the
/// blank scope's words, by `lead.add` and by `lead.change`, and nothing is made, launched or
/// changed (the review of T-2537: each was made a lead leading "undefined", "null" or "[object
/// Object]"). `lead.add` needs `ownHands`, on or off, as the contracts' body has it.
#[tokio::test]
async fn a_scope_that_is_no_words_and_an_add_with_no_own_hands_are_refused_and_nothing_is_made() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let pick = json!({ "harness": "claude-code", "model": "claude-opus-5-5", "effort": "high" });
            let blank = json!({ "ok": false, "error": "a lead needs its scope: what it leads" });
            for scope in [None, Some(json!(null)), Some(json!(7)), Some(json!({ "a": 1 })), Some(json!(["x"]))] {
                let mut fields = pick.clone();
                fields["ownHands"] = json!(false);
                if let Some(scope) = scope.clone() {
                    fields["scope"] = scope;
                }
                let answer = staffing.add_lead(fields).await;
                assert_eq!(answer, blank, "lead.add with scope {scope:?}");
            }
            let mut fields = pick.clone();
            fields["scope"] = json!("docs");
            let no_hands = staffing.add_lead(fields).await;
            assert_eq!(
                no_hands,
                json!({ "ok": false, "error": "Do with your own hands is on (true) or off (false)" })
            );
            assert!(staffing.lead("lead-1").is_none(), "nothing made");
            assert_eq!(staffing.launched("lead-1"), 0, "nothing launched");
            let mut fields = pick.clone();
            fields["scope"] = json!("docs");
            fields["ownHands"] = json!(true);
            let made = staffing.add_lead(fields).await;
            let id = made["lead"]["id"].as_i64().unwrap();
            for scope in [json!(null), json!(7), json!({ "a": 1 })] {
                let answer = staffing
                    .driven("lead.change", json!({ "project": staffing.project, "lead": id, "scope": scope }))
                    .await;
                assert_eq!(answer, blank, "lead.change with scope {scope}");
            }
            assert_eq!(
                staffing.lead("lead-1").unwrap().lead.map(|lead| lead.scope),
                Some("docs".to_owned())
            );
        })
        .await;
}
