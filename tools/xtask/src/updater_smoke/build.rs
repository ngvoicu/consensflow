//! What the updater smoke builds: the installed apps (the bridge, the flip
//! release and 3.0.5, each exported from its release tag) and the update (this
//! checkout, which ships no Node), each with the run's public key, and the update
//! with the next version (a release's for stable builds, an alpha's for the others). All are given by the build's own override
//! (`tauri build --config`), a file in the run's folder: the product's
//! configuration (`tauri.conf.json`) is never written, and a build with no
//! override is the product's own.
//!
//! An old tag's tree is built the way that tag builds: with its own `npm run`
//! scripts and the npm packages its own locks name (the Tauri CLI among them),
//! installed into the export from npm's cache, not this tree's.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cf_base::env::Env;
use serde_json::{json, Value};

use super::bundle::{name_as_the_smokes, remove_all, under, IDENTITY};
use super::evidence::Kind;
use super::signing::{clean_env, tauri_bin};
use super::versions::flip_tag;
use super::{files, Error, Result};
use crate::process::{self, Invocation};

/// The release the installed app is, for a user who skips the flip: the first
/// whose installed check is the relaxed one (identity, version, `cli/bin/cf`,
/// the seal), which is what lets it take an update that ships no Node. Its
/// daemon is Node's, and its `cf setup` writes the launcher that names Node.
pub const BRIDGE_TAG: &str = "v3.0.0-alpha.81";

/// The release a Stable user is on before Stable's bridge (3.0.7, `app/feeds.json`): the last
/// stable, which reads `feed-stable` and takes the bridge from it. Its daemon is the native `cf`
/// and its `cf setup` the `cf`'s; it ships no Node, and its check of an update is the relaxed one
/// (identity, version, `cli/bin/cf`, the seal), with the live app's identity spelled `!=` as the
/// export rewrites it. Its ledger is at schema 19.
pub const STABLE_305_TAG: &str = "v3.0.5";
/// The last Stable before the removal of worktrees, on its own release branch.
pub const STABLE_307_TAG: &str = "v3.0.7";

/// The releases an app can be installed from, and what each is: the daemon its
/// app starts in a home that has not taken the way back, and whose `cf setup`
/// wrote the terminal's command (Node's, which names the bundled Node and its
/// `cf.mjs`, or the native `cf`'s, which names the `cf` and nothing else), and
/// whether it is a stable (3.0.5 or 3.0.7), whose channel takes no pre-release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    Bridge,
    Flip,
    Stable305,
    Stable307,
}

impl Release {
    /// Every release, as the table of them has them.
    pub const ALL: [Self; 4] = [Self::Bridge, Self::Flip, Self::Stable305, Self::Stable307];

    /// The name the options and the reports use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Bridge => "bridge",
            Self::Flip => "flip",
            Self::Stable305 => "3.0.5",
            Self::Stable307 => "3.0.7",
        }
    }

    /// The release a name names.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|release| release.name() == name)
    }

    /// The daemon its app starts in a home that has not taken the way back.
    pub fn daemon(self) -> Kind {
        match self {
            Self::Bridge => Kind::Node,
            Self::Flip | Self::Stable305 | Self::Stable307 => Kind::Native,
        }
    }

    /// Whether its app is a stable's, on Stable's channel, which takes a release and no
    /// pre-release: the update it is given is built as one ([`super::versions::release_update_version`]).
    pub fn stable(self) -> bool {
        matches!(self, Self::Stable305 | Self::Stable307)
    }

    /// Whose `cf setup` wrote the terminal's command.
    pub fn setup(self) -> Kind {
        self.daemon()
    }
}

/// The tags of the releases this checkout follows: those in its history, but not
/// the one at the commit checked out, which is this release if it is tagged.
pub fn earlier_releases(repo: &Path, env: &Env) -> Result<Vec<String>> {
    let git = |args: &[&str]| -> Result<Vec<String>> {
        let ran = process::capture(
            &Invocation::new("git", repo).args(args.iter().copied()),
            env,
        )?;
        ensure!(
            ran.code == 0,
            "git {} failed: {}",
            args.join(" "),
            ran.stderr.trim()
        );
        Ok(ran
            .stdout
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect())
    };
    let here: BTreeSet<String> = git(&["tag", "--points-at", "HEAD"])?.into_iter().collect();
    Ok(git(&["tag", "--merged", "HEAD", "--list", "v*"])?
        .into_iter()
        .filter(|tag| !here.contains(tag))
        .collect())
}

/// The tag of the flip release in this checkout's history: the newest release after the bridge.
pub fn flip_release(repo: &Path, env: &Env) -> Result<String> {
    let tags = earlier_releases(repo, env)?;
    let tags: Vec<&str> = tags.iter().map(String::as_str).collect();
    flip_tag(&tags, BRIDGE_TAG).map(str::to_string)
}

/// Where a build leaves its bundle: the workspace's one build folder.
pub fn built_app(checkout: &Path) -> PathBuf {
    under(
        checkout,
        &[
            "app",
            "src-tauri",
            "target",
            "release",
            "bundle",
            "macos",
            "ConsensFlow.app",
        ],
    )
}

/// The override a build is given: the run's public key, and the version where the build is the update.
pub fn override_config(public_key: &str, version: Option<&str>) -> Value {
    let mut config = json!({
        "identifier": IDENTITY,
        "plugins": { "updater": { "pubkey": public_key } }
    });
    if let (Some(version), Some(config)) = (version, config.as_object_mut()) {
        config.insert("version".into(), json!(version));
    }
    config
}

/// The app's executable holds the run's public key and not the product's: the
/// override reached the build, and an update signed by the run's key is one that
/// the app, as built, could take. (The product's public key is in its
/// configuration, which is the one thing of its key this reads.)
pub fn assert_built_with(app: &Path, public_key: &str, product_key: &str, label: &str) -> Result {
    let executable = under(app, &["Contents", "MacOS", "app"]);
    let bytes = fs::read(&executable).map_err(files("read", &executable))?;
    let holds = |key: &str| memchr::memmem::find(&bytes, key.as_bytes()).is_some();
    ensure!(
        holds(public_key),
        "{label} was not built with this run's updater key"
    );
    ensure!(
        !holds(product_key),
        "{label} carries the product's updater key"
    );
    Ok(())
}

/// The updater key the product's configuration carries: public, and the one a build must not keep.
pub fn product_key_of(checkout: &Path) -> Result<String> {
    let file = under(checkout, &["app", "src-tauri", "tauri.conf.json"]);
    let text = fs::read_to_string(&file).map_err(files("read", &file))?;
    let config: Value = serde_json::from_str(&text)
        .map_err(|cause| Error::new(format!("could not read {}: {cause}", file.display())))?;
    config
        .pointer("/plugins/updater/pubkey")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| Error::new(format!("{} names no updater key", file.display())))
}

/// An app to build.
pub struct Build<'a> {
    /// The tree it is built in.
    pub checkout: &'a Path,
    /// The run's folder, where the override is written.
    pub work: &'a Path,
    pub public_key: &'a str,
    /// The version the build is given, where it is the update.
    pub version: Option<&'a str>,
}

/// Runs `invocation` with the terminal as its output, and refuses a status other than 0.
fn ran(invocation: &Invocation, env: &Env) -> Result {
    match process::run(invocation, env)? {
        0 => Ok(()),
        status => Err(Error::new(format!(
            "{} ended with status {status}",
            invocation.display()
        ))),
    }
}

/// Builds the app of `checkout` as `npm --prefix app run build` does (the page's
/// bundle, the bundled `cf` and, in a checkout of the releases that ship it,
/// Node and the CLI staged, then Tauri), with the override in `work`, and
/// returns the bundle it left. The signing is ad hoc, as the product's
/// configuration has it (`signingIdentity: "-"`), and nothing in the environment
/// can say otherwise.
pub fn build_app(build: &Build, env: &Env) -> Result<PathBuf> {
    let check = under(build.checkout, &UPDATE_CHECK);
    ensure!(
        !fs::read_to_string(&check).is_ok_and(|text| text.contains(LIVE_IDENTITY_CHECK)),
        "{} checks for the live app's identity, and an app built from it would take no update \
         of the smoke's ({IDENTITY}): name no checkout of that release, and the smoke exports it \
         from its tag to check for its own",
        check.display()
    );
    let app = build.checkout.join("app");
    let env = clean_env(env);
    ran(
        &Invocation::new("npm", &app).args(["run", "bundle:ui"]),
        &env,
    )?;
    ran(
        &Invocation::new("npm", &app).args(["run", "prepare-sidecar"]),
        &env,
    )?;
    fs::create_dir_all(build.work).map_err(files("make", build.work))?;
    let override_file = build
        .work
        .join(format!("tauri-{}.json", build.version.unwrap_or("as-is")));
    let config = override_config(build.public_key, build.version);
    // serde_json's pretty form is JSON.stringify's with two spaces.
    let text = serde_json::to_string_pretty(&config)
        .map_err(|cause| Error::new(format!("could not write the override: {cause}")))?;
    fs::write(&override_file, format!("{text}\n")).map_err(files("write", &override_file))?;
    let tauri = Invocation::new(tauri_bin(build.checkout), &app)
        .args(["build", "--bundles", "app", "--config"])
        .arg(&override_file);
    ran(&tauri, &env)?;
    let built = built_app(build.checkout);
    assert_built_with(
        &built,
        build.public_key,
        &product_key_of(build.checkout)?,
        &format!("the app built from {}", build.checkout.display()),
    )?;
    name_as_the_smokes(&built, &env)?;
    Ok(built)
}

/// The mark an export leaves: the tag it was made from, the commit that tag named then, and
/// the identity its update's check was made to take.
const MARK: &str = ".exported-from";

/// Where a release checks the identity of the installed app and of its update.
const UPDATE_CHECK: [&str; 4] = ["app", "src-tauri", "src", "update_install.rs"];

/// How a release checks that identity: word for word, the live app's.
const LIVE_IDENTITY_CHECK: &str = "!= \"dev.ngvoicu.consensflow\"";

/// The check of the export of a release: the smoke's identity where the release names
/// the live app's (the releases before the app took its own identity from its build).
/// Nothing else of the release is changed, and a release that still names the live app's
/// identity outside its tests once that is done is refused, the line named.
fn check_for_the_smokes_identity(into: &Path) -> Result {
    let check = under(into, &UPDATE_CHECK);
    let Ok(text) = fs::read_to_string(&check) else {
        return Ok(());
    };
    let smoke = format!("!= \"{IDENTITY}\"");
    let patched = text.replace(LIVE_IDENTITY_CHECK, &smoke);
    // What its tests say is their own: the check is what comes before them.
    let checked = patched.split("#[cfg(test)]").next().unwrap_or_default();
    let release = format!("\"{}\"", cf_base::bundle::RELEASE);
    if let Some((at, line)) = checked
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains(&release))
    {
        return Err(Error::new(format!(
            "{}:{}: the release still names the live app's identity where the export rewrites \
             its check ({}), and its app would take no update of the smoke's: rewrite this \
             spelling of it too",
            check.display(),
            at + 1,
            line.trim()
        )));
    }
    fs::write(&check, patched).map_err(files("write", &check))
}

/// What a build offline cannot fetch, and the checkout it is built in is given
/// from `repo`: the Node and console-host downloads (the releases that ship Node
/// fetch them), which are the same whichever release asks.
const SHARED: [&[&str]; 1] = [&["app", ".cache"]];

/// The folders of a release whose npm packages its build runs: each that has a
/// lock is given the packages it names, by `npm ci --offline`.
const LOCKED: [&[&str]; 2] = [&[], &["app"]];

/// This machine as npm's locks name a platform: its `os` (`darwin`, `win32`, `linux`) and its
/// `cpu` (`arm64`, `x64`).
pub fn npm_platform() -> (&'static str, &'static str) {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    };
    let cpu = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        "x86" => "ia32",
        other => other,
    };
    (os, cpu)
}

/// The checkout of a release, exported from its tag (or any commit) into `into`
/// (once: a tag does not change), given the download cache of `repo` and the npm
/// packages of its own locks to build from.
pub fn export_release(repo: &Path, into: &Path, tag: &str, env: &Env) -> Result<PathBuf> {
    // The commit the tag names now: a tag moved since the export was made makes it again.
    let named = process::capture(
        &Invocation::new("git", repo)
            .args(["rev-parse", "--verify"])
            .arg(format!("{tag}^{{commit}}")),
        env,
    )?;
    let commit = named.stdout.trim();
    if named.code != 0 || commit.is_empty() {
        let said = match named.stderr.trim() {
            "" => format!("git rev-parse ended with status {}", named.code),
            said => said.to_string(),
        };
        return Err(Error::new(format!(
            "the release {tag} is not in this repository (git fetch --tags): {said}"
        )));
    }
    let marked = format!("{tag} {commit} {IDENTITY}");
    let mark = into.join(MARK);
    if fs::read_to_string(&mark).is_ok_and(|text| text.trim() == marked)
        && has_its_own_packages(into)
    {
        return Ok(into.to_path_buf());
    }
    remove_all(into)?;
    fs::create_dir_all(into).map_err(files("make", into))?;
    let archive = PathBuf::from(format!("{}.tar", into.display()));
    let exported = Invocation::new("git", repo)
        .args(["archive", "--format=tar", "--output"])
        .arg(&archive)
        .arg(commit);
    let exported = process::capture(&exported, env)?;
    if exported.code != 0 {
        let said = exported.stderr.trim();
        let said = if said.is_empty() {
            format!("git archive ended with status {}", exported.code)
        } else {
            said.to_string()
        };
        return Err(Error::new(format!(
            "the release {tag} is not in this repository (git fetch --tags): {said}"
        )));
    }
    let unpacked = process::capture(
        &Invocation::new("/usr/bin/tar", Path::new("."))
            .arg("-xf")
            .arg(&archive)
            .arg("-C")
            .arg(into),
        env,
    )?;
    ensure!(
        unpacked.code == 0,
        "/usr/bin/tar -xf {} -C {} failed: {}",
        archive.display(),
        into.display(),
        unpacked.stderr.trim()
    );
    remove_all(&archive)?;
    check_for_the_smokes_identity(into)?;
    // A second root configuration inside the checkout would stop its linter from running.
    remove_all(&into.join("biome.json"))?;
    for shared in SHARED {
        let from = under(repo, shared);
        // What is not there to give is left out: a build says so, and the export does not.
        if from.exists() {
            let target = fs::canonicalize(&from).map_err(files("find", &from))?;
            let link = under(into, shared);
            link_dir(&target, &link).map_err(files("link", &link))?;
        }
    }
    // The release is built with the npm packages it shipped with, the Tauri CLI among them, as its
    // own locks name them, from npm's cache: this repository's may be another Tauri's, whose CLI
    // refuses the release's crates, or build an app no user has (T-930). An export it fails in is
    // left unmarked, and made again by the next run.
    for locked in LOCKED {
        let folder = under(into, locked);
        if folder.join("package-lock.json").is_file() {
            ran(
                &Invocation::new("npm", &folder).args(["ci", "--offline"]),
                env,
            )
            .map_err(|cause| {
                Error::new(format!(
                    "the npm packages of the release {tag} are not all in npm's cache ({cause}): \
                     `npm ci` in {} online once puts them there",
                    folder.display()
                ))
            })?;
            // `npm ci --offline` skips an optional package its cache lacks and ends well; the
            // Tauri CLI's native package is optional in every lock (T-941).
            let missing = missing_for_this_platform(&folder)?;
            ensure!(
                missing.is_empty(),
                "the npm packages of the release {tag} for this machine are not in npm's cache, \
                 and `npm ci --offline` left them out as optional: {}: `npm ci` in {} online once \
                 puts them there",
                missing.join(", "),
                folder.display()
            );
        }
    }
    // The release's own Tauri CLI runs, or nothing of the release is built with it.
    if under(into, &["app", "package-lock.json"]).is_file() {
        let cli = Invocation::new(tauri_bin(into), into.join("app")).arg("--version");
        let said = match process::capture(&cli, env) {
            Ok(ran) if ran.code == 0 => None,
            Ok(ran) => Some(format!("{} {}", ran.stderr.trim(), ran.stdout.trim())),
            Err(cause) => Some(cause.to_string()),
        };
        if let Some(said) = said {
            return Err(Error::new(format!(
                "the Tauri CLI of the release {tag} does not run ({}): {}",
                said.trim(),
                into.display()
            )));
        }
    }
    fs::write(&mark, format!("{marked}\n")).map_err(files("write", &mark))?;
    Ok(into.to_path_buf())
}

/// Whether each folder of the export at `into` that has a lock has packages of its own: a
/// folder, neither gone nor a link (as the smoke made them before T-930).
fn has_its_own_packages(into: &Path) -> bool {
    LOCKED.iter().all(|locked| {
        let folder = under(into, locked);
        !folder.join("package-lock.json").is_file()
            || fs::symlink_metadata(folder.join("node_modules")).is_ok_and(|meta| meta.is_dir())
    })
}

/// The packages of a platform (those whose lock entry names an `os` or a `cpu`) that the lock in
/// `folder` names for this machine and its `node_modules` holds not: what `npm ci --offline`
/// leaves out without a word, being optional, when npm's cache lacks them.
fn missing_for_this_platform(folder: &Path) -> Result<Vec<String>> {
    let file = folder.join("package-lock.json");
    let text = fs::read_to_string(&file).map_err(files("read", &file))?;
    let lock: Value = serde_json::from_str(&text)
        .map_err(|cause| Error::new(format!("{} is no lock: {cause}", file.display())))?;
    let (os, cpu) = npm_platform();
    let mut missing = Vec::new();
    for (path, package) in lock
        .get("packages")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let Some((_, name)) = path.rsplit_once("node_modules/") else {
            continue;
        };
        let names_a_platform = package.get("os").is_some() || package.get("cpu").is_some();
        if package.get("optional") == Some(&Value::Bool(true))
            && names_a_platform
            && for_this(package.get("os"), os)
            && for_this(package.get("cpu"), cpu)
            && !folder.join(path).exists()
        {
            missing.push(name.to_string());
        }
    }
    Ok(missing)
}

/// Whether a lock entry's `os` or `cpu` list takes `value`: no list takes every one, `!x`
/// refuses x, and a list of names takes those.
fn for_this(list: Option<&Value>, value: &str) -> bool {
    let words: Vec<&str> = list
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if words
        .iter()
        .any(|word| word.strip_prefix('!') == Some(value))
    {
        return false;
    }
    let named: Vec<&&str> = words.iter().filter(|word| !word.starts_with('!')).collect();
    named.is_empty() || named.iter().any(|word| **word == value)
}

/// A link at `link` to the folder `target`.
#[cfg(unix)]
fn link_dir(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// A link at `link` to the folder `target`.
#[cfg(windows)]
fn link_dir(target: &Path, link: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_dir(target, link)
}

#[cfg(test)]
mod tests;
