//! `GET /api/staff`: the project's members, each with the harness, model and effort it
//! runs on itself (harness-models); not the chief, not a member's sessions.

use std::rc::Rc;

use hyper::Method;
use serde_json::json;

use crate::api::context::Context;
use crate::api::routes::tests::support::open_task;
use crate::testing::{scene, Scene};

async fn staff(scene: &Scene, context: &Rc<Context>) -> (u16, serde_json::Value) {
    let screens = crate::screens::testing::inert();
    crate::testing::said(
        crate::api::handle(
            context,
            &screens,
            crate::testing::request(Method::GET, "/api/staff", Some(&scene.chief), ""),
        )
        .await,
    )
}

#[tokio::test]
async fn a_member_is_said_with_its_roles_tier_harness_and_the_model_and_effort_it_runs_on() {
    let scene = scene();
    let (status, said) = staff(&scene, &scene.context).await;
    assert_eq!(status, 200);
    assert_eq!(
        said["members"].to_string(),
        r#"[{"handle":"zeus","role":"worker","roles":["worker"],"tier":"standard","harness":"claude-code","harnessName":"Claude Code","model":"claude-sonnet-5","nameApart":false,"modelName":"zeus","effort":null}]"#
    );
    // The slots, in the registry's order, each with its holders: 32 tiered and the image
    // designer's one with no tier; the empty ones are there too.
    let slots = said["slots"].as_array().unwrap();
    assert_eq!(slots.len(), 33);
    assert_eq!(
        slots[2],
        serde_json::json!({ "role": "worker", "tier": "standard", "holders": ["zeus"] })
    );
    assert_eq!(
        slots[1],
        serde_json::json!({ "role": "worker", "tier": "complex", "holders": [] })
    );
    assert_eq!(
        slots[32],
        serde_json::json!({ "role": "designer", "tier": null, "holders": [] })
    );
    assert_eq!(scene.kicks.get(), 0);
}

/// A slot the update left several members in says every holder, in the order they joined: four
/// holders, never cut at two or at three, and the slot after it is its own.
#[tokio::test]
async fn a_slot_four_members_hold_says_all_four_holders() {
    let _slots = cf_ledger::testing::slot_rule_off();
    let scene = scene();
    for name in ["hera", "ares", "pan"] {
        scene
            .context
            .ledger
            .borrow_mut()
            .add_member(
                scene.project.id,
                &cf_ledger::NewMember {
                    model: None,
                    effort: None,
                    model_name: Some(name.to_owned()),
                    harness: "claude-code".to_owned(),
                    designer: false,
                    roles: vec!["worker".to_owned()],
                    tier: "standard".to_owned(),
                },
            )
            .unwrap();
    }
    let (_, said) = staff(&scene, &scene.context).await;
    assert_eq!(
        said["slots"][2],
        serde_json::json!({
            "role": "worker", "tier": "standard",
            "holders": ["zeus", "hera", "ares", "pan"]
        })
    );
    assert_eq!(said["slots"][3]["holders"], serde_json::json!([]));
}

#[tokio::test]
async fn staff_says_own_hands_only_while_the_person_has_it_on() {
    let scene = scene();
    assert!(staff(&scene, &scene.context)
        .await
        .1
        .get("ownHands")
        .is_none());
    scene
        .context
        .ledger
        .borrow_mut()
        .set_own_hands(scene.project.id, true)
        .unwrap();
    assert_eq!(staff(&scene, &scene.context).await.1["ownHands"], true);
    scene
        .context
        .ledger
        .borrow_mut()
        .set_own_hands(scene.project.id, false)
        .unwrap();
    assert!(staff(&scene, &scene.context)
        .await
        .1
        .get("ownHands")
        .is_none());
}

#[tokio::test]
async fn staff_returns_each_leads_scope_whole() {
    let scene = scene();
    let scope = "🐝".repeat(5_000);
    scene
        .context
        .ledger
        .borrow_mut()
        .add_lead(
            scene.project.id,
            &cf_ledger::NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: scope.clone(),
                own_hands: true,
            },
        )
        .unwrap();
    let (_, said) = staff(&scene, &scene.context).await;
    assert_eq!(said["leads"][0]["handle"], "lead-1");
    assert_eq!(said["leads"][0]["scope"], scope);
    assert_eq!(said["leads"][0]["ownHands"], true);
}

#[tokio::test]
async fn a_member_on_its_harness_s_default_says_so_and_a_tester_its_roles() {
    let scene = scene();
    scene
        .context
        .ledger
        .borrow_mut()
        .add_member(
            scene.project.id,
            &cf_ledger::NewMember {
                model: None,
                effort: None,
                model_name: None,
                harness: "codex".to_owned(),
                designer: false,
                roles: vec!["tester".to_owned(), "worker".to_owned()],
                tier: "light".to_owned(),
            },
        )
        .unwrap();
    let (_, said) = staff(&scene, &scene.context).await;
    let tess = &said["members"][1];
    assert_eq!(tess["handle"], "codex-default");
    // Its name holds no model: `cf staff` says what it runs on.
    assert_eq!(tess["nameApart"], true);
    assert_eq!(
        (&tess["model"], &tess["modelName"], &tess["effort"]),
        (&json!(null), &json!("Codex default"), &json!(null))
    );
    assert_eq!(tess["role"], "tester");
    assert_eq!(tess["roles"], json!(["tester", "worker"]));
}

#[tokio::test]
async fn the_staff_is_the_members_and_not_the_chief_nor_the_windows_the_daemon_opened() {
    let scene = scene();
    // The daemon gives an open task to a new window of zeus: a session of it.
    let number = open_task(&scene);
    {
        let mut ledger = scene.context.ledger.borrow_mut();
        let project = ledger.project(scene.project.id).unwrap().unwrap();
        let zeus = project
            .participants
            .iter()
            .find(|p| p.handle == "zeus")
            .unwrap();
        ledger
            .assign_task(scene.project.id, number, zeus.id)
            .unwrap();
        assert!(ledger
            .project(scene.project.id)
            .unwrap()
            .unwrap()
            .participants
            .iter()
            .any(|p| p.member_id.is_some()));
    }
    let (_, said) = staff(&scene, &scene.context).await;
    let handles: Vec<&str> = said["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|member| member["handle"].as_str().unwrap())
        .collect();
    assert_eq!(handles, ["zeus"]);
}

#[tokio::test]
async fn an_image_designer_is_said_with_no_tier_because_a_design_task_has_none() {
    let scene = scene();
    scene
        .context
        .ledger
        .borrow_mut()
        .add_member(
            scene.project.id,
            &cf_ledger::NewMember {
                model: None,
                effort: None,
                model_name: None,
                harness: "codex".to_owned(),
                designer: true,
                roles: vec!["designer".to_owned()],
                tier: "light".to_owned(),
            },
        )
        .unwrap();
    let (_, said) = staff(&scene, &scene.context).await;
    let designer = said["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["role"] == "designer")
        .expect("the designer");
    assert_eq!(designer["tier"], json!(null), "{designer}");
    assert_eq!(designer["modelName"], "Codex default");
    assert_eq!(
        said["members"][0]["tier"], "standard",
        "a worker's tier is said"
    );
}

#[tokio::test]
async fn a_member_whose_roles_have_no_tier_is_said_with_none_and_one_with_a_role_with_tiers_with_its_own(
) {
    // Several members in one slot, as the update leaves it: the kit's staff stands them in
    // for one another, and the slot is not what this test is about.
    let _slots = cf_ledger::testing::slot_rule_off();
    // The scout of the table's seam: a role with no tier that is no image agent. The ledger's
    // CHECKs name the five roles of today alone, so they are off for its rows.
    let _scout = cf_ledger::roles::seam::put(&cf_ledger::roles::seam::WITH_A_SCOUT);
    let scene = scene();
    scene
        .context
        .ledger
        .borrow()
        .sqlite()
        .execute_batch("PRAGMA ignore_check_constraints = ON")
        .unwrap();
    for (name, roles, tier) in [
        ("argus", &["scout"][..], "light"),
        ("castor", &["worker", "scout"][..], "complex"),
    ] {
        scene
            .context
            .ledger
            .borrow_mut()
            .add_member(
                scene.project.id,
                &cf_ledger::NewMember {
                    model: None,
                    effort: None,
                    model_name: Some(name.to_owned()),
                    harness: "claude-code".to_owned(),
                    designer: false,
                    roles: roles.iter().map(|role| (*role).to_owned()).collect(),
                    tier: tier.to_owned(),
                },
            )
            .unwrap();
    }
    let (_, said) = staff(&scene, &scene.context).await;
    let tiers: Vec<(serde_json::Value, serde_json::Value)> = said["members"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|member| {
            member["roles"]
                .as_array()
                .is_some_and(|roles| roles.contains(&json!("scout")))
        })
        .map(|member| (member["roles"].clone(), member["tier"].clone()))
        .collect();
    assert_eq!(
        tiers,
        [
            (json!(["scout"]), json!(null)),
            (json!(["worker", "scout"]), json!("complex")),
        ]
    );
}

#[tokio::test]
async fn bkv05_staff_carries_the_backup_owner_and_each_vacation() {
    let scene = scene();
    let backup = scene
        .context
        .ledger
        .borrow_mut()
        .add_backup(
            scene.project.id,
            "zeus",
            &cf_ledger::NewMember {
                harness: "codex".into(),
                model: Some("gpt-6-astra".into()),
                model_name: Some("gpt-6-astra".into()),
                effort: None,
                designer: false,
                roles: vec!["worker".into()],
                tier: "standard".into(),
            },
        )
        .unwrap();
    scene
        .context
        .ledger
        .borrow_mut()
        .send_on_vacation(scene.project.id, "zeus", &[])
        .unwrap();
    scene
        .context
        .ledger
        .borrow_mut()
        .send_on_vacation(scene.project.id, &backup.handle, &[])
        .unwrap();
    let (_, said) = staff(&scene, &scene.context).await;
    let members = said["members"].as_array().unwrap();
    let owner = members
        .iter()
        .find(|member| member["handle"] == "zeus")
        .unwrap();
    let cover = members
        .iter()
        .find(|member| member["handle"] == backup.handle)
        .unwrap();
    assert!(owner["vacationSince"].is_string(), "{owner}");
    assert!(cover["vacationSince"].is_string(), "{cover}");
    assert_eq!(cover["backupOf"], "zeus", "{cover}");
}

#[tokio::test]
async fn staff_exposes_a_live_account_hold_and_its_safe_reason() {
    let scene = scene();
    let zeus = scene
        .project
        .participants
        .iter()
        .find(|p| p.handle == "zeus")
        .unwrap();
    scene
        .context
        .ledger
        .borrow_mut()
        .mark_out_with_form(
            zeus.id,
            "9999-12-31T23:59:59.998Z",
            "account unavailable",
            cf_proto::hold::HoldForm::checked("billing", None, Some("credit_balance_too_low")),
        )
        .unwrap();
    let (_, said) = staff(&scene, &scene.context).await;
    let row = &said["members"][0];
    assert_eq!(row["outKind"], "account", "{row}");
    assert_eq!(row["outForm"]["code"], "credit_balance_too_low", "{row}");
}

#[tokio::test]
async fn staff_exposes_a_current_quota_hold_but_not_an_expired_one() {
    let scene = scene();
    let zeus = scene
        .project
        .participants
        .iter()
        .find(|p| p.handle == "zeus")
        .unwrap();
    scene
        .context
        .ledger
        .borrow_mut()
        .mark_out_with_kind(
            zeus.id,
            "2099-01-01T00:00:00.000Z",
            "out of quota",
            cf_ledger::HoldKind::Quota,
        )
        .unwrap();
    let (_, said) = staff(&scene, &scene.context).await;
    assert_eq!(said["members"][0]["outUntil"], "2099-01-01T00:00:00.000Z");
    assert_eq!(said["members"][0]["outKind"], "quota");
    scene
        .context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET out_until = '2000-01-01T00:00:00.000Z' WHERE id = ?",
            [zeus.id],
        )
        .unwrap();
    let (_, said) = staff(&scene, &scene.context).await;
    assert!(said["members"][0].get("outUntil").is_none());
}

#[tokio::test]
async fn staff_shows_work_currently_assigned_to_a_backup() {
    let scene = scene();
    let backup = scene
        .context
        .ledger
        .borrow_mut()
        .add_backup(
            scene.project.id,
            "zeus",
            &cf_ledger::NewMember {
                harness: "codex".into(),
                model: Some("gpt-6-astra".into()),
                model_name: Some("gpt-6-astra".into()),
                effort: None,
                designer: false,
                roles: vec!["worker".into()],
                tier: "standard".into(),
            },
        )
        .unwrap();
    let task = open_task(&scene);
    scene
        .context
        .ledger
        .borrow_mut()
        .assign_task(scene.project.id, task, backup.id)
        .unwrap();
    let (_, said) = staff(&scene, &scene.context).await;
    let row = said["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["handle"] == backup.handle)
        .unwrap();
    assert_eq!(row["backupTasks"], json!([task]), "{row}");
}

/// With a lead, the staff says the coordinators beside the members (leads step 11c): the chief
/// and each lead with the harness, model and effort it runs on and its own hands, and what each
/// lead leads whole. The members and the slots are as they were.
#[tokio::test]
async fn with_a_lead_the_coordinators_are_said_with_what_they_run_on_and_each_scope_whole() {
    let scene = scene();
    let (_, before) = staff(&scene, &scene.context).await;
    let scope = format!("Payments:{}", " cf staff".repeat(560));
    assert!(scope.chars().count() > 5_000);
    scene
        .context
        .ledger
        .borrow_mut()
        .add_lead(
            scene.project.id,
            &cf_ledger::NewLead {
                harness: "codex".into(),
                model: Some("gpt-6-astra".into()),
                effort: Some("high".into()),
                model_name: None,
                scope: scope.clone(),
                own_hands: false,
            },
        )
        .unwrap();
    let (status, said) = staff(&scene, &scene.context).await;
    assert_eq!(status, 200);
    assert_eq!(said["members"], before["members"]);
    assert_eq!(said["slots"], before["slots"]);
    assert_eq!(
        said["chief"],
        json!({
            "handle": "chief", "harness": "claude-code", "harnessName": "Claude Code",
            "model": "mybuilder", "modelName": "mybuilder", "effort": null, "ownHands": false,
        })
    );
    assert_eq!(
        said["leads"],
        json!([{
            "handle": "lead-1", "harness": "codex", "harnessName": "Codex",
            "model": "gpt-6-astra", "modelName": "gpt-6-astra", "effort": "high",
            "ownHands": false, "scope": scope,
        }])
    );
    assert_eq!(scene.kicks.get(), 0);
}

/// A lead added to the scene, on `model` (none: its harness's default), with `own_hands`.
fn add_lead(scene: &Scene, model: Option<&str>) -> cf_ledger::ParticipantView {
    scene
        .context
        .ledger
        .borrow_mut()
        .add_lead(
            scene.project.id,
            &cf_ledger::NewLead {
                harness: "claude-code".into(),
                model: model.map(str::to_owned),
                effort: None,
                model_name: None,
                scope: "payments".into(),
                own_hands: false,
            },
        )
        .unwrap()
}

/// `/api/staff` as `token` reads it.
async fn staff_as(scene: &Scene, token: &str) -> (u16, serde_json::Value) {
    let screens = crate::screens::testing::inert();
    crate::testing::said(
        crate::api::handle(
            &scene.context,
            &screens,
            crate::testing::request(Method::GET, "/api/staff", Some(token), ""),
        )
        .await,
    )
}

/// The project's own-hands switch is the chief's: with leads and no chief nothing reads it
/// (leads contracts, section 1), so the staff says neither a chief nor the switch.
#[tokio::test]
async fn with_leads_and_no_chief_the_staff_says_no_chief_and_no_chief_s_own_hands() {
    let scene = scene();
    let lead = add_lead(&scene, None);
    {
        let mut ledger = scene.context.ledger.borrow_mut();
        ledger.set_own_hands(scene.project.id, true).unwrap();
        ledger
            .sqlite()
            .execute(
                "UPDATE participant SET left_at = '2026-12-06T09:00:00.000Z' WHERE project_id = ? AND role = 'chief'",
                [scene.project.id],
            )
            .unwrap();
    }
    let token = scene
        .context
        .credentials
        .issue(scene.project.id, lead.id)
        .unwrap();
    let (status, said) = staff_as(&scene, &token).await;
    assert_eq!(status, 200);
    assert_eq!(said["leads"][0]["handle"], "lead-1");
    assert!(said.get("chief").is_none(), "{said}");
    assert!(said.get("ownHands").is_none(), "{said}");
}

/// A coordinator that needs an edit is said to run on no model, never on its harness's
/// default; one on its harness's default is said so.
#[tokio::test]
async fn a_coordinator_that_needs_an_edit_is_said_so_and_one_on_its_default_says_its_default() {
    let scene = scene();
    add_lead(&scene, None);
    scene
        .context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET needs_edit = 1, model = NULL, model_name = NULL WHERE project_id = ? AND role = 'chief'",
            [scene.project.id],
        )
        .unwrap();
    let (_, said) = staff(&scene, &scene.context).await;
    assert_eq!(
        said["chief"]["modelName"],
        cf_ledger::handles::NEEDS_AN_EDIT
    );
    assert_eq!(said["leads"][0]["modelName"], "Claude Code default");
}
