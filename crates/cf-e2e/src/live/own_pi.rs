//! The live kit's own Pi (K4, `live-kit-pi-of-its-own.md` sections 1 and 2): a published Pi the
//! kit installs into a root the run made, checks byte by byte, and starts by its own launcher. It
//! is the only Pi a run starts: for the version, the model list, every window. A run never starts
//! the account's own Pi, so nothing locks or cleans the account's install, and no folder Pi reads
//! from lies above a folder of the run's.
//!
//! **The pin** (`crates/cf-e2e/pi/pin`): the newest published Pi the offline proof passed on,
//! as Pi's release service gives it (`release.json`, `package.json`, `package-lock.json`,
//! unchanged), with `proved` (the platforms the proof passed on) and `catalog.json` (the providers
//! and models of its packaged catalog, which is all a kit run may name). `crates/cf-e2e/pi/before`
//! is the version before it, which the proof runs on too.
//!
//! **The install**, nothing of Pi's code run before its last step:
//!
//! 1. the lock is made whole: a copy of it in `<Pi root>/program`, with the sha512 the release
//!    file gives put into each of the eight family entries it installs, matched by name, version
//!    and the exact tarball address ([`whole_lock`]);
//! 2. every entry is covered, or the run stops;
//! 3. `npm ci` on that copy, through the npm door ([`crate::door::npm`]), npm's state the run's;
//! 4. every link in `program` leads inside `program`;
//! 5. the launcher `<Pi root>/bin/pi` is written and its three files registered by identity (the
//!    launcher, Pi's script, Node), and it is asked `--version` once, in a ground, and must say the
//!    pin's version.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use serde_json::Value;

use super::ground::{Ground, Root};
use super::pi_said::{PiSaid, Registered, Step};
use crate::process::Run;
use crate::Result;

/// A Pi release as the kit holds it.
#[derive(Debug, Clone)]
pub struct Pin {
    /// Its version, as its release file says it.
    pub version: String,
    /// The release file.
    pub release: String,
    /// The lock root's `package.json`.
    pub package: String,
    /// The lock, as published.
    pub lock: String,
    /// The platforms the proof passed on (`macos`, `linux`, `windows`).
    pub proved: Vec<String>,
    /// The packaged catalog: each provider with its models.
    pub catalog: Catalog,
}

/// The providers and models of a pinned Pi's packaged catalog.
#[derive(Debug, Clone, Default)]
pub struct Catalog(Vec<(&'static str, Vec<&'static str>)>);

impl Catalog {
    /// The catalog `text` (`catalog.json`) holds.
    pub fn of(text: &str) -> Catalog {
        let table: Value = serde_json::from_str(text).unwrap_or(Value::Null);
        let leak = |text: &str| -> &'static str { Box::leak(text.to_owned().into_boxed_str()) };
        Catalog(
            table
                .as_object()
                .map(|table| {
                    table
                        .iter()
                        .map(|(provider, models)| {
                            (
                                leak(provider),
                                models
                                    .as_array()
                                    .map(|models| {
                                        models.iter().filter_map(Value::as_str).map(leak).collect()
                                    })
                                    .unwrap_or_default(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
        )
    }

    /// The catalog's own spelling of `provider`, where it has it.
    pub fn provider(&self, provider: &str) -> Option<&'static str> {
        self.0
            .iter()
            .find(|(name, _)| *name == provider)
            .map(|(name, _)| *name)
    }

    /// The catalog's own spelling of `model` (`provider/id`), where it lists it.
    pub fn model(&self, model: &str) -> Option<&'static str> {
        let (provider, id) = model.split_once('/')?;
        self.0
            .iter()
            .find(|(name, _)| *name == provider)?
            .1
            .iter()
            .find(|listed| **listed == id)
            .copied()
    }

    /// Every provider of the catalog.
    pub fn providers(&self) -> Vec<&'static str> {
        self.0.iter().map(|(name, _)| *name).collect()
    }
}

/// The platform this is, as `proved` names it.
pub const fn platform() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// The platform this is, as a sentence says it.
const fn platform_said() -> &'static str {
    if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    }
}

impl Pin {
    /// A pin of these files.
    pub fn of(release: &str, package: &str, lock: &str, proved: &str, catalog: &str) -> Pin {
        let version = serde_json::from_str::<Value>(release)
            .ok()
            .and_then(|release| release["version"].as_str().map(str::to_owned))
            .unwrap_or_default();
        Pin {
            version,
            release: release.to_owned(),
            package: package.to_owned(),
            lock: lock.to_owned(),
            proved: proved
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
                .map(str::to_owned)
                .collect(),
            catalog: Catalog::of(catalog),
        }
    }

    /// Whether this platform is one the proof passed on for this version.
    pub fn proved_here(&self) -> std::result::Result<(), PiSaid> {
        if self.proved.iter().any(|named| named == platform()) {
            Ok(())
        } else {
            Err(PiSaid::NotProvedHere {
                pin: self.version.clone(),
                platform: platform_said(),
            })
        }
    }

    /// Whether this pin may run in a release's check (`release_check`): only where the release
    /// service said `newest` is this pin's version.
    pub fn current(
        &self,
        release_check: bool,
        newest: Option<&str>,
    ) -> std::result::Result<(), PiSaid> {
        if release_check && newest != Some(self.version.as_str()) {
            return Err(PiSaid::PinBehind {
                pin: self.version.clone(),
            });
        }
        Ok(())
    }

    /// The version `asked` (`--pi`), held to this pin: `newest` is the pin where the release
    /// service says the pin is the newest, and any other word must be the pin's version.
    pub fn asked(
        &self,
        asked: Option<&str>,
        newest: Option<&str>,
    ) -> std::result::Result<(), PiSaid> {
        match asked {
            None => Ok(()),
            Some(word) if word == self.version => Ok(()),
            Some("newest") if newest == Some(self.version.as_str()) => Ok(()),
            Some(_) => Err(PiSaid::NotThePin {
                pin: self.version.clone(),
            }),
        }
    }
}

/// The kit's pin.
pub fn pin() -> &'static Pin {
    static PIN: OnceLock<Pin> = OnceLock::new();
    PIN.get_or_init(|| {
        Pin::of(
            include_str!("../../pi/pin/release.json"),
            include_str!("../../pi/pin/package.json"),
            include_str!("../../pi/pin/package-lock.json"),
            include_str!("../../pi/pin/proved"),
            include_str!("../../pi/pin/catalog.json"),
        )
    })
}

/// The version before the pin, which the offline proof runs on too.
pub fn before() -> &'static Pin {
    static BEFORE: OnceLock<Pin> = OnceLock::new();
    BEFORE.get_or_init(|| {
        Pin::of(
            include_str!("../../pi/before/release.json"),
            include_str!("../../pi/before/package.json"),
            include_str!("../../pi/before/package-lock.json"),
            "",
            include_str!("../../pi/pin/catalog.json"),
        )
    })
}

/// The newest Pi Pi's release service publishes (`https://pi.dev/api/installer/releases/latest`),
/// where it answers within a few seconds: a version, read from its answer and nothing else asked or
/// sent. None where it does not answer.
pub fn newest_published() -> Option<String> {
    let path = crate::process::own_var("PATH").unwrap_or_default();
    let curl = crate::process::first_on_path("curl", &path, ".EXE")?;
    let ran = Run::new(curl)
        .args([
            "-fsS",
            "--max-time",
            "5",
            "https://pi.dev/api/installer/releases/latest",
        ])
        .closed_input()
        .run()
        .ok()?;
    if ran.code != Some(0) {
        return None;
    }
    let version = serde_json::from_str::<Value>(&ran.stdout).ok()?["version"]
        .as_str()?
        .to_owned();
    // A version is digits and dots alone: anything else is not said.
    at_least(&version, "0.0.0").then_some(version)
}

/// The scope of Pi's own family of packages.
const FAMILY: &str = "@earendil-works/";

/// The lock `lock` made whole with the hashes of `release`: each family entry (a package of
/// `@earendil-works/`) is given the sha512 the release names for that package, matched by name,
/// version and the exact tarball address; a family entry the release does not name, or any entry
/// left with no hash, refuses the install.
pub fn whole_lock(release: &str, lock: &str, pin: &str) -> std::result::Result<String, PiSaid> {
    let broken = || PiSaid::StepFailed {
        pin: pin.to_owned(),
        step: Step::Lock,
    };
    let release: Value = serde_json::from_str(release).map_err(|_| broken())?;
    let mut lock: Value = serde_json::from_str(lock).map_err(|_| broken())?;
    let published = release["packages"].as_array().ok_or_else(broken)?;
    let packages = lock["packages"].as_object_mut().ok_or_else(broken)?;
    let mut strangers = 0;
    for (place, entry) in packages.iter_mut() {
        let name = place.rsplit("node_modules/").next().unwrap_or_default();
        if place.is_empty() || !name.starts_with(FAMILY) {
            continue;
        }
        let found = published.iter().find(|package| {
            package["name"] == name
                && package["version"] == entry["version"]
                && package["tarball"] == entry["resolved"]
        });
        match found.and_then(|package| package["integrity"].as_str()) {
            Some(integrity) if integrity.starts_with("sha512-") => {
                entry["integrity"] = Value::from(integrity);
            }
            _ => strangers += 1,
        }
    }
    if strangers > 0 {
        return Err(PiSaid::FamilyNotInRelease {
            pin: pin.to_owned(),
            count: strangers,
        });
    }
    let uncovered = packages
        .iter()
        .filter(|(place, entry)| {
            !place.is_empty()
                && !entry["integrity"]
                    .as_str()
                    .is_some_and(|integrity| integrity.starts_with("sha512-"))
        })
        .count();
    if uncovered > 0 {
        return Err(PiSaid::Uncovered {
            pin: pin.to_owned(),
            count: uncovered,
        });
    }
    serde_json::to_string_pretty(&lock).map_err(|_| broken())
}

/// Node and npm as the run found them once, by their real files.
#[derive(Debug, Clone)]
pub struct Tools {
    /// Node's real file.
    pub node: PathBuf,
    /// npm's script (`npm-cli.js`), its real file.
    pub npm_cli: PathBuf,
}

impl Tools {
    /// Node and npm on the search path of the run's first process (`path`), resolved to their real
    /// files; Node no older than `engines` (the lock's `engines.node`, `>=22.19.0`). No `pi` is
    /// looked for.
    pub fn found(path: &str, engines: &str, pin: &str) -> std::result::Result<Tools, PiSaid> {
        Self::found_outside(path, engines, pin, &crate::live::machine::pi_places())
    }

    /// [`Tools::found`], with the owner's Pi's places `pi`, none of which is looked at.
    pub fn found_outside(
        path: &str,
        engines: &str,
        pin: &str,
        pi: &[PathBuf],
    ) -> std::result::Result<Tools, PiSaid> {
        let extensions = ".COM;.EXE;.BAT;.CMD";
        let find = |program: &'static str| -> std::result::Result<PathBuf, PiSaid> {
            crate::live::machine::find_outside(program, path, Some(extensions), pi)
                .and_then(|found| crate::door::reads::canonicalize(found).ok())
                .ok_or(PiSaid::NoProgram { program })
        };
        let node = find("node")?;
        let npm_cli = find("npm")?;
        let ran = Run::new(&node)
            .arg("--version")
            .closed_input()
            .run()
            .map_err(|_| PiSaid::NoProgram { program: "node" })?;
        let said = ran.stdout.trim().trim_start_matches('v').to_owned();
        if !at_least(&said, engines.trim_start_matches(">=").trim()) {
            return Err(PiSaid::NodeTooOld {
                pin: pin.to_owned(),
            });
        }
        Ok(Tools { node, npm_cli })
    }
}

/// Whether the version `said` (`26.13.1`) is no older than `least` (`22.19.0`).
pub fn at_least(said: &str, least: &str) -> bool {
    let parts = |text: &str| -> Option<Vec<u64>> {
        text.split('.')
            .map(|part| part.parse::<u64>().ok())
            .collect::<Option<Vec<u64>>>()
            .filter(|parts| parts.len() == 3)
    };
    match (parts(said), parts(least)) {
        (Some(said), Some(least)) => said >= least,
        _ => false,
    }
}

/// A registered file: where it is, what it is, and its bytes' hash where it is small.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    path: PathBuf,
    identity: String,
    size: u64,
    modified: Option<std::time::SystemTime>,
    hash: Option<[u8; 32]>,
}

impl Mark {
    /// The mark of the file at `path`, resolved: its hash read where `hashed`.
    pub fn of(path: &Path, hashed: bool) -> std::io::Result<Mark> {
        let real = crate::door::reads::canonicalize(path)?;
        let meta = crate::door::reads::metadata(&real)?;
        if !meta.is_file() {
            return Err(std::io::Error::other("no file"));
        }
        let hash = if hashed {
            use sha2::Digest as _;
            Some(sha2::Sha256::digest(crate::door::reads::read(&real)?).into())
        } else {
            None
        };
        Ok(Mark {
            identity: crate::door::identity::of_path(&real)?,
            size: meta.len(),
            modified: meta.modified().ok(),
            path: real,
            hash,
        })
    }

    /// Whether the file is still the one registered.
    pub fn holds(&self) -> bool {
        Mark::of(&self.path, self.hash.is_some()).is_ok_and(|now| now == *self)
    }

    /// The registered file's real path.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// The run's Pi: its root, its launcher and the three registered files.
pub struct OwnPi {
    version: String,
    root: Root,
    launcher: PathBuf,
    marks: [(Registered, Mark); 3],
    catalog: Catalog,
}

impl std::fmt::Debug for OwnPi {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("OwnPi")
            .field("version", &self.version)
            .field("launcher", &self.launcher)
            .finish_non_exhaustive()
    }
}

/// The words the launcher ends with 64 on, before any Pi code: a kit run uses the pinned Pi's
/// packaged catalog, and Pi's self-update starts whatever `pi` the search path gives.
pub const REFUSED_FIRST_WORDS: [&str; 4] = ["update", "install", "remove", "uninstall"];

/// The launcher's text: the checked Node by its whole path on the checked script by its whole path,
/// with the words it was given; code 64 and no output for a first word of
/// [`REFUSED_FIRST_WORDS`].
pub fn launcher_text(node: &Path, script: &Path) -> Option<String> {
    let quoted = |path: &Path| -> Option<String> {
        let text = path.to_str()?;
        (!text.contains('\'') && !text.contains('\n')).then(|| format!("'{text}'"))
    };
    Some(format!(
        "#!/bin/sh\n# The live kit's launcher of its own Pi: it starts nothing on these words.\ncase \"$1\" in {}) exit 64 ;; esac\nexec {} {} \"$@\"\n",
        REFUSED_FIRST_WORDS.join("|"),
        quoted(node)?,
        quoted(script)?
    ))
}

/// Every run's Pi this process registered, by its launcher's real path: what a window's gate and
/// the path rule hold a `pi` to.
static REGISTERED: Mutex<Vec<(PathBuf, std::sync::Weak<OwnPi>)>> = Mutex::new(Vec::new());

fn register(own: &Arc<OwnPi>) {
    let mut held = REGISTERED.lock().unwrap_or_else(PoisonError::into_inner);
    held.retain(|(_, weak)| weak.strong_count() > 0);
    held.push((own.marks[0].1.path.clone(), Arc::downgrade(own)));
}

/// The run's Pi whose launcher `program` resolves to, where one is registered.
pub fn registered(program: &Path) -> Option<Arc<OwnPi>> {
    let real = crate::door::reads::canonicalize(program).ok()?;
    REGISTERED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|(launcher, _)| *launcher == real)
        .and_then(|(_, weak)| weak.upgrade())
}

/// Whether `file` holds the bytes of a registered launcher or Pi script, under any name: a
/// renamed copy of either is Pi. Only a file of a registered one's size is read.
pub fn is_a_copy(file: &Path) -> bool {
    let marks: Vec<Mark> = REGISTERED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter_map(|(_, weak)| weak.upgrade())
        .flat_map(|own| {
            own.marks
                .iter()
                .filter(|(which, _)| *which != Registered::Node)
                .map(|(_, mark)| mark.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    let Ok(meta) = crate::door::reads::metadata(file) else {
        return false;
    };
    if !meta.is_file() || !marks.iter().any(|mark| mark.size == meta.len()) {
        return false;
    }
    let Ok(bytes) = crate::door::reads::read(file) else {
        return false;
    };
    use sha2::Digest as _;
    let hash: [u8; 32] = sha2::Sha256::digest(&bytes).into();
    marks.iter().any(|mark| mark.hash == Some(hash))
}

impl OwnPi {
    /// Installs `pin` into `root` (steps 1 to 5), with Node and npm `tools`.
    pub fn install(pin: &Pin, root: Root, tools: &Tools) -> Result<Arc<OwnPi>> {
        let step = |step| PiSaid::StepFailed {
            pin: pin.version.clone(),
            step,
        };
        let program = root.folder("program").map_err(|_| step(Step::Lock))?;
        let whole = whole_lock(&pin.release, &pin.lock, &pin.version)?;
        for (name, text) in [
            ("release.json", pin.release.as_str()),
            ("package.json", pin.package.as_str()),
            ("package-lock.json", whole.as_str()),
        ] {
            crate::door::write(program.join(name), text).map_err(|_| step(Step::Lock))?;
        }
        let npm = root.folder("npm").map_err(|_| step(Step::Install))?;
        let state = crate::door::npm::State::made_in(&npm).map_err(|_| step(Step::Install))?;
        let installed =
            match crate::door::npm::install(&tools.node, &tools.npm_cli, &program, &state) {
                Ok(installed) => installed,
                Err(failed) => {
                    super::pi_kept::keep("install", &[("npm", &failed.to_string())]);
                    return Err(step(Step::Install).into());
                }
            };
        if installed.code != Some(0) {
            // What npm said, masked, in the run's report folder: the root goes with the run.
            super::pi_kept::keep(
                "install",
                &[(
                    "npm",
                    &super::pi_kept::ended(installed.code, &installed.stdout, &installed.stderr),
                )],
            );
            return Err(PiSaid::NpmEnded {
                pin: pin.version.clone(),
                code: installed.code,
            }
            .into());
        }
        let outside = links_leading_out(&program);
        if outside > 0 {
            return Err(PiSaid::LinksLeadOut {
                pin: pin.version.clone(),
                count: outside,
            }
            .into());
        }
        let script =
            program.join("node_modules/@earendil-works/pi-coding-agent/dist/bundle/cli.js");
        let own = Self::with_launcher(pin, root, &tools.node, &script)?;
        Self::say_its_version(&own)?;
        Ok(own)
    }

    /// A run's Pi whose launcher starts `node` on `script`, written and registered in `root`'s
    /// `bin`: [`OwnPi::install`]'s last step, and a routing test's recording program (`node` the
    /// shell, `script` a recording script of the test's).
    pub fn with_launcher(pin: &Pin, root: Root, node: &Path, script: &Path) -> Result<Arc<OwnPi>> {
        let failed = || PiSaid::StepFailed {
            pin: pin.version.clone(),
            step: Step::Verify,
        };
        let text = launcher_text(node, script).ok_or_else(failed)?;
        // The folders every start of the run's Pi is given: its home, its agent folder and its
        // sessions, its temp folder, and the ground it runs in.
        for folder in [
            "home",
            "agent/sessions",
            "agent/extensions",
            "tmp",
            "ground",
        ] {
            root.folder(folder).map_err(|_| failed())?;
        }
        let bin = root.folder("bin").map_err(|_| failed())?;
        let launcher = bin.join("pi");
        crate::door::write_executable(&launcher, text).map_err(|_| failed())?;
        let mark = |path: &Path, hashed| Mark::of(path, hashed).map_err(|_| failed());
        let marks = [
            (Registered::Launcher, mark(&launcher, true)?),
            (Registered::Script, mark(script, true)?),
            (Registered::Node, mark(node, false)?),
        ];
        let own = Arc::new(OwnPi {
            version: pin.version.clone(),
            root,
            launcher,
            marks,
            catalog: pin.catalog.clone(),
        });
        register(&own);
        Ok(own)
    }

    /// Step 5's question: the launcher asked `--version` once, in a ground, saying the pin's
    /// version.
    pub(crate) fn say_its_version(own: &Arc<OwnPi>) -> Result<()> {
        let ground = own.ground()?;
        let ran = Run::pi(own, &ground).arg("--version").run()?;
        let said = ran.stdout.lines().next().unwrap_or_default().trim();
        if ran.code != Some(0) || said != own.version {
            super::pi_kept::keep(
                "version",
                &[(
                    "pi",
                    &super::pi_kept::ended(ran.code, &ran.stdout, &ran.stderr),
                )],
            );
            return Err(PiSaid::VersionSaid {
                pin: own.version.clone(),
            }
            .into());
        }
        Ok(())
    }

    /// The version it is.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Its packaged catalog.
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// The root everything of it is below.
    pub fn root(&self) -> &Root {
        &self.root
    }

    /// The launcher, by its whole path.
    pub fn launcher(&self) -> &Path {
        &self.launcher
    }

    /// The folder the launcher is in: the only folder of Pi's on a search path.
    pub fn bin(&self) -> PathBuf {
        self.root.path().join("bin")
    }

    /// The search path a start that can look for Pi is given in a run that seats this Pi: its
    /// launcher's folder, then the system's fixed folders.
    pub fn search_path(&self) -> String {
        std::env::join_paths(
            std::iter::once(self.bin())
                .chain(crate::door::spawn::SYSTEM_FOLDERS.iter().map(PathBuf::from)),
        )
        .map(|joined| joined.to_string_lossy().into_owned())
        .unwrap_or_default()
    }

    /// `PI_CODING_AGENT_DIR`: the login's copy, `sessions`, `extensions`, and what Pi writes.
    pub fn agent(&self) -> Result<PathBuf> {
        self.root.folder("agent")
    }

    /// The ground every Pi process runs in: `<Pi root>/ground`, checked.
    pub fn ground(&self) -> Result<Ground> {
        let folder = self.root.folder("ground")?;
        self.root.ground(&folder)
    }

    /// Whether the three registered files are as they were registered: the first that is not.
    pub fn verify(&self) -> std::result::Result<(), PiSaid> {
        for (which, mark) in &self.marks {
            if !mark.holds() {
                return Err(PiSaid::Changed { which: *which });
            }
        }
        Ok(())
    }

    /// Whether `program` is this run's launcher, by its real path and its identity, with its
    /// script and Node as registered.
    pub fn is_its_launcher(&self, program: &Path) -> std::result::Result<(), PiSaid> {
        let real = crate::door::reads::canonicalize(program).map_err(|_| PiSaid::NotTheRunsPi)?;
        if real != self.marks[0].1.path {
            return Err(PiSaid::NotTheRunsPi);
        }
        self.verify()
    }
}

impl Drop for OwnPi {
    /// With `--keep`, the root stays for a person to look at, marked kept and with no copy of a
    /// login in it, and the run says where; else it goes with the last holder of the root.
    fn drop(&mut self) {
        if super::keep_requested() {
            match self.root.keep_without_logins() {
                Some(kept) => super::said(&format!(
                    "pi: --keep kept the run's Pi root, marked kept and without the login's copy, in {}",
                    kept.display()
                )),
                None => super::said(
                    "pi: --keep did not keep the run's Pi root: it could not be cleaned of a copy of the login and of every unmasked file, so it goes with the run",
                ),
            }
        }
    }
}

/// The kit's `pi` that only exits (code 127, no output), which a rig with no Pi seat puts first on
/// its search path wherever that path holds a folder of the machine's: the account's `pi` often
/// shares a folder with another harness (`~/.local/bin`, Node's folder). Registered: one that is
/// missing or changed refuses the start, and never lets a later `pi` stand in. It answers a look
/// and is never a seat.
#[derive(Debug, Clone)]
pub struct Sentinel {
    folder: PathBuf,
    mark: Mark,
}

/// The sentinel's file name and text.
const SENTINEL: (&str, &str) = if cfg!(windows) {
    ("pi.cmd", "@exit /b 127\r\n")
} else {
    (
        "pi",
        "#!/bin/sh\n# The live kit's pi that only exits: this rig seats no Pi.\nexit 127\n",
    )
};

impl Sentinel {
    /// The sentinel written in `folder`, a folder of the run's.
    pub fn written_in(folder: &Path) -> Result<Sentinel> {
        let file = folder.join(SENTINEL.0);
        crate::door::write_executable(&file, SENTINEL.1)?;
        let mark = Mark::of(&file, true).map_err(|_| {
            crate::Error::from(PiSaid::Path {
                at: super::pi_said::Starter::Daemon,
                why: super::pi_said::PathWhy::Sentinel,
            })
        })?;
        Ok(Sentinel {
            folder: folder.to_path_buf(),
            mark,
        })
    }

    /// The sentinel of a rig whose root is `root`, where the folders `folders` its case puts on the
    /// search path hold one of the machine's; none where they hold none.
    pub fn for_rig(root: &Path, folders: &[PathBuf]) -> Result<Option<Sentinel>> {
        if !folders.iter().any(|folder| is_machines(folder)) {
            return Ok(None);
        }
        Self::written_in(&root.join("no-pi")).map(Some)
    }

    /// The folder it is in, first on the search path.
    pub fn folder(&self) -> PathBuf {
        self.folder.clone()
    }

    /// Whether `found` is the sentinel, as registered.
    pub fn is(&self, found: &Path) -> bool {
        crate::door::reads::canonicalize(found).ok().as_deref() == Some(self.mark.path())
            && self.mark.holds()
    }
}

/// Whether `folder` is one of the system's fixed folders of programs, which hold no `pi`.
pub fn is_system_folder(folder: &Path) -> bool {
    if cfg!(windows) {
        let Some(root) = crate::process::own_var("SystemRoot") else {
            return false;
        };
        let root = PathBuf::from(root);
        let lower = |path: &Path| path.to_string_lossy().to_lowercase();
        return [
            root.join("System32"),
            root.clone(),
            root.join("System32").join("Wbem"),
            root.join("System32").join("WindowsPowerShell").join("v1.0"),
        ]
        .iter()
        .any(|system| lower(system) == lower(folder));
    }
    crate::door::spawn::SYSTEM_FOLDERS
        .iter()
        .any(|system| Path::new(system) == folder)
}

/// Whether `folder` is the machine's: neither the run's nor one of the system's fixed folders.
pub fn is_machines(folder: &Path) -> bool {
    !crate::door::is_made_or_below(folder) && !is_system_folder(folder)
}

/// Whether `folder` holds a program Pi is (any of its spellings, a link as itself).
fn holds_a_pi(folder: &Path) -> std::result::Result<bool, ()> {
    for name in ["pi", "pi.cmd", "pi.exe", "pi.bat", "pi.com", "pi.ps1"] {
        match crate::door::reads::symlink_metadata(folder.join(name)) {
            Ok(_) => return Ok(true),
            Err(failed) if failed.kind() == std::io::ErrorKind::NotFound => {}
            Err(failed) if failed.kind() == std::io::ErrorKind::NotADirectory => {}
            Err(_) => return Err(()),
        }
    }
    Ok(false)
}

/// The path rule (K4 section 2), of the final environment `env` of a start at `at` that can look
/// for Pi (the rig's daemon, the Admin daemon, the helper, its question): in a run that seats the
/// run's Pi `own`, every folder of the search path is the run's or one of the system's fixed
/// folders, none but `<Pi root>/bin` holds a `pi`, its first `pi` is the launcher, and the tool
/// folders the product looks in after the path are the run's. With no Pi of the run's, a search
/// path that holds a folder of the machine's finds the kit's `sentinel` first, as registered.
pub fn path_holds<K: AsRef<str>, V: AsRef<str>>(
    env: &[(K, V)],
    own: Option<&OwnPi>,
    sentinel: Option<&Sentinel>,
    at: super::pi_said::Starter,
) -> std::result::Result<(), PiSaid> {
    use super::pi_said::PathWhy;
    let refused = |why| PiSaid::Path { at, why };
    let get = |wanted: &str| {
        env.iter()
            .rev()
            .find(|(name, _)| {
                if cfg!(windows) {
                    name.as_ref().eq_ignore_ascii_case(wanted)
                } else {
                    name.as_ref() == wanted
                }
            })
            .map(|(_, value)| value.as_ref().to_owned())
    };
    let path = get("PATH").unwrap_or_default();
    let folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
    let extensions = get("PATHEXT").unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_owned());
    let first = crate::process::first_on_path("pi", &path, &extensions);
    match own {
        Some(own) => {
            let bin = own.bin();
            for folder in &folders {
                let runs = crate::door::is_made_or_below(folder);
                if !runs && !is_system_folder(folder) {
                    return Err(refused(PathWhy::NotRuns));
                }
                if *folder != bin && holds_a_pi(folder).unwrap_or(true) {
                    return Err(refused(PathWhy::AnotherPi));
                }
            }
            if first.as_deref() != Some(own.launcher()) {
                return Err(refused(PathWhy::NotFirst));
            }
            own.verify()?;
            let tools = get("CONSENSFLOW_TOOL_FOLDERS").unwrap_or_default();
            let homes = crate::door::spawn::HOME_VARS
                .iter()
                .filter_map(|name| get(name))
                .chain(
                    std::env::split_paths(&tools)
                        .map(|folder| folder.to_string_lossy().into_owned()),
                )
                .filter(|value| !value.is_empty());
            for value in homes {
                if !crate::door::is_made_or_below(Path::new(&value)) {
                    return Err(refused(PathWhy::Homes));
                }
            }
            Ok(())
        }
        None => {
            if !folders.iter().any(|folder| is_machines(folder)) {
                return Ok(());
            }
            match (sentinel, first) {
                (Some(sentinel), Some(first)) if sentinel.is(&first) => Ok(()),
                _ => Err(refused(PathWhy::Sentinel)),
            }
        }
    }
}

/// The home of a rig that runs the run's Pi on a case's own home ([`super::machine::Installed::on_own_home`]):
/// no variable of its own, the run's Pi, and its ground for the project folders.
#[derive(Debug)]
pub struct OwnPiHome(pub Arc<OwnPi>);

impl crate::rig::HarnessHome for OwnPiHome {
    fn vars(&self) -> Result<Vec<(String, String)>> {
        Ok(Vec::new())
    }

    fn described(&self) -> String {
        format!("Pi {}, the kit's own", self.0.version())
    }

    fn project_home(&self) -> Result<Option<PathBuf>> {
        Ok(Some(self.0.ground()?.path().to_path_buf()))
    }

    fn own_pi(&self) -> Option<Arc<OwnPi>> {
        Some(Arc::clone(&self.0))
    }

    fn finish(&self) -> Result {
        Ok(())
    }
}

/// A lookup of where `pi` is for an environment: the product's own ([`found_by_the_product`]), or
/// a test's.
pub type Lookup<'a, K, V> = &'a dyn Fn(&[(K, V)]) -> Result<Option<PathBuf>>;

/// The product's own answer to where `pi` is for an environment: `harness-ask`'s `found`, which
/// asks `cf_harness::detect::harness_path` and starts, writes and asks nothing else.
pub fn found_by_the_product<K: AsRef<str>, V: AsRef<str>>(
    env: &[(K, V)],
) -> Result<Option<PathBuf>> {
    let env: serde_json::Map<String, Value> = env
        .iter()
        .map(|(name, value)| (name.as_ref().to_owned(), Value::from(value.as_ref())))
        .collect();
    let answer =
        super::ask::question(&serde_json::json!({ "op": "found", "kind": "pi", "env": env }))?;
    Ok(answer["path"].as_str().map(PathBuf::from))
}

/// A daemon that starts the run's Pi is given no variable that configures npm or preloads code
/// into Node ([`crate::door::spawn::refused_for_pi`]): its Pi inherits its environment.
pub fn daemon_takes<K: AsRef<str>, V>(env: &[(K, V)], own: Option<&OwnPi>) -> Result {
    let names = env.iter().map(|(name, _)| name.as_ref());
    match own.and_then(|_| crate::door::spawn::refused_for_pi(names)) {
        Some(why) => Err(crate::Error::LiveApp(format!(
            "the daemon of a run with a Pi is not started: {why}"
        ))),
        None => Ok(()),
    }
}

/// The early refusal (K4 section 2): where the product's own lookup `found` gives for the final
/// environment `env` of a start at `at` is not the run's launcher `own`, the start is refused,
/// before the daemon or the helper starts anything. The binding is the path rule and the gate;
/// this is the product's own answer held to them.
pub fn found_holds<K: AsRef<str>, V: AsRef<str>>(
    env: &[(K, V)],
    own: &OwnPi,
    at: super::pi_said::Starter,
    found: Lookup<'_, K, V>,
) -> Result<()> {
    let refused = || PiSaid::Path {
        at,
        why: super::pi_said::PathWhy::Found,
    };
    match found(env)? {
        Some(path) if path == own.launcher() => Ok(()),
        _ => Err(refused().into()),
    }
}

/// How many links in `program` lead outside it (or cannot be resolved).
pub fn links_leading_out(program: &Path) -> usize {
    let Ok(real_program) = crate::door::reads::canonicalize(program) else {
        return 1;
    };
    let mut outside = 0;
    let mut folders = vec![program.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = crate::door::reads::read_dir(&folder) else {
            outside += 1;
            continue;
        };
        for entry in entries {
            let Ok(meta) = crate::door::reads::symlink_metadata(&entry) else {
                outside += 1;
                continue;
            };
            if meta.file_type().is_symlink() {
                match crate::door::reads::canonicalize(&entry) {
                    Ok(target) if target.starts_with(&real_program) => {}
                    _ => outside += 1,
                }
            } else if meta.is_dir() {
                folders.push(entry);
            }
        }
    }
    outside
}

#[cfg(test)]
pub(crate) mod tests;
