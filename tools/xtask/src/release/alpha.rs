//! `release alpha`: the version the sources agree on, `X.Y.Z-alpha.N`, from
//! `main` as upstream has it, to `feed-alpha` alone. The steps are the module's
//! above; this is their order.

use cf_publish::version::Version;
use cf_release::version::source_version;

use super::github::{Left, Watched};
use super::{notes_at, plain_of, refused, short, Error, Options, Release};

pub(super) fn release(release: &mut Release, options: &Options) -> Result<String, Error> {
    let version = source_version(&release.root).map_err(|cause| refused(cause.to_string()))?;
    plain_of(&version)?;
    let notes = notes_at(&options.notes)?;
    let commit = release.main_as_upstream_has_it()?;
    let tag = format!("v{version}");
    release.tag_is_new(&tag)?;

    // The publisher never moves a feed backward: a version the rolling feed does not come
    // before would be released and never served. The rolling feed is the one the release moves
    // (`feed2-alpha`), never a frozen one, which keeps serving its bridge for good; the other
    // channel's is read too, and must exist (the setup made it).
    let rolling = release.rolling_feed(&version)?;
    let served = release.served_by(&rolling)?;
    let ours = Version::parse(&version).map_err(|cause| refused(cause.to_string()))?;
    if served >= ours {
        return Err(refused(format!(
            "{rolling} serves {served}, which {version} does not come after: set a later version"
        )));
    }
    let stable_feed = release.unmoved_feed(&version);
    let stable_before = release.served_by(&stable_feed)?;
    release.say(&format!(
        "{version} on {}: {rolling} serves {served}",
        short(&commit)
    ));
    release.candidate_agrees(&commit)?;
    release.minimum_fits(&commit, &version)?;

    // CI's green run of main's commit is the gate: the Release run of the tag
    // checks that it passed (its `gate` job), by this same rule, and runs it no
    // more, and its own jobs build, sign and smoke-test the packages before
    // anything publishes.
    release.ci_passed(&commit, Left::Nothing)?;
    if options.dry_run {
        return Ok(format!(
            "dry run: every check passed; a hand run of release.yml would be started on {} with {} \
             as the notes it reads, and once it ended green {tag} would be tagged on it with them and \
             pushed to origin and upstream\n",
            short(&commit),
            notes.display()
        ));
    }

    // The same jobs as the tag's run, tried first: a tag whose run fails is
    // never moved, so what it would fail on is found out before there is one.
    // A hand run is of main's head, and CI may have been waited for a long
    // while: main must still be the commit CI passed, as upstream has it, or
    // the run would be of something else. (A main that moves after this, before
    // GitHub takes its head, is `trial`'s to find: it is looked for by the commit.)
    let head = release.main_as_upstream_has_it()?;
    if head != commit {
        return Err(refused(format!(
            "main moved on from {} to {} while CI was watched: a hand run is of main's head, and this release \
             is of {}; run again",
            short(&commit),
            short(&head),
            short(&commit)
        )));
    }
    release.trial(&commit, &notes)?;

    let before = release.newest_run("release.yml", Some(&commit), Some("push"))?;
    release.tag_and_push(&tag, &notes, &commit)?;
    let run = release.watch(&Watched {
        label: "release",
        workflow: "release.yml",
        commit: &commit,
        event: Some("push"),
        before,
        left: Left::Tag(&tag),
        head: None,
    })?;
    let moved = release.feeds_moved(&version)?;
    for feed in &moved {
        release.wait_for_feed(feed, &version, run)?;
    }
    // By the release it names, read as the one before was: a 404 is no change.
    let stable_after = release.served_after(&stable_feed, run, &stable_before)?;
    if stable_after != stable_before {
        return Err(refused(format!(
            "{stable_feed} serves {stable_after}, and served {stable_before} before {version} was released: \
             an alpha never moves it; read the publish job of run {run}"
        )));
    }
    // Published and served: the release's files, its signature and the feed held to
    // what T-862 checked by hand.
    release.verify_published(&version, run)?;
    Ok(format!(
        "released {version} on {}: {} serves it, {stable_feed} is as it was\n",
        short(&commit),
        moved.join(", ")
    ))
}
