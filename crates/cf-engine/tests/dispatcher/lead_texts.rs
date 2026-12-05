//! What a lead's window is given of the project's settings (leads step 7, its review's fix
//! round): its own switch decides its own text, and a change of the roles its staff holds
//! includes the integrator, which may prepare a lead's landing.

use cf_engine::testing::Context;
use cf_ledger::{NewLead, NewMember, ProjectView};
use serde_json::{json, Value};

const RULES: &str = "- Push to origin only, never to upstream.";

fn passes(context: &Context) {
    for _ in 0..8 {
        context.pass().unwrap();
    }
}

/// A project with the chief and a worker, and a lead added to it.
fn with_a_lead(context: &Context, own_hands: bool) -> (ProjectView, i64) {
    let project = context
        .open_project(json!({
            "directory": "/work/app",
            "name": "app",
            "chief": { "harness": "claude-code", "model": "diana" },
            "staff": [{ "agent": "zeus", "harness": "claude-code", "roles": ["worker"], "tier": "standard" }],
        }))
        .unwrap()
        .expect("the project");
    let lead = context
        .ledger
        .borrow_mut()
        .add_lead(
            project.id,
            &NewLead {
                harness: "claude-code".to_owned(),
                model: Some("claude-opus-5".to_owned()),
                effort: None,
                model_name: None,
                scope: "payment reports".to_owned(),
                own_hands,
            },
        )
        .unwrap();
    (project, lead.id)
}

/// The human's note opens the lead's window; it answers and rests.
fn opened_and_at_rest(context: &Context, project: &ProjectView) {
    context.note(project.id, "human", "lead-1", "Review the report.");
    passes(context);
    context.adapter.answer("lead-1", "Read.");
    context.adapter.answer("chief", "Read.");
    passes(context);
}

fn instructions_of_the_lead(context: &Context) -> String {
    let launches: Vec<Value> = context
        .adapter
        .prepared()
        .into_iter()
        .filter(|launch| launch["role"] == "lead")
        .collect();
    launches.last().expect("the lead was launched")["instructions"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_lead_s_own_switch_decides_its_text_and_the_chief_s_switch_never_does() {
    for (chief_own_hands, lead_own_hands) in
        [(false, false), (true, false), (false, true), (true, true)]
    {
        let context = Context::new();
        let (project, _) = with_a_lead(&context, lead_own_hands);
        context
            .ledger
            .borrow_mut()
            .set_staff_rules(project.id, Some(RULES))
            .unwrap();
        context
            .ledger
            .borrow_mut()
            .set_own_hands(project.id, chief_own_hands)
            .unwrap();
        opened_and_at_rest(&context, &project);
        assert_eq!(
            instructions_of_the_lead(&context).contains(RULES),
            !lead_own_hands,
            "chief {chief_own_hands}, lead {lead_own_hands}"
        );
        context.close();
    }
}

#[test]
fn a_chief_s_switch_turned_while_a_lead_is_open_tells_the_lead_nothing() {
    let context = Context::new();
    let (project, lead) = with_a_lead(&context, false);
    context
        .ledger
        .borrow_mut()
        .set_staff_rules(project.id, Some(RULES))
        .unwrap();
    opened_and_at_rest(&context, &project);
    context
        .ledger
        .borrow_mut()
        .set_own_hands(project.id, true)
        .unwrap();
    passes(&context);
    assert!(context
        .ledger
        .borrow()
        .role_notes_to(lead)
        .unwrap()
        .is_empty());
    context.close();
}

#[test]
fn a_leads_switch_tells_it_and_the_chief_but_not_its_sibling() {
    let context = Context::new();
    let (project, first) = with_a_lead(&context, false);
    let second = context
        .ledger
        .borrow_mut()
        .add_lead(
            project.id,
            &NewLead {
                harness: "claude-code".to_owned(),
                model: None,
                effort: None,
                model_name: None,
                scope: "mobile".to_owned(),
                own_hands: false,
            },
        )
        .unwrap()
        .id;
    opened_and_at_rest(&context, &project);
    context.note(project.id, "human", "lead-2", "Review mobile.");
    passes(&context);
    context.adapter.answer("lead-2", "Read.");
    passes(&context);
    let chief = context.id(project.id, "chief");
    let count = |id| context.ledger.borrow().role_notes_to(id).unwrap().len();
    let before = (count(first), count(chief), count(second));
    context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE lead SET own_hands = 1 WHERE participant_id = ?",
            [first],
        )
        .unwrap();
    passes(&context);
    assert_eq!(count(first), before.0 + 1);
    assert_eq!(count(chief), before.1 + 1);
    assert_eq!(count(second), before.2);
    context.close();
}

/// A member of `agent` joins in `role`.
fn joins(context: &Context, project: i64, agent: &str, role: &str) {
    context
        .ledger
        .borrow_mut()
        .add_member(
            project,
            &NewMember {
                model: None,
                effort: None,
                model_name: Some(agent.to_owned()),
                harness: "claude-code".to_owned(),
                designer: false,
                roles: vec![role.to_owned()],
                tier: "standard".to_owned(),
            },
        )
        .unwrap();
}

#[test]
fn a_lead_s_role_news_includes_the_integrator_and_keeps_its_own_words() {
    let context = Context::new();
    let (project, lead) = with_a_lead(&context, false);
    opened_and_at_rest(&context, &project);
    let notes = |context: &Context| -> Vec<String> {
        let ids = context.ledger.borrow().role_notes_to(lead).unwrap();
        ids.into_iter().map(|id| context.message(id).body).collect()
    };

    // The integrator is a role the lead can use.
    joins(&context, project.id, "iris", "integrator");
    passes(&context);
    assert!(
        notes(&context)
            .iter()
            .any(|note| note.contains("--integrate")),
        "{:?}",
        notes(&context)
    );
    context.adapter.answer("lead-1", "Read.");
    passes(&context);

    // With an architect the same note is said, in the lead's words.
    joins(&context, project.id, "athena", "architect");
    passes(&context);
    let said = notes(&context);
    assert!(
        said.iter().any(|note| note.contains("--architect")),
        "{said:?}"
    );
    for note in &said {
        assert!(!note.contains("Where you write a spec"), "{note}");
    }
    context.close();
}

#[test]
fn a_suffix_only_scope_change_through_the_ledger_sends_role_news() {
    let context = Context::new();
    let (project, lead) = with_a_lead(&context, false);
    let prefix = "🐝".repeat(300);
    let before = format!("{prefix}{}a", "界".repeat(4_699));
    context
        .ledger
        .borrow_mut()
        .change_lead(project.id, lead, Some(&before), None)
        .unwrap();
    opened_and_at_rest(&context, &project);
    let old_count = context.ledger.borrow().role_notes_to(lead).unwrap().len();
    let after = format!("{prefix}{}b", "界".repeat(4_699));
    context
        .ledger
        .borrow_mut()
        .change_lead(project.id, lead, Some(&after), None)
        .unwrap();
    passes(&context);
    let notes = context.ledger.borrow().role_notes_to(lead).unwrap();
    assert!(notes.len() > old_count, "suffix edit must send news");
    context.close();
}
