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
    /// The asset those bytes were read from, as the listing described it when they were: what
    /// is replaced is held to being that one still.
    pub identity: Asset,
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
    let identity = state.asset(asset).cloned().unwrap_or(Asset {
        name: asset.to_string(),
        size: None,
        state: None,
        api_url: None,
        digest: None,
    });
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
        // A later release a feed already serves is that release's own bytes, or it is not one to
        // be left in place: it is held to the latest.json its own release published.
        let own = reads.file(&format!("{}/v{named}/latest.json", run.base));
        match own {
            Ok(own) if own == served => {}
            Ok(_) => {
                return Err(format!(
                    "{feed} serves {named} with bytes that are not the latest.json of v{named}'s own release: it is left as it is"
                ))
            }
            Err(refusal) => {
                return Err(format!(
                    "{feed} serves {named}, and v{named}'s own latest.json cannot be read to authenticate it ({}): it is left as it is",
                    refusal.why
                ))
            }
        }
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
        identity,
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

/// Whether `now` is the asset `then` described: the same id, size and digest.
fn same_asset(now: &Asset, then: &Asset) -> bool {
    now.id() == then.id() && now.size == then.size && now.digest == then.digest
}

/// Whether the rename of `from` to `to` was carried out all the same, for a rename whose reply was
/// lost fails to the caller and is done: the feed now holds `to`, and it is the asset `from` was.
fn renamed_all_the_same(run: &Run, feed: &str, from: &Asset, to: &str) -> bool {
    run.runner
        .state(feed)
        .ok()
        .flatten()
        .and_then(|state| state.asset(to).map(|found| found.id() == from.id()))
        .unwrap_or(false)
}

/// Whether the feed already holds `to` as the asset `from` was (`from` is none: it does not).
fn renamed_all_the_same_asset(run: &Run, feed: &str, from: Option<&Asset>, to: &str) -> bool {
    from.is_some_and(|from| renamed_all_the_same(run, feed, from, to))
}

/// Replaces a feed's latest.json by `dir/latest.json` without a moment in which
/// there is none that an upload could stretch: the new one is uploaded beside
/// it, and the names swapped by two renames. The asset replaced is the one the plan read
/// (`identity`). A failure puts back what was, and a rename whose reply was lost is not a failure
/// where the feed holds it done.
fn swap(run: &Run, feed: &str, identity: &Asset) -> Result<(), Failure> {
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
    match held.asset(LATEST) {
        Some(now) if same_asset(now, identity) => {}
        _ => {
            runner.ask(&clear_next);
            return Err(Failure::new(format!(
                "{feed}'s {LATEST} is not the asset the plan read: another run replaced it, and this one stops"
            )));
        }
    }
    if let Err(cause) = runner.rename(run.repo, held.asset(LATEST), PREVIOUS) {
        let done = held
            .asset(LATEST)
            .is_some_and(|old| renamed_all_the_same(run, feed, old, PREVIOUS));
        if !done {
            runner.ask(&clear_next);
            return Err(cause);
        }
    }
    if let Err(cause) = runner.rename(run.repo, held.asset(NEXT), LATEST) {
        // Put the old one back first: where this rename was in fact carried out, that is refused
        // (the name is taken), and the feed then holds the new one, which is what was wanted.
        let aside = held.asset(LATEST).map(|asset| Asset {
            name: PREVIOUS.to_string(),
            ..asset.clone()
        });
        // Putting the old one back is tried a few times: a feed without its latest.json is the one
        // moment the swap cannot afford, and a failure that lasts a call is not the end of it.
        let mut put_back = Ok(());
        for _ in 0..3 {
            put_back = runner.rename(run.repo, aside.as_ref(), LATEST);
            if put_back.is_ok() || renamed_all_the_same_asset(run, feed, aside.as_ref(), LATEST) {
                put_back = Ok(());
                break;
            }
        }
        if let Err(again) = put_back {
            let done = held
                .asset(NEXT)
                .is_some_and(|new| renamed_all_the_same(run, feed, new, LATEST));
            if !done {
                let now = runner.state(feed).ok().flatten();
                let lacks = now.as_ref().is_none_or(|state| !state.has(LATEST));
                return Err(Failure::new(if lacks {
                    format!(
                        "{cause}; and {feed} lacks its {LATEST} until this is run again, for putting {PREVIOUS} back failed: {again}"
                    )
                } else {
                    format!("{cause}; {feed} holds a {LATEST} and a {PREVIOUS} that running this again settles: {again}")
                }));
            }
        } else {
            return Err(cause);
        }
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
        swap(run, &planned.mv.feed, &planned.identity)?;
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
