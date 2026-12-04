//! A task's accept into its feature (leads step 19: D1a's C12 with the target a parameter).
//! Real git, on repositories made in temporary folders, and the engine's own fakes for the
//! harnesses. The target is the feature's worktree; the project's branch, its index and every
//! byte of its folder stay as they were. Held to no trace: Node made no copy.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cf_engine::testing::{commit, git, git_in, repository, write, Context, Made};
use cf_ledger::{CopyRow, NewTask, ProjectView};
use cf_proto::agents::Harness;
use serde_json::json;
use tempfile::TempDir;

struct World {
    context: Context,
    project: ProjectView,
    repo: PathBuf,
    _dir: TempDir,
}

fn world() -> World {
    world_with_reftable(false)
}

fn world_with_reftable(reftable: bool) -> World {
    let context = Context::made(Made {
        harnesses: Harness::ALL.into_iter().map(Harness::kind).collect(),
        ..Made::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let repo = if reftable {
        let folder = dir.path().join("app");
        std::fs::create_dir(&folder).unwrap();
        let folder = cf_base::file::real_path(&folder);
        git(
            &folder,
            &["init", "-q", "-b", "main", "--ref-format=reftable"],
        );
        write(&folder, "README.md", "a project\n");
        commit(&folder, "first");
        folder
    } else {
        repository(dir.path(), "app")
    };
    write(&repo, ".gitignore", "*.log\nsecret.env\n");
    commit(&repo, "ignores");
    let root = cf_base::file::real_path(dir.path()).join("copies");
    context.copies.keep_in(&root);
    let member = |role: &str| json!({ "agent": "zeus", "harness": "claude-code", "role": role, "tier": "standard" });
    let project = cf_ledger::testing::without_the_slot_rule(|| {
        context.open_project(json!({
            "directory": repo.to_string_lossy(),
            "name": "app",
            "chief": { "harness": "claude-code", "model": "apollo" },
            "staff": [member("worker"), member("reviewer")],
        }))
    })
    .unwrap()
    .unwrap();
    context.settle();
    World {
        context,
        project,
        repo,
        _dir: dir,
    }
}

/// What a folder holds, every file's bytes but git's own, and what git says of its branch,
/// head, index and stashes.
#[derive(Debug, PartialEq)]
struct Bytes {
    files: BTreeMap<String, Vec<u8>>,
    head: String,
    branch: String,
    index: Vec<u8>,
    stashes: String,
}

fn files_under(top: &Path, at: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
    for entry in std::fs::read_dir(at).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|name| name == ".git") {
            continue;
        }
        if path.is_dir() {
            files_under(top, &path, files);
        } else {
            let name = path
                .strip_prefix(top)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            files.insert(name, std::fs::read(&path).unwrap());
        }
    }
}

fn bytes(folder: &Path) -> Bytes {
    let mut files = BTreeMap::new();
    files_under(folder, folder, &mut files);
    let index = PathBuf::from(git(
        folder,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    ));
    Bytes {
        files,
        head: git(folder, &["rev-parse", "HEAD"]),
        branch: git_in(folder, &["symbolic-ref", "-q", "HEAD"]).out,
        index: std::fs::read(index).unwrap_or_default(),
        stashes: git(folder, &["stash", "list"]),
    }
}

impl World {
    fn pass(&self) {
        for _ in 0..3 {
            self.context.pass().unwrap();
            self.context.settle();
        }
    }

    /// A feature of the chief's own, its copy made: its number and its folder.
    fn feature(&self) -> (i64, PathBuf) {
        let (dispatcher, project) = (
            std::rc::Rc::clone(&self.context.dispatcher),
            self.project.id,
        );
        let feature = cf_ledger::NewFeature {
            owner: "chief".to_owned(),
            requester: "chief".to_owned(),
            brief: "Resume".to_owned(),
            ..cf_ledger::NewFeature::default()
        };
        let number = self
            .context
            .run(async move { dispatcher.open_feature(project, feature).await })
            .unwrap()
            .number;
        let folder = PathBuf::from(self.copy_of_feature(number).folder.unwrap());
        (number, folder)
    }

    fn copy_of_feature(&self, number: i64) -> CopyRow {
        let ledger = self.context.ledger.borrow();
        let task = ledger.task(self.project.id, number).unwrap().unwrap().task;
        let copy = task.feature.expect("a feature").copy.expect("its copy");
        ledger
            .copies(self.project.id)
            .unwrap()
            .into_iter()
            .find(|row| row.task_number == copy.task)
            .unwrap()
    }

    /// A worker's task under `feature`, its window open in its copy: its number, its window's
    /// handle and its copy's folder.
    fn at_work(&self, feature: i64) -> (i64, String, PathBuf) {
        let number = self
            .context
            .create_task(
                self.project.id,
                NewTask {
                    from: "chief".to_owned(),
                    pool: Some("worker".to_owned()),
                    tier: Some("standard".to_owned()),
                    feature: Some(feature),
                    body: "Build it".to_owned(),
                    ..NewTask::default()
                },
            )
            .task
            .number;
        self.pass();
        let handle = self.session(number);
        let pane = format!("p{}-{handle}", self.project.id);
        let folder = self
            .context
            .host
            .opened()
            .into_iter()
            .rfind(|open| open.pane.id == pane)
            .map(|open| PathBuf::from(open.cwd))
            .expect("its window");
        (number, handle, folder)
    }

    fn session(&self, number: i64) -> String {
        self.context
            .task(self.project.id, number)
            .task
            .assignee
            .expect("a window")
    }

    /// The window of `handle` ends its turn with its result.
    fn done(&self, handle: &str) {
        self.context.adapter.answer(handle, "Done");
        self.pass();
    }

    fn accept(&self, number: i64) -> Result<cf_ledger::TaskView, (String, String)> {
        self.context
            .accept_task(self.project.id, number, "chief", None)
            .map_err(|failed| {
                let refusal = failed.refusal();
                (refusal.code.to_string(), refusal.to_string())
            })
    }

    fn state(&self, number: i64) -> String {
        self.context.task(self.project.id, number).task.state
    }

    fn busy(&self) -> i64 {
        self.context
            .ledger
            .borrow()
            .sqlite()
            .query_row(
                "SELECT count(*) FROM copy WHERE busy IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }
}

fn head(folder: &Path) -> String {
    git(folder, &["rev-parse", "HEAD"])
}

/// A refusal of `kind` that changed nothing of the feature's or the project's, and left the
/// task done and its copy unmarked.
#[track_caller]
fn refused_with(
    world: &World,
    number: i64,
    said: Result<cf_ledger::TaskView, (String, String)>,
    kind: &str,
) -> String {
    let (code, words) = said.expect_err("refused");
    assert_eq!(code, kind, "{words}");
    assert_eq!(world.state(number), "done");
    assert_eq!(world.busy(), 0, "the mark is cleared");
    words
}

#[test]
fn an_accept_brings_the_copys_work_into_the_features_branch_and_not_the_projects() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let project_before = bytes(&world.repo);
    let (number, handle, copy) = world.at_work(feature);
    assert_eq!(
        git(&copy, &["rev-parse", "--abbrev-ref", "HEAD"]),
        format!("cf/T-{number}")
    );
    write(&copy, "src/new.rs", "fn new() {}\n");
    write(&copy, "README.md", "a project, changed\n");
    world.done(&handle);
    let accepted = world.accept(number).expect("accepted");
    assert_eq!(accepted.state, "accepted");
    // The leftover commit, on the task's branch, and the feature fast-forwarded to it.
    let x = head(&copy);
    assert_eq!(
        git(&copy, &["log", "-1", "--format=%s"]),
        format!("T-{number}: {}", accepted.title)
    );
    assert_eq!(head(&ffolder), x);
    assert_eq!(
        git(
            &ffolder,
            &["rev-parse", &format!("refs/heads/cf/T-{feature}")]
        ),
        x
    );
    assert_eq!(
        std::fs::read_to_string(ffolder.join("src/new.rs")).unwrap(),
        "fn new() {}\n"
    );
    let brought = world
        .context
        .task(world.project.id, number)
        .task
        .brought
        .expect("brought");
    assert_eq!(
        (brought.head.as_str(), brought.into.clone()),
        (x.as_str(), format!("cf/T-{feature}"))
    );
    // The project's branch, its index and every byte of its folder are as before.
    assert_eq!(bytes(&world.repo), project_before);
    world.context.close();
}

#[test]
fn with_the_features_branch_moved_meanwhile_both_parents_are_in_it() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    write(&ffolder, "owner.txt", "the owner's\n");
    let moved = commit(&ffolder, "the owner's own");
    write(&copy, "worker.txt", "the worker's\n");
    world.done(&handle);
    world.accept(number).expect("accepted");
    let landed = head(&ffolder);
    let parents: Vec<String> = git(&ffolder, &["rev-list", "--parents", "-n", "1", &landed])
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect();
    assert_eq!(parents.len(), 2, "a merge in the copy: {parents:?}");
    assert_eq!(parents[1], moved, "the feature's head is its second parent");
    assert!(ffolder.join("owner.txt").exists() && ffolder.join("worker.txt").exists());
    world.context.close();
}

#[test]
fn a_copy_with_nothing_new_is_accepted_with_the_features_head() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let before = head(&ffolder);
    let (number, handle, _) = world.at_work(feature);
    world.done(&handle);
    world.accept(number).expect("accepted");
    assert_eq!(head(&ffolder), before);
    let brought = world
        .context
        .task(world.project.id, number)
        .task
        .brought
        .expect("brought");
    assert_eq!(brought.head, before);
    world.context.close();
}

#[test]
fn a_copy_already_in_a_feature_that_has_since_advanced_is_accepted() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    let included = head(&copy);
    write(&ffolder, "owner-after.txt", "the owner continued\n");
    let after = commit(&ffolder, "owner continued");
    world.done(&handle);
    world
        .accept(number)
        .expect("already included work is accepted");
    assert_eq!(head(&ffolder), after);
    assert_eq!(
        world
            .context
            .task(world.project.id, number)
            .task
            .brought
            .expect("brought")
            .head,
        included
    );
    world.context.close();
}

#[test]
fn a_conflict_refuses_with_its_files_and_changes_nothing() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    write(&ffolder, "README.md", "the owner's line\n");
    commit(&ffolder, "the owner's");
    write(&copy, "README.md", "the worker's line\n");
    world.done(&handle);
    let feature_before = bytes(&ffolder);
    let project_before = bytes(&world.repo);
    let words = refused_with(&world, number, world.accept(number), "merge-conflict");
    assert!(words.contains("README.md"), "{words}");
    assert!(!words.contains("CONFLICT"), "no words of git's: {words}");
    assert_eq!(bytes(&ffolder), feature_before);
    assert_eq!(bytes(&world.repo), project_before);
    // The copy is in no merge; its leftover commit stays on its branch.
    assert_ne!(
        git_in(&copy, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).code,
        0
    );
    world.context.close();
}

#[test]
fn the_owners_own_edit_in_the_way_in_the_features_folder_makes_git_refuse_and_stays() {
    let world = world();
    let (feature, ffolder) = world.feature();
    // Autostash on: git must still refuse, keep the edit and stash nothing.
    git(&ffolder, &["config", "merge.autoStash", "true"]);
    let (number, handle, copy) = world.at_work(feature);
    write(&copy, "README.md", "the worker's line\n");
    world.done(&handle);
    write(&ffolder, "README.md", "the owner's edit, not committed\n");
    let feature_before = bytes(&ffolder);
    let words = refused_with(&world, number, world.accept(number), "git-refused");
    assert!(words.contains("README.md"), "the file in the way: {words}");
    assert_eq!(
        bytes(&ffolder),
        feature_before,
        "every byte as before, no stash"
    );
    world.context.close();
}

#[test]
fn an_untracked_and_an_ignored_file_in_the_way_make_git_refuse() {
    for (path, why) in [("brand-new.txt", "untracked"), ("build.log", "ignored")] {
        let world = world();
        let (feature, ffolder) = world.feature();
        let (number, handle, copy) = world.at_work(feature);
        // The worker adds the file in its copy (an ignored one forced in), the owner has one
        // of the same name, never committed.
        write(&copy, path, "the worker's\n");
        if why == "ignored" {
            git(&copy, &["add", "-f", path]);
        }
        world.done(&handle);
        write(&ffolder, path, "the owner's\n");
        let feature_before = bytes(&ffolder);
        refused_with(&world, number, world.accept(number), "git-refused");
        assert_eq!(bytes(&ffolder), feature_before, "{why}");
        world.context.close();
    }
}

#[test]
fn the_features_folder_in_the_middle_of_a_merge_refuses_before_git_writes() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    let copy_head = head(&copy);
    write(&copy, "worker.txt", "x\n");
    world.done(&handle);
    // The owner is mending a merge there.
    git(&ffolder, &["checkout", "-q", "-b", "side"]);
    write(&ffolder, "README.md", "side\n");
    commit(&ffolder, "side");
    git(&ffolder, &["checkout", "-q", &format!("cf/T-{feature}")]);
    write(&ffolder, "README.md", "main side\n");
    commit(&ffolder, "main side");
    assert_ne!(git_in(&ffolder, &["merge", "side"]).code, 0);
    refused_with(&world, number, world.accept(number), "target-mid-operation");
    // Nothing was written: not even the leftover commit in the copy.
    assert_eq!(head(&copy), copy_head);
    assert!(copy.join("worker.txt").exists());
    world.context.close();
}

#[test]
fn the_features_folder_on_another_branch_or_detached_is_refused_before_git() {
    for how in ["another branch", "detached"] {
        let world = world();
        let (feature, ffolder) = world.feature();
        let (number, handle, copy) = world.at_work(feature);
        write(&copy, "worker.txt", "x\n");
        world.done(&handle);
        if how == "detached" {
            git(&ffolder, &["checkout", "-q", "--detach"]);
        } else {
            git(&ffolder, &["checkout", "-q", "-b", "elsewhere"]);
        }
        let before = bytes(&ffolder);
        let kind = if how == "detached" {
            "no-branch"
        } else {
            "target-moved"
        };
        refused_with(&world, number, world.accept(number), kind);
        assert_eq!(bytes(&ffolder), before, "{how}");
        world.context.close();
    }
}

#[test]
fn a_copy_switched_to_another_branch_is_refused_and_brings_nothing() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    world.done(&handle);
    git(&copy, &["checkout", "-q", "-b", "elsewhere"]);
    write(&copy, "elsewhere.txt", "x\n");
    commit(&copy, "elsewhere");
    let before = bytes(&ffolder);
    refused_with(&world, number, world.accept(number), "copy-moved");
    assert_eq!(bytes(&ffolder), before);
    world.context.close();
}

#[test]
fn a_carried_file_in_the_branch_is_refused_and_reaches_no_branch() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    // What ConsensFlow carried into the copy, as its row says.
    let copy_id = world
        .context
        .ledger
        .borrow()
        .participant_copy(world.context.id(world.project.id, &handle))
        .unwrap()
        .unwrap();
    world
        .context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE copy SET carried_ever = '[\"secret.env\"]' WHERE id = ?",
            [copy_id],
        )
        .unwrap();
    // Added and removed again on the branch: still in its history.
    write(&copy, "secret.env", "TOKEN=1\n");
    git(&copy, &["add", "-f", "secret.env"]);
    git(&copy, &["commit", "-qm", "with the secret"]);
    git(&copy, &["rm", "-q", "--cached", "secret.env"]);
    git(&copy, &["commit", "-qm", "without it"]);
    world.done(&handle);
    let before = bytes(&ffolder);
    let words = refused_with(&world, number, world.accept(number), "carried-in-branch");
    assert!(words.contains("secret.env"), "{words}");
    assert_eq!(bytes(&ffolder), before);
    world.context.close();
}

/// A leftover's name and how it is made in a copy.
type Leftover = (&'static str, fn(&Path));

#[test]
fn leftovers_a_commit_would_lose_or_misplace_refuse_and_leave_the_copy_as_it_was() {
    let cases: [Leftover; 3] = [
        ("staged, then changed again", |copy| {
            write(copy, "README.md", "staged\n");
            git(copy, &["add", "README.md"]);
            write(copy, "README.md", "changed again\n");
        }),
        ("a repository of its own", |copy| {
            let inner = copy.join("inner");
            std::fs::create_dir(&inner).unwrap();
            git(&inner, &["init", "-q"]);
            write(&inner, "a.txt", "x\n");
        }),
        ("assume-unchanged", |copy| {
            git(copy, &["update-index", "--assume-unchanged", "README.md"]);
        }),
    ];
    for (name, make) in cases {
        let world = world();
        let (feature, _) = world.feature();
        let (number, handle, copy) = world.at_work(feature);
        world.done(&handle);
        make(&copy);
        let before = bytes(&copy);
        refused_with(&world, number, world.accept(number), "leftovers-need-you");
        assert_eq!(
            bytes(&copy),
            before,
            "{name}: the copy's index and files as they were"
        );
        world.context.close();
    }
}

#[test]
fn a_staged_deletion_and_a_staged_whole_file_are_committed_as_they_are() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    git(&copy, &["rm", "-q", "README.md"]);
    write(&copy, "staged.txt", "whole\n");
    git(&copy, &["add", "staged.txt"]);
    world.done(&handle);
    world.accept(number).expect("accepted");
    assert!(!ffolder.join("README.md").exists());
    assert_eq!(
        std::fs::read_to_string(ffolder.join("staged.txt")).unwrap(),
        "whole\n"
    );
    world.context.close();
}

#[test]
fn a_foreign_lock_is_told_as_git_left_it_and_the_task_stays_done() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    write(&copy, "worker.txt", "x\n");
    world.done(&handle);
    let lock = PathBuf::from(git(
        &ffolder,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "index.lock",
        ],
    ));
    std::fs::write(&lock, "").unwrap();
    let words = refused_with(&world, number, world.accept(number), "git-refused");
    assert!(words.contains("lock file"), "{words}");
    assert!(lock.exists(), "nothing undone");
    std::fs::remove_file(&lock).unwrap();
    // Accepted again once the folder is mended.
    world.accept(number).expect("accepted");
    world.context.close();
}

/// Installs `hook` as the repository's `name` hook, which every worktree of it runs.
fn hook(folder: &Path, name: &str, body: &str) {
    let hooks = PathBuf::from(git(
        folder,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    ))
    .join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join(name);
    std::fs::write(
        &hook,
        format!("#!/bin/sh\nunset GIT_INDEX_FILE GIT_DIR GIT_WORK_TREE\n{body}\n"),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn a_commit_a_hook_adds_after_the_copys_merge_is_no_candidate_and_brings_nothing() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    write(&ffolder, "owner.txt", "the owner's\n");
    commit(&ffolder, "the owner's own");
    write(&copy, "worker.txt", "x\n");
    world.done(&handle);
    // After step e's merge in the copy, a hook commits on top of it.
    hook(
        &copy,
        "post-merge",
        "git -c user.name=t -c user.email=t@t commit -q --allow-empty -m extra",
    );
    let before = bytes(&ffolder);
    refused_with(&world, number, world.accept(number), "copy-moved");
    assert_eq!(bytes(&ffolder), before);
    world.context.close();
}

#[test]
fn the_features_branch_moved_while_its_work_is_brought_in_is_refused() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    write(&copy, "worker.txt", "x\n");
    world.done(&handle);
    // The leftover commit's hook moves the feature's branch, after the target was read.
    let feature_folder = ffolder.to_string_lossy().replace('\\', "/");
    hook(
        &copy,
        "post-commit",
        &format!(
            "[ -f \"{feature_folder}.moved\" ] && exit 0\ntouch \"{feature_folder}.moved\"\ncd \"{feature_folder}\" && git -c user.name=t -c user.email=t@t commit -q --allow-empty -m moved"
        ),
    );
    let moved_to = || head(&ffolder);
    refused_with(&world, number, world.accept(number), "target-moved");
    let after = moved_to();
    assert_eq!(git(&ffolder, &["log", "-1", "--format=%s"]), "moved");
    assert!(
        !git(&ffolder, &["ls-files"]).contains("worker.txt"),
        "nothing brought: {after}"
    );
    world.context.close();
}

#[test]
fn a_stop_midway_is_told_once_at_the_start_and_the_accept_given_again_writes_it_with_no_second_merge(
) {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    write(&copy, "worker.txt", "x\n");
    world.done(&handle);
    // The accept began and git's fast-forward ran, then the daemon stopped before the row.
    let plan = world
        .context
        .ledger
        .borrow_mut()
        .begin_accept(world.project.id, number, "chief", None)
        .unwrap();
    assert!(matches!(plan, cf_ledger::AcceptPlan::Bring(_)));
    git(&copy, &["add", "worker.txt"]);
    git(&copy, &["commit", "-qm", "the leftover"]);
    let x = head(&copy);
    git(&ffolder, &["merge", "-q", "--ff-only", &x]);
    let dispatcher = std::rc::Rc::clone(&world.context.dispatcher);
    world
        .context
        .run(async move { dispatcher.tell_stopped_accepts().await })
        .unwrap();
    let told = |handle: &str| {
        let id = world.context.id(world.project.id, handle);
        world
            .context
            .inbox(id)
            .into_iter()
            .filter(|message| message.body.starts_with("ConsensFlow stopped while"))
            .count()
    };
    assert_eq!((told("human"), told("chief")), (1, 1));
    assert_eq!(world.busy(), 0);
    // A second start tells nothing.
    let dispatcher = std::rc::Rc::clone(&world.context.dispatcher);
    world
        .context
        .run(async move { dispatcher.tell_stopped_accepts().await })
        .unwrap();
    assert_eq!((told("human"), told("chief")), (1, 1));
    // Given again: its head is in the feature's branch, no second merge.
    world.accept(number).expect("accepted");
    assert_eq!(head(&ffolder), x);
    world.context.close();
}

#[test]
fn an_accept_of_a_task_with_no_copy_runs_no_git_and_is_todays() {
    let world = world();
    let number = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                pool: Some("worker".to_owned()),
                tier: Some("standard".to_owned()),
                body: "Build it".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    let handle = world.session(number);
    world.done(&handle);
    let asked = world.context.copies.asked.borrow().len();
    world.accept(number).expect("accepted");
    assert_eq!(world.context.copies.asked.borrow().len(), asked, "no git");
    assert!(world
        .context
        .task(world.project.id, number)
        .task
        .brought
        .is_none());
    world.context.close();
}

#[test]
fn rv_feature_moved_and_local_clone_at_old_path_is_refused() {
    let w = world();
    let (f, target) = w.feature();
    let (n, who, task) = w.at_work(f);
    write(&task, "work.txt", "only for registered feature\n");
    let x = commit(&task, "worker");
    w.done(&who);
    let real = w._dir.path().join("moved-feature");
    let b = git(&target, &["branch", "--show-current"]);
    let h = head(&target);
    git(
        &w.repo,
        &[
            "worktree",
            "move",
            target.to_str().unwrap(),
            real.to_str().unwrap(),
        ],
    );
    git(
        &w.repo,
        &[
            "clone",
            "-q",
            "--branch",
            &b,
            w.repo.to_str().unwrap(),
            target.to_str().unwrap(),
        ],
    );
    let result = w.accept(n);
    eprintln!(
        "outcome={:?} real_H={} replacement_X={} brought={:?}",
        result.as_ref().map(|t| &t.state),
        head(&real) == h,
        head(&target) == x,
        w.context.task(w.project.id, n).task.brought
    );
    assert!(result.is_err() && head(&real) == h && head(&target) == h);
}

#[test]
fn rv_staged_deletion_with_recreated_path_is_preserved() {
    let w = world();
    let (f, target) = w.feature();
    let (n, who, task) = w.at_work(f);
    git(&task, &["rm", "--cached", "README.md"]);
    write(&task, "README.md", "replacement not staged\n");
    w.done(&who);
    let s = git(&task, &["status", "--porcelain=v2"]);
    let old_target = head(&target);
    let before = bytes(&task);
    let result = w.accept(n);
    eprintln!(
        "status before={s:?}, outcome={:?}, target_moved={}, target bytes={:?}",
        result.as_ref().map(|t| &t.state),
        head(&target) != old_target,
        std::fs::read_to_string(target.join("README.md"))
    );
    assert!(matches!(result,Err((ref code,_)) if code=="leftovers-need-you"));
    assert_eq!(bytes(&task), before);
    assert_eq!(head(&target), old_target);
    w.context.close();
}

#[test]
fn staged_rename_with_recreated_old_name_is_preserved() {
    let w = world();
    let (f, target) = w.feature();
    let (n, who, task) = w.at_work(f);
    git(&task, &["mv", "README.md", "renamed.md"]);
    write(&task, "README.md", "replacement not staged\n");
    w.done(&who);
    let before = bytes(&task);
    let target_before = head(&target);
    let result = w.accept(n);
    assert!(matches!(result, Err((ref code, _)) if code == "leftovers-need-you"));
    assert_eq!(bytes(&task), before);
    assert_eq!(head(&target), target_before);
    w.context.close();
}

#[test]
fn rv_single_oversized_carried_path_refuses_before_leftovers() {
    let w = world();
    let (f, target) = w.feature();
    let (n, who, task) = w.at_work(f);
    let id = w
        .context
        .ledger
        .borrow()
        .participant_copy(w.context.id(w.project.id, &who))
        .unwrap()
        .unwrap();
    let p = std::iter::repeat_n("directory0", 950)
        .collect::<Vec<_>>()
        .join("/");
    w.context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE copy SET carried_ever=? WHERE id=?",
            rusqlite::params![serde_json::to_string(&vec![p]).unwrap(), id],
        )
        .unwrap();
    write(&task, "ordinary.txt", "still a leftover\n");
    w.done(&who);
    let old = head(&task);
    let target_before = head(&target);
    let before = bytes(&task);
    let result = w.accept(n);
    eprintln!(
        "outcome={:?} source_moved={} target_moved={} source_subject={}",
        result.as_ref().map(|t| &t.state),
        head(&task) != old,
        head(&target) != target_before,
        git(&task, &["log", "-1", "--format=%s"])
    );
    assert!(
        matches!(result, Err((ref code, ref words)) if code == "carried-path-too-long" && words.contains("budget"))
    );
    assert_eq!(bytes(&task), before);
    assert_eq!(head(&target), target_before);
    w.context.close();
}

#[test]
fn rv_ordinary_leftover_filenames_fit_native_windows_git() {
    let w = world();
    let (f, _) = w.feature();
    let (n, who, task) = w.at_work(f);
    for i in 1..=200 {
        write(&task, &format!("{i:03}-{}", "x".repeat(170)), "test");
    }
    w.done(&who);
    w.accept(n).expect("Mac Git can start this command");
    let longest = w
        .context
        .copies
        .asked
        .borrow()
        .iter()
        .filter(|(dir, args)| dir == &task && args.iter().any(|a| a == "add"))
        .flat_map(|(_, a)| {
            Some(
                a.iter()
                    .map(|s| s.encode_utf16().count() + 1)
                    .sum::<usize>(),
            )
        })
        .max()
        .unwrap();
    eprintln!("longest git add args alone (UTF-16 units including separators)={longest}");
    assert!(longest < 32767);
}

#[test]
fn a_clone_at_a_still_registered_worktree_path_is_refused() {
    let w = world();
    let (f, target) = w.feature();
    let (n, who, task) = w.at_work(f);
    write(&task, "work.txt", "worker\n");
    commit(&task, "worker");
    write(&task, "leftover.txt", "untouched\n");
    w.done(&who);
    let old_target = head(&target);
    let b = git(&target, &["branch", "--show-current"]);
    let real = w._dir.path().join("moved-feature");
    std::fs::rename(&target, &real).unwrap();
    git(
        &w.repo,
        &[
            "clone",
            "-q",
            "--branch",
            &b,
            w.repo.to_str().unwrap(),
            target.to_str().unwrap(),
        ],
    );
    let before = bytes(&task);
    assert!(w.accept(n).is_err());
    assert_eq!(bytes(&task), before);
    assert_eq!(head(&target), old_target);
    assert!(w.context.task(w.project.id, n).task.brought.is_none());
    w.context.close();
}
#[test]
fn t2559_identity_after_leftover_commit() {
    let w = world();
    let (f, target) = w.feature();
    let (n, who, task) = w.at_work(f);
    let b = git(&target, &["branch", "--show-current"]);
    let h = head(&target);
    write(&task, "leftover.txt", "for this feature\n");
    w.done(&who);
    let moved = w._dir.path().join("moved-feature");
    // Sequence the previous review's move and local clone at the existing
    // post-commit seam. All folders are owned by this test fixture.
    hook(
        &task,
        "post-commit",
        &format!(
            "git -C '{}' worktree move '{}' '{}' && git clone -q --branch '{}' '{}' '{}'",
            w.repo.display(),
            target.display(),
            moved.display(),
            b,
            w.repo.display(),
            target.display()
        ),
    );
    let result = w.accept(n);
    let receipt = w.context.task(w.project.id, n).task.brought.is_some();
    assert!(result.is_err() && head(&moved) == h && head(&target) == h && !receipt);
}

#[test]
fn t2559_shared_proof_first_accept() {
    let w = world_with_reftable(true);
    assert_eq!(
        git(&w.repo, &["rev-parse", "--show-ref-format"]),
        "reftable"
    );
    git(&w.repo, &["config", "core.logAllRefUpdates", "false"]);
    let (f, target) = w.feature();
    let (n, who, task) = w.at_work(f);
    let target_ref = git(&target, &["symbolic-ref", "HEAD"]);
    let before = git_in(&target, &["reflog", "exists", &target_ref]).code;
    assert_eq!(before, 1);
    write(&task, "work", "feature work\n");
    let x = commit(&task, "work");
    w.done(&who);
    let first = w.accept(n);
    let receipt = w.context.task(w.project.id, n).task.brought.is_some();
    let at_x = head(&target) == x;
    assert!(first.is_ok() && at_x && receipt);
}

#[test]
fn t2560_already_included_refuses_replaced_feature_after_leftovers() {
    let w = world();
    let (f, target) = w.feature();
    let (n, who, task) = w.at_work(f);
    let b = git(&target, &["branch", "--show-current"]);
    let h = head(&target);
    write(&task, "leftover.txt", "temporary\n");
    w.done(&who);
    let moved = w._dir.path().join("moved-feature");
    hook(&task, "post-commit", &format!(
        "git reset --hard HEAD^ && git -C '{}' worktree move '{}' '{}' && git clone -q --branch '{}' '{}' '{}'",
        w.repo.display(), target.display(), moved.display(), b, w.repo.display(), target.display()
    ));
    let result = w.accept(n);
    assert!(result.is_err());
    assert_eq!(head(&moved), h);
    assert_eq!(head(&target), h);
    assert!(w.context.task(w.project.id, n).task.brought.is_none());
}

#[test]
fn t2560_accept_refuses_before_merge_if_reftable_base_write_fails() {
    let w = world_with_reftable(true);
    git(&w.repo, &["config", "core.logAllRefUpdates", "false"]);
    let (f, target) = w.feature();
    let (n, who, task) = w.at_work(f);
    let h = head(&target);
    write(&task, "work", "feature work\n");
    commit(&task, "work");
    w.done(&who);
    *w.context.copies.broken.borrow_mut() = Some("write".into());
    let start = w.context.copies.asked.borrow().len();
    assert!(w.accept(n).is_err());
    assert_eq!(head(&target), h);
    assert!(w.context.task(w.project.id, n).task.brought.is_none());
    assert!(!w.context.copies.asked.borrow()[start..]
        .iter()
        .any(|(_, args)| args.iter().any(|arg| arg == "--ff-only")));
}
