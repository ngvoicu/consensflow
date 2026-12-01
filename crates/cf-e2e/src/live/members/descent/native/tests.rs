//! The hold on a process, on the machine the tests run on: the Mac's, and Windows'
//! handle on zeewin.

use std::time::Duration;

use super::super::{end_chosen, Identity, Link, Machine, Running, ThisMachine};
use crate::process::{Run, Spawned};

/// A program that waits half a minute and says nothing.
fn waiting() -> Spawned {
    let program = if cfg!(windows) {
        Run::new("ping").args(["-n", "30", "127.0.0.1"])
    } else {
        Run::new("sleep").args(["30"])
    };
    program.closed_input().spawn().expect("the program starts")
}

/// The process `identity`, as a check that chose it has it.
fn chosen(identity: Identity) -> Running {
    Running {
        identity,
        ppid: std::process::id(),
        command: "waiting".to_owned(),
        exe: None,
        link: Link::Number,
    }
}

#[test]
fn a_process_is_ended_through_what_holds_it_only_while_it_began_when_it_was_chosen() {
    // Between the look that chose a process and its end, its number may be another
    // process's: the end is checked on what holds the process (on Windows a handle, which
    // keeps the number its own until the end; elsewhere its number), against when the one
    // chosen began (Astra and Sol on round 6).
    let mut program = waiting();
    let identity = ThisMachine
        .identity(program.id())
        .unwrap()
        .expect("the program is there");
    // As the listing has it: the same, on the same machine.
    let listed = ThisMachine.processes().unwrap();
    assert!(
        listed.iter().any(|one| one.identity == identity),
        "the listing has {identity:?}"
    );

    let another = Identity {
        started: identity.started + 1,
        ..identity
    };
    let said = end_chosen(&[chosen(another)]);
    assert_eq!(said.gone, [chosen(another)], "{said:?}");
    assert!(said.ended.is_empty() && said.failed.is_empty(), "{said:?}");
    assert!(
        program.wait(Duration::from_millis(500)).unwrap().is_none(),
        "the process whose number it was runs on"
    );

    let said = end_chosen(&[chosen(identity)]);
    assert_eq!(said.ended, [chosen(identity)], "{said:?}");
    assert!(
        program.wait(Duration::from_secs(10)).unwrap().is_some(),
        "the process chosen was ended"
    );
    // Once it is gone, nothing has its number to end.
    let said = end_chosen(&[chosen(identity)]);
    assert!(said.ended.is_empty() && said.failed.is_empty(), "{said:?}");
}

#[test]
fn a_number_no_process_has_is_nothing_to_end() {
    let nobody = Identity {
        pid: u32::MAX - 7,
        started: 1,
    };
    let said = end_chosen(&[chosen(nobody)]);
    assert_eq!(said.gone, [chosen(nobody)], "{said:?}");
}

#[cfg(target_os = "macos")]
#[test]
fn a_mac_says_when_a_process_began_to_the_microsecond() {
    // `ps`'s `lstart` says it to the second, and two processes that took one number within a
    // second were the same to a check (Astra and Sol on round 6). One of three programs
    // begins on a second's very microsecond once in a million million million times.
    let programs: Vec<Spawned> = (0..3).map(|_| waiting()).collect();
    let started: Vec<u64> = programs
        .iter()
        .map(|program| {
            ThisMachine
                .identity(program.id())
                .unwrap()
                .expect("the program is there")
                .started
        })
        .collect();
    assert!(
        started.iter().any(|micros| micros % 1_000_000 != 0),
        "{started:?}"
    );
    // In microseconds since 1970: a moment ago.
    let now = jiff::Timestamp::now().as_microsecond();
    for micros in started {
        let ago = now - i64::try_from(micros).unwrap();
        assert!((0..120_000_000).contains(&ago), "{micros} is {ago} µs ago");
    }
    // A process the machine says nothing of has no identity.
    assert_eq!(ThisMachine.identity(u32::MAX - 7).unwrap(), None);
}

/// The listing this machine gives is read with what proves each child against the process that
/// made it, and a child its own shell started is the shell's by that proof, not by a number:
/// the real read, of a program the test started and holds, with a child of its own.
#[test]
fn what_this_machine_lists_proves_a_child_against_the_process_that_made_it() {
    use super::super::{descending_from, Link};

    // A program that runs a child of its own and waits for it: `cmd`, and `find` with `-exec`.
    let mut shell = if cfg!(windows) {
        Run::new("cmd").args(["/c", "ping -n 31 127.0.0.1"])
    } else {
        Run::new("find").args(["/", "-maxdepth", "0", "-exec", "sleep", "30.4231", ";"])
    }
    .closed_input()
    .spawn()
    .expect("the program starts");
    let root = ThisMachine
        .identity(shell.id())
        .unwrap()
        .expect("the shell is there");
    let mark = if cfg!(windows) { "ping" } else { "30.4231" };
    let mut child = None;
    for _ in 0..50 {
        let all = ThisMachine.processes().unwrap();
        let tree = descending_from(&all, root);
        if let Some(found) = tree.iter().find(|one| one.command.contains(mark)) {
            child = Some(found.clone());
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let child = child.expect("the shell's child is in its tree");
    assert_ne!(child.link, Link::Number, "{child:?}");
    assert_ne!(child.link, Link::Unread, "{child:?}");
    // It is ended through what holds it, being the one chosen; then its shell, which this test
    // started.
    let said = end_chosen(std::slice::from_ref(&child));
    assert_eq!(said.ended, [child], "{said:?}");
    shell.kill();
}

/// The kit's own process is a root like any other: a Claude the parity case started from the test
/// is its child, and the attribution reads the run's processes under it (T-2314, finding 2). The
/// real read, rooted at this test process, with a child of its own the test holds.
#[test]
fn a_child_of_the_tests_own_process_is_in_the_tree_of_the_tests_own_process() {
    use super::super::{descending_from, unproved_under, Link};

    let mut program = waiting();
    let me = ThisMachine
        .identity(std::process::id())
        .unwrap()
        .expect("this process is there");
    let all = ThisMachine.processes().unwrap();
    let own = all
        .iter()
        .find(|one| one.identity == me)
        .expect("it is listed");
    assert_ne!(own.link, Link::Unread, "{own:?}");
    assert_ne!(own.link, Link::Number, "{own:?}");
    let child = all
        .iter()
        .find(|one| one.identity.pid == program.id())
        .expect("the child is listed")
        .clone();
    let tree = descending_from(&all, me);
    let named = unproved_under(&all, me);
    program.kill();
    assert!(
        tree.iter().any(|one| one.identity == child.identity),
        "the test's own child is not in its tree: {child:?}; named: {named:?}"
    );
}

/// What Windows' listing says of processes the test started and holds, read with no program
/// between (T-2363: a PowerShell took 20 to 30 s to start on a machine with many modules): a
/// parent, its child and a grandchild each place as the table that listing replaced placed them,
/// by their numbers and when each began, with the image each runs and the command line each was
/// started with; a process that has ended is not listed as itself; and one that cannot be opened
/// (the system's own) is listed and proves no edge, so that no process is the window's by it.
#[cfg(windows)]
#[test]
fn windows_lists_a_parent_its_child_and_grandchild_an_ended_process_and_the_rest_of_the_machine() {
    use super::super::descending_from;

    // `cmd` runs a `cmd` that runs `ping`: the root, its child, and the child's own.
    let mut root = Run::new("cmd")
        .args(["/c", "cmd /c ping -n 31 127.0.0.1"])
        .closed_input()
        .spawn()
        .expect("the program starts");
    // A process that is there now and ended before the listing.
    let mut ended = waiting();
    let gone = ThisMachine
        .identity(ended.id())
        .unwrap()
        .expect("it is there");
    ended.kill();
    let root_identity = ThisMachine
        .identity(root.id())
        .unwrap()
        .expect("the root is there");

    // The test waits on what the listing says of the grandchild, as the case above does.
    let mut found = None;
    for _ in 0..100 {
        let all = ThisMachine.processes().unwrap();
        let tree = descending_from(&all, root_identity);
        if tree.iter().any(|one| one.command.contains("ping -n 31")) {
            found = Some((all, tree));
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let (all, tree) = found.expect("the root's tree holds its grandchild");

    let row = |pid: u32| all.iter().find(|one| one.identity.pid == pid).cloned();
    let me = row(std::process::id()).expect("this process is listed");
    let top = row(root.id()).expect("the root is listed");
    // Its creator is this process, proved on its own handle; its time is the handle's.
    assert_eq!(top.ppid, me.identity.pid, "{top:?}");
    assert_eq!(top.identity, root_identity, "{top:?}");
    assert!(
        matches!(top.link, Link::Created { by, .. } if by == me.identity.pid),
        "{top:?}"
    );
    assert!(
        top.exe
            .as_deref()
            .is_some_and(|exe| exe.to_ascii_lowercase().ends_with("cmd.exe")),
        "{top:?}"
    );
    assert!(top.command.contains("cmd /c ping -n 31"), "{top:?}");
    // The child is the root's, the grandchild the child's: three generations, each once.
    let child = tree
        .iter()
        .find(|one| one.ppid == top.identity.pid && one.command.contains("ping -n 31"))
        .expect("the root's child is in its tree");
    let grandchild = tree
        .iter()
        .find(|one| {
            one.ppid == child.identity.pid
                && one
                    .exe
                    .as_deref()
                    .is_some_and(|exe| exe.to_ascii_lowercase().ends_with("ping.exe"))
        })
        .expect("the child's own is in the tree");
    assert!(
        matches!(grandchild.link, Link::Created { by, .. } if by == child.identity.pid),
        "{grandchild:?}"
    );
    assert!(
        grandchild.identity.started >= child.identity.started,
        "{grandchild:?} {child:?}"
    );
    assert_eq!(
        tree.iter()
            .filter(|one| one.identity == grandchild.identity)
            .count(),
        1
    );

    // The ended process is not listed as the process it was.
    assert!(
        all.iter().all(|one| one.identity != gone),
        "an ended process is listed: {gone:?}"
    );

    // The test's own three rows were each proved on a handle by the process that made it (a
    // machine's other processes are no concern of this test: one a handle was refused of, or whose
    // creator could not be read, is Unread there and proves nothing).
    for one in [&top, child, grandchild] {
        assert!(matches!(one.link, Link::Created { .. }), "{one:?}");
    }
    assert!(all.iter().all(|one| one.link != Link::Number));
    // What the test started is ended through what holds each, the grandchild first, being the ones
    // chosen; then the root, which this test started.
    let said = end_chosen(&[grandchild.clone(), child.clone()]);
    // The child may have ended with its own by now: nothing may fail.
    assert!(said.failed.is_empty() && !said.ended.is_empty(), "{said:?}");
    root.kill();
}

/// The window's job is what proves a process the window's on Windows (T-2522), read on processes the
/// test started and holds, in a job the test names as a pane host names a window's.
#[cfg(windows)]
mod jobs {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
    };

    use super::super::super::{descending_from, saw_window, unproved_under, Identity, Link};
    use super::super::win::{cygwin_ps, processes_with, WindowJobs};
    use super::{Machine, ThisMachine};
    use crate::process::{Run, Spawned};

    /// A job the test made, with a name of its own as a pane host gives a window's: closed when
    /// dropped, which ends nothing (it has no kill-on-close; the test's programs end as each says).
    struct NamedJob {
        handle: HANDLE,
        name: String,
    }

    impl NamedJob {
        fn new(what: &str) -> Self {
            let name = format!(r"Local\cf-t2522-{what}-{}-{}", std::process::id(), unique());
            let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            #[allow(unsafe_code)]
            // SAFETY: no attributes and a NUL-terminated name.
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), wide.as_ptr()) };
            assert!(!handle.is_null(), "{}", std::io::Error::last_os_error());
            Self { handle, name }
        }

        /// Puts the test's own child `pid` (held by the test, so its number is no other's) in the
        /// job.
        fn take(&self, pid: u32) {
            #[allow(unsafe_code)]
            // SAFETY: plain values; the handle is closed below.
            let process = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
            assert!(!process.is_null(), "{}", std::io::Error::last_os_error());
            #[allow(unsafe_code)]
            // SAFETY: both handles are open.
            let assigned = unsafe { AssignProcessToJobObject(self.handle, process) };
            let failed = std::io::Error::last_os_error();
            #[allow(unsafe_code)]
            // SAFETY: the handle was opened above and is closed once.
            unsafe {
                CloseHandle(process)
            };
            assert_ne!(assigned, 0, "{failed}");
        }
    }

    impl Drop for NamedJob {
        fn drop(&mut self) {
            #[allow(unsafe_code)]
            // SAFETY: the handle is this value's, closed once.
            unsafe {
                CloseHandle(self.handle)
            };
        }
    }

    /// A word no other run's names hold.
    fn unique() -> String {
        uuid::Uuid::new_v4().simple().to_string()
    }

    /// Git Bash's own `bash.exe` (its `usr\bin`, where `ps` and `sleep` are), from the Git that
    /// Claude Code would run.
    fn usr_bash() -> PathBuf {
        let launcher = crate::process::git_bash().expect("Git Bash is on this machine");
        launcher
            .parent()
            .and_then(Path::parent)
            .map(|git| git.join("usr").join("bin").join("bash.exe"))
            .filter(|bash| bash.is_file())
            .expect("Git Bash's usr\\bin\\bash.exe is there")
    }

    /// Git Bash's `ps -W` rows: (Cygwin number, its parent's, its Windows number).
    fn cygwin_rows(text: &str) -> Vec<(u32, u32, u32)> {
        text.lines()
            .filter_map(|line| {
                let words: Vec<u32> = line
                    .split_whitespace()
                    .skip_while(|word| {
                        word.len() == 1 && word.chars().all(|c| c.is_ascii_alphabetic())
                    })
                    .take(4)
                    .map(|word| word.parse().ok())
                    .collect::<Option<_>>()?;
                (words.len() == 4).then(|| (words[0], words[1], words[3]))
            })
            .collect()
    }

    /// Waits, a tenth of a second at a time for at most 15 s, for `found` to say something.
    fn wait_for<T>(mut found: impl FnMut() -> Option<T>, what: &str) -> T {
        for _ in 0..150 {
            if let Some(it) = found() {
                return it;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{what} did not come within 15 s");
    }

    /// A program of the test's own that waits half a minute: a window's own process.
    fn window_program() -> (Spawned, Identity) {
        let program = Run::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .closed_input()
            .spawn()
            .expect("the program starts");
        let identity = ThisMachine
            .identity(program.id())
            .unwrap()
            .expect("it is there");
        (program, identity)
    }

    /// Git Bash keeps the Cygwin number of a parent ended by force in its child's row (T-2231's
    /// probe), and after the child `exec`s its program's Windows creator is gone (T-2522's probe:
    /// no stub stays), so the kit asks Git Bash who its parent was. A stranger's bash is ended by
    /// force; its child execs a `sleep` after the window's process began; Git Bash's row of the
    /// sleep names the dead parent's number, which (the one change made to the real listing) a
    /// process of the window took since. Both ends are held and born in order: only the window's
    /// job, which does not hold the stranger, tells it is none of the window's.
    #[test]
    fn a_strangers_git_bash_program_naming_a_parent_number_the_windows_process_took_is_not_the_windows(
    ) {
        let made = crate::door::made("cf-t2522-stranger-").expect("a folder of the test's");
        let folder = made.path();
        let mark = format!("24.{:04}", std::process::id() % 10_000);
        crate::door::write(
            folder.join("parent.sh"),
            "/usr/bin/bash ./child.sh &\nwait\n",
        )
        .unwrap();
        // The child waits for `go` (at most 30 s: it ends by its own clock whatever the test does),
        // then becomes the sleep.
        crate::door::write(
            folder.join("child.sh"),
            format!("i=0\nwhile [ ! -e go ] && [ $i -lt 300 ]; do /usr/bin/sleep 0.1; i=$((i+1)); done\nexec /usr/bin/sleep {mark}\n"),
        )
        .unwrap();
        let bash = usr_bash();
        let usr_bin = bash.parent().unwrap().to_string_lossy().into_owned();
        let mut stranger = Run::new(&bash)
            .args(["./parent.sh"])
            .cwd(folder)
            .closed_input()
            .spawn()
            .expect("the stranger's bash starts");
        let stranger_pid = stranger.id();
        // The stranger's Cygwin number, and its child's.
        let (dead, child) = wait_for(
            || {
                let rows = cygwin_rows(&cygwin_ps(&usr_bin)?);
                let own = rows.iter().find(|row| row.2 == stranger_pid)?.0;
                let child = rows.iter().find(|row| row.1 == own)?.0;
                Some((own, child))
            },
            "the stranger's child",
        );
        // Ended by force, as a stranger's program may be by its own owner.
        stranger.kill();
        // The window's process, in the window's job; then the stranger's child becomes the sleep.
        let (mut window, root) = window_program();
        let job = NamedJob::new("window");
        job.take(window.id());
        saw_window(root, Some(&job.name));
        crate::door::write(folder.join("go"), "").unwrap();
        let sleep = wait_for(
            || {
                let rows = cygwin_rows(&cygwin_ps(&usr_bin)?);
                rows.iter()
                    .find(|row| row.0 == child && row.1 == dead && row.2 != 0)
                    .map(|row| row.2)
                    .filter(|_| {
                        ThisMachine
                            .processes()
                            .is_ok_and(|all| all.iter().any(|one| one.command.contains(&mark)))
                    })
            },
            "the stranger's sleep, naming its dead parent",
        );
        // The one change: Git Bash's table gives the dead parent's number to the window's process.
        let reused = format!(
            "{dead:>9} {:>7} {dead:>7} {:>10}  ?  197609 00:00:00 /usr/bin/ping\n",
            1, root.pid
        );
        let ps = |folder: &str| {
            cygwin_ps(folder).map(|text| match text.split_once('\n') {
                Some((header, rest)) => format!("{header}\n{reused}{rest}"),
                None => text,
            })
        };
        let all = processes_with(&ps).unwrap();
        let row = all
            .iter()
            .find(|one| one.identity.pid == sleep)
            .expect("the sleep is listed")
            .clone();
        let tree = descending_from(&all, root);
        let named = unproved_under(&all, root);
        let window_row = all.iter().find(|one| one.identity == root).cloned();
        window.kill();
        // Git Bash described the window's process as the sleep's parent, both ends held.
        assert!(
            matches!(row.link, Link::Created { described: Some(said), held: true, .. } if said == root.pid),
            "{row:?}"
        );
        assert!(
            tree.iter().all(|one| one.identity != row.identity),
            "the stranger's sleep is taken for the window's: {row:?} in {tree:?}"
        );
        // The window's own process is in its job; the stranger's sleep is not, and is not named.
        assert!(
            matches!(window_row, Some(Running { link: Link::Created { jobs, .. }, .. }) if jobs.of != 0 && !jobs.unasked),
            "{window_row:?}"
        );
        assert!(
            named.iter().all(|(one, _)| one.identity != row.identity),
            "{named:?}"
        );
    }

    use super::super::super::Running;

    /// Whether a job of the name `name` is there: opened to ask, and closed at once.
    fn job_is_there(name: &str) -> bool {
        use windows_sys::Win32::System::JobObjects::OpenJobObjectW;
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        #[allow(unsafe_code)]
        // SAFETY: a NUL-terminated name; a handle returned is closed below.
        let handle = unsafe { OpenJobObjectW(4, 0, wide.as_ptr()) };
        if handle.is_null() {
            return false;
        }
        #[allow(unsafe_code)]
        // SAFETY: opened above, closed once.
        unsafe {
            CloseHandle(handle)
        };
        true
    }

    /// The kit keeps no handle to a window's job past one reading (T-2525, note 2): a job whose
    /// maker has closed its handle is gone once a reading that asked it is over, so a host that
    /// died has its window's job ended by kill-on-close as it would with no kit. Another test's
    /// reading in this process may hold the job for a moment, so the test waits up to 5 s for it to
    /// go; a reading that kept its handle would keep it for ever.
    #[test]
    fn a_reading_keeps_no_handle_to_a_windows_job() {
        let job = NamedJob::new("kept");
        // A window no process is, so that no row of any reading is marked by it.
        saw_window(
            Identity {
                pid: u32::MAX - 2522,
                started: 1,
            },
            Some(&job.name),
        );
        let _ = ThisMachine.processes().unwrap();
        assert!(
            job_is_there(&job.name),
            "the job is there while its maker holds it"
        );
        let name = job.name.clone();
        drop(job);
        let gone = (0..50).any(|_| {
            let there = job_is_there(&name);
            if there {
                std::thread::sleep(Duration::from_millis(100));
            }
            !there
        });
        assert!(gone, "a reading kept a handle to the window's job {name}");
    }

    /// A reading asks at most the 64 newest windows' jobs; an older window is marked as one whose
    /// job was not asked, and what is under it is named with words that say so (T-2525, note 2).
    #[test]
    fn a_window_past_the_64_newest_proves_nothing_and_says_so() {
        let jobs: Vec<NamedJob> = (0..65).map(|_| NamedJob::new("many")).collect();
        let root = |at: u32| Identity {
            pid: u32::MAX - 3000 - at,
            started: 1,
        };
        // Newest first, as the kit's record gives them.
        let seen: Vec<(Identity, Option<String>)> = jobs
            .iter()
            .enumerate()
            .map(|(at, job)| (root(at as u32), Some(job.name.clone())))
            .collect();
        let asked = WindowJobs::open(&seen);
        assert_eq!(asked.opened.len(), 64);
        assert_eq!(asked.windows.len(), 65);
        let bits: Vec<u64> = asked.windows[..64]
            .iter()
            .map(|(_, bit)| bit.unwrap())
            .collect();
        assert!(
            bits.iter().enumerate().all(|(at, bit)| *bit == 1u64 << at),
            "{bits:?}"
        );
        assert_eq!(asked.windows[64], (root(64), None));
        // The oldest window's process and its child, read as Windows reads them.
        let oldest = root(64);
        let created = |pid: u32, ppid: u32, started: u64| Running {
            identity: Identity { pid, started },
            ppid,
            command: "row".to_owned(),
            exe: None,
            link: Link::Created {
                by: ppid,
                described: None,
                held: false,
                jobs: super::super::super::Jobs::NONE,
            },
        };
        let rows = super::super::super::with_jobs(
            vec![created(oldest.pid, 1, 1), created(7, oldest.pid, 2)],
            |_| (0, false),
            &asked.windows,
        );
        assert!(descending_from(&rows, oldest).is_empty());
        let named = unproved_under(&rows, oldest);
        assert_eq!(named.len(), 1, "{named:?}");
        assert!(named[0].1.contains("could not be asked"), "{}", named[0].1);
    }

    /// The kit opens a window's job with the right to ask only (`JOB_OBJECT_QUERY`, T-2525 note 2):
    /// on a job whose own security would allow more (a test's job, made with the default), the
    /// kit's handle still can't put a process in it.
    #[test]
    fn the_kit_opens_a_windows_job_with_the_right_to_ask_only() {
        use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
        let job = NamedJob::new("rights");
        let asked = WindowJobs::open(&[(
            Identity {
                pid: u32::MAX - 4000,
                started: 1,
            },
            Some(job.name.clone()),
        )]);
        let (_, kits) = asked.opened.first().expect("the kit opened the job");
        let (mut program, _) = window_program();
        #[allow(unsafe_code)]
        // SAFETY: plain values; the handle is closed below.
        let process =
            unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, program.id()) };
        assert!(!process.is_null(), "{}", std::io::Error::last_os_error());
        #[allow(unsafe_code)]
        // SAFETY: both handles are open.
        let assigned = unsafe { AssignProcessToJobObject(kits.0, process) };
        let refused = std::io::Error::last_os_error();
        #[allow(unsafe_code)]
        // SAFETY: opened above, closed once.
        unsafe {
            CloseHandle(process)
        };
        program.kill();
        assert_eq!(
            assigned, 0,
            "the kit's handle could put a process in the job"
        );
        assert_eq!(
            refused.raw_os_error(),
            Some(ERROR_ACCESS_DENIED as i32),
            "{refused}"
        );
    }

    /// A window whose job is not found by its name (every process of it has ended, or its open
    /// named another) proves nothing under it, and its child is named.
    #[test]
    fn a_window_whose_job_is_not_found_proves_nothing_under_it_and_names_its_child() {
        let mut root = Run::new("cmd")
            .args(["/c", "ping -n 29 127.0.0.1"])
            .closed_input()
            .spawn()
            .expect("the program starts");
        let identity = ThisMachine
            .identity(root.id())
            .unwrap()
            .expect("it is there");
        saw_window(
            identity,
            Some(&format!(
                r"Local\cf-t2522-none-{}-{}",
                std::process::id(),
                unique()
            )),
        );
        let mut last = String::new();
        let mut found = None;
        for _ in 0..150 {
            let all = ThisMachine.processes().unwrap();
            let named = unproved_under(&all, identity);
            if named
                .iter()
                // `cmd` gives its ping the line `ping  -n 29 127.0.0.1`, two spaces in it.
                .any(|(one, _)| one.command.contains("-n 29 127.0.0.1"))
            {
                found = Some((descending_from(&all, identity), named));
                break;
            }
            last = format!(
                "root {identity:?} now {:?}, exited {:?}, listed {:?}; its children {:?}; named {named:?}",
                ThisMachine.identity(identity.pid).ok().flatten(),
                root.status(),
                all.iter().find(|one| one.identity.pid == identity.pid),
                all.iter()
                    .filter(|one| one.ppid == identity.pid)
                    .collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        let Some((tree, named)) = found else {
            root.kill();
            panic!("the window's child was not named within 15 s: {last}");
        };
        root.kill();
        assert!(tree.is_empty(), "{tree:?}");
        assert!(
            named
                .iter()
                .all(|(_, why)| why.contains("could not be asked")),
            "{named:?}"
        );
    }

    /// The program a nested-job case's helper runs (`CF_T2522_NESTED` set, and this test named
    /// alone, with `--ignored`): it waits for its input to say `go`, puts itself in a job of its
    /// own (made inside the window's, where the test put it), starts a `ping` that ends by its own
    /// clock, says the ping's number, and waits for its input to end.
    #[test]
    #[ignore = "the helper of the nested-job case, run by it"]
    fn nested_job_helper() {
        if crate::process::own_var("CF_T2522_NESTED").is_none() {
            return;
        }
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).unwrap();
        #[allow(unsafe_code)]
        // SAFETY: no attributes and no name: the helper's own job.
        let own = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        assert!(!own.is_null());
        #[allow(unsafe_code)]
        // SAFETY: the job's handle is open; the pseudo-handle of this process needs no closing.
        let assigned = unsafe { AssignProcessToJobObject(own, GetCurrentProcess()) };
        assert_ne!(assigned, 0, "{}", std::io::Error::last_os_error());
        let ping = Run::new("ping")
            .args(["-n", "28", "127.0.0.1"])
            .closed_input()
            .spawn()
            .expect("the ping starts");
        println!("CF-T2522-PING {}", ping.id());
        let _ = std::io::stdin().read_line(&mut line);
        // The ping is let go: it ends by its own clock.
        std::mem::forget(ping);
    }

    /// A harness or a tool that makes a job of its own inside the window's is still the window's:
    /// the window's job holds what is in a job made inside it.
    #[test]
    fn a_child_that_puts_itself_in_a_job_of_its_own_is_still_the_windows() {
        let job = NamedJob::new("nested");
        let mut helper = Run::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "live::members::descent::native::tests::jobs::nested_job_helper",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .var("CF_T2522_NESTED", "1")
            .spawn()
            .expect("the helper starts");
        // In the window's job before it makes its own.
        job.take(helper.id());
        let root = ThisMachine
            .identity(helper.id())
            .unwrap()
            .expect("it is there");
        saw_window(root, Some(&job.name));
        helper.send(b"go\n".to_vec());
        // What the helper says, read on a thread of the test's as it says it: its test harness's own
        // lines, then the ping's. A helper that says nothing for 30 s fails the test with what it
        // said on its error output.
        let said = helper.take_output().expect("the helper's output");
        let (lines, heard) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in said.lines() {
                let Ok(line) = line else { break };
                if lines.send(line).is_err() {
                    break;
                }
            }
        });
        let mut seen = Vec::new();
        let ping: u32 = loop {
            match heard.recv_timeout(Duration::from_secs(30)) {
                Ok(line) => {
                    if let Some((_, number)) = line.split_once("CF-T2522-PING ") {
                        break number.trim().parse().unwrap();
                    }
                    seen.push(line);
                }
                Err(_) => {
                    let errors = helper.errors();
                    helper.kill();
                    panic!("the helper said no ping: {seen:?}; its errors: {errors}");
                }
            }
        };
        let (tree, all) = wait_for(
            || {
                let all = ThisMachine.processes().ok()?;
                let tree = descending_from(&all, root);
                tree.iter()
                    .any(|one| one.identity.pid == ping)
                    .then_some((tree, all))
            },
            "the ping in the window's tree",
        );
        let helper_row = all.iter().find(|one| one.identity == root).cloned();
        helper.end_input();
        helper.kill();
        assert!(
            matches!(helper_row, Some(Running { link: Link::Created { jobs, .. }, .. }) if jobs.of != 0 && !jobs.unasked),
            "{helper_row:?}"
        );
        assert!(tree.iter().any(|one| one.identity.pid == ping), "{tree:?}");
    }
}
