//! A chief added to a project its leads coordinate (leads step 23a; design section 2, "adding a
//! chief takes no work from the leads"): one write makes its seat and logs `chief.added`; no
//! task changes its requester or assignee, no feature its owner and no message its recipient,
//! unread, gated or on its way; a result already with the human stays the human's. From then on
//! the chief oversees what it does not own. A second is refused `chief-exists`; a member named by
//! a model called `chief` never takes the chief's handle.

#![allow(clippy::expect_used)]

use cf_ledger::{
    open_ledger, Ledger, LedgerError, MemberEdit, NewChief, NewFeature, NewLead, NewMember,
    NewProject, NewQuestion, NewTask, Options, ParticipantView, QuestionTo,
};
use rusqlite::types::ValueRef;
use serde_json::json;

const LEAD: &str = "lead-1";
const OTHER: &str = "lead-2";

fn code<T>(result: Result<T, LedgerError>) -> (Option<&'static str>, String) {
    match result {
        Ok(_) => (None, String::new()),
        Err(refused) => (refused.code(), refused.to_string()),
    }
}

fn member(model_name: &str) -> NewMember {
    member_of(model_name, "standard")
}

fn member_of(model_name: &str, tier: &str) -> NewMember {
    NewMember {
        harness: "claude-code".into(),
        model: None,
        effort: None,
        model_name: Some(model_name.into()),
        designer: false,
        roles: ["worker", "reviewer", "tester"].map(String::from).to_vec(),
        tier: tier.into(),
    }
}

fn lead(scope: &str) -> NewLead {
    NewLead {
        harness: "codex".into(),
        model: Some("gpt-5".into()),
        effort: None,
        model_name: None,
        scope: scope.into(),
        own_hands: false,
    }
}

fn chief() -> NewChief {
    NewChief {
        harness: "claude-code".into(),
        model: Some("claude-opus-5".into()),
        effort: Some("high".into()),
        model_name: Some("Claude Opus 5".into()),
    }
}

fn opened(
    ledger: &mut Ledger,
    name: &str,
    chief: Option<NewChief>,
    leads: Vec<NewLead>,
    staff: Vec<NewMember>,
    gate: bool,
) -> i64 {
    ledger
        .create_project(&NewProject {
            directory: format!("/work/{name}"),
            name: name.into(),
            chief,
            leads,
            staff,
            gate,
            wake_up: None,
            specs: None,
            staff_rules: None,
            compaction: None,
            advisor_tool: false,
            prompt_suggestion: false,
            own_hands: false,
        })
        .expect("opened")
        .id
}

fn ledger() -> (Ledger, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a home");
    let ledger =
        open_ledger(&dir.path().join("consensflow.db"), Options::default()).expect("a ledger");
    (ledger, dir)
}

fn id(ledger: &Ledger, project: i64, handle: &str) -> i64 {
    ledger
        .sqlite()
        .query_row(
            "SELECT id FROM participant WHERE project_id = ? AND handle = ?",
            rusqlite::params![project, handle],
            |row| row.get(0),
        )
        .expect(handle)
}

/// Every row of `table` (of every project), every value with its type.
fn rows(ledger: &Ledger, table: &str) -> Vec<Vec<String>> {
    let db = ledger.sqlite();
    let mut statement = db
        .prepare(&format!("SELECT * FROM \"{table}\" ORDER BY rowid"))
        .expect("its rows");
    let columns = statement.column_count();
    statement
        .query_map([], |row| {
            (0..columns)
                .map(|i| {
                    Ok(match row.get_ref(i)? {
                        ValueRef::Null => "NULL".to_owned(),
                        ValueRef::Integer(n) => format!("i{n}"),
                        ValueRef::Real(n) => format!("r{n}"),
                        ValueRef::Text(t) => format!("t{}", String::from_utf8_lossy(t)),
                        ValueRef::Blob(b) => format!("b{b:?}"),
                    })
                })
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .expect("its rows")
        .collect::<rusqlite::Result<_>>()
        .expect("its rows")
}

fn tables(ledger: &Ledger) -> Vec<String> {
    ledger
        .sqlite()
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .expect("the tables")
        .query_map([], |row| row.get(0))
        .expect("the tables")
        .collect::<rusqlite::Result<_>>()
        .expect("the tables")
}

/// Every table but the participants and the events, whole; and each participant row as it was.
fn every_row_but_the_new(ledger: &Ledger) -> Vec<(String, Vec<Vec<String>>)> {
    tables(ledger)
        .into_iter()
        .filter(|table| table != "event")
        .map(|table| {
            let rows = rows(ledger, &table);
            (table, rows)
        })
        .collect()
}

fn events(ledger: &Ledger, project: i64) -> Vec<(String, serde_json::Value)> {
    ledger
        .events(project, 0, 1000)
        .expect("its events")
        .into_iter()
        .map(|event| (event.kind, event.data))
        .collect()
}

/// The work of a project of two leads, a member and the person, gated, before its chief comes:
/// a lead's feature with its worker's task held at the gate, another lead's feature finished
/// with its result unread by the person, and the person's task whose member asked the person.
struct Before {
    project: i64,
    feature: i64,
    finished: i64,
    question: i64,
}

fn a_project_of_leads_at_work(ledger: &mut Ledger) -> Before {
    let project = opened(
        ledger,
        "app",
        None,
        vec![lead("the site"), lead("the api")],
        vec![member("zeus")],
        true,
    );
    let feature = ledger
        .open_feature(
            project,
            &NewFeature {
                owner: LEAD.into(),
                requester: LEAD.into(),
                brief: "The site".into(),
                no_copy_because: Some("no git here".into()),
                ..NewFeature::default()
            },
        )
        .expect("lead-1's feature")
        .number;
    let child = ledger
        .create_task(
            project,
            &NewTask {
                from: LEAD.into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                feature: Some(feature),
                body: "The header".into(),
                ..NewTask::default()
            },
        )
        .expect("its worker's task")
        .task
        .number;
    let zeus = id(ledger, project, "zeus");
    let held = ledger
        .assign_task(project, child, zeus)
        .expect("assigned")
        .message
        .expect("its brief");
    assert_eq!(held.state, "gated", "a lead's brief waits for the person");

    let finished = ledger
        .open_feature(
            project,
            &NewFeature {
                owner: OTHER.into(),
                requester: OTHER.into(),
                brief: "The api".into(),
                no_copy_because: Some("no git here".into()),
                ..NewFeature::default()
            },
        )
        .expect("lead-2's feature")
        .number;
    let other = id(ledger, project, OTHER);
    let result = ledger
        .record_result_by(project, finished, other, "Built")
        .expect("lead-2 finishes")
        .message
        .expect("its result");
    assert_eq!(
        result.recipient, "human",
        "with no chief the person oversees it"
    );

    let humans = ledger
        .create_task(
            project,
            &NewTask {
                from: "human".into(),
                pool: Some("reviewer".into()),
                tier: Some("standard".into()),
                body: "Review the docs".into(),
                ..NewTask::default()
            },
        )
        .expect("the person's task")
        .task
        .number;
    let moved = ledger.assign_task(project, humans, zeus).expect("assigned");
    let session = moved.task.assignee.expect("a session");
    let brief = moved.message.expect("its brief").id;
    ledger.begin_delivery(brief).expect("begins");
    ledger
        .confirm_delivery(brief, Some(&json!({ "item": "i-1" })))
        .expect("confirmed");
    let question = ledger
        .ask_to(
            project,
            &NewQuestion {
                from: Some(session),
                body: Some("Which docs?".into()),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .expect("asked")
        .id;
    Before {
        project,
        feature,
        finished,
        question,
    }
}

#[test]
fn a_chief_added_takes_no_work_message_or_result_from_anyone_and_is_one_new_seat() {
    let (mut ledger, _dir) = ledger();
    let sibling = opened(
        &mut ledger,
        "site",
        Some(chief()),
        Vec::new(),
        vec![member("zeus")],
        false,
    );
    let before = a_project_of_leads_at_work(&mut ledger);
    let rows_before = every_row_but_the_new(&ledger);
    let participants_before = rows(&ledger, "participant");
    let events_before = events(&ledger, before.project);
    let sibling_events = events(&ledger, sibling);

    let added: ParticipantView = ledger
        .add_chief(before.project, &chief(), None)
        .expect("a chief is added");
    assert_eq!(
        (added.handle.as_str(), added.role.as_str()),
        ("chief", "chief")
    );
    assert_eq!(
        (
            added.harness.as_deref(),
            added.model.as_deref(),
            added.effort.as_deref(),
            added.model_name.as_deref()
        ),
        (
            Some("claude-code"),
            Some("claude-opus-5"),
            Some("high"),
            Some("Claude Opus 5")
        )
    );
    let participants_after = rows(&ledger, "participant");
    assert_eq!(
        participants_after[..participants_before.len()],
        participants_before[..],
        "no participant changed"
    );
    assert_eq!(participants_after.len(), participants_before.len() + 1);
    assert!(
        rows(&ledger, "participant")
            .iter()
            .all(|row| row[0] != "NULL"),
        "rows are rows"
    );
    let after = every_row_but_the_new(&ledger);
    for ((table, was), (_, now)) in rows_before.iter().zip(&after) {
        if table != "participant" {
            assert_eq!(was, now, "{table}: nothing moved");
        }
    }
    let new_events = events(&ledger, before.project)[events_before.len()..].to_vec();
    assert_eq!(new_events.len(), 1, "{new_events:?}");
    assert_eq!(new_events[0].0, "chief.added");
    assert_eq!(new_events[0].1["handle"], "chief");
    assert_eq!(
        events(&ledger, sibling),
        sibling_events,
        "the other project untouched"
    );

    // The person's open question is still the person's, and no chief's to answer.
    let (chief_id, human) = (added.id, id(&ledger, before.project, "human"));
    assert_eq!(
        code(ledger.answer(before.question, chief_id, Some(&json!("Mine")), None)).0,
        Some("not-your-question")
    );
    ledger
        .answer(before.question, human, Some(&json!("The api's")), None)
        .expect("the person answers it");
    // The result already with the person stays the person's to clear.
    assert!(ledger
        .inbox(human, 100)
        .expect("the person's")
        .iter()
        .any(|m| m.kind == "result" && m.task_number == Some(before.finished)));
    assert!(ledger
        .inbox(chief_id, 100)
        .expect("the chief's")
        .iter()
        .all(|m| m.task_number != Some(before.finished)));

    // From now on, the chief oversees what it does not own: lead-1's next result is its, and
    // its defect goes back to lead-1.
    let lead_id = id(&ledger, before.project, LEAD);
    let result = ledger
        .record_result_by(before.project, before.feature, lead_id, "Built")
        .expect("lead-1 finishes")
        .message
        .expect("its result");
    assert_eq!(result.recipient, "chief");
    // Between two agents, the gate holds it until the person lets it go.
    ledger
        .approve_message(result.id, "human")
        .expect("the person passes it on");
    let reopened = ledger
        .reopen_task(
            before.project,
            before.feature,
            "chief",
            "Defect: the footer",
        )
        .expect("the chief sends it back");
    assert_eq!(
        reopened.message.expect("the defect").recipient,
        LEAD,
        "to its owner"
    );
    // The chief's own feature is the person's to oversee.
    let own = ledger
        .open_feature(
            before.project,
            &NewFeature {
                owner: "chief".into(),
                requester: "chief".into(),
                brief: "The release".into(),
                no_copy_because: Some("no git here".into()),
                ..NewFeature::default()
            },
        )
        .expect("the chief's feature")
        .number;
    let result = ledger
        .record_result_by(before.project, own, chief_id, "Released")
        .expect("the chief finishes")
        .message
        .expect("its result");
    assert_eq!(result.recipient, "human");
}

#[test]
fn a_second_chief_and_an_invalid_pick_change_nothing() {
    let (mut ledger, _dir) = ledger();
    let sibling = opened(
        &mut ledger,
        "site",
        Some(chief()),
        Vec::new(),
        Vec::new(),
        false,
    );
    let project = opened(
        &mut ledger,
        "app",
        None,
        vec![lead("the site")],
        Vec::new(),
        false,
    );
    let mut bad = chief();
    bad.harness = "nope".into();
    let before = every_row_but_the_new(&ledger);
    assert_eq!(
        code(ledger.add_chief(project, &bad, None)).0,
        Some("invalid-harness")
    );
    let mut bad_model = chief();
    bad_model.model = Some("not a model".into());
    assert_eq!(
        code(ledger.add_chief(project, &bad_model, None)).0,
        Some("invalid-model")
    );
    assert_eq!(
        code(ledger.add_chief(project + 99, &chief(), None)).0,
        Some("unknown-project")
    );
    assert_eq!(
        code(ledger.add_chief(sibling, &chief(), None)),
        (Some("chief-exists"), "this project has a chief".to_owned())
    );
    assert_eq!(every_row_but_the_new(&ledger), before, "nothing written");

    ledger
        .add_chief(project, &chief(), Some(true))
        .expect("added");
    assert!(
        ledger
            .project(project)
            .expect("read")
            .expect("there")
            .own_hands,
        "its own hands, said with it"
    );
    let added = events(&ledger, project);
    let (refused, words) = code(ledger.add_chief(project, &chief(), None));
    assert_eq!(
        (refused, words.as_str()),
        (Some("chief-exists"), "this project has a chief")
    );
    assert_eq!(events(&ledger, project), added, "a retry writes nothing");
}

#[test]
fn a_member_whose_model_is_called_chief_never_takes_the_chiefs_handle() {
    let (mut ledger, _dir) = ledger();
    let project = opened(
        &mut ledger,
        "app",
        None,
        vec![lead("the site")],
        vec![member("chief"), member_of("human", "complex")],
        false,
    );
    let handles: Vec<String> = ledger
        .project(project)
        .expect("read")
        .expect("there")
        .participants
        .into_iter()
        .map(|p| p.handle)
        .collect();
    assert!(
        !handles.iter().any(|h| h == "chief")
            && handles.iter().filter(|h| *h == "human").count() == 1,
        "{handles:?}"
    );
    let added = ledger
        .add_member(project, &member_of("chief", "critical"))
        .expect("another");
    assert_ne!(added.handle, "chief");
    let backup = ledger
        .add_backup(project, &added.handle, &member("chief"))
        .expect("a backup");
    assert_ne!(backup.handle, "chief");
    let zeus = ledger
        .add_member(project, &member_of("zeus", "light"))
        .expect("zeus");
    let renamed = ledger
        .edit_member(
            project,
            &zeus.handle,
            &MemberEdit {
                harness: "claude-code".into(),
                model: Some("chief".into()),
                effort: None,
                model_name: None,
                tier: "light".into(),
            },
        )
        .expect("edited");
    assert_ne!(renamed.handle, "chief");
    let seat = ledger
        .add_chief(project, &chief(), None)
        .expect("the chief's handle is free");
    assert_eq!(seat.handle, "chief");
}
