//! `cargo xtask release alpha` and `cargo xtask release promote`: a version
//! released as an alpha, and an alpha a person has tested promoted to the plain
//! version it was cut for; `cargo xtask release offer` of a release tagged by
//! hand, and `cargo xtask release verify` of any published one.
//!
//! Every batch goes out as `X.Y.Z-alpha.N`, on the Alpha channel only. Nothing
//! reaches Stable until Gabriel has tested an alpha by hand: then the plain
//! `X.Y.Z` is released from the alpha's own commit with only the version
//! changed, and it is offered on both channels.
//!
//! **A tag publishes its release; main offers it** (the brain's
//! `architecture/update-feeds-publication.md`). The tag's Release run makes the
//! versioned release and nothing else. The new feeds are two files of the branch
//! `app/feeds.json` names, and only main's publisher moves them: these commands
//! start the `Feeds` workflow (`feeds.yml`, operation `offer`) on main once the
//! tag's run ended green. What every public address serves is proved by the
//! publisher's own prover, `cf-publish feeds prove`, built from the checkout's
//! tree and run to its end; these commands have no feed reader of their own, and
//! read a feed's file only through GitHub's API.
//!
//! ```text
//! cargo xtask release alpha --notes FILE [--dry-run]
//! cargo xtask release promote X.Y.Z-alpha.N --notes FILE [--dry-run]
//! cargo xtask release offer X.Y.Z[-alpha.N]
//! cargo xtask release verify X.Y.Z[-alpha.N]
//! ```
//!
//! They run in the main checkout. Each check that fails stops the run there,
//! before anything after it is done, and says why (`release: …`, status 1). A
//! run that stopped half way (a tag or a branch pushed, a Release run that did
//! not end green, a release not offered yet) leaves what it pushed, and the
//! next run's refusal says what to do with it: push the rest, rerun the run,
//! offer it, or delete it and run again.
//!
//! `release alpha` releases the version the sources agree on, which must be
//! `X.Y.Z-alpha.N`:
//!
//! 1. the notes file says something, its first line being the release's title;
//! 2. the checkout is clean, on `main`, and `main` is upstream's;
//! 3. no tag `v<version>` is in the checkout, on origin or on upstream;
//! 4. `cf-publish feeds prove` holds: every public address serves what the API
//!    holds, before anything is tagged;
//! 5. the Alpha feed (the branch's `alpha/latest.json`, read through the API)
//!    names a version before this one, which the offer would otherwise leave
//!    where it is;
//! 6. the macOS minimum the commit builds for is one the rule of the channels
//!    it is offered on allows ([`Release::minimum_fits`]);
//! 7. CI passed `main`'s commit, by the rule the tag's own gate holds it to
//!    (cf-release's `ci_passed::verdict`: a run of `ci.yml` by a push or by
//!    hand, green with both platforms' summaries), waited for while a run goes
//!    on: this is the release's gate, which the Release run checks again and
//!    does not run;
//! 8. that run of CI keeps the artifact `publisher-plan.json`, what the commit's
//!    own publisher says it writes for its tag (`cf-publish release describe`),
//!    and it lists the one versioned release `v<version>` and no feed and no
//!    branch. A commit whose publisher is from before the update feeds'
//!    publication keeps none, or another answer, and is refused;
//! 9. a hand run of the Release workflow (`gh workflow run release.yml --ref
//!    main`, the notes file as the run's `notes` input) on that commit, the
//!    trial, watched to its end: it builds, signs and smoke-tests the packages
//!    as the tag's run will, and publishes nothing, and its notes step reads
//!    the notes the tag will carry, as the tag's message gives its own. One
//!    that does not end green stops the run before any tag, saying the job and
//!    the step that failed, the run's address and what to do next; so does a `gh`
//!    that cannot be asked about it. The run watched is of the commit tagged: it is
//!    looked for by that commit, and its own `headSha` must be it. A hand run is of
//!    a branch's head, so main must still be the commit CI passed: it is asked
//!    again before the dispatch, and a main that moves between that and the
//!    dispatch is told from a run that is only late, and refused at once, with the
//!    run of the new head;
//! 10. the annotated tag, its message the notes, pushed to origin and upstream;
//! 11. the Release run of the tag, watched to its end: its `gate` job finds CI's
//!     green run of the commit, its `mac` and `windows` jobs build, sign and
//!     smoke-test the packages, and `publish` makes the versioned release alone;
//! 12. the offer ([`offer`]): upstream main's commit, CI green on it, a run of
//!     `feeds.yml` (`operation=offer`, `tag=v<version>`) asked for on main, checked
//!     to be of that commit and watched to its end, then `cf-publish feeds prove
//!     --tag v<version>`;
//! 13. the published release verified (`release verify X.Y.Z` is the same check
//!     on any published version, with the prover's): every file against
//!     `SHA256SUMS`, its signature and the update archive's `.sig` against the key
//!     pinned at the tag. What it finds is said as a release that is published
//!     (never as a reason to run again);
//! 14. a release that is its channel's bridge (`app/feeds.json`) ends by saying
//!     the freeze of its old feed, which is started by hand and watched: no
//!     command here starts it.
//!
//! `--dry-run` does 1 to 8 and says what it would start and tag.
//!
//! Why a trial before the tag. The Release run's `mac` job holds the one check
//! of the app as built, signed under the Developer ID and run (the packaged
//! smoke), and CI never runs it. A tag whose run fails is left behind, and a tag
//! is never moved or pushed again, so its version is spent: the only place to
//! find a red there out cheaply is before the tag. 3.0.6-alpha.3's smoke was red
//! on main for days (T-863) and nothing said so but a hand run. It went without
//! the trial for the 3.0.6 alphas because the dry run then was the whole gate
//! again (70 to 75 minutes), and no tag's run had failed in its `mac` or
//! `windows` job; the gate is CI's now, and the same hand run is only those jobs.
//! The hand run notarizes as the tag's does: notarization is about a minute of
//! the Mac job (1.2 of 12.2 in alpha.3's tag run), and Apple's acceptance is a
//! thing the tag's run would otherwise be the first to find out.
//!
//! A promotion has no trial, for the `release` environment, which holds the signing
//! keys, admits `main` and `v*` tags and not `release/X.Y.Z`: its commit is the alpha's
//! with the version alone changed (`promote::version_only`), the alpha having had
//! its trial and its tag's run.
//!
//! `release promote` is [`promote`]'s, `release offer` [`offer`]'s and `release
//! verify` [`verify`]'s. The programs are `git`, `gh` (logged in, for the runs,
//! the dispatches, the artifacts and the API) and `cargo` (the lockfile's
//! version, and `cf-publish` built and run from the checkout's tree), behind
//! [`system::System`], so that the tests give it a GitHub that is a script and
//! never reach the real one.

mod alpha;
mod github;
mod offer;
mod promote;
mod publisher;
pub(crate) mod system;
#[cfg(test)]
mod tests;
mod verify;

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use cf_publish::rule::{declared_problems, Offer};
use cf_publish::version::{Channel, Version};
use sha2::{Digest, Sha256};

use crate::context::Context;
use crate::dispatch::{Command, Console, Failure, Run};
use crate::process::{self, Invocation};
use system::{Real, System};

pub const COMMANDS: &[Command] = &[
    Command {
        words: &["release", "alpha"],
        about: "Release the version the sources agree on, X.Y.Z-alpha.N, on the Alpha channel: every check, a hand run of the Release workflow, the tag, its Release run, and its offer by the Feeds workflow on main",
        usage: "--notes FILE [--dry-run]",
        run: Run::Native(alpha),
    },
    Command {
        words: &["release", "promote"],
        about: "Release the plain X.Y.Z of a tested alpha from the alpha's commit, the version alone changed, offered on both channels",
        usage: "X.Y.Z-alpha.N --notes FILE [--dry-run]",
        run: Run::Native(promote),
    },
    Command {
        words: &["release", "verify"],
        about: "Check a published release: its files against SHA256SUMS, its update archive's signature against the key pinned at its tag, and the feeds through cf-publish's prover",
        usage: "X.Y.Z[-alpha.N]",
        run: Run::Native(verify),
    },
    Command {
        words: &["release", "offer"],
        about: "Offer a published release, tagged by hand, on its new feeds: the Feeds workflow started on main as CI passed it and watched, then cf-publish's prover",
        usage: "X.Y.Z[-alpha.N]",
        run: Run::Native(offer),
    },
];

/// The repository the release runs on, for `gh`.
const REPOSITORY: &str = "ngvoicu/consensflow";

/// Why a release did not go on.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A check that failed: what it found, and what to do.
    #[error("{0}")]
    Refused(String),
    #[error("`{command}` ended with status {code}: {said}")]
    Program {
        command: String,
        code: i32,
        said: String,
    },
    /// A program answered what cannot be read as what it was asked.
    #[error("{what} could not be read: {said}")]
    Answer { what: String, said: String },
    #[error("could not {action} {}: {source}", .path.display())]
    File {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    #[error(transparent)]
    Process(#[from] process::Failure),
}

fn refused(text: impl Into<String>) -> Error {
    Error::Refused(text.into())
}

/// How often what GitHub is doing is looked at.
#[derive(Debug, Clone, Copy)]
struct Pace {
    /// A run asked for, until it is listed.
    appear: Duration,
    appear_attempts: u32,
    /// A run that is listed, until it ends.
    poll: Duration,
}

impl Pace {
    /// As release-305.sh waited: 20 s for a run to show, 30 s between looks. How long
    /// a public address is waited on is the prover's own.
    const REAL: Pace = Pace {
        appear: Duration::from_secs(20),
        appear_attempts: 60,
        poll: Duration::from_secs(30),
    };
}

/// A release run: the checkout, the machine, where it says how it goes, and how
/// often it looks.
struct Release<'a> {
    root: PathBuf,
    system: &'a mut dyn System,
    said: &'a mut dyn Write,
    pace: Pace,
    /// `app/feeds.json` as the commands were built with it: the branch of the new feeds and
    /// their paths, the bridges, and the rule of the channels a release is offered on. The tests
    /// give their own.
    manifest: cf_publish::manifest::Manifest,
}

/// `version`, parsed as the publisher reads it.
fn parsed(version: &str) -> Result<Version, Error> {
    Version::parse(version).map_err(|cause| refused(cause.to_string()))
}

impl Release<'_> {
    /// The channel whose new feed serves the newest release of `version`'s kind, which a
    /// proposed version is compared with before it is tagged: Alpha for an alpha, Stable for a
    /// plain version.
    fn own_channel(version: &Version) -> Channel {
        if version.is_prerelease() {
            Channel::Alpha
        } else {
            Channel::Stable
        }
    }

    /// The new feed of `channel` as it is said: the branch and the path, as git names a file
    /// of a branch (`feeds:alpha/latest.json`).
    fn feed_name(&self, channel: Channel) -> String {
        format!("{}:{}", self.manifest.branch, self.manifest.path(channel))
    }

    /// Refuses to go on unless `cf-publish feeds prove` holds: every public address serves what
    /// the API holds, before anything of `version` is tagged or pushed.
    fn proved_before(&mut self, version: &str) -> Result<(), Error> {
        match self.prove(None, None)? {
            Ok(proved) => {
                self.say(&format!("prove: {proved}"));
                Ok(())
            }
            Err(why) => Err(refused(format!(
                "`cf-publish feeds prove` does not hold, and nothing of {version} was tagged or pushed: {why}"
            ))),
        }
    }

    /// Refuses `version` unless the new feed of its own channel, read through the API, names a
    /// release before it: the offer moves a feed forward only, and would leave it where it is.
    fn after_its_feed(&mut self, version: &str) -> Result<Version, Error> {
        let ours = parsed(version)?;
        let channel = Self::own_channel(&ours);
        let named = self.named_by(channel)?;
        if named >= ours {
            return Err(refused(format!(
                "{} names {named}, which {version} does not come after: set a later version",
                self.feed_name(channel)
            )));
        }
        Ok(named)
    }

    /// Holds the macOS minimum `commit` builds for (`bundle.macOS.minimumSystemVersion`) to the
    /// rule of the channels `version` is offered on, before any tag is pushed: a build that
    /// declares more than the apps without the check were handed is refused where the release is
    /// at or below a channel's bridge, and one that declares none from a bridge on.
    fn minimum_fits(&mut self, commit: &str, version: &str) -> Result<(), Error> {
        let offer = Offer::of(&parsed(version)?, &self.manifest);
        let spec = format!("{commit}:app/src-tauri/tauri.conf.json");
        let text = self.git(&["show", &spec])?;
        let document: serde_json::Value = serde_json::from_str(&text).map_err(|cause| {
            refused(format!("tauri.conf.json at {commit} is not JSON: {cause}"))
        })?;
        let declared = document
            .pointer("/bundle/macOS/minimumSystemVersion")
            .cloned();
        let problems = declared_problems(&offer, &self.manifest, declared.as_ref());
        if problems.is_empty() {
            return Ok(());
        }
        Err(refused(format!(
            "{commit}'s build is refused by the rule of the channels {version} is offered on, and nothing was tagged:\n- {}",
            problems.join("\n- ")
        )))
    }

    /// What is said of `version` when it is a channel's bridge (`app/feeds.json`): the
    /// freeze of that channel's old feed, its last write, which is started by hand and
    /// watched, never by these commands. None for any other release.
    fn freeze_words(&self, version: &str) -> Result<Option<String>, Error> {
        let ours = parsed(version)?;
        let mut words = String::new();
        for channel in Offer::of(&ours, &self.manifest).served() {
            if self.manifest.bridge(channel).version != ours {
                continue;
            }
            let name = channel.name();
            let old: Vec<String> = self
                .manifest
                .frozen_at_bridge(channel)
                .into_iter()
                .map(|feed| feed.name.clone())
                .collect();
            words += &format!(
                "{version} is the {name} channel's bridge: {} gets its last write now, by hand and \
                 watched, and no release command starts it. Plan it first, `gh workflow run feeds.yml \
                 --repo {REPOSITORY} --ref main -f operation=freeze -f channel={name} -f dry_run=true`, then start the freeze, `gh workflow run feeds.yml \
                 --repo {REPOSITORY} --ref main -f operation=freeze -f channel={name} -f dry_run=false` (its run is \
                 `cf-publish feeds freeze --channel {name}`), and watch it to its end. If it stops with the feed \
                 in its window, the first line of its failure is the one command that closes it, with the repository named: \
                 run exactly that, then the freeze again; then `cargo xtask release verify {version}`\n",
                old.join(" and ")
            );
        }
        Ok((!words.is_empty()).then_some(words))
    }

    /// Says a line of how the run is going. A line that cannot be written is
    /// no reason to stop a release half done.
    fn say(&mut self, line: &str) {
        let _ = writeln!(self.said, "release: {line}");
    }

    /// What `git` says to `args` in the folder `dir`, as it wrote it; a status
    /// other than 0 is an error.
    fn git_in(&mut self, dir: &Path, args: &[&str]) -> Result<String, Error> {
        let invocation = Invocation::new("git", dir).args(args.iter().copied());
        let answered = self.system.capture(&invocation)?;
        if answered.code != 0 {
            return Err(Error::Program {
                command: invocation.display(),
                code: answered.code,
                said: answered.stderr.trim().to_owned(),
            });
        }
        Ok(answered.stdout)
    }

    /// What `git` says to `args` in the checkout, without the space around it.
    fn git(&mut self, args: &[&str]) -> Result<String, Error> {
        let root = self.root.clone();
        Ok(self.git_in(&root, args)?.trim().to_owned())
    }

    /// Whether `git` ends `args` with 0 in the checkout: for the questions it
    /// answers with its status.
    fn git_says_yes(&mut self, args: &[&str]) -> Result<bool, Error> {
        let invocation = Invocation::new("git", &self.root).args(args.iter().copied());
        Ok(self.system.capture(&invocation)?.code == 0)
    }

    /// The checks every release starts with: the checkout is clean, on `main`,
    /// and `main` is upstream's. Its commit.
    fn main_as_upstream_has_it(&mut self) -> Result<String, Error> {
        let changes = self.git(&["status", "--porcelain", "--untracked-files=no"])?;
        if !changes.is_empty() {
            return Err(refused(
                "the checkout has changes: a release is made from main as it was committed",
            ));
        }
        let branch = self.git(&["rev-parse", "--abbrev-ref", "HEAD"])?;
        if branch != "main" {
            return Err(refused(format!(
                "the checkout is on {branch}, not main: a release is made from main"
            )));
        }
        // Tags are asked of each remote by name, not followed in.
        self.git(&["fetch", "-q", "--no-tags", "upstream", "main"])?;
        let head = self.git(&["rev-parse", "HEAD"])?;
        let upstream = self.git(&["rev-parse", "upstream/main"])?;
        if head != upstream {
            return Err(refused(format!(
                "main is at {}, and upstream's main at {}: push or pull until they are one",
                short(&head),
                short(&upstream)
            )));
        }
        Ok(head)
    }

    /// Refuses `tag` where the checkout, origin or upstream already has it,
    /// saying what to do with what a run that stopped left.
    fn tag_is_new(&mut self, tag: &str) -> Result<(), Error> {
        let reference = format!("refs/tags/{tag}");
        let on_upstream = self.git(&["ls-remote", "--tags", "upstream", &reference])?;
        if !on_upstream.is_empty() {
            // The commit an annotated tag names is its peeled line; a light one names it itself.
            let peeled = self.git(&["ls-remote", "upstream", &format!("{reference}^{{}}")])?;
            let commit = first_word(if peeled.is_empty() {
                &on_upstream
            } else {
                &peeled
            });
            let run = self.newest_run("release.yml", Some(&commit), Some("push"))?;
            return Err(refused(format!(
                "{tag} is already on upstream, on {}, so its Release run started; {}",
                short(&commit),
                github::rerun_advice(tag, run)
            )));
        }
        let in_checkout = self.git_says_yes(&["rev-parse", "-q", "--verify", &reference])?;
        let on_origin = !self
            .git(&["ls-remote", "--tags", "origin", &reference])?
            .is_empty();
        let (place, undo) = match (in_checkout, on_origin) {
            (false, false) => return Ok(()),
            (true, false) => ("in the checkout", format!("git tag -d {tag}")),
            (false, true) => ("on origin", format!("git push origin --delete {tag}")),
            (true, true) => (
                "in the checkout and on origin",
                format!("git tag -d {tag} && git push origin --delete {tag}"),
            ),
        };
        Err(refused(format!(
            "{tag} is {place} but not on upstream: a run stopped before upstream had it, and no \
             Release run started. Push it, `git push upstream {tag}`, and watch its Release run; \
             or delete it, `{undo}`, and run again"
        )))
    }

    /// Pushes `reference` to `remote`; when the remote refuses it, what `then`
    /// makes of git's words is the refusal.
    fn push(
        &mut self,
        remote: &str,
        reference: &str,
        then: impl FnOnce(&str) -> String,
    ) -> Result<(), Error> {
        match self.git(&["push", "-q", remote, reference]) {
            Err(Error::Program { said, .. }) => Err(refused(then(&said))),
            pushed => pushed.map(drop),
        }
    }

    /// Tags `commit` as `tag` with the notes as its message and pushes it, to
    /// origin first and then to upstream, whose push starts the Release run.
    fn tag_and_push(
        &mut self,
        tag: &str,
        notes: &Path,
        approved: [u8; 32],
        commit: &str,
    ) -> Result<(), Error> {
        let path = notes
            .to_str()
            .ok_or_else(|| refused("the notes path must be UTF-8"))?;
        self.git(&["tag", "-a", "--cleanup=verbatim", tag, "-F", path, commit])?;
        // git() trims output. The message includes every blank line, including the last.
        let raw = self.git_in(&self.root.clone(), &["cat-file", "tag", tag])?;
        let verified = raw.split_once("\n\n").is_some_and(|(_, message)| {
            <[u8; 32]>::from(Sha256::digest(message.as_bytes())) == approved
        });
        if !verified {
            return Err(refused(format!(
                "the message of local tag {tag} differs from the approved notes (SHA-256). No tag was pushed. Inspect it and the notes before retrying"
            )));
        }
        self.push("origin", tag, |said| {
            format!(
                "origin refused {tag} ({said}): no remote has it; delete it, `git tag -d {tag}`, and run again"
            )
        })?;
        self.push("upstream", tag, |said| {
            format!(
                "upstream refused {tag} ({said}), which origin has, and no Release run started. Push it \
                 again, `git push upstream {tag}`, and watch its Release run; or delete it, \
                 `git tag -d {tag} && git push origin --delete {tag}`, and run again"
            )
        })?;
        self.say(&format!("tag {tag} pushed on {}", short(commit)));
        Ok(())
    }
}

/// The first word of what git said: the object of a line of `ls-remote`.
fn first_word(said: &str) -> String {
    said.split_whitespace()
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The plain version an alpha was cut for: `3.0.6` of `3.0.6-alpha.1`. A version
/// that is not `X.Y.Z-alpha.N` is refused, though the workflow takes any
/// pre-release for an alpha.
fn plain_of(alpha: &str) -> Result<&str, Error> {
    cf_release::version::canonical("the version", alpha)
        .map_err(|cause| refused(cause.to_string()))?;
    let number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    match alpha.split_once('-') {
        Some((plain, prerelease)) if prerelease.strip_prefix("alpha.").is_some_and(number) => {
            Ok(plain)
        }
        _ => Err(refused(format!(
            "{alpha} is not an alpha: an alpha is X.Y.Z-alpha.N"
        ))),
    }
}

/// The notes a release's tag carries, at a path git can be handed from the
/// checkout: a file that says something, its first line its title. The path is
/// made whole, not canonical, which on Windows is a `\\?\` path git does not read.
fn notes_at(path: &Path) -> Result<(PathBuf, [u8; 32]), Error> {
    let found = std::path::absolute(path).map_err(|source| Error::File {
        action: "find the notes",
        path: path.to_path_buf(),
        source,
    })?;
    let text = fs::read_to_string(&found).map_err(|source| Error::File {
        action: "read the notes",
        path: found.clone(),
        source,
    })?;
    if text
        .lines()
        .next()
        .is_none_or(|title| title.trim().is_empty())
    {
        return Err(refused(format!(
            "the notes {} have no title: their first line is the release's",
            found.display()
        )));
    }
    Ok((found, Sha256::digest(text.as_bytes()).into()))
}

/// The first eight characters of a commit, as it is said.
fn short(commit: &str) -> &str {
    commit.get(..8).unwrap_or(commit)
}

/// What both commands are given after their words.
#[derive(Debug, PartialEq, Eq)]
struct Options {
    /// `promote`'s alpha; none for `alpha`.
    version: Option<String>,
    notes: PathBuf,
    dry_run: bool,
}

/// Reads `args`: `--notes FILE`, `--dry-run`, and the alpha when `takes_version`.
fn options(args: &[OsString], takes_version: bool) -> Result<Options, Failure> {
    let (mut version, mut notes, mut dry_run) = (None, None, false);
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.to_str() {
            Some("--dry-run") => dry_run = true,
            Some("--notes") => {
                let file = words
                    .next()
                    .ok_or_else(|| Failure::Usage("--notes takes a file".into()))?;
                notes = Some(PathBuf::from(file));
            }
            Some(text) if takes_version && version.is_none() && !text.starts_with('-') => {
                version = Some(text.to_owned());
            }
            _ => {
                return Err(Failure::Usage(format!(
                    "release does not take {}",
                    word.to_string_lossy()
                )))
            }
        }
    }
    if takes_version && version.is_none() {
        return Err(Failure::Usage(
            "release promote takes the alpha to promote, X.Y.Z-alpha.N".into(),
        ));
    }
    let notes = notes.ok_or_else(|| Failure::Usage("release takes --notes FILE".into()))?;
    Ok(Options {
        version,
        notes,
        dry_run,
    })
}

fn alpha(context: &Context, args: &[OsString], console: &mut Console) -> Result<i32, Failure> {
    let options = options(args, false)?;
    let mut system = Real::new(&context.env);
    let manifest = embedded()?;
    let mut release = Release {
        root: context.root.clone(),
        system: &mut system,
        said: console.err,
        pace: Pace::REAL,
        manifest,
    };
    let outcome = alpha::release(&mut release, &options);
    finish(outcome, console.out, release.said)
}

fn promote(context: &Context, args: &[OsString], console: &mut Console) -> Result<i32, Failure> {
    let options = options(args, true)?;
    let mut system = Real::new(&context.env);
    let manifest = embedded()?;
    let mut release = Release {
        root: context.root.clone(),
        system: &mut system,
        said: console.err,
        pace: Pace::REAL,
        manifest,
    };
    let outcome = promote::release(&mut release, &options);
    finish(outcome, console.out, release.said)
}

fn verify(context: &Context, args: &[OsString], console: &mut Console) -> Result<i32, Failure> {
    let version = verify::version_of(args, "verify")?;
    let mut system = Real::new(&context.env);
    let manifest = embedded()?;
    let mut release = Release {
        root: context.root.clone(),
        system: &mut system,
        said: console.err,
        pace: Pace::REAL,
        manifest,
    };
    let outcome = verify::release(&mut release, &version);
    finish(outcome, console.out, release.said)
}

fn offer(context: &Context, args: &[OsString], console: &mut Console) -> Result<i32, Failure> {
    let version = verify::version_of(args, "offer")?;
    let mut system = Real::new(&context.env);
    let manifest = embedded()?;
    let mut release = Release {
        root: context.root.clone(),
        system: &mut system,
        said: console.err,
        pace: Pace::REAL,
        manifest,
    };
    let outcome = offer::release(&mut release, &version);
    finish(outcome, console.out, release.said)
}

/// The manifest the commands were built with, or why the commands cannot go on.
fn embedded() -> Result<cf_publish::manifest::Manifest, Failure> {
    cf_publish::manifest::Manifest::embedded()
        .map_err(|cause| Failure::Usage(format!("release: {cause}")))
}

/// The run's answer: what it did on `out` and 0, or why it stopped on `err` and 1.
fn finish(
    outcome: Result<String, Error>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<i32, Failure> {
    match outcome {
        Ok(done) => {
            write!(out, "{done}")?;
            Ok(0)
        }
        Err(error) => {
            writeln!(err, "release: {error}")?;
            Ok(1)
        }
    }
}
