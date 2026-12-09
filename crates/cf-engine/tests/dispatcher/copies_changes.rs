//! A task's and a feature's Changes (leads step 24b; D1a's C10; the step's contract, sections 1.5,
//! 1.6 and 4). Real git, on repositories made in temporary folders, and the engine's own fakes for
//! the harnesses. A list is what an accept would bring in now, a page at a time; a file's diff
//! comes a part at a time; no carried path is ever listed or shown; nothing is written. Held to no
//! trace: Node made no copy.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use cf_engine::testing::{commit, git, repository, write, Context, Made};

/// What a copy is given and never commits.
const CARRIED: [&str; 3] = [".mcp.json", ".claude", "AGENTS.md"];
use cf_ledger::{NewFeature, NewTask, ProjectView};
use cf_proto::agents::Harness;
use cf_proto::changes::{ChangePart, ChangedFile, ChangesPage};
use serde_json::json;
use tempfile::TempDir;

struct World {
    context: Context,
    project: ProjectView,
    repo: PathBuf,
    // Read by the tests of links, which run where links are made without a right.
    #[cfg_attr(not(unix), allow(dead_code))]
    dir: TempDir,
}

type Refused = (String, String, u16);

fn world() -> World {
    let context = Context::made(Made {
        harnesses: Harness::ALL.into_iter().map(Harness::kind).collect(),
        ..Made::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let repo = repository(dir.path(), "app");
    write(&repo, ".gitignore", "*.log\nsecret.env\n");
    write(&repo, "src/app.rs", "one\ntwo\nthree\n");
    write(&repo, "gone.txt", "to be deleted\n");
    commit(&repo, "the app");
    // What every copy is given: the harnesses' own files, untracked in the project.
    write(&repo, ".mcp.json", "{\"token\":\"the project's\"}\n");
    write(&repo, ".claude/settings.local.json", "{}\n");
    write(&repo, "AGENTS.md", "the project's own words\n");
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
        dir,
    }
}

fn refusal(failed: cf_engine::seams::EngineError) -> Refused {
    let refusal = failed.refusal();
    (
        refusal.code.to_string(),
        refusal.to_string(),
        refusal.status,
    )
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
        let (dispatcher, project) = (Rc::clone(&self.context.dispatcher), self.project.id);
        let feature = NewFeature {
            owner: "chief".to_owned(),
            requester: "chief".to_owned(),
            brief: "Resume".to_owned(),
            ..NewFeature::default()
        };
        let number = self
            .context
            .run(async move { dispatcher.open_feature(project, feature).await })
            .unwrap()
            .number;
        let view = self.context.task(self.project.id, number).task;
        let folder = PathBuf::from(view.feature.unwrap().copy.unwrap().folder.unwrap());
        (number, folder)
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
        let handle = self
            .context
            .task(self.project.id, number)
            .task
            .assignee
            .expect("a window");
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

    fn done(&self, handle: &str) {
        self.context.adapter.answer(handle, "Done");
        self.pass();
    }

    fn list_after(
        &self,
        number: i64,
        after: Option<&str>,
        whole: bool,
    ) -> Result<ChangesPage, Refused> {
        let (dispatcher, project, after) = (
            Rc::clone(&self.context.dispatcher),
            self.project.id,
            after.map(str::to_owned),
        );
        self.context
            .run(async move { dispatcher.changes_list(project, number, after, whole).await })
            .map_err(refusal)
    }

    fn list(&self, number: i64) -> ChangesPage {
        self.list_after(number, None, false).expect("listed")
    }

    fn file_from(
        &self,
        number: i64,
        path: &str,
        from: u64,
        whole: bool,
    ) -> Result<ChangePart, Refused> {
        let (dispatcher, project, path) = (
            Rc::clone(&self.context.dispatcher),
            self.project.id,
            path.to_owned(),
        );
        self.context
            .run(async move {
                dispatcher
                    .changes_file(project, number, &path, from, whole)
                    .await
            })
            .map_err(refusal)
    }

    fn file(&self, number: i64, path: &str) -> ChangePart {
        self.file_from(number, path, 0, false).expect("shown")
    }

    /// Every git asked since `since` (an index of the copies' asks).
    fn asked_since(&self, since: usize) -> Vec<Vec<String>> {
        self.context.copies.words()[since..].to_vec()
    }

    fn rows(&self) -> i64 {
        self.context
            .ledger
            .borrow()
            .sqlite()
            .query_row("SELECT count(*) FROM event", [], |row| row.get(0))
            .unwrap()
    }
}

/// Commits the work in `folder`, as a window would: everything but what was carried in.
fn save(folder: &Path, message: &str) -> String {
    git(folder, &["add", "-A"]);
    let mut out = vec!["reset", "-q", "--"];
    out.extend(CARRIED);
    let _ = cf_engine::testing::git_in(folder, &out);
    git(folder, &["commit", "-qm", message]);
    head(folder)
}

fn head(folder: &Path) -> String {
    git(folder, &["rev-parse", "HEAD"])
}

fn paths(page: &ChangesPage) -> Vec<&str> {
    page.files.iter().map(|file| file.path.as_str()).collect()
}

fn of<'p>(page: &'p ChangesPage, path: &str) -> &'p ChangedFile {
    page.files
        .iter()
        .find(|file| file.path == path)
        .unwrap_or_else(|| panic!("{path} in {:?}", paths(page)))
}

#[test]
fn a_tasks_changes_are_each_file_with_its_lines_committed_staged_unstaged_and_new() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    let target = head(&ffolder);
    write(&copy, "src/app.rs", "one\nTWO\nthree\nfour\n");
    write(&copy, "src/new.rs", "fn new() {}\nfn more() {}\n");
    std::fs::remove_file(copy.join("gone.txt")).unwrap();
    std::fs::write(copy.join("image.bin"), b"\x89PNG\0\0\x01binary").unwrap();
    save(&copy, "the task's work");
    let tip = head(&copy);
    // Staged and not committed; changed and not staged; new and not added.
    write(&copy, "staged.txt", "staged\n");
    git(&copy, &["add", "staged.txt"]);
    write(&copy, "README.md", "a project\nand more\n");
    write(&copy, "notes/new file.txt", "a\nb\nc");

    let page = world.list(number);
    assert_eq!(page.against.kind, "target");
    assert_eq!(page.against.name, format!("cf/T-{feature}"));
    assert_eq!(
        (page.against.base.as_str(), page.against.head.as_str()),
        (target.as_str(), tip.as_str())
    );
    assert_eq!(page.against.tree, None, "the working tree is read");
    assert_eq!(
        paths(&page),
        [
            "README.md",
            "gone.txt",
            "image.bin",
            "notes/new file.txt",
            "src/app.rs",
            "src/new.rs",
            "staged.txt"
        ],
        "in their bytes' order"
    );
    assert_eq!(page.total, 7);
    assert_eq!(page.next, None);
    let file = |path: &str| {
        let file = of(&page, path);
        (
            file.status.as_str(),
            file.added,
            file.removed,
            file.binary,
            file.uncommitted,
            file.untracked,
        )
    };
    assert_eq!(
        file("src/app.rs"),
        ("modified", Some(2), Some(1), false, false, false)
    );
    assert_eq!(
        file("src/new.rs"),
        ("added", Some(2), Some(0), false, false, false)
    );
    assert_eq!(
        file("gone.txt"),
        ("deleted", Some(0), Some(1), false, false, false)
    );
    assert_eq!(file("image.bin"), ("added", None, None, true, false, false));
    assert_eq!(
        file("staged.txt"),
        ("added", Some(1), Some(0), false, true, false)
    );
    assert_eq!(
        file("README.md"),
        ("modified", Some(1), Some(0), false, true, false)
    );
    assert_eq!(
        file("notes/new file.txt"),
        ("added", Some(3), None, false, true, true)
    );

    let shown = world.file(number, "src/app.rs");
    let text = shown.text.as_deref().unwrap();
    assert!(
        text.starts_with("diff --git a/src/app.rs b/src/app.rs\n"),
        "{text}"
    );
    assert!(
        text.contains("-two\n+TWO\n") && text.contains("+four\n"),
        "{text}"
    );
    assert_eq!((shown.from, shown.next, shown.binary), (0, None, false));
    assert!(world.file(number, "image.bin").binary);
    assert_eq!(world.file(number, "image.bin").text, None);
    let new = world.file(number, "notes/new file.txt").text.unwrap();
    assert_eq!(
        new,
        "diff --git a/notes/new file.txt b/notes/new file.txt\nnew file mode 100644\n--- /dev/null\n+++ b/notes/new file.txt\n@@ -0,0 +1,3 @@\n+a\n+b\n+c\n\\ No newline at end of file\n"
    );
    world.context.close();
}

/// The contract's 24b review, first row (and its plant): no carried path is listed or shown,
/// changed or not: the copy's own, one carried into the copy it started from, and one of the
/// feature it is brought into.
#[test]
fn no_carried_path_is_listed_or_shown_and_the_page_counts_those_left_out() {
    let world = world();
    let (feature, _) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    // The feature's copy was given a path of its own (as a `.worktreeinclude` names it).
    {
        let ledger = world.context.ledger.borrow();
        ledger
            .sqlite()
            .execute(
                "UPDATE copy SET carried_ever = json_insert(carried_ever, '$[#]', 'local/feature.env', '$[#]', 'secrets')
                  WHERE task_number = ?",
                [feature],
            )
            .unwrap();
    }
    assert!(copy.join(".mcp.json").exists(), "carried in");
    write(&copy, ".mcp.json", "{\"token\":\"changed in the copy\"}\n");
    write(&copy, "AGENTS.md", "changed in the copy\n");
    write(&copy, "local/feature.env", "TOKEN=feature\n");
    write(&copy, "secrets/key.txt", "TOKEN=in a carried folder\n");
    write(&copy, "src/real.rs", "fn real() {}\n");
    let page = world.list(number);
    assert_eq!(paths(&page), ["src/real.rs"]);
    // Five carried paths are left out: the four above and `.claude/settings.local.json`,
    // carried in unchanged.
    assert_eq!((page.total, page.carried_hidden), (1, Some(5)));
    for path in [
        ".mcp.json",
        "AGENTS.md",
        "local/feature.env",
        // On a folder that does not tell case apart, the same files by other names.
        ".MCP.json",
        "agents.md",
        "LOCAL/feature.env",
        "Local/Feature.ENV",
        "secrets/key.txt",
        "SECRETS/key.txt",
        "Secrets/Key.TXT",
    ] {
        let (code, words, status) = world.file_from(number, path, 0, false).expect_err(path);
        assert_eq!((code.as_str(), status), ("unknown-change", 404), "{path}");
        assert_eq!(words, format!("{path} is not among T-{number}'s changes"));
    }
    world.context.close();
}

/// The contract's 24b review, second row (and its plant): no diff is run where a side is over
/// 2 MiB: git is asked for the sizes and never for the diff.
#[test]
fn no_diff_is_run_where_a_side_is_over_2_mib() {
    let world = world();
    let (feature, _) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    let big = "x".repeat(2 * 1024 * 1024) + "\n";
    // Committed on the branch, and new in the folder: each over the bound by one byte.
    write(&copy, "big.txt", &big);
    save(&copy, "a big file");
    write(&copy, "new-big.txt", &big);
    for path in ["big.txt", "new-big.txt"] {
        let since = world.context.copies.words().len();
        let part = world.file(number, path);
        let large = part.too_large.expect("too large");
        assert_eq!(
            (large.before, large.after, part.text, part.binary),
            (None, Some(big.len() as u64), None, false),
            "{path}"
        );
        let asked = world.asked_since(since);
        assert!(
            !asked.iter().any(|words| words
                .iter()
                .any(|word| word == "-U3" || word == "--no-index")),
            "no diff was run: {asked:?}"
        );
    }
    world.context.close();
}

/// The contract's 24b review, third row: a diff longer than 32 parts ends with `cut` and no
/// `next`; `from` and `next` count characters.
#[test]
fn a_long_diff_comes_in_parts_of_characters_and_is_cut_after_32() {
    let world = world();
    let (feature, _) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    // 200,000 lines of ten bytes: a diff of some 2.2 million characters, under 2 MiB a side.
    write(&copy, "long.txt", &"abcdefghi\n".repeat(200_000));
    // Astral characters: 70,000 of them, over one part.
    write(&copy, "faces.txt", &format!("{}\n", "😀".repeat(70_000)));
    save(&copy, "long ones");
    let mut from = 0;
    let mut parts = Vec::new();
    loop {
        let part = world.file_from(number, "long.txt", from, false).unwrap();
        assert_eq!(part.from, from);
        let next = part.next;
        parts.push(part);
        match next {
            Some(next) => from = next,
            None => break,
        }
    }
    assert_eq!(parts.len(), 32);
    assert!(parts.iter().all(|part| part.stamp == parts[0].stamp));
    assert!(parts[..31].iter().all(|part| part.cut.is_none()));
    let cut = parts[31].cut.clone().expect("cut on the last part shown");
    assert_eq!(cut.shown, 32 * 64_000);
    assert!(cut.total > cut.shown, "{cut:?}");

    let first = world.file(number, "faces.txt");
    let text = first.text.unwrap();
    assert_eq!(text.chars().count(), 64_000);
    let next = first.next.expect("a second part");
    assert_eq!(next, 64_000, "characters, not bytes or UTF-16 units");
    let second = world.file_from(number, "faces.txt", next, false).unwrap();
    let whole = text + second.text.as_deref().unwrap();
    assert!(whole.contains(&format!("+{}\n", "😀".repeat(70_000))));
    assert_eq!((second.next, second.cut), (None, None));
    world.context.close();
}

/// The contract's 24b review, fourth row: a new file not in git is shown without `--no-index`;
/// a link is shown as where it leads and never opened.
#[cfg(unix)]
#[test]
fn a_new_link_is_shown_as_where_it_leads_and_what_it_leads_to_is_never_read() {
    let world = world();
    let (feature, _) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    let outside = world.dir.path().join("outside.txt");
    std::fs::write(&outside, "a secret outside the copy\n").unwrap();
    std::os::unix::fs::symlink(&outside, copy.join("leads-out")).unwrap();
    // A folder that is a link: what is below it is not the copy's.
    std::os::unix::fs::symlink(world.dir.path(), copy.join("up")).unwrap();
    let page = world.list(number);
    assert_eq!(paths(&page), ["leads-out", "up"]);
    let link = of(&page, "leads-out");
    assert_eq!((link.untracked, link.added), (true, None));
    let since = world.context.copies.words().len();
    let shown = world.file(number, "leads-out").text.unwrap();
    assert!(shown.starts_with("diff --git a/leads-out b/leads-out\nnew file mode 120000\n"));
    assert!(
        shown.contains(&format!("+{}\n", outside.display())),
        "{shown}"
    );
    assert!(!shown.contains("a secret"), "{shown}");
    assert!(!world
        .asked_since(since)
        .iter()
        .any(|words| words.iter().any(|word| word == "--no-index")));
    let (code, _, _) = world
        .file_from(number, "up/outside.txt", 0, false)
        .unwrap_err();
    assert_eq!(code, "unknown-change", "nothing below a link is the copy's");
    world.context.close();
}

/// The contract's 24b review, fifth row: a path that steps out, an absolute one, and one that
/// begins with `-` or holds a pattern's characters reach git only as a literal pathspec after
/// `--`, or are refused.
#[test]
fn a_path_reaches_git_only_as_a_literal_pathspec_after_the_dashes_or_is_refused() {
    let world = world();
    let (feature, _) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    write(&copy, "-rf", "dash\n");
    write(&copy, "[ab].txt", "pattern\n");
    write(&copy, "a.txt", "plain\n");
    save(&copy, "odd names");
    assert_eq!(paths(&world.list(number)), ["-rf", "[ab].txt", "a.txt"]);
    let since = world.context.copies.words().len();
    let shown = world.file(number, "[ab].txt").text.unwrap();
    assert!(
        shown.contains("+pattern\n") && !shown.contains("+plain\n"),
        "{shown}"
    );
    assert!(world.file(number, "-rf").text.unwrap().contains("+dash\n"));
    for words in world.asked_since(since) {
        if let Some(at) = words
            .iter()
            .position(|word| word == "-rf" || word == "[ab].txt")
        {
            assert_eq!(words[at - 1], "--", "{words:?}");
            assert!(
                words.contains(&"--literal-pathspecs".to_owned()),
                "{words:?}"
            );
        }
    }
    for path in [
        "../app/README.md",
        "/etc/passwd",
        "a/../../x",
        "",
        "a//b",
        "./a.txt",
    ] {
        let since = world.context.copies.words().len();
        let (code, words, status) = world.file_from(number, path, 0, false).unwrap_err();
        assert_eq!((code.as_str(), status), ("invalid-path", 400), "{path:?}");
        assert_eq!(
            words,
            "path is a file's path inside the copy, as a page of changes named it"
        );
        assert!(world.asked_since(since).is_empty(), "no git for {path:?}");
    }
    world.context.close();
}

/// The contract's 24b review, sixth row: an accept's merge of its target, left on the branch
/// after a refusal, does not show the target's other work as the task's.
#[test]
fn the_targets_work_merged_into_the_branch_is_not_shown_as_the_tasks() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    write(&copy, "worker.txt", "the worker's\n");
    save(&copy, "the worker's own");
    write(&ffolder, "owner.txt", "the owner's\n");
    let moved = save(&ffolder, "the owner's own");
    // As an accept's step e leaves it: the target merged into the copy's branch.
    git(
        &copy,
        &["merge", "-q", "--no-edit", &format!("cf/T-{feature}")],
    );
    let page = world.list(number);
    assert_eq!(paths(&page), ["worker.txt"]);
    assert_eq!(
        page.against.base, moved,
        "from the merge base: the target's head"
    );
    world.context.close();
}

/// An accepted task: what its accept brought, its own work alone though the target moved and
/// was merged in, and nothing of its folder.
#[test]
fn an_accepted_task_shows_what_its_accept_brought() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let (number, handle, copy) = world.at_work(feature);
    write(&ffolder, "owner.txt", "the owner's\n");
    let moved = save(&ffolder, "the owner's own");
    write(&copy, "worker.txt", "the worker's\n");
    world.done(&handle);
    world
        .context
        .accept_task(world.project.id, number, "chief", None)
        .expect("accepted");
    let brought = world
        .context
        .task(world.project.id, number)
        .task
        .brought
        .unwrap()
        .head;
    write(&copy, "later.txt", "after the accept\n");
    let page = world.list(number);
    assert_eq!(page.against.kind, "brought");
    // As the page says it: what T-n's accept brought into this branch.
    assert_eq!(page.against.name, format!("cf/T-{feature}"));
    assert_eq!(
        (page.against.base.as_str(), page.against.head.as_str()),
        (moved.as_str(), brought.as_str())
    );
    assert_eq!(paths(&page), ["worker.txt"]);
    assert!(world
        .file(number, "worker.txt")
        .text
        .unwrap()
        .contains("+the worker's\n"));
    world.context.close();
}

/// A feature: what would land now against the project's branch, its uncommitted work too; once
/// landed nothing by default, and the whole of it asked `whole`; a project with no branch checked
/// out compares from where the feature began.
#[test]
fn a_feature_shows_what_would_land_and_whole_shows_it_since_before_its_first_landing() {
    let world = world();
    let (feature, ffolder) = world.feature();
    let began = head(&ffolder);
    write(&ffolder, "feature.txt", "the feature\n");
    save(&ffolder, "the feature");
    write(&ffolder, "draft.txt", "not committed\n");
    let page = world.list(feature);
    assert_eq!(
        (page.against.kind.as_str(), page.against.name.as_str()),
        ("target", "main")
    );
    assert_eq!(page.against.base, head(&world.repo));
    assert_eq!(paths(&page), ["draft.txt", "feature.txt"]);
    assert!(of(&page, "draft.txt").uncommitted && !of(&page, "feature.txt").uncommitted);
    std::fs::remove_file(ffolder.join("draft.txt")).unwrap();
    // Landed: nothing new, and the whole feature when asked.
    let (dispatcher, project) = (Rc::clone(&world.context.dispatcher), world.project.id);
    world
        .context
        .run(async move {
            dispatcher
                .look_at_feature(project, feature, "chief")
                .await?;
            dispatcher.land_feature(project, feature, "chief").await
        })
        .expect("landed");
    let page = world.list(feature);
    assert!(page.files.is_empty() && page.total == 0, "{page:?}");
    let whole = world.list_after(feature, None, true).unwrap();
    assert_eq!(whole.against.kind, "before-landing");
    // The branch it landed on, as the page says it.
    assert_eq!(whole.against.name, "main");
    assert_eq!(whole.against.base, began);
    assert_eq!(paths(&whole), ["feature.txt"]);
    // Asked whole, any other task changes nothing.
    let (number, _, copy) = world.at_work(feature);
    write(&copy, "w.txt", "w\n");
    assert_eq!(
        world.list_after(number, None, true).unwrap().against.kind,
        "target"
    );
    // The project's folder on no branch: where the feature began.
    git(&world.repo, &["checkout", "-q", "--detach"]);
    let page = world.list(feature);
    assert_eq!(
        (page.against.kind.as_str(), page.against.base.as_str()),
        ("began", began.as_str())
    );
    // The page says that this could not be compared with it: the project's branch, unnamed.
    assert_eq!(page.against.name, "the project's branch");
    // A branch of a history of its own: it is named.
    git(&world.repo, &["checkout", "-q", "--orphan", "elsewhere"]);
    git(&world.repo, &["commit", "-qm", "a history of its own"]);
    let page = world.list(feature);
    assert_eq!(
        (page.against.kind.as_str(), page.against.name.as_str()),
        ("began", "elsewhere")
    );
    world.context.close();
}

/// The contract's 24b review, seventh row: a removed copy's Changes are its committed work, said
/// `tree: "gone"`; one on another branch is said `moved`.
#[test]
fn a_removed_copy_shows_its_committed_work_and_a_moved_one_says_so() {
    let world = world();
    let (feature, _) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    write(&copy, "committed.txt", "kept on the branch\n");
    save(&copy, "committed");
    write(&copy, "loose.txt", "only in the folder\n");
    git(&copy, &["checkout", "-q", "-b", "elsewhere"]);
    let page = world.list(number);
    assert_eq!(page.against.tree.as_deref(), Some("moved"));
    assert_eq!(paths(&page), ["committed.txt"]);
    git(&copy, &["checkout", "-q", &format!("cf/T-{number}")]);
    std::fs::remove_file(copy.join("loose.txt")).unwrap();
    git(
        &world.repo,
        &["worktree", "remove", "--force", &copy.to_string_lossy()],
    );
    let page = world.list(number);
    assert_eq!(page.against.tree.as_deref(), Some("gone"));
    assert_eq!(paths(&page), ["committed.txt"]);
    world
        .context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE copy SET removed_at = '2026-12-08T00:00:00.000Z' WHERE task_number = ?",
            [number],
        )
        .unwrap();
    let page = world.list(number);
    assert_eq!(page.against.tree.as_deref(), Some("gone"));
    assert!(world
        .file(number, "committed.txt")
        .text
        .unwrap()
        .contains("+kept on the branch\n"));
    // Its branch gone too: refused in words.
    git(&world.repo, &["branch", "-D", &format!("cf/T-{number}")]);
    let (code, words, status) = world.list_after(number, None, false).unwrap_err();
    assert_eq!((code.as_str(), status), ("branch-gone", 409));
    assert_eq!(
        words,
        format!("T-{number}'s branch cf/T-{number} is no longer in the repository")
    );
    world.context.close();
}

/// The contract's 24b review, eighth row: the reads write nothing and start no file monitor.
#[test]
fn the_reads_write_nothing_and_start_no_file_monitor() {
    let world = world();
    let (feature, _) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    write(&copy, "a.txt", "a\n");
    let rows = world.rows();
    let since = world.context.copies.words().len();
    world.list(number);
    world.file(number, "a.txt");
    assert_eq!(world.rows(), rows, "no event written");
    let asked = world.asked_since(since);
    assert!(!asked.is_empty());
    for words in asked {
        assert_eq!(words[..2], ["-c", "core.fsmonitor=false"], "{words:?}");
    }
    world.context.close();
}

/// The contract's 24b review, ninth row: paths that are not ASCII, and files with CRLF line ends,
/// listed and shown the same on every system.
#[test]
fn paths_that_are_not_ascii_and_crlf_files_are_listed_and_shown_as_they_are() {
    let world = world();
    let (feature, _) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    write(&copy, "naïve/файл 1.txt", "unicode\n");
    std::fs::write(copy.join("crlf.txt"), b"one\r\ntwo\r\n").unwrap();
    save(&copy, "unicode and crlf");
    std::fs::write(copy.join("new crlf.txt"), b"a\r\nb\r\n").unwrap();
    let page = world.list(number);
    assert_eq!(
        paths(&page),
        ["crlf.txt", "naïve/файл 1.txt", "new crlf.txt"]
    );
    assert_eq!(of(&page, "crlf.txt").added, Some(2));
    assert_eq!(of(&page, "new crlf.txt").added, Some(2));
    assert!(world
        .file(number, "naïve/файл 1.txt")
        .text
        .unwrap()
        .starts_with("diff --git a/naïve/файл 1.txt b/naïve/файл 1.txt\n"));
    let crlf = world.file(number, "crlf.txt").text.unwrap();
    assert!(crlf.contains("+one\r\n+two\r\n"), "{crlf:?}");
    let new = world.file(number, "new crlf.txt").text.unwrap();
    assert!(new.ends_with("+a\r\n+b\r\n"), "{new:?}");
    world.context.close();
}

#[test]
fn more_than_500_files_come_a_page_at_a_time_after_the_last_path() {
    let world = world();
    let (feature, _) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    for n in 0..520 {
        write(&copy, &format!("many/{n:04}.txt"), "x\n");
    }
    let first = world.list(number);
    assert_eq!((first.files.len(), first.total), (500, 520));
    assert_eq!(first.next.as_deref(), Some("many/0499.txt"));
    let second = world
        .list_after(number, first.next.as_deref(), false)
        .unwrap();
    assert_eq!(second.files.len(), 20);
    assert_eq!(second.files[0].path, "many/0500.txt");
    assert_eq!(second.next, None);
    world.context.close();
}

#[test]
fn what_cannot_be_compared_is_refused_in_words() {
    let world = world();
    let (feature, _) = world.feature();
    let (number, _, copy) = world.at_work(feature);
    write(&copy, "a.txt", "a\n");
    let refused = |number: i64| world.list_after(number, None, false).unwrap_err();
    assert_eq!(
        refused(999),
        ("unknown-task".to_owned(), "no task T-999".to_owned(), 404)
    );
    let plain = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                pool: Some("worker".to_owned()),
                tier: Some("standard".to_owned()),
                body: "In the project's folder".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    assert_eq!(
        refused(plain),
        (
            "no-copy".to_owned(),
            format!("T-{plain} has no copy of its own: its changes are in the folder it works in"),
            409
        )
    );
    let (code, words, status) = world.file_from(number, "b.txt", 0, false).unwrap_err();
    assert_eq!((code.as_str(), status), ("unknown-change", 404));
    assert_eq!(words, format!("b.txt is not among T-{number}'s changes"));
    // Git that does not answer: the whole read is refused, never a part of it.
    *world.context.copies.broken.borrow_mut() = Some("diff".to_owned());
    let (code, words, status) = refused(number);
    assert_eq!((code.as_str(), status), ("changes-unread", 409));
    assert!(
        words.starts_with(&format!(
            "T-{number}'s changes could not be read: there may be too many, or git did not answer in its time. Run git diff "
        )) && words.ends_with(&format!(" in {}", copy.display())),
        "{words}"
    );
    world.context.close();
}

/// Two accepts on one copy, each a fast-forward: the second's Changes are what it brought
/// after the first, not the first's work too.
#[test]
fn a_follow_ups_accept_on_the_same_copy_shows_only_what_it_brought() {
    let world = world();
    let (feature, _) = world.feature();
    let (first, handle, copy) = world.at_work(feature);
    write(&copy, "t5.txt", "the first's\n");
    world.done(&handle);
    world
        .context
        .accept_task(world.project.id, first, "chief", None)
        .expect("the first accepted");
    let second = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: "chief".to_owned(),
                pool: Some("worker".to_owned()),
                tier: Some("standard".to_owned()),
                feature: Some(feature),
                of: Some(first),
                body: "Go on".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    let handle = world
        .context
        .task(world.project.id, second)
        .task
        .assignee
        .expect("a window");
    write(&copy, "t7.txt", "the second's\n");
    world.done(&handle);
    world
        .context
        .accept_task(world.project.id, second, "chief", None)
        .expect("the second accepted");
    let brought = |number: i64| {
        world
            .context
            .task(world.project.id, number)
            .task
            .brought
            .unwrap()
            .head
    };
    let page = world.list(second);
    assert_eq!(page.against.kind, "brought");
    assert_eq!(
        page.against.base,
        brought(first),
        "from what the first brought"
    );
    assert_eq!(page.against.head, brought(second));
    assert_eq!(paths(&page), ["t7.txt"]);
    assert_eq!(paths(&world.list(first)), ["t5.txt"]);
    world.context.close();
}
