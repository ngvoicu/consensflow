//! Read-only proof that Git recorded a particular named branch transition.

use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use super::carry::apart;
use crate::git::{self, Git};

/// A non-files backend needs a visible predecessor before its first marked update. Reflog
/// write does not move the ref; older Git versions that cannot write it must refuse safely.
pub(super) async fn establish_base(
    git: Git<'_>,
    folder: &Path,
    branch: &str,
    old: &str,
    action: &str,
) -> Result<(), git::Failed> {
    let format = git
        .ask(folder, &["config", "--get", "extensions.refStorage"])
        .await?;
    if format.code == 1 || (format.code == 0 && format.out.trim() == "files") {
        return Ok(());
    }
    if format.code != 0 {
        return Err(git::Failed(
            "could not read the Git ref storage format".into(),
        ));
    }
    let name = format!("refs/heads/{branch}");
    let existing = git
        .read(
            folder,
            &["reflog", "show", "--max-count=1", "--format=%H", &name],
        )
        .await?;
    if !existing.is_empty() {
        return Ok(());
    }
    let marker = format!("consensflow-land-base:{action}");
    let written = git
        .change(folder, &["reflog", "write", &name, old, old, &marker])
        .await?;
    if written.code != 0 {
        return Err(git::Failed(
            "could not establish a reflog predecessor".into(),
        ));
    }
    let visible = git
        .read(
            folder,
            &[
                "reflog",
                "show",
                "--max-count=1",
                "--format=%H%x09%gs",
                &name,
            ],
        )
        .await?;
    if visible != format!("{old}\t{marker}") {
        return Err(git::Failed(
            "could not verify the reflog predecessor".into(),
        ));
    }
    Ok(())
}

/// The reflog belongs to Git. Read it without taking a Git lock or starting a monitor.
pub(super) async fn proves(
    git: Git<'_>,
    folder: &Path,
    branch: &str,
    old: &str,
    new: &str,
    action: &str,
) -> Result<bool, git::Failed> {
    let name = format!("refs/heads/{branch}");
    let relative = format!("logs/{name}");
    let path = git
        .read(folder, &["rev-parse", "--git-path", &relative])
        .await?;
    let path = PathBuf::from(path);
    let path = if path.is_absolute() {
        path
    } else {
        folder.join(path)
    };
    let old = old.to_owned();
    let new = new.to_owned();
    let action = action.to_owned();
    let old_for_file = old.clone();
    let new_for_file = new.clone();
    let action_for_file = action.clone();
    let from_file = apart(git.host(), move || {
        files_proof(path, &old_for_file, &new_for_file, &action_for_file)
    })
    .await
    .map_err(git::Failed)?;
    if let Some(result) = from_file {
        return Ok(result);
    }
    // Reftable has no loose log file. Git's reflog view omits old OIDs, so its immediately
    // preceding visible entry supplies H; manual deletion is a stated limit of this fallback.
    if !git.yes(folder, &["reflog", "exists", &name]).await? {
        return Ok(false);
    }
    // Search only for this unique action: dumping a large reftable history can exceed
    // the daemon's output limit. Re-read the selected entry and its predecessor together,
    // and verify the action again in case another Git write shifted the selector.
    let mut quoted = String::new();
    for character in action.chars() {
        if matches!(
            character,
            '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\'
        ) {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    let pattern = format!("--grep-reflog=^{quoted}(: |$)");
    let selected = git
        .read(
            folder,
            &[
                "reflog",
                "show",
                "--extended-regexp",
                &pattern,
                "--max-count=1",
                "--format=%H%x09%gD",
                &name,
            ],
        )
        .await?;
    if selected.is_empty() {
        return Ok(false);
    }
    let (selected_head, selector) = selected
        .split_once('\t')
        .ok_or_else(|| git::Failed("git returned an unreadable reflog selector".to_owned()))?;
    if selected_head != new {
        return Ok(false);
    }
    let prefix = format!("{name}@{{");
    let index = selector
        .strip_prefix(&prefix)
        .and_then(|value| value.strip_suffix('}'))
        .and_then(|value| value.parse::<usize>().ok())
        .ok_or_else(|| git::Failed("git returned an unreadable reflog selector".to_owned()))?;
    let skip = format!("--skip={index}");
    let format = format!("--format=%H%x09%<({},trunc)%gs", action.len() + 4);
    let pair = git
        .read(
            folder,
            &["reflog", "show", &skip, "--max-count=2", &format, &name],
        )
        .await?;
    let mut lines = pair.lines();
    let Some((head, subject)) = lines.next().and_then(|line| line.split_once('\t')) else {
        return Err(git::Failed(
            "the reflog changed while it was read".to_owned(),
        ));
    };
    let marked = subject == action
        || subject
            .strip_prefix(&action)
            .is_some_and(|tail| tail.starts_with(": "));
    if head != new || !marked {
        return Err(git::Failed(
            "the reflog changed while it was read".to_owned(),
        ));
    }
    let before = lines
        .next()
        .and_then(|line| line.split_once('\t'))
        .map(|(oid, _)| oid);
    let before = before.ok_or_else(|| {
        git::Failed("the marked reflog entry has no visible predecessor".to_owned())
    })?;
    Ok(before == old.as_str())
}

/// A reflog line is matched as it streams, without holding a possibly long subject in memory.
#[derive(Default)]
struct ReflogLine {
    part: u8,
    started: bool,
    before_len: usize,
    before_wrong: bool,
    after_len: usize,
    after_wrong: bool,
    subject_len: usize,
    subject_wrong: bool,
    suffix: [u8; 2],
}

impl ReflogLine {
    fn add(&mut self, byte: u8, old: &[u8], new: &[u8], action: &[u8]) {
        self.started = true;
        match self.part {
            0 if byte == b' ' => self.part = 1,
            0 => {
                self.before_wrong |= old.get(self.before_len) != Some(&byte);
                self.before_len = self.before_len.saturating_add(1);
            }
            1 if byte == b' ' => self.part = 2,
            1 => {
                self.after_wrong |= new.get(self.after_len) != Some(&byte);
                self.after_len = self.after_len.saturating_add(1);
            }
            2 if byte == b'\t' => self.part = 3,
            3 => {
                if self.subject_len < action.len() {
                    self.subject_wrong |= action[self.subject_len] != byte;
                } else if let Some(at) = self
                    .subject_len
                    .checked_sub(action.len())
                    .filter(|at| *at < 2)
                {
                    self.suffix[at] = byte;
                }
                self.subject_len = self.subject_len.saturating_add(1);
            }
            _ => {}
        }
    }

    fn proves(&self, old: &[u8], new: &[u8], action: &[u8]) -> bool {
        self.part == 3
            && !self.before_wrong
            && self.before_len == old.len()
            && !self.after_wrong
            && self.after_len == new.len()
            && !self.subject_wrong
            && (self.subject_len == action.len()
                || (self.subject_len >= action.len() + 2 && self.suffix == *b": "))
    }
}

/// Reads a files-backend reflog without taking a lock or imposing a history or entry limit.
fn files_proof(path: PathBuf, old: &str, new: &str, action: &str) -> io::Result<Option<bool>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut reader = BufReader::new(file);
    let mut line = ReflogLine::default();
    loop {
        let buffer = reader.fill_buf()?;
        if buffer.is_empty() {
            return if line.started {
                Err(io::Error::other("incomplete reflog entry"))
            } else {
                Ok(Some(false))
            };
        }
        let length = buffer.len();
        for &byte in buffer {
            if byte == b'\n' {
                if line.proves(old.as_bytes(), new.as_bytes(), action.as_bytes()) {
                    return Ok(Some(true));
                }
                line = ReflogLine::default();
            } else {
                line.add(byte, old.as_bytes(), new.as_bytes(), action.as_bytes());
            }
        }
        reader.consume(length);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{commit, git, repository, write, FakeCopies};

    #[tokio::test]
    async fn reftable_proof_does_not_capture_an_entire_large_history() {
        use crate::seams::{CopyHost, GitSaid};
        use cf_harness::contract::Work;
        use std::time::Duration;

        struct LimitedGit(bool);
        impl CopyHost for LimitedGit {
            fn root(&self) -> Option<PathBuf> {
                None
            }
            fn git<'a>(
                &'a self,
                _folder: &'a Path,
                args: &'a [&'a str],
                _limit: Duration,
            ) -> Work<'a, Result<GitSaid, String>> {
                let out = if args.contains(&"--git-path") {
                    Ok("no-loose-log".to_owned())
                } else if args.contains(&"exists") {
                    Ok(String::new())
                } else if args.iter().any(|arg| arg.starts_with("--grep-reflog=")) {
                    Ok("new\trefs/heads/main@{1}\n".to_owned())
                } else if args.contains(&"--skip=1") && args.contains(&"--max-count=2") {
                    if self.0 {
                        Ok("moved\tcommit: later\nold\tcommit: earlier\n".to_owned())
                    } else {
                        Ok(
                            "new\tconsensflow-land:id: Fast-forward\nold\tcommit: earlier\n"
                                .to_owned(),
                        )
                    }
                } else {
                    Err("the full reflog exceeds the daemon's capture limit".to_owned())
                };
                Box::pin(async move {
                    out.map(|out| GitSaid {
                        code: 0,
                        out,
                        err: String::new(),
                    })
                })
            }
            fn git_with_reflog<'a>(
                &'a self,
                _folder: &'a Path,
                _args: &'a [&'a str],
                _action: &'a str,
                _limit: Duration,
            ) -> Work<'a, Result<GitSaid, String>> {
                Box::pin(async { Err("no write expected".to_owned()) })
            }
            fn off_thread(
                &self,
                job: Box<dyn FnOnce() + Send>,
            ) -> Work<'static, Result<(), String>> {
                job();
                Box::pin(async { Ok(()) })
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let git = Git::new(&LimitedGit(false));
        assert!(proves(
            git,
            temp.path(),
            "main",
            "old",
            "new",
            "consensflow-land:id"
        )
        .await
        .unwrap());
        let shifted = Git::new(&LimitedGit(true));
        assert!(
            proves(
                shifted,
                temp.path(),
                "main",
                "old",
                "new",
                "consensflow-land:id"
            )
            .await
            .is_err(),
            "a shifted selector must retain the attempt for retry"
        );
    }

    #[test]
    fn files_proof_reads_past_a_large_reflog_history() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("history");
        let mut file = std::fs::File::create(&path).unwrap();
        let mut line = vec![b'x'; 65_535];
        line.push(b'\n');
        for _ in 0..1025 {
            file.write_all(&line).unwrap();
        }
        writeln!(file, "old new committer\tconsensflow-land:id: Fast-forward").unwrap();
        drop(file);
        assert_eq!(
            files_proof(path, "old", "new", "consensflow-land:id").unwrap(),
            Some(true)
        );
    }

    #[test]
    fn files_proof_reads_past_a_large_reflog_entry() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("history");
        let mut file = std::fs::File::create(&path).unwrap();
        write!(file, "old new committer\tconsensflow-land:id: ").unwrap();
        file.write_all(&vec![b'x'; 1024 * 1024 + 1]).unwrap();
        writeln!(file).unwrap();
        drop(file);
        assert_eq!(
            files_proof(path, "old", "new", "consensflow-land:id").unwrap(),
            Some(true)
        );
    }

    #[tokio::test]
    async fn a_reflog_proof_requires_the_named_transition_and_its_own_token() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(temp.path(), "project");
        let old = git(&repo, &["rev-parse", "HEAD"]);
        git(&repo, &["branch", "feature"]);
        git(&repo, &["switch", "-q", "feature"]);
        write(&repo, "new", "work\n");
        let new = commit(&repo, "work");
        git(&repo, &["switch", "-q", "main"]);
        let host = FakeCopies::default();
        host.keep_in(temp.path());
        let runner = Git::new(&host);
        let action = "consensflow-land:test-unique";
        assert_eq!(
            runner.marked_merge(&repo, &new, action).await.unwrap().code,
            0
        );
        assert!(proves(runner, &repo, "main", &old, &new, action)
            .await
            .unwrap());
        assert!(!proves(
            runner,
            &repo,
            "main",
            &old,
            &new,
            "consensflow-land:another"
        )
        .await
        .unwrap());
        assert!(!proves(runner, &repo, "main", &new, &new, action)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn a_removed_predecessor_does_not_change_the_old_oid_of_a_files_reflog_entry() {
        let temp = tempfile::tempdir().unwrap();
        let repo = repository(temp.path(), "project");
        let old = git(&repo, &["rev-parse", "HEAD"]);
        git(&repo, &["branch", "feature"]);
        git(&repo, &["switch", "-q", "feature"]);
        write(&repo, "new", "first\n");
        let middle = commit(&repo, "first");
        write(&repo, "new", "second\n");
        let new = commit(&repo, "second");
        git(&repo, &["switch", "-q", "main"]);
        git(&repo, &["merge", "--ff-only", &middle]);
        let host = FakeCopies::default();
        host.keep_in(temp.path());
        let runner = Git::new(&host);
        let action = "consensflow-land:gap-test";
        assert_eq!(
            runner.marked_merge(&repo, &new, action).await.unwrap().code,
            0
        );
        git(&repo, &["reflog", "delete", "refs/heads/main@{1}"]);
        assert!(!proves(runner, &repo, "main", &old, &new, action)
            .await
            .unwrap());
        assert!(proves(runner, &repo, "main", &middle, &new, action)
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn a_reftable_reflog_is_read_through_git_when_supported() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("project");
        std::fs::create_dir(&repo).unwrap();
        let made = crate::testing::git_in(
            &repo,
            &["init", "-q", "-b", "main", "--ref-format=reftable"],
        );
        if made.code != 0 {
            eprintln!("SKIP reftable: this Git cannot create a reftable repository");
            return;
        }
        write(&repo, "base", "base\n");
        let old = commit(&repo, "base");
        git(&repo, &["branch", "feature"]);
        git(&repo, &["switch", "-q", "feature"]);
        write(&repo, "new", "work\n");
        let new = commit(&repo, "work");
        git(&repo, &["switch", "-q", "main"]);
        let host = FakeCopies::default();
        host.keep_in(temp.path());
        let runner = Git::new(&host);
        let action = "consensflow-land:reftable-test";
        assert_eq!(
            runner.marked_merge(&repo, &new, action).await.unwrap().code,
            0
        );
        write(&repo, "later", "later\n");
        commit(&repo, "later work");
        assert!(proves(runner, &repo, "main", &old, &new, action)
            .await
            .unwrap());
        assert!(!proves(runner, &repo, "main", &new, &new, action)
            .await
            .unwrap());
        assert!(
            !proves(runner, &repo, "main", &old, &new, "consensflow-land:other")
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn a_first_marked_reftable_entry_without_a_predecessor_is_indeterminate() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("project");
        std::fs::create_dir(&repo).unwrap();
        if crate::testing::git_in(
            &repo,
            &["init", "-q", "-b", "main", "--ref-format=reftable"],
        )
        .code
            != 0
        {
            eprintln!("SKIP reftable: Git cannot create a reftable repository");
            return;
        }
        write(&repo, "base", "base\n");
        let old = commit(&repo, "base");
        git(&repo, &["config", "core.logAllRefUpdates", "false"]);
        git(&repo, &["switch", "-qc", "delivery"]);
        git(&repo, &["switch", "-qc", "feature"]);
        write(&repo, "new", "work\n");
        let new = commit(&repo, "work");
        git(&repo, &["switch", "-q", "delivery"]);
        let host = FakeCopies::default();
        host.keep_in(temp.path());
        let runner = Git::new(&host);
        let action = "consensflow-land:first";
        assert_eq!(
            runner.marked_merge(&repo, &new, action).await.unwrap().code,
            0
        );
        assert!(proves(runner, &repo, "delivery", &old, &new, action)
            .await
            .is_err());
    }
}
