//! What the views say of copies and features: nothing where there is none (the golden of the
//! leads' step 0 holds that to the byte), and each row where there is one.

use cf_ledger::testing::put_here;
use serde_json::{json, Value};

use crate::fixture::{world, World};

fn task(w: &World, number: i64) -> Value {
    serde_json::to_value(
        w.ledger
            .task(w.project, number)
            .expect("read")
            .expect("a task"),
    )
    .expect("json")
}

fn project(w: &World) -> Value {
    serde_json::to_value(
        w.ledger
            .project(w.project)
            .expect("read")
            .expect("a project"),
    )
    .expect("json")
}

fn participant(w: &World, handle: &str) -> Value {
    project(w)["participants"]
        .as_array()
        .expect("participants")
        .iter()
        .find(|participant| participant["handle"] == handle)
        .unwrap_or_else(|| panic!("no @{handle}"))
        .clone()
}

fn says_nothing(value: &Value, keys: &[&str]) {
    for key in keys {
        assert!(value.get(key).is_none(), "{key} in {value}");
    }
}

#[test]
fn with_no_copy_and_no_feature_no_view_says_a_word_of_them() {
    let mut w = world();
    let (number, session) = w.at_work("worker");
    says_nothing(
        &task(&w, number),
        &["copy", "here", "brought", "under", "feature"],
    );
    says_nothing(&participant(&w, &session), &["copy"]);
    says_nothing(&project(&w), &["copies"]);
}

#[test]
fn a_projects_switch_and_build_folders_are_said_where_set() {
    let w = world().on();
    assert_eq!(
        project(&w)["copies"],
        json!({ "on": true, "buildFolders": [] })
    );
    w.set("UPDATE project SET copies = 0, build_folders = '[\"target\"]'");
    assert_eq!(
        project(&w)["copies"],
        json!({ "on": false, "buildFolders": ["target"] })
    );
}

#[test]
fn a_sessions_copy_and_a_tasks_say_their_rows_as_they_fill() {
    let mut w = world().on();
    let (number, session) = w.at_work("worker");
    // Asked, not named yet.
    assert_eq!(task(&w, number)["copy"], json!({ "task": number }));
    assert_eq!(participant(&w, &session)["copy"], json!({ "task": number }));
    let copy = w.work(number).expect("a copy");
    w.name(copy, "cf/T-1", true);
    let full = json!({
        "task": number,
        "folder": "/copies/cf/T-1",
        "branch": "cf/T-1",
        "base": "base-cf/T-1",
        "madeAt": "x",
    });
    assert_eq!(task(&w, number)["copy"], full);
    assert_eq!(participant(&w, &session)["copy"], full);
    w.set("UPDATE copy SET removed_at = 'y'");
    assert_eq!(task(&w, number)["copy"]["removedAt"], "y");
}

#[test]
fn a_task_says_here_and_what_was_brought() {
    let mut w = world();
    let number = w.open("worker");
    put_here(&w.ledger, w.project, number);
    assert_eq!(task(&w, number)["here"], true);
    w.set("UPDATE task SET brought_head = 'abc', brought_into = 'main', brought_at = 'x'");
    assert_eq!(
        task(&w, number)["brought"],
        json!({ "head": "abc", "into": "main", "at": "x" })
    );
}

#[test]
fn a_feature_says_its_owner_overseer_copy_and_look_and_a_task_under_it_says_which() {
    let mut w = world();
    let (feature, copy) = w.feature(true);
    let under = w.under("worker", feature);
    assert_eq!(task(&w, under)["under"], format!("T-{feature}"));
    assert_eq!(
        task(&w, feature)["feature"],
        json!({ "owner": "lead-1", "overseer": "chief", "copy": { "task": feature } })
    );
    w.name(copy.expect("a copy"), "cf/T-1", true);
    w.set("UPDATE feature SET looked_head = 'abc', looked_target = 'def', looked_branch = 'main', looked_at = 'x'");
    let view = task(&w, feature)["feature"].clone();
    assert_eq!(view["copy"]["branch"], "cf/T-1");
    assert_eq!(
        view["looked"],
        json!({ "head": "abc", "target": "def", "branch": "main", "at": "x" })
    );
    // The board and the lists say it as the thread does.
    let open = serde_json::to_value(w.ledger.open_tasks(w.project).expect("read")).expect("json");
    assert!(open
        .as_array()
        .expect("a list")
        .iter()
        .any(|task| task["number"] == under && task["under"] == format!("T-{feature}")));
}

#[test]
fn a_feature_with_no_branch_says_why_and_the_chiefs_own_is_overseen_by_the_person() {
    let mut w = world();
    let (feature, _) = w.owned_feature("chief", false);
    assert_eq!(
        task(&w, feature)["feature"],
        json!({
            "owner": "chief",
            "overseer": "human",
            "noCopyBecause": "this project's folder is no git repository's root",
        })
    );
    // With no chief in the project, the person oversees a lead's.
    let (lead_feature, _) = w.feature(false);
    assert_eq!(task(&w, lead_feature)["feature"]["overseer"], "chief");
    w.set("UPDATE participant SET left_at = 'x' WHERE handle = 'chief'");
    assert_eq!(task(&w, lead_feature)["feature"]["overseer"], "human");
}
