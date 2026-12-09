//! A kept copy's look and the person's Remove, and a cancelled copy's build folders freed (leads
//! step 24a, `[LEAD-38]`: D1a's C08). Real git, on repositories made in temporary folders, and
//! the engine's own fakes for the harnesses. Each refusal leaves every byte of the copy as it
//! was; whether a copy was removed is asked of git; no branch is ever deleted. Held to no trace:
//! Node made no copy.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cf_engine::seams::EngineError;
use cf_engine::testing::{commit, git, git_in, repository, write, Context, Made};
use cf_ledger::testing::switch_copies;
use cf_ledger::{CopyRow, NewTask, ProjectView};
use cf_proto::agents::Harness;
use cf_proto::copies::{CopyLook, CopyRemoved};
use serde_json::json;
use tempfile::TempDir;

struct World {
    context: Context,
    project: ProjectView,
    repo: PathBuf,
    _dir: TempDir,
}

fn world_of(prepare: impl FnOnce(&Path)) -> World {
    let context = Context::made(Made {
        harnesses: Harness::ALL.into_iter().map(Harness::kind).collect(),
        ..Made::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let repo = repository(dir.path(), "app");
    write(
        &repo,
        ".gitignore",
        "node_modules/\n*.log\ntarget/\ndist/\nlinked\nkept/\n",
    );
    commit(&repo, "ignores");
    prepare(&repo);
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
    switch_copies(&context.ledger.borrow(), project.id, true);
    World {
        context,
        project,
        repo,
        _dir: dir,
    }
}

fn world() -> World {
    world_of(|_| {})
}

/// Every file of a folder, git's own too, with its bytes; a link as where it leads.
fn bytes(folder: &Path) -> BTreeMap<String, Vec<u8>> {
    fn under(top: &Path, at: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let name = path
                .strip_prefix(top)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let meta = path.symlink_metadata().unwrap();
            if meta.file_type().is_symlink() {
                let to = std::fs::read_link(&path).unwrap();
                found.insert(name, to.to_string_lossy().as_bytes().to_vec());
            } else if meta.is_dir() {
                found.insert(format!("{name}/"), Vec::new());
                under(top, &path, found);
            } else {
                found.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    under(folder, folder, &mut found);
    found
}

/// The copy's folder and what git keeps of it in the project's repository.
fn whole(world: &World, folder: &Path) -> (BTreeMap<String, Vec<u8>>, String, String) {
    (
        bytes(folder),
        git(&world.repo, &["worktree", "list", "--porcelain"]),
        git(&world.repo, &["for-each-ref"]),
    )
}

impl World {
    fn pass(&self) {
        for _ in 0..3 {
            self.context.pass().unwrap();
            self.context.settle();
        }
    }

    fn add(&self, pool: &str, after: Option<i64>) -> i64 {
        self.context
            .create_task(
                self.project.id,
                NewTask {
                    from: "chief".to_owned(),
                    pool: after.is_none().then(|| pool.to_owned()),
                    tier: after.is_none().then(|| "standard".to_owned()),
                    after,
                    body: "Do the work".to_owned(),
                    ..NewTask::default()
                },
            )
            .task
            .number
    }

    fn session(&self, number: i64) -> String {
        self.context
            .task(self.project.id, number)
            .task
            .assignee
            .unwrap_or_else(|| panic!("T-{number} has no window"))
    }

    fn copy_of(&self, number: i64) -> CopyRow {
        let ledger = self.context.ledger.borrow();
        let task = ledger.task(self.project.id, number).unwrap().unwrap().task;
        ledger
            .copies(self.project.id)
            .unwrap()
            .into_iter()
            .rfind(|row| row.task_number == task.number)
            .unwrap()
    }

    fn state(&self, number: i64) -> String {
        self.context.task(self.project.id, number).task.state
    }

    /// A worker's task whose window works in a copy of its own: its number, its copy, its
    /// folder.
    fn working(&self) -> (i64, CopyRow, PathBuf) {
        let number = self.add("worker", None);
        self.pass();
        let copy = self.copy_of(number);
        let folder = PathBuf::from(copy.folder.clone().unwrap());
        assert!(folder.is_dir(), "made: {folder:?}");
        (number, copy, folder)
    }

    /// A worker's task done with a commit in its copy and accepted: its number, its copy, its
    /// folder. Its window is gone.
    fn accepted(&self) -> (i64, CopyRow, PathBuf) {
        self.context.host.exits_showing(Some(0), None, None);
        let (number, copy, folder) = self.working();
        let work = format!("work-{number}.txt");
        write(&folder, &work, "done\n");
        git(&folder, &["add", "--", &work]);
        git(&folder, &["commit", "-qm", "work"]);
        let handle = self.session(number);
        self.context.adapter.answer(&handle, "Done");
        self.pass();
        self.context.accept_if_done(self.project.id, number);
        self.pass();
        assert_eq!(self.state(number), "accepted");
        self.end_window(&handle);
        (number, copy, folder)
    }

    /// The window of `handle` ends, its session with it.
    fn end_window(&self, handle: &str) {
        let (dispatcher, project, handle) = (
            Rc::clone(&self.context.dispatcher),
            self.project.id,
            handle.to_owned(),
        );
        let _ = self
            .context
            .run(async move { dispatcher.end_session(project, &handle).await });
        self.pass();
    }

    fn look(&self, copy: i64) -> Result<CopyLook, EngineError> {
        let (dispatcher, project) = (Rc::clone(&self.context.dispatcher), self.project.id);
        self.context
            .run(async move { dispatcher.copy_look(project, copy).await })
    }

    fn remove(&self, copy: i64) -> Result<CopyRemoved, EngineError> {
        let (dispatcher, project) = (Rc::clone(&self.context.dispatcher), self.project.id);
        let removed = self
            .context
            .run(async move { dispatcher.copy_remove(project, copy).await });
        self.context.settle();
        removed
    }

    fn busy(&self, copy: i64) -> Option<String> {
        self.context.ledger.borrow().copy(copy).unwrap().busy
    }

    fn removed_at(&self, copy: i64) -> Option<String> {
        self.context.ledger.borrow().copy(copy).unwrap().removed_at
    }

    fn told_human(&self) -> Vec<String> {
        let human = self.context.id(self.project.id, "human");
        self.context
            .inbox(human)
            .into_iter()
            .map(|message| message.body)
            .collect()
    }
}

fn refused<T: std::fmt::Debug>(result: Result<T, EngineError>) -> (String, String) {
    match result {
        Err(error) => {
            let refusal = error.refusal();
            (refusal.code.to_owned(), refusal.message)
        }
        Ok(answer) => panic!("not refused: {answer:?}"),
    }
}

fn kinds(look: &CopyLook) -> Vec<&str> {
    look.because
        .iter()
        .map(|because| because.kind.as_str())
        .collect()
}

#[test]
fn a_copy_done_with_is_removed_its_ignored_folder_with_it_and_its_branch_stays() {
    let world = world();
    let (number, copy, folder) = world.accepted();
    // A thousand files of an ignored folder, and an ignored file.
    for n in 0..1000 {
        write(&folder, &format!("node_modules/pkg/f{n}.js"), "x\n");
    }
    write(&folder, "build.log", "log\n");
    let look = world.look(copy.id).unwrap();
    assert!(look.removable, "{:?}", look.because);
    assert!(look.there && look.registered && look.on_branch && !look.locked);
    assert!(!look.gone);
    let ignored = look.ignored.clone().unwrap();
    assert_eq!(ignored.count, 2, "a folder as one line: {ignored:?}");
    assert_eq!(ignored.first, ["build.log", "node_modules/"]);
    assert_eq!(look.uncommitted, None);
    assert_eq!(look.target.as_ref().unwrap().name, "main");
    assert_eq!(look.not_in, Some(0), "its accept brought its commit in");
    let branch = copy.branch.clone().unwrap();
    let at = git(&world.repo, &["rev-parse", &format!("refs/heads/{branch}")]);
    let removed = world.remove(copy.id).unwrap();
    assert!(!removed.gone);
    assert_eq!(removed.left, None);
    assert!(removed.copy.removed_at.is_some());
    assert!(!folder.exists(), "{folder:?} went");
    assert_eq!(
        git(&world.repo, &["rev-parse", &format!("refs/heads/{branch}")]),
        at,
        "its branch stays where it was"
    );
    assert!(!git(&world.repo, &["worktree", "list", "--porcelain"])
        .contains(&folder.to_string_lossy().into_owned()));
    assert!(world.removed_at(copy.id).is_some());
    assert_eq!(world.busy(copy.id), None);
    // Again: removed already, and nothing read.
    let asked = world.context.copies.asked.borrow().len();
    let (code, words) = refused(world.remove(copy.id));
    assert_eq!(code, "already-removed");
    assert_eq!(
        words,
        format!(
            "T-{number}'s copy was removed already: its branch {branch} is still in the repository"
        )
    );
    assert_eq!(world.context.copies.asked.borrow().len(), asked, "no git");
    // Unforced, and nothing pruned or deleted of a branch.
    for words in world.context.copies.words() {
        let joined = words.join(" ");
        assert!(
            !joined.contains("--force") && !joined.contains(" -f "),
            "{joined}"
        );
        assert!(
            !joined.contains("prune") && !joined.contains("branch -d"),
            "{joined}"
        );
        assert!(!joined.contains("branch -D"), "{joined}");
    }
    world.context.close();
}

#[test]
fn a_follow_up_of_a_removed_copys_task_makes_it_again_on_its_branch() {
    let world = world();
    let (number, copy, folder) = world.accepted();
    let head = git(&folder, &["rev-parse", "HEAD"]);
    world.remove(copy.id).unwrap();
    assert!(!folder.exists());
    let follow = world.add("worker", Some(number));
    world.pass();
    assert_eq!(world.state(follow), "working");
    assert!(folder.is_dir(), "made again at its path");
    assert_eq!(git(&folder, &["rev-parse", "HEAD"]), head);
    assert!(world.removed_at(copy.id).is_none(), "made again");
    world.context.close();
}

#[test]
fn each_refusal_before_the_delete_leaves_every_byte_of_the_copy_as_it_was() {
    let world = world();
    let (number, copy, folder) = world.accepted();
    let branch = copy.branch.clone().unwrap();
    let folder_text = folder.display().to_string();
    let check = |kind: &str, words: &str| {
        let before = whole(&world, &folder);
        let look = world.look(copy.id).unwrap();
        assert!(!look.removable);
        assert!(kinds(&look).contains(&kind), "{:?}", look.because);
        let (code, said) = refused(world.remove(copy.id));
        assert_eq!(code, kind);
        assert_eq!(said, words);
        assert_eq!(
            whole(&world, &folder),
            before,
            "{kind}: every byte as it was"
        );
        assert_eq!(world.busy(copy.id), None, "{kind}: the mark cleared");
        assert!(world.removed_at(copy.id).is_none());
    };
    // 5: on another branch.
    git(&folder, &["checkout", "-q", "-b", "elsewhere"]);
    check(
        "copy-moved",
        &format!("T-{number}'s copy at {folder_text} is not on its branch {branch}, or is not its worktree any more: nothing was removed. Put it back on {branch}, or remove it yourself with git"),
    );
    git(&folder, &["checkout", "-q", &branch]);
    // 6: locked.
    git(&world.repo, &["worktree", "lock", &folder_text]);
    check(
        "worktree-locked",
        &format!("T-{number}'s copy is locked (git worktree lock): unlock it, then remove it. Nothing was removed"),
    );
    git(&world.repo, &["worktree", "unlock", &folder_text]);
    // 7: mid-operation.
    let bisect = PathBuf::from(git(
        &folder,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "BISECT_LOG",
        ],
    ));
    std::fs::write(&bisect, "").unwrap();
    check(
        "copy-mid-operation",
        &format!("T-{number}'s copy is in the middle of a bisect: finish it there, then remove it. Nothing was removed"),
    );
    std::fs::remove_file(&bisect).unwrap();
    // 8: a tracked file changed, and a new one.
    write(&folder, "README.md", "changed\n");
    write(&folder, "notes.txt", "mine\n");
    check(
        "files-not-committed",
        &format!("T-{number}'s copy has work that is not committed (README.md, notes.txt): commit it or delete it in {folder_text}, then remove it. Nothing was removed"),
    );
    let look = world.look(copy.id).unwrap();
    assert_eq!(look.uncommitted.unwrap().first, ["README.md", "notes.txt"]);
    git(&folder, &["checkout", "-q", "--", "README.md"]);
    std::fs::remove_file(folder.join("notes.txt")).unwrap();
    // Then it goes.
    world.remove(copy.id).unwrap();
    assert!(!folder.exists());
    world.context.close();
}

#[test]
fn a_window_open_in_the_copy_refuses_its_remove() {
    let world = world();
    let (number, copy, folder) = world.working();
    let handle = world.session(number);
    // Its task cancelled: none at work, its window not ended yet.
    world
        .context
        .ledger
        .borrow_mut()
        .cancel_task(world.project.id, number, "chief")
        .unwrap();
    let before = whole(&world, &folder);
    let look = world.look(copy.id).unwrap();
    if look.windows.is_empty() {
        // The cancel closed it at once in this kit: open it again by hand.
        let (dispatcher, project, who) = (
            Rc::clone(&world.context.dispatcher),
            world.project.id,
            handle.clone(),
        );
        world
            .context
            .run(async move { dispatcher.open_window(project, &who).await })
            .unwrap();
        world.context.settle();
    }
    let look = world.look(copy.id).unwrap();
    assert_eq!(look.windows, std::slice::from_ref(&handle));
    assert!(kinds(&look).contains(&"window-open"), "{:?}", look.because);
    let (code, words) = refused(world.remove(copy.id));
    assert_eq!(code, "window-open");
    assert_eq!(
        words,
        format!(
            "@{handle} has a window open in T-{number}'s copy: end its session, then remove it"
        )
    );
    assert_eq!(whole(&world, &folder), before);
    world.end_window(&handle);
    world.remove(copy.id).unwrap();
    world.context.close();
}

#[test]
fn the_ledgers_refusals_come_first_and_write_nothing() {
    let world = world();
    let (number, copy, folder) = world.working();
    let before = whole(&world, &folder);
    let look = world.look(copy.id).unwrap();
    assert_eq!(kinds(&look)[0], "copy-in-use");
    assert_eq!(look.copy.at_work, [number]);
    let (code, _) = refused(world.remove(copy.id));
    assert_eq!(code, "copy-in-use");
    assert_eq!(whole(&world, &folder), before);
    let (code, words) = refused(world.look(999));
    assert_eq!(
        (code.as_str(), words.as_str()),
        ("unknown-copy", "no copy 999")
    );
    world.context.close();
}

#[test]
fn a_folder_gone_by_hand_is_only_marked_and_nothing_is_deleted() {
    let world = world();
    let (_, copy, folder) = world.accepted();
    git(
        &world.repo,
        &["worktree", "remove", &folder.to_string_lossy()],
    );
    let look = world.look(copy.id).unwrap();
    assert!(look.gone && !look.there && !look.registered);
    assert!(look.removable);
    assert_eq!(look.ignored, None);
    let removed = world.remove(copy.id).unwrap();
    assert!(removed.gone);
    assert!(world.removed_at(copy.id).is_some());
    world.context.close();
}

#[test]
fn files_a_flag_of_the_index_hides_are_listed_and_go_with_the_copy() {
    let world = world();
    let (_, copy, folder) = world.accepted();
    git(&folder, &["update-index", "--skip-worktree", "README.md"]);
    write(&folder, "README.md", "hidden change\n");
    let look = world.look(copy.id).unwrap();
    assert_eq!(look.flagged.as_ref().unwrap().first, ["README.md"]);
    assert!(look.removable, "{:?}", look.because);
    world.remove(copy.id).unwrap();
    assert!(!folder.exists());
    world.context.close();
}

/// A project whose harness files are carried into each copy: `CLAUDE.md`, `.mcp.json` as a link
/// to a file of the project, and `.codex/` file by file.
#[cfg(unix)]
fn carrying() -> World {
    world_of(|repo| {
        write(repo, "settings.json", "{}\n");
        commit(repo, "settings");
        // Not committed: the copy's checkout lacks them, so they are carried.
        write(repo, "CLAUDE.md", "mine\n");
        std::os::unix::fs::symlink("settings.json", repo.join(".mcp.json")).unwrap();
        write(repo, ".codex/config.toml", "k=1\n");
        write(repo, ".codex/rules.md", "r\n");
    })
}

#[cfg(unix)]
#[test]
fn unchanged_carried_files_and_links_go_and_the_look_counts_them() {
    let world = carrying();
    let (_, copy, folder) = world.accepted();
    let mut carried: Vec<&str> = copy.carried.iter().map(|file| file.path.as_str()).collect();
    carried.sort_unstable();
    assert_eq!(
        carried,
        [
            ".codex/config.toml",
            ".codex/rules.md",
            ".mcp.json",
            "CLAUDE.md"
        ]
    );
    let look = world.look(copy.id).unwrap();
    assert_eq!(look.carried_goes, Some(4), "{look:?}");
    assert!(look.removable, "{:?}", look.because);
    world.remove(copy.id).unwrap();
    assert!(!folder.exists());
    // What the link led to, the project's own, is there.
    assert_eq!(
        std::fs::read_to_string(world.repo.join("settings.json")).unwrap(),
        "{}\n"
    );
    world.context.close();
}

#[cfg(unix)]
#[test]
fn a_carried_folder_is_whole_or_nothing_and_a_changed_carried_file_refuses() {
    let world = carrying();
    let (number, copy, folder) = world.accepted();
    let folder_text = folder.display().to_string();
    // A new file beside the carried folder's files: not carried, so not committed.
    write(&folder, ".codex/new.md", "new\n");
    let before = whole(&world, &folder);
    let (code, words) = refused(world.remove(copy.id));
    assert_eq!(code, "files-not-committed");
    assert!(words.contains(".codex/new.md"), "{words}");
    assert_eq!(whole(&world, &folder), before, "no carried file deleted");
    std::fs::remove_file(folder.join(".codex/new.md")).unwrap();
    // One of its files changed.
    write(&folder, ".codex/rules.md", "changed\n");
    let before = whole(&world, &folder);
    let (code, words) = refused(world.remove(copy.id));
    assert_eq!(code, "carried-changed");
    assert_eq!(
        words,
        format!("T-{number}'s copy has files ConsensFlow carried into it that were changed since (.codex/rules.md): keep what you need of them, delete them in {folder_text}, then remove it. Nothing was removed")
    );
    assert_eq!(whole(&world, &folder), before, "no carried file deleted");
    let look = world.look(copy.id).unwrap();
    assert_eq!(look.carried_changed.unwrap().first, [".codex/rules.md"]);
    assert_eq!(look.carried_goes, Some(3));
    write(&folder, ".codex/rules.md", "r\n");
    // A carried link led elsewhere.
    std::fs::remove_file(folder.join(".mcp.json")).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", folder.join(".mcp.json")).unwrap();
    let before = whole(&world, &folder);
    let (code, words) = refused(world.remove(copy.id));
    assert_eq!(code, "carried-changed");
    assert!(words.contains(".mcp.json"), "{words}");
    assert_eq!(whole(&world, &folder), before);
    world.context.close();
}

#[cfg(unix)]
#[test]
fn a_carried_file_under_a_folder_made_a_link_is_changed() {
    let world = carrying();
    let (_, copy, folder) = world.accepted();
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "config.toml", "k=1\n");
    write(outside.path(), "rules.md", "r\n");
    std::fs::remove_dir_all(folder.join(".codex")).unwrap();
    std::os::unix::fs::symlink(outside.path(), folder.join(".codex")).unwrap();
    let (code, _) = refused(world.remove(copy.id));
    // Git sees a link where the folder was, and its files are not the copy's own.
    assert!(
        code == "carried-changed" || code == "files-not-committed",
        "{code}"
    );
    assert!(outside.path().join("rules.md").exists());
    world.context.close();
}

/// A carried file changed after step 8 and before step 10: the files before it in the step are
/// deleted, it and everything after it stay, and git is never asked (contract 3.3, step 10).
#[cfg(unix)]
#[test]
fn a_carried_file_changed_while_it_is_being_removed_refuses_and_git_is_not_asked() {
    let world = carrying();
    let (number, copy, folder) = world.accepted();
    let at = folder.clone();
    // The status's job, then the probe's: after step 8, before step 10.
    *world.context.copies.before_jobs.borrow_mut() = vec![
        None,
        Some(Box::new(move || write(&at, "CLAUDE.md", "changed\n"))),
    ];
    let listed = git(&world.repo, &["worktree", "list", "--porcelain"]);
    let (code, words) = refused(world.remove(copy.id));
    assert!(world.context.copies.before_jobs.borrow().is_empty());
    assert_eq!(code, "carried-changed");
    assert_eq!(
        words,
        format!("T-{number}'s copy has files ConsensFlow carried into it that were changed while it was being removed (CLAUDE.md). The other carried files, unchanged copies of the project's own, were deleted; nothing else was")
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("CLAUDE.md")).unwrap(),
        "changed\n"
    );
    assert!(!folder.join(".codex/config.toml").exists());
    assert!(folder.join("README.md").exists());
    assert_eq!(
        git(&world.repo, &["worktree", "list", "--porcelain"]),
        listed
    );
    assert!(world.removed_at(copy.id).is_none());
    assert_eq!(world.busy(copy.id), None);
    world.context.close();
}

/// A carried file step 10 cannot delete: the words say the ones before it may be gone and git
/// was not asked, never that nothing was removed (contract 3.4).
#[cfg(unix)]
#[test]
fn a_carried_file_that_cannot_be_deleted_says_what_may_be_gone() {
    use std::os::unix::fs::PermissionsExt;

    let world = carrying();
    let (number, copy, folder) = world.accepted();
    let at = folder.clone();
    // The copy's own folder read only: `.codex/`'s files go, `.mcp.json` cannot.
    *world.context.copies.before_jobs.borrow_mut() = vec![
        None,
        Some(Box::new(move || {
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o555)).unwrap();
        })),
    ];
    let listed = git(&world.repo, &["worktree", "list", "--porcelain"]);
    let removed = world.remove(copy.id);
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    let (code, words) = refused(removed);
    assert_eq!(code, "git-failed");
    assert_eq!(
        words,
        format!("Deleting the files ConsensFlow had carried into T-{number}'s copy failed partway: carried files deleted before the failure may be gone (they were unchanged copies of the project's own), and the copy itself was not removed from git. ConsensFlow's log says why")
    );
    assert!(!words.contains("Nothing was removed"));
    assert!(
        !folder.join(".codex/config.toml").exists(),
        "deleted before"
    );
    assert!(folder.join(".mcp.json").symlink_metadata().is_ok());
    assert!(folder.join("CLAUDE.md").exists());
    assert_eq!(
        git(&world.repo, &["worktree", "list", "--porcelain"]),
        listed
    );
    assert!(world.removed_at(copy.id).is_none());
    assert_eq!(world.busy(copy.id), None);
    world.context.close();
}

/// A window of the copy opening, and a launch into it whose making has returned and whose plan
/// is still being made, each refuse the Remove (contract 3.2, section 7.9).
#[test]
fn a_window_opening_and_a_launch_whose_making_returned_each_refuse_the_remove() {
    for opening in [false, true] {
        let world = world();
        let gate = if opening {
            world.context.host.open_holds.hold(|_| true)
        } else {
            world.context.adapter.prepare_holds.hold(|_| true)
        };
        let number = world.add("worker", None);
        world.pass();
        let copy = world.copy_of(number);
        let folder = PathBuf::from(copy.folder.clone().unwrap());
        assert!(folder.is_dir(), "its making returned");
        let handle = world.session(number);
        // Its task cancelled: none at work in the copy, so the ledger lets the Remove by.
        world
            .context
            .ledger
            .borrow_mut()
            .cancel_task(world.project.id, number, "chief")
            .unwrap();
        let before = whole(&world, &folder);
        let (code, words) = refused(world.remove(copy.id));
        assert_eq!(code, "window-open", "opening: {opening}");
        assert_eq!(
            words,
            format!(
                "@{handle} has a window open in T-{number}'s copy: end its session, then remove it"
            )
        );
        assert_eq!(whole(&world, &folder), before);
        assert_eq!(world.busy(copy.id), None);
        assert!(world.removed_at(copy.id).is_none());
        gate.open();
        world.context.settle();
        world.pass();
        world.context.close();
    }
}

#[test]
fn a_git_that_fails_after_it_dropped_the_registration_leaves_the_row_removed() {
    let world = world();
    let (_, copy, folder) = world.accepted();
    *world.context.copies.ended.borrow_mut() = Some(("remove".to_owned(), 128, true));
    let removed = world.remove(copy.id).unwrap();
    *world.context.copies.ended.borrow_mut() = None;
    assert!(
        world.removed_at(copy.id).is_some(),
        "asked of git, not of its code"
    );
    assert!(!removed.gone);
    assert!(!folder.exists());
    world.context.close();
}

#[test]
fn a_git_that_ended_well_with_the_folder_still_listed_leaves_it_kept() {
    let world = world();
    let (number, copy, folder) = world.accepted();
    *world.context.copies.ended.borrow_mut() = Some(("remove".to_owned(), 0, false));
    let (code, words) = refused(world.remove(copy.id));
    *world.context.copies.ended.borrow_mut() = None;
    assert_eq!(code, "git-refused");
    assert_eq!(
        words,
        format!("git did not remove T-{number}'s copy, and {} is still its worktree: git's words are in ConsensFlow's log. The files ConsensFlow had carried into it were deleted first; they were unchanged copies", folder.display())
    );
    assert!(!words.contains("said for the test"), "no word of git's");
    assert!(folder.is_dir());
    assert!(world.removed_at(copy.id).is_none());
    assert_eq!(world.busy(copy.id), None);
    let logged = world.context.log.warnings.borrow().clone();
    assert!(
        logged.iter().any(|line| line.contains("said for the test")),
        "git's words in the log: {logged:?}"
    );
    world.context.close();
}

#[test]
fn a_git_that_does_not_answer_refuses_the_look_and_the_remove() {
    let world = world();
    let (number, copy, folder) = world.accepted();
    *world.context.copies.broken.borrow_mut() = Some("worktree".to_owned());
    let words =
        format!("T-{number}'s copy could not be read: git did not answer. Nothing was removed");
    assert_eq!(
        refused(world.look(copy.id)),
        ("git-failed".to_owned(), words.clone())
    );
    assert_eq!(
        refused(world.remove(copy.id)),
        ("git-failed".to_owned(), words)
    );
    *world.context.copies.broken.borrow_mut() = None;
    assert!(folder.is_dir());
    assert_eq!(world.busy(copy.id), None);
    world.context.close();
}

#[test]
fn a_stop_during_a_remove_is_settled_at_the_start_by_what_git_lists() {
    let world = world();
    let (gone_task, gone, gone_folder) = world.accepted();
    let (kept_task, kept, kept_folder) = world.accepted();
    for copy in [gone.id, kept.id] {
        world
            .context
            .ledger
            .borrow_mut()
            .begin_remove(world.project.id, copy)
            .unwrap();
    }
    // Git had removed one before the stop.
    git(
        &world.repo,
        &["worktree", "remove", &gone_folder.to_string_lossy()],
    );
    world
        .context
        .ledger
        .borrow_mut()
        .suspend_for_restart()
        .unwrap();
    let after = world.context.make();
    after.settle_after_restart().unwrap();
    assert!(world.removed_at(gone.id).is_some());
    assert!(world.removed_at(kept.id).is_none());
    assert_eq!(world.busy(gone.id), None);
    assert_eq!(world.busy(kept.id), None);
    assert!(kept_folder.is_dir(), "nothing deleted at a start");
    let told = world.told_human();
    let gone_note = told
        .iter()
        .find(|body| body.contains(&format!("removing T-{gone_task}'s copy")))
        .unwrap();
    assert!(
        gone_note.contains("so the copy is marked removed"),
        "{gone_note}"
    );
    let kept_note = told
        .iter()
        .find(|body| body.contains(&format!("removing T-{kept_task}'s copy")))
        .unwrap();
    assert!(kept_note.contains("is still its worktree"), "{kept_note}");
    // The chief is told nothing of it.
    let chief = world.context.id(world.project.id, "chief");
    assert!(world
        .context
        .inbox(chief)
        .iter()
        .all(|message| !message.body.contains("stopped while it was removing")));
}

#[cfg(unix)]
#[test]
fn a_cancelled_copys_build_folders_are_freed_once_and_what_is_left_is_told() {
    let world = world();
    world
        .context
        .ledger
        .borrow_mut()
        .set_build_folders(
            world.project.id,
            &[
                "target".into(),
                "dist".into(),
                "linked".into(),
                "plain".into(),
                "kept".into(),
                "absent".into(),
            ],
        )
        .unwrap();
    let (number, copy, folder) = world.working();
    let handle = world.session(number);
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "precious.txt", "keep me\n");
    write(&folder, "target/debug/app", "bin\n");
    write(&folder, "dist/index.js", "js\n");
    std::os::unix::fs::symlink(outside.path(), folder.join("linked")).unwrap();
    write(&folder, "plain/out.txt", "not ignored\n");
    write(&folder, "kept/tracked.txt", "tracked\n");
    git(&folder, &["add", "-f", "kept/tracked.txt"]);
    commit(&folder, "a tracked file under an ignored folder");
    world
        .context
        .ledger
        .borrow_mut()
        .cancel_task(world.project.id, number, "chief")
        .unwrap();
    assert_eq!(
        world
            .context
            .ledger
            .borrow()
            .builds_to_free()
            .unwrap()
            .len(),
        1
    );
    world.end_window(&handle);
    world.pass();
    assert!(world
        .context
        .ledger
        .borrow()
        .builds_to_free()
        .unwrap()
        .is_empty());
    assert!(!folder.join("target").exists());
    assert!(!folder.join("dist").exists());
    assert!(
        folder.join("linked").symlink_metadata().is_ok(),
        "a link is left"
    );
    assert_eq!(
        std::fs::read_to_string(outside.path().join("precious.txt")).unwrap(),
        "keep me\n"
    );
    assert!(folder.join("plain/out.txt").exists());
    assert!(folder.join("kept/tracked.txt").exists());
    let note: Vec<String> = world
        .told_human()
        .into_iter()
        .filter(|body| body.contains("build folders"))
        .collect();
    assert_eq!(
        note,
        [format!("T-{number} was cancelled, and ConsensFlow did not free these build folders in its copy {}: linked (is or holds a link), plain (git does not ignore it), kept (git tracks files in it). It does not try again: delete them by hand.", folder.display())]
    );
    // Tried once: a second pass frees nothing more and tells nothing more.
    world.pass();
    assert_eq!(
        world
            .told_human()
            .iter()
            .filter(|body| body.contains("build folders"))
            .count(),
        1
    );
    let _ = copy;
    world.context.close();
}

#[cfg(unix)]
#[test]
fn a_build_folder_below_a_link_is_left() {
    let world = world();
    world
        .context
        .ledger
        .borrow_mut()
        .set_build_folders(world.project.id, &["out/target".into()])
        .unwrap();
    let (number, _, folder) = world.working();
    let handle = world.session(number);
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "target/precious.txt", "keep me\n");
    std::os::unix::fs::symlink(outside.path(), folder.join("out")).unwrap();
    world
        .context
        .ledger
        .borrow_mut()
        .cancel_task(world.project.id, number, "chief")
        .unwrap();
    world.end_window(&handle);
    world.pass();
    assert!(outside.path().join("target/precious.txt").exists());
    assert!(world
        .told_human()
        .iter()
        .any(|body| body.contains("out/target (is or holds a link)")));
    world.context.close();
}

#[test]
fn a_freeing_waits_while_a_window_of_the_copy_is_open() {
    let world = world();
    world
        .context
        .ledger
        .borrow_mut()
        .set_build_folders(world.project.id, &["target".into()])
        .unwrap();
    let (number, copy, folder) = world.working();
    let handle = world.session(number);
    write(&folder, "target/x", "x\n");
    world
        .context
        .ledger
        .borrow_mut()
        .cancel_task(world.project.id, number, "chief")
        .unwrap();
    // Its window open again by hand: the mark stays, nothing is freed.
    let (dispatcher, project, who) = (
        Rc::clone(&world.context.dispatcher),
        world.project.id,
        handle.clone(),
    );
    world
        .context
        .run(async move { dispatcher.open_window(project, &who).await })
        .unwrap();
    world.context.settle();
    assert_eq!(
        world.look(copy.id).unwrap().windows,
        std::slice::from_ref(&handle)
    );
    world.pass();
    assert!(folder.join("target/x").exists());
    assert_eq!(
        world
            .context
            .ledger
            .borrow()
            .builds_to_free()
            .unwrap()
            .len(),
        1
    );
    world.end_window(&handle);
    world.pass();
    assert!(!folder.join("target").exists());
    assert!(world
        .context
        .ledger
        .borrow()
        .builds_to_free()
        .unwrap()
        .is_empty());
    world.context.close();
}

#[test]
fn with_no_build_folder_named_a_cancel_frees_nothing_and_runs_no_git() {
    let world = world();
    let (number, _, folder) = world.working();
    let handle = world.session(number);
    write(&folder, "target/x", "x\n");
    world
        .context
        .ledger
        .borrow_mut()
        .cancel_task(world.project.id, number, "chief")
        .unwrap();
    world.end_window(&handle);
    let asked = world.context.copies.asked.borrow().len();
    world.pass();
    assert!(folder.join("target/x").exists());
    let after: Vec<String> = world.context.copies.words()[asked..]
        .iter()
        .map(|words| words.join(" "))
        .collect();
    assert!(
        after.iter().all(|words| !words.contains("check-ignore")),
        "{after:?}"
    );
    world.context.close();
}

#[test]
fn with_no_copy_row_the_list_is_empty_and_no_git_runs() {
    let context = Context::made(Made::default());
    let project = context.with_staff(&["zeus"]);
    let page = context
        .ledger
        .borrow()
        .kept_copies(project.id, None)
        .unwrap();
    assert_eq!(page.total, 0);
    context.pass().unwrap();
    assert!(context.copies.asked.borrow().is_empty());
    let _ = git_in;
}

/// A junction below an ignored folder that leads out of the copy. Git 2.52.0.windows.1's unforced
/// `worktree remove` followed one and deleted what it led to (T-2672): so a copy with any link or
/// junction in it is not removable, and its Remove refuses with every byte, in the copy and
/// where the junction leads, as it was.
#[cfg(windows)]
#[test]
#[allow(clippy::disallowed_methods)] // The test starts what it holds or links with.
fn a_junction_under_an_ignored_folder_refuses_the_remove_and_nothing_anywhere_is_deleted() {
    let world = world();
    let (number, copy, folder) = world.accepted();
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "sentinel.txt", "keep me\n");
    write(outside.path(), "deep/also.txt", "keep me too\n");
    write(&folder, "node_modules/pkg/index.js", "x\n");
    let link = folder.join("node_modules").join("linked-out");
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(outside.path())
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    assert!(link.join("sentinel.txt").exists(), "the junction leads out");
    let words = format!(
        "T-{number}'s copy holds links or junctions (node_modules/linked-out); on Windows, git can follow them and delete what they point to. Delete node_modules in {} with File Explorer, not with PowerShell 5.1's Remove-Item -Recurse, which can follow junctions; then press Remove again. Nothing was removed",
        folder.display()
    );
    let look = world.look(copy.id).unwrap();
    assert!(!look.removable);
    assert!(
        look.because
            .iter()
            .any(|because| because.kind == "copy-holds-links" && because.words == words),
        "{:?}",
        look.because
    );
    let inside = bytes(outside.path());
    let before = whole(&world, &folder);
    let removed = world.remove(copy.id);
    eprintln!(
        "junction removal: {removed:?}; git {}",
        git(&world.repo, &["--version"])
    );
    assert_eq!(
        std::fs::read_to_string(outside.path().join("sentinel.txt"))
            .ok()
            .as_deref(),
        Some("keep me\n"),
        "DATA LOSS: what the junction led to was deleted"
    );
    assert_eq!(
        std::fs::read_to_string(outside.path().join("deep/also.txt"))
            .ok()
            .as_deref(),
        Some("keep me too\n"),
        "DATA LOSS: what the junction led to was deleted"
    );
    assert_eq!(bytes(outside.path()), inside);
    assert_eq!(refused(removed), ("copy-holds-links".to_owned(), words));
    assert_eq!(
        whole(&world, &folder),
        before,
        "every byte of the copy as it was"
    );
    assert_eq!(world.busy(copy.id), None);
    assert!(world.removed_at(copy.id).is_none());
    // The junction deleted by hand, as the words say: then it goes.
    std::fs::remove_dir(&link).unwrap();
    world.remove(copy.id).unwrap();
    assert!(!folder.exists());
    assert_eq!(
        std::fs::read_to_string(outside.path().join("sentinel.txt")).unwrap(),
        "keep me\n"
    );
    world.context.close();
}

/// On Windows, a copy that cannot be read whole for links, and one the probe cannot open, are
/// refused `folder-unread` before anything is deleted (contract 3.5).
#[cfg(windows)]
#[test]
fn a_copy_that_cannot_be_searched_or_probed_is_refused_folder_unread() {
    let world = world();
    let (number, copy, folder) = world.accepted();
    let away = folder.with_extension("away");
    // The jobs: the status's, the search for links, the probe.
    for (at, words) in [
        (
            1,
            format!("T-{number}'s copy could not be searched whole for links or junctions (a folder in it could not be read); on Windows, git can follow them and delete what they point to. Nothing was removed"),
        ),
        (
            2,
            format!(
                "{} could not be opened to see whether a program works in it. Nothing was removed",
                folder.display()
            ),
        ),
    ] {
        let (from, to) = (folder.clone(), away.clone());
        let mut jobs: Vec<Option<cf_engine::testing::BeforeJob>> = (0..at).map(|_| None).collect();
        jobs.push(Some(Box::new(move || std::fs::rename(&from, &to).unwrap())));
        *world.context.copies.before_jobs.borrow_mut() = jobs;
        let refusal = refused(world.remove(copy.id));
        std::fs::rename(&away, &folder).unwrap();
        assert_eq!(refusal, ("folder-unread".to_owned(), words));
        assert_eq!(world.busy(copy.id), None);
        assert!(world.removed_at(copy.id).is_none());
        assert!(folder.join("README.md").exists());
    }
    world.remove(copy.id).unwrap();
    assert!(!folder.exists());
    world.context.close();
}

/// A junction inside a build folder being freed is deleted as itself: what it leads to stays.
#[cfg(windows)]
#[test]
#[allow(clippy::disallowed_methods)] // The test starts what it holds or links with.
fn a_junction_inside_a_build_folder_is_freed_as_itself_and_what_it_leads_to_stays() {
    let world = world();
    world
        .context
        .ledger
        .borrow_mut()
        .set_build_folders(world.project.id, &["node_modules".into()])
        .unwrap();
    let (number, _, folder) = world.working();
    let handle = world.session(number);
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "sentinel.txt", "keep me\n");
    write(&folder, "node_modules/pkg/index.js", "x\n");
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(folder.join("node_modules").join("linked-out"))
        .arg(outside.path())
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    world
        .context
        .ledger
        .borrow_mut()
        .cancel_task(world.project.id, number, "chief")
        .unwrap();
    world.end_window(&handle);
    world.pass();
    eprintln!(
        "build freeing: node_modules there = {}",
        folder.join("node_modules").exists()
    );
    assert_eq!(
        std::fs::read_to_string(outside.path().join("sentinel.txt"))
            .ok()
            .as_deref(),
        Some("keep me\n"),
        "DATA LOSS: freeing a build folder deleted what a junction in it led to"
    );
    assert!(!folder.join("node_modules").exists(), "freed");
    world.context.close();
}

/// A program whose working folder is the copy holds it on Windows: Remove refuses `copy-held`
/// before anything is deleted, and takes it once the program is gone.
#[cfg(windows)]
#[test]
#[allow(clippy::disallowed_methods)] // The test starts what it holds or links with.
fn a_program_working_in_the_copy_refuses_its_remove_on_windows() {
    let world = world();
    let (number, copy, folder) = world.accepted();
    let mut held = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 60"])
        .current_dir(&folder)
        .spawn()
        .unwrap();
    let before = whole(&world, &folder);
    let refusal = refused(world.remove(copy.id));
    held.kill().unwrap();
    held.wait().unwrap();
    assert_eq!(
        refusal,
        (
            "copy-held".to_owned(),
            format!(
                "a program is working in {}: close it, then remove T-{number}'s copy. Nothing was removed",
                folder.display()
            )
        )
    );
    assert_eq!(whole(&world, &folder), before);
    assert_eq!(world.busy(copy.id), None);
    world.remove(copy.id).unwrap();
    assert!(!folder.exists());
    world.context.close();
}

/// A file held open, unshared, in an ignored folder: git removes what it can. The answer says
/// what is left, or git's refusal; the branch stays either way.
#[cfg(windows)]
#[test]
fn a_file_held_open_in_an_ignored_folder_is_what_a_removal_leaves() {
    use std::os::windows::fs::OpenOptionsExt;

    let world = world();
    let (_, copy, folder) = world.accepted();
    write(&folder, "node_modules/held.bin", "x\n");
    write(&folder, "node_modules/free.js", "x\n");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(folder.join("node_modules/held.bin"))
        .unwrap();
    let branch = copy.branch.clone().unwrap();
    let removed = world.remove(copy.id);
    drop(held);
    eprintln!("held-file removal: {removed:?}");
    match removed {
        Ok(removed) => {
            let left = removed.left.expect("what is left is said");
            assert!(
                left.first.contains(&"node_modules/held.bin".to_owned()),
                "{left:?}"
            );
            assert!(!folder.join("node_modules/free.js").exists());
            assert!(world.removed_at(copy.id).is_some());
        }
        Err(error) => {
            assert_eq!(error.refusal().code, "git-refused", "{error}");
            assert!(world.removed_at(copy.id).is_none());
        }
    }
    assert!(!git(&world.repo, &["rev-parse", &format!("refs/heads/{branch}")]).is_empty());
    assert_eq!(world.busy(copy.id), None);
    world.context.close();
}
