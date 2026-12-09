//! The person's Remove of a kept copy, the engine's half (leads step 24a, `[LEAD-38]`; D1a
//! decisions 39 to 41). It holds the project's turn from before the ledger's write to its end,
//! so no making, accept, landing or freeing of the project runs meanwhile. Everything that would
//! refuse is checked before anything is deleted ([`super::kept::refusals`], the look's own
//! checks); then the unchanged carried files git does not ignore are deleted, and git removes the
//! worktree, unforced. Whether it was removed is asked of `git worktree list`, never read off
//! git's code (D6). No branch is ever deleted, nothing is forced, and git's records are never
//! cleared by hand.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cf_ledger::{CopyRow, RemovePlan, RemovedCopy, StoppedRemove};
use cf_proto::copies::{CopyRemoved, Left, PATHS_BYTES, PATHS_NAMED};

use super::accept::named;
use super::carry::apart;
use super::kept::{listed, refusals, see, unchanged_carried, unread, No};
use super::project_folder;
use crate::dispatcher::Dispatcher;
use crate::git::Git;
use crate::seams::EngineError;

/// The most entries the walk of what a removal left reads.
const WALK_MOST: usize = 10_000;

/// The most files whose holders are asked, and the most holders named.
const HOLDERS_MOST: usize = 20;

/// What the walk of a folder a removal left found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Walked {
    /// Relative paths in `/`, an empty folder with a trailing `/`, sorted.
    pub(super) paths: Vec<String>,
    /// Files and links among them, for their holders.
    pub(super) files: Vec<PathBuf>,
    /// The walk stopped at its most.
    pub(super) more: bool,
}

/// What is still in `folder`: its files, links and empty folders, no link or reparse point
/// followed, 10,000 entries at most.
pub(super) fn walk(folder: &Path) -> Walked {
    let mut found = Walked::default();
    let mut seen = 0usize;
    let mut todo = vec![folder.to_path_buf()];
    while let Some(at) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else {
            continue;
        };
        let mut empty = true;
        for entry in entries.flatten() {
            empty = false;
            seen += 1;
            if seen > WALK_MOST {
                found.more = true;
                break;
            }
            let path = entry.path();
            let relative = path
                .strip_prefix(folder)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let deeper = path
                .symlink_metadata()
                .is_ok_and(|found| super::kept::real_dir(&found));
            if deeper {
                todo.push(path);
            } else {
                found.paths.push(relative);
                found.files.push(path);
            }
        }
        if found.more {
            break;
        }
        if empty && at != folder {
            let relative = at
                .strip_prefix(folder)
                .unwrap_or(&at)
                .to_string_lossy()
                .replace('\\', "/");
            found.paths.push(format!("{relative}/"));
        }
    }
    found.paths.sort();
    found
}

/// What a removal left, as the answer says it.
fn left_of(walked: &Walked) -> Left {
    let mut first = Vec::new();
    let mut bytes = 0;
    for path in walked.paths.iter().take(PATHS_NAMED) {
        bytes += path.len();
        if bytes > PATHS_BYTES {
            break;
        }
        first.push(path.clone());
    }
    let mut holders = BTreeSet::new();
    for file in walked.files.iter().take(HOLDERS_MOST) {
        holders.extend(cf_process::holders(file));
    }
    let holders: Vec<u32> = holders.into_iter().take(HOLDERS_MOST).collect();
    Left {
        count: walked.paths.len(),
        more: walked.more,
        first,
        holders: (!holders.is_empty()).then_some(holders),
    }
}

/// What a Remove came to, before its last write.
struct Outcome {
    gone: bool,
    left: Option<Walked>,
}

impl Dispatcher {
    /// The person removes copy `copy` of `project` (`copy.remove`): its folder goes, its branch
    /// stays. Refused, with every byte of the copy as it was but for what step 10 says: the
    /// ledger's refusals, `window-open`, `copy-moved`, `worktree-locked`, `copy-mid-operation`,
    /// `files-not-committed`, `carried-changed`, `copy-held`, `folder-unread`, `git-failed`,
    /// `git-refused`.
    pub async fn copy_remove(&self, project: i64, copy: i64) -> Result<CopyRemoved, EngineError> {
        let found = self.known_project(project)?;
        // No making, accept, landing or freeing of the project runs meanwhile.
        let turn = self.copies.turn(found.id);
        let _taken = turn.lock().await;
        let plan = self.seams.ledger.borrow_mut().begin_remove(project, copy)?;
        self.changed();
        // From here every way out ends the mark.
        let done = self.remove_marked(&found, &plan).await;
        let n = plan.copy.task_number;
        let ended = match &done {
            Ok(outcome) => {
                let left = outcome.left.as_ref().map_or(0, |walked| {
                    u64::try_from(walked.paths.len()).unwrap_or(u64::MAX)
                });
                self.seams.ledger.borrow_mut().copy_removed(
                    copy,
                    Some(&RemovedCopy {
                        gone: outcome.gone,
                        left,
                    }),
                )
            }
            Err(_) => self.seams.ledger.borrow_mut().copy_removed(copy, None),
        };
        self.changed();
        if let Err(no) = done {
            if let Err(failed) = ended {
                self.seams.log.warn(&format!(
                    "T-{n}'s removal: its mark could not be cleared: {failed}"
                ));
            }
            return Err(no);
        }
        ended?;
        let outcome = done?;
        let view = self.seams.ledger.borrow().kept_copy(project, copy)?.view;
        Ok(CopyRemoved {
            copy: view,
            gone: outcome.gone,
            left: outcome.left.as_ref().map(left_of),
        })
    }

    /// Steps 3 to 12 of a Remove whose copy is marked: what it came to, or why it was refused.
    async fn remove_marked(
        &self,
        project: &cf_ledger::ProjectView,
        plan: &RemovePlan,
    ) -> Result<Outcome, EngineError> {
        let row = &plan.copy;
        let n = row.task_number;
        let main = project_folder(project);
        let folder = PathBuf::from(row.folder.as_deref().unwrap_or_default());
        let git = Git::new(&*self.seams.copies);
        // 3: no window of it open or opening.
        let open = {
            let protected = self.retirement_protected(None);
            let handles = self.seams.ledger.borrow().copy_windows(row.id)?;
            handles
                .into_iter()
                .filter(|(id, _)| plan.windows.contains(id) && protected.contains(id))
                .map(|(_, handle)| handle)
                .collect::<Vec<_>>()
        };
        // 4 to 8.
        let mut seen = match see(git, &main, row, true).await {
            Ok(seen) => seen,
            Err(failed) => return Err(self.removal_refused(n, unread(n), &failed.0)),
        };
        // 8b: on Windows, git can follow a link or junction and delete what it leads to.
        seen.links = self.links_of(row, &seen).await;
        if let Some(first) = refusals(row, &open, &seen).into_iter().next() {
            return Err(first.refused());
        }
        if seen.gone() {
            return Ok(Outcome {
                gone: true,
                left: None,
            });
        }
        // 9: on Windows, no program has the folder as its own.
        let probed = folder.clone();
        let probe = apart(&*self.seams.copies, move || {
            Ok(cf_process::unshared(&probed))
        })
        .await
        .unwrap_or(cf_process::Unshared::Unread(-1));
        match probe {
            cf_process::Unshared::Free => {}
            cf_process::Unshared::Held => {
                return Err(No::new(
                    "copy-held",
                    format!(
                        "a program is working in {}: close it, then remove T-{n}'s copy. Nothing was removed",
                        folder.display()
                    ),
                )
                .refused());
            }
            cf_process::Unshared::Unread(code) => {
                self.seams.log.warn(&format!(
                    "T-{n}'s removal: folder-unread: system error {code}"
                ));
                return Err(No::new(
                    "folder-unread",
                    format!(
                        "{} could not be opened to see whether a program works in it. Nothing was removed",
                        folder.display()
                    ),
                )
                .refused());
            }
        }
        // 10: the unchanged carried files, which an unforced removal would refuse.
        let goes = seen
            .status
            .as_ref()
            .map(|status| status.carried_goes.clone())
            .unwrap_or_default();
        if !goes.is_empty() {
            let changed = delete_carried(self, &main, &folder, row, goes).await;
            match changed {
                Ok(changed) if changed.is_empty() => {}
                Ok(changed) => {
                    return Err(No::new(
                        "carried-changed",
                        format!(
                            "T-{n}'s copy has files ConsensFlow carried into it that were changed while it was being removed ({}). The other carried files, unchanged copies of the project's own, were deleted; nothing else was",
                            named(&changed)
                        ),
                    )
                    .refused());
                }
                Err(said) => return Err(self.removal_refused(n, not_deleted(n), &said)),
            }
        }
        // 11: git removes the worktree, unforced.
        let folder_word = folder.to_string_lossy().into_owned();
        let said = git
            .change(&main, &["worktree", "remove", "--", &folder_word])
            .await;
        if let Ok(said) = &said {
            if said.code != 0 {
                self.seams.log.warn(&format!(
                    "T-{n}'s removal: git ended {}: {}",
                    said.code,
                    said.err.trim_end()
                ));
            }
        }
        // 12: what happened is asked of git, not read off its code.
        let after = match listed(git, &main, &folder).await {
            Ok(after) => after,
            Err(failed) => return Err(self.removal_refused(n, unread(n), &failed.0)),
        };
        if !after.gone() {
            let said = said.map_or_else(|failed| failed.0, |said| said.err);
            return Err(self.removal_refused(
                n,
                No::new(
                    "git-refused",
                    format!(
                        "git did not remove T-{n}'s copy, and {} is still its worktree: git's words are in ConsensFlow's log. The files ConsensFlow had carried into it were deleted first; they were unchanged copies",
                        folder.display()
                    ),
                ),
                &said,
            ));
        }
        let walked = folder.symlink_metadata().is_ok().then(|| {
            let at = folder.clone();
            async move { apart(&*self.seams.copies, move || Ok(walk(&at))).await.ok() }
        });
        let left = match walked {
            Some(walking) => walking.await.filter(|walked| !walked.paths.is_empty()),
            None => None,
        };
        Ok(Outcome { gone: false, left })
    }

    /// A refusal whose cause git said: its words to the log, never to the answer.
    fn removal_refused(&self, n: i64, no: No, said: &str) -> EngineError {
        self.seams.log.warn(&format!(
            "T-{n}'s removal: {}: {}",
            no.kind,
            said.trim_end()
        ));
        no.refused()
    }

    /// At the start: each Remove a stop left marked is settled once, by what `git worktree
    /// list` says of its folder now (D7). Nothing is repaired or deleted.
    pub async fn settle_stopped_removes(&self) -> Result<(), EngineError> {
        let stopped = self.seams.ledger.borrow().stopped_removes()?;
        let git = Git::new(&*self.seams.copies);
        let mut first_error = None;
        for id in stopped {
            let settled: Result<(), EngineError> = async {
                let row: CopyRow = self.seams.ledger.borrow().copy(id)?;
                let folder = PathBuf::from(row.folder.as_deref().unwrap_or_default());
                let main = self
                    .known_project(row.project_id)
                    .ok()
                    .map(|project| project_folder(&project))
                    .filter(|main| main.is_dir());
                let seen = match main {
                    None => StoppedRemove::Unread,
                    Some(main) => match listed(git, &main, &folder).await {
                        Err(_) => StoppedRemove::Unread,
                        Ok(listed) if listed.gone() => StoppedRemove::Gone {
                            left: std::fs::read_dir(&folder)
                                .is_ok_and(|mut entries| entries.next().is_some()),
                        },
                        Ok(_) => StoppedRemove::Kept,
                    },
                };
                self.seams
                    .ledger
                    .borrow_mut()
                    .tell_stopped_remove(id, seen)?;
                self.changed();
                Ok(())
            }
            .await;
            if let Err(error) = settled {
                self.seams
                    .log
                    .warn(&format!("a stopped removal could not be settled: {error}"));
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

/// Step 10 could not delete a carried file: the ones before it in the step may be gone (each an
/// unchanged copy of the project's own), and git was not asked to remove the copy.
fn not_deleted(n: i64) -> No {
    No::new(
        "git-failed",
        format!(
            "Deleting the files ConsensFlow had carried into T-{n}'s copy failed partway: carried files deleted before the failure may be gone (they were unchanged copies of the project's own), and the copy itself was not removed from git. ConsensFlow's log says why"
        ),
    )
}

/// Step 10: each unchanged carried file is checked again and deleted, a link as itself, in one
/// job off the engine's thread with no wait in it. The paths that changed since step 8; the
/// removal stops at the first.
async fn delete_carried(
    dispatcher: &Dispatcher,
    main: &Path,
    folder: &Path,
    row: &CopyRow,
    goes: Vec<String>,
) -> Result<Vec<String>, String> {
    let (main, folder, carried) = (
        main.to_path_buf(),
        folder.to_path_buf(),
        row.carried.clone(),
    );
    apart(&*dispatcher.seams.copies, move || {
        for path in goes {
            let still = carried
                .iter()
                .find(|file| file.path == path)
                .is_some_and(|file| unchanged_carried(&main, &folder, &path, file));
            if !still {
                return Ok(vec![path]);
            }
            std::fs::remove_file(folder.join(&path))?;
        }
        Ok(Vec::new())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_walk_names_files_links_and_empty_folders_and_follows_no_link() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("kept"), "x").unwrap();
        let at = dir.path();
        std::fs::create_dir_all(at.join("a/empty")).unwrap();
        std::fs::write(at.join("a/file"), "x").unwrap();
        std::os::unix::fs::symlink(outside.path(), at.join("out")).unwrap();
        let walked = walk(at);
        assert_eq!(walked.paths, ["a/empty/", "a/file", "out"]);
        assert!(!walked.more);
    }

    #[test]
    fn a_walk_stops_at_its_most() {
        let dir = tempfile::tempdir().unwrap();
        for n in 0..(WALK_MOST + 5) {
            std::fs::write(dir.path().join(format!("f{n}")), "").unwrap();
        }
        let walked = walk(dir.path());
        assert!(walked.more);
        assert_eq!(walked.paths.len(), WALK_MOST);
        let left = left_of(&walked);
        assert_eq!(left.first.len(), PATHS_NAMED);
        assert!(left.more);
    }
}
