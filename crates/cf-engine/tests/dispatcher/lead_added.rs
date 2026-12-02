//! A lead the person adds (leads step 13a, the page's `lead.add`; design section 9, "a lead is
//! made: launched with it"): its row, and in an open project its window launched with it, on its
//! harness, as a lead, with nothing to deliver; the chief's window and every member's untouched.
//! In a closed project nothing is launched: the Resume opens it after the chief. A fourth is
//! refused and launches nothing. The person's reopen of a removed lead is refused `lead-removed`.

use cf_engine::testing::{Context, Made};
use cf_ledger::NewLead;
use serde_json::Value;

fn lead(harness: &str, scope: &str) -> NewLead {
    NewLead {
        harness: harness.to_owned(),
        model: Some("claude-opus-5".to_owned()),
        effort: None,
        model_name: None,
        scope: scope.to_owned(),
        own_hands: false,
    }
}

fn passes(context: &Context) {
    for _ in 0..6 {
        context.pass().unwrap();
    }
}

fn launches(context: &Context, handle: &str) -> Vec<Value> {
    context
        .adapter
        .prepared()
        .into_iter()
        .filter(|launch| launch["participant"]["handle"] == handle)
        .collect()
}

fn every_harness() -> Context {
    Context::made(Made {
        harnesses: vec!["claude-code", "codex", "pi", "devin", "muse"],
        ..Made::default()
    })
}

#[test]
fn a_lead_added_to_an_open_project_is_launched_with_it_on_its_harness_and_nothing_else_moves() {
    for harness in ["claude-code", "codex", "pi", "devin", "muse"] {
        let context = every_harness();
        let project = context.with_staff(&["zeus"]);
        passes(&context);
        let chief = context
            .project(project.id)
            .participants
            .into_iter()
            .find(|p| p.role == "chief")
            .expect("the chief");
        assert!(
            context.dispatcher.pane(chief.id).is_some(),
            "the chief is open"
        );
        let before = context.adapter.prepared().len();
        let added = context
            .add_lead(project.id, lead(harness, "the reports"))
            .expect("added");
        assert_eq!(
            (added.handle.as_str(), added.role.as_str()),
            ("lead-1", "lead")
        );
        passes(&context);
        let launched: Vec<Value> = context.adapter.prepared()[before..].to_vec();
        assert_eq!(
            launched.len(),
            1,
            "{harness}: one launch, the lead's: {launched:?}"
        );
        assert_eq!(launched[0]["participant"]["handle"], "lead-1", "{harness}");
        let on_its_harness: Vec<_> = context
            .recorder
            .calls(&format!("adapter:{harness}"), &["prepare"])
            .into_iter()
            .filter(|(_, args)| args.to_string().contains("lead-1"))
            .collect();
        assert_eq!(
            on_its_harness.len(),
            1,
            "{harness}: prepared by its own harness"
        );
        assert_eq!(launched[0]["role"], "lead", "{harness}");
        assert!(
            launched[0]["message"].is_null(),
            "{harness}: nothing to deliver"
        );
        assert!(
            context.dispatcher.pane(added.id).is_some(),
            "{harness}: its window is up"
        );
        assert!(
            context.dispatcher.pane(chief.id).is_some(),
            "{harness}: the chief still open"
        );
        assert_eq!(
            launches(&context, "chief").len(),
            1,
            "{harness}: the chief not relaunched"
        );
        context.close();
    }
}

#[test]
fn a_lead_added_to_a_closed_project_opens_at_the_resume_after_the_chief() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]);
    passes(&context);
    context.close_project(project.id).unwrap();
    passes(&context);
    let before = context.adapter.prepared().len();
    let added = context
        .add_lead(project.id, lead("claude-code", "the reports"))
        .expect("added to a closed project");
    passes(&context);
    assert_eq!(context.adapter.prepared().len(), before, "nothing launched");
    assert!(context.dispatcher.pane(added.id).is_none());
    context.resume_project(project.id).unwrap();
    passes(&context);
    let order: Vec<String> = context.adapter.prepared()[before..]
        .iter()
        .map(|launch| launch["participant"]["handle"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(order, ["chief", "lead-1"]);
    assert!(context.dispatcher.pane(added.id).is_some());
    context.close();
}

#[test]
fn a_fourth_lead_is_refused_and_launches_nothing() {
    let context = Context::new();
    let project = context.with_staff(&[]);
    passes(&context);
    for scope in ["a", "b", "c"] {
        context
            .add_lead(project.id, lead("claude-code", scope))
            .unwrap();
        passes(&context);
    }
    let before = context.adapter.prepared().len();
    let participants = context.project(project.id).participants.len();
    let refused = context
        .add_lead(project.id, lead("claude-code", "d"))
        .expect_err("a fourth");
    assert!(
        refused
            .to_string()
            .contains("a project has at most 3 leads: remove one first"),
        "{refused}"
    );
    passes(&context);
    assert_eq!(context.adapter.prepared().len(), before);
    assert_eq!(context.project(project.id).participants.len(), participants);
    context.close();
}

#[test]
fn the_person_s_reopen_of_a_removed_lead_is_refused_lead_removed_and_opens_nothing() {
    let context = Context::new();
    let project = context.with_staff(&[]);
    passes(&context);
    let added = context
        .add_lead(project.id, lead("claude-code", "the reports"))
        .unwrap();
    passes(&context);
    context.exit("lead-1");
    passes(&context);
    context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-02T10:00:00.000Z' WHERE id = ?",
            [added.id],
        )
        .expect("removed by hand, as only step 10c's removal will");
    let before = context.adapter.prepared().len();
    let refused = context
        .reopen_lead(project.id, added.id)
        .expect_err("removed");
    assert_eq!(refused.to_string(), "@lead-1 was removed");
    passes(&context);
    assert_eq!(context.adapter.prepared().len(), before);
    context.close();
}
