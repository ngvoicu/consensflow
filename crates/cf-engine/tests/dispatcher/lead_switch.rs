//! A lead's edit of its harness, model or effort (leads step 11d, `[LEAD-22]`, with its hand-over
//! since step 14; the page's `lead.switch`; design `leads` section 6, "Editing a lead"): its
//! window closes as the engine's own, what was on its way to it is settled, its conversation
//! ends, and a fresh window opens on the pick with its hand-over first, keeping the lead's
//! participant. A refused
//! pick or seat never touches its window; a window that will not close refuses the switch and
//! writes nothing; a suspended project is not woken. No other coordinator hears of it. Red on
//! main: `Dispatcher::switch_lead` did not exist.

use cf_engine::testing::Context;
use cf_engine::SwitchTo;
use cf_harness::records::Role;
use cf_ledger::{NewLead, NewQuestion, ParticipantView, LEAD_HANDOVER};
use serde_json::Value;

use crate::chiefs::{to, with_codex};

fn lead(harness: &str) -> NewLead {
    NewLead {
        harness: harness.to_owned(),
        model: Some("claude-opus-5".to_owned()),
        effort: None,
        model_name: None,
        scope: "the reports".to_owned(),
        own_hands: false,
    }
}

fn passes(context: &Context) {
    for _ in 0..6 {
        context.pass().unwrap();
    }
}

fn effort(harness: &str, model: &str, effort: &str) -> SwitchTo {
    SwitchTo {
        harness: harness.to_owned(),
        model: model.to_owned(),
        effort: Some(effort.to_owned()),
        model_name: None,
    }
}

/// A project with a chief, the member zeus and lead-1 on Claude Code, every window up.
fn with_a_lead() -> (Context, i64, ParticipantView) {
    let context = with_codex();
    let project = context.with_staff(&["zeus"]).id;
    passes(&context);
    let added = context.add_lead(project, lead("claude-code")).unwrap();
    passes(&context);
    assert!(
        context.dispatcher.pane(added.id).is_some(),
        "the lead is up"
    );
    (context, project, added)
}

/// Every launch prepared for `handle`, on any harness's fake, in order of the recorder.
fn launches(context: &Context, handle: &str) -> Vec<Value> {
    let mut all: Vec<Value> = context.adapter.prepared();
    all.extend(context.codex.prepared());
    all.into_iter()
        .filter(|launch| launch["participant"]["handle"] == handle)
        .collect()
}

fn killed(context: &Context) -> Vec<String> {
    context
        .host
        .killed()
        .into_iter()
        .map(|pane| pane.id)
        .collect()
}

fn lead_now(context: &Context, project: i64) -> ParticipantView {
    context
        .project(project)
        .participants
        .into_iter()
        .find(|p| p.handle == "lead-1")
        .expect("lead-1")
}

/// Every row of every table: what a refused switch leaves as it was.
fn every_row(context: &Context) -> Vec<String> {
    let ledger = context.ledger.borrow();
    let db = ledger.sqlite();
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

fn count(context: &Context, sql: &str) -> i64 {
    context
        .ledger
        .borrow()
        .sqlite()
        .query_row(sql, [], |row| row.get(0))
        .unwrap()
}

/// Messages queued for or given to `handle`'s participant since message `after`.
fn mail_to(context: &Context, project: i64, handle: &str, after: i64) -> Vec<String> {
    let id = context.id(project, handle);
    let ledger = context.ledger.borrow();
    let mut statement = ledger
        .sqlite()
        .prepare("SELECT body FROM message WHERE recipient_id = ? AND id > ? ORDER BY id")
        .unwrap();
    statement
        .query_map([id, after], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn last_message(context: &Context) -> i64 {
    count(context, "SELECT COALESCE(MAX(id), 0) FROM message")
}

/// Across harnesses: the old window is killed and its token revoked, the conversation ends, the
/// lead keeps its id and handle, and its fresh window opens on Codex as a lead with no session to
/// resume, the note of where its work is first. The chief's and the member's windows are left as
/// they were, and neither the chief nor the other lead hears a word of it.
#[test]
fn an_open_lead_switched_to_another_harness_opens_afresh_with_one_note_and_nobody_else_hears() {
    let (context, project, added) = with_a_lead();
    context
        .add_lead(
            project,
            NewLead {
                scope: "the docs".into(),
                ..lead("claude-code")
            },
        )
        .unwrap();
    passes(&context);
    let said = context.adapter.item(Role::User, "The codeword is tern");
    context
        .adapter
        .with("lead-1", |agent| agent.items.push(said));
    context.adapter.answer("lead-1", "Noted: tern");
    passes(&context);
    let old = context
        .ledger
        .borrow()
        .current_conversation(added.id)
        .unwrap()
        .expect("its conversation");
    let chief_launches = launches(&context, "chief").len();
    let member_launches = launches(&context, "zeus").len();
    let lead_two_launches = launches(&context, "lead-2").len();
    let mark = last_message(&context);

    let switched = context
        .switch_lead(project, added.id, to("codex", "astraeus"))
        .expect("switched");
    assert_eq!(
        (switched.id, switched.handle.as_str()),
        (added.id, "lead-1")
    );
    assert_eq!(
        (switched.harness.as_deref(), switched.model.as_deref()),
        (Some("codex"), Some("gpt-6-astra"))
    );
    assert_eq!(killed(&context), [format!("p{project}-lead-1")]);
    let revoked = context.recorder.calls("credentials", &["revoke"]);
    assert!(
        revoked
            .iter()
            .any(|(_, args)| args.to_string().contains("token-lead-1")),
        "the old window's token is revoked: {revoked:?}"
    );
    passes(&context);
    let ended = context
        .ledger
        .borrow()
        .current_conversation(added.id)
        .unwrap();
    assert!(
        ended.is_none_or(|now| now.id != old.id),
        "the old conversation ended"
    );
    let prepared = context.codex.prepared().last().cloned().expect("on codex");
    assert_eq!(prepared["participant"]["handle"], "lead-1");
    assert_eq!(prepared["role"], "lead");
    assert!(prepared["resume"].is_null(), "a fresh conversation");
    assert_eq!(prepared["agent"]["model"], "gpt-6-astra");
    let message = prepared["message"].as_str().expect("a first message");
    assert!(message.contains(LEAD_HANDOVER), "{message}");
    assert!(message.contains("note from ConsensFlow"), "{message}");
    assert!(
        message.contains("The person's last message to you: \"The codeword is tern\""),
        "its hand-over says the person's last words: {message}"
    );
    assert!(
        !message.contains("Noted: tern"),
        "nothing of what the old window said"
    );
    assert!(
        context.dispatcher.pane(added.id).is_some(),
        "its fresh window"
    );
    assert_eq!(launches(&context, "chief").len(), chief_launches);
    assert_eq!(launches(&context, "zeus").len(), member_launches);
    assert_eq!(launches(&context, "lead-2").len(), lead_two_launches);
    let mail = mail_to(&context, project, "lead-1", mark);
    assert_eq!(mail.len(), 1, "one note: {mail:?}");
    for other in ["chief", "lead-2", "human"] {
        assert_eq!(
            mail_to(&context, project, other, mark),
            Vec::<String>::new(),
            "@{other} hears nothing of it"
        );
    }
    assert_eq!(
        count(
            &context,
            "SELECT COUNT(*) FROM event WHERE kind = 'lead.switched'"
        ),
        1
    );
    context.close();
}

/// A model alone, and an effort alone, on the same harness, each start the lead afresh on it.
#[test]
fn a_model_alone_and_an_effort_alone_each_start_it_afresh() {
    let (context, project, added) = with_a_lead();
    let before = launches(&context, "lead-1").len();
    context
        .switch_lead(project, added.id, to("claude-code", "claude-sonnet-5"))
        .expect("a model");
    passes(&context);
    let model = launches(&context, "lead-1");
    assert_eq!(model.len(), before + 1);
    let model_launch = model.last().unwrap();
    assert!(model_launch["resume"].is_null());
    assert_eq!(model_launch["agent"]["model"], "claude-sonnet-5");
    context
        .switch_lead(
            project,
            added.id,
            effort(
                "claude-code",
                lead_now(&context, project).model.as_deref().unwrap(),
                "high",
            ),
        )
        .expect("an effort");
    passes(&context);
    let effort_launch = launches(&context, "lead-1").last().cloned().unwrap();
    assert_eq!(launches(&context, "lead-1").len(), before + 2);
    assert_eq!(effort_launch["agent"]["effort"], "high");
    assert!(effort_launch["resume"].is_null());
    assert_eq!(killed(&context).len(), 2);
    context.close();
}

/// What it runs on already is no switch: nothing closes, opens or is written.
#[test]
fn a_pick_it_runs_on_moves_nothing() {
    let (context, project, added) = with_a_lead();
    let now = lead_now(&context, project);
    let same = SwitchTo {
        harness: "claude-code".into(),
        model: now.model.clone().unwrap(),
        effort: now.effort.clone(),
        model_name: None,
    };
    let before = every_row(&context);
    let launched = launches(&context, "lead-1").len();
    let answered = context
        .switch_lead(project, added.id, same)
        .expect("no switch");
    assert_eq!(answered.id, added.id);
    assert_eq!(every_row(&context), before, "nothing written");
    passes(&context);
    assert!(killed(&context).is_empty());
    assert_eq!(launches(&context, "lead-1").len(), launched);
    assert_eq!(
        count(
            &context,
            "SELECT COUNT(*) FROM event WHERE kind = 'lead.switched'"
        ),
        0
    );
    context.close();
}

/// A delivery on its way when the lead is switched: one the old window's record shows arrived is
/// kept; one that had not landed goes back to the queue with its attempt, and the fresh window
/// is given it once, after the note.
#[test]
fn a_delivery_on_its_way_is_kept_if_it_arrived_else_given_once_to_the_fresh_window() {
    let (context, project, added) = with_a_lead();
    let landed = context.note(project, "zeus", "lead-1", "One");
    context.pass().unwrap();
    assert_eq!(context.message(landed.id).state, "delivering");
    context
        .switch_lead(
            project,
            added.id,
            effort("claude-code", "claude-opus-5", "high"),
        )
        .unwrap();
    assert_eq!(context.message(landed.id).state, "delivered", "it arrived");
    passes(&context);
    context.adapter.answer("lead-1", "Started afresh");
    passes(&context);

    context.adapter.with("lead-1", |agent| agent.arrive = false);
    let lost = context.note(project, "zeus", "lead-1", "Two");
    context.pass().unwrap();
    assert_eq!(context.message(lost.id).state, "delivering");
    context
        .switch_lead(project, added.id, to("codex", "astraeus"))
        .unwrap();
    let back = context.message(lost.id);
    assert_eq!(
        (back.state.as_str(), back.attempts),
        ("queued", 0),
        "given back with its attempt"
    );
    passes(&context);
    context.codex.answer("lead-1", "Started afresh");
    passes(&context);
    assert_eq!(context.message(lost.id).state, "delivered");
    let given: Vec<String> = context
        .codex
        .agent("lead-1")
        .items
        .iter()
        .filter(|item| item.role == Role::User)
        .map(|item| item.text.to_string())
        .collect();
    assert_eq!(
        given.iter().filter(|text| text.contains("\nTwo")).count(),
        1,
        "once: {given:?}"
    );
    let note_at = given.iter().position(|text| text.contains(LEAD_HANDOVER));
    let two_at = given.iter().position(|text| text.contains("\nTwo"));
    assert!(note_at < two_at, "the note first: {given:?}");
    context.close();
}

/// A window that will not close refuses the switch, `window-kept`, and nothing is written: the
/// lead runs on as it was, in the window it had, and what was on its way to it stays so.
#[test]
fn a_window_that_will_not_close_refuses_the_switch_and_nothing_is_written() {
    let (context, project, added) = with_a_lead();
    context.adapter.with("lead-1", |agent| agent.arrive = false);
    let on_its_way = context.note(project, "zeus", "lead-1", "Three");
    context.pass().unwrap();
    assert_eq!(context.message(on_its_way.id).state, "delivering");
    let pane = context.dispatcher.pane(added.id);
    context.host.refuse_kills.set(true);
    let before = every_row(&context);
    let refused = context
        .switch_lead(project, added.id, to("codex", "astraeus"))
        .expect_err("kept");
    assert_eq!(
        refused.to_string(),
        "@lead-1's window would not close: close it and switch it again"
    );
    assert_eq!(every_row(&context), before, "nothing written");
    assert_eq!(context.dispatcher.pane(added.id), pane, "its window stays");
    assert_eq!(context.message(on_its_way.id).state, "delivering");
    assert_eq!(
        lead_now(&context, project).harness.as_deref(),
        Some("claude-code")
    );
    context.host.refuse_kills.set(false);
    context.close();
}

/// A pick ConsensFlow cannot run, and an id that is no lead or a removed lead, are refused before
/// the window is touched: it stays open and nothing is written.
#[test]
fn a_refused_pick_or_seat_leaves_the_window_open_and_writes_nothing() {
    let (context, project, added) = with_a_lead();
    let second = context
        .add_lead(
            project,
            NewLead {
                scope: "the docs".into(),
                ..lead("claude-code")
            },
        )
        .unwrap();
    passes(&context);
    context.exit("lead-2");
    passes(&context);
    context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET left_at = '2026-12-08T10:00:00.000Z' WHERE id = ?",
            [second.id],
        )
        .unwrap();
    let chief = context.id(project, "chief");
    let zeus = context.id(project, "zeus");
    let pane = context.dispatcher.pane(added.id);
    let before = every_row(&context);
    for (who, pick, words) in [
        (added.id, to("nothing", "m"), "nothing"),
        (
            added.id,
            SwitchTo {
                harness: "codex".into(),
                model: String::new(),
                effort: None,
                model_name: None,
            },
            "pick a harness for the chief, and one of its models",
        ),
        (chief, to("codex", "astraeus"), "no lead"),
        (zeus, to("codex", "astraeus"), "no lead"),
        (
            9999,
            to("codex", "astraeus"),
            "no lead 9999 in this project",
        ),
        (second.id, to("codex", "astraeus"), "@lead-2 was removed"),
    ] {
        let refused = context
            .switch_lead(project, who, pick)
            .expect_err("refused");
        assert!(refused.to_string().contains(words), "{refused} for {who}");
    }
    assert_eq!(every_row(&context), before, "nothing written");
    passes(&context);
    assert_eq!(killed(&context), Vec::<String>::new(), "no window closed");
    assert_eq!(
        context.dispatcher.pane(added.id),
        pane,
        "its window stays open"
    );
    assert_eq!(
        count(
            &context,
            "SELECT COUNT(*) FROM event WHERE kind = 'lead.switched'"
        ),
        0
    );
    context.close();
}

/// A suspended project is not woken: the lead runs on the pick in the ledger, its conversation
/// ended and its note queued; the Resume opens it afresh on the pick, and the note is given.
#[test]
fn a_lead_of_a_suspended_project_switches_in_the_ledger_and_opens_at_the_resume() {
    let (context, project, added) = with_a_lead();
    context.close_project(project).unwrap();
    passes(&context);
    let launched = launches(&context, "lead-1").len();
    context
        .switch_lead(project, added.id, to("codex", "astraeus"))
        .expect("switched closed");
    passes(&context);
    assert_eq!(context.project(project).state, "suspended", "not woken");
    assert_eq!(
        launches(&context, "lead-1").len(),
        launched,
        "nothing opened"
    );
    assert_eq!(
        lead_now(&context, project).harness.as_deref(),
        Some("codex")
    );
    assert!(context
        .ledger
        .borrow()
        .current_conversation(added.id)
        .unwrap()
        .is_none());
    let note = context
        .ledger
        .borrow()
        .inbox(added.id, 10)
        .unwrap()
        .into_iter()
        .find(|m| m.body.starts_with(LEAD_HANDOVER))
        .expect("its note");
    assert_eq!(note.state, "queued");
    context.resume_project(project).unwrap();
    passes(&context);
    let fresh = context.codex.prepared().last().cloned().expect("on codex");
    assert_eq!(fresh["participant"]["handle"], "lead-1");
    assert!(fresh["resume"].is_null());
    context.codex.answer("lead-1", "Here");
    passes(&context);
    assert_ne!(context.message(note.id).state, "queued", "given to it");
    context.close();
}

/// A lead whose window closed by itself in an open project is switched and opened afresh.
#[test]
fn a_closed_lane_in_an_open_project_opens_afresh_on_the_pick() {
    let (context, project, added) = with_a_lead();
    context.exit("lead-1");
    passes(&context);
    assert!(context.dispatcher.pane(added.id).is_none());
    context
        .switch_lead(project, added.id, to("codex", "astraeus"))
        .unwrap();
    passes(&context);
    let fresh = context.codex.prepared().last().cloned().expect("on codex");
    assert_eq!(fresh["participant"]["handle"], "lead-1");
    assert!(fresh["message"].as_str().unwrap().contains(LEAD_HANDOVER));
    assert!(context.dispatcher.pane(added.id).is_some());
    context.close();
}

/// Two switches asked at once go one after the other: the lead ends on the second pick, in one
/// window, the first note taken back unless it was given, and no window opens on the first pick
/// after the second switch.
#[test]
fn two_switches_at_once_go_one_after_the_other_and_end_on_the_second() {
    let (context, project, added) = with_a_lead();
    let on_claude = context.adapter.prepared().len();
    let first = context.begin_switch_lead(project, added.id, to("codex", "astraeus"));
    let second = context.begin_switch_lead(project, added.id, to("claude-code", "claude-sonnet-5"));
    context.settle();
    passes(&context);
    first.take().expect("ended").expect("the first");
    let ended = second.take().expect("ended").expect("the second");
    let now = lead_now(&context, project);
    assert_eq!(
        (now.harness.as_deref(), now.model.as_deref()),
        (Some("claude-code"), Some("claude-sonnet-5"))
    );
    assert_eq!(now.model, ended.model);
    let fresh: Vec<Value> = context.adapter.prepared()[on_claude..]
        .iter()
        .filter(|launch| launch["participant"]["handle"] == "lead-1")
        .cloned()
        .collect();
    assert_eq!(fresh.len(), 1, "one window on the second pick: {fresh:?}");
    assert_eq!(fresh[0]["agent"]["model"], "claude-sonnet-5");
    assert!(fresh[0]["message"]
        .as_str()
        .unwrap()
        .contains(LEAD_HANDOVER));
    let host_last = context.host.last("lead-1").expect("a window");
    assert_eq!(
        context.dispatcher.pane(added.id).map(|pane| pane.id),
        Some(host_last.pane.id),
        "the window it has is the last one opened"
    );
    assert!(context.dispatcher.pane(added.id).is_some());
    let waiting = count(
        &context,
        "SELECT COUNT(*) FROM message WHERE body LIKE 'The person started you afresh%' AND state IN ('queued', 'delivering')",
    );
    assert!(waiting <= 1, "one note at most still on its way");
    assert_eq!(
        count(
            &context,
            "SELECT COUNT(*) FROM event WHERE kind = 'lead.switched'"
        ),
        2
    );
    context.close();
}

/// A lead whose window last ran on another model than its own (the card's `ranOn`, what the
/// dialog opens on), switched back to its own model: its window closes and a fresh one opens on
/// its own model with the note first. Red before: the pick was compared with its own model alone,
/// nothing moved, and the page said it started afresh (T-2664).
#[test]
fn a_lead_that_ran_on_another_model_switched_back_to_its_own_opens_afresh_on_it() {
    let (context, project, added) = with_a_lead();
    let own = lead_now(&context, project);
    context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE participant SET launched_model = 'claude-sonnet-5' WHERE id = ?",
            [added.id],
        )
        .unwrap();
    assert_eq!(
        lead_now(&context, project).ran_on.as_deref(),
        Some("claude-sonnet-5")
    );
    let before = launches(&context, "lead-1").len();
    let after = last_message(&context);
    let back = context
        .switch_lead(
            project,
            added.id,
            SwitchTo {
                harness: "claude-code".into(),
                model: own.model.clone().unwrap(),
                effort: own.effort.clone(),
                model_name: None,
            },
        )
        .expect("switched back");
    assert_eq!(back.ran_on, None);
    passes(&context);
    assert_eq!(killed(&context).len(), 1, "its window closed");
    let fresh = launches(&context, "lead-1");
    assert_eq!(fresh.len(), before + 1, "a fresh window");
    let launch = fresh.last().unwrap();
    assert!(launch["resume"].is_null());
    assert_eq!(
        launch["agent"]["model"],
        own.model.clone().unwrap().as_str()
    );
    assert!(
        mail_to(&context, project, "lead-1", after)
            .iter()
            .any(|body| body.starts_with(LEAD_HANDOVER)),
        "its note"
    );
    assert_eq!(
        count(
            &context,
            "SELECT COUNT(*) FROM event WHERE kind = 'lead.switched'"
        ),
        1
    );
    context.close();
}

/// A lead switched while its project is suspended, with an older note and a question already
/// waiting for it: at the Resume its fresh window is given the note that it started afresh first,
/// and the older words after it. Red before: the oldest message went first, ahead of the note
/// that says where its work is (T-2664).
#[test]
fn at_the_resume_after_a_suspended_switch_the_fresh_window_is_given_its_note_first() {
    let (context, project, added) = with_a_lead();
    context.close_project(project).unwrap();
    passes(&context);
    let older = context.note(project, "zeus", "lead-1", "An older note");
    let question = context
        .ledger
        .borrow_mut()
        .ask(
            project,
            &NewQuestion {
                from: Some("chief".into()),
                to: "lead-1".into(),
                body: Some("Which port?".into()),
                ..NewQuestion::default()
            },
        )
        .unwrap();
    context
        .switch_lead(project, added.id, to("codex", "astraeus"))
        .expect("switched closed");
    let note = context
        .ledger
        .borrow()
        .inbox(added.id, 10)
        .unwrap()
        .into_iter()
        .find(|m| m.body.starts_with(LEAD_HANDOVER))
        .expect("its note");
    context.resume_project(project).unwrap();
    passes(&context);
    assert_ne!(context.message(note.id).state, "queued", "the note first");
    assert_eq!(context.message(older.id).state, "queued", "{older:?}");
    assert_eq!(context.message(question.id).state, "queued");
    context.close();
}
