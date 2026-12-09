//! Windows pane ownership: one Job Object per pane, kill-on-close. Everything
//! the harness starts joins its job, so ending the job ends the whole tree, and
//! when the app itself dies Windows closes the handle and ends it too. A process
//! leaves a job only by being started with `CREATE_BREAKAWAY_FROM_JOB`, which a job
//! with no `JOB_OBJECT_LIMIT_BREAKAWAY_OK` refuses (this one has only kill-on-close),
//! and a job object made inside it holds its processes in this one too: a job an
//! agent detached from a shell that ended (`Start-Process`, `start`) is in the job
//! still, with no parent, which the window's close ends. The host does not call it the turn's work
//! (a job with no parent is no proof of whose it is: [`crate::background`]) and names it as
//! detached work when its starter was a shell, for the pause that keeps the window and the note
//! of the close (T-1145): the job holds a build's daemon as it holds a `Start-Process` job, and
//! what tells them apart, what started it, is read only while it lives, from the job's completion
//! port as the process joins ([`Births`]). What the job does not hold, and a close does not end:
//! - what another program starts for the harness: a service (`schtasks`, a WMI
//!   `Win32_Process.Create`), the shell or COM activating a program, UAC starting one
//!   elevated; none of it is a child of the pane's;
//! - a process started with `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` naming a parent
//!   outside the job, which takes its jobs from that parent;
//! - what is no Windows process of the job at all: a WSL distribution's, a container
//!   daemon's;
//! - the console host, which is the pane host's, and ends when the pane's pseudoconsole
//!   is closed.
//!
//! The job is also the list of what the harness started: its processes are what a
//! pane's tree has ([`JobObject::members`]). Each is held open as it is looked at,
//! and everything said of it (when it began, the program and the path it runs
//! from, the command line, the process that started it) is read from that handle, and
//! the job is asked whether it holds the process the handle is for. The system's
//! list of processes is never consulted for what a number is: a number another
//! process takes is another process's, and a handle that is held keeps its
//! number (the system gives it to none while the process object is there, gone
//! or not), so a parent named by number is the process held under it. Nothing ends some
//! of the tree: a turn ends nothing it left running (turn-end), and the window's close
//! ends the job whole ([`JobObject::terminate`]).
//!
//! A program of Git Bash's own kind that a script started (`sleep`, `grep`) names a parent that
//! has gone, a forked copy of the shell (it goes a few milliseconds after the program has
//! begun, T-375: on zeewin 13 ms, and 64 ms beside five computing threads for each core; a
//! look before that finds a parent that is a process of the job, a chain whole without the
//! repair, and `ps` is asked for none): the parent
//! `ps -W` of Git Bash says it has is given instead ([`repair_cygwin_parents`],
//! [`crate::cygwin`]), so that the chain up from it to the
//! shell the harness started is whole and the host names it as the turn's work. That is not a matter
//! of the job: the program is a member of it (whatever a job holds, its descendants too), and
//! it is the parent it names that is no process. The harness being in the job from its first
//! instruction changes none of it (a real pane, with the job in its attributes, has the same
//! sleep with the same dead parent: `pty`'s `leaving_tests`).
//!
//! The harness is in the job from its first instruction: it is started with the job
//! in its attributes ([`crate::pty`]'s `conpty`), so nothing it starts itself, however
//! soon, is outside it.
use std::collections::{HashMap, HashSet};
use std::io;
use std::mem::{offset_of, size_of, size_of_val};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use windows_sys::Wdk::System::Threading::{
    NtQueryInformationProcess, ProcessBasicInformation, ProcessCommandLineInformation,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, SetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS,
    ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, FILETIME, HANDLE, INVALID_HANDLE_VALUE,
    UNICODE_STRING, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, IsProcessInJob, JobObjectAssociateCompletionPortInformation,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_ASSOCIATE_COMPLETION_PORT,
    JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows_sys::Win32::System::SystemServices::{
    JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS, JOB_OBJECT_MSG_EXIT_PROCESS, JOB_OBJECT_MSG_NEW_PROCESS,
};
use windows_sys::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject,
    PROCESS_BASIC_INFORMATION, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::{
    CreateIoCompletionPort, GetQueuedCompletionStatus, PostQueuedCompletionStatus, OVERLAPPED,
};

use crate::background::{is_a_shell, Births, Member, ProcessKey};

/// What says `ps -W` of a folder ([`ps_w`]; a test gives its own, which counts what it is asked).
pub(crate) type Ps<'a> = &'a dyn Fn(&Path) -> Option<String>;

pub(crate) struct JobObject {
    handle: HANDLE,
    /// The job's name, unguessable, which the window's open says (`pane.open`'s `job`) so that a
    /// reader outside the host can ask the job whether it holds a process ([`JobObject::name`]).
    name: String,
    /// How each process that joined the job began, and whether a shell started it: read as it
    /// joined, from the job's completion port, while its starter lived ([`Births`]), and let
    /// go of when it exits. The listener that writes it ends when the job is dropped ([`Drop`]).
    births: Arc<Mutex<Births>>,
    /// The job's completion port, which the listener reads: none where the job could not be
    /// given one, and then no job is proved a shell's.
    port: Option<Arc<Port>>,
}

// SAFETY: a job handle is a kernel handle, usable from any thread.
unsafe impl Send for JobObject {}
// SAFETY: the handle is all a JobObject holds, and the kernel serializes calls
// made on one handle from several threads.
unsafe impl Sync for JobObject {}

impl JobObject {
    pub fn new() -> io::Result<Self> {
        Self::with_births(Births::default())
    }

    /// A job whose processes' births are kept in `births` (a test gives one with a bound of
    /// its own).
    pub(crate) fn with_births(births: Births) -> io::Result<Self> {
        Self::named(births, job_name()?)
    }

    /// A job named `name` (a test gives a name of its own): refused where a job of that name is
    /// there already.
    pub(crate) fn named(births: Births, name: String) -> io::Result<Self> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // The call says an existing name only by the thread's last error, which is cleared first.
        // SAFETY: sets this thread's last error.
        unsafe { SetLastError(0) };
        let security = Descriptor::ask_only()?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: security.0,
            bInheritHandle: 0,
        };
        // SAFETY: the attributes and their descriptor live across the call, and the name is
        // NUL-terminated. The handle returned has every right whatever the descriptor says: it
        // is the maker's.
        let handle = unsafe { CreateJobObjectW(&attributes, wide.as_ptr()) };
        drop(security);
        let there_already = || {
            io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("a job named {name} was there already: the window's is not another's"),
            )
        };
        if handle.is_null() {
            let failed = io::Error::last_os_error();
            // A job of that name made with this security refuses the full open that a create of
            // an existing name asks for: it is another's all the same.
            return Err(
                if failed.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                    there_already()
                } else {
                    failed
                },
            );
        }
        // A job of that name was there already: it is another's, and is not adopted (§3.8 of the
        // owned-process design). The handle to it is let go, and the window does not open.
        if io::Error::last_os_error().raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32) {
            // SAFETY: the handle was just returned and is closed once.
            unsafe { CloseHandle(handle) };
            return Err(there_already());
        }
        let births = Arc::new(Mutex::new(births));
        let port = listen_for_births(handle, &births);
        let job = Self {
            handle,
            name,
            births,
            port,
        };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: the structure is the one the information class names, at its size.
        let set = unsafe {
            SetInformationJobObject(
                job.handle,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if set == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    /// The job's name: `Local\ConsensFlow-pane-` and 128 random bits, which no other window's job
    /// has and nobody can take first. It is no secret: the session's object directory lists it to
    /// any process of the session. What an open by the name may do is the job's security's
    /// ([`ASK_ONLY_SDDL`]): ask it, and nothing more. The live test kit opens the job by it to prove
    /// a process is the window's (`cf-e2e`'s descent): the job holds what the window started, and
    /// an open by its name can put nothing in it. The name is random until the writer key of the
    /// owned-process design (§3.8, P21f) is built, which may take its place.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The job's handle, which a program is started in (`pty::conpty`): open for as long
    /// as the job is.
    pub fn handle(&self) -> HANDLE {
        self.handle
    }

    pub fn terminate(&self) -> io::Result<()> {
        // SAFETY: the handle is open until drop.
        if unsafe { TerminateJobObject(self.handle, 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// The processes the job has now, each by its number and when it began, with
    /// the command line it was started with, the program and the path it runs from,
    /// and the process of the job that started it, where that is still there. One
    /// that ended between the list and the look at it, or that cannot be looked at,
    /// is left out.
    pub fn members(&self) -> io::Result<Vec<Member>> {
        self.members_with(&ps_w)
    }

    /// [`JobObject::members`], with `ps` saying what `ps -W` says: a look at the job as
    /// Windows names the parents is `&|_| None`.
    pub(crate) fn members_with(&self, ps: Ps) -> io::Result<Vec<Member>> {
        Ok(members_of(self.hold(ps)?.iter()))
    }

    /// [`JobObject::members`], where every process the job lists that is still there and
    /// still the job's could be looked at: none where one could not be opened, asked of, or
    /// its start or its path read (a protected process, another user's), which a look at the window's
    /// commands is not to leave out unsaid (T-906: such a process may be a monitor's
    /// command).
    pub fn readable_members(&self) -> io::Result<Option<Vec<Member>>> {
        let mut held = Vec::new();
        for pid in self.process_ids()? {
            match self.look_at(pid) {
                // A program whose path could not be read is not known to be no shell, unless
                // it was ending as it was read.
                Looked::Held(one) if !one.member.exe.is_empty() => held.push(one),
                Looked::Held(one) if one.process.ends_soon() => {}
                Looked::Gone => {}
                Looked::Held(_) | Looked::Unreadable => return Ok(None),
            }
        }
        repair_cygwin_parents(&mut held, &ps_w);
        Ok(Some(members_of(held.iter())))
    }

    /// The processes of the job, each held open, and each the one the job holds: the
    /// number the system lists may be another's by the time it is opened, and the
    /// handle is asked, not the number. The parents of Git Bash's programs are mended
    /// ([`repair_cygwin_parents`]).
    fn hold(&self, ps: Ps) -> io::Result<Vec<Held>> {
        let mut held: Vec<Held> = self
            .process_ids()?
            .into_iter()
            .filter_map(|pid| match self.look_at(pid) {
                Looked::Held(one) => Some(one),
                Looked::Gone | Looked::Unreadable => None,
            })
            .collect();
        repair_cygwin_parents(&mut held, ps);
        Ok(held)
    }

    fn look_at(&self, pid: u32) -> Looked {
        // SAFETY: the rights a look at a process, and the wait that says it has gone,
        // need; the handle is closed by `Process`.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if handle.is_null() {
            // A number no process has any more is refused as no parameter: it ended since
            // the list. Any other refusal is of a process that is there.
            return match io::Error::last_os_error().raw_os_error() {
                Some(code) if code == ERROR_INVALID_PARAMETER as i32 => Looked::Gone,
                _ => Looked::Unreadable,
            };
        }
        let process = Process(handle);
        // One that ended since the list is no process of the job: its object is still
        // there to open while another handle to it is.
        if process.gone() {
            return Looked::Gone;
        }
        let mut inside = 0;
        // SAFETY: both handles are open, and `inside` is writable.
        let asked = unsafe { IsProcessInJob(process.0, self.handle, &mut inside) };
        if asked == 0 {
            return process.unread();
        }
        // Its number is another's now, which is no process of the job.
        if inside == 0 {
            return Looked::Gone;
        }
        let Some(began) = began(&process) else {
            return process.unread();
        };
        let exe = image_path(&process).unwrap_or_default();
        Looked::Held(Held {
            member: Member {
                key: ProcessKey { pid, began },
                command: command_line(&process).unwrap_or_default(),
                program: exe
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                exe,
                // A job object has no process groups.
                group: None,
                parent: None,
            },
            parent: parent_of(&process),
            process,
        })
    }

    /// The numbers of the job's processes. The system answers with as many as
    /// the room given holds, and says how many there are: the room is made
    /// larger for the second ask.
    fn process_ids(&self) -> io::Result<Vec<u32>> {
        let header =
            offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList) / size_of::<usize>();
        let mut room = 64;
        loop {
            // Words, so that the structure laid over it is aligned.
            let mut buffer = vec![0usize; header + room];
            // SAFETY: the buffer is writable for the size passed with it, and
            // the handle is open until drop.
            let queried = unsafe {
                QueryInformationJobObject(
                    self.handle,
                    JobObjectBasicProcessIdList,
                    buffer.as_mut_ptr().cast(),
                    size_of_val(buffer.as_slice()) as u32,
                    ptr::null_mut(),
                )
            };
            if queried == 0
                && io::Error::last_os_error().raw_os_error() != Some(ERROR_MORE_DATA as i32)
            {
                return Err(io::Error::last_os_error());
            }
            let list = buffer.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
            // SAFETY: the system wrote the structure's two counts at the start
            // of the buffer, which is aligned for it and as long as the header.
            let (assigned, listed) = unsafe {
                (
                    (*list).NumberOfAssignedProcesses as usize,
                    (*list).NumberOfProcessIdsInList as usize,
                )
            };
            if assigned > listed && assigned > room {
                room = assigned + 16;
                continue;
            }
            return Ok(buffer[header..header + listed.min(room)]
                .iter()
                .map(|id| *id as u32)
                .collect());
        }
    }
}

/// The security a window's job is made with: a protected list of one entry,
/// the owner's right to read its security and to ask it (`READ_CONTROL | JOB_OBJECT_QUERY`). An open
/// by the job's name can then only ask it (`IsProcessInJob`, its list of processes): it can't put a
/// process in it, change its limits (kill-on-close among them) or end it. The maker's own handle,
/// returned by `CreateJobObjectW`, keeps every right. **Limit:** the entry is the owner's, and an
/// elevated process's objects are owned by the Administrators group, so the job of an elevated host
/// can be asked only by an elevated reader (the live kit starts its own host, so they match).
const ASK_ONLY_SDDL: &str = "D:P(A;;0x20004;;;OW)";

/// A security descriptor the system made from text, freed when dropped.
struct Descriptor(*mut std::ffi::c_void);

impl Descriptor {
    /// [`ASK_ONLY_SDDL`] as a descriptor.
    fn ask_only() -> io::Result<Self> {
        let text: Vec<u16> = ASK_ONLY_SDDL
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut made = ptr::null_mut();
        // SAFETY: a NUL-terminated text and a place for the pointer the system allocates, freed
        // by `Drop` with `LocalFree`; the size is not asked.
        let converted = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut made,
                ptr::null_mut(),
            )
        };
        if converted == 0 || made.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(made))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the pointer was allocated by the conversion above and is freed once.
        unsafe { LocalFree(self.0) };
    }
}

/// A name for a window's job that no other has: `Local\ConsensFlow-pane-` and 128 random bits, in
/// the session's own namespace.
fn job_name() -> io::Result<String> {
    let mut unguessable = [0u8; 16];
    getrandom::fill(&mut unguessable).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(format!(
        r"Local\ConsensFlow-pane-{:032x}",
        u128::from_le_bytes(unguessable)
    ))
}

impl JobObject {
    /// Whether the process `key` names was started by a shell, as the job's port told when it
    /// joined ([`Births`]): false where its birth was not read.
    pub fn started_by_a_shell(&self, key: ProcessKey) -> bool {
        self.births
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .started_by_a_shell(key)
    }
}

impl Drop for JobObject {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and closed once; kill-on-close ends the tree.
        unsafe { CloseHandle(self.handle) };
        if let Some(port) = &self.port {
            // The listener is told to stop through a port this job holds open: it is never a
            // number the system may have given to another handle, whatever became of the
            // listener (T-1153's D3). The port is closed by the last of the two to let go.
            // SAFETY: the port is open, for the job holds it.
            unsafe { PostQueuedCompletionStatus(port.0, 0, STOP, ptr::null()) };
        }
    }
}

/// A completion port, closed when the last that holds it lets go: the job and the listener of
/// its births each hold it, so that neither can use a handle that is closed, or that the system
/// has given to another since.
struct Port(HANDLE);

// SAFETY: a completion port is a kernel handle, usable from any thread.
unsafe impl Send for Port {}
// SAFETY: the kernel serializes what is done to one port from several threads.
unsafe impl Sync for Port {}

impl Drop for Port {
    fn drop(&mut self) {
        // SAFETY: the handle is ours, and closed here once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The key of the message that tells the listener to stop: the job's own messages carry the key
/// the job was given, which is none.
const STOP: usize = 1;

/// Gives `job` a completion port, and starts the listener that reads each process as it joins
/// the job (`JOB_OBJECT_MSG_NEW_PROCESS`, whose overlapped pointer is the process's number): its
/// start, and whether the process that started it was a shell; and lets go of the birth of each
/// that exits (`JOB_OBJECT_MSG_EXIT_PROCESS`). None where the job could not be given a port or
/// the listener could not be started.
fn listen_for_births(job: HANDLE, births: &Arc<Mutex<Births>>) -> Option<Arc<Port>> {
    // SAFETY: no file is associated; a new port, with as many threads as processors.
    let raw = unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, ptr::null_mut(), 0, 1) };
    if raw.is_null() {
        return None;
    }
    // From here the port is closed by whoever lets go of it last, on every way out.
    let port = Arc::new(Port(raw));
    let association = JOBOBJECT_ASSOCIATE_COMPLETION_PORT {
        CompletionKey: ptr::null_mut(),
        CompletionPort: raw,
    };
    // SAFETY: the structure is the one the information class names, at its size; the job and
    // the port are open.
    let set = unsafe {
        SetInformationJobObject(
            job,
            JobObjectAssociateCompletionPortInformation,
            (&association as *const JOBOBJECT_ASSOCIATE_COMPLETION_PORT).cast(),
            size_of::<JOBOBJECT_ASSOCIATE_COMPLETION_PORT>() as u32,
        )
    };
    if set == 0 {
        return None;
    }
    let (listener, births) = (Arc::clone(&port), Arc::clone(births));
    std::thread::Builder::new()
        .name("cf-panes-job-births".to_owned())
        .spawn(move || read_births(&listener, &births))
        .ok()
        .map(|_| port)
}

/// Reads the messages of the job's port until it is told to stop.
fn read_births(port: &Port, births: &Mutex<Births>) {
    loop {
        let (mut message, mut key, mut overlapped) = (0u32, 0usize, ptr::null_mut::<OVERLAPPED>());
        // SAFETY: the port is open, for the listener holds it; the three are writable.
        let got = unsafe {
            GetQueuedCompletionStatus(port.0, &mut message, &mut key, &mut overlapped, u32::MAX)
        };
        if got == 0 && overlapped.is_null() {
            // The wait failed: nothing more will be told.
            return;
        }
        if key == STOP {
            return;
        }
        if got == 0 {
            continue;
        }
        // The process's number, in the place of the pointer.
        let pid = overlapped as usize as u32;
        match message {
            JOB_OBJECT_MSG_NEW_PROCESS => {
                if let Some((began, by_a_shell)) = read_birth(pid) {
                    births
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .record(pid, began, by_a_shell);
                }
            }
            // The birth of a process that ended is of no use to anyone, and a number may be
            // given to another.
            JOB_OBJECT_MSG_EXIT_PROCESS | JOB_OBJECT_MSG_ABNORMAL_EXIT_PROCESS => births
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .forget(pid),
            _ => {}
        }
    }
}

/// When the process `pid` began, and whether the process that started it was a shell, read now,
/// while its starter is most likely still there: none where it could not be read. A starter that
/// could not be read, or that began after the process (its number is another's), is no shell.
fn read_birth(pid: u32) -> Option<(u64, bool)> {
    let child = open(pid)?;
    let began = began(&child)?;
    let starter = parent_of(&child).and_then(open);
    let by_a_shell = starter.is_some_and(|starter| {
        began_before(&starter, began)
            && image_path(&starter)
                .is_some_and(|path| path.rsplit(['\\', '/']).next().is_some_and(is_a_shell))
    });
    Some((began, by_a_shell))
}

/// Whether `process` began no later than `at`: a number taken by a later process is not the
/// parent of one that began first.
fn began_before(process: &Process, at: u64) -> bool {
    began(process).is_some_and(|began| began <= at)
}

/// The process `pid`, opened to be read: none where it could not be.
fn open(pid: u32) -> Option<Process> {
    // SAFETY: the right a read of a process needs; the handle is closed by `Process`.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!handle.is_null()).then(|| Process(handle))
}

/// What a look at a number the job listed found: the process, held; that it is no
/// process of the job any more; or a process there that could not be read.
enum Looked {
    Held(Held),
    Gone,
    Unreadable,
}

/// A process of the job, held open: what was read of it is of the process the handle
/// is for.
struct Held {
    /// Open for as long as what was read of it is: a number is this process's while its
    /// handle is, so a parent named by number in the same look is the process held under it.
    process: Process,
    member: Member,
    /// The number of the process that started it, as the system names it.
    parent: Option<u32>,
}

/// A program of Git Bash's own kind that a script started names a parent that has gone (a
/// forked copy of the shell, which started it): the parent Git Bash says it has, a shell of
/// the job, is given instead, so that the chain from it to the shell the harness started is
/// whole ([`crate::cygwin`]). `held` is what a look has held: a parent is a member of it.
/// `ps -W` is asked (`ps`) only where a process of `held` is such and a `ps` is in the folder
/// of its program with the Cygwin layer it runs on (Git Bash's); a process it says nothing of,
/// or whose parent is no member, keeps the parent it named.
fn repair_cygwin_parents(held: &mut [Held], ps: Ps) {
    let members: HashSet<u32> = held.iter().map(|one| one.member.key.pid).collect();
    let orphans: Vec<(u32, PathBuf)> = held
        .iter()
        .filter(|one| one.parent.is_some_and(|parent| !members.contains(&parent)))
        .filter_map(|one| {
            let folder = Path::new(&one.member.exe).parent()?;
            Some((one.member.key.pid, folder.to_path_buf()))
        })
        .filter(|(_, folder)| crate::cygwin::runs_ps_in(folder, Path::is_file))
        .collect();
    if orphans.is_empty() {
        return;
    }
    for (pid, parent) in crate::cygwin::parents_of(&orphans, ps) {
        if !members.contains(&parent) {
            continue;
        }
        if let Some(one) = held.iter_mut().find(|one| one.member.key.pid == pid) {
            one.parent = Some(parent);
        }
    }
}

/// What `ps -W` of the folder `folder` says (Git Bash's own, which lists the Cygwin parent of
/// each of its programs): none where it did not answer in [`PS_TIME`]. It is started through
/// cf-process, on a runtime of its own for the moment it takes, with this process's
/// environment as it is: Git's `ps` needs the system's variables.
fn ps_w(folder: &Path) -> Option<String> {
    let run = cf_process::Run {
        program: folder.join("ps.exe"),
        args: vec!["-W".into()],
        verbatim: false,
    };
    let limits = cf_process::Limits {
        timeout: PS_TIME,
        max_buffer: PS_BYTES,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    runtime
        .block_on(cf_process::execute(
            &run,
            None,
            &cf_base::env::Env::from_process(),
            limits,
            |_| {},
        ))
        .ok()
}

/// How long a look waits for `ps -W`, and how much of it is read: a list of every process of the
/// machine, a line each. A `ps` that does not answer costs a look this and no more.
const PS_TIME: Duration = Duration::from_secs(3);
const PS_BYTES: usize = 8 * 1024 * 1024;

/// The members of `held`, each with the process that started it where that is one
/// of them and began first: a number a process took after its parent went is not its
/// parent's, which began after it.
fn members_of<'a>(held: impl Iterator<Item = &'a Held> + Clone) -> Vec<Member> {
    let keys: HashMap<u32, ProcessKey> = held
        .clone()
        .map(|held| (held.member.key.pid, held.member.key))
        .collect();
    held.map(|held| {
        let parent = held.parent.and_then(|number| {
            keys.get(&number)
                .filter(|parent| {
                    parent.pid != held.member.key.pid && parent.began <= held.member.key.began
                })
                .copied()
        });
        Member {
            parent,
            ..held.member.clone()
        }
    })
    .collect()
}

/// A process handle, closed when it goes.
struct Process(HANDLE);

impl Process {
    /// Whether the process is gone: its handle is signalled once its last thread is.
    fn gone(&self) -> bool {
        // SAFETY: the handle is open, and was opened with the right to wait on it; a wait
        // of no time only asks.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }

    /// Whether the process ends within [`ENDING`]: one that was being ended as it was read
    /// (T-906 on zeewin: a shell `Stop-Process` had ended, its path no longer to be read
    /// while its last thread went) fails a read before its handle is signalled.
    fn ends_soon(&self) -> bool {
        // SAFETY: the handle is open, and was opened with the right to wait on it.
        unsafe { WaitForSingleObject(self.0, ENDING) == WAIT_OBJECT_0 }
    }

    /// What a read of it that failed says: that it is gone, where it was ending, else that
    /// a process there could not be read.
    fn unread(&self) -> Looked {
        if self.ends_soon() {
            Looked::Gone
        } else {
            Looked::Unreadable
        }
    }
}

/// How long, in milliseconds, a look waits for a process whose read failed to end before
/// it says the process could not be read.
const ENDING: u32 = 200;

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `hold_one`, is not null, and is closed only here.
        unsafe { CloseHandle(self.0) };
    }
}

/// When the process began, as the system keeps it: 100 ns since 1601.
fn began(process: &Process) -> Option<u64> {
    let (mut created, mut ended, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: the handle is open and the four structures are writable.
    let read =
        unsafe { GetProcessTimes(process.0, &mut created, &mut ended, &mut kernel, &mut user) };
    (read != 0)
        .then(|| (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime))
}

/// The number of the process that started it, as the system names it, which may
/// be another process's by now: it is the parent only where that process began first
/// ([`members_of`]).
fn parent_of(process: &Process) -> Option<u32> {
    let mut information = PROCESS_BASIC_INFORMATION::default();
    let mut written = 0u32;
    // SAFETY: the structure is the one the information class names, at its size.
    let status = unsafe {
        NtQueryInformationProcess(
            process.0,
            ProcessBasicInformation,
            (&mut information as *mut PROCESS_BASIC_INFORMATION).cast(),
            size_of::<PROCESS_BASIC_INFORMATION>() as u32,
            &mut written,
        )
    };
    if status < 0 {
        return None;
    }
    u32::try_from(information.InheritedFromUniqueProcessId).ok()
}

/// The whole path the process's program runs from, as the system keeps it.
fn image_path(process: &Process) -> Option<String> {
    // The path a program may have is longer than the one most have.
    for room in [1_024usize, 32_768] {
        let mut path = vec![0u16; room];
        let mut length = room as u32;
        // SAFETY: the buffer is writable for `length` units, which the system
        // lowers to the units it wrote.
        let read = unsafe {
            QueryFullProcessImageNameW(
                process.0,
                PROCESS_NAME_WIN32,
                path.as_mut_ptr(),
                &mut length,
            )
        };
        if read != 0 {
            return Some(String::from_utf16_lossy(&path[..length as usize]));
        }
    }
    None
}

/// The command line the process was started with, as the system keeps it. None
/// where it cannot be read.
fn command_line(process: &Process) -> Option<String> {
    let mut needed = 0u32;
    // SAFETY: no buffer and no room for one: the call only says how much it needs.
    unsafe {
        NtQueryInformationProcess(
            process.0,
            ProcessCommandLineInformation,
            ptr::null_mut(),
            0,
            &mut needed,
        )
    };
    if (needed as usize) < size_of::<UNICODE_STRING>() {
        return None;
    }
    // Words, so that the string laid over it is aligned.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(size_of::<u64>())];
    // SAFETY: the buffer is writable for the size passed with it.
    let status = unsafe {
        NtQueryInformationProcess(
            process.0,
            ProcessCommandLineInformation,
            buffer.as_mut_ptr().cast(),
            size_of_val(buffer.as_slice()) as u32,
            &mut needed,
        )
    };
    if status < 0 {
        return None;
    }
    let bytes = size_of_val(buffer.as_slice());
    // SAFETY: the buffer is aligned for a UNICODE_STRING and at least as long as one (`needed`,
    // checked above), and the call wrote one there on success: its two numbers are read, and
    // nothing they point at.
    let (length, text) = unsafe {
        let string = &*buffer.as_ptr().cast::<UNICODE_STRING>();
        (usize::from(string.Length), string.Buffer.addr())
    };
    // The text should follow the string in the same buffer: where its address and length say
    // anything else (outside it, an odd length, past its end), nothing is read
    // (`the-pane-hosts-windows-command-line-read-trusts-the-returned-pointer`).
    let units = crate::counted::counted_units(
        buffer.as_ptr().addr(),
        bytes,
        size_of::<UNICODE_STRING>(),
        text,
        length,
    )?;
    // SAFETY: the buffer is `bytes` long and aligned for u16; the units are checked to lie
    // inside it.
    let all = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u16>(), bytes / 2) };
    let units = all.get(units)?;
    Some(String::from_utf16_lossy(units))
}

#[cfg(test)]
mod listener_tests;
#[cfg(test)]
mod tests;
