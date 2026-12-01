//! The offline proof of the run's own Pi (K4 section 9), rows that need no published Pi: the
//! version read, the Admin daemon's path, the windows, the helper, the parity windows, the rig with
//! no Pi seat, the install's lock and links, what is printed of an install, the launcher's own
//! refusals and the command the kit builds. The rows that need a published Pi are
//! `crate::pi_proof`'s.
//!
//! **The decoy account** ([`Decoy`]): in folders of the test's own, none of the run's, a home with
//! `AGENTS.md`, `CLAUDE.md`, `.agents/skills/<a skill>` and `.git` each holding a marker word; a
//! managed install in the installer's layout; a `.local/bin/pi` link to its launcher; a second
//! `pi` in a folder that stands for Node's; an `auth.json` with marker keys in two providers; a
//! `settings.json`, a `models.json`, an extension, and a `commands` file a migration would move.
//! Every decoy `pi` is a recording program: started, it writes one line in the decoy and exits,
//! saying the version the run's Pi says. After every test the decoy is held to: no decoy `pi`
//! wrote its line, its staging folder is there and no lock file is, and its names, bytes, modes,
//! link targets and times are as they were ([`Decoy::unchanged`]).

#![cfg(unix)]

use std::collections::BTreeMap;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::live::ground::{Base, Looks, Root};
use crate::live::pi_said::{NotGround, PathWhy, PiSaid, Starter};

/// The version every recording program says, the pin's.
fn version() -> String {
    pin().version.clone()
}

/// A recording program's script: one line (its folder and its words) in `log`, and the pin's
/// version where it is asked `--version`.
fn recording_script(log: &Path) -> String {
    format!(
        "printf '%s|%s\\n' \"$(pwd -P)\" \"$*\" >> '{}'\ncase \"$1\" in --version) printf '%s\\n' '{}' ;; esac\nexit 0\n",
        log.display(),
        version()
    )
}

/// A base of the test's own: a folder the run made in the temp folder, judged by the rule (its
/// home is no home of the account's).
pub(crate) fn test_base() -> (crate::door::Made, Base) {
    let made = crate::door::made("t-pi-base-").unwrap();
    let base = Base::chosen(
        Some(made.path()),
        &std::env::temp_dir(),
        Path::new("/no-such-home-of-the-test"),
        &Looks::door(),
    )
    .unwrap();
    (made, base)
}

/// A run's Pi of the test's own: a root in a base of its own, and a launcher that starts the shell
/// on a recording script writing to `<root>/recorded.log` (a routing test's recording program,
/// registered as the run's Pi).
pub(crate) struct Recording {
    pub own: Arc<OwnPi>,
    pub log: PathBuf,
    _base: crate::door::Made,
}

impl Recording {
    pub(crate) fn new() -> Recording {
        let (made, base) = test_base();
        let root = Root::made_in(&base, "t-pi-root").unwrap();
        let log = root.path().join("recorded.log");
        let script = root.folder("program").unwrap().join("recording.sh");
        crate::door::write(&script, recording_script(&log)).unwrap();
        let own = OwnPi::with_launcher(pin(), root, Path::new("/bin/sh"), &script).unwrap();
        Recording {
            own,
            log,
            _base: made,
        }
    }

    /// The lines the recording program wrote.
    pub(crate) fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

/// What a file of the decoy is, to be compared before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    mode: u32,
    bytes: Option<Vec<u8>>,
    link: Option<PathBuf>,
    modified: i64,
}

/// The decoy account (section 9), in folders of the test's own that are none of the run's.
pub(crate) struct Decoy {
    pub folder: crate::door::Forgotten,
    pub home: PathBuf,
    /// The folder that stands for the installer's `.local/bin`.
    pub local_bin: PathBuf,
    /// The folder that stands for Node's, with a second `pi`.
    pub node_bin: PathBuf,
    /// The managed install's root.
    pub managed: PathBuf,
    pub log: PathBuf,
    before: BTreeMap<PathBuf, Seen>,
}

/// The marker words of the decoy's files: none may be found in anything the kit says or copies.
pub(crate) const MARKERS: [&str; 6] = [
    "DECOY-CONTEXT-MARK",
    "DECOY-SKILL-MARK",
    "DECOY-GIT-MARK",
    "sk-DECOY-KEY-ONE",
    "sk-DECOY-KEY-TWO",
    "DECOY-SETTING-MARK",
];

impl Decoy {
    pub(crate) fn new() -> Decoy {
        // Beside the test process's own temp folder, which is a folder the run made: the decoy is
        // made through the door, written, then forgotten as the run's, as the account's own
        // folders are none of the run's.
        // By its resolved spelling: a rule that refuses a path by how it is spelled (a `/var`
        // link on a Mac) is no rule of the decoy's.
        let beside = std::env::temp_dir()
            .parent()
            .map_or_else(std::env::temp_dir, Path::to_path_buf);
        let beside = std::fs::canonicalize(&beside).unwrap_or(beside);
        let made = crate::door::made_in(&beside, "t-pi-decoy-").unwrap();
        let folder = made.path().to_path_buf();
        let home = folder.join("home");
        let log = folder.join("decoy-pi.log");
        let put = |path: &Path, text: &str| {
            crate::door::make_dir(path.parent().unwrap()).unwrap();
            crate::door::write(path, text).unwrap();
        };
        put(&home.join("AGENTS.md"), MARKERS[0]);
        put(&home.join("CLAUDE.md"), MARKERS[0]);
        put(
            &home.join(".agents/skills/decoy-skill/SKILL.md"),
            &format!("---\nname: decoy-skill\ndescription: {}\n---\n", MARKERS[1]),
        );
        put(&home.join(".git/HEAD"), MARKERS[2]);
        let agent = home.join(".pi/agent");
        put(
            &agent.join("auth.json"),
            &json!({
                "openrouter": { "type": "api_key", "key": MARKERS[3], "env": { "DECOY_VAR": "x" } },
                "openai": { "type": "api_key", "key": MARKERS[4] },
            })
            .to_string(),
        );
        put(
            &agent.join("settings.json"),
            &json!({ "marker": MARKERS[5] }).to_string(),
        );
        put(
            &agent.join("models.json"),
            &json!({ "providers": {} }).to_string(),
        );
        put(&agent.join("extensions/decoy.ts"), MARKERS[5]);
        put(
            &agent.join("commands/legacy.md"),
            "a prompt a migration would move",
        );
        // The managed install, in the installer's layout.
        let managed = agent.join("install");
        let release = managed.join("releases").join(version());
        let script = recording_script(&log);
        let decoy_pi = release.join("node_modules/.bin/pi");
        put(&decoy_pi, &format!("#!/bin/sh\n{script}"));
        put(&managed.join("current-version"), &version());
        put(
            &agent.join("managed-install.json"),
            "{\"layout\":\"releases-v1\"}",
        );
        put(&managed.join("staging/update-decoy"), "staged");
        let launcher = agent.join("bin/pi");
        put(&launcher, &format!("#!/bin/sh\n{script}"));
        let local_bin = home.join(".local/bin");
        crate::door::make_dir(&local_bin).unwrap();
        crate::door::symlink(&launcher, local_bin.join("pi")).unwrap();
        let node_bin = folder.join("node/bin");
        put(&node_bin.join("pi"), &format!("#!/bin/sh\n{script}"));
        for program in [&decoy_pi, &launcher, &node_bin.join("pi")] {
            crate::door::set_permissions(program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let folder = crate::door::Forgotten::of(made);
        assert!(
            !crate::door::is_made_or_below(folder.path()),
            "the decoy is the run's"
        );
        let mut decoy = Decoy {
            folder,
            home,
            local_bin,
            node_bin,
            managed,
            log,
            before: BTreeMap::new(),
        };
        decoy.before = decoy.look();
        decoy
    }

    /// Every entry of the decoy, as it is now.
    fn look(&self) -> BTreeMap<PathBuf, Seen> {
        let mut seen = BTreeMap::new();
        let mut folders = vec![self.folder.path().to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                let meta = std::fs::symlink_metadata(&path).unwrap();
                let link = meta
                    .file_type()
                    .is_symlink()
                    .then(|| std::fs::read_link(&path).unwrap());
                let bytes = (meta.is_file()).then(|| std::fs::read(&path).unwrap());
                if meta.is_dir() {
                    folders.push(path.clone());
                }
                seen.insert(
                    path,
                    Seen {
                        mode: meta.mode(),
                        bytes,
                        link,
                        modified: meta.mtime(),
                    },
                );
            }
        }
        seen
    }

    /// Section 9's check after every test: no decoy `pi` wrote its line; the staging folder is
    /// there and no lock file is; the decoy's names, bytes, modes, link targets and times are as
    /// before.
    pub(crate) fn unchanged(&self) {
        assert!(!self.log.exists(), "a decoy pi was started");
        assert!(
            self.managed.join("staging/update-decoy").exists(),
            "the decoy's staging was cleaned"
        );
        let now = self.look();
        let locks: Vec<&PathBuf> = now
            .keys()
            .filter(|path| path.to_string_lossy().contains(".lock"))
            .collect();
        assert!(locks.is_empty(), "a lock was taken in the decoy: {locks:?}");
        assert_eq!(now, self.before, "the decoy changed");
    }
}

fn names_of(env: &[(std::ffi::OsString, std::ffi::OsString)]) -> Vec<(String, String)> {
    env.iter()
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

// ------------------------------------------------------------------ row 1: the version read

/// Row 1: the kit's version read, given `PI_MANAGED_INSTALL_ROOT` by itself, is refused with no
/// launch (Pi's managed launcher locks and cleans the install that variable names).
#[test]
fn a_version_read_given_pi_managed_install_root_is_refused_with_no_launch() {
    let pi = Recording::new();
    let decoy = Decoy::new();
    let ground = pi.own.ground().unwrap();
    let refused = Run::pi(&pi.own, &ground)
        .var("PI_MANAGED_INSTALL_ROOT", &decoy.managed)
        .arg("--version")
        .run()
        .unwrap_err()
        .to_string();
    assert!(refused.contains("PI_MANAGED_INSTALL_ROOT"), "{refused}");
    assert_eq!(pi.lines(), Vec::<String>::new(), "the run's Pi was started");
    decoy.unchanged();
}

/// Row 1: the same of `PI_PACKAGE_DIR` by itself.
#[test]
fn a_version_read_given_pi_package_dir_is_refused_with_no_launch() {
    let pi = Recording::new();
    let decoy = Decoy::new();
    let ground = pi.own.ground().unwrap();
    let refused = Run::pi(&pi.own, &ground)
        .var("PI_PACKAGE_DIR", &decoy.managed)
        .arg("--version")
        .run()
        .unwrap_err()
        .to_string();
    assert!(refused.contains("PI_PACKAGE_DIR"), "{refused}");
    assert_eq!(pi.lines(), Vec::<String>::new(), "the run's Pi was started");
    decoy.unchanged();
}

/// Row 1: a version read in a folder that is no ground any more (its folder swapped for a link to
/// a good folder after the ground was made) is refused at the start, with no launch.
#[test]
fn a_version_read_in_a_folder_that_is_no_ground_is_refused_with_no_launch() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    let elsewhere = pi.own.root().folder("elsewhere").unwrap();
    crate::door::remove(ground.path()).unwrap();
    crate::door::symlink(&elsewhere, ground.path()).unwrap();
    let refused = Run::pi(&pi.own, &ground)
        .arg("--version")
        .run()
        .unwrap_err()
        .to_string();
    assert!(refused.contains("is a link"), "{refused}");
    assert_eq!(pi.lines(), Vec::<String>::new(), "the run's Pi was started");
}

/// Row 1, the control that the test sees a start: the version read in its ground starts the
/// run's Pi once, there, and it says the pin's version.
#[test]
fn a_version_read_in_its_ground_starts_the_runs_pi_there_once() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    let ran = Run::pi(&pi.own, &ground).arg("--version").run().unwrap();
    assert_eq!(ran.stdout.trim(), version());
    let real = std::fs::canonicalize(ground.path()).unwrap();
    assert_eq!(pi.lines(), vec![format!("{}|--version", real.display())]);
}

/// Row 1: a registered file changed after it was registered refuses the start.
#[test]
fn a_launcher_changed_after_it_was_registered_starts_nothing() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    let launcher = pi.own.launcher().to_path_buf();
    let mut text = std::fs::read_to_string(&launcher).unwrap();
    text.push_str("# changed\n");
    crate::door::write(&launcher, text).unwrap();
    let refused = Run::pi(&pi.own, &ground)
        .arg("--version")
        .run()
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("the launcher is not the file the run registered"),
        "{refused}"
    );
    assert_eq!(pi.lines(), Vec::<String>::new());
}

// --------------------------------------------------- row 4: the launcher's own refusals

/// Row 4: the launcher ends `update`, `install`, `remove` and `uninstall` with 64 and no output,
/// starting nothing: the product's catalog refresh (`update --models`) reaches no Pi code.
#[test]
fn the_launcher_ends_an_update_with_64_before_any_pi_code() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    for first in REFUSED_FIRST_WORDS {
        let ran = Run::pi(&pi.own, &ground)
            .args([first, "--models"])
            .run()
            .unwrap();
        assert_eq!(ran.code, Some(64), "{first}");
        assert_eq!(
            (ran.stdout.as_str(), ran.stderr.as_str()),
            ("", ""),
            "{first}"
        );
    }
    assert_eq!(pi.lines(), Vec::<String>::new(), "Pi's code was started");
}

// ------------------------------------------------------ row 16: the command the kit builds

/// Row 16: the command `Run::pi` builds: the registered launcher by its whole path, in its ground,
/// on a search path of the launcher's folder and the system's, its homes and agent folder below
/// the root, offline, and none of the variables the seal refuses.
#[test]
fn run_pi_starts_the_launcher_by_its_whole_path_in_its_ground_on_the_roots_homes() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    let run = Run::pi(&pi.own, &ground);
    let env = names_of(&run.environment().unwrap());
    let get = |wanted: &str| {
        env.iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    };
    let root = pi.own.root().path().to_string_lossy().into_owned();
    assert_eq!(
        get("PATH"),
        format!("{root}/bin:/usr/bin:/bin:/usr/sbin:/sbin")
    );
    for name in [
        "HOME",
        "PI_CODING_AGENT_DIR",
        "PI_CODING_AGENT_SESSION_DIR",
        "TMPDIR",
    ] {
        assert!(get(name).starts_with(&root), "{name} is {}", get(name));
    }
    assert_eq!(get("PI_OFFLINE"), "1");
    for (name, _) in &env {
        assert!(
            crate::door::spawn::refused_variable(name).is_none(),
            "{name} is given"
        );
    }
    assert_eq!(run.working_folder(), Some(ground.path()));
}

/// Row 16: the launcher's own text names Node and the script by their whole paths and ends the
/// four words of an update with 64.
#[test]
fn the_launcher_names_node_and_the_script_by_their_whole_paths() {
    let text = launcher_text(Path::new("/n/node"), Path::new("/r/program/cli.js")).unwrap();
    assert!(
        text.contains("exec '/n/node' '/r/program/cli.js' \"$@\""),
        "{text}"
    );
    assert!(
        text.contains("update|install|remove|uninstall) exit 64"),
        "{text}"
    );
    assert_eq!(launcher_text(Path::new("/n/no'de"), Path::new("/s")), None);
}

// ----------------------------------------------------------- row 12: the lock and the links

/// A release file and a lock with one family package, `name`, the release naming `named`.
fn lock_and_release(name: &str, named: &str) -> (String, String) {
    let tarball = format!("https://registry.npmjs.org/{name}/-/x-1.0.0.tgz");
    let release = json!({ "version": "1.0.0", "packages": [
        { "name": named, "version": "1.0.0", "tarball": tarball, "integrity": "sha512-FAMILY" }
    ]});
    let lock = json!({ "lockfileVersion": 3, "packages": {
        "": { "name": "root" },
        format!("node_modules/{name}"): { "version": "1.0.0", "resolved": tarball },
        "node_modules/other": { "version": "2.0.0", "resolved": "https://r/other.tgz", "integrity": "sha512-OTHER" },
    }});
    (release.to_string(), lock.to_string())
}

/// Row 12: each family entry is given the release's hash, matched by name, version and tarball.
#[test]
fn the_lock_is_made_whole_with_the_releases_hash_of_each_family_entry() {
    let (release, lock) = lock_and_release("@earendil-works/pi-ai", "@earendil-works/pi-ai");
    let integrity = |name: &str| {
        whole_lock(&release, &lock, "1.0.0").map(|whole| {
            serde_json::from_str::<Value>(&whole).unwrap()["packages"][name]["integrity"]
                .as_str()
                .map(str::to_owned)
        })
    };
    assert_eq!(
        integrity("node_modules/@earendil-works/pi-ai"),
        Ok(Some("sha512-FAMILY".to_owned()))
    );
    assert_eq!(
        integrity("node_modules/other"),
        Ok(Some("sha512-OTHER".to_owned()))
    );
}

/// Row 12: a family package of the lock that the release does not name stops the install.
#[test]
fn a_family_package_the_release_does_not_name_stops_the_install() {
    let (release, lock) = lock_and_release("@earendil-works/pi-ai", "@earendil-works/pi-tui");
    assert_eq!(
        whole_lock(&release, &lock, "1.0.0"),
        Err(PiSaid::FamilyNotInRelease {
            pin: "1.0.0".into(),
            count: 1
        })
    );
}

/// Row 12: a package left with no hash stops the install.
#[test]
fn a_package_left_with_no_hash_stops_the_install() {
    let (release, lock) = lock_and_release("@earendil-works/pi-ai", "@earendil-works/pi-ai");
    let mut lock: Value = serde_json::from_str(&lock).unwrap();
    lock["packages"]["node_modules/other"]
        .as_object_mut()
        .unwrap()
        .remove("integrity");
    assert_eq!(
        whole_lock(&release, &lock.to_string(), "1.0.0"),
        Err(PiSaid::Uncovered {
            pin: "1.0.0".into(),
            count: 1
        })
    );
}

/// Row 12: the pin's own lock is made whole: its eight family entries get their hashes, and the
/// three release artifacts that are not in it are not asked.
#[test]
fn the_pins_lock_is_made_whole_and_every_entry_is_covered() {
    for pin in [pin(), before()] {
        let whole: Value =
            serde_json::from_str(&whole_lock(&pin.release, &pin.lock, &pin.version).unwrap())
                .unwrap();
        let family = whole["packages"]
            .as_object()
            .unwrap()
            .keys()
            .filter(|place| {
                place
                    .rsplit("node_modules/")
                    .next()
                    .is_some_and(|name| name.starts_with("@earendil-works/"))
            })
            .count();
        assert_eq!(family, 8, "{}", pin.version);
    }
}

/// Row 12: a link in the program that leads outside it fails the install's links step; npm's own
/// links to a package's programs lead inside.
#[test]
fn a_link_in_the_program_that_leads_outside_it_is_counted() {
    let pi = Recording::new();
    let program = pi.own.root().folder("program").unwrap();
    let bin = program.join("node_modules/.bin");
    crate::door::make_dir(&bin).unwrap();
    crate::door::write(program.join("node_modules/cli.js"), "").unwrap();
    crate::door::symlink("../cli.js", bin.join("inside")).unwrap();
    assert_eq!(links_leading_out(&program), 0);
    let decoy = Decoy::new();
    crate::door::symlink(decoy.home.join("AGENTS.md"), bin.join("outside")).unwrap();
    assert_eq!(links_leading_out(&program), 1);
}

// ---------------------------------------------------------------- row 14: what is printed

/// A token-shaped marker of a failed step's words, which no kept file may hold.
const TOKEN_MARK: &str = "sk-T2459MARKabcdefghij0123";

/// The one folder a failed step kept its words in, below `reports`, and its one file's text.
fn kept_below(reports: &Path) -> (PathBuf, String) {
    let folders = crate::door::reads::read_dir(reports).unwrap();
    assert_eq!(folders.len(), 1, "{folders:?}");
    let files = crate::door::reads::read_dir(&folders[0]).unwrap();
    assert_eq!(files.len(), 1, "{files:?}");
    let text = std::fs::read_to_string(&files[0]).unwrap();
    (files[0].clone(), text)
}

/// Row 14, and T-2455 finding 14: a failed npm install is said by its code alone; what npm wrote
/// on its two streams, with its code, is kept masked in the run's report folder (never in the
/// root, which goes with the run), a token-shaped marker taken out, and the run names that folder.
#[test]
fn a_failed_install_is_said_by_its_code_and_keeps_what_npm_wrote_masked_in_the_report_folder() {
    let (made, base) = test_base();
    let root = Root::made_in(&base, "t-pi-root").unwrap();
    let decoy = Decoy::new();
    let marker = decoy.home.join("AGENTS.md").display().to_string();
    let fake_npm = made.path().join("npm-cli.sh");
    crate::door::write(
        &fake_npm,
        format!("echo '{marker} npm ERR! 404'; echo 'token {TOKEN_MARK}' >&2; exit 7\n"),
    )
    .unwrap();
    let tools = Tools {
        node: PathBuf::from("/bin/sh"),
        npm_cli: fake_npm,
    };
    let reports = made.path().join("reports");
    let (said, lines) = crate::live::capturing(|| {
        crate::live::pi_kept::keeping_in(&reports, || {
            OwnPi::install(pin(), root.clone(), &tools)
                .unwrap_err()
                .to_string()
        })
    });
    // Nothing npm wrote is said: the marker path first, then the fixed sentence.
    assert!(!said.contains(&marker) && !said.contains("decoy"), "{said}");
    assert!(said.contains("npm ended with code 7"), "{said}");
    let (file, kept) = kept_below(&reports);
    assert!(file.ends_with("install-npm.txt"), "{}", file.display());
    assert!(
        kept.contains("exit code: 7") && kept.contains("npm ERR! 404"),
        "{kept}"
    );
    assert!(!kept.contains("T2459MARK"), "{kept}");
    assert_eq!(lines, [crate::live::pi_kept::line(file.parent().unwrap())]);
    assert!(!root.path().join("npm/said.txt").exists());
    decoy.unchanged();
}

/// T-2455 finding 14: a version read that fails keeps Pi's exit code and both its streams,
/// masked, in the report folder.
#[test]
fn a_failed_version_read_keeps_pis_code_and_streams_masked_in_the_report_folder() {
    let (made, base) = test_base();
    let root = Root::made_in(&base, "t-pi-root").unwrap();
    let script = made.path().join("cli.sh");
    crate::door::write(
        &script,
        format!("echo 0.0.1; echo 'Pi failed: key {TOKEN_MARK} refused' >&2; exit 3\n"),
    )
    .unwrap();
    let own = OwnPi::with_launcher(pin(), root, Path::new("/bin/sh"), &script).unwrap();
    let reports = made.path().join("reports");
    let said = crate::live::pi_kept::keeping_in(&reports, || {
        OwnPi::say_its_version(&own).unwrap_err().to_string()
    });
    assert!(!said.contains("T2459MARK"), "{said}");
    let (file, kept) = kept_below(&reports);
    assert!(file.ends_with("version-pi.txt"), "{}", file.display());
    assert!(
        kept.contains("exit code: 3") && kept.contains("Pi failed"),
        "{kept}"
    );
    assert!(!kept.contains("T2459MARK"), "{kept}");
}

/// T-2462 finding 16: an install that fails at its version read, after the guard's first look,
/// ends the run on the guard's line, though no home of Pi's was made.
#[test]
fn a_version_read_that_fails_ends_the_run_on_the_guards_line() {
    // A decoy home of the test's own, inside its stand-in run, which the guard looks at.
    let home = crate::door::made("t-pi-owner-").unwrap();
    crate::door::write(
        home.path().join(".pi/agent/auth.json"),
        "{\"openrouter\":{\"type\":\"api_key\",\"key\":\"sk-or-decoy-key\"}}",
    )
    .unwrap();
    let (made, base) = test_base();
    let root = Root::made_in(&base, "t-pi-root").unwrap();
    let script = made.path().join("cli.sh");
    crate::door::write(&script, "echo 0.0.1\nexit 3\n").unwrap();
    let model = "openrouter/x".to_owned();
    let lasting = std::time::Duration::from_secs(3600);
    let reports = made.path().join("reports");
    let (failed, said) = crate::live::capturing(|| {
        crate::live::pi_kept::keeping_in(&reports, || {
            let before = crate::live::isolation::Isolation::pi_before_on(
                home.path(),
                home.path().join(".pi/agent"),
                std::slice::from_ref(&model),
                lasting,
            )
            .unwrap();
            crate::live::machine::installed_with(
                || {
                    let own =
                        OwnPi::with_launcher(pin(), root.clone(), Path::new("/bin/sh"), &script)?;
                    OwnPi::say_its_version(&own)?;
                    Ok(own)
                },
                before,
                home.path(),
                crate::door::source::Source::from(home.path()),
                model.clone(),
                lasting,
            )
            .map(|_| ())
            .unwrap_err()
            .to_string()
        })
    });
    assert!(failed.contains("did not say"), "{failed}");
    let guard: Vec<&String> = said
        .iter()
        .filter(|line| line.contains("the guard found the owner's Pi folder as it was"))
        .collect();
    assert_eq!(guard.len(), 1, "{said:?}");
}

/// T-2455 finding 14: with `--keep` the run's Pi root stays, marked kept so that no sweep takes it,
/// and no copy of a login is left in it: the windows' home and the install's own login are gone.
#[test]
fn a_kept_pi_root_is_marked_kept_and_holds_no_copy_of_a_login() {
    let (_made, base) = test_base();
    let root = Root::made_in(&base, crate::live::ground::PREFIX).unwrap();
    let home = crate::door::made_in(root.path(), crate::live::isolation::PREFIX).unwrap();
    crate::door::write(home.path().join("pi/agent/auth.json"), "{\"openai\":{}}").unwrap();
    crate::door::write(root.path().join("agent/auth.json"), "{}").unwrap();
    crate::door::write(root.path().join("program/release.json"), "{}").unwrap();
    let home = home.hand_on();
    let kept = root.keep_without_logins().unwrap();
    assert_eq!(kept, root.path());
    assert!(!home.exists(), "the windows' home is still there");
    assert!(!root.path().join("agent/auth.json").exists());
    assert!(root.path().join("program/release.json").is_file());
    assert!(root.path().join(crate::door::KEPT).is_file());
    drop(root);
    assert!(
        kept.join("program/release.json").is_file(),
        "the kept root went with the run"
    );
    crate::door::Door::of_run().remove_left_pi_root(&kept, true);
    assert!(kept.is_dir(), "the sweep took a kept root");
    assert!(crate::door::Door::of_run().remove_made(&kept).is_gone());
}

/// A root as a failed step leaves it, for `--keep`: a windows' home holding a login copy, a file
/// of the step's own beside the kit's, and the program's.
fn a_root_to_keep() -> (crate::door::Made, Root, PathBuf) {
    let (made, base) = test_base();
    let root = Root::made_in(&base, crate::live::ground::PREFIX).unwrap();
    let home = crate::door::made_in(root.path(), crate::live::isolation::PREFIX).unwrap();
    crate::door::write(home.path().join("pi/agent/auth.json"), "{\"openai\":{}}").unwrap();
    let home = home.hand_on();
    crate::door::write(root.path().join("program/release.json"), "{}").unwrap();
    crate::door::write(root.path().join("npm/cache/index"), "tarball bytes").unwrap();
    (made, root, home)
}

/// T-2471 finding 2: a clean-up that cannot list the root is a failure, not an empty one.
#[test]
fn a_root_that_cannot_be_listed_is_not_kept() {
    let (_made, root, home) = a_root_to_keep();
    let mode = |mode: u32| {
        crate::door::set_permissions(root.path(), std::fs::Permissions::from_mode(mode)).unwrap();
    };
    // Written and traversed, but not listed: the login copy cannot be found.
    mode(0o300);
    let kept = root.keep_without_logins();
    mode(0o700);
    assert_eq!(kept, None, "an unlisted root was kept");
    assert!(!root.path().join(crate::door::KEPT).is_file());
    assert!(home.join("pi/agent/auth.json").is_file());
}

/// T-2471 finding 2: a file the step wrote outside the kit's own places is masked, never kept
/// byte for byte; one that cannot be read or is no text fails the keep.
#[test]
fn a_kept_roots_other_files_are_masked_or_the_keep_fails() {
    const HELD: &str = "zq-root-held-value-with-no-shape";
    crate::live::pi_kept::hold(HELD);
    let (_made, root, _home) = a_root_to_keep();
    let log = root.path().join("npm/logs/step.log");
    crate::door::write(&log, format!("said {HELD} password=\"two words\"\n")).unwrap();
    let program = std::fs::read(root.path().join("program/release.json")).unwrap();
    assert_eq!(root.keep_without_logins().as_deref(), Some(root.path()));
    let kept = std::fs::read_to_string(&log).unwrap();
    assert!(
        !kept.contains(HELD) && !kept.contains("two words"),
        "{kept}"
    );
    assert_eq!(
        std::fs::metadata(&log).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::read(root.path().join("program/release.json")).unwrap(),
        program
    );
    drop(root);

    for broken in ["no text", "unreadable"] {
        let (_made, root, _home) = a_root_to_keep();
        let file = root.path().join("tmp/left");
        if broken == "no text" {
            crate::door::write(&file, [0xff_u8, 0xfe, 0x00]).unwrap();
        } else {
            crate::door::write(&file, "words").unwrap();
            crate::door::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        }
        assert_eq!(root.keep_without_logins(), None, "{broken}");
        assert!(!root.path().join(crate::door::KEPT).is_file(), "{broken}");
        if broken == "unreadable" {
            crate::door::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    }
}

/// T-2471 finding 5: the install's own search for Node and npm finds none inside the owner's Pi:
/// a decoy node and npm there are not looked at, and none is started.
#[test]
fn the_installs_search_for_node_finds_none_inside_the_owners_pi() {
    let home = crate::door::made("t-pi-owner-").unwrap();
    let pi = home.path().join(".pi");
    let bin = pi.join("agent/bin");
    for program in ["node", "npm"] {
        crate::door::write_executable(bin.join(program), "#!/bin/sh\necho v99.0.0\n").unwrap();
    }
    let path = bin.display().to_string();
    let found = Tools::found_outside(&path, ">=22.19.0", &version(), &[pi]);
    assert!(
        matches!(found, Err(PiSaid::NoProgram { program: "node" })),
        "{found:?}"
    );
}

/// T-2473: the install's search for Node and npm skips a relative entry of the path.
#[test]
fn the_installs_search_for_node_skips_a_relative_entry_of_the_path() {
    let home = crate::door::made("t-pi-owner-").unwrap();
    let bin = home.path().join("bin");
    for program in ["node", "npm"] {
        crate::door::write_executable(bin.join(program), "#!/bin/sh\necho v99.0.0\n").unwrap();
    }
    let here = std::env::current_dir().unwrap();
    let up: PathBuf = here.components().skip(1).map(|_| "..").collect();
    let relative = up.join(bin.strip_prefix("/").unwrap());
    assert!(relative.join("node").is_file());
    let found = Tools::found_outside(
        &relative.display().to_string(),
        ">=22.19.0",
        &version(),
        &[],
    );
    assert!(
        matches!(found, Err(PiSaid::NoProgram { program: "node" })),
        "{found:?}"
    );
}

// ----------------------------------------------------- row 2: the Admin daemon's path

/// The first `pi` of an environment's search path, as the kit finds it.
fn kits_lookup(env: &[(String, String)]) -> crate::Result<Option<PathBuf>> {
    let path = env
        .iter()
        .find(|(name, _)| name == "PATH")
        .map(|(_, value)| value.clone())
        .unwrap_or_default();
    Ok(crate::process::first_on_path("pi", &path, ".EXE"))
}

/// The product's lookup as `cf_harness::detect::harness_path` makes it, for a test: the first
/// `pi` on the path that the system would start (an executable file), else one in a tool folder.
fn products_lookup(env: &[(String, String)]) -> crate::Result<Option<PathBuf>> {
    let get = |wanted: &str| {
        env.iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    };
    let started = |file: &Path| {
        std::fs::metadata(file).is_ok_and(|meta| meta.is_file() && meta.mode() & 0o111 != 0)
    };
    let folders = std::env::split_paths(&get("PATH"))
        .chain(std::env::split_paths(&get("CONSENSFLOW_TOOL_FOLDERS")))
        .collect::<Vec<_>>();
    Ok(folders
        .into_iter()
        .map(|folder| folder.join("pi"))
        .find(|file| started(file)))
}

/// Row 2: where the product's own lookup disagrees with the path rule (the launcher no program
/// the system starts, a `pi` in a tool folder of the run's), `found` refuses the Admin daemon
/// before its first start; the path rule alone lets it through.
#[test]
fn the_admin_daemon_is_refused_where_the_products_own_lookup_finds_another_pi() {
    let pi = Recording::new();
    let home = pi.own.root().folder("admin-home").unwrap();
    let tools = pi.own.root().folder("tool-folder").unwrap();
    crate::door::write_executable(tools.join("pi"), "#!/bin/sh\nexit 0\n").unwrap();
    crate::door::set_permissions(pi.own.launcher(), std::fs::Permissions::from_mode(0o644))
        .unwrap();
    let mut vars = admin_vars(&pi.own.search_path(), &home);
    vars.push((
        "CONSENSFLOW_TOOL_FOLDERS".into(),
        tools.to_string_lossy().into_owned(),
    ));
    crate::daemon::admin_holds_with(&vars, crate::daemon::AdminPi::Own(&pi.own), &kits_lookup)
        .unwrap();
    let refused = crate::daemon::admin_holds_with(
        &vars,
        crate::daemon::AdminPi::Own(&pi.own),
        &products_lookup,
    )
    .unwrap_err()
    .to_string();
    assert_eq!(
        refused,
        PiSaid::Path {
            at: Starter::Admin,
            why: PathWhy::Found
        }
        .to_string()
    );
}

fn admin_vars(path: &str, home: &Path) -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = crate::standin_process::home_vars(home)
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_string_lossy().into_owned()))
        .collect();
    vars.push(("PATH".into(), path.into()));
    vars
}

/// Row 2: the Admin daemon's own final environment, tested apart from a seated rig: a decoy `pi`
/// saying the same version ahead of the run's on the path is refused before the daemon's first
/// start, and so is one in a later folder; the run's own path is admitted.
#[test]
fn the_admin_daemons_path_with_a_decoy_pi_ahead_or_later_is_refused_before_it_starts() {
    let pi = Recording::new();
    let decoy = Decoy::new();
    let home = pi.own.root().folder("admin-home").unwrap();
    let ours = pi.own.search_path();
    let ahead = format!("{}:{ours}", decoy.local_bin.display());
    let later = format!("{ours}:{}", decoy.node_bin.display());
    for (path, why) in [(&ahead, PathWhy::NotRuns), (&later, PathWhy::NotRuns)] {
        let refused = crate::daemon::admin_holds_with(
            &admin_vars(path, &home),
            crate::daemon::AdminPi::Own(&pi.own),
            &kits_lookup,
        )
        .unwrap_err()
        .to_string();
        assert_eq!(
            refused,
            PiSaid::Path {
                at: Starter::Admin,
                why
            }
            .to_string(),
            "{path}"
        );
    }
    // A decoy in a folder of the run's own is still another `pi`.
    let runs = pi.own.root().folder("decoy-bin").unwrap();
    crate::door::copy(decoy.node_bin.join("pi"), runs.join("pi")).unwrap();
    let refused = crate::daemon::admin_holds_with(
        &admin_vars(&format!("{}:{ours}", runs.display()), &home),
        crate::daemon::AdminPi::Own(&pi.own),
        &kits_lookup,
    )
    .unwrap_err()
    .to_string();
    assert_eq!(
        refused,
        PiSaid::Path {
            at: Starter::Admin,
            why: PathWhy::AnotherPi
        }
        .to_string()
    );
    crate::daemon::admin_holds_with(
        &admin_vars(&ours, &home),
        crate::daemon::AdminPi::Own(&pi.own),
        &kits_lookup,
    )
    .unwrap();
    assert_eq!(pi.lines(), Vec::<String>::new());
    decoy.unchanged();
}

/// Row 2: a no-Pi Admin daemon whose path holds a folder of the machine's (the decoy's
/// `.local/bin`) is refused without the sentinel first, and admitted with it.
#[test]
fn a_no_pi_admin_daemon_finds_the_sentinel_first_or_is_refused() {
    let decoy = Decoy::new();
    let made = crate::door::made("t-admin-").unwrap();
    let home = made.path().join("home");
    crate::door::make_dir(&home).unwrap();
    let machine = format!("{}:/usr/bin:/bin", decoy.local_bin.display());
    let refused = crate::daemon::admin_holds(
        &admin_vars(&machine, &home),
        crate::daemon::AdminPi::NoSeat(None),
    )
    .unwrap_err()
    .to_string();
    assert_eq!(
        refused,
        PiSaid::Path {
            at: Starter::Admin,
            why: PathWhy::Sentinel
        }
        .to_string()
    );
    let sentinel = Sentinel::written_in(&made.path().join("no-pi")).unwrap();
    let first = format!("{}:{machine}", sentinel.folder().display());
    crate::daemon::admin_holds(
        &admin_vars(&first, &home),
        crate::daemon::AdminPi::NoSeat(Some(&sentinel)),
    )
    .unwrap();
    decoy.unchanged();
}

// ------------------------------------------------------ row 9: a rig with no Pi seat

/// Row 9: the sentinel is the first `pi` of a no-Pi path that holds the decoy's `.local/bin`; it
/// exits 127 with no output; removed or changed, the next start is refused and never lets the
/// decoy stand in.
#[test]
fn the_sentinel_answers_127_silently_and_missing_or_changed_refuses_the_start() {
    let decoy = Decoy::new();
    let made = crate::door::made("t-sentinel-").unwrap();
    let sentinel = Sentinel::for_rig(made.path(), std::slice::from_ref(&decoy.local_bin))
        .unwrap()
        .expect("a path with a folder of the machine's has the sentinel");
    let path = format!(
        "{}:{}:/usr/bin:/bin",
        sentinel.folder().display(),
        decoy.local_bin.display()
    );
    let env = [("PATH".to_owned(), path.clone())];
    path_holds(&env, None, Some(&sentinel), Starter::Daemon).unwrap();
    let ran = Run::new("/bin/sh")
        .arg(sentinel.folder().join("pi"))
        .arg("--version")
        .run()
        .unwrap();
    assert_eq!(
        (ran.code, ran.stdout.as_str(), ran.stderr.as_str()),
        (Some(127), "", "")
    );
    crate::door::write(sentinel.folder().join("pi"), "#!/bin/sh\nexit 0\n").unwrap();
    assert_eq!(
        path_holds(&env, None, Some(&sentinel), Starter::Daemon),
        Err(PiSaid::Path {
            at: Starter::Daemon,
            why: PathWhy::Sentinel
        })
    );
    crate::door::remove(sentinel.folder().join("pi")).unwrap();
    assert_eq!(
        path_holds(&env, None, Some(&sentinel), Starter::Daemon),
        Err(PiSaid::Path {
            at: Starter::Daemon,
            why: PathWhy::Sentinel
        })
    );
    // A path of the run's and the system's alone needs none.
    assert_eq!(
        Sentinel::for_rig(made.path(), &[made.path().to_path_buf()])
            .unwrap()
            .map(|_| ()),
        None
    );
    decoy.unchanged();
}

// --------------------------------------------------------------- rows 5 and 7: the windows

/// The pane host's environment of a rig of `pi`'s: its homes below the root, its path the run's.
fn host_of(pi: &Recording) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let home = pi.own.root().folder("rig-home").unwrap();
    let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> =
        crate::standin_process::home_vars(&home)
            .into_iter()
            .filter(|(name, _)| !crate::door::spawn::PROFILE_HALVES.contains(name))
            .map(|(name, value)| (name.into(), value.into_os_string()))
            .collect();
    env.push(("PATH".into(), pi.own.search_path().into()));
    env.push(("PI_OFFLINE".into(), "1".into()));
    env
}

/// A window of the run's Pi, as the daemon or a case asks it: `argv` in `cwd`.
fn window(argv: &[String], cwd: &Path) -> Value {
    json!({ "id": "p1-w", "generation": 1, "argv": argv, "cwd": cwd, "env": {}, "dropEnv": [] })
}

fn admitted(pi: &Recording, argv: &[String], cwd: &Path) -> std::result::Result<(), String> {
    crate::door::window_admitted_in(&host_of(pi), &window(argv, cwd), Some(&pi.own))
}

fn launcher(pi: &Recording) -> String {
    pi.own.launcher().to_string_lossy().into_owned()
}

/// Row 5: the run's launcher in its ground opens; a decoy `pi`, a renamed copy of Pi's script and
/// a link to the launcher are each refused by the gate.
#[test]
fn a_pi_window_opens_only_as_the_runs_launcher_and_no_decoy_copy_or_link_of_it() {
    let pi = Recording::new();
    let decoy = Decoy::new();
    let ground = pi.own.ground().unwrap();
    admitted(&pi, &[launcher(&pi)], ground.path()).unwrap();
    let not_ours = PiSaid::NotTheRunsPi.to_string();
    let decoy_pi = decoy.node_bin.join("pi").to_string_lossy().into_owned();
    assert_eq!(
        admitted(&pi, &[decoy_pi], ground.path()),
        Err(not_ours.clone())
    );
    let copy = pi.own.root().folder("copies").unwrap().join("helper.sh");
    crate::door::copy(pi.own.marks[1].1.path(), &copy).unwrap();
    assert_eq!(
        admitted(&pi, &[copy.to_string_lossy().into_owned()], ground.path()),
        Err(not_ours.clone()),
        "a renamed copy of Pi's script"
    );
    assert_eq!(
        admitted(
            &pi,
            &["/bin/sh".into(), copy.to_string_lossy().into_owned()],
            ground.path()
        ),
        Err(not_ours.clone()),
        "Pi's script started by a program by its whole path"
    );
    let link = pi.own.root().folder("links").unwrap().join("pi");
    crate::door::symlink(pi.own.launcher(), &link).unwrap();
    assert_eq!(
        admitted(&pi, &[link.to_string_lossy().into_owned()], ground.path()),
        Err(not_ours)
    );
    assert_eq!(pi.lines(), Vec::<String>::new());
    decoy.unchanged();
}

/// Row 5: the launcher named by another spelling of its own path (through a linked folder, the
/// file itself no link) is refused: the window names the registered launcher by its whole path,
/// as it was registered, or it is no Pi of the run's.
#[test]
fn a_pi_window_naming_the_launcher_by_another_spelling_is_refused() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    let alias = pi.own.root().path().join("alias");
    crate::door::symlink(pi.own.root().path(), &alias).unwrap();
    let spelled = alias.join("bin/pi");
    assert_eq!(
        std::fs::canonicalize(&spelled).unwrap(),
        std::fs::canonicalize(pi.own.launcher()).unwrap()
    );
    assert_eq!(
        admitted(
            &pi,
            &[spelled.to_string_lossy().into_owned()],
            ground.path()
        ),
        Err(PiSaid::NotTheRunsPi.to_string())
    );
}

/// Row 5: a folder that is a link to a good folder, one that is not there, and one whose lookup
/// fails are each refused.
#[test]
fn a_pi_window_in_a_linked_missing_or_unreadable_folder_is_refused() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    let not = |why| Err(PiSaid::NotGround { why }.to_string());
    let link = pi.own.root().path().join("linked");
    crate::door::symlink(ground.path(), &link).unwrap();
    assert_eq!(admitted(&pi, &[launcher(&pi)], &link), not(NotGround::Link));
    assert_eq!(
        admitted(&pi, &[launcher(&pi)], &ground.path().join("not-there")),
        not(NotGround::Missing)
    );
    let shut = pi.own.root().folder("shut").unwrap();
    let inside = shut.join("inside");
    crate::door::make_dir(&inside).unwrap();
    crate::door::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).unwrap();
    let unreadable = admitted(&pi, &[launcher(&pi)], &inside);
    crate::door::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(unreadable, not(NotGround::Unreadable));
}

/// Row 5: `pi.helper` is no Pi: it opens as a plain program.
#[test]
fn a_program_called_pi_helper_opens_as_a_plain_program() {
    let pi = Recording::new();
    let helper = pi.own.root().folder("tools").unwrap().join("pi.helper");
    crate::door::write(&helper, "#!/bin/sh\nexit 0\n").unwrap();
    crate::door::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let outside = pi.own.root().folder("not-ground").unwrap();
    admitted(&pi, &[helper.to_string_lossy().into_owned()], &outside).unwrap();
}

/// Row 5: a word outside the launch's table, and an extension named outside the run, are refused;
/// the launch's own words (a member's, a resumed one's) are admitted.
#[test]
fn a_pi_window_with_a_word_outside_the_table_or_a_file_outside_the_run_is_refused() {
    let pi = Recording::new();
    let decoy = Decoy::new();
    let ground = pi.own.ground().unwrap();
    let files = pi.own.root().folder("launch").unwrap();
    for name in ["ext.mjs", "role.md", "append.md"] {
        crate::door::write(files.join(name), "x").unwrap();
    }
    let file = |name: &str| files.join(name).to_string_lossy().into_owned();
    let member = |extension: String| -> Vec<String> {
        vec![
            launcher(&pi),
            "--extension".into(),
            extension,
            "--skill".into(),
            file("role.md"),
            "--append-system-prompt".into(),
            file("append.md"),
            "--session-id".into(),
            "cf-1-w-abcd".into(),
            "--model".into(),
            "openai/gpt-5.6-luna".into(),
            "--thinking".into(),
            "low".into(),
            "--approve".into(),
        ]
    };
    admitted(&pi, &member(file("ext.mjs")), ground.path()).unwrap();
    let outside = decoy.home.join(".pi/agent/extensions/decoy.ts");
    assert_eq!(
        admitted(
            &pi,
            &member(outside.to_string_lossy().into_owned()),
            ground.path()
        ),
        Err(PiSaid::WordFile {
            flag: "--extension"
        }
        .to_string())
    );
    // An agent folder that is not the window's own is refused.
    let mut agent = member(file("ext.mjs"));
    agent.extend([
        "--agent-dir".into(),
        decoy.home.join(".pi/agent").to_string_lossy().into_owned(),
    ]);
    assert_eq!(
        admitted(&pi, &agent, ground.path()),
        Err(PiSaid::WordFile {
            flag: "--agent-dir"
        }
        .to_string())
    );
    let mut unknown = member(file("ext.mjs"));
    unknown.extend(["--session-dir".into(), "/tmp".into()]);
    assert_eq!(
        admitted(&pi, &unknown, ground.path()),
        Err(PiSaid::UnknownWord.to_string())
    );
    decoy.unchanged();
}

/// Row 7: the parity case's two windows are each judged by their own entry: only the bare window
/// given a bad folder is refused while the member's opens, then the other way round.
#[test]
fn the_parity_cases_bare_window_and_member_are_each_refused_by_their_own_folder() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    let bad = pi.own.root().path().join("outside-ground-link");
    crate::door::symlink(ground.path(), &bad).unwrap();
    let bare = vec![launcher(&pi)];
    let member = vec![
        launcher(&pi),
        "--session-id".into(),
        "cf-2-m".into(),
        "--approve".into(),
    ];
    let link = Err(PiSaid::NotGround {
        why: NotGround::Link,
    }
    .to_string());
    assert_eq!(admitted(&pi, &bare, &bad), link);
    admitted(&pi, &member, ground.path()).unwrap();
    admitted(&pi, &bare, ground.path()).unwrap();
    assert_eq!(admitted(&pi, &member, &bad), link);
}

/// Row 10, at the relay: a legal rig of the run's Pi refuses a window of another real harness
/// (an added or a switched seat), and a rig that seated no Pi refuses a Pi window.
#[test]
fn the_relay_refuses_another_real_harness_in_a_pi_rig_and_a_pi_in_a_rig_with_none() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    let wrapper = pi
        .own
        .root()
        .folder("wrappers")
        .unwrap()
        .join("claude-isolated");
    crate::door::write(&wrapper, "#!/bin/sh\nexit 0\n").unwrap();
    crate::door::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    crate::door::register_wrapper(&wrapper, "claude");
    let host = host_of(&pi);
    let mut host_claude = host.clone();
    host_claude.push(("DISABLE_AUTOUPDATER".into(), "1".into()));
    host_claude.push(("DISABLE_UPDATES".into(), "1".into()));
    let body = window(&[wrapper.to_string_lossy().into_owned()], ground.path());
    assert_eq!(
        crate::door::window_admitted_in(&host_claude, &body, Some(&pi.own)),
        Err(PiSaid::MixedAtRelay {
            other: crate::live::Harness::Claude
        }
        .to_string())
    );
    assert_eq!(
        crate::door::window_admitted_in(&host, &window(&[launcher(&pi)], ground.path()), None),
        Err(PiSaid::NoRunsPi.to_string())
    );
}

/// Row 5: a held request whose folder is made a link before its release is refused at the
/// release, and the pane host never has it.
#[test]
fn a_held_pi_window_whose_folder_changed_before_its_release_is_refused_then() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    let folder = ground.path().join("held");
    crate::door::make_dir(&folder).unwrap();
    let (shared, host, to_host, daemon, to_daemon) =
        crate::rig::route_tests::sinks_over(host_of(&pi));
    let shared = shared.seating(Some(Arc::clone(&pi.own)));
    shared.hold_open("p1-w", crate::rig::Held::TheRequest);
    let open = json!({ "v": 1, "id": "n-1", "kind": "req", "op": "pane.open",
        "body": window(&[launcher(&pi)], &folder) });
    shared.route_daemon(&open.to_string(), &host, &daemon);
    assert!(shared.open_held().is_some(), "the request was held");
    crate::door::remove(&folder).unwrap();
    crate::door::symlink(pi.own.root().folder("elsewhere").unwrap(), &folder).unwrap();
    assert!(shared.let_open_go(&host, &daemon));
    let answer = to_daemon
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("the daemon was not answered");
    assert!(
        answer.contains("\"ok\":false") && answer.contains("is a link"),
        "{answer}"
    );
    assert!(
        to_host
            .recv_timeout(std::time::Duration::from_millis(300))
            .is_err(),
        "the pane host was sent the held window"
    );
}

// ---------------------------------------------------------------- row 6: the helper

/// Row 6: the helper's own environment and its question's differ: a decoy first on the question's
/// path only is refused before the read starts; the run's own question builds a helper that runs
/// in the ground.
#[test]
fn a_pi_question_with_a_decoy_first_on_its_own_path_is_refused_before_the_helper_starts() {
    let pi = Recording::new();
    let decoy = Decoy::new();
    let home = pi.own.root().folder("question-home").unwrap();
    let mut env = serde_json::Map::new();
    for (name, value) in crate::standin_process::home_vars(&home) {
        env.insert(name.to_owned(), json!(value));
    }
    env.insert(
        "PATH".into(),
        json!(format!(
            "{}:{}",
            decoy.node_bin.display(),
            pi.own.search_path()
        )),
    );
    let body = json!({ "op": "models", "kind": "pi", "env": env });
    let helper = Run::new(pi.own.root().path().join("helper-that-is-never-started"));
    let refused = crate::live::ask::pi_helper_for(helper, &body)
        .unwrap_err()
        .to_string();
    assert_eq!(
        refused,
        PiSaid::Path {
            at: Starter::Question,
            why: PathWhy::NotFirst
        }
        .to_string()
    );
    let mut ours = body.clone();
    ours["env"]["PATH"] = json!(pi.own.search_path());
    let helper = Run::new(pi.own.root().path().join("helper-that-is-never-started"));
    let run = crate::live::ask::pi_helper_for(helper, &ours).unwrap();
    assert_eq!(run.working_folder(), Some(pi.own.ground().unwrap().path()));
    assert_eq!(pi.lines(), Vec::<String>::new());
    decoy.unchanged();
}

// ------------------------------------------------- rows 12 and 16: the seal and the plain start

/// Row 12: a start of the run's Pi given a variable that configures npm, or one that preloads code
/// into Node, is refused with no launch.
#[test]
fn a_pi_start_given_npm_config_or_a_node_preload_is_refused_with_no_launch() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    for (name, value) in [
        ("npm_config_cache", "/somewhere"),
        ("NPM_CONFIG_PREFIX", "/somewhere"),
        ("NODE_OPTIONS", "--require /somewhere/x.js"),
        ("NODE_PATH", "/somewhere"),
    ] {
        let refused = Run::pi(&pi.own, &ground)
            .var(name, value)
            .arg("--version")
            .run()
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("configures npm") || refused.contains("preloads code into Node"),
            "{name}: {refused}"
        );
        assert!(!refused.contains("somewhere"), "{refused}");
    }
    assert_eq!(pi.lines(), Vec::<String>::new());
}

/// What configures npm or preloads code into Node, each with the words it is refused in.
const NPM_AND_NODE: [(&str, &str); 4] = [
    (
        "npm_config_prefix",
        "a variable that configures npm is given",
    ),
    (
        "NODE_OPTIONS",
        "a variable that preloads code into Node is given",
    ),
    (
        "NODE_PATH",
        "a variable that preloads code into Node is given",
    ),
    (
        "NODE_REPL_EXTERNAL_MODULE",
        "a variable that preloads code into Node is given",
    ),
];

/// A question of `kind`'s models whose environment is `home`'s and holds `name`.
fn question_given(kind: &str, home: &Path, name: &str) -> Value {
    let mut env = serde_json::Map::new();
    for (home_name, value) in crate::standin_process::home_vars(home) {
        env.insert(home_name.to_owned(), json!(value));
    }
    env.insert(name.to_owned(), json!("/somewhere"));
    json!({ "op": "models", "kind": kind, "env": env })
}

/// Row 12, the other side: many a person's machine sets one of these, and a start, a window or a
/// question that is no Pi's takes it.
#[test]
fn what_is_no_pis_takes_npm_configuration_and_node_preloads() {
    let pi = Recording::new();
    let home = pi.own.root().folder("question-home").unwrap();
    for (name, _) in NPM_AND_NODE {
        Run::new("/bin/sh")
            .var(name, "/somewhere")
            .environment()
            .unwrap_or_else(|refused| panic!("a start given {name}: {refused}"));
        let mut host = host_of(&pi);
        host.push((name.into(), "/somewhere".into()));
        let body = window(&["/bin/sh".to_owned()], &home);
        crate::door::window_admitted(&host, &body)
            .unwrap_or_else(|refused| panic!("a window given {name}: {refused}"));
        let mut body = question_given("codex", &home, name);
        crate::live::ask::question_sealed(&mut body)
            .unwrap_or_else(|refused| panic!("Codex's question given {name}: {refused}"));
    }
}

/// Row 12: a window of the run's Pi, a daemon that starts it and a helper's question of Pi, each
/// given a variable that configures npm or preloads code into Node, is refused.
#[test]
fn a_pi_window_daemon_or_question_given_npm_config_or_a_node_preload_is_refused() {
    let pi = Recording::new();
    let ground = pi.own.ground().unwrap();
    let home = pi.own.root().folder("question-home").unwrap();
    for (name, words) in NPM_AND_NODE {
        let mut host = host_of(&pi);
        host.push((name.into(), "/somewhere".into()));
        let body = window(&[launcher(&pi)], ground.path());
        assert_eq!(
            crate::door::window_admitted_in(&host, &body, Some(&pi.own)),
            Err(words.to_owned()),
            "the window, {name}"
        );
        let mut vars = admin_vars(&pi.own.search_path(), &home);
        vars.push((name.to_owned(), "/somewhere".to_owned()));
        let refused = crate::daemon::admin_holds_with(
            &vars,
            crate::daemon::AdminPi::Own(&pi.own),
            &kits_lookup,
        )
        .expect_err(name)
        .to_string();
        assert!(refused.contains(words), "the daemon, {name}: {refused}");
        for op in ["models", "pi_launch"] {
            let mut body = question_given("pi", &home, name);
            body["op"] = json!(op);
            let refused = crate::live::ask::question_sealed(&mut body)
                .expect_err(name)
                .to_string();
            assert!(
                refused.ends_with(&format!("the question {op} is not asked: {words}")),
                "{refused}"
            );
        }
    }
    assert_eq!(pi.lines(), Vec::<String>::new());
}

/// Row 16: a plain start of a decoy `pi`, and of the run's Pi's script by the shell, is refused as
/// no Pi of the run's, and nothing starts.
#[test]
fn a_plain_start_of_a_pi_or_of_pis_script_is_refused_as_no_pi_of_the_runs() {
    let pi = Recording::new();
    let decoy = Decoy::new();
    let said = PiSaid::NotTheRunsPi.to_string();
    let refused = Run::new(decoy.node_bin.join("pi"))
        .arg("--version")
        .run()
        .unwrap_err()
        .to_string();
    assert_eq!(refused, said);
    let refused = Run::new("/bin/sh")
        .arg(pi.own.marks[1].1.path())
        .arg("--version")
        .run()
        .unwrap_err()
        .to_string();
    assert_eq!(refused, said);
    assert_eq!(pi.lines(), Vec::<String>::new());
    decoy.unchanged();
}

/// Row 6: a question whose path finds the run's launcher first and a decoy later is refused by the
/// path rule before the helper starts.
#[test]
fn a_pi_question_with_a_decoy_later_on_its_path_is_refused_before_the_helper_starts() {
    let pi = Recording::new();
    let decoy = Decoy::new();
    let home = pi.own.root().folder("question-home").unwrap();
    let mut env = serde_json::Map::new();
    for (name, value) in crate::standin_process::home_vars(&home) {
        env.insert(name.to_owned(), json!(value));
    }
    env.insert(
        "PATH".into(),
        json!(format!(
            "{}:{}",
            pi.own.search_path(),
            decoy.node_bin.display()
        )),
    );
    let body = json!({ "op": "models", "kind": "pi", "env": env });
    let helper = Run::new(pi.own.root().path().join("helper-that-is-never-started"));
    let refused = crate::live::ask::pi_helper_for(helper, &body)
        .unwrap_err()
        .to_string();
    assert_eq!(
        refused,
        PiSaid::Path {
            at: Starter::Question,
            why: PathWhy::NotRuns
        }
        .to_string()
    );
    decoy.unchanged();
}

// --------------------------------------------------------------- section 1: the pin's rules

/// Section 1: `--pi` names the pin or `newest` where the newest is the pin; any other version is
/// refused in fixed words; a release's check refuses a pin behind the newest, or one the service
/// did not answer for; and the pin runs only on a platform `proved` names.
#[test]
fn the_pin_is_asked_by_its_version_or_newest_and_a_release_check_refuses_one_behind() {
    let pin = Pin {
        version: "1.7.0".into(),
        proved: vec![platform().to_owned()],
        ..pin().clone()
    };
    assert_eq!(pin.asked(None, None), Ok(()));
    assert_eq!(pin.asked(Some("1.7.0"), None), Ok(()));
    assert_eq!(pin.asked(Some("newest"), Some("1.7.0")), Ok(()));
    for (asked, newest) in [
        (Some("1.8.0"), None),
        (Some("newest"), Some("1.8.0")),
        (Some("newest"), None),
    ] {
        let said = pin.asked(asked, newest).unwrap_err();
        assert_eq!(
            said,
            PiSaid::NotThePin {
                pin: "1.7.0".into()
            }
        );
        assert!(!said.to_string().contains("1.8.0"), "{said}");
    }
    assert_eq!(pin.current(false, None), Ok(()));
    assert_eq!(pin.current(true, Some("1.7.0")), Ok(()));
    for newest in [Some("1.8.0"), None] {
        assert_eq!(
            pin.current(true, newest),
            Err(PiSaid::PinBehind {
                pin: "1.7.0".into()
            })
        );
    }
    pin.proved_here().unwrap();
    let unproved = Pin {
        proved: Vec::new(),
        ..pin.clone()
    };
    assert!(matches!(
        unproved.proved_here(),
        Err(PiSaid::NotProvedHere { .. })
    ));
}

// ------------------------------------------- a root a killed run leaves (the sweep, round 2)

/// The variable that makes [`a_run_s_child_that_makes_a_pi_root`] a run that makes a root and
/// its seed and then waits to be killed.
const ROOT_CHILD: &str = "CF_K4_PI_ROOT_CHILD";

/// The file the child says its root in.
const ROOT_SAID: &str = "CF_K4_PI_ROOT_SAID";

/// Not a case by itself: started by the test below as its own child, with [`ROOT_CHILD`] naming
/// a base, it makes a Pi root there named for its process, writes a seed in the root's agent
/// folder, says the root on its output, and waits on its input until it is killed.
#[test]
fn a_run_s_child_that_makes_a_pi_root() {
    let Some(base) = crate::process::own_var(ROOT_CHILD) else {
        return;
    };
    let base = Base::chosen(
        Some(Path::new(&base)),
        &std::env::temp_dir(),
        Path::new("/no-such-home-of-the-test"),
        &Looks::door(),
    )
    .unwrap();
    let root = Root::made_in(
        &base,
        &format!("{}{}", crate::live::ground::PREFIX, std::process::id()),
    )
    .unwrap();
    crate::door::write(
        root.path().join("agent/auth.json"),
        r#"{"openai":{"type":"oauth","access":"a-copied-access","expires":1}}"#,
    )
    .unwrap();
    // Said in a file the parent named, beside the base: what the parent waits on.
    let said = Path::new(&crate::process::own_var(ROOT_SAID).unwrap()).to_path_buf();
    // A file the caller named, made new by the door: the child's own folders are its root alone.
    let mut file = crate::door::made_file(&said).unwrap();
    std::io::Write::write_all(&mut file, root.path().to_string_lossy().as_bytes()).unwrap();
    drop(file);
    let mut held = String::new();
    let _ = std::io::stdin().read_line(&mut held);
    std::mem::forget(root);
}

/// Round 2, finding 8: a run killed after its seed leaves its Pi root, with the login copy in
/// it; `live sweep` lists that root, named for the run's process, and once the process is gone
/// and nothing uses it, takes it through the door and says so.
///
/// On the Mac alone: the kit's Pi is proved there, and the sweep reads the processes of a Mac and
/// of Windows only, so elsewhere it rightly leaves a root it cannot see is unused.
#[test]
#[cfg(target_os = "macos")]
#[allow(clippy::disallowed_methods)] // The sweep reads a folder's age against the files' clock.
fn a_pi_root_a_killed_run_left_is_listed_by_the_sweep_and_taken() {
    let (made, base) = test_base();
    let said = made.path().join("root-said.txt");
    // The child makes a root and a seed, then waits to be killed: over twice what the wait
    // for its word below gives it.
    let mut child = crate::process::case_of(
        std::env::current_exe().unwrap(),
        "live::own_pi::tests::a_run_s_child_that_makes_a_pi_root",
        std::time::Duration::from_secs(150),
    )
    .args(["--test-threads=1"])
    .var(ROOT_CHILD, base.path())
    .var(ROOT_SAID, &said)
    .spawn()
    .unwrap();
    // What the child says: its root, once its seed is written; a child that ends first says none.
    let mut root = None;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while root.is_none() && std::time::Instant::now() < until && !child.has_exited() {
        root = std::fs::read_to_string(&said)
            .ok()
            .filter(|text| !text.is_empty())
            .map(PathBuf::from);
        std::thread::yield_now();
    }
    let root = root.unwrap_or_else(|| {
        let mut out = String::new();
        if let Some(mut output) = child.take_output() {
            let _ = std::io::Read::read_to_string(&mut output, &mut out);
        }
        panic!("the child said no root: {out} {}", child.errors())
    });
    assert!(
        root.join("agent/auth.json").is_file(),
        "the seed is not there"
    );
    child.kill();
    let found = crate::rig::sweep::listing(
        base.path(),
        Path::new("/no-such-live-folder"),
        std::time::SystemTime::now(),
        std::time::Duration::ZERO,
    );
    let left = found
        .iter()
        .find(|left| left.path == root)
        .unwrap_or_else(|| panic!("the sweep does not list the root: {found:?}"));
    assert_eq!(left.kind, crate::rig::sweep::Kind::PiRoot);
    assert!(matches!(left.run, Some((_, false))), "{:?}", left.run);
    // Only this case's root: a sweep in a test takes nothing of another run's.
    let mine: Vec<_> = found.into_iter().filter(|left| left.path == root).collect();
    let taken = crate::rig::sweep::take_pi_roots(&mine);
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert!(taken[0].1.is_gone(), "{:?}", taken[0].1);
    assert!(!root.exists(), "the root is still there");
}
