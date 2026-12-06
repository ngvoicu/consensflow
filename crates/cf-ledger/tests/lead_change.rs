//! A lead changed under its open window (leads step 13a, contracts section 2: `change_lead`, the
//! page's `lead.change`): what it leads and its own-hands switch, one or both, written in one
//! write with one `lead.changed` event; the chief's own hands, every other lead and every member
//! untouched. A removed lead is refused `lead-removed`; an id that is no lead of the project is
//! refused `no-lead`, and nothing is written either way.

#![allow(clippy::expect_used)]

use cf_ledger::{open_ledger, Ledger, NewChief, NewLead, NewProject, Options, ProjectView};
use serde_json::json;

fn project(ledger: &mut Ledger, directory: &str) -> ProjectView {
    ledger
        .create_project_overflowing(&NewProject {
            directory: directory.into(),
            name: "app".into(),
            chief: Some(NewChief {
                harness: "claude-code".into(),
                model: Some("apollo".into()),
                effort: None,
                model_name: None,
            }),
            leads: Vec::new(),
            staff: vec![],
            gate: false,
            wake_up: None,
            specs: None,
            staff_rules: None,
            compaction: None,
            advisor_tool: false,
            prompt_suggestion: false,
            own_hands: false,
        })
        .expect("a project")
}

fn lead(scope: &str) -> NewLead {
    NewLead {
        harness: "codex".into(),
        model: Some("gpt-6.1-sol".into()),
        effort: Some("high".into()),
        model_name: None,
        scope: scope.into(),
        own_hands: false,
    }
}

/// The home goes last: Windows removes no folder under the ledger's open file.
struct Made {
    ledger: Ledger,
    project: i64,
    first: i64,
    second: i64,
    _home: tempfile::TempDir,
}

/// A project with two leads, the first on "the docs", the second on "the site".
fn two_leads() -> Made {
    let home = tempfile::tempdir().expect("a home");
    let mut ledger =
        open_ledger(&home.path().join("consensflow.db"), Options::default()).expect("a ledger");
    let project = project(&mut ledger, "/work/app").id;
    let first = ledger
        .add_lead(project, &lead("the docs"))
        .expect("a lead")
        .id;
    let second = ledger
        .add_lead(project, &lead("the site"))
        .expect("a lead")
        .id;
    Made {
        ledger,
        project,
        first,
        second,
        _home: home,
    }
}

/// Every participant of the project as JSON, and the project's own-hands switch.
fn everyone(ledger: &Ledger, project: i64) -> (Vec<serde_json::Value>, bool) {
    let read = ledger.project(project).expect("read").expect("a project");
    (
        read.participants
            .iter()
            .map(|p| serde_json::to_value(p).expect("json"))
            .collect(),
        read.own_hands,
    )
}

fn changes(ledger: &Ledger, project: i64) -> Vec<serde_json::Value> {
    ledger
        .events(project, 0, 500)
        .expect("events")
        .into_iter()
        .filter(|event| event.kind == "lead.changed")
        .map(|event| event.data)
        .collect()
}

#[test]
fn what_a_lead_leads_changes_trimmed_and_nothing_else_does() {
    let mut made = two_leads();
    let (before, _) = everyone(&made.ledger, made.project);
    let changed = made
        .ledger
        .change_lead(
            made.project,
            made.first,
            Some("  the docs and the API  "),
            None,
        )
        .expect("changed");
    assert_eq!(changed.handle, "lead-1");
    assert_eq!(
        serde_json::to_value(&changed).expect("json")["lead"],
        json!({ "scope": "the docs and the API", "ownHands": false })
    );
    let (after, own_hands) = everyone(&made.ledger, made.project);
    for (was, now) in before.iter().zip(&after) {
        if was["id"] == made.first {
            assert_eq!(now["lead"]["scope"], "the docs and the API");
            let mut same = now.clone();
            same["lead"] = was["lead"].clone();
            assert_eq!(&same, was, "only what it leads changed");
        } else {
            assert_eq!(now, was, "{} untouched", was["handle"]);
        }
    }
    assert!(!own_hands, "the chief's own hands untouched");
    assert_eq!(
        changes(&made.ledger, made.project),
        [json!({ "handle": "lead-1", "scope": "the docs and the API" })]
    );
}

#[test]
fn a_leads_own_hands_is_its_own_and_not_the_chiefs_nor_another_leads() {
    let mut made = two_leads();
    let changed = made
        .ledger
        .change_lead(made.project, made.second, None, Some(true))
        .expect("changed");
    assert_eq!(
        changed
            .lead
            .as_ref()
            .map(|lead| (lead.scope.as_str(), lead.own_hands)),
        Some(("the site", true))
    );
    let (after, own_hands) = everyone(&made.ledger, made.project);
    assert!(!own_hands, "the chief's own hands untouched");
    let first = after
        .iter()
        .find(|p| p["id"] == made.first)
        .expect("lead-1");
    assert_eq!(
        first["lead"],
        json!({ "scope": "the docs", "ownHands": false })
    );
    // Both at once, then back: an event for each write that changed something.
    made.ledger
        .change_lead(
            made.project,
            made.second,
            Some("the site's pages"),
            Some(false),
        )
        .expect("changed");
    assert_eq!(
        changes(&made.ledger, made.project),
        [
            json!({ "handle": "lead-2", "ownHands": true }),
            json!({ "handle": "lead-2", "scope": "the site's pages", "ownHands": false }),
        ]
    );
}

#[test]
fn a_change_to_what_it_already_is_writes_no_event() {
    let mut made = two_leads();
    let same = made
        .ledger
        .change_lead(made.project, made.first, Some("the docs"), Some(false))
        .expect("answered");
    assert_eq!(
        same.lead
            .as_ref()
            .map(|lead| (lead.scope.as_str(), lead.own_hands)),
        Some(("the docs", false))
    );
    assert!(changes(&made.ledger, made.project).is_empty());
}

#[test]
fn a_change_of_nothing_or_a_blank_scope_is_refused_and_nothing_is_written() {
    let mut made = two_leads();
    let before = everyone(&made.ledger, made.project);
    let events = made
        .ledger
        .events(made.project, 0, 500)
        .expect("events")
        .len();
    for (scope, own_hands, code) in [
        (None, None, "nothing-to-change"),
        (Some("   "), Some(true), "blank-scope"),
    ] {
        let refused = made
            .ledger
            .change_lead(made.project, made.first, scope, own_hands)
            .expect_err("refused");
        assert_eq!(refused.code(), Some(code), "{refused}");
    }
    assert_eq!(everyone(&made.ledger, made.project), before);
    assert_eq!(
        made.ledger
            .events(made.project, 0, 500)
            .expect("events")
            .len(),
        events
    );
}

#[test]
fn a_removed_lead_is_refused_in_the_contracts_words() {
    let mut made = two_leads();
    made.ledger
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-02T10:00:00.000Z' WHERE id = ?",
            [made.first],
        )
        .expect("removed by hand");
    let before = everyone(&made.ledger, made.project);
    let refused = made
        .ledger
        .change_lead(made.project, made.first, Some("anything"), None)
        .expect_err("removed");
    assert_eq!(
        (refused.code(), refused.to_string()),
        (Some("lead-removed"), "@lead-1 was removed".to_owned())
    );
    assert_eq!(everyone(&made.ledger, made.project), before);
}

#[test]
fn an_id_that_is_no_lead_of_the_project_is_refused() {
    let mut made = two_leads();
    let other = project(&mut made.ledger, "/work/other").id;
    let elsewhere = made
        .ledger
        .add_lead(other, &lead("theirs"))
        .expect("a lead")
        .id;
    let chief = everyone(&made.ledger, made.project)
        .0
        .into_iter()
        .find(|p| p["role"] == "chief")
        .expect("the chief")["id"]
        .as_i64()
        .expect("an id");
    let before = everyone(&made.ledger, made.project);
    for id in [chief, elsewhere, 9_999] {
        let refused = made
            .ledger
            .change_lead(made.project, id, None, Some(true))
            .expect_err("no lead");
        assert_eq!(
            (refused.code(), refused.to_string()),
            (Some("no-lead"), format!("no lead {id} in this project"))
        );
    }
    assert_eq!(everyone(&made.ledger, made.project), before);
    let theirs = made
        .ledger
        .project(other)
        .expect("read")
        .expect("a project");
    assert!(
        theirs
            .participants
            .iter()
            .all(|p| p.lead.as_ref().is_none_or(|lead| !lead.own_hands)),
        "the other project's lead untouched"
    );
    let _ = made.second;
}

#[test]
fn changing_a_long_unicode_scope_stores_it_whole_after_trimming() {
    let mut made = two_leads();
    let scope = "🐝".repeat(5_000);
    let input = format!("  \n{scope} \n ");
    let changed = made
        .ledger
        .change_lead(made.project, made.first, Some(&input), None)
        .expect("long scope accepted");
    assert_eq!(changed.lead.expect("lead").scope, scope);
    let (participants, _) = everyone(&made.ledger, made.project);
    let lead = participants
        .iter()
        .find(|p| p["id"] == made.first)
        .expect("lead in staff");
    assert_eq!(lead["lead"]["scope"], scope);
}
