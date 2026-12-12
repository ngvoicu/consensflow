//! The Windows machine a run goes to, and any host `--host` names. Each is reached alike: Windows'
//! own OpenSSH server, whose default shell is Windows PowerShell 5.1 and whose login folder is the
//! profile, so ssh hands each the line `powershell -NoProfile -NonInteractive -EncodedCommand …`
//! and what scp sends to a name lands in the profile, beside the copy.
//!
//! - **zeewin2** (`ssh zeewin2`, 10.6.0.6 port 2222, user `AGV`): Gabriel's laptop
//!   (`DESKTOP-HK83944`, 16 threads, 31 GB), its copy `C:\Users\AGV\consensflow-build`. Its runs
//!   put CI's Node (`C:\Users\AGV\cf-tools\node`) first on PATH, not the laptop's own. Its ssh
//!   session has the user's full administrator token and `SeDebugPrivilege` enabled: the scripts
//!   rely on nothing it lacks.
//! - A host `--host` names that is not zeewin2 is reached as it is: a test machine of its own,
//!   with Node in Program Files.
//!
//! The laptop is poker-lab's too: its jobs hold `~/.compile-lock` (with an `owner` file in it)
//! in the laptop's Ubuntu, `zeelin` (10.6.0.6 port 22, in WSL2), while they run. So before a run
//! is sent there zeelin is asked, with short bounds ([`reach::PROBE`]), whether the owner
//! file is there: a run that finds it ends at once with 75, as the machine's own lock refuses a
//! run, having sent nothing. What zeelin does when it cannot say is read by whether ssh got a
//! connection (T-610). With WSL stopped nothing listens on port 22, and the laptop's firewall
//! has every profile block inbound by default with its one rule for port 22 (sshd's) off, so the
//! connection is dropped and times out: so it did for a port nothing listens on (2299, measured
//! 2026-10-26), which port 22 is then, and WSL itself was not stopped to see it, since that stops
//! poker-lab's jobs. A refused connection is the same Ubuntu, not running:
//!
//! - **no connection was made** (`ssh: connect to host …`): an Ubuntu that is not running, and
//!   no poker-lab job can hold a lock in it. That is said, and the run goes on;
//! - **a connection was made and nothing was said of the lock** (a banner that never came,
//!   which is how a loaded Ubuntu looks from outside; a host key that changed; a refused key;
//!   words in place of the answer; ssh ended by a signal): Ubuntu may be running a job, so the
//!   run is refused with 75, as when the lock is held.
//!
//! A run neither takes the lock nor waits on it, and a poker-lab job that starts while a run
//! goes on is not seen.
//!
//! **Every machine is asked what is on its copy** (a host `--host` names too, T-777 P2-1): a
//! run in the copy, or a program that holds its run lock, makes it busy, and the head of a queue
//! waits for it instead of uploading its tree into a 75 (and each run behind it after it). Only a
//! machine the runner shares has poker-lab to ask of and a disk floor.
//!
//! The laptop's C: holds Gabriel's own files and WSL's disk: a run there is sent only while its
//! profile's disk has [`FLOOR_GIB`] free, as the laptop's PowerShell says it, and is refused with
//! 75 below it.
//!
//! The default, where neither `--machine` nor `--host` is given, is zeewin2: a run that finds it
//! busy waits its turn in its queue, as a run that names it does.

use super::reach;
use super::script::{encode_script, LOCK, OWNER};

use crate::context::Context;
use crate::process::{self, Invocation};

/// The machines `--machine` names.
pub const NAMES: [&str; 1] = ["zeewin2"];

/// How much of zeewin2's C: must be free for a run to be sent, in GiB. It is Gabriel's laptop,
/// and a run's build is tens of GB (a build folder held 64 GB of `debug` a day after it was
/// emptied, 2026-10-25): a run that filled the disk would stop the laptop, and poker-lab's jobs,
/// whose WSL disk grows on the same C:.
const FLOOR_GIB: u64 = 50;

/// A Windows machine, as a run reaches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    /// What the runner calls it.
    pub name: String,
    /// The ssh host it is.
    pub host: String,
    /// The folder of the Node a run puts first on its PATH, in PowerShell's words.
    pub node: String,
    /// What a run must find before it is sent, on a machine that is not the runner's alone.
    pub shared: Option<Shared>,
    /// Whether it is a test machine: an account and a login store of its own, which the live kit
    /// may renew a login in (`CONSENSFLOW_TEST_MACHINE`). zeewin2 is none: since 2026-11-22 its
    /// account is its owner's own (T-2007 round 3).
    pub marked: bool,
}

/// A machine another project uses too, and whose disk is its owner's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shared {
    /// The ssh host of the Linux beside it, where the other project's lock is.
    pub linux: String,
    /// The file, from that Linux user's home, that says the other project's job holds the machine.
    pub lock: String,
    /// How much of the profile's disk must be free for a run to be sent, in GiB.
    pub floor_gib: u64,
}

/// Node's folder on a machine whose Node is the one in Program Files.
const PROGRAM_FILES_NODE: &str = r"C:\Program Files\nodejs";

impl Machine {
    /// The machine `--machine` calls `name`, if it is one.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "zeewin2" => Some(Self::laptop()),
            _ => None,
        }
    }

    /// zeewin2, Gabriel's laptop: the machine a run goes to when it names none.
    pub fn laptop() -> Self {
        Self {
            name: "zeewin2".into(),
            host: "zeewin2".into(),
            node: r"$env:USERPROFILE\cf-tools\node".into(),
            shared: Some(Shared {
                linux: "zeelin".into(),
                lock: ".compile-lock/owner".into(),
                floor_gib: FLOOR_GIB,
            }),
            marked: false,
        }
    }

    /// The machine `--host` names, reached as it is: a test machine of its own.
    pub fn at(host: &str) -> Self {
        Self {
            name: host.into(),
            host: host.into(),
            node: PROGRAM_FILES_NODE.into(),
            shared: None,
            marked: true,
        }
    }

    /// Whether a run may be sent now, for the copy `dir`: why not if it may not
    /// ([`Ready::Refused`], which the run ends with 75), and what was found that the person is told
    /// of if it may. A machine that could not be asked is the error.
    pub fn ready(&self, context: &Context, dir: &str) -> Result<Ready, String> {
        Ok(match self.look(context, dir)? {
            (Ready::Go(_), Busy::Run) => Ready::Refused(format!(
                "{} is busy: a run goes on there, and no run goes while it does.",
                self.name
            )),
            (Ready::Go(_), Busy::Lock) => Ready::Refused(format!(
                "{} is busy: {LOCK_HELD}, and no run goes while it does.",
                self.name
            )),
            (ready, _) => ready,
        })
    }

    /// [`Machine::ready`], and what holds the copy besides: a run of this runner, or a program
    /// that took its lock. Every machine is asked what is on its copy, the runner's own as well
    /// as the laptop: the head of a queue that does not ask uploads its tree into the 75 of a holder
    /// outside the queue (a tree whose runner predates the queue, another project's copy), and
    /// each run behind it does the same in its turn (T-777, P2-1). Only a machine the runner
    /// shares has poker-lab to ask of and a disk floor.
    fn look(&self, context: &Context, dir: &str) -> Result<(Ready, Busy), String> {
        let mut said = Vec::new();
        if let Some(shared) = &self.shared {
            match lock_of(context, shared) {
                Lock::Held => {
                    let why = format!(
                        "{} is busy: poker-lab's job holds it (~/{} on {}), and no run goes while it does.",
                        self.name, shared.lock, shared.linux
                    );
                    return Ok((Ready::Refused(why), Busy::No));
                }
                Lock::Free => {}
                Lock::NotRunning(why) => said.push(format!(
                    "{} did not answer ({why}), so Ubuntu is not running there and no poker-lab job can hold its lock: going on",
                    shared.linux
                )),
                Lock::Unknown(why) => {
                    let why = format!(
                        "{} may be busy: {} answered, but not with whether poker-lab's job holds it ({why}), and no run goes while that is not known.",
                        self.name, shared.linux
                    );
                    return Ok((Ready::Refused(why), Busy::No));
                }
            }
        }
        let state = self.state(context, dir)?;
        if let Some(shared) = &self.shared {
            if state.free_gib < shared.floor_gib {
                let why = format!(
                    "{} is short of disk: a run needs {} GiB free there, and it has {}.",
                    self.name, shared.floor_gib, state.free_gib
                );
                return Ok((Ready::Refused(why), Busy::No));
            }
        }
        let busy = if state.running {
            Busy::Run
        } else if state.held {
            Busy::Lock
        } else {
            Busy::No
        };
        Ok((Ready::Go(said), busy))
    }

    /// What the machine says of its profile's disk and of a run in the copy `dir`.
    fn state(&self, context: &Context, dir: &str) -> Result<State, String> {
        let script = state_script(dir);
        let line = format!(
            "powershell -NoProfile -NonInteractive -EncodedCommand {}",
            encode_script(&script).map_err(|refusal| refusal.to_string())?
        );
        let asked = probe(context, &self.host).arg(line);
        let answer =
            process::capture(&asked, &context.env).map_err(|failure| failure.to_string())?;
        if answer.code != 0 {
            if reach::went_silent(&answer.stderr) {
                return Err(format!(
                    "{} did not say what it has free: {}",
                    self.name,
                    reach::silent_words(&self.host, reach::PROBE)
                ));
            }
            return Err(format!(
                "{} did not say what it has free (ssh ended with status {}{})",
                self.name,
                answer.code,
                said_as(&answer.stderr)
            ));
        }
        State::read(&answer.stdout).ok_or_else(|| {
            format!(
                "{} did not say what it has free: {:?}",
                self.name, answer.stdout
            )
        })
    }
}

/// What holds a machine's copy beside the run being asked about.
#[derive(Debug, PartialEq, Eq)]
enum Busy {
    No,
    /// A run of this runner (its owner file names a live PowerShell).
    Run,
    /// A program that took the run lock without the owner file: a session of another tool.
    Lock,
}

/// How a lock that no run of this runner holds is told.
const LOCK_HELD: &str =
    "its run lock is held by a program that is not a run of this runner (another tool's session)";

/// Whether a run may be sent to a machine now.
#[derive(Debug, PartialEq, Eq)]
pub enum Ready {
    /// It may: with what is to be said of it on the error stream.
    Go(Vec<String>),
    /// It may not, and why: the run ends with 75, having sent nothing.
    Refused(String),
}

/// What the other project's lock is, as its Linux says.
#[derive(Debug, PartialEq, Eq)]
enum Lock {
    Held,
    Free,
    /// No connection was made to the Linux, and why: it is not running.
    NotRunning(String),
    /// A connection was made and the Linux did not say, and why: it may be running a job.
    Unknown(String),
}

/// `ssh` to `host` as a probe is: it asks nothing of a person and waits [`reach::PROBE`]'s bounds
/// for the connection (and the banner, which `ConnectTimeout` covers) and for a peer that goes
/// silent. What it runs there is not bounded: a program that hangs with sshd alive holds it.
fn probe(context: &Context, host: &str) -> Invocation {
    reach::ssh(context, host, reach::PROBE)
}

/// Asks `shared`'s Linux whether its lock is held, waiting [`reach::PROBE`]'s bounds for it.
fn lock_of(context: &Context, shared: &Shared) -> Lock {
    let asked = probe(context, &shared.linux).arg(format!(
        "if [ -e ~/{} ]; then echo held; else echo free; fi",
        shared.lock
    ));
    match process::capture(&asked, &context.env) {
        Ok(answer) if answer.code == 0 => match answer.stdout.trim() {
            "held" => Lock::Held,
            "free" => Lock::Free,
            said => Lock::Unknown(format!("it said {said:?}")),
        },
        Ok(answer) => {
            let why = if reach::went_silent(&answer.stderr) {
                reach::silent_words(&shared.linux, reach::PROBE)
            } else {
                format!(
                    "ssh ended with status {}{}",
                    answer.code,
                    said_as(&answer.stderr)
                )
            };
            // ssh says `ssh: connect to host …` where it made no connection, and nothing of the sort
            // after one: a banner that never came, a key it refused, a login that failed.
            if answer.stderr.contains("ssh: connect to host") {
                Lock::NotRunning(why)
            } else {
                Lock::Unknown(why)
            }
        }
        Err(failure) => Lock::Unknown(failure.to_string()),
    }
}

/// What a machine said of itself.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct State {
    /// What its profile's disk has free, in whole GiB.
    pub(super) free_gib: u64,
    /// Whether a run of this runner holds the copy (its owner file is there).
    pub(super) running: bool,
    /// Whether its run lock is held and cannot be opened to share: by a run, or by a program that
    /// took it the same way.
    pub(super) held: bool,
}

impl State {
    /// The state `text` says: a line `free N`, and a line `run` if a run holds the copy.
    pub(super) fn read(text: &str) -> Option<Self> {
        let free_gib = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("free ")?.trim().parse().ok())?;
        let running = text.lines().any(|line| line.trim() == "run");
        let held = text.lines().any(|line| line.trim() == "held");
        Some(Self {
            free_gib,
            running,
            held,
        })
    }
}

/// The script that says what the machine's profile's disk has free (`free N`, whole GiB) and, if
/// a run holds the copy `dir`, `run`. A run holds it if the process its owner file ([`OWNER`])
/// names is alive: a PowerShell started before the file was written, as the run's own script
/// reads its process file. The file outlives a run that the machine ended (a reboot, a battery,
/// a BSOD), and a process id may be taken by a later program: neither is a run. It ends with
/// `exit 0`: on a machine with no owner file the failed `Get-Content` leaves `$?` false, and a
/// script whose last statement runs no command ends with 1, which the runner reads as a machine
/// that did not say (the live run on zeewin2, 2026-10-26, found it). And `held` if the run lock
/// ([`LOCK`]) cannot be opened to share with others, which says that something holds it that
/// opened it to share with no one: a run, or a program that took it by the same protocol (T-708's
/// session held zeewin2's for an hour while runs asked and were refused). The look opens the file
/// to share and lets it go at once, so that it takes nothing; a run that opens it in that moment
/// is refused as if it were held, which the waiting run that asked takes up again.
pub fn state_script(dir: &str) -> String {
    format!(
        "$ProgressPreference = 'SilentlyContinue'\n\
         \"free $([math]::Floor((Get-Item $env:USERPROFILE).PSDrive.Free / 1GB))\"\n\
         $owner = Join-Path (Join-Path $env:USERPROFILE '{dir}') '{OWNER}'\n\
         $of = @(Get-Content -LiteralPath $owner -ErrorAction SilentlyContinue)\n\
         $run = if ($of.Count -ge 2) {{ try {{ Get-Process -Id ([int]$of[1]) -ErrorAction Stop | Where-Object {{ ($_.Name -in @('powershell', 'pwsh')) -and $_.StartTime -le (Get-Item -LiteralPath $owner).LastWriteTime }} }} catch {{}} }}\n\
         if ($run) {{ 'run' }}\n\
         $lock = Join-Path (Join-Path $env:USERPROFILE '{dir}') '{LOCK}'\n\
         $held = if (Test-Path -LiteralPath $lock) {{ try {{ $probe = [IO.File]::Open($lock, 'Open', 'ReadWrite', 'ReadWrite'); $probe.Dispose(); $false }} catch [IO.IOException] {{ $true }} catch {{ $false }} }} else {{ $false }}\n\
         if ($held) {{ 'held' }}\n\
         exit 0\n"
    )
}

/// What a program said on its error stream, after a colon, as one line, or nothing.
fn said_as(stderr: &str) -> String {
    let said: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if said.is_empty() {
        String::new()
    } else {
        format!(": {}", said.join("; "))
    }
}

#[cfg(test)]
mod tests;
