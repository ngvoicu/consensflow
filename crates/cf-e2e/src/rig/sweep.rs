//! What earlier runs left, listed, and of it one kind taken (T-1557, T-1592, K4). A run's own
//! folders go with the run, but a run that was killed, or one asked to keep its folders
//! (`CONSENSFLOW_LIVE_KEEP`), leaves them, and a folder that looks left may be another run's at work
//! or its evidence. So a rig's start counts the rig folders older than a day in the folder it makes
//! its own in ([`homes`]), a login copy's or a harness home's start counts the copies of earlier
//! runs and says so once ([`say_copies`]), and `cargo xtask live sweep` ([`listing`]) says of every
//! folder there is what it is, how old, and why a person might keep it; a person removes what they
//! choose. The one kind the sweep takes is a dead run's Pi root ([`take_pi_roots`]), which holds a
//! copy of a Pi login: only where it holds that run's own mark for that very folder, is not marked
//! kept, the protected roots allow it, its run is gone and no process uses it; any other is left,
//! and why is said.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use crate::door::{KEPT, RIG_PREFIX};

mod usage;

pub use usage::Table;

/// How old a home is before a rig's start counts it.
pub const OLDER: Duration = Duration::from_secs(24 * 60 * 60);

/// Says how many rig folders older than a day stand in `folder`, when any do.
// The time of day is read in one place of the product ([`cf_base::time`]), which this crate
// does not depend on: the age of a folder is read against the clock its files are stamped by.
#[allow(clippy::disallowed_methods, clippy::print_stderr)] // Said in the output of the run.
pub(super) fn homes(folder: &Path) -> usize {
    let count = older(folder, SystemTime::now(), OLDER).len();
    if count > 0 {
        eprintln!(
            "{count} older rig folder{} stand{} in {}; `cargo xtask live sweep` lists them and \
             what each is: a person removes the ones nobody needs",
            if count == 1 { "" } else { "s" },
            if count == 1 { "s" } else { "" },
            folder.display()
        );
    }
    count
}

/// The rig folders in `folder` (named as a rig names its folder, a folder itself and not a link
/// or a report) last changed more than `older` before `now`. Nothing of them is read or taken.
pub fn older(folder: &Path, now: SystemTime, older: Duration) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with(RIG_PREFIX) && !name.ends_with("-left.txt")
        })
        .filter_map(|entry| {
            // The entry itself, not what a link leads to: a link is none of the rig's.
            let found = std::fs::symlink_metadata(entry.path()).ok()?;
            let age = now.duration_since(found.modified().ok()?).ok()?;
            (found.is_dir() && age > older).then(|| entry.path())
        })
        .collect();
    found.sort();
    found
}

/// What a folder an earlier run left is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A rig's folder: its home, its board's files and the workspace of its windows.
    Rig,
    /// A copy of Claude Code's login a run made for its windows to run on.
    LoginCopy,
    /// A home a run made for the windows of a harness, with a copy of its login in it.
    HarnessHome,
    /// A project folder of a live case, below `~/.consensflow-candidate/live`.
    Project,
    /// The root of a run's own Pi: its program, and a copy of one Pi login (K4).
    PiRoot,
}

impl Kind {
    /// What a person is told of it.
    fn is(self) -> &'static str {
        match self {
            Kind::Rig => "the folder of a rig a run started: its home, its board and its windows' workspace",
            Kind::LoginCopy => "a copy of Claude Code's login, made for a run's windows: it holds a login",
            Kind::HarnessHome => "a home a run made for a harness's windows: it holds a copy of that harness's login",
            Kind::Project => "the project folder of a live case: the brief it was given and what the case wrote there",
            Kind::PiRoot => "the root of a run's own Pi: its program, and a copy of one Pi login (taken only where it holds its run's own mark, is not marked kept, its run is gone and nothing uses it)",
        }
    }
}

/// What the machine says of the processes that use a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Used {
    /// None was asked: the machine's processes were not read.
    NotAsked,
    /// A process works in it or names it.
    Yes,
    /// No process does.
    No,
    /// The machine's processes could not be read, and why.
    Unread(String),
}

/// A folder an earlier run left, and what is known of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    pub path: PathBuf,
    pub kind: Kind,
    /// How long ago it last changed, where the machine says.
    pub age: Option<Duration>,
    /// What its mark [`KEPT`] says, where it has one.
    pub kept: Option<String>,
    /// The process a login copy or a harness home is named for, and whether it is there.
    pub run: Option<(u32, bool)>,
    pub used: Used,
}

impl Left {
    /// What a person is told of it: its path, what it is, and why they might keep it.
    pub fn says(&self) -> String {
        let age = self
            .age
            .map_or("of an age the machine does not say".to_owned(), |age| {
                format!("{:.1} days old", age.as_secs_f64() / 86_400.0)
            });
        let mut keep = Vec::new();
        match &self.kept {
            Some(why) => keep.push(format!(
                "it is marked kept (\"{}\"): a person or a run left it to be looked at",
                why.trim()
            )),
            None => keep.push("it is not marked kept".to_owned()),
        }
        match self.run {
            Some((pid, true)) => keep.push(format!(
                "its run (process {pid}) is there, and may be at work"
            )),
            Some((pid, false)) => keep.push(format!("its run (process {pid}) is gone")),
            None => {}
        }
        match &self.used {
            Used::NotAsked => {}
            Used::Yes => keep.push(
                "a process works in it or names it, so a run may be at work there".to_owned(),
            ),
            Used::No => keep.push("no process works in it or names it".to_owned()),
            Used::Unread(why) => keep.push(format!(
                "whether a process uses it could not be read ({why})"
            )),
        }
        if self.age.is_some_and(|age| age < OLDER) {
            keep.push("it changed less than a day ago".to_owned());
        }
        format!(
            "{}\n    {}; {age}\n    {}",
            self.path.display(),
            self.kind.is(),
            keep.join("; ")
        )
    }
}

/// The folders earlier runs left in the temp folder `temp` (rig folders, login copies, harness
/// homes) and in the live folder `live` (project folders), each last changed at least `older`
/// before `now`, with what the machine says of the processes that use them. Nothing is changed.
pub fn listing(temp: &Path, live: &Path, now: SystemTime, older: Duration) -> Vec<Left> {
    let mut found = in_temp(temp, now, older, true);
    // A run's Pi root may be in the system's shared place, where the temp folder is below the
    // home (K4 section 4).
    let shared = Path::new("/tmp");
    if cfg!(unix)
        && temp != shared
        && std::fs::canonicalize(temp).ok() != std::fs::canonicalize(shared).ok()
    {
        found.extend(
            in_temp(shared, now, older, false)
                .into_iter()
                .filter(|left| left.kind == Kind::PiRoot),
        );
    }
    found.extend(in_live(live, now, older));
    let table = Table::read();
    for left in &mut found {
        left.used = match &table {
            Ok(table) if table.uses(&left.path) => Used::Yes,
            Ok(_) => Used::No,
            Err(why) => Used::Unread(why.clone()),
        };
    }
    found
}

/// Takes each Pi root of `found` whose run is gone and that no process uses, through the door: it
/// holds a copy of a login, and no person is asked to find it (K4). What came of each.
pub fn take_pi_roots(found: &[Left]) -> Vec<(PathBuf, crate::door::Removed)> {
    found
        .iter()
        .filter(|left| left.kind == Kind::PiRoot && matches!(left.run, Some((_, false))))
        .map(|left| {
            let removed =
                crate::door::Door::of_run().remove_left_pi_root(&left.path, left.used == Used::No);
            (left.path.clone(), removed)
        })
        .collect()
}

/// What names in `temp` are an earlier run's: by the name a rig, a login copy or a harness home
/// is given, a folder itself and not a link or a report.
fn in_temp(temp: &Path, now: SystemTime, older: Duration, with_rigs: bool) -> Vec<Left> {
    let Ok(entries) = std::fs::read_dir(temp) else {
        return Vec::new();
    };
    let mut found: Vec<Left> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = if with_rigs && name.starts_with(RIG_PREFIX) && !name.ends_with("-left.txt")
            {
                Kind::Rig
            } else if name.starts_with(crate::live::login::PREFIX) {
                Kind::LoginCopy
            } else if name.starts_with(crate::live::isolation::PREFIX) {
                Kind::HarnessHome
            } else if name.starts_with(crate::live::ground::PREFIX) {
                Kind::PiRoot
            } else {
                return None;
            };
            let run = match kind {
                Kind::LoginCopy => Some(crate::live::login::PREFIX),
                Kind::HarnessHome => Some(crate::live::isolation::PREFIX),
                Kind::PiRoot => Some(crate::live::ground::PREFIX),
                _ => None,
            }
            .and_then(|prefix| name.strip_prefix(prefix))
            .and_then(|rest| rest.split('-').next())
            .and_then(|id| id.parse::<u32>().ok())
            .map(|pid| (pid, crate::process::is_alive(pid)));
            left(&entry.path(), kind, now, older, run)
        })
        .collect();
    found.sort_by(|one, other| (one.kind, &one.path).cmp(&(other.kind, &other.path)));
    found
}

/// The project folders in `live`.
fn in_live(live: &Path, now: SystemTime, older: Duration) -> Vec<Left> {
    let Ok(entries) = std::fs::read_dir(live) else {
        return Vec::new();
    };
    let mut found: Vec<Left> = entries
        .flatten()
        .filter_map(|entry| left(&entry.path(), Kind::Project, now, older, None))
        .collect();
    found.sort_by(|one, other| one.path.cmp(&other.path));
    found
}

/// `path` as a left folder, where it is a folder itself (a link is none of the run's) at least
/// `older` old.
fn left(
    path: &Path,
    kind: Kind,
    now: SystemTime,
    older: Duration,
    run: Option<(u32, bool)>,
) -> Option<Left> {
    let found = std::fs::symlink_metadata(path).ok()?;
    if !found.is_dir() {
        return None;
    }
    let age = found
        .modified()
        .ok()
        .and_then(|changed| now.duration_since(changed).ok());
    if age.is_some_and(|age| age < older) {
        return None;
    }
    Some(Left {
        path: path.to_path_buf(),
        kind,
        age,
        kept: std::fs::read_to_string(path.join(KEPT)).ok(),
        run,
        used: Used::NotAsked,
    })
}

/// The parents [`say_copies`] has said for, in this process.
static SAID: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

/// Says, once for this process and `parent`, how many login copies, harness homes and Pi roots of
/// earlier runs stand in `parent` (the temp folder a run makes its own in), and that this run takes
/// none: a copy of a run that is gone may be in use by a harness that run detached, or be its
/// evidence, and holds a login (`cargo xtask live sweep` lists them, and takes a dead run's marked
/// Pi root). Said in a line, and answers how many it said. The processes of the machine are not
/// read.
#[allow(clippy::disallowed_methods, clippy::print_stderr)] // Said in the output of the run.
pub fn say_copies(parent: &Path) -> usize {
    let first = SAID
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(parent.to_path_buf());
    if !first {
        return 0;
    }
    let own = std::process::id();
    let found: Vec<Left> = in_temp(parent, SystemTime::now(), Duration::ZERO, false)
        .into_iter()
        .filter(|copy| copy.run.is_none_or(|(pid, _)| pid != own))
        .collect();
    if found.is_empty() {
        return 0;
    }
    let gone = found
        .iter()
        .filter(|copy| copy.run.is_some_and(|(_, there)| !there))
        .count();
    let names: Vec<String> = found
        .iter()
        .take(5)
        .filter_map(|copy| copy.path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    eprintln!(
        "{} login cop{} of earlier runs stand{} in {} ({gone} of runs that are gone): {}{}; this run \
         takes none, and `cargo xtask live sweep` says what each is",
        found.len(),
        if found.len() == 1 { "y" } else { "ies" },
        if found.len() == 1 { "s" } else { "" },
        parent.display(),
        names.join(", "),
        if found.len() > names.len() {
            format!(" and {} more", found.len() - names.len())
        } else {
            String::new()
        }
    );
    found.len()
}

// A test stamps its folders by the clock the count reads their ages against.
#[allow(clippy::disallowed_methods)]
#[cfg(test)]
mod tests {

    use super::*;

    const DAY: Duration = OLDER;

    /// K4 round 2: a Pi root named for a process that is gone is listed as one, its run gone,
    /// and once no process uses it, taken through the door; a root of a live process is left.
    #[cfg(unix)]
    #[test]
    fn a_dead_runs_pi_root_is_listed_and_taken_and_a_live_runs_is_left() {
        let folder = crate::door::made("t-").unwrap();
        let mut ended = crate::process::Run::new("/bin/sh")
            .args(["-c", "exit 0"])
            .closed_input()
            .spawn()
            .unwrap();
        let gone = ended.id();
        ended.wait(Duration::from_secs(30)).unwrap();
        let dead = folder
            .path()
            .join(format!("{}{gone}-a", crate::live::ground::PREFIX));
        let live = folder.path().join(format!(
            "{}{}-b",
            crate::live::ground::PREFIX,
            std::process::id()
        ));
        for (root, pid) in [(&dead, gone), (&live, std::process::id())] {
            marked_root(root, pid);
        }
        let mut found = in_temp(folder.path(), SystemTime::now(), Duration::ZERO, true);
        found.retain(|left| left.path == dead || left.path == live);
        assert_eq!(found.len(), 2, "{found:?}");
        for left in &mut found {
            assert_eq!(left.kind, Kind::PiRoot, "{left:?}");
            left.used = Used::No;
        }
        let taken = take_pi_roots(&found);
        assert_eq!(taken.len(), 1, "{taken:?}");
        assert_eq!(taken[0].0, dead);
        assert!(taken[0].1.is_gone(), "{:?}", taken[0].1);
        assert!(!dead.exists() && live.exists());
        // The door holds it too, asked of the live run's marked root directly.
        let direct = crate::door::Door::of_run().remove_left_pi_root(&live, true);
        assert_eq!(direct.said(), "left: the run that made it is still there");
        assert!(live.join("agent/auth.json").is_file());
    }

    /// A dead process's number: one this test started and saw end.
    #[cfg(unix)]
    fn gone_pid() -> u32 {
        let mut ended = crate::process::Run::new("/bin/sh")
            .args(["-c", "exit 0"])
            .closed_input()
            .spawn()
            .unwrap();
        let gone = ended.id();
        ended.wait(Duration::from_secs(30)).unwrap();
        gone
    }

    /// `root` made as a kit run of the process `pid` makes its Pi root: the folder, a login copy's
    /// stand-in, and the run's mark naming that folder.
    #[cfg(unix)]
    fn marked_root(root: &Path, pid: u32) {
        crate::door::write(root.join("agent/auth.json"), "{}").unwrap();
        let identity = crate::live::ground::identity_of(root).unwrap();
        crate::door::write(
            root.join(crate::live::ground::MARK),
            crate::live::ground::mark_text(pid, 1, identity),
        )
        .unwrap();
    }

    /// What the sweep made of `root`, of the roots it was given.
    #[cfg(unix)]
    fn came_of(taken: &[(PathBuf, crate::door::Removed)], root: &Path) -> crate::door::Removed {
        taken
            .iter()
            .find(|(path, _)| path == root)
            .map(|(_, removed)| removed.clone())
            .unwrap_or_else(|| panic!("the sweep was not asked of {}: {taken:?}", root.display()))
    }

    /// K4 round 3 (T-2455 finding 10): the sweep knows a run's Pi root by the mark the run wrote in
    /// it, not by its name. A folder of the account's that only has the name, and a copy of a real
    /// root (its mark names another folder), are listed and left, and the sweep says why.
    #[cfg(unix)]
    #[test]
    fn a_folder_with_a_pi_roots_name_and_no_mark_of_its_own_is_left_and_said_why() {
        let folder = crate::door::made("t-").unwrap();
        let gone = gone_pid();
        let named = |tag: &str| {
            folder
                .path()
                .join(format!("{}{gone}-{tag}", crate::live::ground::PREFIX))
        };
        let (bare, real, copy) = (named("bare"), named("real"), named("copy"));
        crate::door::write(bare.join("agent/auth.json"), "{}").unwrap();
        marked_root(&real, gone);
        // A person's copy of the root: the same files, the mark among them, in another folder.
        crate::door::write(copy.join("agent/auth.json"), "{}").unwrap();
        crate::door::write(
            copy.join(crate::live::ground::MARK),
            std::fs::read_to_string(real.join(crate::live::ground::MARK)).unwrap(),
        )
        .unwrap();
        let mut found = in_temp(folder.path(), SystemTime::now(), Duration::ZERO, true);
        for left in &mut found {
            left.used = Used::No;
        }
        let taken = take_pi_roots(&found);
        for stranger in [&bare, &copy] {
            let came = came_of(&taken, stranger);
            assert_eq!(
                came.said(),
                "left: it holds no mark of a kit run's for this folder, so no kit run is known to have made it",
                "{}",
                stranger.display()
            );
            assert!(
                stranger.join("agent/auth.json").is_file(),
                "{}",
                stranger.display()
            );
        }
        assert!(came_of(&taken, &real).is_gone(), "the control: {taken:?}");
        assert!(!real.exists());
    }

    /// T-2455 finding 10: a root marked kept (a say-only run's, `--keep`'s, a person's) is listed
    /// and left, whatever else holds.
    #[cfg(unix)]
    #[test]
    fn a_pi_root_marked_kept_is_listed_and_left() {
        let folder = crate::door::made("t-").unwrap();
        let gone = gone_pid();
        let kept = folder
            .path()
            .join(format!("{}{gone}-kept", crate::live::ground::PREFIX));
        marked_root(&kept, gone);
        crate::door::write(kept.join(KEPT), "kept by a say-only run\n").unwrap();
        let mut found = in_temp(folder.path(), SystemTime::now(), Duration::ZERO, true);
        for left in &mut found {
            left.used = Used::No;
        }
        let taken = take_pi_roots(&found);
        assert_eq!(came_of(&taken, &kept).said(), "left: it is marked kept");
        assert!(kept.join("agent/auth.json").is_file());
    }

    /// The door's protected roots hold for the sweep as for every removal: a marked root that holds
    /// one is left.
    #[cfg(unix)]
    #[test]
    fn a_pi_root_that_holds_a_protected_root_is_left() {
        let folder = crate::door::made("t-").unwrap();
        let gone = gone_pid();
        let root = folder
            .path()
            .join(format!("{}{gone}-holds", crate::live::ground::PREFIX));
        marked_root(&root, gone);
        let store = root.join("store");
        crate::door::make_dir(&store).unwrap();
        let _protected = crate::door::account::TestRoot::add(&store);
        let mut found = in_temp(folder.path(), SystemTime::now(), Duration::ZERO, true);
        for left in &mut found {
            left.used = Used::No;
        }
        let taken = take_pi_roots(&found);
        let came = came_of(&taken, &root);
        assert!(
            matches!(&came, crate::door::Removed::Left(_, why) if why.contains("a store of a harness or of the account")),
            "{came:?}"
        );
        assert!(store.is_dir());
    }

    /// T-2455 finding 9: a dead run's marked root that a process still works in (a Pi that outlived
    /// its run) is listed and left, by the machine's own reading of its processes: on a Mac the
    /// process is seen in it, and where the processes cannot be read (Linux) no root is taken.
    #[cfg(unix)]
    #[test]
    fn a_dead_runs_pi_root_a_process_works_in_is_listed_and_left() {
        let folder = crate::door::made("t-").unwrap();
        let gone = gone_pid();
        let root = folder
            .path()
            .join(format!("{}{gone}-used", crate::live::ground::PREFIX));
        marked_root(&root, gone);
        // A process of the dead run's that outlived it, working in its root, ended when its input is
        // closed. Its working folder is set before its program starts, and the start has returned
        // only once the program is there: it is in the root when the machine is read.
        let mut worker = crate::process::Run::new("/bin/sh")
            .args(["-c", "read held"])
            .cwd(&root)
            .unlimited()
            .spawn()
            .unwrap();
        let found: Vec<Left> = listing(
            folder.path(),
            Path::new("/no-such-live-folder"),
            SystemTime::now(),
            Duration::ZERO,
        )
        .into_iter()
        .filter(|left| left.path == root)
        .collect();
        let taken = take_pi_roots(&found);
        let came = came_of(&taken, &root);
        worker.end_input();
        worker.wait(Duration::from_secs(30)).unwrap();
        assert_eq!(came.said(), "left: a process may use it");
        assert!(root.join("agent/auth.json").is_file());
        if cfg!(target_os = "macos") {
            assert_eq!(found[0].used, Used::Yes);
        }
    }

    /// Stamps the folder `folder` as last changed `ago` ago. Windows opens a folder only with
    /// the flag that asks for it (`FILE_FLAG_BACKUP_SEMANTICS`).
    fn aged(folder: &Path, ago: Duration) {
        crate::door::set_modified(folder, SystemTime::now() - ago).unwrap();
    }

    /// A home called `name` in `folder`, last changed `ago` ago, with a note in it.
    fn home(folder: &Path, name: &str, ago: Duration) -> PathBuf {
        let home = folder.join(name);
        crate::door::make_dir(home.join("workspace")).unwrap();
        crate::door::write(home.join("workspace").join("note"), "a note").unwrap();
        aged(&home, ago);
        home
    }

    #[test]
    fn only_a_rig_folder_older_than_a_day_is_counted() {
        let folder = crate::door::made("t-").unwrap();
        let old = home(folder.path(), "consensflow-integration-old", DAY * 2);
        home(folder.path(), "consensflow-integration-young", DAY / 2);
        home(folder.path(), "another-old-folder", DAY * 2);
        crate::door::write(
            folder.path().join("consensflow-integration-old-left.txt"),
            "a report",
        )
        .unwrap();
        #[cfg(unix)]
        {
            let elsewhere = home(folder.path(), "elsewhere", DAY * 2);
            crate::door::symlink(
                &elsewhere,
                folder.path().join("consensflow-integration-link"),
            )
            .unwrap();
        }

        assert_eq!(older(folder.path(), SystemTime::now(), DAY), [old]);
    }

    /// A rig's start takes nothing of another run's: an older folder a run kept on purpose
    /// (`CONSENSFLOW_LIVE_KEEP`, its evidence) and one a killed run left both stand after it, and
    /// nobody's process is asked about. The rig only counts them (T-1557, finding 3a).
    #[test]
    fn a_rig_start_leaves_the_folders_older_runs_left_and_only_counts_them() {
        let folder = crate::door::made("t-").unwrap();
        let kept = home(folder.path(), "consensflow-integration-kept", DAY * 2);
        crate::door::write(kept.join("consensflow-kept.txt"), "kept on purpose").unwrap();
        aged(&kept, DAY * 2);
        let left = home(folder.path(), "consensflow-integration-left", DAY * 2);

        assert_eq!(homes(folder.path()), 2);

        for there in [&kept, &left] {
            assert!(
                there.join("workspace").join("note").is_file(),
                "a rig's start took {}",
                there.display()
            );
        }
    }
}
