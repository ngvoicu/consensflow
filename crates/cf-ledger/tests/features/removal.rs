//! Removing a coordinator, the work (leads step 10b, `[LEAD-17]`; design
//! `leads-removal-handover` section 6, leads section 7): each feature, each task it requested and
//! each own step goes to the inheritor the person named, the mail no window saw goes with it,
//! mail between coordinators no window saw is cancelled, a landing at the gate is withdrawn, and
//! each inheritor is told once by a note of ConsensFlow's own. A refusal writes nothing. Each test
//! is red on main: `Ledger::remove_coordinator` and `Ledger::leaving` did not exist.

use cf_ledger::{Address, Handover, LandingPlan, LedgerError, Look, NewLead, NewTask, Removed};

use super::accept::make;
use super::fixture::{refused, world, world_gated, World, LEAD, OTHER};

const THIRD: &str = "lead-3";

fn third_lead(w: &mut World) {
    let lead = w
        .ledger
        .add_lead(
            w.project,
            &NewLead {
                harness: "codex".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the docs".into(),
                own_hands: false,
            },
        )
        .expect("a third lead");
    assert_eq!(lead.handle, THIRD);
}

/// The id of `handle`, in the project or gone from it.
fn pid(w: &World, handle: &str) -> i64 {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT id FROM participant WHERE project_id = ? AND handle = ?",
            rusqlite::params![w.project, handle],
            |row| row.get(0),
        )
        .unwrap_or_else(|_| panic!("no @{handle}"))
}

pub(super) fn remove(
    w: &mut World,
    who: &str,
    features: &[(i64, &str)],
    rest: Option<&str>,
) -> Removed {
    try_remove(w, who, features, rest).expect("removed")
}

pub(super) fn try_remove(
    w: &mut World,
    who: &str,
    features: &[(i64, &str)],
    rest: Option<&str>,
) -> Result<Removed, LedgerError> {
    let who = pid(w, who);
    let handover = Handover {
        features: features
            .iter()
            .map(|(number, heir)| (*number, (*heir).to_owned()))
            .collect(),
        rest: rest.map(str::to_owned),
    };
    w.ledger.remove_coordinator(w.project, who, &handover)
}

/// (requester, assignee, added by) of task `number`, by handle.
fn whose(w: &World, number: i64) -> (String, Option<String>, Option<String>) {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT r.handle, a.handle, b.handle FROM task t
               JOIN participant r ON r.id = t.requester_id
               LEFT JOIN participant a ON a.id = t.assignee_id
               LEFT JOIN participant b ON b.id = t.added_by_id
              WHERE t.project_id = ? AND t.number = ?",
            rusqlite::params![w.project, number],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("the task")
}

fn state(w: &World, number: i64) -> String {
    w.thread(number).task.state
}

/// Every row of every table, in order: what a refusal must leave as it was.
pub(super) fn every_row(w: &World) -> Vec<String> {
    let db = w.ledger.sqlite();
    let tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut rows = Vec::new();
    for table in tables {
        let mut statement = db.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
        let count = statement.column_count();
        let all: Vec<String> = statement
            .query_map([], |row| {
                Ok((0..count)
                    .map(|at| format!("{:?}", row.get_ref(at).unwrap()))
                    .collect::<Vec<_>>()
                    .join("|"))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows.push(format!("{table}: {}", all.join("\n")));
    }
    rows
}

/// The summary `removed` wrote to `heir`.
pub(super) fn summary_to<'a>(
    removed: &'a Removed,
    w: &World,
    heir: &str,
) -> &'a cf_ledger::MessageView {
    let heir = pid(w, heir);
    let notes: Vec<_> = removed
        .notes
        .iter()
        .filter(|note| note.recipient_id == heir)
        .collect();
    assert_eq!(notes.len(), 1, "one note for each inheritor");
    notes[0]
}

fn message(w: &World, id: i64) -> (String, String, Option<String>) {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT p.handle, m.state, m.reason FROM message m
               JOIN participant p ON p.id = m.recipient_id WHERE m.id = ?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .expect("the message")
}

fn events(w: &World, kind: &str, message: i64) -> i64 {
    w.ledger
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM event WHERE kind = ?1 AND json_extract(data, '$.message') = ?2",
            rusqlite::params![kind, message],
            |row| row.get(0),
        )
        .unwrap()
}

/// A lead's two features, a task under each and one under none, at the removal: each feature
/// and the tasks under it go to the feature's inheritor, the rest to the rest's; the member at
/// work is untouched, `added_by` keeps who left, the feature's copy stays and its look goes;
/// each inheritor is told once, by a note of ConsensFlow's that names its own and no other's.
#[test]
fn a_leads_features_and_tasks_go_to_their_inheritors_and_each_is_told_once() {
    let mut w = world();
    let f1 = w.open(LEAD).number;
    let f2 = w.open(LEAD).number;
    let copy = w.feature_copy(f1).expect("its copy");
    make(&mut w, copy, &format!("cf/T-{f1}"));
    w.ledger
        .looked(
            w.project,
            f1,
            LEAD,
            &Look {
                head: "x1".into(),
                target: "h0".into(),
                branch: "main".into(),
            },
        )
        .expect("looked");
    let t1 = w.under(LEAD, "worker", Some(f1)).unwrap().task.number;
    let session = w.assign(t1);
    w.arrives(t1);
    let t2 = w.under(LEAD, "worker", Some(f2)).unwrap().task.number;
    let t3 = w.under(LEAD, "advisor", None).unwrap().task.number;
    let removed = remove(&mut w, LEAD, &[(f1, OTHER), (f2, "chief")], Some("chief"));

    assert_eq!(
        whose(&w, f1),
        (OTHER.into(), Some(OTHER.into()), Some(LEAD.into()))
    );
    assert_eq!(
        whose(&w, f2),
        ("chief".into(), Some("chief".into()), Some(LEAD.into()))
    );
    assert_eq!(
        whose(&w, t1),
        (OTHER.into(), Some(session.clone()), Some(LEAD.into())),
        "the member at work is untouched"
    );
    assert_eq!(state(&w, t1), "working");
    assert_eq!(whose(&w, t2).0, "chief");
    assert_eq!(whose(&w, t3).0, "chief", "under no feature: the rest");
    assert_eq!(w.feature_copy(f1), Some(copy), "its folder and branch stay");
    let looked: Option<String> = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT f.looked_head FROM feature f JOIN task t ON t.id = f.task_id WHERE t.number = ?",
            [f1],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(looked, None, "the inheritor looks itself before it lands");
    let mut features: Vec<i64> = removed.features.iter().map(|t| t.number).collect();
    features.sort_unstable();
    assert_eq!(features, vec![f1, f2]);
    let mut moved: Vec<i64> = removed.moved.iter().map(|t| t.number).collect();
    moved.sort_unstable();
    assert_eq!(moved, vec![t1, t2, t3]);
    assert_eq!(removed.who.handle, LEAD);
    assert!(removed.who.left_at.is_some());
    assert_eq!(removed.notes.len(), 2);

    let to_other = summary_to(&removed, &w, OTHER);
    assert_eq!(
        (
            to_other.sender.as_deref(),
            to_other.task_number,
            to_other.state.as_str()
        ),
        (None, None, "queued"),
        "a note of ConsensFlow's own, about no task"
    );
    assert!(
        to_other.body.contains("@lead-1 was removed"),
        "{}",
        to_other.body
    );
    assert!(
        to_other.body.contains(&format!("T-{f1}")),
        "{}",
        to_other.body
    );
    assert!(
        to_other.body.contains(&format!("T-{t1}")),
        "{}",
        to_other.body
    );
    assert!(
        to_other.body.contains(&format!("cf/T-{f1}")),
        "its branch: {}",
        to_other.body
    );
    assert!(
        !to_other.body.contains(&format!("T-{f2}")),
        "{}",
        to_other.body
    );
    assert!(
        !to_other.body.contains(&format!("T-{t3}")),
        "{}",
        to_other.body
    );
    let to_chief = summary_to(&removed, &w, "chief");
    assert!(
        to_chief.body.contains(&format!("T-{f2}")),
        "{}",
        to_chief.body
    );
    assert!(
        to_chief.body.contains(&format!("T-{t3}")),
        "{}",
        to_chief.body
    );
    assert!(
        !to_chief.body.contains(&format!("T-{t1}")),
        "{}",
        to_chief.body
    );
    // The coordinators as they are after the write.
    assert!(
        to_chief.body.contains("@chief, @lead-2"),
        "{}",
        to_chief.body
    );
    assert!(!to_chief.body.contains("@lead-1,"), "{}", to_chief.body);
    for note in &removed.notes {
        let linked: i64 = w
            .ledger
            .sqlite()
            .query_row(
                "SELECT COUNT(*) FROM handover WHERE note_id = ?",
                [note.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(linked, 1, "each note is its handover's summary");
    }
    // Over the whole ledger: nothing of who left stays open in its hands.
    let left = pid(&w, LEAD);
    let open: i64 = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT COUNT(*) FROM task WHERE (assignee_id = ?1 OR requester_id = ?1)
               AND state NOT IN ('accepted', 'cancelled') AND deleted_at IS NULL",
            [left],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(open, 0, "no task left with who left");
}

/// Split three ways and then chained: F1 to lead-2, F2 to lead-3, the rest to the chief; then
/// lead-2 leaves too, its F1 to lead-3. Each summary names only its own; `added_by` keeps the
/// first author. Red on main: no removal.
#[test]
fn a_split_and_then_chained_removal_keeps_each_line_and_the_first_author() {
    let mut w = world();
    third_lead(&mut w);
    let f1 = w.open(LEAD).number;
    let f2 = w.open(LEAD).number;
    let t1 = w.under(LEAD, "worker", Some(f1)).unwrap().task.number;
    let t2 = w.under(LEAD, "worker", Some(f2)).unwrap().task.number;
    let t3 = w.under(LEAD, "advisor", None).unwrap().task.number;
    let removed = remove(&mut w, LEAD, &[(f1, OTHER), (f2, THIRD)], Some("chief"));
    assert_eq!(removed.notes.len(), 3);
    assert_eq!(whose(&w, t1).0, OTHER);
    assert_eq!(whose(&w, t2).0, THIRD);
    assert_eq!(whose(&w, t3).0, "chief");
    let third = &summary_to(&removed, &w, THIRD).body;
    assert!(
        third.contains(&format!("T-{f2}")) && third.contains(&format!("T-{t2}")),
        "{third}"
    );
    assert!(
        !third.contains(&format!("T-{t1}")) && !third.contains(&format!("T-{t3}")),
        "{third}"
    );

    let again = remove(&mut w, OTHER, &[(f1, THIRD)], Some("chief"));
    assert_eq!(
        whose(&w, f1),
        (THIRD.into(), Some(THIRD.into()), Some(LEAD.into())),
        "the first author stays"
    );
    assert_eq!(whose(&w, t1), (THIRD.into(), None, Some(LEAD.into())));
    let third = &summary_to(&again, &w, THIRD).body;
    assert!(third.contains("@lead-2 was removed"), "{third}");
    assert!(third.contains(&format!("T-{t1}")), "{third}");
    assert!(third.contains("@chief, @lead-3"), "{third}");
}

/// Lines left out take the default: the chief where there is one; with no chief, the lead with
/// the lowest id. Removing the chief leaves a project of leads; removing a lead leaves a chief
/// alone; the last coordinator stays, refused `last-coordinator` in the contract's words.
#[test]
fn the_default_inheritor_and_the_last_coordinator() {
    let mut w = world();
    third_lead(&mut w);
    let f = w.open(LEAD).number;
    let removed = remove(&mut w, LEAD, &[], None);
    assert_eq!(
        whose(&w, f).1.as_deref(),
        Some("chief"),
        "the chief by default"
    );
    assert_eq!(removed.notes.len(), 1);

    let g = w.open(THIRD).number;
    let chief_task = w
        .create(NewTask {
            from: "chief".into(),
            pool: Some("advisor".into()),
            tier: Some("standard".into()),
            body: "Advise on the plan".into(),
            ..NewTask::default()
        })
        .unwrap()
        .task
        .number;
    let removed = remove(&mut w, "chief", &[(f, THIRD)], None);
    assert_eq!(
        whose(&w, chief_task).0,
        OTHER,
        "no chief left: the lead with the lowest id"
    );
    assert_eq!(whose(&w, f).1.as_deref(), Some(THIRD));
    assert_eq!(
        whose(&w, g).1.as_deref(),
        Some(THIRD),
        "another's feature stays"
    );
    let to_other = summary_to(&removed, &w, OTHER);
    assert!(
        to_other.body.contains("@chief was removed"),
        "{}",
        to_other.body
    );
    assert!(!to_other.body.contains("chief-1"), "{}", to_other.body);
    assert!(to_other.body.contains("no chief"), "{}", to_other.body);

    remove(&mut w, OTHER, &[], None);
    let before = every_row(&w);
    let (code, words) = refused(try_remove(&mut w, THIRD, &[], None));
    assert_eq!(
        (code.as_str(), words.as_str()),
        (
            "last-coordinator",
            "a project keeps one coordinator: add another first"
        )
    );
    let (code, _) = refused(w.ledger.leaving(w.project, pid(&w, THIRD)));
    assert_eq!(code, "last-coordinator");
    assert_eq!(every_row(&w), before, "nothing written");
}

/// Feature lines, the rest, the refusal's code and its words.
type Refusal<'a> = (&'a [(i64, &'a str)], Option<&'a str>, &'a str, String);

/// Every refusal writes nothing: a feature it does not own, a number that is no task, a
/// feature named twice, an inheritor that is a member, left, or itself, and a window of its
/// still delivering.
#[test]
fn a_refused_removal_writes_nothing() {
    let mut w = world_gated(false);
    let f = w.open(LEAD).number;
    let other = w.open(OTHER).number;
    let t = w.under(LEAD, "worker", Some(f)).unwrap().task.number;
    w.assign(t);
    w.arrives(t);
    let zeus = w
        .ledger
        .sqlite()
        .query_row(
            "SELECT handle FROM participant WHERE id = ?",
            [w.zeus],
            |row| row.get::<_, String>(0),
        )
        .unwrap();
    // A third lead, removed: no inheritor any more.
    third_lead(&mut w);
    remove(&mut w, THIRD, &[], None);
    let before = every_row(&w);
    let (named_other, unknown, twice, to_third) = (
        [(other, OTHER)],
        [(999, OTHER)],
        [(f, OTHER), (f, "chief")],
        [(f, THIRD)],
    );
    let cases: Vec<Refusal<'_>> = vec![
        (
            &named_other,
            None,
            "not-its-feature",
            format!("T-{other} is no feature of @lead-1's"),
        ),
        (
            &unknown,
            None,
            "not-its-feature",
            "T-999 is no feature of @lead-1's".into(),
        ),
        (
            &twice,
            None,
            "not-its-feature",
            format!("T-{f} is named twice"),
        ),
        (
            &[],
            Some(zeus.as_str()),
            "unknown-inheritor",
            format!("@{zeus} can't inherit: it is no coordinator of this project"),
        ),
        (
            &to_third,
            None,
            "unknown-inheritor",
            "@lead-3 can't inherit: it is no coordinator of this project".into(),
        ),
        (
            &[],
            Some(LEAD),
            "unknown-inheritor",
            "@lead-1 can't inherit: it is no coordinator of this project".into(),
        ),
        (
            &[],
            Some("nobody"),
            "unknown-inheritor",
            "@nobody can't inherit: it is no coordinator of this project".into(),
        ),
    ];
    for (features, rest, code, words) in cases {
        let (got, said) = refused(try_remove(&mut w, LEAD, features, rest));
        assert_eq!((got.as_str(), said.as_str()), (code, words.as_str()));
        assert_eq!(every_row(&w), before, "{code}: nothing written");
    }
    let (code, words) = refused(try_remove(&mut w, THIRD, &[], None));
    assert_eq!(
        (code.as_str(), words.as_str()),
        ("lead-removed", "@lead-3 was removed")
    );
    let (code, _) = refused(try_remove(&mut w, &zeus, &[], None));
    assert_eq!(code, "not-a-coordinator");
    // A note to the lead on its way into its window: the transport was not settled.
    let lead = pid(&w, LEAD);
    let note = w
        .ledger
        .note_named(
            w.project,
            pid(&w, "chief"),
            &Address::Lead(lead),
            "Look at the API",
        )
        .unwrap();
    w.ledger.begin_delivery(note.id).expect("on its way");
    let before = every_row(&w);
    let (code, _) = refused(try_remove(&mut w, LEAD, &[(f, OTHER)], None));
    assert_eq!(code, "handover-broken");
    assert_eq!(every_row(&w), before, "nothing written");
}

/// `leaving` reads what a removal would hand over, and writes nothing.
#[test]
fn leaving_names_the_features_the_counts_and_the_default() {
    let mut w = world();
    let f = w.open(LEAD).number;
    let t = w.under(LEAD, "worker", Some(f)).unwrap().task.number;
    let session = w.assign(t);
    w.arrives(t);
    w.done(t, &session, "Built").unwrap();
    w.under(LEAD, "advisor", None).unwrap();
    let step = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some(LEAD.into()),
            needs: vec![u64::try_from(t).unwrap()],
            body: "Write the notes once T is in".into(),
            ..NewTask::default()
        })
        .expect("an own step")
        .task
        .number;
    let before = every_row(&w);
    let leaving = w.ledger.leaving(w.project, pid(&w, LEAD)).expect("read");
    assert_eq!(every_row(&w), before, "read only");
    assert_eq!(
        leaving
            .features
            .iter()
            .map(|t| t.number)
            .collect::<Vec<_>>(),
        vec![f]
    );
    assert_eq!(
        (leaving.tasks, leaving.own_steps, leaving.to_decide),
        (2, 1, 1),
        "two tasks it asked for, one own step, one result to decide"
    );
    assert_eq!(leaving.default, "chief");
    let removed = remove(&mut w, LEAD, &[(f, OTHER)], Some(OTHER));
    assert_eq!(
        whose(&w, step),
        (OTHER.into(), Some(OTHER.into()), Some(LEAD.into())),
        "its own step is the inheritor's own step"
    );
    assert_eq!(state(&w, step), "open", "it still waits for what it needs");
    assert_eq!(
        removed
            .own_steps
            .iter()
            .map(|t| t.number)
            .collect::<Vec<_>>(),
        vec![step]
    );
    let leaving = w.ledger.leaving(w.project, pid(&w, "chief")).expect("read");
    assert_eq!(
        leaving.default, OTHER,
        "with the chief leaving: the lowest lead"
    );
    let (code, words) = refused(w.ledger.leaving(w.project, pid(&w, LEAD)));
    assert_eq!(
        (code.as_str(), words.as_str()),
        ("lead-removed", "@lead-1 was removed")
    );
    let (code, _) = refused(w.ledger.leaving(w.project, w.zeus));
    assert_eq!(code, "not-a-coordinator");
}

/// Mail between coordinators no window saw is cancelled in the removed one's words; seen, it
/// stays as history, and an answer to it is refused in those words. Other mail no window saw is
/// addressed again to who holds its task now; seen, it stays.
#[test]
fn mail_between_coordinators_is_cancelled_unseen_and_kept_seen() {
    let mut w = world();
    let f = w.open(LEAD).number;
    let (chief, lead, other) = (pid(&w, "chief"), pid(&w, LEAD), pid(&w, OTHER));
    let to_lead = w
        .ledger
        .note_named(w.project, chief, &Address::Lead(lead), "Mind the API")
        .unwrap();
    let from_lead = w
        .ledger
        .note_named(w.project, lead, &Address::Lead(other), "I take the site")
        .unwrap();
    let asked_lead = w
        .ledger
        .ask_named(w.project, other, &Address::Lead(lead), "Which port?")
        .unwrap();
    let seen = w
        .ledger
        .ask_named(w.project, lead, &Address::Lead(other), "Which theme?")
        .unwrap();
    w.ledger.begin_delivery(seen.id).unwrap();
    w.ledger.confirm_delivery(seen.id, None).unwrap();
    // A result no window saw, and one the lead had.
    let t1 = w.under(LEAD, "worker", Some(f)).unwrap().task.number;
    let s1 = w.assign(t1);
    w.arrives(t1);
    w.done(t1, &s1, "Built").unwrap();
    let unseen_result = w
        .thread(t1)
        .messages
        .iter()
        .find(|m| m.kind == "result" && m.recipient_id == lead)
        .expect("its result to the lead")
        .id;
    remove(&mut w, LEAD, &[(f, OTHER)], Some("chief"));
    for id in [to_lead.id, from_lead.id, asked_lead.id] {
        let (_, state, reason) = message(&w, id);
        assert_eq!(
            (state.as_str(), reason.as_deref()),
            ("cancelled", Some("@lead-1 was removed")),
            "m-{id}"
        );
    }
    assert_eq!(message(&w, seen.id).1, "delivered", "seen: history");
    let refused_answer = w
        .ledger
        .answer(seen.id, other, Some(&serde_json::json!("Dark")), None)
        .unwrap_err();
    assert_eq!(refused_answer.to_string(), "@lead-1 was removed");
    let (to, state, _) = message(&w, unseen_result);
    assert_eq!((to.as_str(), state.as_str()), (OTHER, "queued"));
    assert_eq!(events(&w, "message.readdressed", unseen_result), 1);
}

/// With approval on: a landing of the one who left that waits at the gate is withdrawn; the
/// summary is never held at the gate; a task whose brief is still held is named to its
/// inheritor by number only; a result held at the gate stays at the gate for the inheritor.
#[test]
fn approval_on_a_held_landing_is_withdrawn_and_a_held_brief_is_named_by_number() {
    let mut w = world_gated(true);
    let f = w.open(LEAD).number;
    let copy = w.feature_copy(f).expect("its copy");
    make(&mut w, copy, &format!("cf/T-{f}"));
    w.ledger
        .looked(
            w.project,
            f,
            LEAD,
            &Look {
                head: "x1".into(),
                target: "h0".into(),
                branch: "main".into(),
            },
        )
        .unwrap();
    let LandingPlan::Held { message: landing } =
        w.ledger.begin_landing(w.project, f, LEAD, false).unwrap()
    else {
        panic!("held at the gate");
    };
    let secret = w
        .create(NewTask {
            from: LEAD.into(),
            to: None,
            pool: Some("worker".into()),
            tier: Some("standard".into()),
            feature: Some(f),
            body: "Zanzibar parser plan\n\nThe secret words.".into(),
            ..NewTask::default()
        })
        .unwrap()
        .task
        .number;
    w.assign(secret);
    let brief = w
        .thread(secret)
        .messages
        .iter()
        .find(|m| m.kind == "task")
        .expect("its brief")
        .clone();
    assert_eq!(brief.state, "gated", "held for the person");
    let removed = remove(&mut w, LEAD, &[(f, OTHER)], Some("chief"));
    let (_, state, reason) = message(&w, landing.id);
    assert_eq!(
        (state.as_str(), reason.as_deref()),
        ("cancelled", Some("@lead-1 was removed")),
        "the landing is withdrawn"
    );
    let summary = summary_to(&removed, &w, OTHER);
    assert_eq!(summary.state, "queued", "never held by approval");
    assert!(
        summary.body.contains(&format!("T-{secret}")),
        "{}",
        summary.body
    );
    assert!(!summary.body.contains("Zanzibar"), "{}", summary.body);
    assert!(!summary.body.contains("secret"), "{}", summary.body);
    assert!(
        summary.body.contains(&format!("landing of T-{f}")),
        "{}",
        summary.body
    );
    assert_eq!(message(&w, brief.id).1, "gated", "its brief goes on");
    assert!(
        !w.ledger.sees_brief(w.project, secret, OTHER).unwrap(),
        "the inheritor does not see a held brief's words"
    );
}

/// A big removal is never refused for the length of its summary, and names every number.
#[test]
fn a_big_removal_names_every_task() {
    let mut w = world();
    let f = w.open(LEAD).number;
    let mut numbers = Vec::new();
    for _ in 0..70 {
        numbers.push(w.under(LEAD, "worker", Some(f)).unwrap().task.number);
    }
    let removed = remove(&mut w, LEAD, &[(f, OTHER)], Some("chief"));
    let body = &summary_to(&removed, &w, OTHER).body;
    for number in numbers {
        assert!(body.contains(&format!("T-{number} ")), "T-{number}: {body}");
    }
    assert!(!body.contains("more"), "{body}");
    assert_eq!(removed.moved.len(), 70);
}

/// The chief leaves a project of leads: a feature it handed to a lead stays the lead's, and the
/// lead's result no window had goes to who oversees it now, the person, let go of the gate it
/// had between two agents (the person's own mail is never held). Red on main: no removal.
#[test]
fn a_handed_features_result_crosses_to_the_person_once_readdressed() {
    let mut w = world_gated(true);
    let handed = w.hand(LEAD).expect("handed").task.number;
    for brief in w
        .thread(handed)
        .messages
        .iter()
        .filter(|m| m.state == "gated")
    {
        w.ledger.approve_message(brief.id, "human").unwrap();
    }
    w.arrives(handed);
    w.done(handed, LEAD, "Built").expect("done");
    let result = w
        .thread(handed)
        .messages
        .into_iter()
        .find(|m| m.kind == "result" && m.recipient == "chief")
        .expect("its result to its overseer");
    assert_eq!(result.state, "gated");
    remove(&mut w, "chief", &[], Some(OTHER));
    assert_eq!(
        whose(&w, handed).1.as_deref(),
        Some(LEAD),
        "its owner keeps it"
    );
    assert_eq!(
        whose(&w, handed).0,
        "chief-1",
        "untouched: the overseer is read again"
    );
    let (to, state, _) = message(&w, result.id);
    assert_eq!((to.as_str(), state.as_str()), ("human", "queued"));
    assert_eq!(events(&w, "message.readdressed", result.id), 1);
}

/// One write: a failure at its last step (here the retirement, refused by a trigger the test
/// adds) leaves every row as it was, the handover's, the work's and the mail's.
#[test]
fn a_removal_that_fails_at_its_last_step_leaves_every_row() {
    let mut w = world_gated(true);
    let f = w.open(LEAD).number;
    let t = w.under(LEAD, "worker", Some(f)).unwrap().task.number;
    w.assign(t);
    let lead = pid(&w, LEAD);
    w.ledger
        .note_named(
            w.project,
            pid(&w, "chief"),
            &Address::Lead(lead),
            "Mind the API",
        )
        .unwrap();
    w.ledger
        .sqlite()
        .execute_batch(
            "CREATE TEMP TRIGGER late_failure BEFORE UPDATE OF left_at ON participant
               BEGIN SELECT RAISE(ABORT, 'the retirement failed'); END;",
        )
        .unwrap();
    let before = every_row(&w);
    let failed = try_remove(&mut w, LEAD, &[(f, OTHER)], Some("chief")).unwrap_err();
    assert!(
        failed.to_string().contains("the retirement failed"),
        "{failed}"
    );
    assert_eq!(every_row(&w), before, "nothing written");
}

/// An own step whose brief no window had is the inheritor's own step: that brief goes on to the
/// inheritor, from its author, and no second brief is written.
#[test]
fn an_own_steps_unseen_brief_goes_on_to_the_inheritor() {
    let mut w = world();
    let step = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some(LEAD.into()),
            body: "Write the release notes".into(),
            ..NewTask::default()
        })
        .expect("an own step")
        .task
        .number;
    let old: Vec<i64> = w
        .thread(step)
        .messages
        .iter()
        .filter(|m| m.kind == "task")
        .map(|m| m.id)
        .collect();
    assert_eq!(old.len(), 1, "its brief to the lead");
    let removed = remove(&mut w, LEAD, &[], Some(OTHER));
    assert_eq!(removed.own_steps.len(), 1);
    assert_eq!(
        whose(&w, step),
        (OTHER.into(), Some(OTHER.into()), Some(LEAD.into()))
    );
    assert_eq!(message(&w, old[0]), (OTHER.into(), "queued".into(), None));
    let briefs = w
        .thread(step)
        .messages
        .iter()
        .filter(|m| m.kind == "task")
        .count();
    assert_eq!(briefs, 1, "no second brief");
    assert_eq!(state(&w, step), "queued");
}

/// An own step at work when its coordinator leaves is the inheritor's own step, open again: the
/// brief its window had stays as it was read, and the inheritor's comes at once, its needs met.
#[test]
fn an_own_step_at_work_is_the_inheritors_and_its_brief_comes_again() {
    let mut w = world();
    let step = w
        .create(NewTask {
            from: LEAD.into(),
            to: Some(LEAD.into()),
            body: "Write the release notes".into(),
            ..NewTask::default()
        })
        .expect("an own step")
        .task
        .number;
    w.arrives(step);
    assert_eq!(state(&w, step), "working");
    let old = w
        .thread(step)
        .messages
        .into_iter()
        .find(|m| m.kind == "task")
        .expect("its brief");
    remove(&mut w, LEAD, &[], Some(OTHER));
    let kept = w.ledger.message(old.id).unwrap().unwrap();
    assert_eq!(
        (kept.recipient, kept.state, kept.receipt),
        (old.recipient, old.state, old.receipt),
        "as it was read"
    );
    let briefs: Vec<(String, String)> = w
        .thread(step)
        .messages
        .iter()
        .filter(|m| m.kind == "task" && m.id != old.id)
        .map(|m| (m.recipient.clone(), m.state.clone()))
        .collect();
    assert_eq!(briefs, vec![(OTHER.to_owned(), "queued".to_owned())]);
    assert_eq!(state(&w, step), "queued");
}
