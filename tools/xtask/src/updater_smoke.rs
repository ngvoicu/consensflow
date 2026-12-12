//! The update path, proven end to end on the packaged app: an
//! installed app is given this checkout's app as an update, by its own
//! updater, from a feed this run serves. This checkout's app ships no Node, and
//! the update goes to an app of each release that did:
//!
//! - the flip release, the release before this one: its daemon is the native
//!   `cf` and its terminal command names the `cf` of its bundle; and the same
//!   from a home that took its way back to Node (a `use-node` file), whose
//!   daemon is Node's;
//! - the bridge (`v3.0.0-alpha.81`), for a user who skips the flip: its daemon is
//!   Node's and its terminal command names Node;
//! - 3.0.7 (`v3.0.7`), the Stable bridge, with normal descriptor checks.
//! - 3.0.5 (`v3.0.5`), the last stable before Stable's bridge (3.0.7), for a Stable
//!   user: its daemon is the native `cf`, as its terminal command's is, and its app
//!   is on Stable's channel, which takes no pre-release. It is given an update of its
//!   own, the same checkout built as the release it is (`3.0.7` of `3.0.7-alpha.29`)
//!   and kept apart (`update-stable`); it runs when it is asked for (`--from 3.0.5`).
//!
//! Every case of [`cases`] runs for each: the update itself, the two updates that
//! are refused, and an app replaced by hand. (The flip is the newest release tagged
//! before the one under test. Where that ships no Node, as `v3.0.0-alpha.83` does,
//! there is no way back to take and that case is skipped for it;
//! `--flip-ref v3.0.0-alpha.82` names the last that does.)
//!
//! ```text
//! cargo xtask smoke-updater                     # builds the apps, runs every case for both releases
//! cargo xtask smoke-updater --from flip         # the flip release alone
//! cargo xtask smoke-updater --from flip,bridge,3.0.5,3.0.7   # include both stable releases
//! cargo xtask smoke-updater --from-app A --from-release flip --to-app B   # takes built apps
//! cargo xtask smoke-updater --only refused      # the cases whose names hold a word
//! ```
//!
//! What it builds (macOS, offline): each installed release exported from its tag
//! (the flip's is the newest tag after the bridge's in this checkout's history,
//! and `--flip-ref` names another tag or a commit), and this checkout as the
//! update, which the build gives the version after the newest installed one's.
//! All are built with this run's updater public key and signed ad hoc; the key
//! pair is made for the run (`tauri signer generate`) and goes with the run's
//! folder, and the product's key and every Apple certificate stay where they are,
//! unread (`signing.rs`). The apps taken as built paths verify against the run's
//! key all the same: the packaged self-test hands the app the public key it is to
//! verify with, so a build kept from another run takes this run's signatures.
//!
//! Options (a relative path is from the checkout's root):
//!
//! - `--from <releases>`: the installed releases to run, `bridge`, `flip`, `3.0.5` and `3.0.7` (comma apart;
//!   the flip and the bridge where none is named)
//! - `--from-app <path>`: the installed app, a built ConsensFlow.app (one release: `--from-release`)
//! - `--from-release <name>`: which release `--from-app` is (flip)
//! - `--to-app <path>`: the update, a built ConsensFlow.app, for every release run (3.0.5's app
//!   takes it only where it is a release's version, not an alpha's)
//! - `--bridge <dir>`: a checkout of the bridge to build from (else its tag is exported)
//! - `--flip <dir>`: a checkout of the flip release to build from (else its tag is exported)
//! - `--flip-ref <ref>`: the tag or commit of the flip release to export (else the newest after the bridge)
//! - `--cache <dir>`: where the builds are kept (`~/Library/Caches/ConsensFlow/updater-smoke/<this checkout>`,
//!   which the run says; not in the checkout, whose Cargo configuration a build there would also read).
//!   One run holds a cache at a time: a second run of it is refused, saying so
//! - `--reuse`: take the apps a run kept in the cache, and build only what is not there. A kept update
//!   that was built from another commit or other changes than this checkout has is said so. A kept
//!   installed app was built with another run's updater key and takes this run's all the same: the
//!   self-test hands it the public key to verify the update by (`CONSENSFLOW_SELFTEST_UPDATER_KEY`,
//!   read by the bridge and the flip release alike), whatever key it carries
//! - `--build-only`: build, say where, and run nothing
//! - `--export-bridge`: export the bridge's source from its tag into the cache, say where, and stop
//! - `--only <words>`: run the cases whose names hold a word (comma apart)
//! - `--machines <dir>`: make each case's machine in this folder, not the system's
//! - `--timeout <ms>`: how long each wait of a case is given (180000)
//! - `--keep`: keep the run's folder, and each case's machine
//!
//! The modules are the ones the Node script this replaces had, one each:
//! `build` (the apps, exported from their tags and built the way each builds),
//! `bundle` (what a built app is, its seal, its archive and the bundles that are
//! refused), `feed` (the signed update, served over HTTPS), `signing` (the run's
//! key), `sandbox` (a case's machine), `app` (the packaged app, started on a
//! FIFO), `processes` (what the process table says, and the waits), `evidence`
//! (what proves an app and its daemon are up and hold the ledger), `ledger`
//! (the ledger read from outside), `launchers` (the terminal's command), `case`
//! (what every case shares), `cases` (the cases), `cache` (where the builds are
//! kept, who holds the folder, and what the kept update was built from) and
//! `versions`.

/// Says a check of the smoke holds, or returns the words that say what was seen
/// instead: `ensure!(condition, "what was seen: {value}")`. The checks are the
/// proof, and what they say is what whoever reads a failed run has to go on.
macro_rules! ensure {
    ($condition:expr, $($said:tt)+) => {
        if !$condition {
            return Err($crate::updater_smoke::Error::new(format!($($said)+)));
        }
    };
}

/// The words a program is run with, each made an `OsString` as it is (a path
/// stays whole, whatever is in it): `args!["--verify", &path]`.
macro_rules! args {
    ($($arg:expr),* $(,)?) => {
        [$(::std::ffi::OsString::from($arg)),*]
    };
}

mod app;
mod build;
// What a bundle holds and the process table say are read by the candidate too.
pub(crate) mod bundle;
mod cache;
mod case;
mod cases;
#[cfg(unix)]
mod descriptors;
mod evidence;
mod feed;
mod launchers;
mod ledger;
mod options;
pub(crate) mod processes;
mod sandbox;
mod say;
mod signing;
#[cfg(test)]
mod testing;
mod versions;

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::thread;
use std::time::Duration;

use cf_release::version::source_version;

use crate::context::Context;
use crate::dispatch::{Console, Failure};
use crate::process;
use crate::screen;
use build::{
    build_app, export_release, flip_release, Build, Release, BRIDGE_TAG, STABLE_305_TAG,
    STABLE_307_TAG,
};
use bundle::{copy_bundle, plist_value, remove_all};
use case::{Given, Inputs};
use options::Options;
pub use options::USAGE;
use processes::Waits;
use say::{Line, Say};
use signing::{generate_key, Key};
use versions::{release_update_version, update_version};

/// How long each wait of a case is given, unless `--timeout` says.
const WAIT: Duration = Duration::from_millis(180_000);

/// Why a step of the smoke did not hold: what was seen, in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

/// What a step of the smoke answers.
pub type Result<T = ()> = std::result::Result<T, Error>;

impl Error {
    /// An error that says `said`.
    pub fn new(said: impl Into<String>) -> Self {
        Self(said.into())
    }

    /// With `more` after what it said.
    #[must_use]
    pub fn then(mut self, more: &str) -> Self {
        self.0.push_str(more);
        self
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<process::Failure> for Error {
    fn from(failure: process::Failure) -> Self {
        Self::new(failure.to_string())
    }
}

/// How a failed file operation is told: what was being done, and to which path.
pub fn files(what: &'static str, path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_path_buf();
    move |cause| Error::new(format!("could not {what} {}: {cause}", path.display()))
}

/// `cargo xtask smoke-updater`: builds the apps and runs every case for each
/// release asked for, and answers 0 when all passed.
pub fn run(
    context: &Context,
    args: &[OsString],
    console: &mut Console,
) -> std::result::Result<i32, Failure> {
    let options = Options::read(args).map_err(Failure::Usage)?;
    if !cfg!(target_os = "macos") {
        writeln!(
            console.err,
            "smoke:updater: the update path is macOS bundles and codesign"
        )?;
        return Ok(1);
    }
    // The runs that start an app: building the apps, or exporting the bridge's source, shows no window.
    if !options.export_bridge
        && !options.build_only
        && screen::locked("smoke:updater", context, console.err)?
    {
        return Ok(1);
    }
    let releases = options.releases().map_err(Failure::Usage)?;
    let (say, lines) = Say::channel();
    // The run speaks from more than one thread; this one holds the streams, and
    // writes each line as it comes.
    let (outcome, written) = thread::scope(|scope| {
        let worker = scope.spawn(|| smoke(context, &options, &releases, &say));
        let mut written = Ok(());
        loop {
            match lines.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => written = written.and_then(|()| write_line(console, &line)),
                Err(RecvTimeoutError::Timeout) if !worker.is_finished() => {}
                Err(_) => break,
            }
        }
        for line in lines.try_iter() {
            written = written.and_then(|()| write_line(console, &line));
        }
        (worker.join(), written)
    });
    written?;
    match outcome {
        Ok(Ok(status)) => Ok(status),
        Ok(Err(cause)) => {
            writeln!(console.err, "smoke:updater: {cause}")?;
            Ok(1)
        }
        Err(panic) => {
            let said = panic
                .downcast_ref::<&str>()
                .map(|text| (*text).to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "no word of why".to_string());
            writeln!(
                console.err,
                "smoke:updater: the smoke stopped on a panic: {said}"
            )?;
            Ok(1)
        }
    }
}

fn write_line(console: &mut Console, line: &Line) -> io::Result<()> {
    match line {
        Line::Out(text) => writeln!(console.out, "{text}"),
        Line::Err(text) => writeln!(console.err, "{text}"),
    }
}

/// Says a line of the driver's own.
fn talk(say: &Say, text: impl AsRef<str>) {
    say.out(format!("smoke:updater: {}", text.as_ref()));
}

/// The smoke itself: its apps built or taken, then each release's cases.
fn smoke(context: &Context, options: &Options, releases: &[Release], say: &Say) -> Result<i32> {
    let root = &context.root;
    let in_the_checkout = |path: &Path| root.join(path);
    let cache = match options.cache.as_deref() {
        Some(named) => in_the_checkout(named),
        None => cache::default_cache(context)?,
    };
    fs::create_dir_all(&cache).map_err(files("make", &cache))?;
    // Held to the end of the run: one run to a cache.
    let _hold = cache::hold(&cache, say)?;
    if options.cache.is_none() {
        cache::mark_checkout(&cache, root)?;
        talk(say, format!("the builds are kept in {}", cache.display()));
    }
    if options.export_bridge {
        let source = export_release(root, &cache.join("bridge-source"), BRIDGE_TAG, &context.env)?;
        talk(
            say,
            format!("the bridge's source is in {}", source.display()),
        );
        return Ok(0);
    }
    let real = fs::canonicalize(&cache).map_err(files("find", &cache))?;
    let folder = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(&real)
        .map_err(files("make a folder in", &real))?
        .keep();
    let outcome = smoke_in(context, options, releases, &cache, &folder, say);
    if !options.keep {
        remove_all(&folder)?;
    }
    outcome
}

/// What one run of the smoke has to build with: where, for whom, and with which key.
struct Run<'a> {
    context: &'a Context,
    options: &'a Options,
    /// Where the builds are kept.
    cache: &'a Path,
    /// The run's own folder.
    folder: &'a Path,
    key: &'a Key,
    say: &'a Say,
}

impl Run<'_> {
    fn in_the_checkout(&self, path: &Path) -> PathBuf {
        self.context.root.join(path)
    }

    fn kept(&self, name: &str) -> PathBuf {
        self.cache.join(name).join("ConsensFlow.app")
    }

    fn take_kept(&self, name: &str) -> Option<PathBuf> {
        (self.options.reuse && self.kept(name).exists()).then(|| self.kept(name))
    }

    /// The source of `release` to build: the checkout it was named, else its tag exported into the cache.
    fn source_of(&self, release: Release) -> Result<PathBuf> {
        let (root, env, options) = (&self.context.root, &self.context.env, self.options);
        let named = match release {
            Release::Bridge => &options.bridge,
            Release::Flip => &options.flip,
            Release::Stable305 | Release::Stable307 => &None,
        };
        if let Some(named) = named {
            return Ok(self.in_the_checkout(named));
        }
        let tag = match (release, &options.flip_ref) {
            (Release::Bridge, _) => BRIDGE_TAG.to_string(),
            (Release::Flip, Some(named)) => named.clone(),
            (Release::Flip, None) => flip_release(root, env)?,
            (Release::Stable305, _) => STABLE_305_TAG.to_string(),
            (Release::Stable307, _) => STABLE_307_TAG.to_string(),
        };
        talk(self.say, format!("the {} release is {tag}", release.name()));
        export_release(
            root,
            &self.cache.join(format!("{}-source", release.name())),
            &tag,
            env,
        )
    }

    /// The installed app of `release`: the one named, one a run kept, or one built from its source.
    fn installed_of(&self, release: Release) -> Result<PathBuf> {
        if let Some(named) = &self.options.from_app {
            return Ok(self.in_the_checkout(named));
        }
        if let Some(found) = self.take_kept(release.name()) {
            return Ok(found);
        }
        let checkout = self.source_of(release)?;
        talk(
            self.say,
            format!(
                "building the installed {} app from {}",
                release.name(),
                checkout.display()
            ),
        );
        let built = build_app(
            &Build {
                checkout: &checkout,
                work: self.folder,
                public_key: &self.key.public_key,
                version: None,
            },
            &self.context.env,
        )?;
        copy_bundle(&built, &self.kept(release.name()), &self.context.env)
    }

    /// The update to install in the apps `installed`, and what its daemon says it is, known where
    /// this run builds the update from the checkout. A stable's apps (`stable`) are given an
    /// update of their own, a release's version and kept apart (`update-stable`), as Stable's
    /// channel takes no pre-release; the others the alpha after the newest of them (`update`).
    fn update(
        &self,
        installed: &[(Release, PathBuf)],
        stable: bool,
    ) -> Result<(PathBuf, Option<String>)> {
        let (root, env) = (&self.context.root, &self.context.env);
        let kept = if stable { "update-stable" } else { "update" };
        let mut daemon_version = None;
        let update = match (&self.options.to_app, self.take_kept(kept)) {
            (Some(named), _) => self.in_the_checkout(named),
            (None, Some(found)) => {
                if let Some(older) = cache::older_update(&found, root, env) {
                    talk(self.say, older);
                }
                found
            }
            (None, None) => {
                let versions = installed
                    .iter()
                    .map(|(_, app)| plist_value(app, "CFBundleShortVersionString"))
                    .collect::<Result<Vec<_>>>()?;
                let versions: Vec<&str> = versions.iter().map(String::as_str).collect();
                let own = source_version(root).map_err(|cause| Error::new(cause.to_string()))?;
                let version = if stable {
                    release_update_version(&own, &versions)?
                } else {
                    update_version(&own, &versions)?
                };
                daemon_version = Some(own);
                talk(
                    self.say,
                    format!("building the update from {} as {version}", root.display()),
                );
                cache::keep_update(root, &self.kept(kept), env, self.say, || {
                    build_app(
                        &Build {
                            checkout: root,
                            work: self.folder,
                            public_key: &self.key.public_key,
                            version: Some(&version),
                        },
                        env,
                    )
                })?
            }
        };
        Ok((update, daemon_version))
    }

    /// Every release's cases against its update, and 1 where one failed.
    fn cases(&self, legs: &[Leg]) -> i32 {
        let (root, env, options) = (&self.context.root, &self.context.env, self.options);
        let machines = options
            .machines
            .as_deref()
            .map_or_else(std::env::temp_dir, |path| self.in_the_checkout(path));
        let waits = Waits::new(options.timeout.unwrap_or(WAIT));
        let mut results = Vec::new();
        for Leg {
            release,
            app,
            update,
            daemon_version,
        } in legs
        {
            talk(
                self.say,
                format!("== the update from the {} release", release.name()),
            );
            let passed = match Inputs::load(&Given {
                from_app: app,
                release: *release,
                to_app: update,
                key: self.key,
                keep: options.keep,
                waits,
                machines: &machines,
                checkout: root,
                daemon_version: daemon_version.as_deref(),
                env,
            }) {
                Ok(inputs) => {
                    let tally = cases::run_cases(&inputs, &options.only, self.say);
                    talk(
                        self.say,
                        format!(
                            "{}: {} passed, {} failed, {} skipped",
                            release.name(),
                            tally.passed,
                            tally.failed,
                            tally.skipped
                        ),
                    );
                    tally.failed == 0
                }
                Err(cause) => {
                    talk(
                        self.say,
                        format!("the inputs are not what the update needs: {cause}"),
                    );
                    false
                }
            };
            results.push((*release, passed));
        }
        let said: Vec<String> = results
            .iter()
            .map(|(release, passed)| {
                format!(
                    "{}: {}",
                    release.name(),
                    if *passed { "passed" } else { "FAILED" }
                )
            })
            .collect();
        talk(self.say, said.join("; "));
        i32::from(!results.iter().all(|(_, passed)| *passed))
    }
}

/// What the smoke does in the run's `folder`, in the `cache` the builds are kept in.
fn smoke_in(
    context: &Context,
    options: &Options,
    releases: &[Release],
    cache: &Path,
    folder: &Path,
    say: &Say,
) -> Result<i32> {
    let key = generate_key(&context.root, &folder.join("keys"), &context.env)?;
    talk(
        say,
        format!(
            "this run's updater key is {}",
            key.public_key_file.display()
        ),
    );
    let run = Run {
        context,
        options,
        cache,
        folder,
        key: &key,
        say,
    };
    let mut installed = Vec::new();
    for release in releases {
        installed.push((*release, run.installed_of(*release)?));
    }
    for (release, app) in &installed {
        talk(
            say,
            format!("installed {} app: {}", release.name(), app.display()),
        );
    }
    // The alphas' update, then the stable's, each built only where a release of its kind runs.
    let mut updates = Vec::new();
    for stable in [false, true] {
        let group: Vec<(Release, PathBuf)> = installed
            .iter()
            .filter(|(release, _)| release.stable() == stable)
            .cloned()
            .collect();
        if group.is_empty() {
            continue;
        }
        let (update, daemon_version) = run.update(&group, stable)?;
        let label = if stable {
            "the stable's update"
        } else {
            "update"
        };
        talk(say, format!("{label}: {}", update.display()));
        updates.push((stable, update, daemon_version));
    }
    if options.build_only {
        return Ok(0);
    }
    let legs = installed
        .into_iter()
        .map(|(release, app)| {
            let (_, update, daemon_version) = updates
                .iter()
                .find(|(stable, _, _)| *stable == release.stable())
                .ok_or_else(|| {
                    Error::new(format!("no update for the {} release", release.name()))
                })?;
            Ok(Leg {
                release,
                app,
                update: update.clone(),
                daemon_version: daemon_version.clone(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(run.cases(&legs))
}

/// One installed release's run: its app and the update it is given.
struct Leg {
    release: Release,
    app: PathBuf,
    update: PathBuf,
    daemon_version: Option<String>,
}

#[cfg(test)]
mod tests;
