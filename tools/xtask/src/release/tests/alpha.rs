//! `release alpha`, run on a checkout with real remotes and GitHub as a script.

use super::fake::{git, Fake, World, ALPHA_FEED, STABLE_FEED};
use super::{
    advice, not_on_upstream, offer_line, offer_next, prove_line, red_run, refusal, PROVED,
    TRIAL_NEXT, TRIAL_NEXT_WITHOUT_A_RUN,
};
use crate::release::{alpha, Error, Options};

const ALPHA: &str = "3.0.6-alpha.1";

fn options(world: &World, dry_run: bool) -> Options {
    Options {
        version: None,
        notes: world.notes.clone(),
        dry_run,
    }
}

/// A checkout at the alpha, CI green on its main, and the new feeds at 3.0.5.
fn ready() -> (World, Fake) {
    let world = World::new(ALPHA);
    let fake = Fake::with_ci_on(&world, &world.head(), "3.0.5", "3.0.5");
    (world, fake)
}

fn released(world: &World, fake: &mut Fake, dry_run: bool) -> (Result<String, Error>, String) {
    let options = options(world, dry_run);
    world.run(fake, |release| alpha::release(release, &options))
}

/// What a finished release of `version` on `commit` says, offered by the Feeds run `run`.
fn done(version: &str, commit: &str, run: u64) -> String {
    format!(
        "released {version} on {short}: feeds run {run} offered it from main at {short} on \
         feeds:alpha/latest.json, and the feeds prove\n",
        short = &commit[..8]
    )
}

#[test]
fn an_alpha_is_trialled_by_hand_then_tagged_with_its_notes_watched_and_offered_by_main_on_the_alpha_feed_alone(
) {
    let (world, mut fake) = ready();
    // Runs show a look late and end after two: each is waited for.
    fake.running_for = 2;
    fake.unlisted_for = 1;
    let stable = fake.feeds[STABLE_FEED].clone();
    let head = world.head();
    let (outcome, said) = released(&world, &mut fake, false);
    // CI's run is 1000, the trial 1001, the tag's run 1002 and the Feeds run 1003.
    assert_eq!(outcome.unwrap(), done(ALPHA, &head, 1003));
    let tag = format!("v{ALPHA}");
    for remote in [&world.origin, &world.upstream] {
        assert_eq!(World::tagged(remote, &tag), Some(head.clone()));
    }
    // An annotated tag, whose message is the notes.
    assert_eq!(git(&world.root, &["cat-file", "-t", &tag]), "tag");
    assert_eq!(
        git(&world.root, &["tag", "-l", "--format=%(contents)", &tag]),
        "The title of the release\n\nWhat changed, for the people updating."
    );
    // The Alpha feed names the alpha; the Stable feed is as it was.
    assert_eq!(fake.serves(ALPHA_FEED).as_deref(), Some(ALPHA));
    assert_eq!(fake.feeds[STABLE_FEED], stable);
    // The feeds proved, CI asked as the tag's gate asks it and its plan read, then the hand
    // run of the Release workflow on main (the one branch the `release` environment admits
    // besides tags) watched to its end, then the tag to origin before upstream, then the
    // release.
    let proved = fake.when(&prove_line(None)).unwrap();
    let ci = fake
        .when(&format!(
            "gh api repos/ngvoicu/consensflow/actions/workflows/ci.yml/runs?head_sha={head}&"
        ))
        .unwrap();
    let jobs = fake
        .when("gh api repos/ngvoicu/consensflow/actions/runs/1000/jobs?")
        .unwrap();
    let plan = fake.when("gh run download 1000 ").unwrap();
    let lines = fake.lines();
    let dispatched = lines
        .iter()
        .position(|line| {
            line == &format!(
                "gh workflow run release.yml --repo ngvoicu/consensflow --ref main -F notes=@{}",
                world.notes.display()
            )
        })
        .unwrap();
    let trial_ended = fake.last("gh run view 1001 ").unwrap();
    let origin = fake.when(&format!("git push -q origin {tag}")).unwrap();
    let upstream = fake.when(&format!("git push -q upstream {tag}")).unwrap();
    assert!(
        proved < ci
            && ci < jobs
            && jobs < plan
            && plan < dispatched
            && dispatched < trial_ended
            && trial_ended < origin
            && origin < upstream,
        "{lines:#?}"
    );
    // Then the offer: main recorded, CI green on it, the Feeds run started on main and
    // watched to its end, the prover with the tag, and the release's files.
    let release_ended = fake.last("gh run view 1002 ").unwrap();
    let main = fake.last("git ls-remote upstream refs/heads/main").unwrap();
    let main_ci = fake
        .last(&format!(
            "gh api repos/ngvoicu/consensflow/actions/workflows/ci.yml/runs?head_sha={head}&"
        ))
        .unwrap();
    let offered = fake.when(&offer_line(&tag)).unwrap();
    let feeds_ended = fake.last("gh run view 1003 ").unwrap();
    let proved_tag = fake.when(&prove_line(Some(&tag))).unwrap();
    let downloaded = fake.when(&format!("gh release download {tag} ")).unwrap();
    assert!(
        upstream < release_ended
            && release_ended < main
            && main < main_ci
            && main_ci < offered
            && offered < feeds_ended
            && feeds_ended < proved_tag
            && proved_tag < downloaded,
        "{lines:#?}"
    );
    // One hand run of each workflow, both on this commit, and the tag's run is the one push
    // run of the Release workflow.
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.starts_with("gh workflow run"))
            .count(),
        2
    );
    let trials = fake.runs_of("release.yml", "workflow_dispatch");
    assert_eq!(
        (trials.len(), trials[0].id, &trials[0].commit),
        (1, 1001, &head)
    );
    let offers = fake.runs_of("feeds.yml", "workflow_dispatch");
    assert_eq!(
        (offers.len(), offers[0].id, &offers[0].commit),
        (1, 1003, &head)
    );
    assert_eq!(fake.runs_of("release.yml", "push").len(), 1);
    assert!(fake.pauses > 0);
    for line in [
        &format!("prove: {PROVED}"),
        &format!(
            "ci: waiting until CI's run of {} ends (CI did not pass",
            &head[..8]
        ),
        &format!("ci: run 1000 passed {} on both platforms", &head[..8]),
        &format!(
            "plan: CI's run 1000 of {} keeps publisher-plan.json: its publisher writes v{ALPHA} and no feed",
            &head[..8]
        ),
        "trial: run 1001 of release.yml, until it ends",
        "trial run 1001: success",
        "release run 1002: success",
        &format!("offer: v{ALPHA} from main at {}, as upstream has it", &head[..8]),
        "feeds: run 1003 of feeds.yml, until it ends",
        "feeds run 1003: success",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }
}

#[test]
fn the_trial_is_asked_for_with_the_notes_the_tag_will_carry() {
    // The hand run's `notes` input is the notes file, so the trial reads the same
    // notes the tag will: the run's notes step is given them before the fallback.
    let (world, mut fake) = ready();
    let (outcome, _) = released(&world, &mut fake, false);
    outcome.unwrap();
    let dispatch = format!(
        "gh workflow run release.yml --repo ngvoicu/consensflow --ref main -F notes=@{}",
        world.notes.display()
    );
    let lines = fake.lines();
    assert!(lines.contains(&dispatch), "{lines:#?}");
    assert_eq!(fake.runs_of("release.yml", "workflow_dispatch").len(), 1);
}

#[test]
fn a_published_release_is_checked_once_offered_and_what_held_is_said() {
    let (world, mut fake) = ready();
    let (outcome, said) = released(&world, &mut fake, false);
    outcome.unwrap();
    // After the tag's run, and after the offer was proved: the release's files.
    let tag = format!("v{ALPHA}");
    let tagged = fake.when(&format!("git push -q upstream {tag}")).unwrap();
    let proved = fake.when(&prove_line(Some(&tag))).unwrap();
    let downloaded = fake.when(&format!("gh release download {tag} ")).unwrap();
    assert!(
        tagged < proved && proved < downloaded,
        "{:#?}",
        fake.lines()
    );
    // The feeds are the prover's: the release's check reads none of its own.
    assert_eq!(
        fake.lines()
            .iter()
            .filter(|line| line.contains("feeds prove"))
            .count(),
        2,
        "{:#?}",
        fake.lines()
    );
    for line in [
        "verify: SHA256SUMS lists 5 files, each in the release and hashing as listed".to_owned(),
        format!("verify: ConsensFlow_{ALPHA}_aarch64.app.tar.gz is signed by the key v{ALPHA}'s tauri.conf.json pins"),
        format!("verify: a copy of ConsensFlow_{ALPHA}_aarch64.app.tar.gz with one byte changed is refused"),
    ] {
        assert!(said.contains(&line), "{line}: {said}");
    }
}

#[test]
fn a_release_that_does_not_verify_once_published_says_it_is_published_and_never_to_run_again() {
    let (world, mut fake) = ready();
    // The installer is changed after SHA256SUMS was written.
    fake.published_with = Some(|version, files| {
        files
            .get_mut(&format!("ConsensFlow_{version}_aarch64.dmg"))
            .unwrap()[0] ^= 1;
    });
    let said = refusal(released(&world, &mut fake, false).0);
    assert!(
        said.starts_with(&format!(
            "release run 1002 ended green and {ALPHA} is offered, so the release is published, \
             yet checking it found v{ALPHA} does not verify, 1 problem:\n- ConsensFlow_{ALPHA}_aarch64.dmg hashes to "
        )),
        "{said}"
    );
    assert!(
        said.ends_with(&format!(
            "; run nothing again: `cargo xtask release verify {ALPHA}` checks it again"
        )),
        "{said}"
    );
    // The tag stays, and so does the release and its offer: nothing was undone.
    assert!(World::tagged(&world.upstream, &format!("v{ALPHA}")).is_some());
    assert_eq!(fake.serves(ALPHA_FEED).as_deref(), Some(ALPHA));
}

#[test]
fn a_release_that_cannot_be_read_once_published_is_told_as_published_too() {
    let (world, mut fake) = ready();
    fake.publishes_files = false;
    let said = refusal(released(&world, &mut fake, false).0);
    assert!(
        said.starts_with(&format!(
            "release run 1002 ended green and {ALPHA} is offered, so the release is published, \
             yet it could not be checked (v{ALPHA} has no release to download: "
        )),
        "{said}"
    );
    assert!(
        said.ends_with(&format!(
            "; run nothing again: `cargo xtask release verify {ALPHA}` checks it again"
        )),
        "{said}"
    );
}

#[test]
fn a_dry_run_watches_ci_says_it_would_trial_and_tag_and_starts_and_tags_nothing() {
    let (world, mut fake) = ready();
    let head = world.head();
    let (outcome, _) = released(&world, &mut fake, true);
    let done = outcome.unwrap();
    assert_eq!(
        done,
        format!(
            "dry run: every check passed; a hand run of release.yml would be started on {short} \
             with {notes} as the notes it reads, and once it ended green v{ALPHA} would be tagged \
             on it with them and pushed to origin and upstream\n",
            notes = world.notes.display(),
            short = &head[..8]
        )
    );
    // Every check is made in the dry run: the proof, CI, and the plan CI kept.
    for asked in [
        prove_line(None).as_str(),
        "gh api repos/ngvoicu/consensflow/actions/runs/1000/jobs?",
        "gh api repos/ngvoicu/consensflow/actions/runs/1000/artifacts?",
        "gh run download 1000 ",
    ] {
        assert!(fake.when(asked).is_some(), "{asked}: {:#?}", fake.lines());
    }
    assert!(fake.runs_of("release.yml", "workflow_dispatch").is_empty());
    assert!(fake.runs_of("feeds.yml", "workflow_dispatch").is_empty());
    assert!(
        fake.lines().iter().all(|line| !line.starts_with("git push")
            && !line.starts_with("git tag")
            && !line.starts_with("gh workflow run")),
        "{:#?}",
        fake.lines()
    );
    for remote in [&world.root, &world.origin, &world.upstream] {
        assert_eq!(World::tagged(remote, &format!("v{ALPHA}")), None);
    }
    assert_eq!(fake.serves(ALPHA_FEED).as_deref(), Some("3.0.5"));
    // The plan's folder is gone with the run.
    assert!(!world.root.join("app/src-tauri/target/plan").exists());
}

#[test]
fn sources_whose_version_is_not_an_alpha_are_refused_before_anything_runs() {
    for version in ["3.0.6", "3.0.6-rc.1", "3.0.6-alpha"] {
        let world = World::new(version);
        let mut fake = Fake::with_ci_on(&world, &world.head(), "3.0.5", "3.0.5");
        let said = refusal(released(&world, &mut fake, false).0);
        assert_eq!(
            said,
            format!("{version} is not an alpha: an alpha is X.Y.Z-alpha.N")
        );
        assert!(fake.ran.is_empty(), "{:#?}", fake.lines());
    }
}

#[test]
fn a_checkout_with_changes_is_refused() {
    let (world, mut fake) = ready();
    super::fake::write(&world.root.join("README.md"), "an edit not committed\n");
    let said = refusal(released(&world, &mut fake, true).0);
    assert_eq!(
        said,
        "the checkout has changes: a release is made from main as it was committed"
    );
}

#[test]
fn a_checkout_on_another_branch_is_refused() {
    let (world, mut fake) = ready();
    git(&world.root, &["checkout", "-q", "-b", "wt/elsewhere"]);
    let said = refusal(released(&world, &mut fake, true).0);
    assert_eq!(
        said,
        "the checkout is on wt/elsewhere, not main: a release is made from main"
    );
}

#[test]
fn main_that_is_not_upstreams_is_refused() {
    let (world, mut fake) = ready();
    super::fake::write(&world.root.join("README.md"), "a commit not pushed\n");
    world.commit("not pushed");
    let said = refusal(released(&world, &mut fake, true).0);
    assert!(said.contains("push or pull until they are one"), "{said}");
}

#[test]
fn a_tag_in_the_checkout_or_on_origin_alone_is_refused_with_how_to_push_or_delete_it() {
    let tag = format!("v{ALPHA}");
    for (places, place, undo) in [
        (
            &["checkout"][..],
            "in the checkout",
            format!("git tag -d {tag}"),
        ),
        (
            &["origin"][..],
            "on origin",
            format!("git push origin --delete {tag}"),
        ),
        (
            &["checkout", "origin"][..],
            "in the checkout and on origin",
            format!("git tag -d {tag} && git push origin --delete {tag}"),
        ),
    ] {
        let (world, mut fake) = ready();
        git(&world.root, &["tag", &tag]);
        if places.contains(&"origin") {
            git(&world.root, &["push", "-q", "origin", &tag]);
        }
        if !places.contains(&"checkout") {
            git(&world.root, &["tag", "-d", &tag]);
        }
        assert_eq!(
            refusal(released(&world, &mut fake, true).0),
            not_on_upstream(&tag, place, &undo),
            "{place}"
        );
    }
}

#[test]
fn a_tag_on_upstream_is_refused_with_its_release_run_to_rerun() {
    let tag = format!("v{ALPHA}");
    // A light tag, and no run of it that GitHub lists.
    let (world, mut fake) = ready();
    git(&world.root, &["tag", &tag]);
    git(&world.root, &["push", "-q", "origin", &tag]);
    git(&world.root, &["push", "-q", "upstream", &tag]);
    let head = world.head();
    assert_eq!(
        refusal(released(&world, &mut fake, true).0),
        format!(
            "{tag} is already on upstream, on {}, so its Release run started; {}",
            &head[..8],
            advice(&tag, None)
        )
    );
    // An annotated tag, found by the commit it names, and its run.
    let (world, mut fake) = ready();
    world.released(ALPHA);
    let run = fake.start("release.yml", &world.head(), "push");
    assert_eq!(
        refusal(released(&world, &mut fake, true).0),
        format!(
            "{tag} is already on upstream, on {}, so its Release run started; {}",
            &world.head()[..8],
            advice(&tag, Some(run))
        )
    );
}

/// Whether CI was not asked about, nor anything started.
fn ci_not_asked(fake: &Fake) {
    assert!(
        fake.when("gh api repos/ngvoicu/consensflow/actions")
            .is_none()
            && fake.when("gh workflow run").is_none(),
        "{:#?}",
        fake.lines()
    );
}

#[test]
fn a_version_the_alpha_feed_does_not_come_before_is_refused_before_ci_is_asked() {
    for serves in [ALPHA, "3.0.6", "3.0.6-alpha.2"] {
        let (world, mut fake) = ready();
        fake.feeds
            .insert(ALPHA_FEED.into(), super::fake::latest(serves));
        assert_eq!(
            refusal(released(&world, &mut fake, true).0),
            format!(
                "feeds:alpha/latest.json names {serves}, which {ALPHA} does not come after: set a later version"
            )
        );
        // Read through the API, after the proof, and never at a public address.
        let proved = fake.when(&prove_line(None)).unwrap();
        let read = fake
            .when("gh api repos/ngvoicu/consensflow/contents/alpha/latest.json?ref=feeds")
            .unwrap();
        assert!(proved < read, "{:#?}", fake.lines());
        ci_not_asked(&fake);
    }
}

#[test]
fn feeds_that_do_not_prove_stop_the_release_before_ci_is_asked_and_nothing_is_tagged() {
    let tag = format!("v{ALPHA}");
    let served = "https://raw.githubusercontent.com/ngvoicu/consensflow/refs/heads/feeds/alpha/latest.json \
                  (identity) serves a document naming 3.0.4, and the API holds a document naming 3.0.5";
    for (prove_fails, removed, why) in [
        (Some(served), None, served.to_owned()),
        (
            None,
            Some(STABLE_FEED),
            "the branch feeds holds no stable/latest.json".to_owned(),
        ),
    ] {
        let (world, mut fake) = ready();
        fake.prove_fails = prove_fails;
        if let Some(path) = removed {
            fake.feeds.remove(path);
        }
        assert_eq!(
            refusal(released(&world, &mut fake, false).0),
            format!(
                "`cf-publish feeds prove` does not hold, and nothing of {ALPHA} was tagged or pushed: \
                 the feeds do not hold:\n- {why}"
            )
        );
        // Nothing else is asked once the proof fails: no feed read, no CI.
        assert!(fake.when("gh").is_none(), "{:#?}", fake.lines());
        nothing_tagged(&world, &fake);
        assert_eq!(World::tagged(&world.upstream, &tag), None);
    }
}

#[test]
fn notes_without_a_title_are_refused_before_the_checkout_is_asked() {
    let (world, mut fake) = ready();
    super::fake::write(&world.notes, "\nno title\n");
    let said = refusal(released(&world, &mut fake, true).0);
    assert!(said.contains("have no title"), "{said}");
    assert!(fake.ran.is_empty());
}

/// Whether nothing was tagged or pushed, in the checkout or on a remote.
fn nothing_tagged(world: &World, fake: &Fake) {
    assert!(
        fake.when("git tag").is_none() && fake.when("git push").is_none(),
        "{:#?}",
        fake.lines()
    );
    for remote in [&world.root, &world.origin, &world.upstream] {
        assert_eq!(World::tagged(remote, &format!("v{ALPHA}")), None);
    }
    assert!(fake.runs_of("release.yml", "push").is_empty());
}

#[test]
fn ci_that_ended_red_is_refused_and_nothing_is_tagged() {
    for ended in ["failure", "cancelled"] {
        let world = World::new(ALPHA);
        let mut fake = Fake::new(&world, "3.0.5", "3.0.5");
        fake.conclusions.insert(("ci.yml", "push"), ended);
        fake.start("ci.yml", &world.head(), "push");
        let said = refusal(released(&world, &mut fake, false).0);
        assert_eq!(
            said,
            format!(
                "CI did not pass {} on both platforms: run 1000 ended {ended}; nothing after it was done",
                &world.head()[..8]
            )
        );
        nothing_tagged(&world, &fake);
    }
}

#[test]
fn ci_preflight_retries_a_transient_jobs_error_and_then_checks_both_platforms() {
    let (world, mut fake) = ready();
    fake.runs[0].running_for = 0;
    fake.ci_jobs_failures = 2;
    let (outcome, said) = released(&world, &mut fake, true);
    outcome.unwrap();
    assert!(said.contains("ci: run 1000 passed"), "{said}");
    assert_eq!(fake.pauses, 2);
    assert_eq!(
        fake.lines()
            .iter()
            .filter(
                |line| line.starts_with("gh api repos/ngvoicu/consensflow/actions/runs/1000/jobs?")
            )
            .count(),
        3
    );
    nothing_tagged(&world, &fake);
}

#[test]
fn ci_without_both_platforms_summaries_green_is_refused_and_nothing_is_tagged() {
    for (jobs, unmet) in [
        // A summary that did not pass, though the run says success.
        (
            vec![
                ("gate (macos-latest)", "success"),
                ("gate (windows-latest)", "skipped"),
            ],
            "gate (windows-latest) ended skipped",
        ),
        // A platform's jobs green but no summary: a job that holds its name is not it.
        (
            vec![
                ("gate (macos-latest)", "success"),
                ("test (windows-latest, rig)", "success"),
            ],
            "it has no job gate (windows-latest)",
        ),
        (
            vec![("gate (windows-latest)", "success")],
            "it has no job gate (macos-latest)",
        ),
    ] {
        let world = World::new(ALPHA);
        let mut fake = Fake::new(&world, "3.0.5", "3.0.5");
        fake.ci_jobs = jobs;
        fake.start("ci.yml", &world.head(), "push");
        let said = refusal(released(&world, &mut fake, false).0);
        assert_eq!(
            said,
            format!(
                "CI did not pass {} on both platforms: run 1000 ended success, but {unmet}; \
                 nothing after it was done",
                &world.head()[..8]
            )
        );
        nothing_tagged(&world, &fake);
    }
}

#[test]
fn a_commit_ci_never_ran_on_is_refused_and_nothing_is_tagged() {
    let (world, _) = ready();
    let mut fake = Fake::new(&world, "3.0.5", "3.0.5");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "CI (ci.yml) never ran on {}; nothing after it was done",
            &world.head()[..8]
        )
    );
    assert_eq!(fake.pauses, 5);
    nothing_tagged(&world, &fake);
}

#[test]
fn ci_green_on_another_commit_is_not_main_s_and_nothing_is_tagged() {
    // CI passed main's commit before the last; main's own has none.
    let world = World::new(ALPHA);
    let earlier = world.head();
    super::fake::write(
        &world.root.join("README.md"),
        "a landing CI has not run on\n",
    );
    world.commit("a landing");
    for remote in ["origin", "upstream"] {
        git(&world.root, &["push", "-q", remote, "main"]);
    }
    let mut fake = Fake::with_ci_on(&world, &earlier, "3.0.5", "3.0.5");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "CI (ci.yml) never ran on {}; nothing after it was done",
            &world.head()[..8]
        )
    );
    nothing_tagged(&world, &fake);
}

#[test]
fn ci_of_a_pull_request_on_main_s_commit_is_not_its_gate() {
    // A pull request's run tests a merge of the commit, not it: a push's or a hand run's counts.
    let (world, _) = ready();
    let mut fake = Fake::new(&world, "3.0.5", "3.0.5");
    fake.start("ci.yml", &world.head(), "pull_request");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "CI (ci.yml) never ran on {} (1 run of a pull request tested a merge of it, which is not it); \
             nothing after it was done",
            &world.head()[..8]
        )
    );
    nothing_tagged(&world, &fake);
}

#[test]
fn a_green_run_by_hand_passes_main_s_commit_beside_a_red_push_run_as_the_tags_gate_would() {
    // The push's run of main failed on a flake, and CI was run again by hand,
    // as the gate's refusal advises: the tag's gate takes the hand run, and so
    // does the command.
    let (world, _) = ready();
    let mut fake = Fake::new(&world, "3.0.5", "3.0.5");
    fake.conclusions.insert(("ci.yml", "push"), "failure");
    fake.start("ci.yml", &world.head(), "push");
    let by_hand = fake.start("ci.yml", &world.head(), "workflow_dispatch");
    let (outcome, said) = released(&world, &mut fake, false);
    outcome.unwrap();
    assert!(
        said.contains(&format!(
            "ci: run {by_hand} passed {} on both platforms",
            &world.head()[..8]
        )),
        "{said}"
    );
    assert!(
        said.contains("ci: run 1000 ended failure, beside it"),
        "{said}"
    );
    assert!(World::tagged(&world.upstream, &format!("v{ALPHA}")).is_some());
}

#[test]
fn a_ci_run_github_does_not_list_yet_is_waited_for() {
    // CI's run of main's commit shows in GitHub's list two looks late.
    let (world, _) = ready();
    let mut fake = Fake::new(&world, "3.0.5", "3.0.5");
    fake.unlisted_for = 2;
    fake.start("ci.yml", &world.head(), "push");
    fake.unlisted_for = 0;
    let (outcome, said) = released(&world, &mut fake, false);
    outcome.unwrap();
    assert!(said.contains("ci: run 1000 passed"), "{said}");
}

#[test]
fn a_ci_run_still_going_is_waited_for_beside_a_red_one() {
    // The push's run failed and a hand run goes on: no refusal until it ends.
    let (world, _) = ready();
    let mut fake = Fake::new(&world, "3.0.5", "3.0.5");
    fake.conclusions.insert(("ci.yml", "push"), "failure");
    fake.start("ci.yml", &world.head(), "push");
    fake.running_for = 4;
    fake.start("ci.yml", &world.head(), "workflow_dispatch");
    fake.running_for = 1;
    let (outcome, said) = released(&world, &mut fake, false);
    outcome.unwrap();
    assert!(said.contains("passed"), "{said}");
}

#[test]
fn a_github_that_cannot_be_asked_of_ci_stops_it_with_what_gh_said() {
    let (world, mut fake) = ready();
    fake.api_fails_for = Some("/actions/");
    match released(&world, &mut fake, false).0 {
        Err(Error::Answer { what, said }) => {
            assert_eq!(what, format!("whether CI passed {}", &world.head()[..8]));
            assert!(said.contains("gh auth login"), "{said}");
        }
        other => panic!("not GitHub's answer: {other:?}"),
    }
    nothing_tagged(&world, &fake);
}

#[test]
fn a_github_that_cannot_be_asked_at_all_stops_it_at_the_feed_s_read_with_what_gh_said() {
    let (world, mut fake) = ready();
    fake.gh_fails = true;
    match released(&world, &mut fake, false).0 {
        Err(Error::Program {
            command,
            code,
            said,
        }) => {
            assert_eq!(
                command,
                "gh api repos/ngvoicu/consensflow/contents/alpha/latest.json?ref=feeds"
            );
            assert_eq!(code, 4);
            assert!(said.contains("gh auth login"), "{said}");
        }
        other => panic!("not gh's error: {other:?}"),
    }
    nothing_tagged(&world, &fake);
}

#[test]
fn a_commit_whose_ci_keeps_no_publisher_plan_carries_a_publisher_from_before_and_is_refused() {
    let (world, mut fake) = ready();
    fake.keeps_plans = false;
    let head = world.head();
    assert_eq!(
        refusal(released(&world, &mut fake, true).0),
        format!(
            "{} carries a publisher from before the update feeds' publication: CI's run 1000 of it keeps \
             no publisher-plan.json, what its own publisher says its tag writes (`cf-publish release \
             describe`), so its tag could write feeds; a release is made from a commit whose publisher \
             writes its versioned release alone; nothing after it was done",
            &head[..8]
        )
    );
    // Before the trial, in the dry run too: nothing was started, downloaded or tagged.
    assert!(
        fake.when("gh run download").is_none(),
        "{:#?}",
        fake.lines()
    );
    assert!(fake.runs_of("release.yml", "workflow_dispatch").is_empty());
    nothing_tagged(&world, &fake);
}

#[test]
fn a_commit_whose_publisher_plan_names_a_feed_or_another_release_is_refused_before_the_trial() {
    let feed: fn(&mut serde_json::Value) = |plan| {
        plan["feeds"] = serde_json::json!(["alpha/latest.json"]);
    };
    let other: fn(&mut serde_json::Value) = |plan| {
        plan["releases"] = serde_json::json!(["v3.0.6-alpha.1", "feed-alpha"]);
    };
    let branch: fn(&mut serde_json::Value) = |plan| {
        plan["branches"] = serde_json::json!(["feeds"]);
    };
    for (with, problem) in [
        (
            feed,
            "it writes the feeds [\"alpha/latest.json\"], and a tag's publisher writes none",
        ),
        (
            other,
            "it writes the releases [\"v3.0.6-alpha.1\",\"feed-alpha\"], not [\"v3.0.6-alpha.1\"]",
        ),
        (
            branch,
            "it writes the branches [\"feeds\"], and a tag's publisher writes none",
        ),
    ] {
        let (world, mut fake) = ready();
        fake.plan_with = Some(with);
        let head = world.head();
        assert_eq!(
            refusal(released(&world, &mut fake, false).0),
            format!(
                "{} carries a publisher from before the update feeds' publication: the publisher-plan.json \
                 CI's run 1000 kept of it does not list v{ALPHA} alone and no feed and no branch:\n- {problem}\n\
                 a release is made from a commit whose publisher writes its versioned release alone; \
                 nothing after it was done",
                &head[..8]
            )
        );
        assert!(fake.runs_of("release.yml", "workflow_dispatch").is_empty());
        nothing_tagged(&world, &fake);
        assert!(!world.root.join("app/src-tauri/target/plan").exists());
    }
}

#[test]
fn a_release_run_that_fails_says_to_rerun_it_and_a_run_again_says_the_same() {
    let (world, mut fake) = ready();
    fake.conclusions.insert(("release.yml", "push"), "failure");
    let tag = format!("v{ALPHA}");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        red_run(
            "release",
            1002,
            "failure",
            "job mac ended failure, job windows / build ended failure",
            &format!("{tag} stays on upstream; {}", advice(&tag, Some(1002)))
        )
    );
    assert_eq!(fake.serves(ALPHA_FEED).as_deref(), Some("3.0.5"));
    // Run again, it refuses the tag, and names the same run.
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "{tag} is already on upstream, on {}, so its Release run started; {}",
            &world.head()[..8],
            advice(&tag, Some(1002))
        )
    );
}

#[test]
fn an_older_release_run_of_the_same_commit_is_not_taken_for_the_new_one() {
    let (world, mut fake) = ready();
    // A green release run of this commit from before (another tag on it); the new one fails.
    fake.start("release.yml", &world.head(), "push");
    fake.conclusions.insert(("release.yml", "push"), "failure");
    fake.unlisted_for = 1;
    let said = refusal(released(&world, &mut fake, false).0);
    // 1001 is the older run, 1002 the trial, 1003 the tag's.
    assert!(said.starts_with("release run 1003 ended failure"), "{said}");
}

/// The hand run that fails at `step` of `job`, as the Release workflow's would.
fn trial_fails_at(fake: &mut Fake, ended: &'static str, job: &'static str, step: &'static str) {
    fake.conclusions
        .insert(("release.yml", "workflow_dispatch"), ended);
    fake.failed_steps
        .insert(("release.yml", "workflow_dispatch"), (job, step));
}

#[test]
fn a_trial_that_ends_red_names_its_job_its_step_and_its_run_and_nothing_is_tagged() {
    for (job, step, ended) in [
        ("mac", "The signed app passes the packaged smoke", "failure"),
        ("mac", "Sign and notarize the app and its DMG", "failure"),
        ("windows / build", "Build the app", "timed_out"),
    ] {
        let (world, mut fake) = ready();
        trial_fails_at(&mut fake, ended, job, step);
        let said = refusal(released(&world, &mut fake, false).0);
        assert_eq!(
            said,
            red_run(
                "trial",
                1001,
                ended,
                &format!("job {job}, step \"{step}\" ended {ended}"),
                TRIAL_NEXT
            )
        );
        // The run's address is the one to read it at, and the tag's run never started.
        assert!(said.contains("https://github.com/ngvoicu/consensflow/actions/runs/1001"));
        assert_eq!(
            fake.runs.len(),
            2,
            "CI's run and the trial: {:#?}",
            fake.runs
        );
        nothing_tagged(&world, &fake);
        assert_eq!(fake.serves(ALPHA_FEED).as_deref(), Some("3.0.5"));
    }
}

#[test]
fn a_trial_cancelled_with_no_step_to_name_is_refused_with_its_jobs() {
    let (world, mut fake) = ready();
    fake.conclusions
        .insert(("release.yml", "workflow_dispatch"), "cancelled");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        red_run(
            "trial",
            1001,
            "cancelled",
            "job mac ended cancelled, job windows / build ended cancelled",
            TRIAL_NEXT
        )
    );
    nothing_tagged(&world, &fake);
}

#[test]
fn an_older_hand_run_of_the_same_commit_is_not_taken_for_the_trial() {
    let (world, mut fake) = ready();
    // A green hand run of this commit from before; the trial fails, and shows a look late.
    fake.start("release.yml", &world.head(), "workflow_dispatch");
    trial_fails_at(
        &mut fake,
        "failure",
        "mac",
        "The signed app passes the packaged smoke",
    );
    fake.unlisted_for = 1;
    let said = refusal(released(&world, &mut fake, false).0);
    assert!(said.starts_with("trial run 1002 ended failure"), "{said}");
    nothing_tagged(&world, &fake);
}

#[test]
fn a_hand_run_that_gh_cannot_start_stops_it_with_what_gh_said_and_nothing_is_tagged() {
    let (world, mut fake) = ready();
    fake.dispatch_fails = true;
    match released(&world, &mut fake, false).0 {
        Err(Error::Program {
            command,
            code,
            said,
        }) => {
            assert_eq!(
                command,
                format!(
                    "gh workflow run release.yml --repo ngvoicu/consensflow --ref main -F notes=@{}",
                    world.notes.display()
                )
            );
            assert_eq!(code, 1);
            assert!(said.contains("HTTP 403"), "{said}");
        }
        other => panic!("not gh's refusal: {other:?}"),
    }
    assert!(fake.runs_of("release.yml", "workflow_dispatch").is_empty());
    nothing_tagged(&world, &fake);
}

#[test]
fn a_trial_github_never_lists_is_refused_and_nothing_is_tagged() {
    let (world, mut fake) = ready();
    fake.hand_runs_start = false;
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "trial: no new run of release.yml appeared on {}: {TRIAL_NEXT_WITHOUT_A_RUN}",
            &world.head()[..8]
        )
    );
    nothing_tagged(&world, &fake);
}

/// The arguments that make `git commit` the commit of someone else, signed by no one.
const ANOTHER_AUTHOR: [&str; 6] = [
    "-c",
    "user.name=Other",
    "-c",
    "user.email=o@example.com",
    "-c",
    "commit.gpgsign=false",
];

/// Someone else lands a commit on upstream's main, from a clone of their own.
fn lands_on_upstream(upstream: &std::path::Path) {
    let other = tempfile::tempdir().unwrap();
    let clone = other.path().join("clone");
    git(
        other.path(),
        &["clone", "-q", &upstream.to_string_lossy(), "clone"],
    );
    let landing = [
        &ANOTHER_AUTHOR[..],
        &["commit", "-q", "--allow-empty", "-m", "a landing"],
    ]
    .concat();
    git(&clone, &landing);
    git(&clone, &["push", "-q", "origin", "main"]);
}

#[test]
fn main_that_moved_while_ci_was_watched_is_not_trialled_for_a_hand_run_is_of_main_s_head() {
    // Upstream's main moves on alone, or the checkout's with both remotes' ones.
    for together in [false, true] {
        let (world, mut fake) = ready();
        let (root, upstream) = (world.root.clone(), world.upstream.clone());
        fake.after_ci = Some(Box::new(move || {
            if together {
                let landing = [
                    &ANOTHER_AUTHOR[..],
                    &["commit", "-q", "--allow-empty", "-m", "a landing"],
                ]
                .concat();
                git(&root, &landing);
                for remote in ["origin", "upstream"] {
                    git(&root, &["push", "-q", remote, "main"]);
                }
            } else {
                lands_on_upstream(&upstream);
            }
        }));
        let said = refusal(released(&world, &mut fake, false).0);
        if together {
            assert!(
                said.starts_with(&format!(
                    "main moved on from {} to ",
                    &world.commit_of("HEAD~1")[..8]
                )),
                "{said}"
            );
        } else {
            assert!(said.contains("push or pull until they are one"), "{said}");
        }
        // No hand run was asked for, since it would be of the new head, and nothing was tagged.
        assert!(
            fake.when("gh workflow run").is_none(),
            "{:#?}",
            fake.lines()
        );
        nothing_tagged(&world, &fake);
    }
}

#[test]
fn a_hand_run_of_another_commit_is_not_taken_for_the_trial() {
    let (world, mut fake) = ready();
    trial_fails_at(
        &mut fake,
        "failure",
        "mac",
        "The signed app passes the packaged smoke",
    );
    // Ours shows a look late. Someone else's hand run, of another commit, newer than
    // ours and green, is there first: tagging on it would tag what was not tried.
    fake.unlisted_for = 1;
    fake.after_dispatch = Some(Box::new(|fake| {
        let key = ("release.yml", "workflow_dispatch");
        let red = fake.conclusions.remove(&key);
        fake.unlisted_for = 0;
        fake.start("release.yml", &"f".repeat(40), "workflow_dispatch");
        fake.conclusions.extend(red.map(|ended| (key, ended)));
    }));
    let said = refusal(released(&world, &mut fake, false).0);
    // The run watched is ours, 1001, not the other's, 1002.
    assert_eq!(
        said,
        red_run(
            "trial",
            1001,
            "failure",
            "job mac, step \"The signed app passes the packaged smoke\" ended failure",
            TRIAL_NEXT
        )
    );
    nothing_tagged(&world, &fake);
}

#[test]
fn a_run_of_another_commit_that_gh_lists_anyway_is_refused_for_what_it_says_of_itself() {
    let (world, mut fake) = ready();
    // GitHub's filter by commit does not hold, our own hand run never starts, and
    // another commit's is the newest there is.
    fake.ignores_commit_filter = true;
    fake.hand_runs_start = false;
    fake.after_dispatch = Some(Box::new(|fake| {
        fake.start("release.yml", &"f".repeat(40), "workflow_dispatch");
    }));
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "trial run 1001 (https://github.com/ngvoicu/consensflow/actions/runs/1001) is of ffffffff, not {}: {TRIAL_NEXT}",
            &world.head()[..8]
        )
    );
    nothing_tagged(&world, &fake);
}

#[test]
fn main_that_moved_between_the_check_and_the_dispatch_is_refused_at_once_with_the_run_of_the_new_head(
) {
    let (world, mut fake) = ready();
    let upstream = world.upstream.clone();
    // After the command asked main once more, and before GitHub took main's head for the run.
    fake.before_dispatch = Some(Box::new(move || lands_on_upstream(&upstream)));
    let ours = world.head();
    let said = refusal(released(&world, &mut fake, false).0);
    let new_head = git(&world.upstream, &["rev-parse", "main"]);
    assert_ne!(new_head, ours);
    assert_eq!(
        said,
        format!(
            "main moved on to {new}: run 1001 is of {new}, not {old}; nothing was tagged. Run the command \
             again, once that run (https://github.com/ngvoicu/consensflow/actions/runs/1001) has ended",
            new = &new_head[..8],
            old = &ours[..8]
        )
    );
    // At once: the one wait was CI's run, going on for a look. Not twenty minutes of
    // looks for a run of ours that GitHub will never list.
    assert_eq!(fake.pauses, 1);
    nothing_tagged(&world, &fake);
}

#[test]
fn a_main_that_moved_after_the_dispatch_does_not_stop_the_trial_of_the_commit_it_ran_on() {
    // An older hand run, of another commit, is the newest there is when ours is asked
    // for; then main moves on, and ours shows a look late, or two.
    for unlisted in [1, 2] {
        let (world, mut fake) = ready();
        fake.start("release.yml", &"e".repeat(40), "workflow_dispatch");
        fake.unlisted_for = unlisted;
        let upstream = world.upstream.clone();
        // The landing's CI runs green, as main's push starts it.
        fake.after_dispatch = Some(Box::new(move |fake| {
            lands_on_upstream(&upstream);
            let landed = git(&upstream, &["rev-parse", "main"]);
            fake.start("ci.yml", &landed, "push");
        }));
        let head = world.head();
        // The trial is 1002, of the commit asked for: green, and the tag follows on it.
        released(&world, &mut fake, false).0.unwrap();
        let trials = fake.runs_of("release.yml", "workflow_dispatch");
        assert_eq!(
            trials.last().map(|run| (run.id, &run.commit)),
            Some((1002, &head))
        );
        for remote in [&world.origin, &world.upstream] {
            assert_eq!(
                World::tagged(remote, &format!("v{ALPHA}")),
                Some(head.clone())
            );
        }
        // The offer is main's as it is then: the landing's commit, which CI passed.
        let landed = git(&world.upstream, &["rev-parse", "main"]);
        let offers = fake.runs_of("feeds.yml", "workflow_dispatch");
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].commit, landed);
        assert_eq!(fake.serves(ALPHA_FEED).as_deref(), Some(ALPHA));
    }
}

#[test]
fn a_gh_that_fails_while_the_trial_is_watched_is_a_refusal_naming_the_run_and_that_nothing_was_tagged(
) {
    // While the run is looked at.
    let (world, mut fake) = ready();
    fake.view_fails = vec![1001];
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "trial run 1001 (https://github.com/ngvoicu/consensflow/actions/runs/1001): gh could not say how \
             it went (`gh run view 1001 --repo ngvoicu/consensflow --json status,conclusion,headSha,jobs` ended \
             with status 1: HTTP 502: Bad Gateway); {TRIAL_NEXT}"
        )
    );
    nothing_tagged(&world, &fake);
    // While the run is looked for, after it was asked for.
    let (world, mut fake) = ready();
    fake.after_dispatch = Some(Box::new(|fake| fake.gh_fails = true));
    let head = world.head();
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "trial: the run of release.yml on {} could not be looked for (`gh run list --repo ngvoicu/consensflow \
             --workflow release.yml --commit {head} --event workflow_dispatch --limit 1 --json databaseId,headSha` \
             ended with status 4: To get started with GitHub CLI, please run:  gh auth login); \
             {TRIAL_NEXT_WITHOUT_A_RUN}",
            &head[..8]
        )
    );
    nothing_tagged(&world, &fake);
}

#[test]
fn a_gh_that_fails_while_the_tags_run_is_watched_says_the_tag_stays_and_names_the_run() {
    let (world, mut fake) = ready();
    // The trial is 1001 and the tag's run 1002.
    fake.view_fails = vec![1002];
    let tag = format!("v{ALPHA}");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "release run 1002 (https://github.com/ngvoicu/consensflow/actions/runs/1002): gh could not say how \
             it went (`gh run view 1002 --repo ngvoicu/consensflow --json status,conclusion,headSha,jobs` ended \
             with status 1: HTTP 502: Bad Gateway); {tag} stays on upstream; {}",
            advice(&tag, Some(1002))
        )
    );
    for remote in [&world.origin, &world.upstream] {
        assert!(World::tagged(remote, &tag).is_some());
    }
}

#[test]
fn an_offer_that_does_not_prove_after_green_runs_says_the_release_is_published_and_to_offer_it() {
    let (world, mut fake) = ready();
    // The Feeds run ends green and moves nothing: the prover, with the tag, finds it out.
    fake.offers = false;
    let tag = format!("v{ALPHA}");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "feeds run 1003 ended green, yet `cf-publish feeds prove --tag {tag}` does not hold: the feeds \
             do not hold:\n- alpha/latest.json names 3.0.5, which is earlier than {ALPHA}: it is not offered \
             yet\n{}",
            offer_next(ALPHA, Some(1003))
        )
    );
    // The tag and the release stay, and nothing after the proof was done.
    assert!(World::tagged(&world.upstream, &tag).is_some());
    assert!(fake.releases.contains_key(&tag));
    assert!(
        fake.when("gh release download").is_none(),
        "{:#?}",
        fake.lines()
    );
}

#[test]
fn a_feeds_run_that_ends_red_says_the_release_is_published_and_how_to_offer_it() {
    let (world, mut fake) = ready();
    fake.conclusions
        .insert(("feeds.yml", "workflow_dispatch"), "failure");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        red_run(
            "feeds",
            1003,
            "failure",
            "job gate ended failure, job publisher ended failure, job run ended failure",
            &offer_next(ALPHA, Some(1003))
        )
    );
    assert_eq!(fake.serves(ALPHA_FEED).as_deref(), Some("3.0.5"));
    // No proof with the tag, no check of the files: the release is not offered.
    assert!(
        fake.when(&prove_line(Some(&format!("v{ALPHA}")))).is_none(),
        "{:#?}",
        fake.lines()
    );
}

#[test]
fn an_offer_is_of_main_as_upstream_has_it_once_the_tag_s_run_ended_and_waits_for_its_ci() {
    // Main moves on once the trial is asked for, and CI never runs on the landing: the offer
    // is not asked of a main CI did not pass.
    let (world, mut fake) = ready();
    let upstream = world.upstream.clone();
    fake.after_dispatch = Some(Box::new(move |_| lands_on_upstream(&upstream)));
    let said = refusal(released(&world, &mut fake, false).0);
    let landed = git(&world.upstream, &["rev-parse", "main"]);
    assert_eq!(
        said,
        format!(
            "CI (ci.yml) never ran on {}; {}",
            &landed[..8],
            offer_next(ALPHA, None)
        )
    );
    assert!(World::tagged(&world.upstream, &format!("v{ALPHA}")).is_some());
    assert!(fake.runs_of("feeds.yml", "workflow_dispatch").is_empty());
    assert!(fake.when(&offer_line(&format!("v{ALPHA}"))).is_none());
}

#[test]
fn a_feeds_run_on_a_main_that_moved_before_github_took_it_is_named_and_the_release_offered_by_hand()
{
    // Main moves on between the offer's dispatch and GitHub taking main's head: the run is of
    // the new head, which may offer the release; the command says so and stops.
    let (world, mut fake) = ready();
    let upstream = world.upstream.clone();
    // The trial is the first dispatch, and is let by; the offer's is the second.
    fake.after_dispatch = Some(Box::new(move |fake| {
        fake.before_dispatch = Some(Box::new(move || lands_on_upstream(&upstream)));
    }));
    let head = world.head();
    let said = refusal(released(&world, &mut fake, false).0);
    let landed = git(&world.upstream, &["rev-parse", "main"]);
    assert_ne!(landed, head);
    assert_eq!(
        said,
        format!(
            "main moved on to {new}: run 1003 is of {new}, not {old}; v{ALPHA} is published, and that run \
             (https://github.com/ngvoicu/consensflow/actions/runs/1003) offers it from main's new head: once \
             it ended, run `cargo xtask release offer {ALPHA}`, which proves it",
            new = &landed[..8],
            old = &head[..8]
        )
    );
}

#[test]
fn an_alpha_at_its_channel_s_bridge_is_offered_then_says_the_freeze_and_stops_there() {
    // 3.0.5-alpha.9 is the Alpha bridge of the tests' manifest.
    let bridge = "3.0.5-alpha.9";
    let world = World::new(bridge);
    let mut fake = Fake::with_ci_on(&world, &world.head(), "3.0.5-alpha.1", "3.0.4");
    let head = world.head();
    let (outcome, said) = released(&world, &mut fake, false);
    let finished = outcome.unwrap_or_else(|why| panic!("{why}: {said}"));
    assert_eq!(
        finished,
        format!(
            "{}{bridge} is the alpha channel's bridge: feed-alpha gets its last write now, by hand and \
             watched, and no release command starts it. Plan it first, `gh workflow run feeds.yml \
             --repo ngvoicu/consensflow --ref main -f operation=freeze -f channel=alpha -f dry_run=true`, then start the freeze, `gh workflow run feeds.yml \
             --repo ngvoicu/consensflow --ref main -f operation=freeze -f channel=alpha -f dry_run=false` (its run is \
             `cf-publish feeds freeze --channel alpha`), and watch it to its end. If it stops with the feed \
             in its window, the first line of its failure is the one command that closes it, with the repository named: \
             run exactly that, then the freeze again; then `cargo xtask release verify {bridge}`\n",
            done(bridge, &head, 1003)
        )
    );
    // Offered and proved, the files checked, and the freeze only said: the last thing run is
    // the check of the release, and no freeze was asked for.
    assert_eq!(fake.serves(ALPHA_FEED).as_deref(), Some(bridge));
    assert!(
        fake.lines()
            .last()
            .is_some_and(|line| line.starts_with("git show v3.0.5-alpha.9:")),
        "{:#?}",
        fake.lines()
    );
    assert!(
        fake.lines()
            .iter()
            .all(|line| !line.contains("operation=freeze")),
        "{:#?}",
        fake.lines()
    );
}

#[test]
fn a_tag_upstream_refuses_says_what_origin_holds_and_a_run_again_says_how_to_finish() {
    let (world, mut fake) = ready();
    fake.refuses_pushes = Some("upstream");
    let tag = format!("v{ALPHA}");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "upstream refused {tag} (! [remote rejected] (pre-receive hook declined)), which origin has, \
             and no Release run started. Push it again, `git push upstream {tag}`, and watch its Release run; \
             or delete it, `git tag -d {tag} && git push origin --delete {tag}`, and run again"
        )
    );
    assert!(World::tagged(&world.origin, &tag).is_some());
    assert!(fake.runs_of("release.yml", "push").is_empty());
    // Run again with upstream taking pushes: the half pushed tag is named, and how to finish it.
    fake.refuses_pushes = None;
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        not_on_upstream(
            &tag,
            "in the checkout and on origin",
            &format!("git tag -d {tag} && git push origin --delete {tag}")
        )
    );
}

#[test]
fn a_tag_origin_refuses_reaches_no_remote_and_says_to_delete_it() {
    let (world, mut fake) = ready();
    fake.refuses_pushes = Some("origin");
    let tag = format!("v{ALPHA}");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "origin refused {tag} (! [remote rejected] (pre-receive hook declined)): no remote has it; \
             delete it, `git tag -d {tag}`, and run again"
        )
    );
    assert_eq!(World::tagged(&world.upstream, &tag), None);
}

#[test]
fn a_tag_whose_release_run_never_appears_says_what_to_do_with_the_tag() {
    let (world, mut fake) = ready();
    fake.tags_start_runs = false;
    let tag = format!("v{ALPHA}");
    let said = refusal(released(&world, &mut fake, false).0);
    assert_eq!(
        said,
        format!(
            "release: no new run of release.yml appeared on {}: {tag} is on upstream; {}",
            &world.head()[..8],
            advice(&tag, None)
        )
    );
}

#[test]
fn a_build_that_declares_more_than_the_apps_without_the_check_were_handed_is_refused_before_ci_is_asked_where_its_release_moves_a_frozen_feed(
) {
    // The Alpha bridge of the tests' manifest is the last release feed-alpha, which the apps
    // without the check read, is frozen at.
    let bridge = "3.0.5-alpha.9";
    let world = World::new(bridge);
    world.declare("15.4");
    let mut fake = Fake::with_ci_on(&world, &world.head(), "3.0.5-alpha.1", "3.0.5");
    let said = refusal(released(&world, &mut fake, true).0);
    assert!(said.contains("declares macOS 15.4, above 13.5"), "{said}");
    assert!(said.contains("nothing was tagged"), "{said}");
    ci_not_asked(&fake);
    // The alpha after it is read by the checking apps alone: it may raise the minimum.
    let world = World::new(ALPHA);
    world.declare("15.4");
    let mut fake = Fake::with_ci_on(&world, &world.head(), "3.0.5", "3.0.5");
    let (outcome, said) = released(&world, &mut fake, true);
    outcome.unwrap_or_else(|why| panic!("{why}: {said}"));
}

#[test]
fn a_build_that_declares_no_minimum_is_refused_from_the_bridges_on() {
    let world = World::new(ALPHA);
    let path = world.root.join("app/src-tauri/tauri.conf.json");
    let text = std::fs::read_to_string(&path).unwrap().replace(
        "\"minimumSystemVersion\": \"13.5\"",
        "\"hardenedRuntime\": true",
    );
    super::fake::write(&path, &text);
    git(&world.root, &["commit", "-qam", "no minimum"]);
    git(&world.root, &["push", "-q", "origin", "main"]);
    git(&world.root, &["push", "-q", "upstream", "main"]);
    let mut fake = Fake::with_ci_on(&world, &world.head(), "3.0.5", "3.0.5");
    let said = refusal(released(&world, &mut fake, true).0);
    assert!(said.contains("declares no macOS minimum"), "{said}");
    ci_not_asked(&fake);
}

#[test]
fn approved_notes_survive_git_cleanup_verbatim() {
    let (world, mut fake) = ready();
    let notes = "Final release\n\n\n# Changes\nPreserve trailing space  \n\n";
    std::fs::write(&world.notes, notes).unwrap();
    released(&world, &mut fake, false).0.unwrap();
    for dir in [&world.origin, &world.upstream] {
        let tag = std::process::Command::new("git")
            .current_dir(dir)
            .args(["cat-file", "tag", &format!("v{ALPHA}")])
            .output()
            .unwrap();
        assert!(tag.status.success());
        let raw = String::from_utf8(tag.stdout).unwrap();
        assert_eq!(raw.split_once("\n\n").unwrap().1, notes);
    }
}

#[test]
fn notes_changed_during_the_trial_stop_both_tag_pushes() {
    let (world, mut fake) = ready();
    let (path, approved) = crate::release::notes_at(&world.notes).unwrap();
    std::fs::write(&path, "Unapproved change\n").unwrap();
    let tag = format!("v{ALPHA}");
    let head = world.head();
    let (outcome, _) = world.run(&mut fake, |release| {
        release.tag_and_push(&tag, &path, approved, &head)
    });
    assert!(matches!(outcome, Err(Error::Refused(why)) if why.contains("SHA-256")));
    for remote in [&world.origin, &world.upstream] {
        assert_eq!(World::tagged(remote, &tag), None);
    }
}
