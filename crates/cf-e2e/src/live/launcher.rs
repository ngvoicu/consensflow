//! The owner's launchers of the harnesses, which a live run never moves (T-1082).
//!
//! A live run keeps the person's `HOME` for its windows (their project folders are below it,
//! [`super::isolation`]), so a harness that installs itself writes where the person's own
//! installer wrote: `~/.local/bin`. Claude Code's native updater does it ten seconds after its
//! screen mounts, and it divides its paths: the launcher is `$HOME/.local/bin/claude`, the
//! versions are in `$XDG_DATA_HOME/claude/versions`. A rig that gives its windows a throwaway
//! `XDG_DATA_HOME` (a seat for Muse does, Devin's home does) therefore had an updater that found
//! no version of its own, downloaded the newest, put it in the throwaway folder and re-pointed the
//! person's `claude` at it, because their link is "a symlink into a claude/versions/ directory".
//! It did that for the version the person already ran, so not one byte of any binary differed; and
//! when the run ended the folder it pointed into was gone. The alpha.1 Mac release check found
//! their `claude` command dangling (T-1068). The kit hashed their login, settings and projects, and
//! not their launchers. Muse's launcher (`~/.local/bin/muse`) is the same hazard another way: asked
//! for `--version` by the kit with the person's own environment, it ran its hourly check, which
//! may rewrite the launcher and the binary.
//!
//! Two rules keep a run off them:
//!
//! - **Every window and every probe of the kit is told to update no harness** ([`updates_off`]):
//!   Claude Code's two switches, `DISABLE_AUTOUPDATER` and `DISABLE_UPDATES`, and Muse's launcher's
//!   `MUSE_NO_AUTO_UPDATE`. The live case `live launcher` shows that a Claude Code honours them,
//!   on the machine's own, in a pretend owner's home: they are honoured by 2.1.263, 2.1.314 and
//!   2.1.316 (each run alone in one, T-1082), so a version that stops honouring them is found by
//!   that case, and a switch that is only set proves nothing.
//! - **The launchers are hashed around every run** ([`Guard`], a [`HarnessHome`] of every harness a
//!   rig seats): where each one is, the link it reads, where it ends and the hash of the file it
//!   ends at, the entries of the folder the harness installs its versions in, and Muse's version
//!   line. A difference fails the rig that ends, with the link the owner had, so that it can be
//!   put back by hand. The kit never puts it back.
//!
//! The link and where it ends are recorded as well as the bytes of the file, because the
//! updater's copy of the version the owner already ran is the same file.
//!
//! **Pi's is looked at as a link alone** (T-2462 finding 15). The kit never starts the machine's
//! `pi` (it runs a Pi of its own, K4), and the installer's link ends inside `~/.pi`, so nothing it
//! ends at is resolved, opened or hashed: only the link itself, by `lstat` (which still notices an
//! updater that re-points it).
//!
//! **The Keychain** is the owner's too (T-1102): the guard of Claude Code also lists the names of
//! the login Keychain's items of `Claude Code-credentials` around the run, and an item gained fails
//! the rig that ends ([`super::keychain`] says what writes one, and what keeps a run from it).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use sha2::{Digest, Sha256};

use super::keychain;
use super::machine::Harness;
use crate::door::source::{Account, Purpose, Source as Owned};
use crate::process::own_var;
use crate::rig::HarnessHome;
use crate::{Error, Result};

/// What Claude Code is told, in every window and probe of the kit, to keep its native updater
/// from installing a version and re-pointing `$HOME/.local/bin/claude`. Each of the two is
/// read by the binary's `gy` (2.1.314, 2.1.316: either one stops the installer), and the second
/// also refuses `claude update`.
pub const CLAUDE_UPDATES_OFF: [(&str, &str); 2] =
    [("DISABLE_AUTOUPDATER", "1"), ("DISABLE_UPDATES", "1")];

/// What Muse's launcher is told, so that it does not run its hourly check, which rewrites the
/// launcher, the binary and the version line beside it.
pub const MUSE_UPDATES_OFF: [(&str, &str); 1] = [("MUSE_NO_AUTO_UPDATE", "1")];

/// What Pi is told, so that it installs nothing at its start: Pi 1.5.0 installs a package its
/// settings name and has not got, or whose version drifted, before it applies `--no-extensions`
/// (`dist/core/package-manager.js`: `installMissing` returns before installing when `PI_OFFLINE`
/// is set, line 1069; it also skips Pi's update check and catalog refresh). Every Pi the kit
/// starts has it: a rig's windows, the version probe and its other starts. No Pi runs on the
/// owner's own agent folder: the kit renews no Pi login (K4).
pub const PI_UPDATES_OFF: [(&str, &str); 1] = [("PI_OFFLINE", "1")];

/// What agy is told: a string of its binary that asks it not to update itself (T-1861), never
/// seen to change what it does, which is why the kit also runs it from a copy of its own.
pub const AGY_UPDATES_OFF: (&str, &str) = ("AGY_CLI_DISABLE_AUTO_UPDATE", "1");

/// What agy is told so that it keeps its sign-in token in a file of its home: without it, it asks
/// the account's Keychain through `/usr/bin/security`, which on a home of its own has no default
/// keychain and raises a dialog on the owner's screen (T-2495). Read from the 1.5.20 binary
/// (`forceFileFromEnv`), not run. Its plugins' secret store does not read it; the Mac's
/// confinement ([`super::agy_home`]) covers that.
pub const AGY_LOGIN_IN_FILE: (&str, &str) = ("AGY_CLI_FORCE_FILE_TOKEN_STORAGE", "1");

/// What every agy of the kit's is told.
pub const AGY_SWITCHES: [(&str, &str); 2] = [AGY_UPDATES_OFF, AGY_LOGIN_IN_FILE];

/// The variables that keep `harness` from updating or installing anything itself, as the kit
/// gives them to it. Codex and Devin have none here: they are told by their own configuration
/// (`check_for_update_on_startup=false`, `auto_update: false`).
pub const fn updates_off_of(harness: Harness) -> &'static [(&'static str, &'static str)] {
    match harness {
        Harness::Claude => &CLAUDE_UPDATES_OFF,
        Harness::Muse => &MUSE_UPDATES_OFF,
        Harness::Pi => &PI_UPDATES_OFF,
        // agy's switch is a string of its binary, never seen to change what it does (T-1861).
        Harness::Agy => &AGY_SWITCHES,
        Harness::Codex | Harness::Devin => &[],
    }
}

/// The variables of every harness's, which every window of a rig has (a harmless variable to
/// the others).
pub fn updates_off() -> impl Iterator<Item = (&'static str, &'static str)> {
    CLAUDE_UPDATES_OFF
        .into_iter()
        .chain(MUSE_UPDATES_OFF)
        .chain(PI_UPDATES_OFF)
        .chain(AGY_SWITCHES)
}

/// What to look at for one harness.
#[derive(Debug, Clone)]
pub struct Watch {
    home: Owned,
    harness: Harness,
    /// The launchers: each is looked at as a link and as the file it ends at.
    launchers: Vec<Owned>,
    /// The launchers looked at as a link alone, never followed: the machine's Pi's.
    links: Vec<Owned>,
    /// The folders where the harness installs its versions, whose entries are listed, those that
    /// begin with the word where there is one.
    folders: Vec<(Owned, Option<&'static str>)>,
    /// The small files that name the version in use.
    files: Vec<Owned>,
    /// How to list the names of Claude Code's Keychain items, for the harness that keeps its login
    /// there; none for the others, and for a watch that is only about the launchers.
    keychain: Option<fn() -> Option<BTreeSet<String>>>,
}

impl Watch {
    /// What to look at for `harness`, whose program the kit runs is `command`, on the machine of
    /// the person whose home is `home` (Codex's `home` is its own folder, which holds no launcher).
    pub fn of(harness: Harness, command: &Path, home: impl Into<Owned>) -> Self {
        let home = &home.into();
        let program = if cfg!(windows) {
            format!("{}.exe", harness.name())
        } else {
            harness.name().to_owned()
        };
        let account = Account::this();
        let command_source = account.program(command, Purpose::Guard);
        let mut launchers = vec![command_source.clone()];
        let mut links = Vec::new();
        if harness != Harness::Codex {
            // Where the harness's own installer puts it: the link it re-points. Pi's ends in the
            // owner's `.pi`, and the kit starts no Pi of the machine's: the link alone.
            let mut installed = home.join(&format!(".local/bin/{program}"));
            // agy's Windows installer puts it in `%LOCALAPPDATA%\agy\bin` (T-2523).
            if harness == Harness::Agy && cfg!(windows) {
                if let Some(local) = account.variable("LOCALAPPDATA", Purpose::Guard) {
                    installed = local.join("agy").join("bin").join(&program);
                }
            }
            if harness == Harness::Pi {
                launchers.retain(|launcher| *launcher != installed);
                links.push(installed);
            } else if !launchers.contains(&installed) {
                launchers.push(installed);
            }
        }
        let data = if own_var("CF_E2E_STAND_IN").as_deref() == Some("1") {
            home.join(".local/share")
        } else {
            account
                .variable("XDG_DATA_HOME", Purpose::Guard)
                .unwrap_or_else(|| home.join(".local/share"))
        };
        let mut folders = Vec::new();
        let mut files = Vec::new();
        match harness {
            Harness::Claude => {
                folders.push((data.join("claude/versions"), None));
            }
            Harness::Devin => {
                folders.push((data.join("devin/cli/_versions"), None));
            }
            Harness::Muse => {
                // The launcher keeps its binaries and its version line beside itself.
                let install = if own_var("CF_E2E_STAND_IN").as_deref() == Some("1") {
                    command_source.parent()
                } else {
                    command_source
                        .real()
                        .ok()
                        .and_then(|real| real.parent())
                        .or_else(|| command_source.parent())
                };
                if let Some(install) = install {
                    folders.push((install.clone(), Some("muse")));
                    files.push(install.join(".muse-version"));
                }
            }
            Harness::Codex | Harness::Pi | Harness::Agy => {}
        }
        Self {
            home: home.clone(),
            harness,
            launchers,
            links,
            folders,
            files,
            keychain: None,
        }
    }

    /// This watch, which also lists the names of Claude Code's Keychain items with `names` (none
    /// where the machine has no Keychain, or it cannot be listed, which a run then cannot check).
    #[must_use]
    pub fn with_keychain(mut self, names: fn() -> Option<BTreeSet<String>>) -> Self {
        self.keychain = Some(names);
        self
    }

    /// What it is now.
    pub fn look(&self) -> Seen {
        self.home
            .require_home(&format!("{} launcher home lookup", self.harness.name()));
        // What could not be looked at, which is no absence: the guard fails with it.
        let mut unseen = Vec::new();
        Seen {
            keychain: self.keychain.and_then(|names| names()),
            launchers: self
                .launchers
                .iter()
                // Pi's is the run's own command, which is followed nowhere: a link in its place
                // can lead into the owner's files.
                .map(|path| {
                    let follow = self.harness != Harness::Pi;
                    (path.clone(), Launcher::look(path, follow, &mut unseen))
                })
                .collect(),
            links: self
                .links
                .iter()
                .map(|path| (path.clone(), Link::look(path, &mut unseen)))
                .collect(),
            folders: self
                .folders
                .iter()
                .map(|(folder, prefix)| (folder.clone(), entries(folder, *prefix, &mut unseen)))
                .collect(),
            files: self
                .files
                .iter()
                .map(|file| {
                    file.require_watch_path("launcher version lookup");
                    // A version file that is no regular file is not opened: its type is what
                    // is compared.
                    let held = match there(file, file.meta(), &mut unseen) {
                        Some(found) => match not_regular(found.file_type()) {
                            Some(kind) => Some(format!("a {kind}")),
                            None => there(file, file.hash(), &mut unseen),
                        },
                        None => None,
                    };
                    (file.clone(), held)
                })
                .collect(),
            unseen,
        }
    }
}

/// What `looked` found at `path`: none where nothing is there, and what could not be looked at
/// is noted in `unseen`.
fn there<T>(
    path: &Owned,
    looked: std::io::Result<T>,
    unseen: &mut Vec<(Owned, std::io::ErrorKind)>,
) -> Option<T> {
    match looked {
        Ok(found) => Some(found),
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                unseen.push((path.clone(), error.kind()));
            }
            None
        }
    }
}

/// The names in `folder`, those that begin with `prefix` where there is one; none for a folder
/// that is not there.
fn entries(
    folder: &Owned,
    prefix: Option<&str>,
    unseen: &mut Vec<(Owned, std::io::ErrorKind)>,
) -> Option<BTreeSet<String>> {
    folder.require_watch_path("launcher versions lookup");
    let names = there(folder, folder.names(), unseen)?;
    Some(
        names
            .into_iter()
            .filter_map(|name| name.into_string().ok())
            .filter(|name| prefix.is_none_or(|prefix| name.starts_with(prefix)))
            .collect(),
    )
}

/// The size and the hash of a file's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Bytes {
    size: u64,
    hash: String,
}

impl Bytes {
    /// The file `path`'s, read once through (the binary of a harness is hundreds of megabytes).
    fn of(path: impl Into<Owned>, unseen: &mut Vec<(Owned, std::io::ErrorKind)>) -> Option<Self> {
        let path = path.into();
        let mut file = there(&path, path.open(), unseen)?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; 1 << 20];
        let mut size = 0_u64;
        loop {
            let read = there(&path, file.read(&mut buffer), unseen)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            size += read as u64;
        }
        Some(Self {
            size,
            hash: hasher
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        })
    }
}

/// A launcher as it is at a moment.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Launcher {
    /// Whether anything is at the path (a link that dangles is something).
    present: bool,
    /// The link the path reads, where it is one.
    link: Option<PathBuf>,
    /// A link where the kit follows none: neither where it ends nor its bytes are looked at.
    unfollowed: bool,
    /// What it ends at is neither a file nor a folder, by its type: never opened.
    special: Option<&'static str>,
    /// Where it ends, every link followed; none for one that dangles.
    ends_at: Option<Owned>,
    /// The bytes of the file it ends at.
    bytes: Option<Bytes>,
}

impl Launcher {
    fn look(path: &Owned, follow: bool, unseen: &mut Vec<(Owned, std::io::ErrorKind)>) -> Self {
        path.require_watch_path("launcher lookup");
        let found = there(path, path.lstat(), unseen);
        let link = match &found {
            Some(found) if found.file_type().is_symlink() => {
                there(path, path.link_target(), unseen)
            }
            _ => None,
        };
        let unfollowed = !follow && link.is_some();
        let ends_at = found
            .as_ref()
            .filter(|_| !unfollowed)
            .and_then(|_| there(path, path.real(), unseen));
        // Only a regular file is opened and hashed: a FIFO would wait for a writer, and a device
        // is no launcher. What it ends at otherwise is said by its type.
        let mut special = None;
        let bytes = match &ends_at {
            // A file it ends at; one that cannot be looked at is noted, as everything is.
            Some(real) => match there(path, real.meta(), unseen) {
                Some(end) => match not_regular(end.file_type()) {
                    Some(kind) => {
                        special = Some(kind);
                        None
                    }
                    None if end.file_type().is_dir() => None,
                    None => Bytes::of(real, unseen),
                },
                None => None,
            },
            None => None,
        };
        Self {
            present: found.is_some(),
            unfollowed,
            special,
            link,
            bytes,
            ends_at,
        }
    }
}

/// A launcher looked at as a link alone, as `lstat` says it: never followed, so nothing it ends
/// at is touched. A re-point makes another link (another number, time or length).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Link {
    is_link: bool,
    size: u64,
    modified: Option<std::time::SystemTime>,
    /// The file's device and number, where the system says them.
    number: Option<(u64, u64)>,
}

impl Link {
    /// What is at `path`, none where nothing is.
    fn look(path: &Owned, unseen: &mut Vec<(Owned, std::io::ErrorKind)>) -> Option<Self> {
        path.require_watch_path("launcher link lookup");
        let found = there(path, path.lstat(), unseen)?;
        #[cfg(unix)]
        let number = {
            use std::os::unix::fs::MetadataExt as _;
            Some((found.dev(), found.ino()))
        };
        #[cfg(not(unix))]
        let number = None;
        Some(Self {
            is_link: found.file_type().is_symlink(),
            size: found.len(),
            modified: found.modified().ok(),
            number,
        })
    }
}

/// The name of a type that is neither a file nor a folder; none for those two.
fn not_regular(kind: std::fs::FileType) -> Option<&'static str> {
    if std::fs::FileType::is_file(&kind) || kind.is_dir() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt as _;
        if kind.is_fifo() {
            return Some("FIFO");
        }
        if kind.is_socket() {
            return Some("socket");
        }
        if kind.is_char_device() || kind.is_block_device() {
            return Some("device");
        }
    }
    Some("special file")
}

/// The owner's launchers and install folders at a moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    launchers: BTreeMap<Owned, Launcher>,
    links: BTreeMap<Owned, Option<Link>>,
    /// What could not be looked at, and why.
    unseen: Vec<(Owned, std::io::ErrorKind)>,
    folders: BTreeMap<Owned, Option<BTreeSet<String>>>,
    files: BTreeMap<Owned, Option<String>>,
    /// The names of Claude Code's Keychain items; none where they were not listed.
    keychain: Option<BTreeSet<String>>,
}

/// `path` as a run says it: below `~` where it is below the owner's `home`.
fn shown(path: &Owned, home: &Owned) -> String {
    // A path that was followed through a link is spelled as the system spells it (macOS's
    // temporary folders are `/private/var/…`), the home as it was given.
    let real = home.real().ok();
    match path
        .below(home)
        .or_else(|| real.as_ref().and_then(|real| path.below(real)))
    {
        Some(below) => format!("~/{below}"),
        None => path.name(),
    }
}

impl Seen {
    /// What the launchers are, in a line, for a run that left them as they were: where each is
    /// and the first twelve digits of the hash of the file it ends at (`none` for one that is
    /// not there).
    pub fn summary(&self, home: &Owned) -> String {
        let present = self
            .launchers
            .iter()
            .filter(|(_, launcher)| launcher.present)
            .map(|(path, launcher)| {
                let hash = launcher
                    .bytes
                    .as_ref()
                    .map_or("none", |bytes| &bytes.hash[..12.min(bytes.hash.len())]);
                format!("{} {hash}", shown(path, home))
            })
            .chain(
                self.links
                    .iter()
                    .filter(|(_, link)| link.is_some())
                    .map(|(path, _)| format!("{} (as a link, never followed)", shown(path, home))),
            )
            .collect::<Vec<_>>();
        if present.is_empty() && self.unseen.is_empty() {
            "none is installed".to_owned()
        } else {
            present.join(", ")
        }
    }

    /// What differs between `self` (before the run) and `after`, in words, with the way back
    /// for a link that moved; nothing where nothing does. `home` is the owner's.
    pub fn changes_to(&self, after: &Self, home: &Owned) -> Vec<String> {
        let mut found = Vec::new();
        for (path, why) in self.unseen.iter().chain(&after.unseen) {
            let said = format!("{} could not be looked at ({why})", shown(path, home));
            if !found.contains(&said) {
                found.push(said);
            }
        }
        for (path, was) in &self.launchers {
            let Some(now) = after.launchers.get(path) else {
                continue;
            };
            let name = shown(path, home);
            match (was.present, now.present) {
                (false, false) => continue,
                (true, false) => {
                    found.push(format!("{name} is gone"));
                    continue;
                }
                (false, true) => {
                    found.push(format!("{name} was made"));
                    continue;
                }
                (true, true) => {}
            }
            if let Some(kind) = now.special.filter(|_| was.special != now.special) {
                found.push(format!("{name} is a {kind} now, which is never opened"));
                continue;
            }
            if now.unfollowed && !was.unfollowed {
                found.push(format!(
                    "{name} is a link now, and was a file (the kit does not follow it)"
                ));
                continue;
            }
            match (&was.link, &now.link) {
                (Some(old), Some(new)) if old != new => found.push(format!(
                    "{name} now points at {} (it pointed at {}); put it back with \
                     `ln -sfn {} {name}`",
                    new.display(),
                    old.display(),
                    old.display()
                )),
                (Some(old), None) => found.push(format!(
                    "{name} is a file now, and was a link to {}; put the link back with \
                     `ln -sfn {} {name}`",
                    old.display(),
                    old.display()
                )),
                (None, Some(new)) => {
                    found.push(format!(
                        "{name} is a link to {} now, and was a file",
                        new.display()
                    ));
                }
                _ => {}
            }
            if was.link == now.link && was.ends_at != now.ends_at {
                found.push(format!(
                    "{name} now ends at {} (it ended at {}): a link it goes through moved",
                    now.ends_at
                        .as_ref()
                        .map_or("nothing (it dangles)".to_owned(), |end| shown(end, home)),
                    was.ends_at
                        .as_ref()
                        .map_or("nothing".to_owned(), |end| shown(end, home)),
                ));
            } else if was.ends_at == now.ends_at && was.bytes != now.bytes {
                let end = now.ends_at.as_ref().unwrap_or(path);
                found.push(format!("{} is not as it was", shown(end, home)));
            }
        }
        for (path, was) in &self.links {
            let Some(now) = after.links.get(path) else {
                continue;
            };
            let name = shown(path, home);
            match (was, now) {
                (None, None) => {}
                (Some(_), None) => found.push(format!("{name} is gone")),
                (None, Some(_)) => found.push(format!("{name} was made")),
                (Some(was), Some(now)) if was != now => found.push(format!(
                    "{name} is not the link it was (looked at as a link alone, never followed)"
                )),
                (Some(_), Some(_)) => {}
            }
        }
        for (folder, was) in &self.folders {
            let now = after.folders.get(folder).cloned().flatten();
            match (was, now) {
                (Some(was), Some(now)) => {
                    for gained in now.difference(was) {
                        found.push(format!("{} gained {gained}", shown(folder, home)));
                    }
                    for lost in was.difference(&now) {
                        found.push(format!("{} lost {lost}", shown(folder, home)));
                    }
                }
                (Some(_), None) => found.push(format!("{} is gone", shown(folder, home))),
                (None, Some(_)) => found.push(format!("{} was made", shown(folder, home))),
                (None, None) => {}
            }
        }
        for (file, was) in &self.files {
            if after.files.get(file).is_some_and(|now| now != was) {
                found.push(format!("{} is not as it was", shown(file, home)));
            }
        }
        found
    }
}

impl Seen {
    /// The Keychain items of Claude Code that `after` has and this look did not, in words; none
    /// where either look could not list the Keychain.
    pub fn keychain_gained(&self, after: &Self) -> Vec<String> {
        let (Some(was), Some(now)) = (&self.keychain, &after.keychain) else {
            return Vec::new();
        };
        now.difference(was)
            .map(|name| keychain::gained_words(name))
            .collect()
    }
}

/// The guard of one harness's launchers: a [`HarnessHome`] that sets no variable, looks at the
/// owner's launchers when the rig starts and again when it ends, and fails the rig that ends if
/// they differ (the owner's own harness could have written them as well, while the run went:
/// the words say it).
#[derive(Debug)]
pub struct Guard {
    harness: Harness,
    /// The owner's home, which a run says its paths below as `~`.
    home: Owned,
    watch: Watch,
    before: Mutex<Option<Seen>>,
}

impl Guard {
    /// The guard of `harness`, run as `command`, on the machine of the person whose home is
    /// `home`.
    pub fn new(harness: Harness, command: &Path, home: impl Into<Owned>) -> Self {
        let home = &home.into();
        let watch = Watch::of(harness, command, home);
        Self {
            harness,
            home: home.clone(),
            watch: if harness == Harness::Claude && keychain::watching() {
                watch.with_keychain(keychain::names)
            } else {
                watch
            },
            before: Mutex::new(None),
        }
    }

    /// Leave Keychain findings to a config which records them itself.
    #[must_use]
    pub fn leaving_the_keychain_to_the_login(mut self) -> Self {
        self.watch.keychain = None;
        self
    }
}

impl HarnessHome for Guard {
    /// No variable; the first call is when the launchers are first looked at, and a rig that
    /// starts again on the same guard keeps that look.
    fn vars(&self) -> Result<Vec<(String, String)>> {
        let mut before = self.before.lock().unwrap_or_else(PoisonError::into_inner);
        if before.is_none() {
            *before = Some(self.watch.look());
        }
        Ok(Vec::new())
    }

    fn described(&self) -> String {
        format!("{}'s launchers", self.harness.name())
    }

    fn finish(&self) -> Result {
        let before = self.before.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(before) = before.as_ref() else {
            return Ok(());
        };
        let after = self.watch.look();
        let changed = before.changes_to(&after, &self.home);
        let gained = before.keychain_gained(&after);
        if changed.is_empty() && gained.is_empty() {
            let keychain = before.keychain.as_ref().map_or_else(String::new, |names| {
                format!(
                    "; so is the Keychain ({} items of Claude Code)",
                    names.len()
                )
            });
            let _ = std::io::Write::write_fmt(
                &mut std::io::stderr(),
                format_args!(
                    "the owner's {} launchers are as they were: {}{keychain}\n",
                    self.harness.name(),
                    before.summary(&self.home)
                ),
            );
            return Ok(());
        }
        let mut words = String::new();
        if !changed.is_empty() {
            words.push_str(&said(self.harness, &changed));
        }
        if !gained.is_empty() {
            words.push_str(&said_of_keychain(&gained));
        }
        let _ = std::io::Write::write_fmt(&mut std::io::stderr(), format_args!("{words}\n"));
        Err(Error::Daemon(words))
    }
}

/// What the guard says when a launcher or an install folder of the owner's differs: loud, and
/// with what to do.
fn said(harness: Harness, changed: &[String]) -> String {
    let bar = "!".repeat(78);
    let mut said = format!(
        "\n{bar}\nTHE RUN CHANGED THE OWNER'S {} LAUNCHER, which a live run is never to touch \
         (or the owner's own {} updated itself while it ran: its link then reads a newer version \
         of the folder it was in). The kit does not put it back; do it by hand if it is wrong:\n",
        harness.name().to_uppercase(),
        harness.name(),
    );
    for change in changed {
        said.push_str(&format!("  - {change}\n"));
    }
    said.push_str(&bar);
    said
}

/// What the guard says when the Keychain gained an item of Claude Code (`gained`, one line each): loud,
/// and with what to do.
fn said_of_keychain(gained: &[String]) -> String {
    let bar = "!".repeat(78);
    let mut said = format!(
        "\n{bar}\nTHE RUN LEFT AN ITEM IN THE OWNER'S KEYCHAIN, which a live run is never to do (T-1102). A Claude \
         Code run on a config folder of its own keeps what it stores securely in the login Keychain under a name \
         made of the folder's path, and the folder goes with the run; a run of the kit starts Claude Code with \
         --strict-mcp-config so that it has no MCP server to keep the OAuth state of. The kit does not delete it; \
         do it by hand if it is the run's:\n"
    );
    for item in gained {
        said.push_str(&format!("  - {item}\n"));
    }
    said.push_str(&bar);
    said
}

#[cfg(test)]
mod tests;
