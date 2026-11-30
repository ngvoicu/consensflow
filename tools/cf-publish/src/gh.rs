//! GitHub, as the publisher touches it: `gh`, a program the runner has, run as a process. [`Gh`]
//! is what the publisher asks of it, so that the tests stand in a simulator of GitHub for the
//! program; [`Runner`] is the publisher's way of asking: every call is logged, and one that must
//! succeed says what it was for when it does not.
//!
//! What `gh` answers is bytes: an asset of a release is a binary file, and nothing here turns
//! an answer into text except the one place that reads JSON ([`crate::api`]).

use std::path::Path;

use crate::failure::Failure;
use crate::process;

/// What a `gh` call answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

impl Answer {
    /// What it printed, as text: for words, never for a file.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// Whether GitHub said the thing asked for is not there (an HTTP 404).
    pub fn is_not_found(&self) -> bool {
        let said = self.stderr.to_lowercase();
        self.status != 0 && (said.contains("http 404") || said.contains("not found"))
    }

    /// What it said when it failed, in a line.
    pub fn said(&self) -> String {
        let said = if self.stderr.trim().is_empty() {
            self.text()
        } else {
            self.stderr.clone()
        };
        let said = said.trim();
        if said.is_empty() {
            format!("gh exited {}", self.status)
        } else {
            said.to_string()
        }
    }
}

/// One call of `gh`.
pub trait Gh {
    /// Runs `gh` with `args` in the folder `cwd`, where the relative paths among
    /// the arguments are.
    fn run(&self, args: &[String], cwd: &Path) -> Answer;
}

/// The `gh` of the machine, found on its PATH: the token and the repository it
/// works on are the environment's (`GH_TOKEN`, `GH_REPO`).
pub struct ProcessGh;

impl Gh for ProcessGh {
    fn run(&self, args: &[String], cwd: &Path) -> Answer {
        match process::capture("gh", args, Some(cwd)) {
            Ok(output) => Answer {
                status: output.code,
                stdout: output.stdout,
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            },
            Err(cause) => Answer {
                status: 1,
                stdout: Vec::new(),
                stderr: format!("gh could not be started: {cause}"),
            },
        }
    }
}

/// The publisher's way of asking `gh`, in the folder the release was built in (or the scratch
/// folder a feed command works in).
pub struct Runner<'a> {
    gh: &'a dyn Gh,
    dir: &'a Path,
    log: &'a dyn Fn(&str),
}

impl<'a> Runner<'a> {
    /// A runner of `gh` calls in `dir`, which says each call to `log`.
    pub fn new(gh: &'a dyn Gh, dir: &'a Path, log: &'a dyn Fn(&str)) -> Self {
        Self { gh, dir, log }
    }

    /// The folder its calls run in.
    pub fn dir(&self) -> &Path {
        self.dir
    }

    /// Says `line` to the log.
    pub fn log(&self, line: &str) {
        (self.log)(line);
    }

    /// A call, whatever it answers.
    pub fn ask(&self, args: &[&str]) -> Answer {
        self.log(&format!("gh {}", args.join(" ")));
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        self.gh.run(&args, self.dir)
    }

    /// What a call that must succeed printed, as bytes; and what it was for when it did not.
    pub fn must_bytes(&self, args: &[&str], what: &str) -> Result<Vec<u8>, Failure> {
        let answer = self.ask(args);
        if answer.status != 0 {
            return Err(Failure::new(format!("{what}: {}", answer.said())));
        }
        Ok(answer.stdout)
    }

    /// The text of a call that must succeed, and what it was for when it did not.
    pub fn must(&self, args: &[&str], what: &str) -> Result<String, Failure> {
        self.must_bytes(args, what)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    }
}
