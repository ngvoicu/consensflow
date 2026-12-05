//! The human's approve and decline on the page, and the setting that holds
//! what agents give one another: nothing is passed on in a project that is
//! closed; what is not at the gate can be neither passed on nor declined; what
//! can only be passed on says so when it is declined; a decision wakes the
//! dispatcher; and approval switched off leaves what waits where it is. Not
//! held to a Node recording. The real dispatcher stands behind the page.

use super::reading::home_with;
use super::*;

/// The page over a project whose human approves every hand-off, with a task
/// given to zeus whose brief waits at the gate.
struct Held {
    _daemon: Bridge,
    app: Bridge,
    rig: Rig,
    project: i64,
    brief: i64,
    _home: tempfile::TempDir,
}

fn held() -> Held {
    let (home, env) = home_with("[]");
    let rig = rig_over(env, None);
    let (daemon, app) = bridge_pair_over(&rig.spawn);
    register(&daemon, &rig.page, &rig.spawn);
    let context = &rig.kit;
    let project = context.with_staff(&["zeus"]).id;
    context.ledger.borrow_mut().set_gate(project, true).unwrap();
    let brief = context.give(project, "zeus", "Parser").message.unwrap().id;
    assert_eq!(context.message(brief).state, "gated");
    Held {
        _home: home,
        _daemon: daemon,
        app,
        rig,
        project,
        brief,
    }
}

#[tokio::test]
async fn nothing_is_passed_on_in_a_closed_project_until_it_is_resumed() {
    LocalSet::new()
        .run_until(async {
            let held = held();
            let context = &held.rig.kit;
            context.close_project(held.project).unwrap();
            let refused = ask(
                &held.app,
                "message.approve",
                json!({ "message": held.brief }),
            )
            .await;
            assert_eq!(
                refused,
                json!({ "ok": false, "error": "app is closed: resume it first" })
            );
            assert_eq!(context.message(held.brief).state, "gated");
            assert_eq!(
                held.rig.kicks.get(),
                0,
                "nothing succeeded, nothing is woken"
            );

            context.resume_project(held.project).unwrap();
            let passed = ask(
                &held.app,
                "message.approve",
                json!({ "message": held.brief }),
            )
            .await;
            assert_eq!(passed["ok"], true, "{passed}");
            assert_eq!(passed["message"]["state"], "queued");
            assert_eq!(held.rig.kicks.get(), 1, "the dispatcher is woken once");
        })
        .await;
}

#[tokio::test]
async fn a_message_that_is_not_at_the_gate_is_neither_passed_on_nor_declined() {
    LocalSet::new()
        .run_until(async {
            let held = held();
            let id = held.brief;
            let approve = |message: i64| json!({ "message": message });
            let passed = ask(&held.app, "message.approve", approve(id)).await;
            assert_eq!(passed["ok"], true, "{passed}");
            // Passed on once: it is the recipient's now.
            for operation in ["message.approve", "message.decline"] {
                assert_eq!(
                    ask(&held.app, operation, approve(id)).await,
                    json!({ "ok": false, "error": format!("message {id} is queued, not gated") }),
                    "{operation}"
                );
            }
            for operation in ["message.approve", "message.decline"] {
                assert_eq!(
                    ask(&held.app, operation, approve(9_999)).await,
                    json!({ "ok": false, "error": "no message 9999" }),
                    "{operation}"
                );
            }
            assert_eq!(held.rig.kicks.get(), 1, "only the first one succeeded");
        })
        .await;
}

#[tokio::test]
async fn a_question_a_note_and_a_result_can_only_be_passed_on_and_the_human_is_told_so() {
    LocalSet::new()
        .run_until(async {
            let held = held();
            let context = &held.rig.kit;
            // The brief is passed on and received: the task is at work.
            {
                let mut ledger = context.ledger.borrow_mut();
                ledger.approve_message(held.brief, "human").unwrap();
                ledger.begin_delivery(held.brief).unwrap();
                ledger
                    .confirm_delivery(held.brief, Some(&json!({ "item": "i-1" })))
                    .unwrap();
            }
            let question = context.ask(held.project, "zeus", "chief", 1, "Which format?");
            let note = context.note(held.project, "zeus", "chief", "Mind the tests");
            let held_for_the_human = [(question.id, "question"), (note.id, "note")];
            for (id, kind) in held_for_the_human {
                assert_eq!(context.message(id).state, "gated", "{kind}");
                assert_eq!(
                    ask(&held.app, "message.decline", json!({ "message": id })).await,
                    json!({ "ok": false, "error": format!("a {kind} is passed on, not declined") }),
                    "{kind}"
                );
                assert_eq!(context.message(id).state, "gated", "{kind}");
            }
            assert_eq!(held.rig.kicks.get(), 0);
            // Each is the human's to pass on.
            for (id, kind) in held_for_the_human {
                let passed = ask(&held.app, "message.approve", json!({ "message": id })).await;
                assert_eq!(passed["message"]["state"], "queued", "{kind}: {passed}");
            }
            // A result ends the window's question, so test the result at the gate
            // after the human has decided the question and note.
            let result = context
                .ledger
                .borrow_mut()
                .record_result(held.project, 1, "Parser done")
                .unwrap()
                .message
                .unwrap();
            assert_eq!(context.message(result.id).state, "gated");
            assert_eq!(
                ask(
                    &held.app,
                    "message.decline",
                    json!({ "message": result.id })
                )
                .await,
                json!({ "ok": false, "error": "a result is passed on, not declined" })
            );
            let passed = ask(
                &held.app,
                "message.approve",
                json!({ "message": result.id }),
            )
            .await;
            assert_eq!(passed["message"]["state"], "queued", "{passed}");
        })
        .await;
}

#[tokio::test]
async fn a_declined_brief_is_cancelled_with_its_task_and_the_dispatcher_is_woken() {
    LocalSet::new()
        .run_until(async {
            let held = held();
            let declined = ask(
                &held.app,
                "message.decline",
                json!({ "message": held.brief }),
            )
            .await;
            assert_eq!(declined["ok"], true, "{declined}");
            assert_eq!(declined["message"]["state"], "cancelled");
            let context = &held.rig.kit;
            assert_eq!(context.task(held.project, 1).task.state, "cancelled");
            assert_eq!(held.rig.kicks.get(), 1);
        })
        .await;
}

#[tokio::test]
async fn approval_switched_off_on_the_page_wakes_the_dispatcher_and_leaves_what_waits_at_the_gate()
{
    LocalSet::new()
        .run_until(async {
            let held = held();
            let off = ask(
                &held.app,
                "project.gate",
                json!({ "project": held.project, "gate": false }),
            )
            .await;
            assert_eq!(off["ok"], true, "{off}");
            assert_eq!(off["project"]["gate"], false);
            assert_eq!(held.rig.kicks.get(), 1);
            let context = &held.rig.kit;
            assert_eq!(
                context.message(held.brief).state,
                "gated",
                "what was held is still the human's to decide"
            );
            let board = ask(&held.app, "board.get", json!({ "project": held.project })).await;
            assert_eq!(board["board"]["project"]["gate"], false);
            assert_eq!(board["board"]["gated"][0]["id"], held.brief);
        })
        .await;
}

/// A lead's feature in `held`'s project, its copy named and made in the ledger alone, looked
/// at, and its landing held at the gate: the feature's number and the held message.
fn held_landing(held: &Held) -> (i64, i64) {
    let context = &held.rig.kit;
    let mut ledger = context.ledger.borrow_mut();
    let lead = ledger
        .add_lead(
            held.project,
            &cf_ledger::NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the site".into(),
                own_hands: false,
            },
        )
        .unwrap()
        .handle;
    let number = ledger
        .open_feature(
            held.project,
            &cf_ledger::NewFeature {
                owner: lead.clone(),
                requester: lead.clone(),
                brief: "Resume".into(),
                ..cf_ledger::NewFeature::default()
            },
        )
        .unwrap()
        .number;
    let copy = ledger
        .copies(held.project)
        .unwrap()
        .into_iter()
        .find(|copy| copy.task_number == number)
        .unwrap()
        .id;
    ledger
        .copy_named(
            copy,
            &cf_ledger::Named {
                folder: "/nowhere/copies/T".into(),
                branch: format!("cf/T-{number}"),
                base: "b0".into(),
            },
        )
        .unwrap();
    ledger.copy_made(copy, &[]).unwrap();
    ledger
        .looked(
            held.project,
            number,
            &lead,
            &cf_ledger::Look {
                head: "x1".into(),
                target: "h0".into(),
                branch: "main".into(),
            },
        )
        .unwrap();
    let cf_ledger::LandingPlan::Held { message } = ledger
        .begin_landing(held.project, number, &lead, false)
        .unwrap()
    else {
        panic!("the gate holds it");
    };
    (number, message.id)
}

#[tokio::test]
async fn the_persons_approval_of_a_held_landing_is_the_engines_landing_and_its_owner_is_told() {
    LocalSet::new()
        .run_until(async {
            let held = held();
            let (number, landing) = held_landing(&held);
            let passed = ask(&held.app, "message.approve", json!({ "message": landing })).await;
            // The engine tried to land it (this project's folder is no repository): the
            // held note is read, never delivered, and its owner hears why nothing landed.
            assert_eq!(passed["ok"], true, "{passed}");
            assert_eq!(passed["message"]["state"], "read");
            let context = &held.rig.kit;
            let told: Vec<String> = context
                .task(held.project, number)
                .messages
                .into_iter()
                .filter(|message| message.body.starts_with("The person approved"))
                .map(|message| message.body)
                .collect();
            assert_eq!(told.len(), 1, "{told:?}");
            assert!(told[0].contains("nothing landed"), "{}", told[0]);
        })
        .await;
}

#[tokio::test]
async fn the_persons_decline_of_a_held_landing_withdraws_it_and_tells_its_owner() {
    LocalSet::new()
        .run_until(async {
            let held = held();
            let (number, landing) = held_landing(&held);
            let declined = ask(&held.app, "message.decline", json!({ "message": landing })).await;
            assert_eq!(declined["ok"], true, "{declined}");
            assert_eq!(declined["message"]["state"], "cancelled");
            let context = &held.rig.kit;
            assert!(context
                .task(held.project, number)
                .messages
                .iter()
                .any(|message| message.body
                    == format!("@human declined T-{number}'s landing: nothing landed.")));
        })
        .await;
}
