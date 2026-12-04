//! Git, as the engine asks it of the machine ([`CopyHost`]): every call with no file monitor
//! (a read in the person's repository starts none of its own, D1a decision 33), a read waited
//! 30 s and a change ten minutes (decision 32). What git says is for ConsensFlow's log, never a
//! note's.

use std::path::Path;
use std::time::Duration;

use crate::seams::{CopyHost, GitSaid};

/// How long a read is waited for.
const READ: Duration = Duration::from_secs(30);

/// How long a change is waited for: a checkout of a large repository, with its hooks.
const CHANGE: Duration = Duration::from_secs(600);

/// Git did not answer as asked: why, in its own words, for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failed(pub(crate) String);

/// Git on the machine.
#[derive(Clone, Copy)]
pub(crate) struct Git<'h> {
    host: &'h dyn CopyHost,
}

impl<'h> Git<'h> {
    pub(crate) fn new(host: &'h dyn CopyHost) -> Self {
        Self { host }
    }

    pub(crate) fn host(&self) -> &'h dyn CopyHost {
        self.host
    }

    async fn run(&self, folder: &Path, args: &[&str], limit: Duration) -> Result<GitSaid, Failed> {
        let mut words = vec!["-c", "core.fsmonitor=false"];
        words.extend_from_slice(args);
        self.host.git(folder, &words, limit).await.map_err(Failed)
    }

    /// A read, answering with whatever code git ended with.
    pub(crate) async fn ask(&self, folder: &Path, args: &[&str]) -> Result<GitSaid, Failed> {
        self.run(folder, args, READ).await
    }

    /// What a read that must succeed wrote, its last line break off.
    pub(crate) async fn read(&self, folder: &Path, args: &[&str]) -> Result<String, Failed> {
        let said = self.ask(folder, args).await?;
        if said.code == 0 {
            Ok(said.out.trim_end_matches(['\r', '\n']).to_owned())
        } else {
            Err(Failed(format!("git {args:?}: {}", said.err.trim_end())))
        }
    }

    /// A question git answers by its code: 0 yes, 1 no, anything else a failure.
    pub(crate) async fn yes(&self, folder: &Path, args: &[&str]) -> Result<bool, Failed> {
        let said = self.ask(folder, args).await?;
        match said.code {
            0 => Ok(true),
            1 => Ok(false),
            code => Err(Failed(format!(
                "git {args:?} ended with {code}: {}",
                said.err.trim_end()
            ))),
        }
    }

    /// A change, answering with whatever code git ended with: what the change came to is
    /// asked of git after it, never read off its code (D1a decision 12).
    pub(crate) async fn change(&self, folder: &Path, args: &[&str]) -> Result<GitSaid, Failed> {
        self.run(folder, args, CHANGE).await
    }

    /// A fast-forward whose branch reflog names this operation.
    pub(crate) async fn marked_merge(
        &self,
        folder: &Path,
        head: &str,
        action: &str,
    ) -> Result<GitSaid, Failed> {
        self.host
            .git_with_reflog(
                folder,
                &[
                    "-c",
                    "core.fsmonitor=false",
                    "-c",
                    "core.logAllRefUpdates=always",
                    "merge",
                    "--ff-only",
                    "--no-overwrite-ignore",
                    "--no-autostash",
                    head,
                ],
                action,
                Duration::ZERO,
            )
            .await
            .map_err(Failed)
    }

    /// A change waited `limit`: the target's merge, which ConsensFlow never ends.
    pub(crate) async fn change_waited(
        &self,
        folder: &Path,
        args: &[&str],
        limit: Duration,
    ) -> Result<GitSaid, Failed> {
        self.run(folder, args, limit).await
    }

    /// What a read of names, NUL between them, wrote.
    pub(crate) async fn names(&self, folder: &Path, args: &[&str]) -> Result<Vec<String>, Failed> {
        let said = self.ask(folder, args).await?;
        if said.code != 0 {
            return Err(Failed(format!("git {args:?}: {}", said.err.trim_end())));
        }
        Ok(said
            .out
            .split('\0')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect())
    }
}
