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

/// T-2615 Finding 7 (leads step 23b): how the chief works is the chief's, so a write of it in a
/// project with no chief is refused `no-chief`, even one that changes nothing, and nothing is
/// written: no row, no event. The value is checked first, and an unknown project is refused as
/// it always was. A chief added with no mode leaves the project's as it is; one given a mode takes
/// it in the same write; with a seat, a write goes through.
#[test]
fn mode_writes_require_a_chief_even_if_the_value_is_unchanged() {
    let (mut ledger, _dir) = ledger();
    let project = opened(
        &mut ledger,
        "app",
        None,
        vec![lead("the site")],
        Vec::new(),
        false,
    );
    let before = rows(&ledger, "project");
    let events_before = events(&ledger, project);
    for on in [false, true] {
        let (refused, words) = code(ledger.set_own_hands(project, on));
        assert_eq!(
            (refused, words.as_str()),
            (Some("no-chief"), "Do with your own hands needs a chief"),
            "on={on}"
        );
    }
    assert_eq!(rows(&ledger, "project"), before, "nothing written");
    assert_eq!(events(&ledger, project), events_before, "nothing logged");
    assert_eq!(
        code(ledger.set_own_hands(project + 100, true)).0,
        Some("unknown-project")
    );
    assert_eq!(
        cf_ledger::parse_own_hands(Some(&json!("yes")))
            .err()
            .and_then(|refused| refused.code()),
        Some("invalid-own-hands")
    );

    let added = ledger.add_chief(project, &chief(), None).expect("a chief");
    let view = ledger.project(project).expect("read").expect("there");
    assert!(
        !view.own_hands,
        "a chief added with no mode works through its staff"
    );
    ledger
        .set_own_hands(project, true)
        .expect("with a seat, the write goes through");
    assert!(
        ledger
            .project(project)
            .expect("read")
            .expect("there")
            .own_hands
    );
    assert_eq!(added.role, "chief");

    let other = opened(
        &mut ledger,
        "api",
        None,
        vec![lead("the api")],
        Vec::new(),
        false,
    );
    ledger
        .add_chief(other, &chief(), Some(true))
        .expect("a chief that works itself");
    assert!(
        ledger
            .project(other)
            .expect("read")
            .expect("there")
            .own_hands
    );
    let third = opened(
        &mut ledger,
        "web",
        None,
        vec![lead("the web")],
        Vec::new(),
        false,
    );
    ledger
        .add_chief(third, &chief(), Some(false))
        .expect("a chief that does not");
    assert!(
        !ledger
            .project(third)
            .expect("read")
            .expect("there")
            .own_hands
    );
}

/// For you (leads step 23b): the person's unread list is the notes still queued for them, the
/// questions put to them that still need an answer (queued or read, with no answer that stands,
/// asked from a window that is still there), and a lead's feature result still queued for them,
/// kept after a chief is added. An ordinary task's result, a question gated between agents, one
/// answered, one whose window closed and a result read are not in it. Any other participant's
/// unread list is its queued notes, as before. The count and the rows are one predicate.
#[test]
fn for_you_keeps_open_human_questions_and_earlier_feature_results() {
    let (mut ledger, _dir) = ledger();
    let before = a_project_of_leads_at_work(&mut ledger);
    let human = id(&ledger, before.project, "human");
    let unread = |ledger: &Ledger, who: i64| {
        let latest = ledger.latest_messages(who, true).expect("unread");
        let ids: Vec<i64> = latest.messages.iter().map(|m| m.id).collect();
        assert_eq!(latest.shown, ids.len());
        (ids, latest.total)
    };
    let result = ledger
        .inbox(human, 100)
        .expect("the person's")
        .into_iter()
        .find(|m| m.kind == "result" && m.task_number == Some(before.finished))
        .expect("lead-2's result")
        .id;
    let note = ledger
        .note(
            before.project,
            &cf_ledger::NewNote {
                from: Some(LEAD.into()),
                to: "human".into(),
                body: "FYI".into(),
                task: None,
            },
        )
        .expect("a note to the person")
        .id;
    assert_eq!(
        unread(&ledger, human),
        (vec![note, before.question, result], 3),
        "the note, the open question and the lead's feature result"
    );
    // Read, and still to be answered.
    ledger.mark_read(before.question).expect("read on the page");
    ledger.mark_read(note).expect("the note read");
    assert_eq!(unread(&ledger, human), (vec![before.question, result], 2));

    // A chief added keeps both with the person; the chief's list has neither.
    let chief_id = ledger
        .add_chief(before.project, &chief(), None)
        .expect("a chief")
        .id;
    assert_eq!(unread(&ledger, human), (vec![before.question, result], 2));
    assert!(unread(&ledger, chief_id).0.is_empty());

    // A lead's next result goes to the chief now; a lead's unread list stays its notes.
    let lead_id = id(&ledger, before.project, LEAD);
    for who in [lead_id, chief_id] {
        assert!(
            unread(&ledger, who).0.iter().all(|m| ledger
                .message(*m)
                .expect("read")
                .expect("there")
                .kind
                == "note"),
            "@{who}: notes only"
        );
    }

    // Answered: it leaves the list. The result stays until it is read.
    ledger
        .answer(before.question, human, Some(&json!("The api's")), None)
        .expect("the person answers");
    assert_eq!(unread(&ledger, human), (vec![result], 1));
    ledger.mark_read(result).expect("the result read");
    assert_eq!(unread(&ledger, human), (Vec::new(), 0));

    // The full history is as it was: everything but what waits at the gate.
    let full = ledger.latest_messages(human, false).expect("history");
    assert!(full.messages.iter().all(|m| m.state != "gated"));
    assert!(full
        .messages
        .iter()
        .any(|m| m.id == before.question || m.id == result));
}

/// An ordinary task's result to the person, a question gated between agents, and a question
/// whose asking window was closed by a restart are no For you item; two long questions over a
/// frame count both and show the one that fits.
#[test]
fn for_you_leaves_out_ordinary_results_gated_and_closed_questions_and_counts_what_it_cuts() {
    let (mut ledger, _dir) = ledger();
    let before = a_project_of_leads_at_work(&mut ledger);
    let human = id(&ledger, before.project, "human");
    let unread = |ledger: &Ledger| {
        let latest = ledger.latest_messages(human, true).expect("unread");
        (
            latest.messages.iter().map(|m| m.id).collect::<Vec<_>>(),
            latest.total,
            latest.shown,
        )
    };
    let result = ledger
        .inbox(human, 100)
        .expect("the person's")
        .into_iter()
        .find(|m| m.kind == "result")
        .expect("lead-2's result")
        .id;
    ledger.mark_read(result).expect("read");
    // The person's own task finished: its result is an ordinary one, on the board's path.
    let humans: i64 = ledger
        .sqlite()
        .query_row(
            "SELECT number FROM task WHERE project_id = ? AND body = 'Review the docs'",
            [before.project],
            |row| row.get(0),
        )
        .expect("the person's task");
    ledger
        .answer(before.question, human, Some(&json!("These")), None)
        .expect("answered");
    let ordinary = ledger
        .record_result(before.project, humans, "Reviewed")
        .expect("its result")
        .message
        .expect("to the person");
    assert_eq!(
        (ordinary.kind.as_str(), ordinary.recipient.as_str()),
        ("result", "human")
    );
    assert_eq!(
        unread(&ledger),
        (Vec::new(), 0, 0),
        "an ordinary result is no For you item"
    );

    // The worker of a lead's task whose brief still waits at the gate holds no task: what it
    // asks goes to the person, bound to no task. Two long ones over one frame: both counted,
    // the newest shown.
    let session: String = ledger
        .sqlite()
        .query_row(
            "SELECT p.handle FROM task t JOIN participant p ON p.id = t.assignee_id
              WHERE t.project_id = ? AND t.body = 'The header'",
            [before.project],
            |row| row.get(0),
        )
        .expect("the worker's session");
    let long = "q".repeat(300_000);
    let mut asked = Vec::new();
    for _ in 0..2 {
        let question = ledger
            .ask_to(
                before.project,
                &NewQuestion {
                    from: Some(session.clone()),
                    body: Some(long.clone()),
                    ..NewQuestion::default()
                },
                &QuestionTo::TaskGiver,
            )
            .expect("the worker asks");
        assert_eq!(
            (question.recipient.as_str(), question.task_number),
            ("human", None),
            "taskless, to the person"
        );
        asked.push(question.id);
    }
    assert_eq!(
        unread(&ledger),
        (vec![asked[1]], 2, 1),
        "both counted, the newest shown"
    );
    for question in &asked {
        ledger
            .answer(*question, human, Some(&json!("Later")), None)
            .expect("answered");
    }
    assert_eq!(unread(&ledger), (Vec::new(), 0, 0));

    // A restart closes the windows' questions: no answer box is left for one.
    let late = ledger
        .ask_to(
            before.project,
            &NewQuestion {
                from: Some(session.clone()),
                body: Some("Still there?".into()),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .expect("asked")
        .id;
    assert_eq!(unread(&ledger), (vec![late], 1, 1));
    ledger.begin_question_engine();
    ledger.close_questions_of_ended_engine().expect("closed");
    let (left, total, shown) = unread(&ledger);
    assert_eq!(
        (total, shown),
        (3, 3),
        "the notes of the answers it returned"
    );
    for id in left {
        let message = ledger.message(id).expect("read").expect("there");
        assert_eq!(
            message.kind, "note",
            "restart-closed: no question is left to answer"
        );
    }
    assert_eq!(
        code(ledger.answer(late, human, Some(&json!("Yes")), None)).0,
        Some("question-window-closed"),
        "and the ledger agrees"
    );
    for id in unread(&ledger).0 {
        ledger.mark_read(id).expect("read");
    }

    // Its brief passed on, a question it puts to its lead waits at the gate: the person's to
    // pass on, never theirs to answer.
    let brief: i64 = ledger
        .sqlite()
        .query_row(
            "SELECT m.id FROM message m JOIN task t ON t.id = m.task_id
              WHERE t.project_id = ? AND t.body = 'The header' AND m.state = 'gated'",
            [before.project],
            |row| row.get(0),
        )
        .expect("the worker's held brief");
    ledger.approve_message(brief, "human").expect("passed on");
    ledger.begin_delivery(brief).expect("begins");
    ledger
        .confirm_delivery(brief, Some(&json!({ "item": "i-2" })))
        .expect("confirmed");
    let held = ledger
        .ask_to(
            before.project,
            &NewQuestion {
                from: Some(session.clone()),
                body: Some("Which header?".into()),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .expect("asked");
    assert_eq!(
        (held.recipient.as_str(), held.state.as_str()),
        (LEAD, "gated"),
        "to its lead, held for the person"
    );
    assert_eq!(unread(&ledger).1, 0, "a gated question is no answer box");
    // Passed on, it is queued for its lead: a lead answers in its window, and its unread list
    // stays the notes queued for it.
    ledger.approve_message(held.id, "human").expect("passed on");
    let lead = id(&ledger, before.project, LEAD);
    let leads = ledger
        .latest_messages(lead, true)
        .expect("the lead's unread");
    assert!(
        leads.messages.iter().all(|m| m.kind == "note"),
        "{:?}",
        leads
            .messages
            .iter()
            .map(|m| (m.id, &m.kind))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        leads.total,
        i64::try_from(leads.messages.len()).expect("a count")
    );
}

/// The session that works on the person's task in [`a_project_of_leads_at_work`].
fn humans_session(ledger: &Ledger, project: i64) -> String {
    ledger
        .sqlite()
        .query_row(
            "SELECT p.handle FROM task t JOIN participant p ON p.id = t.assignee_id
              WHERE t.project_id = ? AND t.body = 'Review the docs'",
            [project],
            |row| row.get(0),
        )
        .expect("the person's session")
}

/// Review T-2629, 1: a structured question longer than a frame is cut to fit, its prompt and its
/// options kept to answer, never a list that shows nothing; an older question still counts.
#[test]
fn for_you_cuts_a_long_structured_question_to_fit_and_still_shows_it() {
    let (mut ledger, _dir) = ledger();
    let before = a_project_of_leads_at_work(&mut ledger);
    let human = id(&ledger, before.project, "human");
    let result = ledger
        .inbox(human, 100)
        .expect("the person's")
        .into_iter()
        .find(|m| m.kind == "result")
        .expect("lead-2's result")
        .id;
    ledger.mark_read(result).expect("read");
    let session = humans_session(&ledger, before.project);
    let small_asked = json!([{
        "question": "Which parser?",
        "header": "Parser",
        "options": [{ "label": "PEG", "description": "Packrat" }, { "label": "LR" }],
        "multiple": false,
    }]);
    let small = ledger
        .ask_to(
            before.project,
            &NewQuestion {
                from: Some(session.clone()),
                questions: Some(small_asked),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .expect("asked")
        .id;
    let long = ledger
        .ask_to(
            before.project,
            &NewQuestion {
                from: Some(session),
                questions: Some(json!([{
                    "question": "w".repeat(530_000),
                    "header": "Which",
                    "options": [{ "label": "PEG" }, { "label": "LR" }],
                    "multiple": false,
                }])),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .expect("asked")
        .id;
    let latest = ledger.latest_messages(human, true).expect("unread");
    assert_eq!(latest.total, 3, "every open question counted");
    assert!(latest.shown >= 1, "never a list that shows nothing");
    let shown = &latest.messages[0];
    assert_eq!(shown.id, long, "the newest first");
    let asked = shown.questions.as_array().expect("its questions kept");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["header"], "Which");
    let labels: Vec<&str> = asked[0]["options"]
        .as_array()
        .expect("its options")
        .iter()
        .filter_map(|option| option["label"].as_str())
        .collect();
    assert_eq!(labels, ["PEG", "LR"], "its options kept to pick");
    let prompt = asked[0]["question"].as_str().expect("its prompt");
    assert!(
        prompt.starts_with("www") && prompt.len() < 530_000,
        "cut, not dropped"
    );
    assert!(serde_json::to_vec(&latest.messages).expect("json").len() <= 512 * 1024);
    // A small structured question is left as it was asked.
    let stored = ledger.message(small).expect("read").expect("there");
    assert!(stored.questions.is_array(), "a structured question");
    let listed = latest
        .messages
        .iter()
        .find(|m| m.id == small)
        .expect("the small question listed after the long one");
    assert_eq!(listed.questions, stored.questions, "its parts whole");
    assert_eq!(listed.body, stored.body, "its text whole");
}

/// Review T-2631, 1a: a question whose text runs over a frame with its parts, but whose parts fit
/// once its text alone is cut, keeps every option's label as asked, each still its own.
#[test]
fn for_you_keeps_distinct_labels_when_cutting_the_text_alone_fits() {
    let (mut ledger, _dir) = ledger();
    let before = a_project_of_leads_at_work(&mut ledger);
    let human = id(&ledger, before.project, "human");
    let session = humans_session(&ledger, before.project);
    let labels: Vec<String> = (0..32)
        .map(|at| format!("{}{at:05}", "L".repeat(995)))
        .collect();
    let asked = ledger
        .ask_to(
            before.project,
            &NewQuestion {
                from: Some(session),
                questions: Some(json!([{
                    "question": "w".repeat(250_000),
                    "header": "Which",
                    "options": labels.iter().map(|label| json!({ "label": label })).collect::<Vec<_>>(),
                    "multiple": false,
                }])),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .expect("asked");
    assert!(
        serde_json::to_vec(&asked).expect("json").len() > 512 * 1024,
        "over a frame as asked"
    );
    let latest = ledger.latest_messages(human, true).expect("unread");
    let shown = latest
        .messages
        .iter()
        .find(|m| m.id == asked.id)
        .expect("shown");
    let kept: Vec<&str> = shown.questions[0]["options"]
        .as_array()
        .expect("its options")
        .iter()
        .filter_map(|option| option["label"].as_str())
        .collect();
    assert_eq!(kept, labels, "every label whole and its own");
    assert_eq!(shown.questions, asked.questions, "its parts as asked");
    assert!(shown.body.len() < asked.body.len(), "its text cut");
    assert!(serde_json::to_vec(&latest.messages).expect("json").len() <= 512 * 1024);
}

/// Review T-2631, 1b: a question of so many options that its parts alone overflow a frame, cut
/// to one character each, is still shown, its text to read, and the older question with it.
#[test]
fn for_you_shows_a_question_whose_options_alone_overflow_a_frame() {
    let (mut ledger, _dir) = ledger();
    let before = a_project_of_leads_at_work(&mut ledger);
    let human = id(&ledger, before.project, "human");
    let result = ledger
        .inbox(human, 100)
        .expect("the person's")
        .into_iter()
        .find(|m| m.kind == "result")
        .expect("lead-2's result")
        .id;
    ledger.mark_read(result).expect("read");
    let session = humans_session(&ledger, before.project);
    let many = ledger
        .ask_to(
            before.project,
            &NewQuestion {
                from: Some(session),
                questions: Some(json!([{
                    "question": "Which?",
                    "header": "Pick",
                    "options": (0..16_000).map(|at| json!({ "label": format!("o{at:05}") })).collect::<Vec<_>>(),
                    "multiple": false,
                }])),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .expect("asked")
        .id;
    let latest = ledger.latest_messages(human, true).expect("unread");
    assert_eq!(latest.total, 2, "both open questions counted");
    assert!(latest.shown >= 1, "never a list that shows nothing");
    assert!(!latest.messages.is_empty());
    let shown = &latest.messages[0];
    assert_eq!(shown.id, many, "the newest first");
    assert!(shown.body.starts_with("Pick: Which?"), "its text to read");
    assert!(
        shown.questions.is_null(),
        "parts too many for a frame: none, the text read"
    );
    assert!(
        latest.messages.iter().any(|m| m.id == before.question),
        "the older question with it"
    );
    assert!(serde_json::to_vec(&latest.messages).expect("json").len() <= 512 * 1024);
}

/// Review T-2631, 2: the person's unread list says whether anything in it is other than a note,
/// shown or not: a chief-only board whose leads have gone, with an older question and a lead's
/// feature result behind a newer note that fills the frame, is mixed; notes alone are not, and
/// say nothing of it.
#[test]
fn for_you_says_when_what_it_leaves_out_is_more_than_notes() {
    let (mut ledger, _dir) = ledger();
    let before = a_project_of_leads_at_work(&mut ledger);
    let human = id(&ledger, before.project, "human");
    ledger
        .add_chief(before.project, &chief(), None)
        .expect("a chief");
    // The leads depart, as the page's lead removal leaves them: their rows kept, gone.
    ledger
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-07T00:00:00.000Z'
              WHERE project_id = ? AND handle IN ('lead-1', 'lead-2')",
            [before.project],
        )
        .expect("the leads depart");
    // Two notes of escaped characters, each a frame's 384 KB once cut: the newest alone fits.
    let mut notes = Vec::new();
    for _ in 0..2 {
        notes.push(
            ledger
                .note(
                    before.project,
                    &cf_ledger::NewNote {
                        from: Some("chief".into()),
                        to: "human".into(),
                        body: "\u{1}".repeat(70_000),
                        task: None,
                    },
                )
                .expect("a note to the person")
                .id,
        );
    }
    let latest = ledger.latest_messages(human, true).expect("unread");
    assert_eq!(latest.total, 4, "two notes, the question and the result");
    assert_eq!(
        latest.messages.iter().map(|m| m.id).collect::<Vec<_>>(),
        [notes[1]],
        "the newest note alone shown"
    );
    assert!(latest.mixed, "a question and a result behind it");
    assert_eq!(
        serde_json::to_value(&latest).expect("json")["mixed"],
        json!(true)
    );

    // Answered and read: notes alone are left, not mixed, and the field is absent.
    ledger
        .answer(before.question, human, Some(&json!("Later")), None)
        .expect("answered");
    let result = ledger
        .inbox(human, 100)
        .expect("the person's")
        .into_iter()
        .find(|m| m.kind == "result" && m.task_number == Some(before.finished))
        .expect("lead-2's result")
        .id;
    ledger.mark_read(result).expect("read");
    let latest = ledger.latest_messages(human, true).expect("unread");
    assert!(latest.total >= 2);
    assert!(!latest.mixed, "notes alone");
    assert!(serde_json::to_value(&latest)
        .expect("json")
        .get("mixed")
        .is_none());
    let history = ledger.latest_messages(human, false).expect("history");
    assert!(serde_json::to_value(&history)
        .expect("json")
        .get("mixed")
        .is_none());
}

/// Review T-2629, 4: For you lists only what Answer takes. A question of a closed project whose
/// asking window has not closed yet, and an untracked (older) question whose asker has left, are
/// no answer box.
#[test]
fn for_you_leaves_out_a_closed_projects_question_and_an_untracked_one_whose_asker_left() {
    let (mut ledger, _dir) = ledger();
    let before = a_project_of_leads_at_work(&mut ledger);
    let human = id(&ledger, before.project, "human");
    let listed = |ledger: &Ledger| {
        ledger
            .latest_messages(human, true)
            .expect("unread")
            .messages
            .iter()
            .any(|m| m.id == before.question)
    };
    assert!(listed(&ledger));
    ledger
        .set_project_state(before.project, "suspended")
        .expect("closed");
    assert!(
        !listed(&ledger),
        "a closed project's question is no answer box"
    );
    ledger
        .set_project_state(before.project, "open")
        .expect("resumed");
    assert!(listed(&ledger));

    // An older ledger's question: no binding. Listed while its asker is there, not after.
    ledger
        .sqlite()
        .execute(
            "DELETE FROM question_binding WHERE question_id = ?",
            [before.question],
        )
        .expect("untracked");
    assert!(
        listed(&ledger),
        "an untracked question with its asker there"
    );
    let session = humans_session(&ledger, before.project);
    ledger
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-07T10:00:00.000Z' WHERE project_id = ? AND handle = ?",
            rusqlite::params![before.project, session],
        )
        .expect("its asker left");
    assert!(!listed(&ledger), "an untracked question whose asker left");
}
