//! A copy made when its first window opens, and the window opened in it (leads step 17: D1a's
//! C05 for the leads' features). Real git, on repositories made in temporary folders, and the
//! engine's own fakes for the harnesses. Held to no trace: Node made no copy.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use cf_engine::testing::{commit, git, git_in, repository, write, Context, Made};
use cf_ledger::testing::{make_feature, put_brought, put_landed, put_of, put_under, switch_copies};
use cf_ledger::{CopyRow, NewLead, NewTask, ProjectView};
use cf_proto::agents::Harness;
use serde_json::json;
use tempfile::TempDir;

/// A project in a repository of its own, its copies kept beside it, its one member a worker
/// (and integrator and reviewer) of `harness`, and its chief's window up.
struct World {
    context: Context,
    project: ProjectView,
    repo: PathBuf,
    root: PathBuf,
    dir: TempDir,
}

fn all() -> Vec<&'static str> {
    Harness::ALL.into_iter().map(Harness::kind).collect()
}

fn world_of(harness: &str, prepare: impl FnOnce(&Path)) -> World {
    let context = Context::made(Made {
        harnesses: all(),
        ..Made::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let repo = repository(dir.path(), "app");
    prepare(&repo);
    let root = cf_base::file::real_path(dir.path()).join("copies");
    context.copies.keep_in(&root);
    let member = |role: &str| json!({ "agent": "zeus", "harness": harness, "role": role, "tier": "standard" });
    let project = cf_ledger::testing::without_the_slot_rule(|| {
        context.open_project(json!({
            "directory": repo.to_string_lossy(),
            "name": "app",
            "chief": { "harness": harness, "model": "apollo" },
            "staff": [member("worker"), member("integrator"), member("reviewer")],
        }))
    })
    .unwrap()
    .unwrap();
    context.settle();
    World {
        context,
        project,
        repo,
        root,
        dir,
    }
}

fn world() -> World {
    world_of("claude-code", |_| {})
}

impl World {
    /// The switch of copies on, for work under no feature.
    fn on(self) -> Self {
        switch_copies(&self.context.ledger.borrow(), self.project.id, true);
        self
    }

    /// A task of `pool` from the chief, needing `needs`, as the board holds it.
    fn add(&self, pool: &str, needs: &[u64]) -> i64 {
        self.context
            .create_task(
                self.project.id,
                NewTask {
                    from: "chief".to_owned(),
                    pool: Some(pool.to_owned()),
                    tier: Some("standard".to_owned()),
                    needs: needs.to_vec(),
                    body: "Do the work".to_owned(),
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

    /// The session task `number` is with.
    fn session(&self, number: i64) -> String {
        self.context
            .task(self.project.id, number)
            .task
            .assignee
            .unwrap_or_else(|| panic!("T-{number} has no window"))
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

    /// The folder the window of task `number` last opened in.
    fn folder(&self, number: i64) -> PathBuf {
        let handle = self.session(number);
        PathBuf::from(
            self.opened_in(&handle)
                .pop()
                .unwrap_or_else(|| panic!("no window of @{handle}")),
        )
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

    fn copy_of(&self, number: i64) -> CopyRow {
        let handle = self.session(number);
        let participant = self.context.id(self.project.id, &handle);
        let ledger = self.context.ledger.borrow();
        let id = ledger.participant_copy(participant).unwrap().unwrap();
        ledger.copy(id).unwrap()
    }

    fn state(&self, number: i64) -> String {
        self.context.task(self.project.id, number).task.state
    }

    /// Every message of task `number`'s thread, as one text.
    fn thread(&self, number: i64) -> String {
        self.context
            .task(self.project.id, number)
            .messages
            .iter()
            .map(|message| message.body.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// What the chief was told.
    fn told_chief(&self) -> String {
        let chief = self.context.id(self.project.id, "chief");
        self.context
            .inbox(chief)
            .into_iter()
            .map(|message| message.body)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A feature of the chief's own, as `cf feature open` makes it: its copy made.
    fn feature(&self) -> i64 {
        self.open_feature().unwrap().number
    }

    /// A feature of the chief's own with its copy's row, named by nothing: what a daemon
    /// that stopped between the open's write and the making leaves.
    fn unmade_feature(&self) -> i64 {
        self.context
            .ledger
            .borrow_mut()
            .open_feature(
                self.project.id,
                &cf_ledger::NewFeature {
                    owner: "chief".to_owned(),
                    requester: "chief".to_owned(),
                    brief: "A feature".to_owned(),
                    ..cf_ledger::NewFeature::default()
                },
            )
            .unwrap()
            .number
    }

    fn under(&self, pool: &str, feature: i64, needs: &[u64]) -> i64 {
        let number = self.add(pool, needs);
        put_under(
            &self.context.ledger.borrow(),
            self.project.id,
            number,
            feature,
        );
        number
    }
}

fn head(folder: &Path) -> String {
    git(folder, &["rev-parse", "HEAD"])
}

fn branch(folder: &Path) -> String {
    git(folder, &["rev-parse", "--abbrev-ref", "HEAD"])
}

#[test]
fn two_tasks_open_in_two_copies_on_two_branches_from_one_commit_on_every_harness() {
    for harness in all() {
        let world = world_of(harness, |_| {}).on();
        let base = head(&world.repo);
        let (first, second) = (world.add("worker", &[]), world.add("worker", &[]));
        world.pass();
        let (one, two) = (world.folder(first), world.folder(second));
        assert_ne!(one, two, "{harness}: two folders");
        for (number, folder) in [(first, &one), (second, &two)] {
            assert!(
                folder.starts_with(&world.root),
                "{harness}: {folder:?} is under the copies"
            );
            assert_eq!(branch(folder), format!("cf/T-{number}"), "{harness}");
            assert_eq!(head(folder), base, "{harness}: from the project's commit");
            let handle = world.session(number);
            assert_eq!(
                world.prepared(&handle)["directory"],
                json!(folder.to_string_lossy()),
                "{harness}: the launch is prepared for the copy"
            );
            let copy = world.copy_of(number);
            assert_eq!(
                copy.folder.as_deref(),
                Some(&*folder.to_string_lossy()),
                "{harness}"
            );
            assert_eq!(copy.base.as_deref(), Some(&*base), "{harness}");
            assert!(copy.made_at.is_some(), "{harness}");
        }
        write(&one, "only-one.txt", "x");
        assert!(!two.join("only-one.txt").exists(), "{harness}");
        assert!(!world.repo.join("only-one.txt").exists(), "{harness}");
        assert_eq!(
            world.context.host.opened()[0].cwd,
            world.repo.to_string_lossy(),
            "{harness}: the chief's window stays in the project's folder"
        );
        world.context.close();
    }
}

#[test]
fn a_session_comes_back_to_its_copy_at_a_resume_and_a_restart() {
    let world = world().on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    assert!(folder.starts_with(&world.root), "a copy: {folder:?}");
    let handle = world.session(number);
    let prepared = world.prepared(&handle);
    let instructions = prepared["instructions"].as_str().unwrap();
    assert!(
        instructions.contains("never push or merge unless the brief says"),
        "{instructions}"
    );
    world.context.close_project(world.project.id).unwrap();
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    let opened = world.opened_in(&handle);
    assert!(opened.len() >= 2, "opened again: {opened:?}");
    assert!(
        opened.iter().all(|cwd| Path::new(cwd) == folder),
        "{opened:?} are all {folder:?}"
    );
    assert_eq!(
        world.prepared(&handle)["directory"],
        json!(folder.to_string_lossy())
    );
    let restarted = world.context.make();
    restarted.settle_after_restart().unwrap();
    restarted.resume_project(world.project.id).unwrap();
    restarted.pass().unwrap();
    world.context.settle();
    let opened = world.opened_in(&handle);
    assert!(opened.len() >= 3, "opened after the restart: {opened:?}");
    assert!(
        opened.iter().all(|cwd| Path::new(cwd) == folder),
        "{opened:?}"
    );
    world.context.close();
}

#[test]
fn a_follow_up_a_reopen_and_a_resume_after_a_pause_open_in_the_same_copy() {
    let world = world().on();
    // The host proves each window's program gone as it ends, so a follow-up goes on in the
    // conversation of the task it follows.
    world.context.host.exits_showing(Some(0), None, None);
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let handle = world.session(number);
    // Paused and resumed, with its window gone meanwhile.
    world.context.pause_task(world.project.id, number);
    world.pass();
    world.context.exit(&handle);
    world
        .context
        .resume_task(world.project.id, number, "Carry on");
    world.pass();
    // Done, accepted, and given a follow-up.
    world.context.adapter.answer(&handle, "Done");
    world.pass();
    world.context.accept_if_done(world.project.id, number);
    world.pass();
    let follow_up = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                after: Some(number),
                body: "And more".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    assert_eq!(world.session(follow_up), handle);
    world.context.adapter.answer(&handle, "More done");
    world.pass();
    assert_eq!(world.state(follow_up), "done");
    // Sent back.
    world
        .context
        .ledger
        .borrow_mut()
        .reopen_task(world.project.id, follow_up, "chief", "Once more")
        .unwrap();
    world.pass();
    let opened = world.opened_in(&handle);
    assert!(opened.len() >= 2, "windows again: {opened:?}");
    assert!(
        opened.iter().all(|cwd| Path::new(cwd) == folder),
        "{opened:?} are all {folder:?}"
    );
    assert!(folder.starts_with(&world.root), "a copy: {folder:?}");
    world.context.close();
}

#[test]
fn a_copy_carries_what_a_checkout_lacks_and_nothing_of_the_uncommitted_work() {
    let world = world_of("claude-code", |repo| {
        write(
            repo,
            ".gitignore",
            ".env\nnode_modules/\n.claude/settings.local.json\n",
        );
        write(repo, "AGENTS.md", "tracked\n");
        write(repo, ".worktreeinclude", ".env\nnode_modules/\nREADME.md\n");
        commit(repo, "setup");
        write(repo, "CLAUDE.md", "mine\n");
        write(repo, ".mcp.json", "{}\n");
        write(repo, ".env", "SECRET=1\n");
        write(repo, "node_modules/a/index.js", "1\n");
        write(repo, ".claude/settings.local.json", "{\"x\":1}\n");
        write(repo, ".codex/config.toml", "k=1\n");
        write(repo, "README.md", "changed, not committed\n");
        write(repo, "notes.txt", "not committed\n");
        // Staged and not committed: the project tracks it, and the copy's commit has it not.
        write(repo, ".devin/staged.json", "{}\n");
        git(repo, &["add", ".devin/staged.json"]);
    })
    .on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let read = |path: &str| std::fs::read_to_string(folder.join(path)).ok();
    assert_eq!(
        read("README.md").as_deref(),
        Some("a project\n"),
        "the committed one"
    );
    assert_eq!(read("notes.txt"), None);
    assert_eq!(
        read(".devin/staged.json"),
        None,
        "uncommitted work is not carried"
    );
    for (path, text) in [
        ("CLAUDE.md", "mine\n"),
        (".mcp.json", "{}\n"),
        (".env", "SECRET=1\n"),
        ("node_modules/a/index.js", "1\n"),
        (".claude/settings.local.json", "{\"x\":1}\n"),
        (".codex/config.toml", "k=1\n"),
    ] {
        assert_eq!(read(path).as_deref(), Some(text), "{path}");
    }
    let copy = world.copy_of(number);
    let mut listed: Vec<(&str, bool)> = copy
        .carried
        .iter()
        .map(|file| (file.path.as_str(), file.sha256.is_some()))
        .collect();
    listed.sort_unstable();
    assert_eq!(
        listed,
        [
            (".claude/settings.local.json", false),
            (".codex/config.toml", true),
            (".env", false),
            (".mcp.json", true),
            ("CLAUDE.md", true),
            ("node_modules", false),
        ],
        "each carried file with its hash where git does not ignore it, an ignored folder as one line"
    );
    // What a file's bytes were: sha256 of "mine\n".
    let claude = copy
        .carried
        .iter()
        .find(|file| file.path == "CLAUDE.md")
        .unwrap();
    assert_eq!(
        claude.sha256.as_deref(),
        Some("fcbc800db3f1867000b852f1ce0044b8f1584f76ade1ed6e65189824f95c3cda")
    );
    world.context.close();
}

#[cfg(unix)]
#[test]
fn a_carried_link_leads_where_it_led_and_one_into_the_project_leads_into_the_copy() {
    use std::os::unix::fs::symlink;

    let world = world_of("claude-code", |repo| {
        write(repo, ".gitignore", "kept/\n");
        commit(repo, "setup");
        let above = repo.parent().unwrap();
        write(above, "shared/rules.md", "shared\n");
        // Out of the project by a relative path, which the copy's place would not follow.
        symlink("../shared/rules.md", repo.join("CLAUDE.md")).unwrap();
        // Into the project by a whole path, and by a relative one.
        write(repo, "kept/one.txt", "one\n");
        symlink(repo.join("kept/one.txt"), repo.join("AGENTS.md")).unwrap();
        symlink("kept/one.txt", repo.join(".mcp.json")).unwrap();
        write(repo, ".worktreeinclude", "kept/\n");
    })
    .on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let read = |path: &str| std::fs::read_to_string(folder.join(path)).ok();
    assert_eq!(read("CLAUDE.md").as_deref(), Some("shared\n"));
    assert_eq!(read("AGENTS.md").as_deref(), Some("one\n"));
    assert_eq!(read(".mcp.json").as_deref(), Some("one\n"));
    for path in ["AGENTS.md", ".mcp.json"] {
        let led = std::fs::canonicalize(folder.join(path)).unwrap();
        assert!(
            led.starts_with(&folder),
            "{path} leads into the copy: {led:?}"
        );
    }
    world.context.close();
}

#[test]
fn a_file_staged_and_not_committed_is_not_carried() {
    let world = world_of("claude-code", |repo| {
        write(repo, "CLAUDE.md", "staged\n");
        git(repo, &["add", "CLAUDE.md"]);
    })
    .on();
    let number = world.add("worker", &[]);
    world.pass();
    assert!(!world.folder(number).join("CLAUDE.md").exists());
    assert!(world.copy_of(number).carried_ever.is_empty());
    world.context.close();
}

#[test]
fn a_file_already_in_the_copy_is_not_overwritten() {
    let world = world_of("claude-code", |repo| {
        write(repo, "CLAUDE.md", "committed\n");
        commit(repo, "it");
        git(repo, &["rm", "-q", "--cached", "CLAUDE.md"]);
        // Untracked now in the project, still in the commit a copy starts from.
        write(repo, "CLAUDE.md", "local\n");
    })
    .on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    assert_eq!(
        std::fs::read_to_string(folder.join("CLAUDE.md")).unwrap(),
        "committed\n"
    );
    assert!(world.copy_of(number).carried.is_empty());
    world.context.close();
}

#[test]
fn a_file_the_checkout_hook_left_where_one_is_carried_is_not_overwritten() {
    let world = world_of("claude-code", |repo| write(repo, ".mcp.json", "mine\n")).on();
    let hook = world.repo.join(".git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\necho the hook > .mcp.json\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let number = world.add("worker", &[]);
    world.pass();
    assert_eq!(
        std::fs::read_to_string(world.folder(number).join(".mcp.json")).unwrap(),
        "the hook\n"
    );
    assert!(world.copy_of(number).carried.is_empty());
    world.context.close();
}

#[test]
fn a_taken_folder_and_a_taken_branch_get_the_next_free_name() {
    let world = world().on();
    git(&world.repo, &["branch", "cf/T-1"]);
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    assert_eq!(branch(&folder), "cf/T-1-2");
    assert!(folder.ends_with("T-1-2"), "{folder:?}");
    world.context.close();
}

#[test]
fn a_checkout_hook_that_fails_after_the_copy_is_whole_leaves_it_made() {
    let world = world().on();
    let hook = world.repo.join(".git/hooks/post-checkout");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, "#!/bin/sh\necho a hook says no >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let number = world.add("worker", &[]);
    world.pass();
    assert_eq!(branch(&world.folder(number)), "cf/T-1");
    assert!(world.copy_of(number).made_at.is_some());
    world.context.close();
}

#[test]
fn a_making_stopped_after_its_names_were_written_is_taken_up_under_the_same_names() {
    for whole in [true, false] {
        let world = world().on();
        let base = head(&world.repo);
        let number = world.add("worker", &[]);
        // A session and its copy's row, named, as a making that stopped left them.
        let member = world.context.id(world.project.id, "zeus");
        world
            .context
            .ledger
            .borrow_mut()
            .assign_task(world.project.id, number, member)
            .unwrap();
        let copy = world
            .context
            .ledger
            .borrow()
            .copies(world.project.id)
            .unwrap()[0]
            .id;
        let folder = world.root.join("1-aaaaaa").join("T-1");
        world
            .context
            .ledger
            .borrow_mut()
            .copy_named(
                copy,
                &cf_ledger::Named {
                    folder: folder.to_string_lossy().into_owned(),
                    branch: "cf/T-1".into(),
                    base: base.clone(),
                },
            )
            .unwrap();
        if whole {
            std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
            git(
                &world.repo,
                &[
                    "worktree",
                    "add",
                    "-q",
                    "-b",
                    "cf/T-1",
                    &folder.to_string_lossy(),
                    &base,
                ],
            );
        }
        // Something committed meanwhile is not in the copy: it starts where it was named.
        write(&world.repo, "later.txt", "x");
        commit(&world.repo, "later");
        world.pass();
        assert_eq!(world.folder(number), folder, "whole: {whole}");
        assert_eq!(head(&folder), base, "whole: {whole}");
        assert!(world.copy_of(number).made_at.is_some(), "whole: {whole}");
        let branches = git(&world.repo, &["branch", "--list", "cf/*"]);
        assert_eq!(branches.lines().count(), 1, "whole: {whole}: {branches}");
        world.context.close();
    }
}

#[test]
fn a_folder_removed_is_made_again_at_its_path_on_its_branch() {
    let world = world().on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    write(&folder, "work.txt", "done\n");
    commit(&folder, "work");
    let at = head(&folder);
    let handle = world.session(number);
    world.context.close_project(world.project.id).unwrap();
    git(
        &world.repo,
        &["worktree", "remove", "--force", &folder.to_string_lossy()],
    );
    assert!(!folder.exists());
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    assert_eq!(
        world.opened_in(&handle).pop().map(PathBuf::from),
        Some(folder.clone())
    );
    assert_eq!(head(&folder), at);
    assert_eq!(branch(&folder), "cf/T-1");
    world.context.close();
}

#[test]
fn a_folder_that_is_not_the_copys_worktree_fails_the_launch_and_is_left_alone() {
    let world = world().on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let handle = world.session(number);
    world.context.close_project(world.project.id).unwrap();
    git(
        &world.repo,
        &["worktree", "remove", "--force", &folder.to_string_lossy()],
    );
    write(&folder, "somebody-else.txt", "keep\n");
    let before = world.opened_in(&handle).len();
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    assert_eq!(world.opened_in(&handle).len(), before, "no window");
    assert_eq!(
        std::fs::read_to_string(folder.join("somebody-else.txt")).unwrap(),
        "keep\n"
    );
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    assert!(
        world.thread(number).contains("its copy"),
        "{}",
        world.thread(number)
    );
    world.context.close();
}

#[test]
fn a_making_that_fails_says_why_and_none_of_gits_words() {
    // A sparse checkout, and submodules, turned up after the project was opened.
    for (name, brings, said) in [
        (
            "sparse",
            (|repo: &Path| {
                git(repo, &["config", "core.sparseCheckout", "true"]);
            }) as fn(&Path),
            "sparse",
        ),
        (
            "submodules",
            |repo: &Path| {
                write(
                    repo,
                    ".gitmodules",
                    "[submodule \"a\"]\n\tpath = a\n\turl = ./a\n",
                );
                commit(repo, "modules");
            },
            "submodules",
        ),
    ] {
        let world = world().on();
        brings(&world.repo);
        let number = world.add("worker", &[]);
        world.pass();
        assert_eq!(world.state(number), "failed", "{name}");
        let told = world.told_chief();
        assert!(told.contains(said), "{name}: {told}");
        assert!(!told.contains("fatal:"), "{name}: {told}");
        assert!(world.opened_in(&world.session(number)).is_empty(), "{name}");
        world.context.close();
    }
}

#[test]
fn a_git_that_fails_a_making_leaves_its_words_in_the_log_and_not_in_the_note() {
    let world = world().on();
    *world.context.copies.broken.borrow_mut() = Some("add".to_owned());
    let number = world.add("worker", &[]);
    world.pass();
    assert_eq!(world.state(number), "failed");
    let told = world.told_chief();
    assert!(!told.contains("broken for the test"), "{told}");
    assert!(
        world
            .context
            .log
            .warnings
            .borrow()
            .iter()
            .any(|warning| warning.contains("broken for the test")),
        "{:?}",
        world.context.log.warnings.borrow()
    );
    world.context.close();
}

/// A commit that no branch of the project holds: what another copy's work is.
fn elsewhere(repo: &Path) -> String {
    git(
        repo,
        &[
            "commit-tree",
            "-m",
            "elsewhere",
            "-p",
            "HEAD",
            "HEAD^{tree}",
        ],
    )
}

#[test]
fn a_task_whose_needs_work_is_not_in_its_base_does_not_start() {
    for (name, broken) in [("not an ancestor", false), ("the test fails", true)] {
        let world = world().on();
        let need = world.add("reviewer", &[]);
        world.pass();
        let theirs = elsewhere(&world.repo);
        put_brought(
            &world.context.ledger.borrow(),
            world.project.id,
            need,
            &theirs,
            "main",
        );
        let handle = world.session(need);
        world.context.adapter.answer(&handle, "Reviewed");
        world.pass();
        world.context.accept_if_done(world.project.id, need);
        if broken {
            *world.context.copies.broken.borrow_mut() = Some("merge-base".to_owned());
        }
        let number = world.add("worker", &[u64::try_from(need).unwrap()]);
        world.pass();
        assert_eq!(world.state(number), "failed", "{name}");
        assert!(world.opened_in(&world.session(number)).is_empty(), "{name}");
        let told = world.told_chief();
        if broken {
            assert!(told.contains(&format!("T-{need}")), "{name}: {told}");
        } else {
            assert!(
                told.contains(&format!(
                    "T-{number} could not start: the work of T-{need} is not in what its window would start from. Where T-{need} is under another feature, that feature lands first and T-{number}'s merges the project's branch; then give T-{number} again."
                )),
                "{name}: {told}"
            );
        }
        // No name was written and no branch made for it.
        assert!(world.copy_of(number).named_at.is_none(), "{name}");
        world.context.close();
    }
}

#[test]
fn a_task_whose_needs_work_is_in_its_base_starts() {
    let world = world().on();
    let need = world.add("reviewer", &[]);
    world.pass();
    let ours = head(&world.repo);
    cf_ledger::testing::put_brought(
        &world.context.ledger.borrow(),
        world.project.id,
        need,
        &ours,
        "main",
    );
    world
        .context
        .adapter
        .answer(&world.session(need), "Reviewed");
    world.pass();
    world.context.accept_if_done(world.project.id, need);
    write(&world.repo, "more.txt", "x");
    commit(&world.repo, "more");
    let number = world.add("worker", &[u64::try_from(need).unwrap()]);
    world.pass();
    assert_eq!(world.state(number), "working");
    assert_eq!(head(&world.folder(number)), head(&world.repo));
    world.context.close();
}

#[test]
fn under_a_feature_a_writer_starts_from_the_features_branch_and_the_rest_work_in_its_folder() {
    let world = world();
    let feature = world.feature();
    // The integrator's window opens the feature's own folder, made at the opening.
    let integrator = world.under("integrator", feature, &[]);
    world.pass();
    let features = world.folder(integrator);
    let instructions = world.prepared(&world.session(integrator))["instructions"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(instructions.contains("feature's owner"), "{instructions}");
    assert!(
        instructions.contains("Do not land on the main branch"),
        "{instructions}"
    );
    assert_eq!(branch(&features), format!("cf/T-{feature}"));
    assert_eq!(head(&features), head(&world.repo));
    // The feature moves on; a writer's copy starts from where its branch is now.
    write(&features, "feature.txt", "x\n");
    commit(&features, "on the feature");
    let at = head(&features);
    let worker = world.under("worker", feature, &[]);
    let reviewer = world.under("reviewer", feature, &[]);
    world.pass();
    let theirs = world.folder(worker);
    assert_ne!(theirs, features);
    assert_eq!(branch(&theirs), format!("cf/T-{worker}"));
    assert_eq!(head(&theirs), at);
    assert_eq!(
        world.folder(reviewer),
        features,
        "a reviewer reads the feature's folder"
    );
    assert_eq!(head(&world.repo), git(&world.repo, &["rev-parse", "main"]));
    world.context.close();
}

#[test]
fn a_feature_integrator_assigned_a_workers_copy_prepares_that_copy() {
    let world = world();
    let feature = world.feature();
    let worker = world.under("worker", feature, &[]);
    world.pass();
    let number = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                feature: Some(feature),
                of: Some(worker),
                pool: Some("integrator".to_owned()),
                tier: Some("standard".to_owned()),
                body: "Prepare the work".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    assert_eq!(world.folder(number), world.folder(worker));
    let launch = world.prepared(&world.session(number));
    let instructions = launch["instructions"].as_str().unwrap();
    assert!(
        !instructions.contains("work in the feature's worktree"),
        "{instructions}"
    );
    assert!(
        instructions.contains("copy's folder on its branch"),
        "{instructions}"
    );
    assert!(
        instructions.contains("Do not land on the main branch"),
        "{instructions}"
    );
    assert!(
        instructions.contains("the feature's owner looks and lands it"),
        "{instructions}"
    );
    world.context.close();
}

#[test]
fn a_writer_under_a_feature_whose_folder_is_not_made_yet_never_starts_from_the_projects_head() {
    // The feature's copy has no branch yet: a copy of the project's checked-out commit would be
    // silently the wrong one.
    let world = world();
    let feature = world.unmade_feature();
    let worker = world.under("worker", feature, &[]);
    world.pass();
    assert_eq!(world.state(worker), "failed");
    assert!(world.opened_in(&world.session(worker)).is_empty());
    assert_eq!(git(&world.repo, &["branch", "--list", "cf/*"]), "");
    world.context.close();
}

#[test]
fn a_need_of_a_feature_that_landed_is_judged_by_what_it_landed() {
    let world = world();
    let (other, feature) = (world.feature(), world.feature());
    let landed = elsewhere(&world.repo);
    put_landed(
        &world.context.ledger.borrow(),
        world.project.id,
        other,
        &landed,
        "main",
    );
    // A feature's own folder records a need of work outside the feature (step 16).
    let integrator = world.under("integrator", feature, &[u64::try_from(other).unwrap()]);
    let chief = world.context.id(world.project.id, "chief");
    world
        .context
        .ledger
        .borrow_mut()
        .record_result_by(world.project.id, other, chief, "Done")
        .unwrap();
    world
        .context
        .accept_task(world.project.id, other, "human", None)
        .unwrap();
    world.pass();
    assert_eq!(world.state(integrator), "failed", "{}", world.told_chief());
    assert!(world
        .told_chief()
        .contains(&format!("the work of T-{other} is not in")));
    world.context.close();
}

#[test]
fn only_a_coordinator_of_a_project_with_a_lead_or_a_feature_is_given_the_copies_folder() {
    for harness in all() {
        // No lead and no feature: today's launch.
        let world = world_of(harness, |_| {});
        assert!(
            world.prepared("chief").get("also").is_none(),
            "{harness}: {}",
            world.prepared("chief")
        );
        world.context.close();
    }
    let world = world();
    world.context.close_project(world.project.id).unwrap();
    let lead = world
        .context
        .ledger
        .borrow_mut()
        .add_lead(
            world.project.id,
            &NewLead {
                harness: "claude-code".to_owned(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the site".to_owned(),
                own_hands: false,
            },
        )
        .unwrap()
        .handle;
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    let given = world.prepared("chief")["also"].clone();
    let folder = PathBuf::from(given[0].as_str().expect("the copies folder"));
    assert!(folder.is_dir(), "{folder:?}");
    assert!(folder.starts_with(&world.root), "{folder:?}");
    assert_eq!(
        world.prepared("chief")["directory"],
        json!(world.repo.to_string_lossy())
    );
    // A lead's window is the other coordinator's, and a member's is given none.
    world
        .context
        .note(world.project.id, "human", &lead, "Look at the site.");
    world.pass();
    assert_eq!(world.prepared(&lead)["also"], given, "the same folder");
    let number = world.add("reviewer", &[]);
    world.pass();
    assert!(world.prepared(&world.session(number)).get("also").is_none());
    // Every copy the project makes is under it.
    let feature = world.feature();
    let integrator = world.under("integrator", feature, &[]);
    world.pass();
    assert!(
        world.folder(integrator).starts_with(&folder),
        "{:?}",
        world.folder(integrator)
    );
    world.context.close();
}

#[test]
fn with_no_copy_row_no_git_is_run_and_every_window_works_in_the_projects_folder() {
    let world = world();
    let number = world.add("worker", &[]);
    world.pass();
    assert_eq!(world.folder(number), world.repo);
    let handle = world.session(number);
    world.context.close_project(world.project.id).unwrap();
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    assert_eq!(
        world.opened_in(&handle).pop().map(PathBuf::from),
        Some(world.repo.clone())
    );
    assert_eq!(world.context.copies.words(), Vec::<Vec<String>>::new());
    assert!(!world.root.exists());
    assert!(
        git_in(&world.repo, &["worktree", "list"])
            .out
            .lines()
            .count()
            == 1
    );
    let _ = &world.dir;
    world.context.close();
}

#[test]
fn two_features_and_three_tasks_work_in_five_folders_on_five_branches() {
    // The two leads' rows of the proof table, with the chief's features standing in for theirs:
    // who owns a feature says nothing of where its work is.
    let world = world();
    let (one, two) = (world.feature(), world.feature());
    let first = world.under("integrator", one, &[]);
    let second = world.under("integrator", two, &[]);
    world.pass();
    let tasks = [
        world.under("worker", one, &[]),
        world.under("worker", one, &[]),
        world.under("worker", two, &[]),
    ];
    world.pass();
    let folders: Vec<PathBuf> = [first, second]
        .iter()
        .chain(&tasks)
        .map(|number| world.folder(*number))
        .collect();
    let mut branches: Vec<String> = folders.iter().map(|folder| branch(folder)).collect();
    branches.sort();
    branches.dedup();
    assert_eq!(branches.len(), 5, "{branches:?}");
    for (index, folder) in folders.iter().enumerate() {
        write(folder, &format!("file-{index}.txt"), "x");
    }
    for (index, folder) in folders.iter().enumerate() {
        for other in (0..folders.len()).filter(|other| *other != index) {
            assert!(
                !folder.join(format!("file-{other}.txt")).exists(),
                "{folder:?}"
            );
        }
        assert!(!world.repo.join(format!("file-{index}.txt")).exists());
    }
    // A review `--of` a feature's task opens in the feature's folder, whoever gave it.
    let review = world.add("reviewer", &[]);
    put_of(
        &world.context.ledger.borrow(),
        world.project.id,
        review,
        one,
    );
    world.pass();
    assert_eq!(world.folder(review), folders[0]);
    world.context.close();
}

#[test]
fn a_need_of_work_brought_into_another_feature_that_has_not_landed_does_not_start() {
    let world = world();
    let (one, two) = (world.feature(), world.feature());
    let theirs = world.under("integrator", one, &[]);
    world.pass();
    let folder = world.folder(theirs);
    write(&folder, "theirs.txt", "x");
    let brought = commit(&folder, "theirs");
    put_brought(
        &world.context.ledger.borrow(),
        world.project.id,
        theirs,
        &brought,
        "cf/T-1",
    );
    world.context.adapter.answer(&world.session(theirs), "Done");
    world.pass();
    world.context.accept_if_done(world.project.id, theirs);
    let mine = world.under("integrator", two, &[u64::try_from(theirs).unwrap()]);
    world.pass();
    assert_eq!(world.state(mine), "failed", "{}", world.told_chief());
    assert!(world.opened_in(&world.session(mine)).is_empty());
    assert!(
        world.told_chief().contains(&format!(
            "the work of T-{theirs} is not in what its window would start from"
        )),
        "{}",
        world.told_chief()
    );
    world.context.close();
}

#[test]
fn a_task_under_a_feature_with_no_copy_opens_in_the_projects_folder_and_no_git_runs() {
    let world = world();
    let number = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                to: Some("chief".to_owned()),
                body: "A feature".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    make_feature(
        &world.context.ledger.borrow(),
        world.project.id,
        number,
        false,
    );
    let worker = world.under("worker", number, &[]);
    world.pass();
    assert_eq!(world.folder(worker), world.repo);
    assert_eq!(world.context.copies.words(), Vec::<Vec<String>>::new());
    world.context.close();
}

// What the review of step 17 found (T-2498), each as it was shown.

impl World {
    /// A task given its session, and its copy's row named as a making that stopped left it:
    /// the task, the folder it names and the commit.
    fn named(&self) -> (i64, PathBuf, String) {
        let number = self.add("worker", &[]);
        let member = self.context.id(self.project.id, "zeus");
        self.context
            .ledger
            .borrow_mut()
            .assign_task(self.project.id, number, member)
            .unwrap();
        let copy = self
            .context
            .ledger
            .borrow()
            .copies(self.project.id)
            .unwrap()[0]
            .id;
        let folder = self.root.join("1-aaaaaa").join("T-1");
        let base = head(&self.repo);
        self.context
            .ledger
            .borrow_mut()
            .copy_named(
                copy,
                &cf_ledger::Named {
                    folder: folder.to_string_lossy().into_owned(),
                    branch: "cf/T-1".into(),
                    base: base.clone(),
                },
            )
            .unwrap();
        std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
        (number, folder, base)
    }

    /// Whether a window of task `number` opened, after the passes.
    fn opened(&self, number: i64) -> usize {
        self.opened_in(&self.session(number)).len()
    }
}

/// A commit of `repo` in which `path` is a link to `to`, while the project's folder has a real
/// folder there with `file` in it.
#[cfg(unix)]
fn a_link_committed_where_the_project_has_a_folder(repo: &Path, path: &str, to: &str, file: &str) {
    let at = repo.join(path);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(to, &at).unwrap();
    git(repo, &["add", "-f", path]);
    git(repo, &["commit", "-qm", "a link"]);
    git(repo, &["rm", "-q", "--cached", path]);
    std::fs::remove_file(&at).unwrap();
    write(repo, &format!("{path}/{file}"), "carried\n");
}

#[cfg(unix)]
#[test]
fn carrying_never_writes_through_a_link_of_the_copy() {
    for (path, file) in [("vendor", "new.txt"), ("vendor/sub", "new.txt")] {
        let mut outside = PathBuf::new();
        let world = world_of("claude-code", |repo| {
            let there = repo.parent().unwrap().join("outside");
            std::fs::create_dir(&there).unwrap();
            outside = there;
            write(repo, ".worktreeinclude", "vendor/\n");
            write(repo, ".git/info/exclude", "vendor/\n");
            commit(repo, "include");
            a_link_committed_where_the_project_has_a_folder(
                repo,
                path,
                &outside.to_string_lossy(),
                file,
            );
        })
        .on();
        let number = world.add("worker", &[]);
        world.pass();
        assert_eq!(
            std::fs::read_dir(&outside).unwrap().count(),
            0,
            "{path}: something was written through the link"
        );
        assert!(world.opened(number) <= 1);
        world.context.close();
    }
}

#[test]
fn a_replacement_folder_at_a_moved_copys_place_is_not_the_copy() {
    let world = world().on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let handle = world.session(number);
    world.context.close_project(world.project.id).unwrap();
    std::fs::rename(&folder, folder.with_extension("moved")).unwrap();
    std::fs::create_dir(&folder).unwrap();
    let before = world.opened_in(&handle).len();
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    assert_eq!(
        world.opened_in(&handle).len(),
        before,
        "no window in the empty folder"
    );
    assert_eq!(
        std::fs::read_dir(&folder).unwrap().count(),
        0,
        "left as it was"
    );
    world.context.close();
}

#[test]
fn a_copy_whose_project_moved_away_from_it_is_not_used() {
    let world = world().on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let handle = world.session(number);
    world.context.close_project(world.project.id).unwrap();
    // The copy's own `.git` file says where the repository was.
    std::fs::write(folder.join(".git"), "gitdir: /nowhere/.git/worktrees/T-1\n").unwrap();
    let before = world.opened_in(&handle).len();
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    assert_eq!(world.opened_in(&handle).len(), before);
    world.context.close();
}

#[test]
fn a_checkout_that_did_not_finish_is_never_given_to_a_window() {
    let world = world().on();
    let (number, folder, base) = world.named();
    git(
        &world.repo,
        &[
            "worktree",
            "add",
            "--no-checkout",
            "-b",
            "cf/T-1",
            &folder.to_string_lossy(),
            &base,
        ],
    );
    world.pass();
    assert_eq!(world.opened(number), 0, "{}", world.told_chief());
    assert!(world.copy_of(number).made_at.is_none());
    assert_eq!(world.state(number), "failed");
    world.context.close();
}

#[test]
fn a_copys_made_work_is_not_asked_to_be_clean_to_be_reopened() {
    let world = world().on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let handle = world.session(number);
    world.context.close_project(world.project.id).unwrap();
    std::fs::remove_file(folder.join("README.md")).unwrap();
    git(&folder, &["checkout", "-q", "--detach"]);
    let before = world.opened_in(&handle).len();
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    assert_eq!(
        world.opened_in(&handle).len(),
        before + 1,
        "{}",
        world.thread(number)
    );
    world.context.close();
}

#[test]
fn a_home_inside_the_project_makes_no_copy_and_creates_nothing_in_it() {
    let context_of = |repo: &Path| repo.join(".consensflow").join("copies");
    let world = world().on();
    world.context.copies.keep_in(&context_of(&world.repo));
    let number = world.add("worker", &[]);
    world.pass();
    assert_eq!(world.state(number), "failed", "{}", world.told_chief());
    assert!(
        world.told_chief().contains("CONSENSFLOW_HOME"),
        "{}",
        world.told_chief()
    );
    assert!(!world.repo.join(".consensflow").exists());
    assert_eq!(git(&world.repo, &["branch", "--list", "cf/*"]), "");
    world.context.close();
}

#[cfg(unix)]
#[test]
fn a_home_that_a_link_leads_into_the_project_makes_no_copy() {
    let world = world().on();
    let linked = world.dir.path().join("linked-home");
    std::os::unix::fs::symlink(&world.repo, &linked).unwrap();
    world.context.copies.keep_in(&linked.join("copies"));
    let number = world.add("worker", &[]);
    world.pass();
    assert_eq!(world.state(number), "failed", "{}", world.told_chief());
    assert!(!world.repo.join("copies").exists());
    world.context.close();
}

#[test]
fn a_coordinator_is_given_no_folder_inside_the_project() {
    let world = world();
    world.context.copies.keep_in(&world.repo.join("copies"));
    world.context.close_project(world.project.id).unwrap();
    world.unmade_feature();
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    assert!(world.prepared("chief").get("also").is_none());
    assert!(!world.repo.join("copies").exists());
    world.context.close();
}

#[cfg(unix)]
#[test]
fn a_link_into_the_project_by_any_way_leads_to_the_same_place_in_the_copy() {
    use std::os::unix::fs::symlink;

    let mut cased = false;
    let world = world_of("claude-code", |repo| {
        write(repo, "sub/keep.txt", "kept\n");
        commit(repo, "sub");
        // Out of the project and back in by its name.
        symlink("../app/README.md", repo.join("AGENTS.md")).unwrap();
        // By a whole path with a way back up in it.
        symlink(
            repo.join("sub").join("..").join("README.md"),
            repo.join("CLAUDE.md"),
        )
        .unwrap();
        // By another spelling of the same folder, where the volume takes it as the same.
        let other = repo.parent().unwrap().join("APP");
        if other.exists() {
            cased = true;
            symlink(other.join("README.md"), repo.join(".mcp.json")).unwrap();
        }
    })
    .on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let mut links = vec!["AGENTS.md", "CLAUDE.md"];
    if cased {
        links.push(".mcp.json");
    }
    for path in links {
        let led = std::fs::canonicalize(folder.join(path))
            .unwrap_or_else(|cause| panic!("{path} is unreadable in the copy: {cause}"));
        assert!(
            led.starts_with(&folder),
            "{path} leads out of the copy: {led:?}"
        );
        assert!(
            std::fs::read_to_string(folder.join(path))
                .unwrap()
                .contains("a project"),
            "{path}"
        );
    }
    world.context.close();
}

#[test]
fn a_recovery_does_not_open_a_window_on_a_half_written_file() {
    let world = world_of("claude-code", |repo| {
        write(repo, "CLAUDE.md", "complete local rules\n");
    })
    .on();
    let (number, folder, base) = world.named();
    git(
        &world.repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "cf/T-1",
            &folder.to_string_lossy(),
            &base,
        ],
    );
    write(&folder, "CLAUDE.md", "com");
    world.pass();
    assert_eq!(world.opened(number), 0);
    assert!(world.copy_of(number).made_at.is_none());
    assert_eq!(
        std::fs::read_to_string(folder.join("CLAUDE.md")).unwrap(),
        "com",
        "kept"
    );
    world.context.close();
}

#[test]
fn a_copy_whose_carry_did_not_finish_is_carried_again_before_its_window_opens() {
    let world = world_of("claude-code", |repo| {
        write(repo, "CLAUDE.md", "rules\n");
    })
    .on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let handle = world.session(number);
    world.context.close_project(world.project.id).unwrap();
    // As a daemon that stopped while it carried into a copy made again left it.
    std::fs::remove_file(folder.join("CLAUDE.md")).unwrap();
    std::fs::write(unfinished_mark(&folder), "").unwrap();
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    assert_eq!(world.opened_in(&handle).len(), 2);
    assert_eq!(
        std::fs::read_to_string(folder.join("CLAUDE.md")).unwrap(),
        "rules\n"
    );
    assert!(!unfinished_mark(&folder).exists());
    world.context.close();
}

/// The mark of a copy whose carry did not finish, beside its folder.
fn unfinished_mark(folder: &Path) -> PathBuf {
    let mut name = folder.file_name().unwrap().to_os_string();
    name.push(".carrying");
    folder.with_file_name(name)
}

#[test]
fn a_carry_leaves_no_file_of_its_own_and_marks_nothing_when_it_is_done() {
    let world = world_of("claude-code", |repo| write(repo, "CLAUDE.md", "rules\n")).on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.iter().all(|name| !name.starts_with(".cf-")),
        "{names:?}"
    );
    assert!(!unfinished_mark(&folder).exists());
    world.context.close();
}

#[test]
fn a_carry_leaves_a_neighbouring_file_alone_whatever_its_name() {
    let world = world_of("claude-code", |repo| {
        // A file of the checkout's, by the name a carry of CLAUDE.md once wrote under.
        write(repo, ".CLAUDE.md.cf-carry", "theirs\n");
        commit(repo, "theirs");
        write(repo, "CLAUDE.md", "rules\n");
    })
    .on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    assert_eq!(
        std::fs::read_to_string(folder.join(".CLAUDE.md.cf-carry")).unwrap(),
        "theirs\n"
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("CLAUDE.md")).unwrap(),
        "rules\n"
    );
    world.context.close();
}

#[cfg(unix)]
#[test]
fn a_carried_file_with_a_very_long_name_does_not_stop_the_launch() {
    use std::os::unix::fs::PermissionsExt;

    let long = format!(".agents/{}", "a".repeat(250));
    let world = world_of("claude-code", |repo| {
        write(repo, &long, "long\n");
        write(repo, ".agents/run.sh", "#!/bin/sh\n");
        std::fs::set_permissions(
            repo.join(".agents/run.sh"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    })
    .on();
    let number = world.add("worker", &[]);
    world.pass();
    assert_eq!(world.state(number), "working", "{}", world.told_chief());
    let folder = world.folder(number);
    assert_eq!(
        std::fs::read_to_string(folder.join(&long)).unwrap(),
        "long\n"
    );
    // A carried program stays one.
    let mode = std::fs::metadata(folder.join(".agents/run.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0o111, "{mode:o}");
    world.context.close();
}

#[test]
fn a_tracked_file_the_checkout_supplied_is_not_recorded_as_carried() {
    let world = world_of("claude-code", |repo| {
        write(repo, "CLAUDE.md", "committed rules\n");
        write(repo, "vendor/tracked.txt", "t\n");
        write(repo, ".worktreeinclude", "vendor/\n");
        commit(repo, "rules");
        git(
            repo,
            &["rm", "-q", "--cached", "CLAUDE.md", "vendor/tracked.txt"],
        );
        write(repo, "vendor/local.txt", "l\n");
        write(repo, ".git/info/exclude", "vendor/\n");
    })
    .on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    assert_eq!(git(&folder, &["ls-files", "--", "CLAUDE.md"]), "CLAUDE.md");
    let row = world.copy_of(number);
    assert!(
        !row.carried_ever
            .iter()
            .any(|path| path == "CLAUDE.md" || path == "vendor" || path == "vendor/tracked.txt"),
        "{:?}",
        row.carried_ever
    );
    assert!(
        row.carried_ever
            .iter()
            .any(|path| path == "vendor/local.txt"),
        "what the checkout lacked is recorded: {:?}",
        row.carried_ever
    );
    world.context.close();
}

#[test]
fn a_renamed_features_branch_is_never_replaced_by_a_tag_of_its_name() {
    for start_written in [true, false] {
        let world = world();
        let feature = if start_written {
            world.feature()
        } else {
            world.unmade_feature()
        };
        let worker;
        if start_written {
            let integrator = world.under("integrator", feature, &[]);
            world.pass();
            let folder = world.folder(integrator);
            let name = branch(&folder);
            let old = head(&folder);
            write(&folder, "feature.txt", "work\n");
            commit(&folder, "work");
            git(&folder, &["branch", "-m", "renamed-feature"]);
            git(&folder, &["tag", &name, &old]);
            worker = world.under("worker", feature, &[]);
        } else {
            // The worker's copy written while the feature's had no branch yet, and the
            // feature's made since, as `cf feature open` makes it.
            worker = world.under("worker", feature, &[]);
            let member = world.context.id(world.project.id, "zeus");
            world
                .context
                .ledger
                .borrow_mut()
                .assign_task(world.project.id, worker, member)
                .unwrap();
            let rows = world
                .context
                .ledger
                .borrow()
                .copies(world.project.id)
                .unwrap();
            let parent = rows
                .iter()
                .find(|row| row.task_number == feature)
                .unwrap()
                .id;
            let child = rows.iter().find(|row| row.task_number == worker).unwrap();
            assert_eq!(
                (child.start_from.as_deref(), child.from_copy_id),
                (None, Some(parent))
            );
            let name = format!("cf/T-{feature}");
            let old = head(&world.repo);
            let folder = world.root.join("1-aaaaaa").join(format!("T-{feature}"));
            std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
            world
                .context
                .ledger
                .borrow_mut()
                .copy_named(
                    parent,
                    &cf_ledger::Named {
                        folder: folder.to_string_lossy().into_owned(),
                        branch: name.clone(),
                        base: old.clone(),
                    },
                )
                .unwrap();
            git(
                &world.repo,
                &[
                    "worktree",
                    "add",
                    "-q",
                    "-b",
                    &name,
                    &folder.to_string_lossy(),
                    &old,
                ],
            );
            world
                .context
                .ledger
                .borrow_mut()
                .copy_made(parent, &[])
                .unwrap();
            write(&folder, "feature.txt", "work\n");
            commit(&folder, "work");
            git(&folder, &["branch", "-m", "renamed-feature"]);
            git(&folder, &["tag", &name, &old]);
        }
        world.pass();
        assert_eq!(world.state(worker), "failed", "written: {start_written}");
        assert_eq!(world.opened(worker), 0, "written: {start_written}");
        world.context.close();
    }
}

#[test]
fn a_copy_made_again_asks_its_own_branch_of_submodules() {
    let world = world().on();
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let handle = world.session(number);
    world.context.close_project(world.project.id).unwrap();
    write(
        &folder,
        ".gitmodules",
        "[submodule \"vendor\"]\n path = vendor\n url = ./vendor\n",
    );
    let id = head(&folder);
    git(&folder, &["add", ".gitmodules"]);
    git(
        &folder,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            "160000",
            &id,
            "vendor",
        ],
    );
    git(&folder, &["commit", "-qm", "vendor submodule"]);
    std::fs::create_dir(folder.join("vendor")).unwrap();
    git(
        &world.repo,
        &["worktree", "remove", &folder.to_string_lossy()],
    );
    let before = world.opened_in(&handle).len();
    world.context.resume_project(world.project.id).unwrap();
    world.pass();
    assert_eq!(
        world.opened_in(&handle).len(),
        before,
        "reopened with an empty submodule"
    );
    assert!(
        world.told_chief().contains("submodules") || world.thread(number).contains("submodules")
    );
    world.context.close();
}

impl World {
    /// Why the project's features can have no copy, as the daemon asks the engine.
    fn copies_because(&self) -> Option<String> {
        let (dispatcher, project) = (Rc::clone(&self.context.dispatcher), self.project.id);
        self.context
            .run(async move { dispatcher.copies_because(project).await })
            .unwrap()
    }
}

#[test]
fn why_a_project_can_have_no_copy_is_what_git_says_of_its_folder() {
    let world = world();
    assert_eq!(world.copies_because(), None);
    git(&world.repo, &["config", "core.sparseCheckout", "true"]);
    assert_eq!(
        world.copies_because().as_deref(),
        Some("the repository has a sparse checkout")
    );
    git(&world.repo, &["config", "core.sparseCheckout", "false"]);
    std::fs::rename(world.repo.join(".git"), world.dir.path().join("set-aside")).unwrap();
    assert_eq!(
        world.copies_because().as_deref(),
        Some("the project's folder is no git repository's root")
    );
    world.context.close();
}

impl World {
    /// `cf feature open` by the chief, as the daemon asks the engine.
    fn open_feature(&self) -> Result<cf_ledger::TaskView, cf_base::refusal::Refusal> {
        let (dispatcher, project) = (Rc::clone(&self.context.dispatcher), self.project.id);
        let feature = cf_ledger::NewFeature {
            owner: "chief".to_owned(),
            requester: "chief".to_owned(),
            brief: "Resume".to_owned(),
            ..cf_ledger::NewFeature::default()
        };
        self.context
            .run(async move { dispatcher.open_feature(project, feature).await })
            .map_err(|failed| failed.refusal())
    }

    /// A task of a worker's, under `feature`.
    fn task_under(&self, feature: i64) -> i64 {
        self.context
            .create_task(
                self.project.id,
                NewTask {
                    from: "chief".to_owned(),
                    pool: Some("worker".to_owned()),
                    tier: Some("standard".to_owned()),
                    feature: Some(feature),
                    body: "Do the work".to_owned(),
                    ..NewTask::default()
                },
            )
            .task
            .number
    }

    /// The copy of feature `number`, as the ledger has it.
    fn feature_copy(&self, number: i64) -> Option<CopyRow> {
        let ledger = self.context.ledger.borrow();
        let task = ledger.task(self.project.id, number).unwrap().unwrap().task;
        let copy = task.feature.expect("a feature").copy?;
        ledger
            .copies(self.project.id)
            .unwrap()
            .into_iter()
            .find(|row| row.task_number == copy.task)
    }

    /// A lead, and the number of a feature the chief hands it.
    fn hand(&self) -> (String, i64) {
        let lead = self
            .context
            .ledger
            .borrow_mut()
            .add_lead(
                self.project.id,
                &NewLead {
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
        let number = self
            .context
            .create_task(
                self.project.id,
                NewTask {
                    from: "chief".to_owned(),
                    to: Some(lead.clone()),
                    handed: true,
                    body: "Build the pages".to_owned(),
                    ..NewTask::default()
                },
            )
            .task
            .number;
        (lead, number)
    }

    fn rows(&self, sql: &str) -> i64 {
        self.context
            .ledger
            .borrow()
            .sqlite()
            .query_row(sql, [], |row| row.get(0))
            .unwrap()
    }
}

#[test]
fn a_feature_opened_has_its_copy_made_before_the_open_answers_and_its_tasks_start_from_it() {
    let world = world_of("claude-code", |repo| {
        write(repo, "CLAUDE.md", "rules\n");
    });
    let opened = world.open_feature().unwrap();
    let number = opened.number;
    let copy = world.feature_copy(number).unwrap();
    assert!(copy.made_at.is_some(), "{copy:?}");
    let folder = PathBuf::from(copy.folder.unwrap());
    assert_eq!(branch(&folder), format!("cf/T-{number}"));
    assert!(folder.join("CLAUDE.md").exists());
    let shown = opened.feature.unwrap().copy.unwrap();
    assert!(shown.made_at.is_some(), "the answer names the made copy");

    write(&folder, "feature.txt", "x\n");
    commit(&folder, "on the feature");
    let worker = world.task_under(number);
    world.pass();
    assert_eq!(world.state(worker), "working", "{}", world.thread(worker));
    assert_eq!(head(&world.folder(worker)), head(&folder));
    world.context.close();
}

#[test]
fn a_feature_whose_copy_cannot_even_be_begun_writes_nothing() {
    let world = world();
    world
        .context
        .copies
        .keep_in(&world.repo.join(".consensflow").join("copies"));
    let refused = world.open_feature().unwrap_err();
    assert_eq!((refused.code, refused.status), ("copy-failed", 409));
    assert!(
        refused.message.contains("CONSENSFLOW_HOME"),
        "{}",
        refused.message
    );
    for table in ["task", "feature", "copy"] {
        assert_eq!(
            world.rows(&format!("SELECT COUNT(*) FROM {table}")),
            0,
            "{table}"
        );
    }
    assert!(!world.repo.join(".consensflow").exists());
    world.context.close();
}

#[test]
fn a_making_that_fails_after_the_open_was_written_fails_the_feature_and_keeps_its_row() {
    let world = world();
    *world.context.copies.broken.borrow_mut() = Some("add".to_owned());
    let refused = world.open_feature().unwrap_err();
    assert_eq!((refused.code, refused.status), ("copy-failed", 409));
    assert!(
        refused
            .message
            .starts_with("T-1 is on the board as failed: its copy could not be made ready"),
        "{}",
        refused.message
    );
    assert!(!refused.message.contains("broken for the test"));
    assert_eq!(world.state(1), "failed");
    let copy = world.feature_copy(1).unwrap();
    assert_eq!(copy.branch.as_deref(), Some("cf/T-1"));
    assert!(copy.folder.is_some() && copy.made_at.is_none(), "{copy:?}");
    // Nothing is reused: the next feature takes the next number.
    *world.context.copies.broken.borrow_mut() = None;
    assert_eq!(world.open_feature().unwrap().number, 2);
    world.context.close();
}

#[cfg(unix)]
#[test]
fn a_carry_that_fails_part_way_leaves_the_folder_the_row_names() {
    use std::os::unix::fs::PermissionsExt as _;
    let world = world_of("claude-code", |repo| {
        write(repo, "CLAUDE.md", "rules\n");
    });
    let unreadable = world.repo.join("CLAUDE.md");
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
    let refused = world.open_feature().unwrap_err();
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(refused.code, "copy-failed", "{}", refused.message);
    assert_eq!(world.state(1), "failed");
    let copy = world.feature_copy(1).unwrap();
    assert!(PathBuf::from(copy.folder.unwrap()).is_dir());
    assert_eq!(
        git(&world.repo, &["branch", "--list", "cf/T-1"]).trim_start_matches(['*', '+', ' ']),
        "cf/T-1"
    );
    world.context.close();
}

#[test]
fn a_handed_features_copy_is_made_before_its_brief_is_given() {
    let world = world();
    let (lead, number) = world.hand();
    assert!(world.feature_copy(number).unwrap().made_at.is_none());
    world.pass();
    let copy = world.feature_copy(number).unwrap();
    assert!(copy.made_at.is_some(), "{copy:?}");
    assert_eq!(world.state(number), "working", "{}", world.thread(number));
    // The lead's window works in the project's folder, and the feature's by its path.
    assert_eq!(
        world.opened_in(&lead).pop().unwrap(),
        world.repo.to_string_lossy()
    );
    world.context.close();
}

#[test]
fn a_handed_feature_whose_copy_cannot_be_made_fails_and_its_brief_is_never_given() {
    let world = world();
    *world.context.copies.broken.borrow_mut() = Some("add".to_owned());
    let (lead, number) = world.hand();
    world.pass();
    assert_eq!(world.state(number), "failed", "{}", world.thread(number));
    assert!(world.opened_in(&lead).is_empty(), "no window for the brief");
    let told = world.told_chief();
    assert!(told.contains("its copy could not be made ready"), "{told}");
    assert!(!told.contains("broken for the test"), "{told}");
    world.context.close();
}

#[test]
fn a_failed_feature_sent_back_has_its_copy_made_before_it_is_told() {
    let world = world();
    *world.context.copies.broken.borrow_mut() = Some("add".to_owned());
    world.open_feature().unwrap_err();
    *world.context.copies.broken.borrow_mut() = None;
    world
        .context
        .ledger
        .borrow_mut()
        .reopen_task(world.project.id, 1, "human", "Try again")
        .unwrap();
    world.pass();
    let copy = world.feature_copy(1).unwrap();
    assert!(copy.made_at.is_some(), "{copy:?}");
    assert_eq!(world.state(1), "working", "{}", world.thread(1));
    world.context.close();
}

#[test]
fn a_second_feature_handed_to_a_lead_at_its_window_has_its_copy_made_before_its_brief() {
    let world = world();
    let (lead, first) = world.hand();
    world.pass();
    world.context.adapter.answer(&lead, "Taken.");
    world.pass();
    assert_eq!(world.opened_in(&lead).len(), 1);
    let second = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                to: Some(lead.clone()),
                handed: true,
                body: "Build the rest".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    assert_ne!(first, second);
    world.pass();
    world.pass();
    let messages = world.context.task(world.project.id, second).messages;
    assert!(
        matches!(messages[0].state.as_str(), "delivered" | "read"),
        "{messages:?}"
    );
    let folder = world.feature_copy(second).unwrap().folder.unwrap();
    let given = world.given(&lead).join("\n");
    assert!(
        given.contains(&format!("T-{second}'s folder is {folder}, ")),
        "{given}"
    );
    assert!(world.feature_copy(second).unwrap().made_at.is_some());
    assert_eq!(world.opened_in(&lead).len(), 1, "the same window");
    world.context.close();
}

impl World {
    fn change(&self, number: i64) -> Option<cf_ledger::FeatureChange> {
        let (dispatcher, project) = (Rc::clone(&self.context.dispatcher), self.project.id);
        self.context
            .run(async move { dispatcher.feature_change(project, number).await })
            .unwrap()
    }

    /// `cf task done` of the chief's feature, as the daemon records it, and its result.
    fn finished(&self, number: i64) -> String {
        let change = self.change(number);
        let chief = self.context.id(self.project.id, "chief");
        self.context
            .ledger
            .borrow_mut()
            .record_feature_result_by(self.project.id, number, chief, "Built.", change.as_ref())
            .unwrap();
        self.thread(number)
    }
}

/// A feature of two files and three lines on its own branch: its number and folder.
fn a_built_feature(world: &World) -> (i64, PathBuf) {
    let number = world.open_feature().unwrap().number;
    let folder = PathBuf::from(world.feature_copy(number).unwrap().folder.unwrap());
    write(&folder, "one.txt", "a\nb\n");
    write(&folder, "two.txt", "c\n");
    commit(&folder, "the feature");
    (number, folder)
}

#[test]
fn a_features_result_counts_its_change_against_the_projects_branch() {
    let world = world();
    let (number, folder) = a_built_feature(&world);
    // The project moved on, and the feature took that in: it is not the feature's change.
    write(&world.repo, "elsewhere.txt", "1\n2\n3\n4\n");
    commit(&world.repo, "on main");
    git(&folder, &["merge", "-q", "--no-edit", "main"]);
    // And moved on again since: nor is that.
    write(&world.repo, "later.txt", "5\n");
    commit(&world.repo, "on main again");
    let result = world.finished(number);
    let said = format!(
        "Changed: on cf/T-{number} in {}: 2 files, 3 lines added, 0 removed, against main.\n",
        folder.display()
    );
    assert!(result.contains(&said), "{result}");
    world.context.close();
}

#[test]
fn a_landed_features_result_counts_against_what_the_project_was_before_its_first_landing() {
    let world = world();
    let (number, folder) = a_built_feature(&world);
    let was = head(&world.repo);
    git(&world.repo, &["merge", "-q", "--ff-only", &head(&folder)]);
    cf_ledger::testing::put_landed_from(
        &world.context.ledger.borrow(),
        world.project.id,
        number,
        &head(&folder),
        "main",
        &was,
    );
    // A second landing: the count is still against what was before the first.
    write(&folder, "three.txt", "d\n");
    commit(&folder, "a fix");
    let between = head(&world.repo);
    git(&world.repo, &["merge", "-q", "--ff-only", &head(&folder)]);
    cf_ledger::testing::put_landed_from(
        &world.context.ledger.borrow(),
        world.project.id,
        number,
        &head(&folder),
        "main",
        &between,
    );
    let result = world.finished(number);
    assert!(
        result.contains("3 files, 4 lines added, 0 removed, against what the project's branch was before the feature first landed."),
        "{result}"
    );
    world.context.close();
}

#[test]
fn where_the_projects_branch_cannot_be_read_the_count_is_from_where_the_feature_began() {
    let world = world();
    let (number, _) = a_built_feature(&world);
    git(&world.repo, &["checkout", "-q", "--detach"]);
    let result = world.finished(number);
    assert!(
        result.contains("2 files, 3 lines added, 0 removed, against the commit the feature began at (the project's branch could not be read)."),
        "{result}"
    );
    world.context.close();
}

impl World {
    /// What the window of `handle` was given, as its record holds it, oldest first.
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

    /// A follow-up of task `number`, from the chief.
    fn after(&self, number: i64) -> i64 {
        self.context
            .create_task(
                self.project.id,
                NewTask {
                    from: "chief".to_owned(),
                    after: Some(number),
                    body: "And more".to_owned(),
                    ..NewTask::default()
                },
            )
            .task
            .number
    }
}

/// A repository with a file git does not track, which every copy is carried.
fn carrying_world() -> World {
    world_of("claude-code", |repo| {
        write(repo, "CLAUDE.md", "rules\n");
    })
}

#[test]
fn the_first_delivery_into_a_copy_names_its_folder_branch_and_carried_files_and_no_later_one() {
    let world = carrying_world().on();
    world.context.host.exits_showing(Some(0), None, None);
    let number = world.add("worker", &[]);
    world.pass();
    let folder = world.folder(number);
    let handle = world.session(number);
    let said = format!(
        "Your window works in {}, a copy of the project's code on branch cf/T-{number}. What was not committed in the project's folder is not in it.\nCarried into it from the project's folder, and not to be committed: CLAUDE.md.\n\nDo the work",
        folder.display()
    );
    let given = world.given(&handle);
    assert!(given[0].contains(&said), "{given:?}");
    world.context.adapter.answer(&handle, "Done");
    world.pass();
    world.context.accept_if_done(world.project.id, number);
    let follow_up = world.after(number);
    world.pass();
    let given = world.given(&handle);
    let brief = given
        .iter()
        .find(|text| text.contains(&format!("T-{follow_up} ")) && text.contains("And more"))
        .unwrap_or_else(|| panic!("no follow-up in {given:?}"));
    assert!(!brief.contains("Your window works in"), "{brief}");
    world.context.close();
}

#[test]
fn a_handed_features_first_delivery_names_its_folder_where_the_lead_changes_its_code() {
    let world = carrying_world();
    let (lead, number) = world.hand();
    world.pass();
    let folder = world.feature_copy(number).unwrap().folder.unwrap();
    let said = format!(
        "T-{number}'s folder is {folder}, a copy of the project's code on branch cf/T-{number}: change its code there, by that path, never in the project's folder. What was not committed in the project's folder is not in it.\nCarried into it from the project's folder, and not to be committed: CLAUDE.md.\n\nBuild the pages"
    );
    let given = world.given(&lead);
    assert!(given[0].contains(&said), "{given:?}");
    // A second handed to the same window names its own.
    world.context.adapter.answer(&lead, "Taken.");
    world.pass();
    let second = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                to: Some(lead.clone()),
                handed: true,
                body: "Build the rest".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    world.pass();
    let given = world.given(&lead);
    assert!(
        given
            .iter()
            .any(|text| text.contains(&format!("T-{second}'s folder is "))),
        "{given:?}"
    );
    world.context.close();
}

#[test]
fn a_leads_worker_is_told_who_gave_the_task_and_nothing_of_a_copy() {
    let world = world();
    let (lead, feature) = world.hand();
    world.pass();
    let number = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: lead.clone(),
                feature: Some(feature),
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
    let prepared = world.prepared(&handle);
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
    world.context.host.exits_showing(Some(0), None, None);
    let check = |handle: &str| {
        let prepared = world.prepared(handle);
        let text = prepared["instructions"].as_str().unwrap();
        assert!(text.contains(&format!("@{lead} gave this task")), "{text}");
        assert!(
            !text.contains("never push or merge unless the brief says"),
            "{text}"
        );
    };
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
        .accept_task(world.project.id, number, &lead, None)
        .unwrap();
    world.pass();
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
    world.context.close();
}

#[test]
fn a_leads_integrator_in_the_feature_copy_is_not_told_it_is_the_tasks_copy() {
    let world = world();
    let (lead, feature) = world.hand();
    world.pass();
    let number = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: lead.clone(),
                feature: Some(feature),
                pool: Some("integrator".to_owned()),
                tier: Some("standard".to_owned()),
                body: "Prepare the landing".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    let handle = world.session(number);
    let prepared = world.prepared(&handle);
    let text = prepared["instructions"].as_str().unwrap();
    assert!(text.contains(&format!("@{lead} gave this task")), "{text}");
    assert!(
        !text.contains("never push or merge unless the brief says"),
        "{text}"
    );
    world.context.close();
}

#[test]
fn a_window_in_the_projects_folder_is_told_of_no_copy() {
    let world = carrying_world();
    let number = world.add("worker", &[]);
    world.pass();
    let given = world.given(&world.session(number));
    assert!(!given[0].contains("a copy of the project"), "{given:?}");
    world.context.close();
}

#[test]
fn a_fresh_window_in_a_copy_is_given_the_brief_as_it_was_first_said_and_the_paste_is_known() {
    let world = carrying_world().on();
    world.context.host.exits_showing(Some(0), None, None);
    let number = world.add("worker", &[]);
    world.pass();
    let handle = world.session(number);
    world.context.adapter.answer(&handle, "Done");
    world.pass();
    // Its window goes, and its harness holds nothing of the conversation.
    world.context.adapter.holds_nothing(&handle);
    world.context.exit(&handle);
    world.pass();
    world
        .context
        .ledger
        .borrow_mut()
        .reopen_task(world.project.id, number, "chief", "Once more")
        .unwrap();
    world.pass();
    world.pass();
    let given = world.given(&handle);
    let first = given.first().expect("something given");
    assert!(first.contains("Your window works in "), "{given:?}");
    assert!(first.contains("Once more"), "{given:?}");
    let messages = world.context.task(world.project.id, number).messages;
    let again = messages
        .iter()
        .find(|message| message.body.contains("Once more"))
        .unwrap();
    assert!(
        again.state == "delivered" || again.state == "read",
        "{messages:?}"
    );
    world.context.close();
}

#[test]
fn on_every_harness_the_windows_of_an_opened_feature_open_in_its_copy_or_one_from_it() {
    for harness in all() {
        let world = world_of(harness, |repo| write(repo, "CLAUDE.md", "rules\n"));
        let number = world.open_feature().unwrap().number;
        let folder = PathBuf::from(world.feature_copy(number).unwrap().folder.unwrap());
        write(&folder, "feature.txt", "x\n");
        commit(&folder, "on the feature");
        let add = |pool: &str| {
            let number = world
                .context
                .create_task(
                    world.project.id,
                    NewTask {
                        from: "chief".to_owned(),
                        pool: Some(pool.to_owned()),
                        tier: Some("standard".to_owned()),
                        feature: Some(number),
                        body: "Do the work".to_owned(),
                        ..NewTask::default()
                    },
                )
                .task
                .number;
            world.pass();
            number
        };
        // The integrator and the reviewer in the feature's own folder; the worker in a copy
        // of its own, started from the feature's head.
        let (integrator, reviewer, worker) = (add("integrator"), add("reviewer"), add("worker"));
        for number in [integrator, reviewer] {
            assert_eq!(world.folder(number), folder, "{harness}");
        }
        let theirs = world.folder(worker);
        assert_ne!(theirs, folder, "{harness}");
        assert_eq!(head(&theirs), head(&folder), "{harness}");
        assert_eq!(
            world.prepared(&world.session(worker))["directory"],
            json!(theirs.to_string_lossy()),
            "{harness}"
        );
        // What each window was given, on its command line or typed in once up, names the
        // folder it works in and the branch that folder is on.
        for (number, folder, on) in [
            (integrator, folder.clone(), format!("cf/T-{number}")),
            (worker, theirs.clone(), format!("cf/T-{worker}")),
        ] {
            let handle = world.session(number);
            let sent = world.prepared(&handle)["message"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| world.given(&handle).join("\n"));
            let said = format!(
                "Your window works in {}, a copy of the project's code on branch {on}. ",
                folder.display()
            );
            assert!(sent.contains(&said), "{harness}: {said:?} not in {sent}");
        }
        world.context.close();
    }
}

#[test]
fn a_renamed_file_counts_as_one_file_as_git_counts_it() {
    let world = world();
    let feature = world.open_feature().unwrap().number;
    let folder = PathBuf::from(world.feature_copy(feature).unwrap().folder.unwrap());
    git(&folder, &["mv", "README.md", "guide.md"]);
    commit(&folder, "Move the guide");
    let change = world.change(feature).unwrap();
    assert_eq!((change.files, change.added, change.removed), (1, 0, 0));
    world.context.close();
}

#[test]
fn a_tag_of_the_branchs_name_does_not_hide_the_projects_branch_from_the_count() {
    let world = world();
    let (feature, folder) = a_built_feature(&world);
    write(&world.repo, "elsewhere.txt", "main only\n");
    commit(&world.repo, "Main moved");
    git(&folder, &["merge", "-q", "--no-edit", "main"]);
    // At another commit than the branch of its name, which the short name would read.
    git(&world.repo, &["tag", "main", "main~1"]);
    let change = world.change(feature).unwrap();
    assert_eq!(
        (change.files, change.added, change.removed),
        (2, 3, 0),
        "{change:?}"
    );
    assert_eq!(change.against, "main");
    world.context.close();
}

impl World {
    /// `cf feature open` by the chief with `title`, as the daemon asks the engine.
    fn open_titled(&self, title: &str) -> Result<cf_ledger::TaskView, cf_base::refusal::Refusal> {
        let (dispatcher, project) = (Rc::clone(&self.context.dispatcher), self.project.id);
        let feature = cf_ledger::NewFeature {
            owner: "chief".to_owned(),
            requester: "chief".to_owned(),
            title: Some(title.to_owned()),
            brief: "Build the feature".to_owned(),
            ..cf_ledger::NewFeature::default()
        };
        self.context
            .run(async move { dispatcher.open_feature(project, feature).await })
            .map_err(|failed| failed.refusal())
    }

    /// The folder the project's copies would be kept in: its id and six hex.
    fn copies_of_project(&self) -> PathBuf {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(format!(
            "{}\n{}",
            self.project.directory, self.project.created_at
        ));
        self.root.join(format!(
            "{}-{:02x}{:02x}{:02x}",
            self.project.id, hash[0], hash[1], hash[2]
        ))
    }

    fn nothing_was_written(&self) {
        for table in ["task", "feature", "copy"] {
            assert_eq!(
                self.rows(&format!("SELECT COUNT(*) FROM {table}")),
                0,
                "{table}"
            );
        }
    }
}

#[test]
fn an_opening_with_a_blank_title_writes_nothing_and_makes_no_folder() {
    let world = world();
    let refused = world.open_titled(" ").unwrap_err();
    assert_eq!(refused.code, "invalid-text", "{}", refused.message);
    world.nothing_was_written();
    assert!(!world.root.exists(), "no folder was made");
    world.context.close();
}

#[test]
fn an_opening_where_the_projects_copies_would_go_into_a_file_writes_nothing() {
    let world = world();
    let place = world.copies_of_project();
    std::fs::create_dir_all(&world.root).unwrap();
    std::fs::write(&place, "existing file").unwrap();
    let refused = world.open_feature().unwrap_err();
    assert_eq!((refused.code, refused.status), ("copy-failed", 409));
    assert!(
        refused.message.starts_with("no feature was opened: "),
        "{}",
        refused.message
    );
    world.nothing_was_written();
    assert_eq!(std::fs::read_to_string(&place).unwrap(), "existing file");
    // The next feature takes the first number.
    std::fs::remove_file(&place).unwrap();
    assert_eq!(world.open_feature().unwrap().number, 1);
    world.context.close();
}

#[test]
fn an_opening_where_a_branch_is_in_the_way_of_every_feature_branch_writes_nothing() {
    let world = world();
    git(&world.repo, &["branch", "cf"]);
    let refused = world.open_feature().unwrap_err();
    assert_eq!((refused.code, refused.status), ("copy-failed", 409));
    world.nothing_was_written();
    world.context.close();
}

#[test]
fn no_task_under_a_feature_whose_making_was_cut_makes_its_copy_whatever_its_role() {
    for role in ["integrator", "reviewer", "worker"] {
        let world = world();
        let feature = world.unmade_feature();
        let child = world.under(role, feature, &[]);
        world.pass();
        assert_eq!(world.state(child), "failed", "{role}");
        let told = world.told_chief();
        assert!(
            told.contains("its copy could not be made ready: the copy it starts from is not made"),
            "{role}: {told}"
        );
        assert!(world.opened_in(&world.session(child)).is_empty(), "{role}");
        assert!(
            world.feature_copy(feature).unwrap().named_at.is_none(),
            "{role}"
        );
        assert_eq!(
            git(&world.repo, &["branch", "--list", "cf/*"]),
            "",
            "{role}"
        );
        world.context.close();
    }
}

#[test]
fn a_child_of_a_handed_feature_waits_for_its_copy_which_only_its_brief_makes() {
    let world = world();
    let (lead, _) = world.hand();
    world.pass();
    world.context.adapter.answer(&lead, "Taken.");
    world.pass();
    let need = world.add("worker", &[]);
    let parent = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                to: Some(lead.clone()),
                handed: true,
                needs: vec![u64::try_from(need).unwrap()],
                body: "Hand after the other work".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    let child = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: lead.clone(),
                feature: Some(parent),
                pool: Some("reviewer".to_owned()),
                tier: Some("standard".to_owned()),
                body: "Test the feature".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    let waiting = world.context.task(world.project.id, child).task;
    assert_eq!(
        (waiting.state.as_str(), waiting.assignee.as_deref()),
        ("open", None)
    );
    assert_eq!(waiting.awaits_copy, Some(parent));
    assert!(world.feature_copy(parent).unwrap().named_at.is_none());
    // The need is accepted: the brief is given, its copy made, and the child goes.
    world.context.adapter.answer(&world.session(need), "Done");
    world.pass();
    world.context.accept_if_done(world.project.id, need);
    world.pass();
    world.pass();
    assert!(world.feature_copy(parent).unwrap().made_at.is_some());
    let gone = world.context.task(world.project.id, child).task;
    assert_eq!(gone.awaits_copy, None);
    assert_eq!(
        world.folder(child),
        PathBuf::from(world.feature_copy(parent).unwrap().folder.unwrap())
    );
    world.context.close();
}

#[test]
fn a_child_of_a_handed_feature_whose_making_failed_fails_its_launch() {
    let world = world();
    let (lead, parent) = world.hand();
    let child = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: lead,
                feature: Some(parent),
                pool: Some("reviewer".to_owned()),
                tier: Some("standard".to_owned()),
                body: "Test the feature".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    *world.context.copies.broken.borrow_mut() = Some("add".to_owned());
    world.pass();
    world.pass();
    assert_eq!(world.state(parent), "failed");
    assert_eq!(world.state(child), "failed", "{}", world.thread(child));
    assert!(
        world
            .thread(child)
            .contains("the copy it starts from is not made"),
        "{}",
        world.thread(child)
    );
    assert!(world.opened_in(&world.session(child)).is_empty());
    world.context.close();
}

#[test]
fn a_window_opened_in_a_features_folder_on_another_branch_is_told_which_it_is_on() {
    let world = carrying_world();
    let feature = world.open_feature().unwrap().number;
    let folder = PathBuf::from(world.feature_copy(feature).unwrap().folder.unwrap());
    git(&folder, &["switch", "-q", "-c", "investigation"]);
    let child = world.under("integrator", feature, &[]);
    world.pass();
    assert_eq!(
        branch(&world.folder(child)),
        "investigation",
        "work is kept"
    );
    let given = world.given(&world.session(child)).join("\n");
    let said = format!(
        "a copy of the project's code on branch investigation. What was not committed in the project's folder is not in it.\nThe folder is on investigation; the feature lands its own branch cf/T-{feature}."
    );
    assert!(given.contains(&said), "{given}");
    let state = &world.context.task(world.project.id, child).messages[0].state;
    assert!(state == "delivered" || state == "read", "{state}");
    world.context.close();
}

#[test]
fn a_window_opened_again_in_a_features_folder_on_another_branch_is_told_in_one_line() {
    let world = world();
    world.context.host.exits_showing(Some(0), None, None);
    let feature = world.open_feature().unwrap().number;
    let folder = PathBuf::from(world.feature_copy(feature).unwrap().folder.unwrap());
    let child = world.under("integrator", feature, &[]);
    world.pass();
    let handle = world.session(child);
    world.context.adapter.answer(&handle, "Done");
    world.pass();
    world.context.exit(&handle);
    world.pass();
    git(&folder, &["switch", "-q", "--detach"]);
    world
        .context
        .ledger
        .borrow_mut()
        .reopen_task(world.project.id, child, "chief", "Once more")
        .unwrap();
    world.pass();
    let given = world.given(&handle);
    let again = given
        .iter()
        .find(|text| text.contains("Once more"))
        .unwrap_or_else(|| panic!("{given:?}"));
    let said = format!(
        "The folder is on no branch (a detached HEAD); the feature lands its own branch cf/T-{feature}."
    );
    assert!(again.contains(&said), "{again}");
    assert!(!again.contains("Your window works in"), "{again}");
    world.context.close();
}

#[test]
fn a_handed_brief_names_the_branch_the_features_folder_is_on() {
    let world = world();
    let (lead, number) = world.hand();
    world.pass();
    let folder = PathBuf::from(world.feature_copy(number).unwrap().folder.unwrap());
    world.context.adapter.answer(&lead, "Taken.");
    world.pass();
    git(&folder, &["switch", "-q", "-c", "aside"]);
    let id = world.context.id(world.project.id, &lead);
    world
        .context
        .ledger
        .borrow_mut()
        .record_result_by(world.project.id, number, id, "Built.")
        .unwrap();
    world.pass();
    world
        .context
        .ledger
        .borrow_mut()
        .reopen_task(world.project.id, number, "chief", "Once more")
        .unwrap();
    world.pass();
    let given = world.given(&lead);
    let again = given
        .iter()
        .find(|text| text.contains("Once more"))
        .unwrap_or_else(|| panic!("{given:?}"));
    let said = format!("The folder is on aside; the feature lands its own branch cf/T-{number}.");
    assert!(again.contains(&said), "{again}");
    world.context.close();
}

#[test]
fn no_writer_starts_from_the_branch_of_a_feature_cut_half_way_through_its_making() {
    let world = world();
    let feature = world.unmade_feature();
    let copy = world.feature_copy(feature).unwrap().id;
    // Cut after git made the branch and its worktree, before the copy was written as made.
    let folder = world.root.join("1-aaaaaa").join(format!("T-{feature}"));
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    let name = format!("cf/T-{feature}");
    let base = head(&world.repo);
    world
        .context
        .ledger
        .borrow_mut()
        .copy_named(
            copy,
            &cf_ledger::Named {
                folder: folder.to_string_lossy().into_owned(),
                branch: name.clone(),
                base: base.clone(),
            },
        )
        .unwrap();
    git(
        &world.repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            &name,
            &folder.to_string_lossy(),
            &base,
        ],
    );
    for role in ["worker", "integrator"] {
        let child = world.under(role, feature, &[]);
        world.pass();
        assert_eq!(
            world.state(child),
            "failed",
            "{role}: {}",
            world.thread(child)
        );
        assert!(world.opened_in(&world.session(child)).is_empty(), "{role}");
    }
    assert!(world.feature_copy(feature).unwrap().made_at.is_none());
    world.context.close();
}

#[test]
fn a_task_given_by_name_or_to_its_owner_under_a_handed_feature_waits_for_its_copy_like_any_child() {
    let world = world();
    let (lead, _) = world.hand();
    world.pass();
    world.context.adapter.answer(&lead, "Taken.");
    world.pass();
    let need = world.add("worker", &[]);
    let own_need = world.add("reviewer", &[]);
    world.pass();
    let parent = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                to: Some(lead.clone()),
                handed: true,
                needs: vec![u64::try_from(need).unwrap()],
                body: "After the build".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    // Named for its owner, needing another task; and named with no need at all.
    let given = |needs: Vec<u64>| {
        world
            .context
            .create_task(
                world.project.id,
                NewTask {
                    from: lead.clone(),
                    to: Some(lead.clone()),
                    feature: Some(parent),
                    needs,
                    body: "Use the review to plan this feature".to_owned(),
                    ..NewTask::default()
                },
            )
            .task
            .number
    };
    let (with_need, with_none) = (given(vec![u64::try_from(own_need).unwrap()]), given(vec![]));
    world.pass();
    for child in [with_need, with_none] {
        let task = world.context.task(world.project.id, child).task;
        assert_eq!(task.awaits_copy, Some(parent), "T-{child}");
        assert_eq!(task.state, "open", "T-{child}");
    }
    world
        .context
        .adapter
        .answer(&world.session(own_need), "Reviewed.");
    world.pass();
    world.context.accept_if_done(world.project.id, own_need);
    world.pass();
    assert!(world.feature_copy(parent).unwrap().made_at.is_none());
    assert_eq!(world.state(with_need), "open");
    assert!(!world
        .given(&lead)
        .iter()
        .any(|text| text.contains("Use the review to plan this feature")));
    // The feature's brief makes its copy; then they go.
    world.context.adapter.answer(&world.session(need), "Done");
    world.pass();
    world.context.accept_if_done(world.project.id, need);
    world.pass();
    world.pass();
    assert!(world.feature_copy(parent).unwrap().made_at.is_some());
    for child in [with_need, with_none] {
        assert_ne!(world.state(child), "open", "T-{child}");
    }
    world.context.close();
}

#[test]
fn a_child_of_a_cut_feature_fails_its_launch_wherever_it_is_placed() {
    let world = world();
    let other = world.feature();
    let cut = world.unmade_feature();
    let child = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                feature: Some(cut),
                of: Some(other),
                pool: Some("reviewer".to_owned()),
                tier: Some("standard".to_owned()),
                body: "Compare the other feature's work".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    assert_eq!(world.state(child), "failed", "{}", world.thread(child));
    assert!(
        world
            .thread(child)
            .contains("the copy it starts from is not made"),
        "{}",
        world.thread(child)
    );
    assert!(world.opened_in(&world.session(child)).is_empty());
    assert!(world.feature_copy(cut).unwrap().named_at.is_none());
    world.context.close();
}

#[test]
fn a_branch_with_refs_below_its_name_is_taken_for_an_opened_feature() {
    let world = world();
    git(&world.repo, &["branch", "cf/T-1/topic"]);
    // The preflight lets it through: the allocator takes the next free name.
    let opened = world.open_feature().unwrap();
    assert_eq!(opened.number, 1);
    let copy = world.feature_copy(1).unwrap();
    assert_eq!(copy.branch.as_deref(), Some("cf/T-1-2"));
    assert!(copy.made_at.is_some());
    assert_eq!(world.rows("SELECT COUNT(*) FROM task"), 1);
    assert_eq!(
        git(&world.repo, &["branch", "--list", "cf/T-1/topic"]).trim_start_matches(['*', '+', ' ']),
        "cf/T-1/topic"
    );
    world.context.close();
}

#[test]
fn a_branch_with_refs_below_its_name_is_taken_for_a_handed_features_and_a_tasks_copy() {
    let world = world();
    git(&world.repo, &["branch", "cf/T-1/topic"]);
    let (_, feature) = world.hand();
    let worker = world.under("worker", feature, &[]);
    git(&world.repo, &["branch", &format!("cf/T-{worker}/topic")]);
    world.pass();
    world.pass();
    assert_eq!(world.state(feature), "working", "{}", world.thread(feature));
    assert_eq!(
        world.feature_copy(feature).unwrap().branch.as_deref(),
        Some("cf/T-1-2")
    );
    assert_eq!(branch(&world.folder(worker)), format!("cf/T-{worker}-2"));
    world.context.close();
}

#[test]
fn a_reader_of_no_feature_given_a_cut_features_copy_does_not_make_it() {
    let world = world();
    let cut = world.unmade_feature();
    let reader = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                of: Some(cut),
                pool: Some("reviewer".to_owned()),
                tier: Some("standard".to_owned()),
                body: "Read what is there".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    assert_eq!(world.state(reader), "failed", "{}", world.thread(reader));
    assert!(world.opened_in(&world.session(reader)).is_empty());
    assert!(world.feature_copy(cut).unwrap().named_at.is_none());
    world.context.close();
}
