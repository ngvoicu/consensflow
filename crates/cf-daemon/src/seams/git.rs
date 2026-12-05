//! The machine the engine makes copies with ([`CopyHost`]): git, run as the daemon runs
//! programs, and a thread for what waits on the disk.

use std::cell::OnceCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use cf_base::env::Env;
use cf_engine::seams::{CopyHost, GitSaid};
use cf_harness::contract::Work;
use cf_harness::seams::SystemProcesses;
use cf_process::{capture, on_path, Limits, Run};
use tokio::sync::oneshot;

/// The variables that aim git at another repository or index than the folder it is run in:
/// none of them is given to it.
const AIMING: [&str; 8] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

/// The most git may write to each stream: an index's listing of a large repository.
const MOST_SAID: usize = 64 * 1024 * 1024;

/// The git of macOS that stands for the developer tools: running it without them raises a
/// dialog that asks to install them.
const SYSTEM_GIT: &str = "/usr/bin/git";

/// What a Mac's [`SYSTEM_GIT`] asks of the developer tools, and how long it is waited for.
const SELECT: &str = "/usr/bin/xcode-select";
const SELECT_WAIT: Duration = Duration::from_secs(10);

/// Git and a thread, on this machine.
pub struct DaemonCopies {
    root: PathBuf,
    env: Env,
    /// The daemon's children.
    processes: Rc<SystemProcesses>,
    /// Whether a Mac's system git has its developer tools: asked once.
    developer_tools: OnceCell<bool>,
}

impl DaemonCopies {
    /// Copies kept under `home`'s `copies`, git run in the environment `env`.
    pub fn new(home: &Path, env: &Env, processes: Rc<SystemProcesses>) -> Self {
        let home = std::path::absolute(home).unwrap_or_else(|_| home.to_path_buf());
        let env = env
            .clone()
            .without_vars(|name| AIMING.contains(&name))
            .without_vars(|name| name == "GIT_REFLOG_ACTION")
            .with_var("GIT_OPTIONAL_LOCKS", "0")
            .with_var("GIT_TERMINAL_PROMPT", "0");
        Self {
            root: home.join("copies"),
            env,
            processes,
            developer_tools: OnceCell::new(),
        }
    }

    /// The git on the PATH, or why there is none to run.
    async fn program(&self) -> Result<PathBuf, String> {
        let found = on_path("git", &self.env).ok_or_else(|| "no git on the PATH".to_owned())?;
        if cfg!(target_os = "macos") && found == Path::new(SYSTEM_GIT) {
            let selected = match self.developer_tools.get() {
                Some(selected) => *selected,
                None => {
                    let run = Run {
                        program: PathBuf::from(SELECT),
                        args: vec![OsString::from("-p")],
                        verbatim: false,
                    };
                    let limits = Limits {
                        timeout: SELECT_WAIT,
                        max_buffer: 4096,
                    };
                    let kept = |ender| self.processes.keep(ender);
                    let selected = capture(&run, None, &self.env, limits, kept).await.is_ok();
                    *self.developer_tools.get_or_init(|| selected)
                }
            };
            if !selected {
                return Err("git needs the developer tools, which are not installed".to_owned());
            }
        }
        Ok(found)
    }
    async fn run_git(
        &self,
        folder: &Path,
        args: &[&str],
        limit: Duration,
        env: &Env,
    ) -> Result<GitSaid, String> {
        let run = Run {
            program: self.program().await?,
            args: args.iter().map(OsString::from).collect(),
            verbatim: false,
        };
        let limits = Limits {
            timeout: limit,
            max_buffer: MOST_SAID,
        };
        // The daemon owns the child until it has been waited for.
        let kept = |ender| self.processes.keep(ender);
        match capture(&run, Some(folder), env, limits, kept).await {
            Ok(done) => Ok(GitSaid {
                code: 0,
                out: done.stdout,
                err: done.stderr,
            }),
            Err(failed) => match failed.code {
                Some(code) if !failed.killed => Ok(GitSaid {
                    code,
                    out: failed.stdout,
                    err: failed.stderr,
                }),
                _ => Err(failed.message),
            },
        }
    }
}

impl CopyHost for DaemonCopies {
    fn root(&self) -> Option<PathBuf> {
        Some(self.root.clone())
    }

    fn git<'a>(
        &'a self,
        folder: &'a Path,
        args: &'a [&'a str],
        limit: Duration,
    ) -> Work<'a, Result<GitSaid, String>> {
        Box::pin(async move { self.run_git(folder, args, limit, &self.env).await })
    }

    fn git_with_reflog<'a>(
        &'a self,
        folder: &'a Path,
        args: &'a [&'a str],
        action: &'a str,
        limit: Duration,
    ) -> Work<'a, Result<GitSaid, String>> {
        Box::pin(async move {
            let env = self.env.clone().with_var("GIT_REFLOG_ACTION", action);
            self.run_git(folder, args, limit, &env).await
        })
    }

    fn off_thread(&self, job: Box<dyn FnOnce() + Send>) -> Work<'static, Result<(), String>> {
        let (done, doing) = oneshot::channel();
        let started = std::thread::Builder::new()
            .name("copy".to_owned())
            .spawn(move || {
                job();
                let _ = done.send(());
            });
        Box::pin(async move {
            started.map_err(|cause| format!("no thread: {cause}"))?;
            doing.await.map_err(|_| "the work failed".to_owned())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The daemon's children, as a test's own.
    fn children() -> Rc<SystemProcesses> {
        Rc::new(SystemProcesses::new(Env::from_process()))
    }

    #[tokio::test]
    async fn a_marked_fast_forward_gives_git_its_own_token_and_does_not_leak_it() {
        let home = tempfile::tempdir().unwrap();
        let folder = cf_base::file::real_path(home.path());
        let env = Env::from_process()
            .with_var("GIT_CONFIG_NOSYSTEM", "1")
            .with_var(
                "GIT_CONFIG_GLOBAL",
                &folder.join("missing-config").to_string_lossy(),
            )
            .with_var("GIT_REFLOG_ACTION", "foreign-action");
        let host = DaemonCopies::new(&folder, &env, children());
        async fn git(host: &DaemonCopies, folder: &Path, args: &[&str]) -> String {
            let said = host
                .git(folder, args, Duration::from_secs(30))
                .await
                .unwrap();
            assert_eq!(said.code, 0, "git {args:?}: {}", said.err);
            said.out.trim().to_owned()
        }
        git(&host, &folder, &["init", "-q", "-b", "main"]).await;
        git(&host, &folder, &["config", "user.name", "Test"]).await;
        git(
            &host,
            &folder,
            &["config", "user.email", "test@example.invalid"],
        )
        .await;
        git(
            &host,
            &folder,
            &["commit", "-q", "--allow-empty", "-m", "first"],
        )
        .await;
        let old = git(&host, &folder, &["rev-parse", "HEAD"]).await;
        git(&host, &folder, &["switch", "-q", "-c", "feature"]).await;
        git(
            &host,
            &folder,
            &["commit", "-q", "--allow-empty", "-m", "second"],
        )
        .await;
        let new = git(&host, &folder, &["rev-parse", "HEAD"]).await;
        git(&host, &folder, &["switch", "-q", "main"]).await;
        let action = "consensflow-land:daemon-seam-test";
        let said = host
            .git_with_reflog(
                &folder,
                &[
                    "-c",
                    "core.logAllRefUpdates=always",
                    "merge",
                    "--ff-only",
                    "--no-overwrite-ignore",
                    "--no-autostash",
                    &new,
                ],
                action,
                Duration::from_secs(30),
            )
            .await
            .unwrap();
        assert_eq!(said.code, 0, "{}", said.err);
        let log = git(
            &host,
            &folder,
            &["reflog", "show", "--format=%H%x09%gs", "refs/heads/main"],
        )
        .await;
        let mut lines = log.lines();
        assert!(
            lines
                .next()
                .unwrap()
                .starts_with(&format!("{new}\t{action}: ")),
            "{log}"
        );
        assert!(
            lines.next().unwrap().starts_with(&format!("{old}\t")),
            "{log}"
        );
        git(
            &host,
            &folder,
            &["commit", "-q", "--allow-empty", "-m", "normal"],
        )
        .await;
        let log = git(
            &host,
            &folder,
            &["reflog", "show", "-1", "--format=%gs", "refs/heads/main"],
        )
        .await;
        assert!(
            !log.contains(action) && !log.contains("foreign-action"),
            "{log}"
        );
    }

    /// A quit ends the children and leaves: a git of a copy's making that went on would
    /// write into the copy with nobody to say the making failed.
    #[tokio::test]
    async fn a_git_under_way_at_the_daemons_stop_is_ended_with_its_children() {
        let home = tempfile::tempdir().unwrap();
        let folder = cf_base::file::real_path(home.path());
        let children = children();
        let host = DaemonCopies::new(&folder, &Env::from_process(), Rc::clone(&children));
        let made = host
            .git(&folder, &["init", "-q"], Duration::from_secs(30))
            .await
            .unwrap();
        assert_eq!(made.code, 0, "{}", made.err);
        // A git still at work, as a checkout's hook is: it says it began, then writes later.
        let args = [
            "-c",
            "alias.slow=!echo x > started; sleep 5; echo x > late",
            "slow",
        ];
        let mut running = host.git(&folder, &args, Duration::from_secs(60));
        let began = async {
            while !folder.join("started").exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::select! {
            said = running.as_mut() => panic!("git ended before the stop: {said:?}"),
            () = began => {}
        }
        children.end_all();
        let said = running.await;
        assert!(!matches!(&said, Ok(said) if said.code == 0), "{said:?}");
        assert!(!folder.join("late").exists(), "it went on writing");
    }

    /// The environment this test runs in, with variables that would aim git elsewhere.
    fn aimed_elsewhere(at: &Path) -> Env {
        Env::from_process()
            .with_var("GIT_DIR", &at.to_string_lossy())
            .with_var("GIT_WORK_TREE", &at.to_string_lossy())
            .with_var("GIT_INDEX_FILE", &at.join("index").to_string_lossy())
            .with_var("GIT_CONFIG_NOSYSTEM", "1")
    }

    #[tokio::test]
    async fn git_runs_in_the_folder_it_is_given_whatever_the_environment_aims_it_at() {
        let home = tempfile::tempdir().unwrap();
        let folder = cf_base::file::real_path(home.path());
        let elsewhere = folder.join("elsewhere");
        let host = DaemonCopies::new(&folder, &aimed_elsewhere(&elsewhere), children());
        assert_eq!(host.root(), Some(folder.join("copies")));
        let made = host
            .git(&folder, &["init", "-q"], Duration::from_secs(30))
            .await
            .unwrap();
        assert_eq!(made.code, 0, "{}", made.err);
        assert!(
            folder.join(".git").is_dir(),
            "the repository is the folder's"
        );
        assert!(!elsewhere.exists());
        let top = host
            .git(
                &folder,
                &["rev-parse", "--show-toplevel"],
                Duration::from_secs(30),
            )
            .await
            .unwrap();
        assert_eq!(top.code, 0, "{}", top.err);
        assert!(
            std::fs::canonicalize(top.out.trim()).unwrap()
                == std::fs::canonicalize(&folder).unwrap()
        );
    }

    #[tokio::test]
    async fn a_git_that_ends_otherwise_than_with_0_has_answered_with_its_code() {
        let home = tempfile::tempdir().unwrap();
        let host = DaemonCopies::new(home.path(), &Env::from_process(), children());
        let said = host
            .git(
                home.path(),
                &["rev-parse", "--verify", "no-such-ref"],
                Duration::from_secs(30),
            )
            .await
            .unwrap();
        assert_ne!(said.code, 0);
        assert!(!said.err.is_empty());
    }

    #[tokio::test]
    async fn a_job_off_the_thread_is_done_by_the_time_it_is_answered() {
        let home = tempfile::tempdir().unwrap();
        let host = DaemonCopies::new(home.path(), &Env::from_process(), children());
        let file = home.path().join("made");
        let made = file.clone();
        host.off_thread(Box::new(move || {
            std::fs::write(made, "x").unwrap();
        }))
        .await
        .unwrap();
        assert_eq!(std::fs::read_to_string(file).unwrap(), "x");
    }
}
