//! One feed, in the two halves of a publication: what it serves now, read before anything is
//! written, and then what is done to it: what a swap that was cut short left beside latest.json
//! settled, latest.json swapped for this release's, the feed titled as pinned.
//!
//! A feed is never made here, and one that is not there, or serves nothing, or serves something
//! that is not a latest.json, or cannot be read, is a failure and never an empty feed to fill:
//! the feeds are made once, by the setup ([`setup`](crate::setup)), before any release moves them.

use std::fs;

use crate::failure::Failure;
use crate::gh::{Asset, ReleaseState};
use crate::publish::{Run, LATEST};
use crate::read::{Reader, Refusal};
use crate::rule::Move;
use crate::version::{named_release, Version};

/// Beside latest.json while one is being swapped for another.
const NEXT: &str = "latest.next.json";
const PREVIOUS: &str = "latest.previous.json";

/// What is to be done to a feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Its latest.json is swapped for this release's.
    Write,
    /// It already serves this release's latest.json.
    Same,
    /// It already names a later release, which it is left at: no feed is moved backward.
    Later(Version),
}

/// A feed a release moves, as it was read before anything was written, and what is to be done.
pub struct Planned {
    pub mv: Move,
    pub state: ReleaseState,
    /// What it serves: its latest.json, or the previous one where a swap was cut short between
    /// its two renames and latest.json is not there.
    pub served: Vec<u8>,
    /// The release the feed named, which is none only where it is not one: never, for a planned feed.
    pub named: Version,
    pub action: Action,
}

/// The words the apps and the people reading a feed's page are told it is.
pub fn label_of(feed: &str) -> String {
    let name = feed.split_once('-').map_or(feed, |(_, name)| name);
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// Why a feed that cannot be read is not one to move: it is not known what it serves.
fn unreadable(feed: &str, refusal: &Refusal) -> String {
    format!(
        "{feed} cannot be read ({}): it is not known what it serves, and no feed is moved backward",
        refusal.why
    )
}

/// What `feed` serves, as `run` is about to move it to `built`, or why it may not be: read only.
pub fn read(run: &Run, reads: &Reader, mv: &Move, built: &[u8]) -> Result<Planned, String> {
    let feed = mv.feed.as_str();
    let state = match run.runner.state(feed) {
        Ok(Some(state)) => state,
        Ok(None) => {
            return Err(format!(
                "{feed} does not exist: the feeds are made once, by `cf-publish feeds setup`, before a release moves them, and no release makes one"
            ))
        }
        Err(cause) => return Err(format!("{feed} cannot be looked at: {cause}")),
    };
    let asset = if state.has(LATEST) {
        LATEST
    } else if state.has(PREVIOUS) {
        PREVIOUS
    } else {
        return Err(format!(
            "{feed} holds no {LATEST}: it is not an empty feed to fill, and it is left as it is"
        ));
    };
    let served = match reads.served(&format!("{}/{feed}/{asset}", run.base)) {
        Ok(served) => served,
        Err(refusal) => return Err(unreadable(feed, &refusal)),
    };
    let Some(named) = named_release(&served) else {
        return Err(format!(
            "{feed} serves something that is not a latest.json naming a release: it is left as it is"
        ));
    };
    if let Some(frozen) = &mv.frozen_at {
        if named > *frozen {
            return Err(format!(
                "{feed} serves {named}, after {frozen}, the release it is frozen at: no release moves it, and it is left as it is"
            ));
        }
    }
    let action = if served == built {
        Action::Same
    } else if named > *run.version {
        Action::Later(named.clone())
    } else if named == *run.version {
        return Err(format!(
            "{feed} serves {named} with other bytes than this release's latest.json: a feed is rewritten only with the bytes it already has, so the files of the original build are needed"
        ));
    } else {
        Action::Write
    };
    Ok(Planned {
        mv: mv.clone(),
        state,
        served,
        named,
        action,
    })
}

/// Puts what a swap that was cut short left beside latest.json right: the previous latest.json
/// back if latest.json is gone, then what is left of a swap gone. Resolves to what the feed
/// holds now.
pub fn settle(run: &Run, feed: &str, state: ReleaseState) -> Result<ReleaseState, Failure> {
    let runner = &run.runner;
    let mut moved = false;
    if !state.has(LATEST) && state.has(PREVIOUS) {
        runner.rename(run.repo, state.asset(PREVIOUS), LATEST)?;
        moved = true;
    } else if state.has(PREVIOUS) {
        let args = ["release", "delete-asset", feed, PREVIOUS, "--yes"];
        runner.must(&args, &format!("clearing {PREVIOUS}"))?;
        moved = true;
    }
    if state.has(NEXT) {
        let args = ["release", "delete-asset", feed, NEXT, "--yes"];
        runner.must(&args, &format!("clearing {NEXT}"))?;
        moved = true;
    }
    if !moved {
        return Ok(state);
    }
    runner
        .state(feed)?
        .ok_or_else(|| Failure::new(format!("the feed {feed} is gone")))
}

/// Replaces a feed's latest.json by `dir/latest.json` without a moment in which
/// there is none that an upload could stretch: the new one is uploaded beside
/// it, and the names swapped by two renames. A failure puts back what was.
fn swap(run: &Run, feed: &str) -> Result<(), Failure> {
    let runner = &run.runner;
    let copied = fs::copy(run.dir.join(LATEST), run.dir.join(NEXT));
    copied.map_err(|cause| Failure::new(format!("could not copy {LATEST} to {NEXT}: {cause}")))?;
    let clear_next = ["release", "delete-asset", feed, NEXT, "--yes"];
    if let Err(cause) = runner.must(
        &["release", "upload", feed, NEXT],
        &format!("uploading the new {LATEST} to {feed}"),
    ) {
        runner.ask(&clear_next);
        return Err(cause);
    }
    let held = runner
        .state(feed)?
        .ok_or_else(|| Failure::new(format!("the feed {feed} is gone")))?;
    if let Err(cause) = runner.rename(run.repo, held.asset(LATEST), PREVIOUS) {
        runner.ask(&clear_next);
        return Err(cause);
    }
    if let Err(cause) = runner.rename(run.repo, held.asset(NEXT), LATEST) {
        let aside = held.asset(LATEST).map(|asset| Asset {
            name: PREVIOUS.to_string(),
            ..asset.clone()
        });
        if let Err(again) = runner.rename(run.repo, aside.as_ref(), LATEST) {
            return Err(Failure::new(format!(
                "{cause}; and {feed} lacks its {LATEST} until this is run again, for putting {PREVIOUS} back failed: {again}"
            )));
        }
        return Err(cause);
    }
    let cleared = runner.ask(&["release", "delete-asset", feed, PREVIOUS, "--yes"]);
    if cleared.status != 0 {
        runner.log(&format!(
            "{PREVIOUS} of {feed} was not cleared; the next run settles it"
        ));
    }
    Ok(())
}

/// What `planned` was read as, now done: what was left beside its latest.json is settled, and
/// its latest.json swapped for `dir/latest.json` where that is the plan.
pub fn carry_out(run: &Run, planned: &Planned) -> Result<(), Failure> {
    let state = settle(run, &planned.mv.feed, planned.state.clone())?;
    if planned.action == Action::Write {
        if !state.has(LATEST) {
            return Err(Failure::new(format!(
                "{} holds no {LATEST} after what a cut-short swap left was settled",
                planned.mv.feed
            )));
        }
        swap(run, &planned.mv.feed)?;
    }
    Ok(())
}

/// A feed frozen at this release is marked as pinned: `successor` is the feed the apps go on to
/// read. Done once the feed is known to serve this release's bytes.
pub fn mark_pinned(run: &Run, feed: &str, successor: &str) -> Result<(), Failure> {
    let title = format!("{} update feed, pinned", label_of(feed));
    let notes = format!(
        "Pinned to ConsensFlow {}, the last release this feed serves: the apps before it read this feed and install it, and from it on read {successor}. Never move this feed, and never delete this release or the one it names.",
        run.version
    );
    run.runner.must(
        &[
            "release", "edit", feed, "--title", &title, "--notes", &notes,
        ],
        &format!("marking {feed} as pinned"),
    )?;
    Ok(())
}
