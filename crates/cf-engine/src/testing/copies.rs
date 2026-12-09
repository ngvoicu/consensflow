//! The kit's machine for copies ([`crate::seams::CopyHost`]): by default no git at all, every
//! ask written down, so a test with no copy sees that none was run; and, once a test gives it a
//! folder for the copies ([`FakeCopies::keep_in`]), the real git, run as the daemon runs it, on
//! the repositories a test makes in temporary folders.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::Duration;

use cf_harness::contract::Work;
use cf_process::Run;

use crate::seams::{CopyHost, GitSaid};

/// Who commits in a test's repository, and nothing of the person's own configuration.
const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "Test"),
    ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
    ("GIT_COMMITTER_NAME", "Test"),
    ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
];

/// Runs git in `folder`, as a test's own: with none of the person's settings and no variable
/// that aims it elsewhere.
pub fn git_in(folder: &Path, args: &[&str]) -> GitSaid {
    git_in_with_action(folder, args, None)
}

/// Runs test Git with an optional reflog action, with the same isolated environment.
pub fn git_in_with_action(folder: &Path, args: &[&str], action: Option<&str>) -> GitSaid {
    let run = Run {
        program: PathBuf::from("git"),
        args: args.iter().map(|arg| (*arg).into()).collect(),
        verbatim: false,
    };
    let mut command = run.command();
    command.current_dir(folder);
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_NAMESPACE",
    ] {
        command.env_remove(name);
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", folder.join(".no-such-config"))
        .env("GIT_OPTIONAL_LOCKS", "0")
        .envs(IDENTITY);
    match action {
        Some(action) => {
            command.env("GIT_REFLOG_ACTION", action);
        }
        None => {
            command.env_remove("GIT_REFLOG_ACTION");
        }
    }
    let output = command.output().expect("git runs");
    GitSaid {
        code: output.status.code().unwrap_or(-1),
        out: String::from_utf8_lossy(&output.stdout).into_owned(),
        err: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// [`git_in`] where git must succeed: what it wrote, its last line break off.
#[track_caller]
pub fn git(folder: &Path, args: &[&str]) -> String {
    let said = git_in(folder, args);
    assert_eq!(said.code, 0, "git {args:?} in {folder:?}: {}", said.err);
    said.out.trim_end().to_owned()
}

/// Writes `text` as the file `path` under `folder`, its folders made.
#[track_caller]
pub fn write(folder: &Path, path: &str, text: &str) {
    let file = folder.join(path);
    if let Some(above) = file.parent() {
        std::fs::create_dir_all(above).expect("the folders above");
    }
    std::fs::write(file, text).expect("the file");
}

/// A repository in a new folder `name` under `root`, with one commit of `README.md`; its real
/// path.
pub fn repository(root: &Path, name: &str) -> PathBuf {
    let folder = root.join(name);
    std::fs::create_dir(&folder).expect("the project's folder");
    let folder = cf_base::file::real_path(&folder);
    git(&folder, &["init", "-q", "-b", "main"]);
    // The machine's own ignore file (`~/.config/git/ignore`) is read by every git the engine
    // runs, `GIT_CONFIG_GLOBAL` or not: the repository names one that is not there, so what
    // git lists in it is the same on every machine.
    git(
        &folder,
        &["config", "core.excludesFile", ".git/no-such-ignore"],
    );
    write(&folder, "README.md", "a project\n");
    commit(&folder, "first");
    folder
}

/// Commits everything in `folder` as `message`: the new head.
#[track_caller]
pub fn commit(folder: &Path, message: &str) -> String {
    git(folder, &["add", "-A"]);
    git(folder, &["commit", "-qm", message]);
    git(folder, &["rev-parse", "HEAD"])
}

/// What a test does before a job of the engine's runs off its thread.
pub type BeforeJob = Box<dyn FnOnce()>;

/// The machine a test's engine makes copies with.
#[derive(Default)]
pub struct FakeCopies {
    root: RefCell<Option<PathBuf>>,
    /// Each git asked, as its folder and its words, whether or not it ran.
    pub asked: RefCell<Vec<(PathBuf, Vec<String>)>>,
    /// A git subcommand that answers with code 128 in place of running: a git that failed.
    pub broken: RefCell<Option<String>>,
    /// Move the target at a named point in a real-Git test.
    pub advance_after_sparse: RefCell<Option<String>>,
    pub move_source_after_candidate: RefCell<Option<(String, String)>>,
    pub move_source_after_sparse: RefCell<Option<(String, String)>>,
    pub advance_before_merge: RefCell<Option<String>>,
    /// A git subcommand whose answer is the code given: run for real first where `true` (a git
    /// that failed after it did its work), not run at all where `false` (one that said it
    /// did and did nothing). What a change came to is read after it, never off its code.
    pub ended: RefCell<Option<(String, i32, bool)>>,
    /// Simulate losing the answer after a real marked fast-forward.
    pub fail_after_marked_merge: Cell<bool>,
    /// Simulate a successful merge whose expected action is absent from the log.
    pub omit_marked_action: Cell<bool>,
    /// What a test does before each of the next jobs run off the engine's thread, in order: the
    /// first entry before the next job, `None` for a job it lets by.
    pub before_jobs: RefCell<Vec<Option<BeforeJob>>>,
}

impl FakeCopies {
    /// Copies are kept under `root`, and git runs for real.
    pub fn keep_in(&self, root: &Path) {
        *self.root.borrow_mut() = Some(root.to_path_buf());
    }

    /// The words of every git asked so far.
    pub fn words(&self) -> Vec<Vec<String>> {
        self.asked
            .borrow()
            .iter()
            .map(|(_, words)| words.clone())
            .collect()
    }
}

impl CopyHost for FakeCopies {
    fn root(&self) -> Option<PathBuf> {
        self.root.borrow().clone()
    }

    fn git<'a>(
        &'a self,
        folder: &'a Path,
        args: &'a [&'a str],
        _limit: Duration,
    ) -> Work<'a, Result<GitSaid, String>> {
        self.asked.borrow_mut().push((
            folder.to_path_buf(),
            args.iter().map(|arg| (*arg).to_owned()).collect(),
        ));
        if args.contains(&"core.sparseCheckout") {
            if let Some((branch, head)) = self.move_source_after_sparse.borrow_mut().take() {
                git(folder, &["update-ref", &branch, &head]);
            }
            if let Some(head) = self.advance_after_sparse.borrow_mut().take() {
                git(folder, &["merge", "--ff-only", &head]);
            }
        }
        if args.contains(&"merge") && args.contains(&"--ff-only") {
            if let Some(head) = self.advance_before_merge.borrow_mut().take() {
                git(folder, &["merge", "--ff-only", &head]);
            }
        }
        if args.contains(&"rev-list") && args.contains(&"--parents") {
            if let Some((branch, head)) = self.move_source_after_candidate.borrow_mut().take() {
                git(folder, &["update-ref", &branch, &head]);
            }
        }
        let broken = self.broken.borrow().clone();
        let ended = self
            .ended
            .borrow()
            .clone()
            .filter(|(word, _, _)| args.contains(&word.as_str()));
        let answer = if let (Some((_, code, run)), true) = (ended, self.root.borrow().is_some()) {
            let said = if run {
                git_in(folder, args)
            } else {
                GitSaid {
                    code: 0,
                    out: String::new(),
                    err: String::new(),
                }
            };
            Ok(GitSaid {
                code,
                err: format!("{}said for the test", said.err),
                ..said
            })
        } else if self.root.borrow().is_none() {
            Err("this test has no git".to_owned())
        } else if broken.is_some_and(|word| args.contains(&word.as_str())) {
            Ok(GitSaid {
                code: 128,
                out: String::new(),
                err: "fatal: broken for the test".to_owned(),
            })
        } else {
            Ok(git_in(folder, args))
        };
        Box::pin(async move { answer })
    }

    fn git_with_reflog<'a>(
        &'a self,
        folder: &'a Path,
        args: &'a [&'a str],
        action: &'a str,
        _limit: Duration,
    ) -> Work<'a, Result<GitSaid, String>> {
        self.asked.borrow_mut().push((
            folder.to_path_buf(),
            args.iter().map(|arg| (*arg).to_owned()).collect(),
        ));
        if let Some(head) = self.advance_before_merge.borrow_mut().take() {
            git(folder, &["merge", "--ff-only", &head]);
        }
        let broken = self.broken.borrow().clone();
        let answer = if self.root.borrow().is_none() {
            Err("this test has no git".to_owned())
        } else if broken.is_some_and(|word| args.contains(&word.as_str())) {
            Ok(GitSaid {
                code: 128,
                out: String::new(),
                err: "fatal: broken for the test".to_owned(),
            })
        } else {
            let actual_action = if self.omit_marked_action.replace(false) {
                "unattributed-test-merge"
            } else {
                action
            };
            let result = git_in_with_action(folder, args, Some(actual_action));
            if self.fail_after_marked_merge.replace(false) && result.code == 0 {
                Err("test stopped after the marked merge".to_owned())
            } else {
                Ok(result)
            }
        };
        Box::pin(async move { answer })
    }

    fn off_thread(&self, job: Box<dyn FnOnce() + Send>) -> Work<'static, Result<(), String>> {
        let before = {
            let mut before = self.before_jobs.borrow_mut();
            (!before.is_empty()).then(|| before.remove(0)).flatten()
        };
        if let Some(before) = before {
            before();
        }
        job();
        Box::pin(async { Ok(()) })
    }
}
