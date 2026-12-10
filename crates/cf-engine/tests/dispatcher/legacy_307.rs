//! A 3.0.7 ledger's copy-era rows under the engine (no-git §7.3, its engine-rig cases): a
//! session that ran in a copy opens in the project's folder afresh, its queued follow-up held
//! for its requester's word as any follow-up whose conversation is gone; a start withdraws a
//! held landing once, and a second start writes nothing; a feature the chief handed a lead is
//! never collected from the lead's turn. Built with the ledger's raw-SQL scaffolding; held to no
//! trace.

use std::path::PathBuf;

use cf_engine::folder::project_folder;
use cf_engine::testing::{Context, Made};
use cf_ledger::{NewLead, NewTask, ProjectView};
use serde_json::json;
use tempfile::TempDir;

struct World {
    context: Context,
    project: ProjectView,
    folder: PathBuf,
    dir: TempDir,
}

fn world() -> World {
    let context = Context::made(Made::default());
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("app");
    std::fs::create_dir(&folder).unwrap();
    let project = context
        .open_project(json!({
            "directory": folder.to_string_lossy(),
            "name": "app",
            "chief": { "harness": "claude-code", "model": "apollo" },
            "staff": [{ "agent": "zeus", "harness": "claude-code", "role": "worker", "tier": "standard" }],
        }))
        .unwrap()
        .unwrap();
    context.settle();
    let folder = project_folder(&project);
    World {
        context,
        project,
        folder,
        dir,
    }
}

impl World {
    fn pass(&self) {
        for _ in 0..3 {
            self.context.pass().unwrap();
            self.context.settle();
        }
    }

    fn count(&self, sql: &str) -> i64 {
        self.context
            .ledger
            .borrow()
            .sqlite()
            .query_row(sql, [], |row| row.get(0))
            .unwrap()
    }

    fn written(&self) -> (i64, i64, i64, i64) {
        (
            self.count("SELECT count(*) FROM message"),
            self.count("SELECT count(*) FROM event"),
            self.count("SELECT count(*) FROM conversation"),
            self.count("SELECT total_changes()"),
        )
    }
}

#[test]
fn a_queued_follow_up_of_a_copy_era_session_is_held_for_its_requesters_word() {
    let world = world();
    let id = world.project.id;
    // T-1, done in 3.0.7 by a session that worked in a copy of its own, still on disk.
    let number = world
        .context
        .create_task(
            id,
            NewTask {
                from: "chief".to_owned(),
                pool: Some("worker".to_owned()),
                tier: Some("standard".to_owned()),
                body: "Build the parser".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    let copy_folder = world.dir.path().join("copies").join("1-abcdef").join("T-1");
    std::fs::create_dir_all(&copy_folder).unwrap();
    std::fs::write(copy_folder.join("work.txt"), "the work\n").unwrap();
    let (session, _) = cf_ledger::testing::put_copy_session(
        &world.context.ledger.borrow(),
        id,
        "zeus",
        "amber-pine",
        number,
        &copy_folder.to_string_lossy(),
    );
    {
        let mut ledger = world.context.ledger.borrow_mut();
        ledger
            .sqlite()
            .execute(
                "UPDATE task SET assignee_id = ?1, state = 'accepted' WHERE project_id = ?2 AND number = ?3",
                rusqlite::params![session, id, number],
            )
            .unwrap();
        // Its brief was given to that session's window.
        ledger
            .sqlite()
            .execute(
                "INSERT INTO message (project_id, recipient_id, sender_id, kind, task_id, body,
                                      state, created_at, delivered_at)
                 SELECT t.project_id, ?1, t.requester_id, 'task', t.id, t.body, 'read', 'x', 'x'
                   FROM task t WHERE t.project_id = ?2 AND t.number = ?3",
                rusqlite::params![session, id, number],
            )
            .unwrap();
        ledger.start_conversation(session, "claude-code").unwrap();
    }
    let prepared = world.context.adapter.prepared().len();
    let opened = world.context.host.opened().len();

    // The chief's follow-up of T-1 goes to the window that did it, and was never in one.
    let follow_up = world
        .context
        .create_task(
            id,
            NewTask {
                from: "chief".to_owned(),
                after: Some(number),
                body: "Now the lexer".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();

    // Its launch left the copy's conversation, which it then could not go on in: the
    // follow-up waits for the chief's word, told once, and no window opened.
    assert_eq!(
        world.count(&format!(
            "SELECT count(*) FROM event WHERE kind = 'session.copy_left'
               AND json_extract(data, '$.session') = {session}"
        )),
        1
    );
    let thread = world.context.task(id, follow_up);
    assert_eq!(thread.task.state, "paused");
    let held: Vec<&str> = thread
        .messages
        .iter()
        .filter(|message| message.kind == "note")
        .map(|message| message.body.as_str())
        .collect();
    assert_eq!(held.len(), 1, "{held:?}");
    assert!(
        held[0].starts_with(&format!("T-{follow_up} is paused: "))
            && held[0].contains(&format!("cf task resume T-{follow_up}")),
        "{held:?}"
    );
    assert_eq!(world.context.adapter.prepared().len(), prepared);
    assert_eq!(world.context.host.opened().len(), opened);

    // Sent on by its requester: it opens in the project's folder, in a new conversation.
    world
        .context
        .resume_task(id, follow_up, "Go on in a window of your own");
    world.pass();
    let launches = world.context.adapter.prepared();
    let launch = launches
        .iter()
        .rfind(|launch| launch["participant"]["handle"] == "amber-pine")
        .expect("its window prepared");
    assert_eq!(launch["resume"], serde_json::Value::Null, "afresh");
    let folder = world.folder.to_string_lossy();
    assert_eq!(launch["directory"], json!(&*folder));
    for open in world.context.host.opened() {
        assert_eq!(open.cwd, folder, "{open:?}");
    }
    for launch in &launches {
        assert_ne!(
            launch["directory"],
            json!(copy_folder.to_string_lossy()),
            "{launch}"
        );
    }
    assert_eq!(world.context.task(id, follow_up).task.state, "working");
    assert_eq!(
        std::fs::read_to_string(copy_folder.join("work.txt")).unwrap(),
        "the work\n"
    );
    world.context.close();
}

#[test]
fn second_boot_writes_nothing() {
    let world = world();
    let id = world.project.id;
    let number = cf_ledger::testing::put_coordinator_task(
        &world.context.ledger.borrow(),
        id,
        "chief",
        "chief",
        "working",
        "Resume",
    );
    cf_ledger::testing::make_feature(&world.context.ledger.borrow(), id, number, false);
    let held =
        cf_ledger::testing::put_held_landing(&world.context.ledger.borrow(), id, number, "chief");
    let landed =
        cf_ledger::testing::put_held_landing(&world.context.ledger.borrow(), id, number, "chief");
    world
        .context
        .ledger
        .borrow()
        .sqlite()
        .execute("UPDATE message SET state = 'read' WHERE id = ?", [landed])
        .unwrap();
    let state = |message: i64| -> (String, Option<String>) {
        world
            .context
            .ledger
            .borrow()
            .sqlite()
            .query_row(
                "SELECT state, reason FROM message WHERE id = ?",
                [message],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    };

    world.context.make().settle_after_restart().unwrap();
    assert_eq!(state(held).0, "cancelled");
    assert_eq!(
        state(landed),
        ("read".to_owned(), Some("landing".to_owned())),
        "what landed is not withdrawn"
    );

    let written = world.written();
    world.context.make().settle_after_restart().unwrap();
    assert_eq!(world.written(), written, "a second start writes nothing");
    assert!(!world.dir.path().join("copies").exists());
    world.context.close();
}

/// A feature the chief handed a lead in 3.0.7, at work: the lead's words at the end of each turn,
/// at a look for its quota and at its exit are never the task's result, as a lead's window is a
/// lane of its own (`lane_alone`); only the lead's `cf task done` finishes it.
#[test]
fn a_handed_features_lead_turn_is_never_collected() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]);
    context.pass().unwrap();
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
                scope: "the site".to_owned(),
                own_hands: false,
            },
        )
        .expect("a lead")
        .handle;
    let number = context
        .create_task(
            project.id,
            NewTask {
                from: "chief".to_owned(),
                to: Some(lead.clone()),
                body: "Build Resume".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    cf_ledger::testing::make_feature(&context.ledger.borrow(), project.id, number, false);
    let passes = || {
        for _ in 0..6 {
            context.pass().unwrap();
        }
    };
    passes();
    context.adapter.answer(&lead, "On it.");
    passes();
    let unfinished = |when: &str| {
        let thread = context.task(project.id, number);
        assert_eq!(thread.task.state, "working", "{when}");
        let results = thread
            .messages
            .iter()
            .filter(|message| message.kind == "result")
            .count();
        assert_eq!(results, 0, "{when}");
    };
    unfinished("at work");
    for turn in 0..3 {
        context
            .adapter
            .answer(&lead, &format!("The totals are off by one line ({turn})."));
        passes();
        unfinished("after a turn");
    }
    context.adapter.answer(&lead, "Done, I think.");
    context.exit(&lead);
    passes();
    unfinished("after its exit");
    assert_eq!(*context.log.failures.borrow(), Vec::<String>::new());
    context.close();
}
