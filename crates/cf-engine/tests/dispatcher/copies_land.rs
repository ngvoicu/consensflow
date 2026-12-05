//! A feature's look and landing (leads step 20; the features page, section 4). Real git, on
//! repositories made in temporary folders, and the engine's own fakes for the harnesses. A look
//! shows what would land against the project's branch as it is now; a landing is one
//! fast-forward of exactly that, refused with nothing touched where either branch moved. The
//! design's check 3: two leads change overlapping code; after the first lands, the second's
//! landing is refused, it merges, looks at what would now merge, and lands; neither accepts or
//! lands the other's work. Held to no trace: Node made no copy.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cf_engine::testing::{
    commit, git, git_in, git_in_with_action, repository, write, Context, Made,
};
use cf_engine::LandAnswer;
use cf_ledger::{NewFeature, NewLead, NewTask, ProjectView};
use cf_proto::agents::Harness;
use cf_proto::ledger::FeatureLook;
use serde_json::json;
use tempfile::TempDir;

const LEAD: &str = "lead-1";
const OTHER: &str = "lead-2";

struct World {
    context: Context,
    project: ProjectView,
    repo: PathBuf,
    _dir: TempDir,
}

fn world() -> World {
    world_gated(false)
}

fn world_gated(gate: bool) -> World {
    world_format(gate, false).unwrap()
}

#[allow(clippy::print_stderr)] // Report when the test Git cannot create reftable repositories.
fn world_format(gate: bool, reftable: bool) -> Option<World> {
    let context = Context::made(Made {
        harnesses: Harness::ALL.into_iter().map(Harness::kind).collect(),
        ..Made::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let repo = if reftable {
        let repo = dir.path().join("app");
        std::fs::create_dir(&repo).unwrap();
        let repo = cf_base::file::real_path(&repo);
        if git_in(
            &repo,
            &["init", "-q", "-b", "main", "--ref-format=reftable"],
        )
        .code
            != 0
        {
            eprintln!("SKIP reftable: Git cannot create a reftable repository");
            return None;
        }
        write(&repo, "README.md", "a project\n");
        commit(&repo, "first");
        repo
    } else {
        repository(dir.path(), "app")
    };
    write(&repo, ".gitignore", "*.log\nsecret.env\n");
    write(&repo, "src/app.rs", "one\ntwo\nthree\n");
    commit(&repo, "the app");
    let root = cf_base::file::real_path(dir.path()).join("copies");
    context.copies.keep_in(&root);
    let member = |role: &str| json!({ "agent": "zeus", "harness": "claude-code", "role": role, "tier": "standard" });
    let project = cf_ledger::testing::without_the_slot_rule(|| {
        context.open_project(json!({
            "directory": repo.to_string_lossy(),
            "name": "app",
            "chief": { "harness": "claude-code", "model": "apollo" },
            "staff": [member("worker"), member("integrator"), member("reviewer")],
            "gate": gate,
        }))
    })
    .unwrap()
    .unwrap();
    context.settle();
    for expected in [LEAD, OTHER] {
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
                    scope: "the app".to_owned(),
                    own_hands: false,
                },
            )
            .unwrap();
        assert_eq!(lead.handle, expected);
    }
    Some(World {
        context,
        project,
        repo,
        _dir: dir,
    })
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

fn head(folder: &Path) -> String {
    git(folder, &["rev-parse", "HEAD"])
}

fn main_head(world: &World) -> String {
    git(&world.repo, &["rev-parse", "refs/heads/main"])
}

#[test]
fn a_check_resolves_a_feature_commit_and_rejects_an_unrelated_one() {
    let w = world();
    let (feature, folder) = w.feature(LEAD);
    write(&folder, "change.txt", "change");
    commit(&folder, "change");
    let expected = head(&folder);
    let (dispatcher, project) = (Rc::clone(&w.context.dispatcher), w.project.id);
    let check = cf_ledger::NewCheck {
        head: String::new(),
        passed: true,
        words: "ran it".into(),
        by_task: None,
        recorded_by: "chief".into(),
    };
    let got = w
        .context
        .run(async move {
            dispatcher
                .check_feature(project, feature, None, check)
                .await
        })
        .unwrap();
    assert_eq!(got.feature.unwrap().checked[0].head, expected);
    for given in [&expected[..7], expected.as_str()] {
        let (dispatcher, project) = (Rc::clone(&w.context.dispatcher), w.project.id);
        let check = cf_ledger::NewCheck {
            head: String::new(),
            passed: true,
            words: "ran it".into(),
            by_task: None,
            recorded_by: "chief".into(),
        };
        let given = given.to_owned();
        let got = w
            .context
            .run(async move {
                dispatcher
                    .check_feature(project, feature, Some(given), check)
                    .await
            })
            .unwrap();
        assert_eq!(got.feature.unwrap().checked.last().unwrap().head, expected);
    }
    write(&w.repo, "elsewhere.txt", "other");
    commit(&w.repo, "elsewhere");
    let other = head(&w.repo);
    let (dispatcher, project) = (Rc::clone(&w.context.dispatcher), w.project.id);
    let check = cf_ledger::NewCheck {
        head: String::new(),
        passed: true,
        words: "ran it".into(),
        by_task: None,
        recorded_by: "chief".into(),
    };
    let err = w
        .context
        .run(async move {
            dispatcher
                .check_feature(project, feature, Some(other), check)
                .await
        })
        .unwrap_err()
        .refusal();
    assert_eq!(err.code, "not-its-commit");
}

#[test]
fn a_feature_without_a_branch_explains_why_when_no_commit_is_named() {
    let w = world();
    let feature = w
        .context
        .ledger
        .borrow_mut()
        .open_feature(
            w.project.id,
            &NewFeature {
                owner: LEAD.into(),
                requester: LEAD.into(),
                brief: "No copy".into(),
                no_copy_because: Some("not a repository root".into()),
                ..NewFeature::default()
            },
        )
        .unwrap()
        .number;
    let check = cf_ledger::NewCheck {
        head: String::new(),
        passed: true,
        words: "ran it".into(),
        by_task: None,
        recorded_by: "chief".into(),
    };
    let (dispatcher, project) = (Rc::clone(&w.context.dispatcher), w.project.id);
    let refused = w
        .context
        .run(async move {
            dispatcher
                .check_feature(project, feature, None, check)
                .await
        })
        .unwrap_err()
        .refusal();
    assert_eq!(refused.code, "no-branch-of-its-own");
    assert!(refused.to_string().contains("not a repository root"));
    let check = cf_ledger::NewCheck {
        head: String::new(),
        passed: true,
        words: "ran it".into(),
        by_task: None,
        recorded_by: "chief".into(),
    };
    let (dispatcher, project, commit) = (
        Rc::clone(&w.context.dispatcher),
        w.project.id,
        head(&w.repo),
    );
    let refused = w
        .context
        .run(async move {
            dispatcher
                .check_feature(project, feature, Some(commit), check)
                .await
        })
        .unwrap_err()
        .refusal();
    assert_eq!(refused.code, "no-branch-of-its-own");
}

#[test]
fn a_landed_commit_stays_checkable_after_the_feature_branch_moves_back() {
    let w = world();
    let (feature, folder) = w.feature(LEAD);
    let before = head(&folder);
    write(&folder, "new.txt", "change");
    commit(&folder, "change");
    let landed = head(&folder);
    w.look(LEAD, feature).unwrap();
    w.land(LEAD, feature).unwrap();
    let branch = format!("refs/heads/cf/T-{feature}");
    git(&w.repo, &["update-ref", &branch, &before]);
    for given in [None, Some(landed.clone())] {
        let check = cf_ledger::NewCheck {
            head: String::new(),
            passed: true,
            words: "ran it".into(),
            by_task: None,
            recorded_by: "chief".into(),
        };
        let (dispatcher, project) = (Rc::clone(&w.context.dispatcher), w.project.id);
        let got = w
            .context
            .run(async move {
                dispatcher
                    .check_feature(project, feature, given, check)
                    .await
            })
            .unwrap();
        assert_eq!(got.feature.unwrap().checked.last().unwrap().head, landed);
    }
}

#[test]
fn a_foreign_repository_at_the_copy_path_cannot_certify_its_commit() {
    let w = world();
    let (feature, folder) = w.feature(LEAD);
    let saved = folder.with_extension("original");
    std::fs::rename(&folder, &saved).unwrap();
    std::fs::create_dir(&folder).unwrap();
    let branch = format!("cf/T-{feature}");
    git(&folder, &["init", "-b", &branch]);
    write(&folder, "foreign.txt", "foreign");
    commit(&folder, "foreign commit");
    let foreign = head(&folder);
    let check = cf_ledger::NewCheck {
        head: String::new(),
        passed: true,
        words: "checked".into(),
        by_task: None,
        recorded_by: "chief".into(),
    };
    let (dispatcher, project) = (Rc::clone(&w.context.dispatcher), w.project.id);
    let refused = w
        .context
        .run(async move {
            dispatcher
                .check_feature(project, feature, Some(foreign), check)
                .await
        })
        .unwrap_err()
        .refusal();
    assert_eq!(refused.code, "not-its-commit");
}

#[test]
fn a_failed_landing_is_fixed_and_the_new_commit_gets_its_own_check() {
    let w = world();
    let (feature, folder) = w.feature(LEAD);
    let worker = w.done_under(LEAD, feature, "new.txt", "first");
    w.context
        .accept_task(w.project.id, worker, LEAD, None)
        .unwrap();
    let first = head(&folder);
    w.look(LEAD, feature).unwrap();
    w.land(LEAD, feature).unwrap();
    let record = |passed| cf_ledger::NewCheck {
        head: String::new(),
        passed,
        words: "checked".into(),
        by_task: None,
        recorded_by: "chief".into(),
    };
    let (dispatcher, project) = (Rc::clone(&w.context.dispatcher), w.project.id);
    let checked = w
        .context
        .run(async move {
            dispatcher
                .check_feature(project, feature, None, record(false))
                .await
        })
        .unwrap();
    assert_eq!(checked.state, "working");
    assert_eq!(checked.feature.unwrap().checked[0].head, first);
    write(&folder, "new.txt", "fixed");
    commit(&folder, "fix");
    let second = head(&folder);
    w.look(LEAD, feature).unwrap();
    w.land(LEAD, feature).unwrap();
    let (dispatcher, project) = (Rc::clone(&w.context.dispatcher), w.project.id);
    let checked = w
        .context
        .run(async move {
            dispatcher
                .check_feature(project, feature, None, record(true))
                .await
        })
        .unwrap();
    let view = checked.feature.unwrap();
    assert_eq!(view.landed.last().unwrap().head, second);
    assert_eq!(view.checked.last().unwrap().head, second);
    assert!(view.checked.last().unwrap().independent);
    write(&folder, "new.txt", "another fix");
    commit(&folder, "another fix");
    let third = head(&folder);
    w.look(LEAD, feature).unwrap();
    w.land(LEAD, feature).unwrap();
    let view = w.context.task(w.project.id, feature).task.feature.unwrap();
    assert_eq!(view.landed.last().unwrap().head, third);
    assert_eq!(view.checked.last().unwrap().head, second);
}

type Refused = (String, String);

fn refusal(failed: cf_engine::seams::EngineError) -> Refused {
    let refusal = failed.refusal();
    (refusal.code.to_string(), refusal.to_string())
}

impl World {
    /// `owner` opens a feature of its own, its copy made: its number and its folder.
    fn feature(&self, owner: &str) -> (i64, PathBuf) {
        let (dispatcher, project) = (Rc::clone(&self.context.dispatcher), self.project.id);
        let feature = NewFeature {
            owner: owner.to_owned(),
            requester: owner.to_owned(),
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

    fn look(&self, by: &str, number: i64) -> Result<FeatureLook, Refused> {
        let (dispatcher, project, by) = (
            Rc::clone(&self.context.dispatcher),
            self.project.id,
            by.to_owned(),
        );
        self.context
            .run(async move { dispatcher.look_at_feature(project, number, &by).await })
            .map_err(refusal)
    }

    fn land(&self, by: &str, number: i64) -> Result<LandAnswer, Refused> {
        let (dispatcher, project, by) = (
            Rc::clone(&self.context.dispatcher),
            self.project.id,
            by.to_owned(),
        );
        self.context
            .run(async move { dispatcher.land_feature(project, number, &by).await })
            .map_err(refusal)
    }

    fn landings(&self, number: i64) -> Vec<(String, String, String)> {
        self.context
            .task(self.project.id, number)
            .task
            .feature
            .unwrap()
            .landed
            .into_iter()
            .map(|landing| (landing.head, landing.branch, landing.target_was))
            .collect()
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

    fn told(&self, handle: &str, starts: &str) -> Vec<String> {
        let id = self.context.id(self.project.id, handle);
        self.context
            .inbox(id)
            .into_iter()
            .filter(|message| message.body.starts_with(starts))
            .map(|message| message.body)
            .collect()
    }

    /// A worker's task of `owner`'s under `feature`, its window open in its copy and done:
    /// its number.
    fn done_under(&self, owner: &str, feature: i64, file: &str, text: &str) -> i64 {
        let number = self
            .context
            .create_task(
                self.project.id,
                NewTask {
                    from: owner.to_owned(),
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
        let copy = self
            .context
            .host
            .opened()
            .into_iter()
            .rfind(|open| open.pane.id == pane)
            .map(|open| PathBuf::from(open.cwd))
            .expect("its window");
        write(&copy, file, text);
        self.context.adapter.answer(&handle, "Done");
        self.pass();
        number
    }

    fn pass(&self) {
        for _ in 0..3 {
            self.context.pass().unwrap();
            self.context.settle();
        }
    }
}

/// A refusal of `kind` that touched nothing: the project's folder byte for byte as `before`,
/// no landing's row, no mark.
#[track_caller]
fn refused_with(
    world: &World,
    number: i64,
    said: Result<LandAnswer, Refused>,
    kind: &str,
    before: &Bytes,
) -> String {
    let (code, words) = said.expect_err("refused");
    assert_eq!(code, kind, "{words}");
    assert_eq!(
        &bytes(&world.repo),
        before,
        "the project's folder is as it was"
    );
    assert!(world.landings(number).is_empty(), "no landing's row");
    assert_eq!(world.busy(), 0, "the mark is cleared");
    words
}

fn landed(answer: LandAnswer) -> (String, String, String) {
    match answer {
        LandAnswer::Landed {
            head,
            branch,
            target_was,
            ..
        } => (head, branch, target_was),
        LandAnswer::Held(message) => panic!("held: {}", message.body),
    }
}

#[test]
fn a_clean_look_then_a_landing_fast_forwards_the_projects_branch_with_one_row() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    let h = main_head(&world);
    write(&folder, "src/app.rs", "one\ntwo\nthree\nfour\n");
    write(&folder, "src/new.rs", "fn new() {}\n");
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "Add four"]);
    write(&folder, "README.md", "the app\n");
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "Say what it is"]);
    let x = head(&folder);
    let project_before = bytes(&world.repo);
    let look = world.look(LEAD, feature).expect("looked");
    assert_eq!(
        (
            look.head.as_str(),
            look.target.as_str(),
            look.branch.as_str()
        ),
        (x.as_str(), h.as_str(), "main")
    );
    assert_eq!(look.commits, 2);
    assert_eq!(look.subjects, ["Add four", "Say what it is"]);
    let files: Vec<(String, Option<u64>, Option<u64>)> = look
        .files
        .iter()
        .map(|file| (file.path.clone(), file.added, file.removed))
        .collect();
    assert_eq!(
        files,
        vec![
            ("README.md".to_owned(), Some(1), Some(1)),
            ("src/app.rs".to_owned(), Some(1), Some(0)),
            ("src/new.rs".to_owned(), Some(1), Some(0)),
        ]
    );
    assert_eq!(look.folder, folder.to_string_lossy());
    // A look reads; the project's folder is as it was.
    assert_eq!(bytes(&world.repo), project_before);
    let (head_landed, branch, was) = landed(world.land(LEAD, feature).expect("landed"));
    assert_eq!(
        (head_landed.as_str(), branch.as_str(), was.as_str()),
        (x.as_str(), "main", h.as_str())
    );
    assert_eq!(main_head(&world), x);
    assert_eq!(head(&world.repo), x, "checked out at the feature's head");
    assert_eq!(
        git(
            &world.repo,
            &["rev-list", "--count", "--merges", &format!("{h}..{x}")]
        ),
        "0",
        "no merge commit"
    );
    assert_eq!(
        std::fs::read_to_string(world.repo.join("src/new.rs")).unwrap(),
        "fn new() {}\n"
    );
    assert_eq!(
        world.landings(feature),
        vec![(x.clone(), "main".to_owned(), h)]
    );
    assert_eq!(world.busy(), 0);
    world.context.close();
}

#[test]
fn a_landing_with_no_look_and_after_either_branch_moved_is_refused_and_touches_nothing() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "a\n");
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "a"]);
    let before = bytes(&world.repo);
    let words = refused_with(
        &world,
        feature,
        world.land(LEAD, feature),
        "look-again",
        &before,
    );
    assert_eq!(
        words,
        format!("you have not looked at T-{feature} yet: cf feature look T-{feature}")
    );
    // The feature's branch moved after the look.
    let x = head(&folder);
    world.look(LEAD, feature).expect("looked");
    write(&folder, "src/b.rs", "b\n");
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "b"]);
    let words = refused_with(
        &world,
        feature,
        world.land(LEAD, feature),
        "look-again",
        &before,
    );
    assert_eq!(
        words,
        format!(
            "T-{feature}'s branch moved from {} to {} since you looked at it: cf feature look T-{feature}",
            &x[..7],
            &head(&folder)[..7]
        )
    );
    // The project's branch moved after the look.
    world.look(LEAD, feature).expect("looked");
    let h = main_head(&world);
    write(&world.repo, "notes.md", "the person's\n");
    commit(&world.repo, "the person's own");
    let before = bytes(&world.repo);
    let words = refused_with(
        &world,
        feature,
        world.land(LEAD, feature),
        "look-again",
        &before,
    );
    assert_eq!(
        words,
        format!(
            "main moved from {} to {} since you looked at T-{feature}: cf feature look T-{feature}",
            &h[..7],
            &main_head(&world)[..7]
        )
    );
    // Its look now says it is behind.
    let (code, words) = world.look(LEAD, feature).expect_err("behind");
    assert_eq!(code, "behind-the-project");
    assert_eq!(
        words,
        format!(
            "main has 1 commit T-{feature}'s branch does not: merge main into it in {}, run your checks, then look again",
            folder.display()
        )
    );
    world.context.close();
}

#[test]
fn two_leads_on_overlapping_code_the_second_is_refused_merges_looks_again_and_lands_both_parents_in(
) {
    let world = world();
    let (first, one) = world.feature(LEAD);
    let (second, two) = world.feature(OTHER);
    let h0 = main_head(&world);
    // Both change the same line of the same file.
    write(&one, "src/app.rs", "one\nTWO by lead-1\nthree\n");
    git(&one, &["commit", "-qam", "lead-1's two"]);
    write(&two, "src/app.rs", "one\nTWO by lead-2\nthree\n");
    git(&two, &["commit", "-qam", "lead-2's two"]);
    // Neither lands the other's.
    world.look(LEAD, first).expect("looked");
    world.look(OTHER, second).expect("looked");
    for (by, number) in [(OTHER, first), (LEAD, second), ("chief", first)] {
        let (code, _) = world.land(by, number).expect_err("not its own");
        assert_eq!(code, "not-your-feature", "{by} on T-{number}");
        let (code, _) = world.look(by, number).expect_err("not its own");
        assert_eq!(code, "not-your-feature", "{by} on T-{number}");
    }
    let x1 = head(&one);
    landed(world.land(LEAD, first).expect("the first lands"));
    assert_eq!(main_head(&world), x1);
    // The second's landing is refused: main moved since its look.
    let before = bytes(&world.repo);
    let (code, words) = world.land(OTHER, second).expect_err("look again");
    assert_eq!(code, "look-again", "{words}");
    assert_eq!(bytes(&world.repo), before);
    assert!(world.landings(second).is_empty());
    let (code, _) = world.look(OTHER, second).expect_err("behind");
    assert_eq!(code, "behind-the-project");
    // Its owner merges main into its feature, mends the conflict, and looks again.
    let merged = git_in(&two, &["merge", "-q", "--no-edit", "main"]);
    assert_ne!(merged.code, 0, "the two overlap");
    write(&two, "src/app.rs", "one\nTWO by both\nthree\n");
    git(&two, &["commit", "-qam", "Merge main into T-2"]);
    let x2 = head(&two);
    let look = world.look(OTHER, second).expect("looked again");
    assert_eq!(look.target, x1, "against main as it is now");
    // What would now merge: its own change, and its merge, on top of the first's.
    assert_eq!(look.subjects, ["lead-2's two", "Merge main into T-2"]);
    assert_eq!(look.files.len(), 1);
    assert_eq!(look.files[0].path, "src/app.rs");
    let (head_landed, _, was) = landed(world.land(OTHER, second).expect("the second lands"));
    assert_eq!(
        (head_landed.as_str(), was.as_str()),
        (x2.as_str(), x1.as_str())
    );
    assert_eq!(main_head(&world), x2);
    let parents = git(&world.repo, &["rev-list", "--parents", "-n", "1", &x2]);
    let parents: Vec<&str> = parents.split_whitespace().skip(1).collect();
    assert_eq!(parents.len(), 2, "the merge of both");
    for (parent, of) in [(&x1, "the first's"), (&head(&two), "the second's")] {
        assert!(
            git_in(
                &world.repo,
                &["merge-base", "--is-ancestor", parent, "main"]
            )
            .code
                == 0,
            "{of} is in main"
        );
    }
    assert!(git_in(&world.repo, &["merge-base", "--is-ancestor", &h0, "main"]).code == 0);
    assert_eq!(
        std::fs::read_to_string(world.repo.join("src/app.rs")).unwrap(),
        "one\nTWO by both\nthree\n"
    );
    assert_eq!(world.landings(first).len(), 1);
    assert_eq!(world.landings(second).len(), 1);
    world.context.close();
}

#[test]
fn neither_lead_accepts_the_others_work_into_its_feature() {
    let world = world();
    let (first, _) = world.feature(LEAD);
    let task = world.done_under(LEAD, first, "worker.txt", "x\n");
    for by in [OTHER, "chief"] {
        let refused = world
            .context
            .accept_task(world.project.id, task, by, None)
            .expect_err("not its decider");
        assert_eq!(refused.refusal().code, "not-yours-to-decide", "{by}");
    }
    assert_eq!(
        world.context.task(world.project.id, task).task.state,
        "done"
    );
    world.context.close();
}

#[test]
fn files_not_committed_in_the_features_folder_refuse_the_look_and_are_named() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/app.rs", "changed\n");
    write(&folder, "src/loose.rs", "loose\n");
    let (code, words) = world.look(LEAD, feature).expect_err("uncommitted");
    assert_eq!(code, "feature-uncommitted");
    assert_eq!(
        words,
        format!(
            "2 files in T-{feature}'s folder are not committed (src/app.rs, src/loose.rs): commit them, then look"
        )
    );
    assert!(world
        .context
        .task(world.project.id, feature)
        .task
        .feature
        .unwrap()
        .looked
        .is_none());
    world.context.close();
}

#[test]
fn the_persons_own_uncommitted_and_untracked_files_in_the_way_make_git_refuse_and_stay() {
    // The person's own edit of a file the landing changes, with `merge.autoStash` on; and an
    // untracked file where the landing would write one.
    for (path, words) in [
        ("src/app.rs", "the person's edit\n"),
        ("src/new.rs", "the person's own new file\n"),
    ] {
        let world = world();
        let (feature, folder) = world.feature(LEAD);
        write(&folder, "src/app.rs", "one\ntwo\nthree\nfour\n");
        write(&folder, "src/new.rs", "fn new() {}\n");
        git(&folder, &["add", "-A"]);
        git(&folder, &["commit", "-qm", "four"]);
        world.look(LEAD, feature).expect("looked");
        write(&world.repo, path, words);
        git(&world.repo, &["config", "merge.autoStash", "true"]);
        let before = bytes(&world.repo);
        let said = refused_with(
            &world,
            feature,
            world.land(LEAD, feature),
            "git-refused",
            &before,
        );
        assert!(said.contains(path), "{path}: {said}");
        assert!(
            !said.to_lowercase().contains("error"),
            "no words of git's: {said}"
        );
        world.context.close();
    }
}

#[test]
fn the_project_detached_at_the_same_commit_is_refused_before_git() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "a\n");
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "a"]);
    world.look(LEAD, feature).expect("looked");
    let h = main_head(&world);
    git(&world.repo, &["checkout", "-q", "--detach", &h]);
    let before = bytes(&world.repo);
    let words = refused_with(
        &world,
        feature,
        world.land(LEAD, feature),
        "no-branch",
        &before,
    );
    assert!(words.contains("no branch checked out"), "{words}");
    world.context.close();
}

#[test]
fn a_carried_file_in_the_features_history_its_own_or_a_brought_tasks_is_refused() {
    for whose in ["the feature's own", "a task's brought into it"] {
        let world = world();
        let (feature, folder) = world.feature(LEAD);
        let copy = if whose == "the feature's own" {
            world
                .context
                .ledger
                .borrow()
                .copies(world.project.id)
                .unwrap()
                .into_iter()
                .find(|row| row.task_number == feature)
                .unwrap()
                .id
        } else {
            let task = world.done_under(LEAD, feature, "worker.txt", "x\n");
            world
                .context
                .accept_task(world.project.id, task, LEAD, None)
                .expect("accepted");
            world
                .context
                .ledger
                .borrow()
                .copies(world.project.id)
                .unwrap()
                .into_iter()
                .find(|row| row.task_number == task)
                .unwrap()
                .id
        };
        world
            .context
            .ledger
            .borrow()
            .sqlite()
            .execute(
                "UPDATE copy SET carried_ever = '[\"secret.env\"]' WHERE id = ?",
                [copy],
            )
            .unwrap();
        // Added and removed again on the feature's branch: still in its history.
        write(&folder, "secret.env", "TOKEN=1\n");
        git(&folder, &["add", "-f", "secret.env"]);
        git(&folder, &["commit", "-qm", "with the secret"]);
        git(&folder, &["rm", "-q", "--cached", "secret.env"]);
        git(&folder, &["commit", "-qm", "without it"]);
        std::fs::remove_file(folder.join("secret.env")).unwrap();
        world.look(LEAD, feature).expect("looked");
        let before = bytes(&world.repo);
        let words = refused_with(
            &world,
            feature,
            world.land(LEAD, feature),
            "carried-in-branch",
            &before,
        );
        assert!(words.contains("secret.env"), "{whose}: {words}");
        world.context.close();
    }
}

#[test]
fn a_long_list_of_carried_paths_is_batched_for_windows_when_accepting() {
    let world = world();
    let (feature, _) = world.feature(LEAD);
    let task = world.done_under(LEAD, feature, "worker.txt", "x\n");
    let paths: Vec<String> = (0..300)
        .map(|i| format!("carried/{i:04}-{}", "x".repeat(120)))
        .collect();
    let copy = world
        .context
        .ledger
        .borrow()
        .copies(world.project.id)
        .unwrap()
        .into_iter()
        .find(|row| row.task_number == task)
        .unwrap()
        .id;
    world
        .context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE copy SET carried_ever = ? WHERE id = ?",
            rusqlite::params![serde_json::to_string(&paths).unwrap(), copy],
        )
        .unwrap();
    world
        .context
        .accept_task(world.project.id, task, LEAD, None)
        .expect("the paths do not touch this change");
    let words = world.context.copies.words();
    for subcommand in ["rev-list", "ls-tree"] {
        let calls: Vec<_> = words
            .iter()
            .filter(|args| {
                args.iter().any(|s| s == subcommand) && args.iter().any(|s| paths.contains(s))
            })
            .collect();
        assert!(!calls.is_empty());
        let mut seen = Vec::new();
        for args in calls {
            let windows_units: usize = args
                .iter()
                .map(|arg| 2 * arg.encode_utf16().count() + 3)
                .sum();
            assert!(
                windows_units < 30_000,
                "{subcommand} has {windows_units} encoded units"
            );
            seen.extend(args.iter().filter(|arg| paths.contains(arg)).cloned());
        }
        assert_eq!(seen, paths);
    }
    world.context.close();
}

#[test]
fn a_long_list_of_carried_paths_is_batched_for_windows_when_landing() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "a\n");
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "a"]);
    let paths: Vec<String> = (0..300)
        .map(|i| format!("carried/{i:04}-{}", "x".repeat(120)))
        .collect();
    let copy = world
        .context
        .ledger
        .borrow()
        .copies(world.project.id)
        .unwrap()
        .into_iter()
        .find(|row| row.task_number == feature)
        .unwrap()
        .id;
    world
        .context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE copy SET carried_ever = ? WHERE id = ?",
            rusqlite::params![serde_json::to_string(&paths).unwrap(), copy],
        )
        .unwrap();
    world.look(LEAD, feature).unwrap();
    world
        .land(LEAD, feature)
        .expect("the paths do not touch this change");
    let words = world.context.copies.words();
    for subcommand in ["rev-list", "ls-tree"] {
        let calls: Vec<_> = words
            .iter()
            .filter(|args| {
                args.iter().any(|s| s == subcommand) && args.iter().any(|s| paths.contains(s))
            })
            .collect();
        assert!(!calls.is_empty());
        let mut seen = Vec::new();
        for args in calls {
            let windows_units: usize = args
                .iter()
                .map(|arg| 2 * arg.encode_utf16().count() + 3)
                .sum();
            assert!(
                windows_units < 30_000,
                "{subcommand} has {windows_units} encoded units"
            );
            seen.extend(args.iter().filter(|arg| paths.contains(arg)).cloned());
        }
        assert_eq!(seen, paths);
    }
    world.context.close();
}

#[test]
fn approval_of_an_earlier_look_never_lands_a_later_look() {
    let world = world_gated(true);
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "first\n");
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "first"]);
    world.look(LEAD, feature).unwrap();
    let LandAnswer::Held(held) = world.land(LEAD, feature).unwrap() else {
        panic!("held")
    };
    write(&folder, "src/a.rs", "first and second\n");
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "second"]);
    world.look(LEAD, feature).unwrap();
    let before = bytes(&world.repo);
    let dispatcher = Rc::clone(&world.context.dispatcher);
    world
        .context
        .run(async move { dispatcher.approve_landing(held.id).await })
        .unwrap();
    assert_eq!(bytes(&world.repo), before);
    assert!(world.landings(feature).is_empty());
    assert!(world.told(LEAD, "The person approved")[0].contains("cf feature look"));
    world.context.close();
}

fn feature_with_two_commits(world: &World) -> (i64, String, String) {
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "first\n");
    let middle = commit(&folder, "first");
    write(&folder, "src/a.rs", "second\n");
    let end = commit(&folder, "second");
    (feature, middle, end)
}

#[test]
fn a_landing_rechecks_the_target_after_its_earlier_git_checks() {
    let world = world();
    let (feature, middle, _) = feature_with_two_commits(&world);
    world.look(LEAD, feature).unwrap();
    *world.context.copies.advance_after_sparse.borrow_mut() = Some(middle.clone());
    let (code, _) = world
        .land(LEAD, feature)
        .expect_err("the branch moved before the final check");
    assert_eq!(code, "look-again");
    assert_eq!(main_head(&world), middle);
    assert!(world.landings(feature).is_empty());
    world.context.close();
}

#[test]
fn a_landing_rechecks_the_feature_tip_after_its_earlier_git_checks() {
    let world = world();
    let (feature, middle, _) = feature_with_two_commits(&world);
    world.look(LEAD, feature).unwrap();
    *world.context.copies.move_source_after_sparse.borrow_mut() =
        Some((format!("refs/heads/cf/T-{feature}"), middle.clone()));
    let (code, _) = world.land(LEAD, feature).expect_err("feature tip moved");
    assert_eq!(code, "look-again");
    assert!(world.landings(feature).is_empty());
    world.context.close();
}

#[test]
fn a_landing_never_records_the_wrong_old_head_when_the_target_moves_at_merge() {
    let world = world();
    let (feature, middle, end) = feature_with_two_commits(&world);
    world.look(LEAD, feature).unwrap();
    *world.context.copies.advance_before_merge.borrow_mut() = Some(middle);
    let result = world.land(LEAD, feature);
    assert!(
        result.is_err(),
        "the actual transition did not begin at the look"
    );
    assert_eq!(main_head(&world), end);
    assert!(world.landings(feature).is_empty());
    world.context.close();
}

#[test]
fn an_accept_never_records_the_wrong_old_head_when_the_target_moves_at_merge() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    let task = world.done_under(LEAD, feature, "worker.txt", "first\n");
    let copy = world
        .context
        .ledger
        .borrow()
        .copies(world.project.id)
        .unwrap()
        .into_iter()
        .find(|row| row.task_number == task)
        .unwrap();
    let task_folder = PathBuf::from(copy.folder.unwrap());
    let middle = commit(&task_folder, "first");
    write(&task_folder, "worker.txt", "second\n");
    let end = commit(&task_folder, "second");
    *world.context.copies.advance_before_merge.borrow_mut() = Some(middle);
    let result = world
        .context
        .accept_task(world.project.id, task, LEAD, None);
    assert!(
        result.is_err(),
        "the actual transition did not begin at the expected target: {result:?}; target reflog: {}; git calls: {:?}",
        git(&folder, &["reflog", "show", "--format=%H %gs", "HEAD"]),
        world.context.copies.words().into_iter().filter(|args| args.iter().any(|arg| arg == "merge" || arg == "merge-base")).collect::<Vec<_>>()
    );
    assert_eq!(head(&folder), end);
    assert_eq!(
        world.context.task(world.project.id, task).task.state,
        "done"
    );
    world.context.close();
}

#[test]
fn an_accept_rechecks_the_source_tip_before_the_fast_forward() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    let task = world.done_under(LEAD, feature, "worker.txt", "first\n");
    let copy = world
        .context
        .ledger
        .borrow()
        .copies(world.project.id)
        .unwrap()
        .into_iter()
        .find(|row| row.task_number == task)
        .unwrap();
    let task_folder = PathBuf::from(copy.folder.unwrap());
    let middle = commit(&task_folder, "first");
    write(&task_folder, "worker.txt", "second\n");
    commit(&task_folder, "second");
    let before = head(&folder);
    *world
        .context
        .copies
        .move_source_after_candidate
        .borrow_mut() = Some((format!("refs/heads/cf/T-{task}"), middle));
    let result = world
        .context
        .accept_task(world.project.id, task, LEAD, None);
    assert!(
        result.is_err(),
        "the source moved before the final check: {result:?}"
    );
    assert_eq!(head(&folder), before);
    assert_eq!(
        world.context.task(world.project.id, task).task.state,
        "done"
    );
    world.context.close();
}

#[test]
fn with_approval_on_a_landing_is_held_then_lands_once_approved() {
    let world = world_gated(true);
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "a\n");
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "a"]);
    let x = head(&folder);
    let h = main_head(&world);
    world.look(LEAD, feature).expect("looked");
    let held = match world.land(LEAD, feature).expect("held") {
        LandAnswer::Held(message) => message,
        LandAnswer::Landed { .. } => panic!("the gate holds it"),
    };
    assert_eq!(held.state, "gated");
    assert_eq!(main_head(&world), h, "nothing landed while held");
    let dispatcher = Rc::clone(&world.context.dispatcher);
    let id = held.id;
    let approved = world
        .context
        .run(async move { dispatcher.approve_landing(id).await })
        .expect("approved");
    assert_eq!(approved.state, "read");
    assert_eq!(main_head(&world), x);
    assert_eq!(
        world.landings(feature),
        vec![(x.clone(), "main".to_owned(), h.clone())]
    );
    assert_eq!(
        world.told(LEAD, "The person approved"),
        vec![format!(
            "The person approved T-{feature}'s landing: main is at {} now, from {}.",
            &x[..7],
            &h[..7]
        )]
    );
    world.context.close();
}

#[test]
fn with_approval_on_a_landing_approved_after_the_project_moved_lands_nothing_and_says_look_again() {
    let world = world_gated(true);
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "a\n");
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-qm", "a"]);
    world.look(LEAD, feature).expect("looked");
    let LandAnswer::Held(held) = world.land(LEAD, feature).expect("held") else {
        panic!("held");
    };
    write(&world.repo, "notes.md", "the person's\n");
    commit(&world.repo, "the person's own");
    let before = bytes(&world.repo);
    let dispatcher = Rc::clone(&world.context.dispatcher);
    let id = held.id;
    world
        .context
        .run(async move { dispatcher.approve_landing(id).await })
        .expect("approved");
    assert_eq!(bytes(&world.repo), before);
    assert!(world.landings(feature).is_empty());
    assert_eq!(world.busy(), 0);
    let told = world.told(LEAD, "The person approved");
    assert_eq!(told.len(), 1);
    assert!(
        told[0].contains("nothing landed") && told[0].contains("cf feature look"),
        "{}",
        told[0]
    );
    world.context.close();
}

fn test_marked_merge(folder: &Path, head: &str, action: &str) {
    let said = git_in_with_action(
        folder,
        &[
            "-c",
            "core.logAllRefUpdates=always",
            "merge",
            "--ff-only",
            "--no-overwrite-ignore",
            "--no-autostash",
            head,
        ],
        Some(action),
    );
    assert_eq!(said.code, 0, "{}", said.err);
}

#[test]
fn a_stopped_landing_is_recovered_after_a_later_project_commit() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "a\n");
    let x = commit(&folder, "a");
    let h = main_head(&world);
    world.look(LEAD, feature).unwrap();
    let plan = world
        .context
        .ledger
        .borrow_mut()
        .begin_landing(world.project.id, feature, LEAD, false)
        .unwrap();
    let cf_ledger::LandingPlan::Land { copy, .. } = plan else {
        panic!("started")
    };
    let id: String = world
        .context
        .ledger
        .borrow()
        .sqlite()
        .query_row(
            "SELECT id FROM landing_attempt WHERE copy_id = ? ORDER BY rowid DESC LIMIT 1",
            [copy.id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| "old-build-has-no-attempt".into());
    test_marked_merge(&world.repo, &x, &format!("consensflow-land:{id}"));
    write(&world.repo, "notes.md", "the person's later work\n");
    commit(&world.repo, "the person's later commit");
    let latest = main_head(&world);
    let dispatcher = Rc::clone(&world.context.dispatcher);
    world
        .context
        .run(async move { dispatcher.tell_stopped_accepts().await })
        .unwrap();
    assert_eq!(main_head(&world), latest);
    assert_eq!(world.landings(feature), vec![(x, "main".into(), h)]);
    world.context.close();
}

#[test]
fn a_persons_fast_forward_is_not_recorded_as_a_leads_landing() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "a\n");
    let x = commit(&folder, "a");
    world.look(LEAD, feature).unwrap();
    git(&world.repo, &["merge", "-q", "--ff-only", &x]);
    let before = bytes(&world.repo);
    let (code, _) = world.land(LEAD, feature).expect_err("the branch moved");
    assert_eq!(code, "look-again");
    assert_eq!(bytes(&world.repo), before);
    assert!(world.landings(feature).is_empty());
    world.context.close();
}

#[test]
fn a_later_look_does_not_replace_an_open_landing_attempt() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "first\n");
    commit(&folder, "first");
    let old_target = main_head(&world);
    world.look(LEAD, feature).unwrap();
    assert!(matches!(
        world
            .context
            .ledger
            .borrow_mut()
            .begin_landing(world.project.id, feature, LEAD, false)
            .unwrap(),
        cf_ledger::LandingPlan::Land { .. }
    ));
    write(&folder, "src/a.rs", "later\n");
    commit(&folder, "later");
    world.look(LEAD, feature).unwrap();
    let (code, _) = world
        .land(LEAD, feature)
        .expect_err("the approved head moved");
    assert_eq!(code, "look-again");
    assert_eq!(main_head(&world), old_target);
    assert!(world.landings(feature).is_empty());
    world.context.close();
}

#[test]
fn an_approved_landing_stopped_before_git_is_completed_on_restart() {
    let world = world_gated(true);
    let (feature, folder) = world.feature(LEAD);
    write(&folder, "src/a.rs", "a\n");
    let x = commit(&folder, "a");
    let h = main_head(&world);
    world.look(LEAD, feature).unwrap();
    let LandAnswer::Held(message) = world.land(LEAD, feature).unwrap() else {
        panic!("held")
    };
    world
        .context
        .ledger
        .borrow_mut()
        .approve_landing(message.id, "human")
        .unwrap();
    let dispatcher = Rc::clone(&world.context.dispatcher);
    world
        .context
        .run(async move { dispatcher.tell_stopped_accepts().await })
        .unwrap();
    assert_eq!(main_head(&world), x);
    assert_eq!(world.landings(feature), vec![(x, "main".into(), h)]);
    world.context.close();
}

#[test]
fn a_leads_integrator_task_under_its_feature_is_taken_and_opens_in_the_features_folder() {
    let world = world();
    let (feature, folder) = world.feature(LEAD);
    let number = world
        .context
        .create_task(
            world.project.id,
            NewTask {
                from: LEAD.to_owned(),
                pool: Some("integrator".to_owned()),
                tier: Some("standard".to_owned()),
                feature: Some(feature),
                body: "Merge main in and run the suites".to_owned(),
                ..NewTask::default()
            },
        )
        .task
        .number;
    world.pass();
    let handle = world
        .context
        .task(world.project.id, number)
        .task
        .assignee
        .expect("a window");
    let pane = format!("p{}-{handle}", world.project.id);
    let cwd = world
        .context
        .host
        .opened()
        .into_iter()
        .rfind(|open| open.pane.id == pane)
        .map(|open| PathBuf::from(open.cwd))
        .expect("its window");
    assert_eq!(
        cf_base::file::real_path(&cwd),
        cf_base::file::real_path(&folder)
    );
    world.context.close();
}

#[test]
fn first_reftable_entry_records_a_direct_landing() {
    let Some(w) = world_format(false, true) else {
        return;
    };
    git(&w.repo, &["config", "core.logAllRefUpdates", "false"]);
    git(&w.repo, &["switch", "-qc", "delivery"]);
    assert_eq!(
        git_in(&w.repo, &["reflog", "exists", "refs/heads/delivery"]).code,
        1
    );
    let (f, feature) = w.feature(LEAD);
    write(&feature, "work.txt", "new work\n");
    let x = commit(&feature, "feature work");
    let h = head(&w.repo);
    w.look(LEAD, f).unwrap();
    w.land(LEAD, f).unwrap();
    assert_eq!(w.landings(f), vec![(x, "delivery".into(), h)]);
    assert_eq!(w.busy(), 0);
    w.context.close();
}

#[test]
fn first_reftable_entry_recovers_an_approved_landing_after_a_later_commit() {
    let Some(w) = world_format(true, true) else {
        return;
    };
    git(&w.repo, &["config", "core.logAllRefUpdates", "false"]);
    git(&w.repo, &["switch", "-qc", "delivery"]);
    let (f, feature) = w.feature(LEAD);
    write(&feature, "work.txt", "new work\n");
    let x = commit(&feature, "feature work");
    let h = head(&w.repo);
    w.look(LEAD, f).unwrap();
    let LandAnswer::Held(note) = w.land(LEAD, f).unwrap() else {
        panic!("expected gate")
    };
    w.context.copies.fail_after_marked_merge.set(true);
    let d = Rc::clone(&w.context.dispatcher);
    w.context
        .run(async move { d.approve_landing(note.id).await })
        .unwrap();
    assert_eq!(head(&w.repo), x);
    assert_eq!(w.busy(), 1);
    write(&w.repo, "later.txt", "later work\n");
    let later = commit(&w.repo, "later");
    let d = Rc::clone(&w.context.dispatcher);
    w.context
        .run(async move { d.tell_stopped_accepts().await })
        .unwrap();
    assert_eq!(head(&w.repo), later);
    assert_eq!(w.landings(f), vec![(x, "delivery".into(), h)]);
    assert_eq!(w.busy(), 0);
    w.context.close();
}

#[test]
fn a_cancelled_feature_keeps_proof_of_a_completed_landing() {
    let w = world();
    let (f, feature) = w.feature(LEAD);
    write(&feature, "work.txt", "feature work\n");
    let x = commit(&feature, "work");
    let h = head(&w.repo);
    w.look(LEAD, f).unwrap();
    let cf_ledger::LandingPlan::Land { copy, .. } = w
        .context
        .ledger
        .borrow_mut()
        .begin_landing(w.project.id, f, LEAD, false)
        .unwrap()
    else {
        panic!("expected direct")
    };
    let attempt = w
        .context
        .ledger
        .borrow()
        .landing_attempt(copy.id)
        .unwrap()
        .unwrap();
    test_marked_merge(&w.repo, &x, &format!("consensflow-land:{}", attempt.id));
    w.context
        .ledger
        .borrow_mut()
        .cancel_task(w.project.id, f, "human")
        .unwrap();
    let d = Rc::clone(&w.context.dispatcher);
    w.context
        .run(async move { d.tell_stopped_accepts().await })
        .unwrap();
    assert_eq!(w.landings(f), vec![(x, "main".into(), h)]);
    assert_eq!(w.busy(), 0);
    w.context.close();
}

#[test]
fn a_cancelled_unlanded_feature_does_not_prevent_later_recovery() {
    let w = world();
    let (f, feature) = w.feature(LEAD);
    write(&feature, "first.txt", "first\n");
    let first = commit(&feature, "first");
    w.look(LEAD, f).unwrap();
    let cf_ledger::LandingPlan::Land { .. } = w
        .context
        .ledger
        .borrow_mut()
        .begin_landing(w.project.id, f, LEAD, false)
        .unwrap()
    else {
        panic!("expected direct")
    };
    let (other, second) = w.feature(OTHER);
    write(&second, "second.txt", "second\n");
    let x = commit(&second, "second");
    let h = head(&w.repo);
    w.look(OTHER, other).unwrap();
    let cf_ledger::LandingPlan::Land { .. } = w
        .context
        .ledger
        .borrow_mut()
        .begin_landing(w.project.id, other, OTHER, false)
        .unwrap()
    else {
        panic!("expected direct")
    };
    w.context
        .ledger
        .borrow_mut()
        .cancel_task(w.project.id, f, "human")
        .unwrap();
    let before = w.context.copies.asked.borrow().len();
    let d = Rc::clone(&w.context.dispatcher);
    w.context
        .run(async move { d.tell_stopped_accepts().await })
        .unwrap();
    let asked = w.context.copies.asked.borrow();
    let merges: Vec<_> = asked[before..]
        .iter()
        .filter(|(_, args)| args.iter().any(|arg| arg == "--ff-only"))
        .collect();
    assert_eq!(merges.len(), 1);
    assert!(!merges[0].1.contains(&first));
    assert!(w.landings(f).is_empty());
    assert_eq!(w.landings(other), vec![(x, "main".into(), h)]);
    assert_eq!(w.busy(), 0);
    drop(asked);
    w.context.close();
}

#[test]
fn a_broken_stopped_record_does_not_block_the_next_copy() {
    let w = world();
    let (f, feature) = w.feature(LEAD);
    write(&feature, "first.txt", "first\n");
    commit(&feature, "first");
    w.look(LEAD, f).unwrap();
    let cf_ledger::LandingPlan::Land { copy, .. } = w
        .context
        .ledger
        .borrow_mut()
        .begin_landing(w.project.id, f, LEAD, false)
        .unwrap()
    else {
        panic!("expected direct")
    };
    w.context
        .ledger
        .borrow()
        .sqlite()
        .execute(
            "UPDATE landing_attempt SET owner = 'missing-owner' WHERE copy_id = ?",
            [copy.id],
        )
        .unwrap();
    let (other, second) = w.feature(OTHER);
    write(&second, "second.txt", "second\n");
    let x = commit(&second, "second");
    let h = head(&w.repo);
    w.look(OTHER, other).unwrap();
    let cf_ledger::LandingPlan::Land { .. } = w
        .context
        .ledger
        .borrow_mut()
        .begin_landing(w.project.id, other, OTHER, false)
        .unwrap()
    else {
        panic!("expected direct")
    };
    let d = Rc::clone(&w.context.dispatcher);
    assert!(w
        .context
        .run(async move { d.tell_stopped_accepts().await })
        .is_err());
    assert_eq!(w.landings(other), vec![(x, "main".into(), h)]);
    w.context.close();
}

#[test]
fn a_first_reftable_entry_without_a_predecessor_keeps_the_attempt() {
    let Some(w) = world_format(true, true) else {
        return;
    };
    git(&w.repo, &["config", "core.logAllRefUpdates", "false"]);
    git(&w.repo, &["switch", "-qc", "delivery"]);
    let (f, feature) = w.feature(LEAD);
    write(&feature, "work.txt", "feature\n");
    let x = commit(&feature, "work");
    w.look(LEAD, f).unwrap();
    let LandAnswer::Held(note) = w.land(LEAD, f).unwrap() else {
        panic!("expected gate")
    };
    let approved = w
        .context
        .ledger
        .borrow_mut()
        .approve_landing(note.id, "human")
        .unwrap();
    let attempt = w
        .context
        .ledger
        .borrow()
        .landing_attempt(approved.copy.id)
        .unwrap()
        .unwrap();
    // An older version may have stopped after its first logged update, with no base entry.
    test_marked_merge(&w.repo, &x, &format!("consensflow-land:{}", attempt.id));
    write(&w.repo, "later.txt", "later\n");
    let later = commit(&w.repo, "later");
    let d = Rc::clone(&w.context.dispatcher);
    w.context
        .run(async move { d.tell_stopped_accepts().await })
        .unwrap();
    assert_eq!(head(&w.repo), later);
    assert!(w.landings(f).is_empty());
    assert!(w
        .context
        .ledger
        .borrow()
        .landing_attempt(approved.copy.id)
        .unwrap()
        .is_some());
    assert_eq!(w.busy(), 1);
    w.context.close();
}

#[test]
fn a_successful_merge_without_its_action_stays_pending_across_restart() {
    let Some(w) = world_format(false, true) else {
        return;
    };
    git(&w.repo, &["config", "core.logAllRefUpdates", "false"]);
    git(&w.repo, &["switch", "-qc", "delivery"]);
    let (f, feature) = w.feature(LEAD);
    write(&feature, "work.txt", "feature\n");
    let x = commit(&feature, "work");
    w.look(LEAD, f).unwrap();
    w.context.copies.omit_marked_action.set(true);
    let result = w.land(LEAD, f);
    assert!(matches!(result, Err((ref code, _)) if code == "landing-unverified"));
    assert_eq!(head(&w.repo), x);
    assert!(w.landings(f).is_empty());
    assert_eq!(w.busy(), 1);
    let d = Rc::clone(&w.context.dispatcher);
    w.context
        .run(async move { d.tell_stopped_accepts().await })
        .unwrap();
    assert_eq!(head(&w.repo), x);
    assert!(w.landings(f).is_empty());
    assert_eq!(w.busy(), 1);
    w.context.close();
}
#[test]
fn t2559_base_write_failure_precedes_merge() {
    let w = world_format(false, true).unwrap();
    git(&w.repo, &["config", "core.logAllRefUpdates", "false"]);
    git(&w.repo, &["switch", "-qc", "delivery"]);
    let (f, _, _) = feature_with_two_commits(&w);
    let before = bytes(&w.repo);
    w.look(LEAD, f).unwrap();
    *w.context.copies.broken.borrow_mut() = Some("write".into());
    let start = w.context.copies.asked.borrow().len();
    let error = w.land(LEAD, f).unwrap_err();
    let asked = w.context.copies.asked.borrow();
    let args = &asked[start..];
    let write_tried = args.iter().any(|(_, a)| a.iter().any(|s| s == "write"));
    let merge_tried = args.iter().any(|(_, a)| a.iter().any(|s| s == "--ff-only"));
    assert!(
        error.0 == "git-failed"
            && write_tried
            && !merge_tried
            && bytes(&w.repo) == before
            && w.landings(f).is_empty()
            && w.busy() == 0
    );
}

#[test]
fn t2559_fresh_look_after_target_advanced_while_establishing_base() {
    let w = world_format(false, true).unwrap();
    git(&w.repo, &["config", "core.logAllRefUpdates", "false"]);
    git(&w.repo, &["switch", "-qc", "delivery"]);
    let (f, m, x) = feature_with_two_commits(&w);
    w.look(LEAD, f).unwrap();
    *w.context.copies.advance_after_sparse.borrow_mut() = Some(m.clone());
    let stale = w.land(LEAD, f).unwrap_err();
    assert_eq!(stale.0, "look-again");
    assert_eq!(head(&w.repo), m);
    w.look(LEAD, f).unwrap();
    let retried = w.land(LEAD, f);
    assert!(retried.is_ok() && w.landings(f) == vec![(x, "delivery".into(), m)] && w.busy() == 0);
}

#[test]
fn t2559_cancelled_direct_retry_reconciles_existing_proof() {
    let w = world();
    let (f, _, x) = feature_with_two_commits(&w);
    w.look(LEAD, f).unwrap();
    w.context.copies.fail_after_marked_merge.set(true);
    assert_eq!(w.land(LEAD, f).unwrap_err().0, "landing-unverified");
    assert_eq!(head(&w.repo), x);
    w.context
        .ledger
        .borrow_mut()
        .cancel_task(w.project.id, f, "human")
        .unwrap();
    let retried = w.land(LEAD, f);
    let busy = w.busy();
    let count = w.landings(f).len();
    let d = Rc::clone(&w.context.dispatcher);
    w.context
        .run(async move { d.tell_stopped_accepts().await })
        .unwrap();
    assert!(retried.is_ok() && count == 1 && busy == 0);
}

#[test]
fn t2559_unreadable_copy_does_not_block_recovery_of_next_copy() {
    let w = world();
    let (f, _, _) = feature_with_two_commits(&w);
    w.look(LEAD, f).unwrap();
    let cf_ledger::LandingPlan::Land { copy, .. } = w
        .context
        .ledger
        .borrow_mut()
        .begin_landing(w.project.id, f, LEAD, false)
        .unwrap()
    else {
        panic!("direct")
    };
    let (other, second) = w.feature(OTHER);
    write(&second, "second.txt", "second\n");
    let x = commit(&second, "second");
    w.look(OTHER, other).unwrap();
    let cf_ledger::LandingPlan::Land {
        copy: second_copy, ..
    } = w
        .context
        .ledger
        .borrow_mut()
        .begin_landing(w.project.id, other, OTHER, false)
        .unwrap()
    else {
        panic!("direct")
    };
    let a = w
        .context
        .ledger
        .borrow()
        .landing_attempt(second_copy.id)
        .unwrap()
        .unwrap();
    test_marked_merge(&w.repo, &x, &format!("consensflow-land:{}", a.id));
    w.context
        .ledger
        .borrow()
        .sqlite()
        .execute("UPDATE copy SET carried = '[{}]' WHERE id = ?", [copy.id])
        .unwrap();
    let d = Rc::clone(&w.context.dispatcher);
    let r = w.context.run(async move { d.tell_stopped_accepts().await });
    let count: i64 = w
        .context
        .ledger
        .borrow()
        .sqlite()
        .query_row("SELECT count(*) FROM feature_landing", [], |row| row.get(0))
        .unwrap();
    assert!(r.is_err() && count == 1 && w.busy() == 1);
}

#[test]
fn t2560_cancelled_unlanded_owner_retry_clears_mark_without_git_write() {
    let w = world();
    let (f, _, _) = feature_with_two_commits(&w);
    w.look(LEAD, f).unwrap();
    w.context
        .ledger
        .borrow_mut()
        .begin_landing(w.project.id, f, LEAD, false)
        .unwrap();
    w.context
        .ledger
        .borrow_mut()
        .cancel_task(w.project.id, f, "human")
        .unwrap();
    let before = bytes(&w.repo);
    let start = w.context.copies.asked.borrow().len();
    assert_eq!(w.land(LEAD, f).unwrap_err().0, "invalid-transition");
    assert_eq!(bytes(&w.repo), before);
    assert!(w.landings(f).is_empty());
    assert_eq!(w.busy(), 0);
    assert!(!w.context.copies.asked.borrow()[start..]
        .iter()
        .any(|(_, args)| args.iter().any(|arg| arg == "--ff-only")));
}

#[test]
fn t2560_another_owner_cannot_reconcile_a_pending_landing() {
    let w = world();
    let (f, _, x) = feature_with_two_commits(&w);
    w.look(LEAD, f).unwrap();
    w.context.copies.fail_after_marked_merge.set(true);
    assert_eq!(w.land(LEAD, f).unwrap_err().0, "landing-unverified");
    assert!(w.land(OTHER, f).is_err());
    assert_eq!(head(&w.repo), x);
    assert!(w.landings(f).is_empty());
    assert_eq!(w.busy(), 1);
    assert!(w.land(LEAD, f).is_ok());
    assert_eq!(w.landings(f).len(), 1);
    assert_eq!(w.busy(), 0);
}

#[test]
fn t2560_new_owner_can_reconcile_prior_owners_proven_landing() {
    let w = world();
    let (f, _, x) = feature_with_two_commits(&w);
    w.look(LEAD, f).unwrap();
    w.context.copies.fail_after_marked_merge.set(true);
    assert_eq!(w.land(LEAD, f).unwrap_err().0, "landing-unverified");
    // A handover changes the feature owner, not the owner recorded on the attempt.
    w.context.ledger.borrow().sqlite().execute(
        "UPDATE task SET assignee_id = (SELECT id FROM participant WHERE project_id = ?1 AND handle = ?2) WHERE project_id = ?1 AND number = ?3",
        rusqlite::params![w.project.id, OTHER, f],
    ).unwrap();
    assert_eq!(head(&w.repo), x);
    assert!(w.land(OTHER, f).is_ok());
    let by: String = w
        .context
        .ledger
        .borrow()
        .sqlite()
        .query_row(
            "SELECT p.handle FROM feature_landing l JOIN participant p ON p.id = l.by_id",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(by, LEAD);
    assert_eq!(w.landings(f).len(), 1);
    assert_eq!(w.busy(), 0);
}

/// Model the retained participant and task rows after a removal's handover.
fn t2560_remove_owner(w: &World, feature: i64) -> (i64, i64, i64) {
    let env = cf_base::env::Env::from_process();
    if let Some(format) = env.text("GIT_DEFAULT_REF_FORMAT") {
        assert_eq!(git(&w.repo, &["rev-parse", "--show-ref-format"]), format);
    }
    let ledger = w.context.ledger.borrow();
    let db = ledger.sqlite();
    let old: i64 = db
        .query_row(
            "SELECT id FROM participant WHERE project_id=? AND handle=?",
            rusqlite::params![w.project.id, LEAD],
            |row| row.get(0),
        )
        .unwrap();
    let new: i64 = db
        .query_row(
            "SELECT id FROM participant WHERE project_id=? AND handle=?",
            rusqlite::params![w.project.id, OTHER],
            |row| row.get(0),
        )
        .unwrap();
    let tx = db.unchecked_transaction().unwrap();
    tx.execute(
        "UPDATE task SET assignee_id=?1, requester_id=?1 WHERE project_id=?2 AND number=?3",
        rusqlite::params![new, w.project.id, feature],
    )
    .unwrap();
    tx.execute("UPDATE feature SET looked_head=NULL, looked_branch=NULL, looked_target=NULL, looked_at=NULL WHERE task_id=(SELECT id FROM task WHERE project_id=? AND number=?)", rusqlite::params![w.project.id,feature]).unwrap();
    tx.execute(
        "UPDATE participant SET left_at='2026-12-04T15:00:00.000Z' WHERE id=?",
        [old],
    )
    .unwrap();
    let last: i64 = tx
        .query_row("SELECT coalesce(max(id),0) FROM message", [], |row| {
            row.get(0)
        })
        .unwrap();
    tx.commit().unwrap();
    (old, new, last)
}

fn t2560_assert_notice_recipients(w: &World, old: i64, new: i64, after: i64, recovery: bool) {
    let ledger = w.context.ledger.borrow();
    let db = ledger.sqlite();
    let removed: i64 = db
        .query_row(
            "SELECT count(*) FROM message WHERE id>? AND recipient_id=?",
            rusqlite::params![after, old],
            |row| row.get(0),
        )
        .unwrap();
    let recipient: i64 = db.query_row("SELECT count(*) FROM message WHERE id>? AND recipient_id=? AND (body LIKE 'Landed T-%' OR body LIKE 'ConsensFlow stopped while it was landing T-%')", rusqlite::params![after,new], |row| row.get(0)).unwrap();
    assert_eq!(removed, 0, "no new note to the removed owner");
    assert!(
        recipient >= if recovery { 2 } else { 1 },
        "current owner receives landing and recovery notices"
    );
}

fn t2560_removed_owner_proven(startup: bool) {
    let w = world();
    let (f, _, x) = feature_with_two_commits(&w);
    w.look(LEAD, f).unwrap();
    w.context.copies.fail_after_marked_merge.set(true);
    assert_eq!(w.land(LEAD, f).unwrap_err().0, "landing-unverified");
    let (old, new, after) = t2560_remove_owner(&w, f);
    assert_eq!(w.land(LEAD, f).unwrap_err().0, "lead-removed");
    let before = w.context.copies.asked.borrow().len();
    if startup {
        let d = Rc::clone(&w.context.dispatcher);
        w.context
            .run(async move { d.tell_stopped_accepts().await })
            .unwrap();
    } else {
        w.land(OTHER, f).unwrap();
    }
    let ledger = w.context.ledger.borrow();
    let db = ledger.sqlite();
    let by: i64 = db
        .query_row("SELECT by_id FROM feature_landing", [], |row| row.get(0))
        .unwrap();
    let pending: i64 = db
        .query_row("SELECT count(*) FROM landing_attempt", [], |row| row.get(0))
        .unwrap();
    drop(ledger);
    assert_eq!(by, old);
    assert_eq!(pending, 0);
    assert_eq!(w.busy(), 0);
    assert_eq!(head(&w.repo), x);
    assert!(!w.context.copies.asked.borrow()[before..]
        .iter()
        .any(|(_, args)| args.iter().any(|arg| arg == "--ff-only")));
    t2560_assert_notice_recipients(&w, old, new, after, startup);
}

#[test]
fn t2560_removed_owner_successor_retry_proven() {
    t2560_removed_owner_proven(false);
}

#[test]
fn t2560_removed_owner_startup_recovers_proven() {
    t2560_removed_owner_proven(true);
}

#[test]
fn t2560_removed_owner_unlanded_recovery_notifies_successor() {
    let w = world();
    let (f, _, _) = feature_with_two_commits(&w);
    w.look(LEAD, f).unwrap();
    w.context
        .ledger
        .borrow_mut()
        .begin_landing(w.project.id, f, LEAD, false)
        .unwrap();
    let (old, new, after) = t2560_remove_owner(&w, f);
    let before = bytes(&w.repo);
    let start = w.context.copies.asked.borrow().len();
    let d = Rc::clone(&w.context.dispatcher);
    w.context
        .run(async move { d.tell_stopped_accepts().await })
        .unwrap();
    assert_eq!(bytes(&w.repo), before);
    assert_eq!(w.busy(), 0);
    assert!(w.landings(f).is_empty());
    assert!(!w.context.copies.asked.borrow()[start..]
        .iter()
        .any(|(_, args)| args.iter().any(|arg| arg == "--ff-only")));
    t2560_assert_notice_recipients(&w, old, new, after, false);
    let ledger = w.context.ledger.borrow();
    let reason: String = ledger.sqlite().query_row(
        "SELECT body FROM message WHERE id>? AND recipient_id=? AND body LIKE 'ConsensFlow stopped while it was landing T-%'",
        rusqlite::params![after, new], |row| row.get(0),
    ).unwrap();
    assert!(reason.contains("must look again"));
    assert!(!reason.contains("was removed"));
}

#[test]
fn t2560_removed_owner_indeterminate_recovery_notifies_successor() {
    let w = world();
    let (f, _, x) = feature_with_two_commits(&w);
    w.look(LEAD, f).unwrap();
    w.context.copies.omit_marked_action.set(true);
    assert_eq!(w.land(LEAD, f).unwrap_err().0, "landing-unverified");
    let (old, new, after) = t2560_remove_owner(&w, f);
    let d = Rc::clone(&w.context.dispatcher);
    w.context
        .run(async move { d.tell_stopped_accepts().await })
        .unwrap();
    assert_eq!(head(&w.repo), x);
    assert_eq!(w.busy(), 1);
    assert!(w.landings(f).is_empty());
    t2560_assert_notice_recipients(&w, old, new, after, false);
}

#[test]
fn t2560_removed_owner_notice_falls_back_to_active_overseer() {
    for state in ["proven", "indeterminate", "no-attempt", "no-chief"] {
        let w = world();
        let (f, _, x) = feature_with_two_commits(&w);
        w.look(LEAD, f).unwrap();
        if state == "no-attempt" || state == "no-chief" {
            w.context
                .ledger
                .borrow_mut()
                .begin_landing(w.project.id, f, LEAD, false)
                .unwrap();
            w.context
                .ledger
                .borrow()
                .sqlite()
                .execute("DELETE FROM landing_attempt", [])
                .unwrap();
        } else {
            if state == "proven" {
                w.context.copies.fail_after_marked_merge.set(true);
            } else {
                w.context.copies.omit_marked_action.set(true);
            }
            assert_eq!(w.land(LEAD, f).unwrap_err().0, "landing-unverified");
        }
        let (old, absent, after) = t2560_remove_owner(&w, f);
        let chief: i64 = w
            .context
            .ledger
            .borrow()
            .sqlite()
            .query_row(
                "SELECT id FROM participant WHERE project_id=? AND handle='chief'",
                [w.project.id],
                |row| row.get(0),
            )
            .unwrap();
        w.context
            .ledger
            .borrow()
            .sqlite()
            .execute(
                "UPDATE participant SET left_at='2026-12-04T15:00:00.000Z' WHERE id=?",
                [absent],
            )
            .unwrap();
        let recipient = if state == "no-chief" {
            let ledger = w.context.ledger.borrow();
            let db = ledger.sqlite();
            db.execute(
                "UPDATE participant SET left_at='2026-12-04T15:00:00.000Z' WHERE id=?",
                [chief],
            )
            .unwrap();
            db.query_row(
                "SELECT id FROM participant WHERE project_id=? AND handle='human'",
                [w.project.id],
                |row| row.get::<_, i64>(0),
            )
            .unwrap()
        } else {
            chief
        };
        let d = Rc::clone(&w.context.dispatcher);
        w.context
            .run(async move { d.tell_stopped_accepts().await })
            .unwrap();
        let ledger = w.context.ledger.borrow();
        let db = ledger.sqlite();
        let routed: i64 = db.query_row("SELECT count(*) FROM message WHERE id>? AND recipient_id=? AND (body LIKE 'Landed T-%' OR body LIKE 'ConsensFlow stopped while it was landing T-%')", rusqlite::params![after,recipient], |row| row.get(0)).unwrap();
        let dead: i64 = db
            .query_row(
                "SELECT count(*) FROM message WHERE id>? AND recipient_id IN (?,?)",
                rusqlite::params![after, old, absent],
                |row| row.get(0),
            )
            .unwrap();
        assert!(routed > 0, "{state} reaches the active overseer");
        if state == "no-chief" {
            assert_eq!(routed, 1, "the human is not notified twice");
        }
        assert_eq!(dead, 0, "{state} must not notify a removed participant");
        drop(ledger);
        if state == "proven" {
            assert_eq!(head(&w.repo), x);
            assert_eq!(w.busy(), 0);
            assert_eq!(w.landings(f).len(), 1);
        } else if state == "indeterminate" {
            assert_eq!(head(&w.repo), x);
            assert_eq!(w.busy(), 1);
            assert!(w.landings(f).is_empty());
        } else {
            assert_eq!(w.busy(), 0);
            assert!(w.landings(f).is_empty());
        }
    }
}
