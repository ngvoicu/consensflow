//! What a release asks of GitHub, through `gh`: its workflow runs, the artifact CI keeps of
//! a commit's publisher, and the files of the feeds branch, through the API alone.
//!
//! A run is watched as release-305.sh watched it: the newest run of the
//! workflow (on the commit, by the event) that is not the one that was newest
//! before it was asked for, then looked at until it has ended. `gh run watch`
//! can return before a run ends, so only the run's own status is read.
//!
//! A hand run of the Release workflow (the trial, [`Release::trial`]) and of the
//! Feeds workflow (the offer, [`Release::feeds_run`]) is started with `gh workflow
//! run` on main and watched the same way, by the event that started it. A watched
//! run that does not end green is refused with what failed in it, the job and the
//! step, and the address to read it at. A run is bound to the commit it is watched
//! for twice: it is looked for by that commit, and once found, its own `headSha`
//! must be it. A `gh` that cannot be asked about a run, once it is asked for, is a
//! refusal too, naming the run and what is left of it.
//!
//! CI is not watched by its newest run: whether it passed a commit is asked as
//! the release's own gate asks it (cf-release's `ci_passed::verdict`, through
//! `gh api`), so that a commit the command tags is one the tag's run takes, and
//! one it refuses is one the tag's run would refuse. It is asked again while a
//! run of CI on the commit goes on, or none has appeared yet. The run that passed
//! a commit keeps what the commit's publisher writes ([`Release::plan_holds`]).
//!
//! A new feed is read through the API ([`Release::named_by`]), never at its public
//! address: what the public is served is the prover's to say.

mod branch;
mod ci;
mod offer;
mod plan;
mod runs;
mod trial;

#[cfg(test)]
pub(super) use plan::plan_problems;
pub(super) use runs::{finish_by_hand, rerun_advice, Left, Watched};
