//! Read-only proof that Git recorded a particular named branch transition.

use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use super::carry::apart;
use crate::git::{self, Git};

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
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut reader = BufReader::new(file);
        let mut line = Vec::new();
        let mut total = 0usize;
        loop {
            line.clear();
            let count = reader.read_until(b'\n', &mut line)?;
            if count == 0 {
                break;
            }
            total = total.saturating_add(count);
            if count > 1024 * 1024 || total > 64 * 1024 * 1024 {
                return Err(io::Error::other("reflog exceeds the read limit"));
            }
            if !line.ends_with(b"\n") {
                return Err(io::Error::other("incomplete reflog entry"));
            }
            let Some(tab) = line.iter().position(|byte| *byte == b'\t') else {
                continue;
            };
            let mut fields = line[..tab].split(|byte| *byte == b' ');
            let (Some(before), Some(after)) = (fields.next(), fields.next()) else {
                continue;
            };
            let subject = &line[tab + 1..line.len() - 1];
            let marked = subject == action_for_file.as_bytes()
                || subject
                    .strip_prefix(action_for_file.as_bytes())
                    .is_some_and(|tail| tail.starts_with(b": "));
            if before == old_for_file.as_bytes() && after == new_for_file.as_bytes() && marked {
                return Ok(Some(true));
            }
        }
        Ok(Some(false))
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
    let log = git
        .read(folder, &["reflog", "show", "--format=%H%x09%gs", &name])
        .await?;
    let lines: Vec<&str> = log.lines().collect();
    for pair in lines.windows(2) {
        let Some((head, subject)) = pair[0].split_once('\t') else {
            continue;
        };
        let before = pair[1].split_once('\t').map_or(pair[1], |(oid, _)| oid);
        let marked = subject == action
            || subject
                .strip_prefix(&action)
                .is_some_and(|tail| tail.starts_with(": "));
        if head == new && before == old && marked {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{commit, git, repository, write, FakeCopies};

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
        assert!(proves(runner, &repo, "main", &old, &new, action)
            .await
            .unwrap());
        assert!(
            !proves(runner, &repo, "main", &old, &new, "consensflow-land:other")
                .await
                .unwrap()
        );
    }
}
