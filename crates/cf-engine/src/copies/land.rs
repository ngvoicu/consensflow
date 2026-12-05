//! A feature's look and landing (leads step 20; the features page, section 4). Its owner looks
//! at exactly what would land against the project's branch as it is now, then lands exactly
//! that, by one fast-forward of the project's branch, refused where either branch moved since
//! the look. ConsensFlow makes no merge and no commit in the project's folder: where the project
//! moved on, the owner merges it into the feature and looks again. Every check is made before
//! git is asked to change the project's folder; what git refuses after them is reported as git
//! left it, never undone. No refusal carries git's or a hook's words (D1a decision 28).
//!
//! It reuses step 19's reading of a folder (`accept.rs`): the registered worktree, the
//! operation under way, the status, and what git's refusal left. Nothing is brought into a copy
//! here, so `bring_in` itself is not called: a landing brings nothing in but the fast-forward.

use std::path::{Path, PathBuf};

use cf_base::refusal::Refusal;
use cf_ledger::{ApprovedLanding, CopyRow, Landed, LandingPlan, Look, ToLook};
use cf_proto::ledger::{FeatureLook, LookFile, MessageView, TaskView, UnderTask};

use super::accept::{
    carried_changes, checked_out, entries, is_carried, is_its_worktree, left_by_git, named,
    refused, under_way, Entry, Refused,
};
use super::project_folder;
use crate::dispatcher::Dispatcher;
use crate::git::{self, Git};
use crate::seams::EngineError;

/// The most commit subjects a look names.
const SUBJECTS: usize = 30;

/// Git could not answer: nothing changed by ConsensFlow.
fn unread(number: i64) -> impl Fn(git::Failed) -> Refused {
    move |git::Failed(said)| {
        Refused {
        kind: "git-failed",
        words: format!(
            "T-{number}'s branch could not be looked at or landed: git could not be read. Nothing was changed"
        ),
        said,
    }
    }
}

fn short(head: &str) -> &str {
    &head[..head.len().min(7)]
}

fn commits(count: u64) -> String {
    if count == 1 {
        "1 commit".to_owned()
    } else {
        format!("{count} commits")
    }
}

/// What a look saw in git.
pub(crate) struct Seen {
    pub(crate) look: Look,
    pub(crate) commits: u64,
    pub(crate) subjects: Vec<String>,
    pub(crate) files: Vec<LookFile>,
}

/// The look (the features page, section 4): the feature's worktree is its own, on its branch,
/// in no operation and with nothing uncommitted but what was carried in; the project's folder
/// has a branch checked out; that branch's head is in the feature's; then what would land.
pub(crate) async fn look(
    git: Git<'_>,
    main: &Path,
    to: &ToLook,
    number: i64,
) -> Result<Seen, Refused> {
    let unread = unread(number);
    let (Some(folder), Some(branch)) = (to.copy.folder.as_deref(), to.copy.branch.as_deref())
    else {
        return Err(refused(
            "no-branch-of-its-own",
            format!("T-{number} has no branch: its copy is not made"),
        ));
    };
    let copy = PathBuf::from(folder);
    if !is_its_worktree(git, main, &copy, branch)
        .await
        .map_err(&unread)?
    {
        return Err(refused(
            "copy-moved",
            format!(
                "T-{number}'s folder {folder} is not on its branch {branch}, or is not its worktree any more: put it back on {branch}, then look again"
            ),
        ));
    }
    if let Some(what) = under_way(git, &copy).await.map_err(&unread)? {
        return Err(refused(
            "copy-mid-operation",
            format!(
                "T-{number}'s folder {folder} is in the middle of a {what}: finish it there, then look again"
            ),
        ));
    }
    let status = git
        .ask(
            &copy,
            &["status", "--porcelain=v2", "-z", "--untracked-files=all"],
        )
        .await
        .map_err(&unread)?;
    if status.code != 0 {
        return Err(unread(git::Failed(status.err)));
    }
    let uncommitted: Vec<String> = entries(&status.out)
        .into_iter()
        .map(|entry| match entry {
            Entry::Tracked { path, .. } | Entry::Unmerged(path) | Entry::Untracked(path) => path,
        })
        .filter(|path| !is_carried(path, &to.carried))
        .collect();
    if !uncommitted.is_empty() {
        let count = uncommitted.len();
        return Err(refused(
            "feature-uncommitted",
            format!(
                "{count} {} in T-{number}'s folder {} not committed ({}): commit them, then look",
                if count == 1 { "file" } else { "files" },
                if count == 1 { "is" } else { "are" },
                named(&uncommitted)
            ),
        ));
    }
    let Some(b) = checked_out(git, main).await.map_err(&unread)? else {
        return Err(refused(
            "no-branch",
            format!(
                "the project's folder {} has no branch checked out: check one out there, then look at T-{number} again",
                main.display()
            ),
        ));
    };
    let short_b = b.trim_start_matches("refs/heads/").to_owned();
    let h = git.read(main, &["rev-parse", &b]).await.map_err(&unread)?;
    let x = git
        .read(main, &["rev-parse", &format!("refs/heads/{branch}")])
        .await
        .map_err(&unread)?;
    if !git
        .yes(main, &["merge-base", "--is-ancestor", &h, &x])
        .await
        .map_err(&unread)?
    {
        let behind: u64 = git
            .read(main, &["rev-list", "--count", &format!("{x}..{h}")])
            .await
            .map_err(&unread)?
            .trim()
            .parse()
            .unwrap_or_default();
        return Err(refused(
            "behind-the-project",
            format!(
                "{short_b} has {} T-{number}'s branch does not: merge {short_b} into it in {folder}, run your checks, then look again",
                commits(behind)
            ),
        ));
    }
    let range = format!("{h}..{x}");
    let count: u64 = git
        .read(main, &["rev-list", "--count", &range])
        .await
        .map_err(&unread)?
        .trim()
        .parse()
        .unwrap_or_default();
    let subjects: Vec<String> = git
        .read(main, &["log", "--reverse", "--format=%s", &range])
        .await
        .map_err(&unread)?
        .lines()
        .take(SUBJECTS)
        .map(str::to_owned)
        .collect();
    let numstat = git
        .names(
            main,
            &[
                "diff",
                "--numstat",
                "-z",
                "--no-renames",
                "--no-ext-diff",
                &h,
                &x,
                "--",
            ],
        )
        .await
        .map_err(&unread)?;
    let files = numstat
        .iter()
        .filter_map(|record| {
            let mut parts = record.trim_start_matches('\n').splitn(3, '\t');
            let added = parts.next()?.parse().ok();
            let removed = parts.next()?.parse().ok();
            let path = parts.next()?.to_owned();
            Some(LookFile {
                path,
                added,
                removed,
            })
        })
        .collect();
    Ok(Seen {
        look: Look {
            head: x,
            target: h,
            branch: short_b,
        },
        commits: count,
        subjects,
        files,
    })
}

/// What a landing put on the project's branch.
pub(crate) struct Put {
    pub(crate) head: String,
    pub(crate) branch: String,
    pub(crate) target_was: String,
}

/// The landing (the features page, section 4, steps 2 to 4): the three heads read again and
/// held to the look, no carried file in what would land, the project's folder on the branch
/// and in no operation, then one fast-forward, and the feature's head checked in the branch.
pub(crate) async fn land(
    git: Git<'_>,
    main: &Path,
    feature: &CopyRow,
    look: &Look,
    carried: &[String],
    number: i64,
    action: &str,
) -> Result<Put, Refused> {
    let unread = unread(number);
    let Some(branch) = feature.branch.as_deref() else {
        return Err(refused(
            "no-branch-of-its-own",
            format!("T-{number} has no branch: its copy is not made"),
        ));
    };
    let again = format!("cf feature look T-{number}");
    // 2: X, B and H, each as looked at.
    let x = git
        .read(main, &["rev-parse", &format!("refs/heads/{branch}")])
        .await
        .map_err(&unread)?;
    if x != look.head {
        return Err(refused(
            "look-again",
            format!(
                "T-{number}'s branch moved from {} to {} since you looked at it: {again}",
                short(&look.head),
                short(&x)
            ),
        ));
    }
    let want = format!("refs/heads/{}", look.branch);
    let Some(b) = checked_out(git, main).await.map_err(&unread)? else {
        return Err(refused(
            "no-branch",
            format!(
                "the project's folder {} has no branch checked out; it was on {} when you looked at T-{number}: check {} out there, then land it again. Nothing was changed",
                main.display(),
                look.branch,
                look.branch
            ),
        ));
    };
    if b != want {
        return Err(refused(
            "look-again",
            format!(
                "the project's folder is on {} now, not on {} as when you looked at T-{number}: {again}",
                b.trim_start_matches("refs/heads/"),
                look.branch
            ),
        ));
    }
    let h = git.read(main, &["rev-parse", &b]).await.map_err(&unread)?;
    if h != look.target {
        return Err(refused(
            "look-again",
            format!(
                "{} moved from {} to {} since you looked at T-{number}: {again}",
                look.branch,
                short(&look.target),
                short(&h)
            ),
        ));
    }
    if x == h {
        return Err(refused(
            "nothing-to-land",
            format!(
                "T-{number}'s branch has nothing {} does not: nothing landed",
                look.branch
            ),
        ));
    }
    // 3: no commit that would land touches a carried path, and the head's tree holds none.
    if !carried.is_empty() {
        let (touched, held) = carried_changes(git, main, &h, &x, carried)
            .await
            .map_err(&unread)?;
        if touched || !held.is_empty() {
            let paths = if held.is_empty() {
                carried.to_vec()
            } else {
                held
            };
            return Err(refused(
                "carried-in-branch",
                format!(
                    "T-{number}'s branch has commits of files ConsensFlow carried into a copy ({}): they never land. Take them out of its history, then look and land again. Nothing landed",
                    named(&paths)
                ),
            ));
        }
    }
    // 4: the project's folder, then the one fast-forward.
    if let Some(what) = under_way(git, main).await.map_err(&unread)? {
        return Err(refused(
            "project-mid-operation",
            format!(
                "the project's folder {} is in the middle of a {what}: finish it there, then land T-{number} again. Nothing was changed",
                main.display()
            ),
        ));
    }
    let sparse = git
        .ask(main, &["config", "--bool", "core.sparseCheckout"])
        .await
        .map_err(&unread)?;
    if sparse.out.trim() == "true" {
        return Err(refused(
            "project-mid-operation",
            format!(
                "the project's folder {} has a sparse checkout: ConsensFlow lands nothing into one. Nothing was changed",
                main.display()
            ),
        ));
    }
    super::reflog::establish_base(git, main, &look.branch, &h, action)
        .await
        .map_err(|failed| Refused {
            kind: "git-failed",
            words: format!(
                "T-{number}'s landing could not establish its reflog proof. Nothing landed"
            ),
            said: failed.0,
        })?;
    // Nothing that asks Git comes between these last reads and the merge. Git itself
    // can still race a person's checkout after the reads; verify the transition afterwards.
    let checkout = checked_out(git, main).await.map_err(&unread)?;
    let target_at_merge = git.read(main, &["rev-parse", &b]).await.map_err(&unread)?;
    let feature_at_merge = git
        .read(main, &["rev-parse", &format!("refs/heads/{branch}")])
        .await
        .map_err(&unread)?;
    if checkout.as_deref() != Some(b.as_str()) || target_at_merge != h || feature_at_merge != x {
        return Err(refused(
            "look-again",
            format!("a branch or the project's checkout moved since you looked at T-{number}: {again}. Nothing landed"),
        ));
    }
    let merged = git.marked_merge(main, &x, action).await.map_err(|failed| Refused {
        kind: "landing-unverified",
        words: format!("git may have changed {} while landing T-{number}; the landing is not yet verified. Nothing was undone", look.branch),
        said: failed.0,
    })?;
    let proven = super::reflog::proves(git, main, &look.branch, &h, &x, action)
        .await
        .map_err(|failed| Refused {
            kind: "landing-unverified",
            words: format!("git may have changed {} while landing T-{number}; its reflog could not be read, so nothing was recorded. Nothing was undone", look.branch),
            said: failed.0,
        })?;
    if proven {
        return Ok(Put {
            head: x,
            branch: look.branch.clone(),
            target_was: h,
        });
    }
    if merged.code != 0 {
        let left = left_by_git(git, main, &h, &x).await;
        let way = if left.in_the_way.is_empty() {
            String::new()
        } else {
            format!(" Files in the way there: {}.", named(&left.in_the_way))
        };
        return Err(Refused {
            kind: "git-refused",
            words: format!(
                "git did not land T-{number} on {}: the project's folder {} shows {} files changed{}, as git left it, and nothing was undone.{way} Nothing landed: mend the folder, then land T-{number} again",
                look.branch,
                main.display(),
                left.shown,
                if left.lock { " and a lock file" } else { "" }
            ),
            said: String::from("the fast-forward was refused"),
        });
    }
    Err(refused(
        "landing-unverified",
        format!("git changed a branch or checkout while landing T-{number}, but {} has no matching {} to {} reflog entry. Nothing was recorded; inspect the folder as git left it", look.branch, short(&h), short(&x)),
    ))
}

/// What `cf feature land` answers: landed, or held at the gate for the person.
#[derive(Debug)]
pub enum LandAnswer {
    Landed {
        task: Box<TaskView>,
        head: String,
        branch: String,
        target_was: String,
    },
    Held(Box<MessageView>),
}

struct LandingRun {
    copy: Box<CopyRow>,
    look: Look,
    carried: Vec<String>,
    recovering: bool,
}

impl Dispatcher {
    /// Resolve and record a check of a feature.
    pub async fn check_feature(
        &self,
        project: i64,
        number: i64,
        commit: Option<String>,
        mut check: cf_ledger::NewCheck,
    ) -> Result<TaskView, EngineError> {
        let project = self.known_project(project)?;
        let turn = self.copies.turn(project.id);
        let _taken = turn.lock().await;
        let view = self
            .seams
            .ledger
            .borrow()
            .feature_to_check(project.id, number, &check)?;
        let Some(feature) = view.feature else {
            return Err(EngineError::said(
                "not-a-feature",
                format!("T-{number} is no feature (cf task list shows them)"),
            ));
        };
        let branch = feature
            .copy
            .as_ref()
            .and_then(|copy| copy.branch.as_deref());
        let folder = project_folder(&project);
        let git = Git::new(&*self.seams.copies);
        let no_branch = || {
            EngineError::from(Refusal::with_status(
                "no-branch-of-its-own",
                format!(
                    "T-{number} has no branch: {}",
                    feature
                        .no_copy_because
                        .as_deref()
                        .unwrap_or("its copy is not made")
                ),
                409,
            ))
        };
        if feature.no_copy_because.is_some() {
            return Err(no_branch());
        }
        let top = git
            .read(&folder, &["rev-parse", "--show-toplevel"])
            .await
            .map_err(|_| no_branch())?;
        let actual = std::fs::canonicalize(Path::new(&top)).map_err(|_| no_branch())?;
        let expected = std::fs::canonicalize(&folder).map_err(|_| no_branch())?;
        if actual != expected {
            return Err(no_branch());
        }
        let own = git
            .read(&folder, &["rev-parse", "--git-dir"])
            .await
            .map_err(|_| no_branch())?;
        let common = git
            .read(&folder, &["rev-parse", "--git-common-dir"])
            .await
            .map_err(|_| no_branch())?;
        if std::fs::canonicalize(folder.join(own)).map_err(|_| no_branch())?
            != std::fs::canonicalize(folder.join(common)).map_err(|_| no_branch())?
        {
            return Err(no_branch());
        }
        let named = commit.is_some();
        let last_landing = !named && !feature.landed.is_empty();
        let given = match commit {
            Some(given) => given,
            None => {
                if let Some(landing) = feature.landed.last() {
                    landing.head.clone()
                } else {
                    format!("refs/heads/{}", branch.ok_or_else(no_branch)?)
                }
            }
        };
        if last_landing {
            check.head = given;
            let task = self
                .seams
                .ledger
                .borrow_mut()
                .check_feature(project.id, number, &check)?;
            self.changed();
            return Ok(task);
        }
        let not_its = || {
            EngineError::from(Refusal::with_status(
                "not-its-commit",
                format!("{given} is not on T-{number}'s branch"),
                409,
            ))
        };
        if named
            && (given.len() < 4
                || given.len() > 40
                || !given.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err(not_its());
        }
        let object = format!("{given}^{{commit}}");
        let resolved = git
            .ask(
                &folder,
                &["rev-parse", "--verify", "--end-of-options", &object],
            )
            .await
            .map_err(|_| not_its())?;
        let head = resolved.out.trim();
        if resolved.code != 0 || head.len() != 40 || !head.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(not_its());
        }
        if feature.landed.iter().any(|landing| landing.head == head) {
            // An immutable landing remains the feature's even if its branch moved back.
        } else if let Some(branch) = branch {
            let reference = format!("refs/heads/{branch}");
            if !git
                .yes(&folder, &["merge-base", "--is-ancestor", head, &reference])
                .await
                .map_err(|_| not_its())?
            {
                return Err(not_its());
            }
        } else {
            return Err(no_branch());
        }
        check.head = head.to_owned();
        let task = self
            .seams
            .ledger
            .borrow_mut()
            .check_feature(project.id, number, &check)?;
        self.changed();
        Ok(task)
    }
    /// Reconcile an attempt left by a stop, before the old stop notice clears its mark.
    pub(super) async fn recover_stopped_landing(&self, copy: CopyRow) -> Result<bool, EngineError> {
        let Some(attempt) = self.seams.ledger.borrow().landing_attempt(copy.id)? else {
            return Ok(false);
        };
        let Some(number) = copy.busy_task else {
            return Ok(false);
        };
        let turn = self.copies.turn(copy.project_id);
        let _taken = turn.lock().await;
        let result = self
            .run_landing(
                copy.project_id,
                number,
                &attempt.owner,
                LandingRun {
                    copy: Box::new(copy.clone()),
                    look: attempt.look,
                    carried: Vec::new(),
                    recovering: true,
                },
            )
            .await;
        let words = match result {
            Ok(LandAnswer::Landed { .. }) => format!("ConsensFlow stopped while it was landing T-{number}; the recorded attempt was recovered and its landing recorded."),
            Ok(LandAnswer::Held(_)) => format!("ConsensFlow stopped while it was landing T-{number}; its attempt remains held."),
            Err(error) => format!("ConsensFlow stopped while it was landing T-{number}; its attempt could not be completed: {}", error.refusal()),
        };
        self.seams.ledger.borrow_mut().tell_landing_recovery(
            copy.project_id,
            number,
            &attempt.owner,
            &words,
        )?;
        self.changed();
        Ok(true)
    }

    /// `cf feature look` of feature `number` by `by`: what would land against the project's
    /// branch as it is now. It keeps the look, which a landing holds both branches to.
    pub async fn look_at_feature(
        &self,
        project: i64,
        number: i64,
        by: &str,
    ) -> Result<FeatureLook, EngineError> {
        let project = self.known_project(project)?;
        // Makings, bring-ins and landings of one project take turns (D1a decision 34).
        let turn = self.copies.turn(project.id);
        let _taken = turn.lock().await;
        let to = self
            .seams
            .ledger
            .borrow()
            .feature_to_look(project.id, number, by)?;
        let main = project_folder(&project);
        let git = Git::new(&*self.seams.copies);
        let seen = look(git, &main, &to, number)
            .await
            .map_err(|no| self.refusal(number, "look", no))?;
        let mut ledger = self.seams.ledger.borrow_mut();
        ledger.looked(project.id, number, by, &seen.look)?;
        let unaccepted = ledger
            .unaccepted_under(project.id, number)?
            .into_iter()
            .map(|(number, state)| UnderTask { number, state })
            .collect();
        drop(ledger);
        self.changed();
        Ok(FeatureLook {
            task: number,
            head: seen.look.head,
            target: seen.look.target,
            branch: seen.look.branch,
            feature_branch: to.copy.branch.clone().unwrap_or_default(),
            folder: to.copy.folder.clone().unwrap_or_default(),
            commits: seen.commits,
            subjects: seen.subjects,
            files: seen.files,
            unaccepted,
        })
    }

    /// `cf feature land` of feature `number` by `by`: exactly what was looked at, by one
    /// fast-forward of the project's branch; held at the gate where the project's approval is
    /// on.
    pub async fn land_feature(
        &self,
        project: i64,
        number: i64,
        by: &str,
    ) -> Result<LandAnswer, EngineError> {
        self.landing(project, number, by).await
    }

    async fn landing(
        &self,
        project: i64,
        number: i64,
        by: &str,
    ) -> Result<LandAnswer, EngineError> {
        let project = self.known_project(project)?;
        let turn = self.copies.turn(project.id);
        let _taken = turn.lock().await;
        // A stop may have left an attempt whose proposal a later look cannot replace.
        let pending = self
            .seams
            .ledger
            .borrow()
            .pending_landing_for_owner(project.id, number, by)?;
        if let Some((copy, attempt)) = pending {
            return self
                .run_landing(
                    project.id,
                    number,
                    &attempt.owner,
                    LandingRun {
                        copy: Box::new(copy),
                        look: attempt.look,
                        carried: Vec::new(),
                        recovering: true,
                    },
                )
                .await;
        }
        let plan = self
            .seams
            .ledger
            .borrow_mut()
            .begin_landing(project.id, number, by, false)?;
        let (copy, look, carried) = match plan {
            LandingPlan::Held { message } => {
                self.changed();
                return Ok(LandAnswer::Held(message));
            }
            LandingPlan::Land {
                copy,
                look,
                carried,
            } => (copy, look, carried),
        };
        self.run_landing(
            project.id,
            number,
            by,
            LandingRun {
                copy,
                look,
                carried,
                recovering: false,
            },
        )
        .await
    }

    async fn run_landing(
        &self,
        project: i64,
        number: i64,
        by: &str,
        run: LandingRun,
    ) -> Result<LandAnswer, EngineError> {
        let LandingRun {
            copy,
            look,
            carried,
            recovering,
        } = run;
        let project = self.known_project(project)?;
        let main = project_folder(&project);
        let git = Git::new(&*self.seams.copies);
        let attempt = self
            .seams
            .ledger
            .borrow()
            .landing_attempt(copy.id)?
            .ok_or_else(|| {
                EngineError::Refused(Refusal::with_status(
                    "not-marked",
                    "the landing has no recorded attempt",
                    409,
                ))
            })?;
        let action = format!("consensflow-land:{}", attempt.id);
        let proven = if recovering {
            super::reflog::proves(
            git,
            &main,
            &attempt.look.branch,
            &attempt.look.target,
            &attempt.look.head,
            &action,
        )
            .await
            .map_err(|failed| {
            self.refusal(
                number,
                "landing",
                Refused {
                    kind: "landing-unverified",
                    words: format!(
                        "T-{number}'s prior landing could not be verified; no receipt was written; inspect the folder as Git left it"
                    ),
                    said: failed.0,
                },
            )
            })?
        } else {
            false
        };
        // With no matching entry, a moved target does not prove whether this attempt
        // or another Git operation moved it. Preserve the mark for inspection.
        if recovering && !proven {
            let target_ref = format!("refs/heads/{}", attempt.look.branch);
            let at = git
                .read(&main, &["rev-parse", "--verify", &target_ref])
                .await
                .map_err(|failed| {
                    self.refusal(
                        number,
                        "landing",
                        Refused {
                            kind: "landing-unverified",
                            words: format!("T-{number}'s prior landing could not be verified; inspect the folder as Git left it"),
                            said: failed.0,
                        },
                    )
                })?;
            if at != attempt.look.target {
                return Err(self.refusal(
                    number,
                    "landing",
                    refused(
                        "landing-unverified",
                        format!("T-{number}'s target moved without a matching landing proof; inspect the folder as Git left it"),
                    ),
                ));
            }
        }
        // Today's eligibility is relevant only if Git still needs to be run. A completed
        // landing is a historical fact even if its feature was cancelled in the meantime.
        let carried = if recovering && !proven {
            let current = self
                .seams
                .ledger
                .borrow()
                .landing_recovery_owner(project.id, number)?;
            if current.as_deref() != Some(by) {
                self.seams.ledger.borrow_mut().end_landing(copy.id)?;
                self.changed();
                return Err(self.refusal(number, "landing", refused("look-again", format!("T-{number}'s landing owner changed; the current owner must look again. Nothing landed"))));
            }
            let eligible = self
                .seams
                .ledger
                .borrow()
                .feature_to_land(project.id, number, by);
            match eligible {
                Ok(to) => to.carried,
                Err(error) if error.code().is_some_and(|code| code != "ledger-broken") => {
                    self.seams.ledger.borrow_mut().end_landing(copy.id)?;
                    self.changed();
                    return Err(error.into());
                }
                Err(error) => return Err(error.into()),
            }
        } else {
            carried
        };
        let result = if proven {
            Ok(Put {
                head: attempt.look.head,
                branch: attempt.look.branch,
                target_was: attempt.look.target,
            })
        } else {
            land(git, &main, &copy, &look, &carried, number, &action).await
        };
        match result {
            Ok(put) => {
                let task = self.seams.ledger.borrow_mut().landed(&Landed {
                    project: project.id,
                    number,
                    by: by.to_owned(),
                    copy: copy.id,
                    head: put.head.clone(),
                    branch: put.branch.clone(),
                    target_was: put.target_was.clone(),
                })?;
                self.changed();
                Ok(LandAnswer::Landed {
                    task: Box::new(task),
                    head: put.head,
                    branch: put.branch,
                    target_was: put.target_was,
                })
            }
            Err(no) => {
                if no.kind != "landing-unverified" {
                    self.seams.ledger.borrow_mut().end_landing(copy.id)?;
                }
                self.changed();
                Err(self.refusal(number, "landing", no))
            }
        }
    }

    /// The person approves the landing held at the gate as `message`: it lands, as its owner
    /// would have landed it, if neither branch moved since the look; the owner is told what came
    /// of it either way.
    pub async fn approve_landing(&self, message: i64) -> Result<MessageView, EngineError> {
        let project = self
            .seams
            .ledger
            .borrow()
            .message(message)?
            .ok_or_else(|| {
                EngineError::Refused(Refusal::with_status(
                    "unknown-message",
                    format!("no message {message}"),
                    404,
                ))
            })?
            .project_id;
        let turn = self.copies.turn(project);
        let _taken = turn.lock().await;
        let ApprovedLanding {
            project,
            number,
            owner,
            look,
            copy,
            carried,
        } = self
            .seams
            .ledger
            .borrow_mut()
            .approve_landing(message, "human")?;
        let words = match self
            .run_landing(
                project,
                number,
                &owner,
                LandingRun {
                    copy,
                    look,
                    carried,
                    recovering: false,
                },
            )
            .await
        {
            Ok(LandAnswer::Landed {
                head,
                branch,
                target_was,
                ..
            }) => format!(
                "The person approved T-{number}'s landing: {branch} is at {} now, from {}.",
                short(&head),
                short(&target_was)
            ),
            Ok(LandAnswer::Held(_)) => {
                format!("The person approved T-{number}'s landing, and it waits again.")
            }
            Err(EngineError::Refused(refusal)) if refusal.code == "landing-unverified" => format!(
                "The person approved T-{number}'s landing, but its outcome is not verified: {}",
                refusal.message
            ),
            Err(EngineError::Refused(refusal))
                if refusal.code == "look-again" || refusal.code == "git-failed" =>
            {
                format!(
                    "The person approved T-{number}'s landing, and nothing landed: {}",
                    refusal.message
                )
            }
            Err(EngineError::Refused(refusal)) => format!(
                "The person approved T-{number}'s landing, and nothing was recorded: {}",
                refusal.message
            ),
            Err(other) => return Err(other),
        };
        self.seams
            .ledger
            .borrow_mut()
            .tell_landing_owner(project, number, &words)?;
        self.changed();
        let view = self.seams.ledger.borrow().message(message)?;
        view.ok_or_else(|| {
            EngineError::Refused(Refusal::with_status(
                "unknown-message",
                format!("no message {message}"),
                404,
            ))
        })
    }

    /// A refusal of a look or a landing: git's words to the log alone.
    fn refusal(&self, number: i64, what: &str, no: Refused) -> EngineError {
        if !no.said.is_empty() {
            self.seams
                .log
                .warn(&format!("T-{number}'s {what}: {}: {}", no.kind, no.said));
        }
        EngineError::Refused(Refusal::with_status(no.kind, no.words, 409))
    }
}
