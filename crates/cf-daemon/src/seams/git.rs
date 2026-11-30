//! The machine the engine makes copies with ([`CopyHost`]): git, run as the daemon runs
//! programs, and a thread for what waits on the disk.

use std::cell::OnceCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cf_base::env::Env;
use cf_engine::seams::{CopyHost, GitSaid};
use cf_harness::contract::Work;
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
    /// Whether a Mac's system git has its developer tools: asked once.
    developer_tools: OnceCell<bool>,
}

impl DaemonCopies {
    /// Copies kept under `home`'s `copies`, git run in the environment `env`.
    pub fn new(home: &Path, env: &Env) -> Self {
        let home = std::path::absolute(home).unwrap_or_else(|_| home.to_path_buf());
        let env = env
            .clone()
            .without_vars(|name| AIMING.contains(&name))
            .with_var("GIT_OPTIONAL_LOCKS", "0")
            .with_var("GIT_TERMINAL_PROMPT", "0");
        Self {
            root: home.join("copies"),
            env,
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
                    let selected = capture(&run, None, &self.env, limits, drop).await.is_ok();
                    *self.developer_tools.get_or_init(|| selected)
                }
            };
            if !selected {
                return Err("git needs the developer tools, which are not installed".to_owned());
            }
        }
        Ok(found)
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
        Box::pin(async move {
            let run = Run {
                program: self.program().await?,
                args: args.iter().map(OsString::from).collect(),
                verbatim: false,
            };
            let limits = Limits {
                timeout: limit,
                max_buffer: MOST_SAID,
            };
            match capture(&run, Some(folder), &self.env, limits, drop).await {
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
        let host = DaemonCopies::new(&folder, &aimed_elsewhere(&elsewhere));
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
        let host = DaemonCopies::new(home.path(), &Env::from_process());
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
        let host = DaemonCopies::new(home.path(), &Env::from_process());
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
