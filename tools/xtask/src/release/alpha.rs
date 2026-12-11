//! `release alpha`: the version the sources agree on, `X.Y.Z-alpha.N`, from
//! `main` as upstream has it, on the Alpha channel alone. The steps are the
//! module's above; this is their order.

use cf_publish::version::Channel;
use cf_release::version::source_version;

use super::github::{Left, Watched};
use super::{notes_at, plain_of, refused, short, Error, Options, Release};

pub(super) fn release(release: &mut Release, options: &Options) -> Result<String, Error> {
    let version = source_version(&release.root).map_err(|cause| refused(cause.to_string()))?;
    plain_of(&version)?;
    let (notes, approved) = notes_at(&options.notes)?;
    let commit = release.main_as_upstream_has_it()?;
    let tag = format!("v{version}");
    release.tag_is_new(&tag)?;

    // What the public is served holds before anything is tagged, by the publisher's own prover;
    // then the Alpha feed, read through the API, names a release before this one: the offer
    // moves a feed forward only, and would leave this one unserved.
    release.proved_before(&version)?;
    let named = release.after_its_feed(&version)?;
    let feed = release.feed_name(Channel::Alpha);
    release.say(&format!(
        "{version} on {}: {feed} names {named}",
        short(&commit)
    ));
    release.minimum_fits(&commit, &version)?;

    // CI's green run of main's commit is the gate: the Release run of the tag
    // checks that it passed (its `gate` job), by this same rule, and runs it no
    // more, and its own jobs build, sign and smoke-test the packages before
    // anything publishes. The run that passed it keeps what the commit's own
    // publisher writes for the tag: its versioned release, and no feed.
    let ci = release.ci_passed(&commit, Left::Nothing)?;
    release.plan_holds(&commit, ci, &version, Left::Nothing)?;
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
    release.tag_and_push(&tag, &notes, approved, &commit)?;
    let run = release.watch(&Watched {
        label: "release",
        workflow: "release.yml",
        commit: &commit,
        event: Some("push"),
        before,
        left: Left::Tag(&tag),
        head: None,
    })?;
    // The tag published its release alone; main's publisher offers it.
    let offered = release.offer(&version)?;
    // Published and offered: the release's files and its signatures held to what
    // T-862 checked by hand.
    release.verify_published(&version, run)?;
    let mut done = format!(
        "released {version} on {}: {}\n",
        short(&commit),
        release.offered_words(&version, &offered)?
    );
    if let Some(freeze) = release.freeze_words(&version)? {
        done += &freeze;
    }
    Ok(done)
}
