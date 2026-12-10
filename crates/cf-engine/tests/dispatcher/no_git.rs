//! No git, no disk (no-git §7.2): a project whose folder is no repository, with a chief, a lead
//! and a worker, goes through its whole life with every window in the project's own folder.
//! Nothing ConsensFlow opens is git, no launch is given a folder beside the project's, no
//! `copies` folder is made anywhere, and an accept, a cancel and a follow-up move the board
//! alone. Ports the no-copy cases of the deleted `copies_*` suites. Held to no trace.

use std::path::{Path, PathBuf};

use cf_engine::folder::project_folder;
use cf_engine::testing::{Context, Made};
use cf_ledger::{NewLead, NewTask, ProjectView};
use serde_json::json;
use tempfile::TempDir;

/// A project in a folder of its own with no `.git`, its chief up, one worker `zeus`, and a
/// lead with no hands of its own.
struct World {
    context: Context,
    project: ProjectView,
    /// The project's folder, as the system names it.
    folder: PathBuf,
    lead: String,
    dir: TempDir,
}

fn world() -> World {
    let context = Context::made(Made::default());
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("app");
    std::fs::create_dir(&folder).unwrap();
    assert!(!folder.join(".git").exists());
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
    let lead = context
        .add_lead(
            project.id,
            NewLead {
                harness: "claude-code".to_owned(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the pages".to_owned(),
                own_hands: false,
            },
        )
        .unwrap()
        .handle;
    let folder = project_folder(&project);
    World {
        context,
        project,
        folder,
        lead,
        dir,
    }
}

impl World {
    /// A worker's task from `from`, as `cf task add --pool worker --tier standard` gives it.
    fn add(&self, from: &str) -> i64 {
        self.context
            .create_task(
                self.project.id,
                NewTask {
                    from: from.to_owned(),
                    pool: Some("worker".to_owned()),
                    tier: Some("standard".to_owned()),
                    body: "Build it".to_owned(),
                    ..NewTask::default()
                },
            )
            .task
            .number
    }

    /// Passes until nothing more happens.
    fn pass(&self) {
        for _ in 0..3 {
            self.context.pass().unwrap();
            self.context.settle();
        }
    }

    fn session(&self, number: i64) -> String {
        self.context
            .task(self.project.id, number)
            .task
            .assignee
            .unwrap_or_else(|| panic!("T-{number} has no window"))
    }

    fn state(&self, number: i64) -> String {
        self.context.task(self.project.id, number).task.state
    }

    /// The folders every window of `handle` opened in, oldest first.
    fn opened_in(&self, handle: &str) -> Vec<String> {
        let pane = format!("p{}-{handle}", self.project.id);
        self.context
            .host
            .opened()
            .into_iter()
            .filter(|open| open.pane.id == pane)
            .map(|open| open.cwd)
            .collect()
    }

    /// What the adapter was asked to prepare for `handle`, last.
    fn prepared(&self, handle: &str) -> serde_json::Value {
        self.context
            .adapter
            .prepared()
            .into_iter()
            .rfind(|launch| launch["participant"]["handle"] == handle)
            .unwrap_or_else(|| panic!("no launch of @{handle}"))
    }

    /// What `handle`'s window was given, each text as its harness's record keeps it.
    fn given(&self, handle: &str) -> Vec<String> {
        self.context
            .adapter
            .agent(handle)
            .items
            .iter()
            .filter(|item| item.role == cf_harness::records::Role::User)
            .map(|item| item.text.to_string())
            .collect()
    }

    fn rows(&self, sql: &str) -> i64 {
        self.context
            .ledger
            .borrow()
            .sqlite()
            .query_row(sql, [], |row| row.get(0))
            .unwrap()
    }

    /// What holds for every window and every launch so far: each opened in the project's
    /// folder, none is git, none was given a folder beside it, no copy row and no `copies`
    /// folder is anywhere.
    fn no_git_and_no_disk(&self) {
        let folder = self.folder.to_string_lossy();
        let opened = self.context.host.opened();
        assert!(!opened.is_empty());
        for open in &opened {
            assert_eq!(open.cwd, folder, "{open:?}");
            let program = Path::new(&open.argv[0])
                .file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            assert!(program != "git" && program != "git.exe", "{open:?}");
            assert!(!open.argv.iter().any(|arg| arg == "--add-dir"), "{open:?}");
        }
        for launch in self.context.adapter.prepared() {
            assert_eq!(launch["directory"], json!(&*folder), "{launch}");
            assert!(launch.get("also").is_none(), "{launch}");
        }
        assert_eq!(self.rows("SELECT count(*) FROM copy"), 0);
        assert_eq!(
            self.rows("SELECT count(*) FROM participant WHERE copy_id IS NOT NULL"),
            0
        );
        for root in [self.dir.path(), &self.folder] {
            assert!(!root.join("copies").exists(), "{root:?}");
        }
        assert!(!self.folder.join(".git").exists());
    }
}

#[test]
fn every_window_opens_in_the_projects_folder_and_no_git_runs() {
    let world = world();
    let number = world.add("chief");
    world.pass();
    let handle = world.session(number);
    assert_eq!(
        world.opened_in(&handle).pop().map(PathBuf::from),
        Some(world.folder.clone())
    );
    world.context.close_project(world.project.id).unwrap();
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    assert_eq!(
        world.opened_in(&handle).pop().map(PathBuf::from),
        Some(world.folder.clone())
    );
    assert!(
        world.opened_in("chief").len() >= 2,
        "the chief opened again"
    );
    world.no_git_and_no_disk();
    world.context.close();
}

#[test]
fn a_leads_worker_task_opens_in_the_projects_folder() {
    let world = world();
    // No feature: the ledger takes a lead's worker task as any task (no `needs-a-feature`).
    let number = world.add(&world.lead);
    world.pass();
    let handle = world.session(number);
    assert_eq!(world.state(number), "working");
    assert_eq!(
        world.opened_in(&handle),
        vec![world.folder.to_string_lossy().into_owned()]
    );
    assert_eq!(
        world.prepared(&handle)["directory"],
        json!(world.folder.to_string_lossy())
    );
    world.no_git_and_no_disk();
    world.context.close();
}

#[test]
fn a_first_brief_names_no_copy_or_folder() {
    let world = world();
    let number = world.add("chief");
    world.pass();
    let given = world.given(&world.session(number));
    let first = given.first().expect("the brief given");
    assert!(first.contains("Build it"), "{given:?}");
    for copy in [
        "a copy of the project",
        "Your window works in ",
        "copies/",
        "cf/T-",
        "worktree",
    ] {
        assert!(!first.contains(copy), "{copy:?} in {first}");
    }
    world.context.close();
}

#[test]
fn an_accept_only_moves_the_task() {
    let world = world();
    let number = world.add(&world.lead);
    world.pass();
    let handle = world.session(number);
    world.context.adapter.answer(&handle, "Done");
    world.pass();
    assert_eq!(world.state(number), "done");
    let opened = world.context.host.opened().len();
    let events = world.rows("SELECT coalesce(max(rowid), 0) FROM event");
    let accepted = world
        .context
        .ledger
        .borrow_mut()
        .accept_task(world.project.id, number, &world.lead)
        .unwrap();
    assert_eq!(accepted.state, "accepted");
    world.pass();
    assert_eq!(world.state(number), "accepted");
    assert_eq!(world.context.host.opened().len(), opened, "nothing opened");
    // The accept wrote the task's move and nothing of a copy, a feature or a landing.
    assert_eq!(
        world.rows(&format!(
            "SELECT count(*) FROM event WHERE rowid > {events}
               AND (kind LIKE 'copy.%' OR kind LIKE 'feature.%' OR kind LIKE '%landing%')"
        )),
        0
    );
    assert!(
        world.rows(&format!(
            "SELECT count(*) FROM event WHERE rowid > {events}"
        )) > 0
    );
    world.no_git_and_no_disk();
    world.context.close();
}

#[test]
fn a_cancel_frees_nothing_and_runs_nothing() {
    let world = world();
    world.context.host.exits_showing(Some(0), None, None);
    let number = world.add("chief");
    world.pass();
    let handle = world.session(number);
    // What a build left in the project's folder is the person's: a cancel frees nothing.
    let built = world.folder.join("target").join("x");
    std::fs::create_dir_all(built.parent().unwrap()).unwrap();
    std::fs::write(&built, "x\n").unwrap();
    world
        .context
        .ledger
        .borrow_mut()
        .cancel_task(world.project.id, number, "chief")
        .unwrap();
    world.pass();
    world.context.exit(&handle);
    world.pass();
    assert_eq!(world.state(number), "cancelled");
    assert!(built.exists());
    world.no_git_and_no_disk();
    world.context.close();
}

#[test]
fn a_leads_worker_is_told_who_gave_the_task() {
    let world = world();
    let lead = world.lead.clone();
    world.context.host.exits_showing(Some(0), None, None);
    let number = world.add(&lead);
    world.pass();
    let handle = world.session(number);
    let check = |handle: &str| {
        let prepared = world.prepared(handle);
        let text = prepared["instructions"].as_str().unwrap();
        assert!(text.contains(&format!("@{lead} gave this task")), "{text}");
        assert!(
            text.contains(&format!("means @{lead} for this task")),
            "{text}"
        );
        assert!(
            !text.contains("never push or merge unless the brief says"),
            "{text}"
        );
    };
    check(&handle);
    // Paused and resumed by its lead: the window comes back told the same.
    world
        .context
        .ledger
        .borrow_mut()
        .pause_task(world.project.id, number, Some(&lead), None)
        .unwrap();
    world.pass();
    world.context.exit(&handle);
    let before_resume = world.context.adapter.prepared().len();
    world
        .context
        .ledger
        .borrow_mut()
        .resume_task(world.project.id, number, Some(&lead), "Carry on")
        .unwrap();
    world.pass();
    assert!(world.context.adapter.prepared()[before_resume..]
        .iter()
        .any(|launch| launch["participant"]["handle"] == handle));
    check(&handle);
    world.context.adapter.answer(&handle, "Done");
    world.pass();
    world
        .context
        .ledger
        .borrow_mut()
        .accept_task(world.project.id, number, &lead)
        .unwrap();
    world.pass();
    // A follow-up (`--after`) goes to the window that did the work, in the same folder.
    let before_follow_up = world.context.adapter.prepared().len();
    let follow_up = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: lead.clone(),
                after: Some(number),
                body: "And more".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    let followed = world.session(follow_up);
    assert!(world.context.adapter.prepared()[before_follow_up..]
        .iter()
        .any(|launch| launch["participant"]["handle"] == followed));
    check(&followed);
    world.context.adapter.answer(&followed, "More done");
    world.pass();
    // Reopened by its lead: told the same again.
    let before_reopen = world.context.adapter.prepared().len();
    world
        .context
        .ledger
        .borrow_mut()
        .reopen_task(world.project.id, follow_up, &lead, "Once more")
        .unwrap();
    world.pass();
    assert!(world.context.adapter.prepared()[before_reopen..]
        .iter()
        .any(|launch| launch["participant"]["handle"] == followed));
    check(&followed);
    world.no_git_and_no_disk();
    world.context.close();
}
