//! No chief on the page (leads step 23b, `[LEAD-36]`): New project opens a chief, one to three
//! leads, or both, in one write, each lead's pick checked as `lead.add` checks one; `chief.add`
//! adds a chief to a project its leads coordinate; the person sends a finished feature back
//! (`feature.reopen`) and answers a question put to them (`question.answer`); and how the chief
//! works is refused with no chief. A refusal makes nothing, launches nothing and wakes nothing.

use cf_ledger::{NewFeature, NewMember, NewProject, NewQuestion, NewTask, QuestionTo};

use super::members::{staffing, Staffing, LISTED_PICKS};
use super::*;

impl Staffing {
    fn ledger(&self) -> std::cell::RefMut<'_, cf_ledger::Ledger> {
        self.rig.kit.ledger.borrow_mut()
    }

    fn projects(&self) -> usize {
        self.rig
            .kit
            .ledger
            .borrow()
            .projects_without_sessions()
            .unwrap()
            .len()
    }

    fn launches(&self) -> usize {
        self.rig.kit.settle();
        self.rig.kit.adapter.prepared().len()
    }

    fn launched_in(&self, project: i64) -> Vec<String> {
        self.rig.kit.settle();
        self.rig
            .kit
            .adapter
            .prepared()
            .into_iter()
            .filter(|launch| launch["project"]["id"] == project)
            .map(|launch| launch["participant"]["handle"].as_str().unwrap().to_owned())
            .collect()
    }

    fn seats(&self, project: i64) -> Vec<cf_ledger::ParticipantView> {
        self.rig
            .kit
            .ledger
            .borrow()
            .project(project)
            .unwrap()
            .unwrap()
            .participants
    }

    fn seat(&self, project: i64, handle: &str) -> Option<cf_ledger::ParticipantView> {
        self.seats(project)
            .into_iter()
            .find(|participant| participant.handle == handle)
    }

    fn event_kinds(&self, project: i64) -> Vec<String> {
        self.rig
            .kit
            .ledger
            .borrow()
            .events(project, 0, 1000)
            .unwrap()
            .into_iter()
            .map(|event| event.kind)
            .collect()
    }

    fn rows(&self, table: &str) -> i64 {
        self.rig
            .kit
            .ledger
            .borrow()
            .sqlite()
            .query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |row| {
                row.get(0)
            })
            .unwrap()
    }
}

fn pick(at: usize) -> Value {
    let (harness, model, effort, _, _) = LISTED_PICKS[at];
    json!({ "harness": harness, "model": model, "effort": effort })
}

fn lead_row(at: usize, scope: &str, own_hands: bool) -> Value {
    let mut row = pick(at);
    row["scope"] = json!(scope);
    row["ownHands"] = json!(own_hands);
    row
}

fn with(mut body: Value, more: Value) -> Value {
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    body
}

/// A project of two leads and a member, made in the ledger as a New project's write makes one.
fn leads_project(staffing: &Staffing, name: &str, gate: bool) -> i64 {
    let lead = |scope: &str| cf_ledger::NewLead {
        harness: "codex".into(),
        model: Some("gpt-6.1-sol".into()),
        effort: None,
        model_name: None,
        scope: scope.into(),
        own_hands: false,
    };
    staffing
        .ledger()
        .create_project(&NewProject {
            directory: format!("/work/{name}"),
            name: name.into(),
            chief: None,
            leads: vec![lead("the site"), lead("the api")],
            staff: vec![NewMember {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: Some("zeus".into()),
                designer: false,
                roles: vec!["worker".into(), "reviewer".into()],
                tier: "standard".into(),
            }],
            gate,
            wake_up: None,
            specs: None,
            staff_rules: None,
            compaction: None,
            advisor_tool: false,
            prompt_suggestion: false,
            own_hands: false,
        })
        .unwrap()
        .id
}

fn seat_id(staffing: &Staffing, project: i64, handle: &str) -> i64 {
    staffing.seat(project, handle).expect(handle).id
}

/// The person's task in `project`, given to zeus and its brief delivered: its number and the
/// session that works on it.
fn humans_task_at_work(staffing: &Staffing, project: i64) -> (i64, String) {
    let zeus = seat_id(staffing, project, "zeus");
    let mut ledger = staffing.ledger();
    let number = ledger
        .create_task(
            project,
            &NewTask {
                from: "human".into(),
                pool: Some("worker".into()),
                tier: Some("standard".into()),
                body: "The parser".into(),
                ..NewTask::default()
            },
        )
        .unwrap()
        .task
        .number;
    let moved = ledger.assign_task(project, number, zeus).unwrap();
    let session = moved.task.assignee.clone().unwrap();
    let brief = moved.message.unwrap().id;
    if ledger.message(brief).unwrap().unwrap().state == "gated" {
        ledger.approve_message(brief, "human").unwrap();
    }
    ledger.begin_delivery(brief).unwrap();
    ledger
        .confirm_delivery(brief, Some(&json!({ "item": "i-1" })))
        .unwrap();
    (number, session)
}

fn asks(staffing: &Staffing, project: i64, from: &str, words: &str) -> cf_ledger::MessageView {
    staffing
        .ledger()
        .ask_to(
            project,
            &NewQuestion {
                from: Some(from.into()),
                body: Some(words.into()),
                ..NewQuestion::default()
            },
            &QuestionTo::TaskGiver,
        )
        .unwrap()
}

/// New project: the old solo body opens what it always opened, and with `leads: []` the same;
/// a leads-only body opens each lead on its own pick, what it leads and its own hands, and no
/// chief; both together, one write. A request the leads make bad, a partial chief pick among
/// them, opens nothing and launches nothing.
#[tokio::test]
async fn open_preserves_solo_and_builds_the_requested_coordinators_atomically() {
    LocalSet::new()
        .run_until(async {
            // The solo body, and the same with no leads: the same project.
            let mut made = Vec::new();
            for leads in [None, Some(json!([]))] {
                let staffing = staffing();
                let mut body = with(json!({ "directory": "/work/solo", "staff": [] }), pick(1));
                if let Some(leads) = leads {
                    body["leads"] = leads;
                }
                let opened = staffing.driven("project.open", body).await;
                assert_eq!(opened["ok"], true, "{opened}");
                let id = opened["project"]["id"].as_i64().unwrap();
                let seats: Vec<_> = staffing
                    .seats(id)
                    .into_iter()
                    .map(|p| (p.handle, p.role, p.harness, p.model, p.model_name, p.effort))
                    .collect();
                let launched = staffing.launched_in(id);
                made.push((seats, staffing.event_kinds(id), launched));
            }
            assert_eq!(made[0], made[1], "leads: [] is the solo project");
            assert_eq!(made[0].2, ["chief"]);

            // Leads only: two leads on two harnesses, no chief.
            let staffing = staffing();
            let opened = staffing
                .driven(
                    "project.open",
                    json!({
                        "directory": "/work/leads", "staff": [],
                        "leads": [lead_row(1, " The site ", true), lead_row(2, "The api", false)],
                    }),
                )
                .await;
            assert_eq!(opened["ok"], true, "{opened}");
            let id = opened["project"]["id"].as_i64().unwrap();
            assert!(staffing.seat(id, "chief").is_none(), "no chief");
            for (handle, at, scope, own_hands) in
                [("lead-1", 1, "The site", true), ("lead-2", 2, "The api", false)]
            {
                let lead = staffing.seat(id, handle).expect(handle);
                let (harness, _, effort, held, listed) = LISTED_PICKS[at];
                assert_eq!(
                    (
                        lead.harness.as_deref(),
                        lead.model.as_deref(),
                        lead.model_name.as_deref(),
                        lead.effort.as_deref()
                    ),
                    (Some(harness), Some(held), Some(listed), Some(effort)),
                    "{handle}"
                );
                let held_lead = lead.lead.expect("a lead's own");
                assert_eq!((held_lead.scope.as_str(), held_lead.own_hands), (scope, own_hands));
            }
            assert_eq!(staffing.launched_in(id), ["lead-1", "lead-2"], "each launched once, in order");

            // Both: a chief and a lead, one write.
            let both = staffing
                .driven(
                    "project.open",
                    with(
                        json!({ "directory": "/work/both", "staff": [], "leads": [lead_row(3, "Docs", false)] }),
                        pick(0),
                    ),
                )
                .await;
            assert_eq!(both["ok"], true, "{both}");
            let both = both["project"]["id"].as_i64().unwrap();
            assert_eq!(staffing.launched_in(both), ["chief", "lead-1"]);

            // Refused, whole: nothing made, nothing launched, nothing woken.
            let mut partial = json!({ "directory": "/work/bad", "staff": [], "harness": "claude-code",
                                      "leads": [lead_row(1, "x", false)] });
            partial["model"] = Value::Null;
            let mut no_model = lead_row(1, "x", false);
            no_model.as_object_mut().unwrap().remove("model");
            let mut no_hands = lead_row(1, "x", false);
            no_hands.as_object_mut().unwrap().remove("ownHands");
            let refusals = [
                (json!({ "directory": "/work/bad", "staff": [] }), "a project needs a chief or a lead"),
                (
                    json!({ "directory": "/work/bad", "staff": [], "leads": "lead-1" }),
                    "leads is a list of leads, not \"lead-1\"",
                ),
                (
                    json!({ "directory": "/work/bad", "staff": [], "leads": [
                        lead_row(1, "a", false), lead_row(1, "b", false),
                        lead_row(1, "c", false), lead_row(1, "d", false)] }),
                    "a project has at most 3 leads: remove one first",
                ),
                (
                    json!({ "directory": "/work/bad", "staff": [], "leads": [lead_row(1, "a", false), lead_row(2, "  ", false)] }),
                    "a lead needs its scope: what it leads",
                ),
                (
                    json!({ "directory": "/work/bad", "staff": [], "leads": [with(lead_row(1, "a", false), json!({ "scope": 42 }))] }),
                    "a lead needs its scope: what it leads",
                ),
                (
                    json!({ "directory": "/work/bad", "staff": [], "leads": [no_hands] }),
                    "Do with your own hands is on (true) or off (false)",
                ),
                (
                    json!({ "directory": "/work/bad", "staff": [], "leads": [with(lead_row(1, "a", false), json!({ "ownHands": "yes" }))] }),
                    "Do with your own hands is on (true) or off (false)",
                ),
                (json!({ "directory": "/work/bad", "staff": [], "leads": [no_model] }), ""),
                (partial, ""),
                (
                    json!({ "directory": "/work/bad", "staff": [], "leads": [with(lead_row(1, "a", false), json!({ "model": "claude-mythos-9" }))] }),
                    "",
                ),
            ];
            let (projects, launches, kicks) =
                (staffing.projects(), staffing.launches(), staffing.rig.kicks.get());
            for (body, words) in refusals {
                let refused = staffing.driven("project.open", body.clone()).await;
                assert_eq!(refused["ok"], false, "{body}: {refused}");
                if !words.is_empty() {
                    assert_eq!(refused["error"], words, "{body}");
                }
                assert_eq!(staffing.projects(), projects, "{body}: nothing made");
                assert_eq!(staffing.launches(), launches, "{body}: nothing launched");
                assert_eq!(staffing.rig.kicks.get(), kicks, "{body}: nothing woken");
            }
            // The partial pick is the chief's pick refused, never a leads-only project.
            let mut partial = json!({ "directory": "/work/bad", "staff": [], "harness": "claude-code",
                                      "leads": [lead_row(1, "x", false)] });
            partial["model"] = Value::Null;
            let chief_words = staffing
                .driven("project.open", json!({ "directory": "/work/bad", "staff": [], "harness": "claude-code" }))
                .await;
            assert_eq!(staffing.driven("project.open", partial).await, chief_words);
        })
        .await;
}

/// `chief.add`: a pick checked as Add lead checks one, on each harness; its mode omitted, on or
/// off; one `chief.added`; its window launched once in an open project, at Resume in a closed
/// one; a second chief refused, nothing launched and nothing woken.
#[tokio::test]
async fn chief_add_checks_the_pick_and_adds_only_the_chief() {
    LocalSet::new()
        .run_until(async {
            for (at, (harness, _, effort, held, listed)) in LISTED_PICKS.iter().enumerate() {
                let staffing = staffing();
                let opened = staffing
                    .driven(
                        "project.open",
                        json!({ "directory": "/work/leads", "staff": [], "leads": [lead_row(1, "The site", false)] }),
                    )
                    .await;
                let project = opened["project"]["id"].as_i64().unwrap();
                let own_hands = [None, Some(true), Some(false)][at % 3];
                let mut body = with(json!({ "project": project }), pick(at));
                if let Some(on) = own_hands {
                    body["ownHands"] = json!(on);
                }
                let kicks = staffing.rig.kicks.get();
                let added = staffing.driven("chief.add", body.clone()).await;
                assert_eq!(added["ok"], true, "{harness}: {added}");
                assert_eq!(staffing.rig.kicks.get(), kicks + 1, "{harness}: woken once");
                assert_eq!(added["chief"]["handle"], "chief");
                assert_eq!(added["chief"]["role"], "chief");
                let chief = staffing.seat(project, "chief").expect("the chief");
                assert_eq!(
                    (
                        chief.harness.as_deref(),
                        chief.model.as_deref(),
                        chief.model_name.as_deref(),
                        chief.effort.as_deref()
                    ),
                    (Some(*harness), Some(*held), Some(*listed), Some(*effort)),
                    "{harness}"
                );
                assert_eq!(added["chief"]["id"], chief.id);
                let view = staffing.ledger().project(project).unwrap().unwrap();
                assert_eq!(view.own_hands, own_hands == Some(true), "{harness}");
                assert_eq!(
                    staffing.event_kinds(project).iter().filter(|k| *k == "chief.added").count(),
                    1
                );
                assert_eq!(staffing.launched_in(project), ["lead-1", "chief"], "{harness}");
                // A second: refused, nothing launched, nothing woken.
                let kicks = staffing.rig.kicks.get();
                let again = staffing.driven("chief.add", body).await;
                assert_eq!(again, json!({ "ok": false, "error": "this project has a chief" }));
                assert_eq!(staffing.launched_in(project), ["lead-1", "chief"]);
                assert_eq!(staffing.rig.kicks.get(), kicks);
            }

            // A pick the harness does not list, a bad mode and a missing model: refused.
            let staffing = staffing();
            let opened = staffing
                .driven(
                    "project.open",
                    json!({ "directory": "/work/leads", "staff": [], "leads": [lead_row(1, "The site", false)] }),
                )
                .await;
            let project = opened["project"]["id"].as_i64().unwrap();
            let kicks = staffing.rig.kicks.get();
            for body in [
                json!({ "project": project, "harness": "claude-code", "model": "claude-mythos-9", "effort": "high" }),
                with(json!({ "project": project, "ownHands": "yes" }), pick(1)),
                json!({ "project": project, "harness": "claude-code" }),
                json!({ "project": "one", "harness": "claude-code", "model": "claude-opus-5-5" }),
            ] {
                let refused = staffing.driven("chief.add", body.clone()).await;
                assert_eq!(refused["ok"], false, "{body}: {refused}");
                assert!(staffing.seat(project, "chief").is_none(), "{body}");
            }
            assert_eq!(staffing.rig.kicks.get(), kicks, "a refusal wakes nothing");

            // Closed: added, and launched only by Resume.
            let closed = staffing.driven("project.close", json!({ "project": project })).await;
            assert_eq!(closed["ok"], true, "{closed}");
            let before = staffing.launched_in(project).len();
            let added = staffing
                .driven("chief.add", with(json!({ "project": project }), pick(1)))
                .await;
            assert_eq!(added["ok"], true, "{added}");
            assert_eq!(staffing.launched_in(project).len(), before, "nothing launched while closed");
            let resumed = staffing.driven("project.resume", json!({ "project": project })).await;
            assert_eq!(resumed["ok"], true, "{resumed}");
            assert_eq!(
                staffing.launched_in(project).iter().filter(|h| *h == "chief").count(),
                1,
                "Resume launches it once"
            );
        })
        .await;
}

/// `feature.reopen`: a finished feature goes back to its owner, working, with the person's words
/// as its one defect; a plain task and a task under a feature are no feature and nothing moves;
/// words that are no text, blank or too long, and a closed project, are refused.
#[tokio::test]
async fn human_can_reopen_only_a_feature_and_the_owner_receives_the_defect() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let project = leads_project(&staffing, "app", false);
            let lead = seat_id(&staffing, project, "lead-1");
            let (feature, child) = {
                let mut ledger = staffing.ledger();
                let feature = ledger
                    .open_feature(
                        project,
                        &NewFeature {
                            owner: "lead-1".into(),
                            requester: "lead-1".into(),
                            brief: "The site".into(),
                            no_copy_because: Some("no git here".into()),
                            ..NewFeature::default()
                        },
                    )
                    .unwrap()
                    .number;
                let child = ledger
                    .create_task(
                        project,
                        &NewTask {
                            from: "lead-1".into(),
                            pool: Some("worker".into()),
                            tier: Some("standard".into()),
                            feature: Some(feature),
                            body: "The header".into(),
                            ..NewTask::default()
                        },
                    )
                    .unwrap()
                    .task
                    .number;
                ledger.cancel_task(project, child, "lead-1").unwrap();
                ledger.record_result_by(project, feature, lead, "Built").unwrap();
                (feature, child)
            };
            let (plain, _) = humans_task_at_work(&staffing, project);
            staffing.ledger().record_result(project, plain, "Parsed").unwrap();

            let thread = |number: i64| {
                staffing
                    .rig
                    .kit
                    .ledger
                    .borrow()
                    .task(project, number)
                    .unwrap()
                    .unwrap()
            };
            let messages = || staffing.rows("message");
            // Not a feature: refused in the ledger's words, nothing moves.
            let kicks = staffing.rig.kicks.get();
            for number in [plain, child] {
                let (state, count) = (thread(number).task.state, messages());
                let refused = staffing
                    .driven("feature.reopen", json!({ "project": project, "task": number, "words": "Again" }))
                    .await;
                assert_eq!(
                    refused,
                    json!({ "ok": false, "error": format!("T-{number} is no feature (cf task list shows them)") }),
                );
                assert_eq!(thread(number).task.state, state, "T-{number} unchanged");
                assert_eq!(messages(), count, "T-{number}: no message");
            }
            for words in [json!(42), json!("   "), json!("x".repeat(1_000_001)), Value::Null] {
                let refused = staffing
                    .driven("feature.reopen", json!({ "project": project, "task": feature, "words": words }))
                    .await;
                assert_eq!(refused["ok"], false, "{refused}");
            }
            assert_eq!(staffing.rig.kicks.get(), kicks, "a refusal wakes nothing");
            assert_eq!(thread(feature).task.state, "done");

            let sent = staffing
                .driven(
                    "feature.reopen",
                    json!({ "project": project, "task": feature, "words": "Defect: the footer" }),
                )
                .await;
            assert_eq!(sent["ok"], true, "{sent}");
            assert_eq!(staffing.rig.kicks.get(), kicks + 1, "woken once");
            let now = thread(feature);
            assert_eq!(sent["task"], serde_json::to_value(&now.task).unwrap());
            assert_eq!((now.task.state.as_str(), now.task.assignee.as_deref()), ("working", Some("lead-1")));
            let defects: Vec<i64> = staffing
                .rig
                .kit
                .ledger
                .borrow()
                .inbox(lead, 100)
                .unwrap()
                .into_iter()
                .filter(|m| m.body.contains("Defect: the footer"))
                .map(|m| m.id)
                .collect();
            assert_eq!(defects.len(), 1, "the owner has the defect once");
            let again = staffing
                .driven("feature.reopen", json!({ "project": project, "task": feature, "words": "Again" }))
                .await;
            assert_eq!(again["ok"], false, "a working feature is not sent back: {again}");

            // A closed project: refused.
            {
                let mut ledger = staffing.ledger();
                if ledger.message(defects[0]).unwrap().unwrap().state == "queued" {
                    ledger.begin_delivery(defects[0]).unwrap();
                    ledger
                        .confirm_delivery(defects[0], Some(&json!({ "item": "i-9" })))
                        .unwrap();
                }
                ledger.record_result_by(project, feature, lead, "Fixed").unwrap();
            }
            staffing.ledger().set_project_state(project, "suspended").unwrap();
            let closed = staffing
                .driven("feature.reopen", json!({ "project": project, "task": feature, "words": "Again" }))
                .await;
            assert_eq!(closed, json!({ "ok": false, "error": "app is closed: resume it first" }));
            assert_eq!(thread(feature).task.state, "done");
        })
        .await;
}

/// `question.answer`: the person answers a question put to them, read in For you, from the
/// project named: `{ok: true}`, one queued answer to the asker on its binding. A question of
/// another project, no question, someone else's, gated, answered, words that are no text or
/// blank, and a closed project are refused, and no answer is made and nothing woken. A chief
/// added between the question and the answer leaves it the person's.
#[tokio::test]
async fn human_answers_its_own_question_through_the_page_into_the_asking_window() {
    LocalSet::new()
        .run_until(async {
            for gate in [false, true] {
                let staffing = staffing();
                let project = leads_project(&staffing, "app", gate);
                let other = leads_project(&staffing, "web", gate);
                let (task, session) = humans_task_at_work(&staffing, project);
                let question = asks(&staffing, project, &session, "Which parser?");
                assert_eq!(question.recipient, "human");
                let unread = staffing
                    .driven("inbox.get", json!({ "project": project, "participant": "human", "unread": true }))
                    .await;
                assert_eq!(unread["ok"], true, "{unread}");
                let listed: Vec<i64> = unread["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|m| m["id"].as_i64().unwrap())
                    .collect();
                assert_eq!(listed, [question.id], "gate={gate}: For you lists it");

                // A chief added between the question and the answer.
                if gate {
                    let added = staffing
                        .driven("chief.add", with(json!({ "project": project }), pick(1)))
                        .await;
                    assert_eq!(added["ok"], true, "{added}");
                }

                let answers = || staffing.rows("message");
                let kicks = staffing.rig.kicks.get();
                let count = answers();
                let note = staffing
                    .ledger()
                    .note(
                        project,
                        &cf_ledger::NewNote {
                            from: Some("lead-1".into()),
                            to: "human".into(),
                            body: "FYI".into(),
                            task: None,
                        },
                    )
                    .unwrap()
                    .id;
                let count = count + 1;
                let missing = |id: i64| json!({ "ok": false, "error": format!("no question m-{id} in this project") });
                for (body, said) in [
                    (json!({ "project": other, "message": question.id, "words": "PEG" }), missing(question.id)),
                    (json!({ "project": project, "message": note, "words": "PEG" }), missing(note)),
                    (json!({ "project": project, "message": 99_999, "words": "PEG" }), missing(99_999)),
                    (
                        json!({ "project": project, "message": question.id, "words": 42 }),
                        json!({ "ok": false, "error": "words must be text, not empty, at most 1000000 characters" }),
                    ),
                    (
                        json!({ "project": project, "message": question.id, "words": "  " }),
                        json!({ "ok": false, "error": "words must be text, not empty, at most 1000000 characters" }),
                    ),
                ] {
                    assert_eq!(staffing.driven("question.answer", body.clone()).await, said, "{body}");
                }
                assert_eq!(answers(), count, "gate={gate}: no answer made");
                assert_eq!(staffing.rig.kicks.get(), kicks, "gate={gate}: nothing woken");

                let answered = staffing
                    .driven(
                        "question.answer",
                        json!({ "project": project, "message": question.id, "words": "Use PEG" }),
                    )
                    .await;
                assert_eq!(answered, json!({ "ok": true }), "gate={gate}");
                assert_eq!(staffing.rig.kicks.get(), kicks + 1, "gate={gate}: woken once");
                let answer = staffing
                    .rig
                    .kit
                    .ledger
                    .borrow()
                    .sqlite()
                    .query_row(
                        "SELECT id FROM message WHERE reply_to = ? AND kind = 'answer'",
                        [question.id],
                        |row| row.get::<_, i64>(0),
                    )
                    .unwrap();
                let answer = staffing.rig.kit.ledger.borrow().message(answer).unwrap().unwrap();
                assert_eq!(
                    (
                        answer.recipient.as_str(),
                        answer.sender.as_deref(),
                        answer.body.as_str(),
                        answer.task_number,
                    ),
                    (session.as_str(), Some("human"), "Use PEG", Some(task)),
                    "gate={gate}: to the asker, on its binding"
                );
                assert_ne!(answer.state, "gated", "gate={gate}: the person's answer is never held");
                let twice = staffing
                    .driven(
                        "question.answer",
                        json!({ "project": project, "message": question.id, "words": "Again" }),
                    )
                    .await;
                assert_eq!(twice, json!({ "ok": false, "error": format!("m-{} has its answer", question.id) }));

                // Someone else's question, in this project: the page's own words; the ledger and
                // the agents' API keep theirs.
                let lead = seat_id(&staffing, project, "lead-1");
                let theirs = staffing
                    .ledger()
                    .ask_to(
                        project,
                        &NewQuestion {
                            from: Some(session.clone()),
                            body: Some("Lead?".into()),
                            ..NewQuestion::default()
                        },
                        &QuestionTo::Named("lead-1".into()),
                    )
                    .unwrap();
                assert_eq!(theirs.recipient, "lead-1");
                let human = seat_id(&staffing, project, "human");
                let ledger_code = staffing
                    .ledger()
                    .answer(theirs.id, human, Some(&json!("Mine")), None)
                    .err()
                    .and_then(|refused| refused.code());
                assert_eq!(ledger_code, Some("not-your-question"));
                let kicks = staffing.rig.kicks.get();
                let refused = staffing
                    .driven(
                        "question.answer",
                        json!({ "project": project, "message": theirs.id, "words": "Mine" }),
                    )
                    .await;
                assert_eq!(refused, json!({ "ok": false, "error": "the question was not put to you" }));
                assert_eq!(staffing.rig.kicks.get(), kicks);
                let _ = lead;

                // A closed project takes no answer.
                let second = asks(&staffing, project, &session, "And the lexer?");
                staffing.ledger().set_project_state(project, "suspended").unwrap();
                let closed = staffing
                    .driven(
                        "question.answer",
                        json!({ "project": project, "message": second.id, "words": "Later" }),
                    )
                    .await;
                assert_eq!(closed, json!({ "ok": false, "error": "app is closed: resume it first" }));
            }
        })
        .await;
}

/// `project.own_hands` with no chief: refused in the ledger's words, nothing woken; with one,
/// written.
#[tokio::test]
async fn mode_writes_on_the_page_require_a_chief() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let project = leads_project(&staffing, "app", false);
            let kicks = staffing.rig.kicks.get();
            for on in [false, true] {
                let refused = staffing
                    .driven(
                        "project.own_hands",
                        json!({ "project": project, "ownHands": on }),
                    )
                    .await;
                assert_eq!(
                    refused,
                    json!({ "ok": false, "error": "Do with your own hands needs a chief" }),
                    "on={on}"
                );
            }
            assert_eq!(staffing.rig.kicks.get(), kicks);
            let set = staffing
                .driven(
                    "project.own_hands",
                    json!({ "project": staffing.project, "ownHands": true }),
                )
                .await;
            assert_eq!(set["ok"], true, "{set}");
        })
        .await;
}

/// Send back takes a feature that is done or failed, as any reopen does; an accepted one is
/// refused in the ledger's words (an overseer's failed check reopens it, another operation).
#[tokio::test]
async fn send_back_takes_a_failed_feature_and_refuses_an_accepted_one() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let project = leads_project(&staffing, "app", false);
            let lead = seat_id(&staffing, project, "lead-2");
            let feature = |brief: &str, fails: bool| {
                let mut ledger = staffing.ledger();
                let number = ledger
                    .open_feature(
                        project,
                        &NewFeature {
                            owner: "lead-2".into(),
                            requester: "lead-2".into(),
                            brief: brief.into(),
                            no_copy_because: Some("no git here".into()),
                            ..NewFeature::default()
                        },
                    )
                    .unwrap()
                    .number;
                if fails {
                    ledger.fail_task(project, number, "it broke").unwrap();
                } else {
                    ledger
                        .record_result_by(project, number, lead, "Built")
                        .unwrap();
                }
                number
            };
            let (accepted, failed) = (feature("The api", false), feature("The cli", true));
            staffing
                .ledger()
                .accept_task(project, accepted, "human")
                .unwrap();
            let state = |number: i64| {
                staffing
                    .rig
                    .kit
                    .ledger
                    .borrow()
                    .task(project, number)
                    .unwrap()
                    .unwrap()
                    .task
                    .state
            };
            assert_eq!(state(failed), "failed");
            let refused = staffing
                .driven(
                    "feature.reopen",
                    json!({ "project": project, "task": accepted, "words": "Again" }),
                )
                .await;
            assert_eq!(refused["ok"], false, "{refused}");
            assert_eq!(state(accepted), "accepted");
            let sent = staffing
                .driven(
                    "feature.reopen",
                    json!({ "project": project, "task": failed, "words": "Again" }),
                )
                .await;
            assert_eq!(sent["ok"], true, "{sent}");
            assert_eq!(sent["task"]["state"], "working");
        })
        .await;
}

/// Each initial lead and an added chief are checked against the listing their picker was shown
/// (its read), not the harness's newest: two rows on one harness, each with its read, held as
/// that listing gives them; a row whose read lists no such model is refused, and nothing made.
#[tokio::test]
async fn initial_leads_and_an_added_chief_are_checked_against_the_read_they_were_shown() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let shown = staffing.reads("devin").await["read"]
                .as_str()
                .unwrap()
                .to_owned();
            let again = staffing.reads("devin").await["read"]
                .as_str()
                .unwrap()
                .to_owned();
            let mut later = super::members::recorded("devin");
            later.models.retain(|model| model.id == "adaptive");
            staffing.lists_of("devin").set(later);
            let last = staffing.reads("devin").await["read"]
                .as_str()
                .unwrap()
                .to_owned();
            let row = |read: &str, scope: &str| {
                json!({ "harness": "devin", "model": "claude-opus-5-5-fast", "effort": "medium",
                        "read": read, "scope": scope, "ownHands": false })
            };
            let projects = staffing.projects();
            let refused = staffing
                .driven(
                    "project.open",
                    json!({ "directory": "/work/stale", "staff": [], "leads": [row(&shown, "a"), row(&last, "b")] }),
                )
                .await;
            assert_eq!(
                refused,
                json!({ "ok": false, "error": "devin does not list claude-opus-5-5-fast: pick one of its models" })
            );
            assert_eq!(staffing.projects(), projects, "nothing made");

            let opened = staffing
                .driven(
                    "project.open",
                    json!({ "directory": "/work/leads", "staff": [], "leads": [row(&shown, "a"), row(&again, "b")] }),
                )
                .await;
            assert_eq!(opened["ok"], true, "{opened}");
            let project = opened["project"]["id"].as_i64().unwrap();
            for handle in ["lead-1", "lead-2"] {
                let lead = staffing.seat(project, handle).expect(handle);
                assert_eq!(
                    (
                        lead.model.as_deref(),
                        lead.effort.as_deref(),
                        lead.model_name.as_deref()
                    ),
                    (
                        Some("claude-opus-5-5-medium-fast"),
                        Some("medium"),
                        Some("claude-opus-5-5-fast")
                    ),
                    "{handle}: as the listing it was picked from gives it"
                );
            }
            let added = staffing
                .driven(
                    "chief.add",
                    json!({ "project": project, "harness": "devin", "model": "claude-opus-5-5-fast",
                            "effort": "medium", "read": shown }),
                )
                .await;
            assert_eq!(added["ok"], true, "{added}");
            assert_eq!(added["chief"]["model"], "claude-opus-5-5-medium-fast");
        })
        .await;
}

/// Review T-2629, 3: `leads` left out and `leads: []` are a project with no lead; `leads: null`
/// is no list, refused as any other: nothing made, launched or woken.
#[tokio::test]
async fn open_refuses_leads_that_are_null() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let (projects, launches, kicks) = (
                staffing.projects(),
                staffing.launches(),
                staffing.rig.kicks.get(),
            );
            let rows = staffing.rows("participant");
            let refused = staffing
                .driven(
                    "project.open",
                    with(
                        json!({ "directory": "/work/null", "staff": [], "leads": null }),
                        pick(1),
                    ),
                )
                .await;
            assert_eq!(
                refused,
                json!({ "ok": false, "error": "leads is a list of leads, not null" })
            );
            assert_eq!(staffing.projects(), projects, "nothing made");
            assert_eq!(staffing.rows("participant"), rows);
            assert_eq!(staffing.launches(), launches, "nothing launched");
            assert_eq!(staffing.rig.kicks.get(), kicks, "nothing woken");
        })
        .await;
}

/// What the agent `handle`'s window was given, its items in order.
fn saw(kit: &Context, handle: &str) -> String {
    let items = kit.adapter.agent(handle).items;
    let texts: Vec<&str> = items.iter().map(|item| &*item.text).collect();
    texts.join("\n")
}

fn passes(kit: &Context, count: usize) {
    for _ in 0..count {
        kit.pass().unwrap();
    }
}

/// Review T-2629, 6: the person's answer given through the page (`question.answer`) goes through
/// the dispatcher's passes into the window that asked, once, and the task waiting on it works
/// again; then a question with no task from the same window, answered the same way, reaches it.
#[tokio::test]
async fn the_persons_page_answer_reaches_the_asking_pane_on_its_task_and_with_no_task() {
    LocalSet::new()
        .run_until(async {
            let staffing = staffing();
            let kit = &staffing.rig.kit;
            let project = kit
                .open_project(json!({
                    "directory": "/work/app",
                    "name": "app",
                    "leads": [
                        { "harness": "claude-code", "model": "claude-opus-5", "scope": "the site", "ownHands": false },
                    ],
                    "staff": [{ "agent": "zeus", "harness": "claude-code", "roles": ["worker"], "tier": "standard" }],
                }))
                .unwrap()
                .expect("the project")
                .id;
            let number = kit
                .create_task(
                    project,
                    NewTask {
                        from: "human".into(),
                        pool: Some("worker".into()),
                        tier: Some("standard".into()),
                        body: "Parser".into(),
                        ..NewTask::default()
                    },
                )
                .task
                .number;
            passes(kit, 2);
            let session = kit.task(project, number).task.assignee.expect("a session");
            let human = kit.id(project, "human");
            kit.adapter.answer(
                "zeus",
                "Should I continue with the live runs, or stop here so you can review the findings first?",
            );
            passes(kit, 2);
            assert_eq!(kit.task(project, number).task.state, "waiting");
            let question = kit
                .inbox(human)
                .into_iter()
                .find(|m| m.kind == "question")
                .expect("the person's question")
                .id;
            let answered = staffing
                .driven(
                    "question.answer",
                    json!({ "project": project, "message": question, "words": "ANSI." }),
                )
                .await;
            assert_eq!(answered, json!({ "ok": true }));
            passes(kit, 3);
            let given = format!("· T-{number} · answer from @human]\nANSI.");
            assert_eq!(saw(kit, "zeus").matches(&given).count(), 1, "{}", saw(kit, "zeus"));
            assert_eq!(kit.task(project, number).task.state, "working", "it works again");
            passes(kit, 2);
            assert_eq!(saw(kit, "zeus").matches(&given).count(), 1, "once");

            // Its result, the person's accept, and a question with no task from the same window.
            kit.adapter.answer("zeus", "Parsed, in ANSI.");
            passes(kit, 2);
            assert_eq!(kit.task(project, number).task.state, "done");
            kit.ledger
                .borrow_mut()
                .accept_task(project, number, "human")
                .expect("accepted");
            passes(kit, 2);
            let taskless = asks(&staffing, project, &session, "Anything else?");
            assert_eq!((taskless.recipient.as_str(), taskless.task_number), ("human", None));
            let answered = staffing
                .driven(
                    "question.answer",
                    json!({ "project": project, "message": taskless.id, "words": "Nothing else." }),
                )
                .await;
            assert_eq!(answered, json!({ "ok": true }));
            passes(kit, 3);
            assert_eq!(
                saw(kit, "zeus").matches("answer from @human]\nNothing else.").count(),
                1,
                "{}",
                saw(kit, "zeus")
            );
        })
        .await;
}
