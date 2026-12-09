//! `changes.list` and `changes.file` on the bridge (leads step 24b; the step's contract, sections
//! 1.5 and 1.6): a feature's changes as the page reads them, real git on a repository made in a
//! temporary folder. What the page acts on is a field of an `ok: true` answer; a refusal is
//! words; neither wakes the dispatcher.

use cf_engine::testing::{repository, write, Made};
use cf_ledger::NewFeature;

use super::*;

/// A page over a project in a repository of its own, with a feature of the chief's whose copy
/// is made: the bridge's app end, the feature's number and its folder.
struct Changes {
    _daemon: Bridge,
    app: Bridge,
    rig: Rig,
    project: i64,
    feature: i64,
    folder: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

async fn changes() -> Changes {
    let kit = Context::made(Made {
        harnesses: vec!["claude-code"],
        ..Made::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let repo = repository(dir.path(), "app");
    kit.copies
        .keep_in(&cf_base::file::real_path(dir.path()).join("copies"));
    let opens_nothing: Opener =
        Rc::new(|_, _| Box::pin(async { Err("a test opens no file".to_owned()) }));
    let rig = rig_of(
        Env::default(),
        None,
        Specs::opening_with(opens_nothing),
        kit,
    );
    let (daemon, app) = bridge_pair_over(&rig.spawn);
    register(&daemon, &rig.page, &rig.spawn);
    let project = cf_ledger::testing::without_the_slot_rule(|| {
        rig.kit.open_project(json!({
            "directory": repo.to_string_lossy(),
            "name": "app",
            "chief": { "harness": "claude-code", "model": "apollo" },
            "staff": [],
        }))
    })
    .unwrap()
    .unwrap()
    .id;
    rig.kit.settle();
    let feature = rig
        .kit
        .dispatcher
        .open_feature(
            project,
            NewFeature {
                owner: "chief".to_owned(),
                requester: "chief".to_owned(),
                brief: "Resume".to_owned(),
                ..NewFeature::default()
            },
        )
        .await
        .unwrap()
        .number;
    let folder = rig
        .kit
        .task(project, feature)
        .task
        .feature
        .unwrap()
        .copy
        .unwrap()
        .folder
        .unwrap()
        .into();
    Changes {
        _daemon: daemon,
        app,
        rig,
        project,
        feature,
        folder,
        _dir: dir,
    }
}

impl Changes {
    async fn ask(&self, operation: &str, body: Value) -> Value {
        ask(&self.app, operation, body).await
    }
}

#[tokio::test]
async fn a_features_changes_are_a_page_of_files_then_a_part_of_one_and_neither_wakes_anything() {
    LocalSet::new()
        .run_until(async {
            let changes = changes().await;
            write(&changes.folder, "notes.txt", "one\ntwo\n");
            let (project, task) = (changes.project, changes.feature);
            let listed = changes
                .ask("changes.list", json!({ "project": project, "task": task }))
                .await;
            assert_eq!(listed["ok"], true, "{listed}");
            assert_eq!(listed["against"]["kind"], "target");
            assert_eq!(listed["against"]["name"], "main");
            assert_eq!(listed["against"]["base"].as_str().unwrap().len(), 40);
            assert_eq!(
                listed["files"],
                json!([{ "path": "notes.txt", "status": "added", "added": 2, "uncommitted": true, "untracked": true }])
            );
            assert_eq!(listed["total"], 1);
            for left_out in ["next", "carriedHidden", "unlisted", "countsUnread"] {
                assert!(listed.get(left_out).is_none(), "{left_out}: {listed}");
            }
            let part = changes
                .ask(
                    "changes.file",
                    json!({ "project": project, "task": task, "path": "notes.txt" }),
                )
                .await;
            assert_eq!(part["ok"], true, "{part}");
            assert_eq!(part["from"], 0);
            assert_eq!(part["stamp"].as_str().unwrap().len(), 16);
            assert!(part["text"]
                .as_str()
                .unwrap()
                .ends_with("@@ -0,0 +1,2 @@\n+one\n+two\n"));
            assert_eq!(part["against"], listed["against"]);
            for left_out in ["next", "cut", "binary", "tooLarge"] {
                assert!(part.get(left_out).is_none(), "{left_out}: {part}");
            }
            // `from` given back, past the diff's end: an empty part, nothing after it.
            let past = changes
                .ask(
                    "changes.file",
                    json!({ "project": project, "task": task, "path": "notes.txt", "from": 1_000_000 }),
                )
                .await;
            assert_eq!((past["ok"].clone(), past["text"].clone()), (json!(true), json!("")));
            // `after` the last path: an empty page; `whole` of a feature not landed: the same.
            let after = changes
                .ask(
                    "changes.list",
                    json!({ "project": project, "task": task, "after": "notes.txt", "whole": true }),
                )
                .await;
            assert_eq!(after["files"], json!([]), "{after}");
            assert_eq!(after["total"], 1);
            assert_eq!(changes.rig.kicks.get(), 0, "a read wakes nothing");
        })
        .await;
}

#[tokio::test]
async fn what_changes_cannot_answer_is_refused_in_words_and_wakes_nothing() {
    LocalSet::new()
        .run_until(async {
            let changes = changes().await;
            write(&changes.folder, "notes.txt", "one\n");
            let (project, task) = (changes.project, changes.feature);
            for (operation, body, words) in [
                (
                    "changes.list",
                    json!({ "project": 99, "task": task }),
                    "no project 99".to_owned(),
                ),
                (
                    "changes.list",
                    json!({ "project": project, "task": 99 }),
                    "no task T-99".to_owned(),
                ),
                (
                    "changes.list",
                    json!({ "project": project }),
                    "task is a whole number, not undefined".to_owned(),
                ),
                (
                    "changes.list",
                    json!({ "project": project, "task": task, "after": 7 }),
                    "after is the last path of the page before, not 7".to_owned(),
                ),
                (
                    "changes.file",
                    json!({ "project": project, "task": task, "path": "../app/README.md" }),
                    "path is a file's path inside the copy, as a page of changes named it"
                        .to_owned(),
                ),
                (
                    "changes.file",
                    json!({ "project": project, "task": task }),
                    "path is a file's path inside the copy, as a page of changes named it"
                        .to_owned(),
                ),
                (
                    "changes.file",
                    json!({ "project": project, "task": task, "path": "notes.txt", "from": -1 }),
                    "from is a character of the diff, a whole number".to_owned(),
                ),
                (
                    "changes.file",
                    json!({ "project": project, "task": task, "path": "README.md" }),
                    format!("README.md is not among T-{task}'s changes"),
                ),
            ] {
                assert_eq!(
                    changes.ask(operation, body.clone()).await,
                    json!({ "ok": false, "error": words }),
                    "{operation} {body}"
                );
            }
            assert_eq!(changes.rig.kicks.get(), 0, "a refusal wakes nothing");
        })
        .await;
}
