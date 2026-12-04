//! A copy is trusted as its project is (leads step 17b: D1a's C06, copy-per-task's question 5):
//! a window in a copy this ledger made of the project's repository has its harness's trust,
//! grants and servers questions answered as in the project's folder, and nothing wider. Real
//! git, on repositories made in temporary folders; the engine's fake harness asks, saying what
//! Claude Code's adapter says in a copy: its yes trusts the checkout the worktree belongs to,
//! which is outside the copy's folder.

use std::path::{Path, PathBuf};

use cf_ledger::testing::switch_copies;
use cf_ledger::{NewFeature, NewTask};
use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::testing::{repository, Context, Made, TRUST_GRANTS, TRUST_QUESTION, TRUST_SERVERS};

/// A project in a repository of its own, its copies kept beside it, chosen as `chosen` names
/// its folder; its one member a worker; its chief's window up.
struct World {
    context: Context,
    project: i64,
    /// The project's folder as the system names it.
    repo: PathBuf,
    /// Another repository beside it.
    other: PathBuf,
    _dir: TempDir,
}

fn world_chosen_as(chosen: impl FnOnce(&Path) -> String) -> World {
    let context = Context::made(Made {
        harnesses: vec!["claude-code"],
        ..Made::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let repo = repository(dir.path(), "app");
    let other = repository(dir.path(), "other");
    let root = cf_base::file::real_path(dir.path()).join("copies");
    context.copies.keep_in(&root);
    let worker =
        json!({ "agent": "zeus", "harness": "claude-code", "role": "worker", "tier": "standard" });
    let project = cf_ledger::testing::without_the_slot_rule(|| {
        context.open_project(json!({
            "directory": chosen(&repo),
            "name": "app",
            "chief": { "harness": "claude-code", "model": "apollo" },
            "staff": [worker],
        }))
    })
    .unwrap()
    .unwrap()
    .id;
    context.settle();
    World {
        context,
        project,
        repo,
        other,
        _dir: dir,
    }
}

fn world() -> World {
    world_chosen_as(|repo| repo.to_string_lossy().into_owned())
}

/// The fake's windows ask from now on, `screen` on every screen: a yes trusts `root`, which
/// the adapter says is the project's (`inside`) or not, and `above` names servers of its own.
fn asks(world: &World, root: &Path, inside: bool, above: Option<&str>, screen: &str) {
    world
        .context
        .adapter
        .asks_to_trust_below(&root.to_string_lossy(), inside, above);
    world.context.host.set_snapshot(json!({ "tail": [screen] }));
}

impl World {
    /// The switch of copies on, for work under no feature.
    fn copies_on(&self) -> &Self {
        switch_copies(&self.context.ledger.borrow(), self.project, true);
        self
    }

    /// A worker's task, under `feature` where one is named, its window opened.
    fn worker_task(&self, feature: Option<i64>) -> Rc<Record> {
        let number = self
            .context
            .create_task(
                self.project,
                NewTask {
                    from: "chief".to_owned(),
                    pool: Some("worker".to_owned()),
                    tier: Some("standard".to_owned()),
                    feature,
                    body: "Do the work".to_owned(),
                    ..NewTask::default()
                },
            )
            .task
            .number;
        for _ in 0..3 {
            self.context.pass().unwrap();
            self.context.settle();
        }
        let session = self
            .context
            .task(self.project, number)
            .task
            .assignee
            .unwrap_or_else(|| panic!("T-{number} has no window"));
        self.context
            .dispatcher
            .record_of(self.context.id(self.project, &session))
    }

    /// The folder the last window opened in.
    fn opened_in(&self) -> PathBuf {
        PathBuf::from(&self.context.host.opened().last().expect("a window").cwd)
    }

    /// Looks enough for a question that is not answered to be told of: a test's sleeps end one
    /// at a time, the earliest first.
    fn looks_on(&self) {
        // Every window's watch sleeps between its looks: enough for three of them.
        for _ in 0..(3 * TELL_LOOKS + 2) {
            self.context.advance(LOOK.as_millis() as i64);
            self.context.timers.fire_next();
            self.context.settle();
        }
    }

    /// What the human was told, as one text.
    fn told_human(&self) -> String {
        self.context
            .inbox(self.context.id(self.project, "human"))
            .into_iter()
            .map(|message| message.body)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A feature of the chief's own, its copy made.
    fn feature(&self) -> i64 {
        let (dispatcher, project) = (Rc::clone(&self.context.dispatcher), self.project);
        let feature = NewFeature {
            owner: "chief".to_owned(),
            requester: "chief".to_owned(),
            brief: "A feature".to_owned(),
            ..NewFeature::default()
        };
        self.context
            .run(async move { dispatcher.open_feature(project, feature).await })
            .unwrap()
            .number
    }
}

fn keys(record: &Record) -> usize {
    record.window.borrow().trust_keys
}

#[test]
fn a_question_in_a_copy_of_the_project_is_answered_as_in_the_projects_folder() {
    let world = world();
    world.copies_on();
    asks(&world, &world.repo, false, None, TRUST_QUESTION);
    let record = world.worker_task(None);
    let copy = world.opened_in();
    assert_ne!(copy, world.repo, "the window works in a copy");
    assert_eq!(record.window.borrow().trust, Trusting::Asked);
    assert!(
        keys(&record) > 0,
        "the question in the copy was not answered"
    );
    let told = world.told_human();
    assert!(
        told.contains("ConsensFlow answered yes"),
        "the yes is told: {told}"
    );
    assert!(
        told.contains(&*copy.to_string_lossy()) && told.contains(&*world.repo.to_string_lossy()),
        "the note names the copy's folder and the project's: {told}"
    );
}

#[test]
fn a_question_under_a_feature_is_answered_in_the_tasks_copy() {
    let world = world();
    let feature = world.feature();
    asks(&world, &world.repo, false, None, TRUST_QUESTION);
    let record = world.worker_task(Some(feature));
    assert_ne!(world.opened_in(), world.repo, "the window works in a copy");
    assert!(
        keys(&record) > 0,
        "the question in the copy was not answered"
    );
}

#[test]
fn a_question_in_a_copy_whose_yes_trusts_another_repository_is_held_though_the_adapter_said_inside()
{
    let world = world();
    world.copies_on();
    asks(&world, &world.other, true, None, TRUST_QUESTION);
    let record = world.worker_task(None);
    let copy = world.opened_in();
    world.looks_on();
    assert_eq!(
        keys(&record),
        0,
        "a yes wider than the project's was pressed"
    );
    assert_eq!(record.window.borrow().trust, Trusting::Asked);
    let told = world.told_human();
    assert!(
        told.contains(&format!(
            "asks whether to trust {}, which is outside the project's folder",
            world.other.display()
        )),
        "the human is told: {told}"
    );
    assert!(
        told.contains(&*copy.to_string_lossy()),
        "the note names the copy's folder: {told}"
    );
}

#[test]
fn a_question_in_a_copy_whose_yes_trusts_a_folder_above_the_project_is_held() {
    let world = world();
    world.copies_on();
    let above = world.repo.parent().unwrap().to_path_buf();
    asks(&world, &above, true, None, TRUST_QUESTION);
    let record = world.worker_task(None);
    world.looks_on();
    assert_eq!(
        keys(&record),
        0,
        "a yes wider than the project's was pressed"
    );
}

#[cfg(unix)]
#[test]
fn a_project_chosen_through_a_link_is_trusted_in_its_copy() {
    let link_home = tempfile::tempdir().unwrap();
    let world = world_chosen_as(|repo| {
        let link = link_home.path().join("linked-app");
        std::os::unix::fs::symlink(repo, &link).unwrap();
        link.to_string_lossy().into_owned()
    });
    world.copies_on();
    asks(&world, &world.repo, false, None, TRUST_QUESTION);
    let record = world.worker_task(None);
    assert!(
        keys(&record) > 0,
        "the question in the copy was not answered"
    );
}

#[cfg(windows)]
#[test]
fn a_project_named_in_windows_other_forms_is_trusted_in_its_copy() {
    // Another case and the other slash name the same folder on Windows.
    let world = world_chosen_as(|repo| repo.to_string_lossy().to_uppercase().replace('\\', "/"));
    world.copies_on();
    asks(&world, &world.repo, false, None, TRUST_QUESTION);
    let record = world.worker_task(None);
    assert!(
        keys(&record) > 0,
        "the question in the copy was not answered"
    );
}

/// The fake's windows ask from now on, `screen` on every screen, as agy's do: a yes trusts the
/// folder each window was started in, its copy's in a copy; the adapter says it is inside.
fn asks_of_its_own_folder(world: &World, screen: &str) {
    world.context.adapter.asks_to_trust_its_own_folder(true);
    world.context.host.set_snapshot(json!({ "tail": [screen] }));
}

#[test]
fn a_question_whose_yes_trusts_exactly_the_copys_own_folder_is_answered() {
    // agy's dialog asks of the folder it was started in: a yes to the copy this ledger made
    // for the window trusts no more than the project.
    let world = world();
    world.copies_on();
    asks_of_its_own_folder(&world, TRUST_QUESTION);
    let record = world.worker_task(None);
    assert_ne!(world.opened_in(), world.repo, "the window works in a copy");
    assert!(
        keys(&record) > 0,
        "the question for the copy's own folder was not answered"
    );
}

#[cfg(unix)]
#[test]
fn the_copys_own_folder_named_through_a_link_is_answered() {
    // The dialog names the copy through a link of its own beside it: the same folder.
    let world = world();
    world.copies_on();
    asks_of_its_own_folder(&world, TRUST_QUESTION);
    world
        .context
        .adapter
        .trusts_own_folder_as
        .set(Some(|folder: &str| {
            let link = format!("{folder}-by-a-link");
            std::os::unix::fs::symlink(folder, &link).unwrap();
            link
        }));
    let record = world.worker_task(None);
    assert!(
        keys(&record) > 0,
        "the copy's own folder through a link was not answered"
    );
}

#[cfg(windows)]
#[test]
fn the_copys_own_folder_in_windows_other_forms_is_answered() {
    // Another case and the other slash name the same folder on Windows.
    let world = world();
    world.copies_on();
    asks_of_its_own_folder(&world, TRUST_QUESTION);
    world
        .context
        .adapter
        .trusts_own_folder_as
        .set(Some(|folder: &str| {
            folder.to_uppercase().replace('\\', "/")
        }));
    let record = world.worker_task(None);
    assert!(
        keys(&record) > 0,
        "the copy's own folder in another form was not answered"
    );
}

#[test]
fn a_yes_to_the_copies_folder_a_folder_beside_or_above_the_copy_or_another_copy_is_held() {
    let world = world();
    world.copies_on();
    asks_of_its_own_folder(&world, TRUST_QUESTION);
    let first = world.worker_task(None);
    assert!(keys(&first) > 0, "the copy's own folder was not answered");
    let copy = world.opened_in();
    let copies = copy.parent().unwrap().to_path_buf();
    let beside = copies.join("beside");
    std::fs::create_dir_all(&beside).unwrap();
    for root in [
        copies.clone(),
        copies.parent().unwrap().to_path_buf(),
        beside,
        // Another copy's folder: the first window's, asked of by a second.
        copy.clone(),
    ] {
        asks(&world, &root, true, None, TRUST_QUESTION);
        let record = world.worker_task(None);
        assert_ne!(
            world.opened_in(),
            root,
            "the window works in a copy of its own"
        );
        world.looks_on();
        assert_eq!(
            keys(&record),
            0,
            "a yes to {} was pressed for a window in {}",
            root.display(),
            world.opened_in().display()
        );
    }
}

#[test]
fn a_yes_to_a_folder_inside_the_windows_own_copy_is_held() {
    // Not the copy's own folder: a folder below it, which a yes would trust alone.
    let world = world();
    world.copies_on();
    asks_of_its_own_folder(&world, TRUST_QUESTION);
    world
        .context
        .adapter
        .trusts_own_folder_as
        .set(Some(|folder: &str| {
            let deeper = Path::new(folder).join("deeper");
            std::fs::create_dir_all(&deeper).unwrap();
            deeper.to_string_lossy().into_owned()
        }));
    let record = world.worker_task(None);
    assert_ne!(world.opened_in(), world.repo, "the window works in a copy");
    world.looks_on();
    assert_eq!(
        keys(&record),
        0,
        "a yes to a folder inside the window's copy was pressed"
    );
}

#[test]
fn the_grants_in_a_copy_are_answered_as_in_the_projects_folder_and_held_for_another_root() {
    let world = world();
    world.copies_on();
    asks(&world, &world.repo, false, None, TRUST_GRANTS);
    let record = world.worker_task(None);
    let copy = world.opened_in();
    assert!(
        keys(&record) > 0,
        "the grants in the copy were not answered"
    );
    let told = world.told_human();
    assert!(
        told.contains(&format!(
            "let the settings of its folder {} apply",
            copy.display()
        )),
        "the note names the copy's settings: {told}"
    );
    asks(&world, &world.other, true, None, TRUST_GRANTS);
    let record = world.worker_task(None);
    world.looks_on();
    assert_eq!(
        keys(&record),
        0,
        "grants wider than the project's were pressed"
    );
}

#[test]
fn the_servers_in_a_copy_are_answered_and_held_where_a_folder_above_the_copy_names_its_own() {
    let world = world();
    world.copies_on();
    asks(&world, &world.repo, false, None, TRUST_SERVERS);
    let record = world.worker_task(None);
    assert!(
        keys(&record) > 0,
        "the servers in the copy were not answered"
    );
    assert_eq!(record.window.borrow().trust, Trusting::AskedServers);
    // The adapter reads the servers above from the copy's own folder upward.
    let above = world.repo.parent().unwrap().to_string_lossy().into_owned();
    asks(&world, &world.repo, false, Some(&above), TRUST_SERVERS);
    let record = world.worker_task(None);
    world.looks_on();
    assert_eq!(keys(&record), 0, "servers above the copy were used");
    assert!(
        world.told_human().contains(&format!("{above}, above the")),
        "{}",
        world.told_human()
    );
}

#[test]
fn with_no_copy_the_adapters_word_stands() {
    // In the project's folder a yes that would trust the repository's root is the human's
    // where the adapter says it is not the project's, as before any copy.
    let world = world();
    asks(&world, &world.repo, false, None, TRUST_QUESTION);
    let record = world.worker_task(None);
    assert_eq!(world.opened_in(), world.repo, "no copy");
    world.looks_on();
    assert_eq!(keys(&record), 0, "the adapter's no was overruled");
    let world = world_chosen_as(|repo| repo.to_string_lossy().into_owned());
    asks(&world, &world.other, true, None, TRUST_QUESTION);
    let record = world.worker_task(None);
    assert!(keys(&record) > 0, "the adapter's yes was overruled");
}

#[test]
fn computer_use_is_read_of_the_projects_folder_for_a_window_in_a_copy() {
    // Claude Code keeps computer use under the checkout a worktree belongs to: the project's
    // folder, which is what the note reads, wherever the window works.
    let world = world();
    world.copies_on();
    world
        .context
        .computer_use
        .on_in
        .borrow_mut()
        .insert(world.repo.to_string_lossy().into_owned());
    world
        .context
        .computer_use
        .permissions
        .set(Some(crate::seams::ScreenPermissions {
            accessibility: true,
            screen_recording: false,
        }));
    world.worker_task(None);
    assert_ne!(world.opened_in(), world.repo, "the window works in a copy");
    let told = world.told_human();
    assert!(
        told.contains("Claude Code's computer use is on for this project"),
        "{told}"
    );
}
