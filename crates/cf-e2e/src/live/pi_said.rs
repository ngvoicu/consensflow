//! What the live kit says of its own Pi (K4, `live-kit-pi-of-its-own.md` section 6): a closed list
//! of sentences, one enum, as the product's `StartFailure` is. Only these are ever filled in: the
//! kit's Pi version, a count, an exit code, a step's name, a provider's or a model's name where the
//! pinned Pi's own packaged catalog has it ([`super::own_pi::Catalog`]), a name of the names table
//! ([`super::ground::names`]), a harness's name, a span of time, and how many folders above the base
//! a name was found.
//!
//! Never: a word Pi or npm wrote on either stream, the daemon's free reason, a key, a token, a
//! variable's name read from a login, a name Pi's own catalog does not have, a file's or an
//! extension's name, a path outside the run's root, or a word of the caller's as it came. What Pi
//! and npm said stays in the run's root and goes with it.

use std::fmt;
use std::time::Duration;

use super::machine::Harness;

/// What a person whose temp folder is inside their home is told: a stand-in rig makes its Pi
/// below it, and the kit takes no folder below a home for a Pi.
const TMPDIR_OUTSIDE: &str =
    ". If your temp folder is inside your home, set TMPDIR to one outside it";

/// A step of the install of the kit's Pi ([`super::own_pi`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The release's files read and the lock made whole.
    Lock,
    /// `npm ci` fetching and installing the tree.
    Install,
    /// Every link of the program leading inside it.
    Links,
    /// The launcher written and its version read.
    Verify,
}

impl Step {
    const fn name(self) -> &'static str {
        match self {
            Self::Lock => "lock",
            Self::Install => "install",
            Self::Links => "links",
            Self::Verify => "verify",
        }
    }
}

/// One of the three registered files of the run's Pi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Registered {
    /// `<Pi root>/bin/pi`, the kit's launcher.
    Launcher,
    /// The checked `dist/bundle/cli.js`.
    Script,
    /// The checked Node.
    Node,
}

impl Registered {
    const fn name(self) -> &'static str {
        match self {
            Self::Launcher => "the launcher",
            Self::Script => "Pi's script",
            Self::Node => "Node",
        }
    }
}

/// Why a folder is no ground of the run's ([`super::ground::Root::ground`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotGround {
    /// It is not there.
    Missing,
    /// It is no folder.
    NotFolder,
    /// It is a link.
    Link,
    /// It resolves to another spelling than its own.
    Spelled,
    /// It is not the root's or below it.
    Outside,
    /// The root is not the folder the door made.
    RootChanged,
    /// A lookup of it failed for another reason than its absence.
    Unreadable,
    /// A `.git` between it and the root is a file.
    GitFile,
    /// A `.git` between it and the root is a link.
    GitLink,
    /// A `.git` between it and the root has a `commondir`.
    GitCommondir,
}

impl NotGround {
    const fn said(self) -> &'static str {
        match self {
            Self::Missing => "is not there",
            Self::NotFolder => "is no folder",
            Self::Link => "is a link",
            Self::Spelled => "resolves to another spelling than its own",
            Self::Outside => "is not inside the run's Pi root",
            Self::RootChanged => "is in a Pi root that is not the folder the run made",
            Self::Unreadable => "could not be looked at",
            Self::GitFile => "has a `.git` file between it and the run's Pi root, which Pi follows",
            Self::GitLink => "has a `.git` link between it and the run's Pi root",
            Self::GitCommondir => {
                "has a `.git` between it and the run's Pi root that names a `commondir`, which Pi follows"
            }
        }
    }
}

/// Why a base cannot hold the run's Pi root ([`super::ground::Base`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoBase {
    /// It is reached through a link that is not the system's own name for its temp folders.
    Link,
    /// It is the account's home or below it.
    InHome,
    /// Another account may write in it, and it is no shared folder the system keeps so.
    OthersWrite,
    /// Its owner or its rights could not be read.
    Unreadable,
    /// It is owned by another account, and it is no shared folder the system keeps.
    NotOwned,
    /// It cannot be resolved.
    Unresolved,
    /// No folder named by the rule is clear and safe.
    NoneClear,
}

impl NoBase {
    const fn said(self) -> &'static str {
        match self {
            Self::Link => "is reached through a link",
            Self::InHome => "is the account's home or inside it",
            Self::OthersWrite => "lets other accounts write in it",
            Self::Unreadable => "has an owner or rights that could not be read",
            Self::NotOwned => "is owned by another account",
            Self::Unresolved => "cannot be resolved",
            Self::NoneClear => "is not clear of what Pi and Node read from above",
        }
    }
}

/// The kind of a copied login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginKind {
    /// An API key.
    Key,
    /// An OAuth login.
    OAuth,
}

/// A folder of a search path the kit's Pi rule refused ([`super::own_pi::path_holds`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathWhy {
    /// A folder that is neither the run's nor one of the system's fixed folders.
    NotRuns,
    /// A folder other than the run's Pi `bin` holds a `pi`.
    AnotherPi,
    /// The run's Pi launcher is not the first `pi` found.
    NotFirst,
    /// The registered `pi` that only exits is missing or changed.
    Sentinel,
    /// A home or tool folder the product looks in after the path is not the run's.
    Homes,
    /// The product's own lookup (`found`) finds another `pi` than the run's.
    Found,
}

impl PathWhy {
    const fn said(self) -> &'static str {
        match self {
            Self::NotRuns => {
                "a folder of its search path is neither the run's nor one of the system's fixed folders"
            }
            Self::AnotherPi => "a folder of its search path other than the run's Pi holds a `pi`",
            Self::NotFirst => "the first `pi` it finds is not the run's",
            Self::Sentinel => "the kit's `pi` that only exits is missing or changed",
            Self::Homes => "a home or a tool folder the product looks for Pi in is not the run's",
            Self::Found => "the product's own lookup finds another `pi` than the run's",
        }
    }
}

/// Where a start the path rule refused was going to happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Starter {
    /// The rig's daemon.
    Daemon,
    /// The Admin page's daemon.
    Admin,
    /// The helper's own process.
    Helper,
    /// The question the helper asks.
    Question,
    /// A window of the rig.
    Window,
}

impl Starter {
    const fn said(self) -> &'static str {
        match self {
            Self::Daemon => "the rig's daemon",
            Self::Admin => "the Admin page's daemon",
            Self::Helper => "the helper",
            Self::Question => "the helper's question",
            Self::Window => "a window",
        }
    }
}

/// What the kit says of its own Pi: the one way a message about it is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PiSaid {
    /// A version that is not the kit's pin was asked for (`--pi <version>`, `--pi newest`).
    NotThePin { pin: String },
    /// A release's check, on a pin that is behind the newest published Pi (or a release service
    /// that did not answer).
    PinBehind { pin: String },
    /// The pin is not proved on this platform.
    NotProvedHere { pin: String, platform: &'static str },
    /// A program the install needs is not on the run's first search path.
    NoProgram { program: &'static str },
    /// Node is older than the lock's `engines.node`.
    NodeTooOld { pin: String },
    /// A family package of the lock that the release file does not name.
    FamilyNotInRelease { pin: String, count: usize },
    /// Packages of the lock left with no hash.
    Uncovered { pin: String, count: usize },
    /// npm ended with another code than 0.
    NpmEnded { pin: String, code: Option<i32> },
    /// Links of the program leading outside it.
    LinksLeadOut { pin: String, count: usize },
    /// The launcher said another version than the pin, or none.
    VersionSaid { pin: String },
    /// A step failed in a way of its own (a file the kit writes in its own root).
    StepFailed { pin: String, step: Step },
    /// A registered file is not as it was registered.
    Changed { which: Registered },
    /// The base cannot hold a root.
    NoBase { why: NoBase },
    /// The root is not private to the account.
    RootNotPrivate,
    /// A name of the table is above the root.
    Above { name: &'static str, folders: usize },
    /// A folder above the root could not be looked at.
    AboveUnreadable { folders: usize },
    /// A folder a Pi process is given is no ground.
    NotGround { why: NotGround },
    /// A real Pi beside another real harness.
    Mixed { other: Harness },
    /// A real harness's window in a rig whose project base is Pi's ground.
    MixedAtRelay { other: Harness },
    /// A Pi window in a rig with no run's Pi.
    NoRunsPi,
    /// A Pi that is not the run's.
    NotTheRunsPi,
    /// A window's word the table does not know.
    UnknownWord,
    /// A file a window's word names is no file of the run's.
    WordFile { flag: &'static str },
    /// A held window's folder changed before its release.
    ChangedWhileHeld,
    /// The path rule refused a start.
    Path { at: Starter, why: PathWhy },
    /// No stored login for the provider of the model.
    NoLogin {
        providers: Vec<&'static str>,
        others: usize,
    },
    /// The stored key is a command.
    KeyIsCommand,
    /// The stored key holds a variable.
    KeyHoldsVariable,
    /// The login runs short of the run, that of `provider` (a name of Pi's own catalog).
    Short {
        provider: &'static str,
        left: Duration,
        needs: Duration,
    },
    /// The stored login is of a shape the kit does not take.
    LoginShape,
    /// The login a run is on, said before anything is installed.
    RunsOn {
        provider: &'static str,
        kind: LoginKind,
    },
    /// A login charged by use, for a model the case did not name.
    ChargedNotNamed { provider: &'static str },
    /// The model names no provider of Pi's own catalog.
    ModelNotInCatalog,
    /// The run's Pi models are not all on one provider.
    OneProvider,
    /// The run's Pi lists no model for the provider.
    NoModels { pin: String, kind: LoginKind },
    /// The run's Pi lists models for the provider, not the one asked.
    NotListed { pin: String, count: usize },
    /// A model read failed.
    ReadFailed { pin: String },
    /// A refresh of Pi's catalogs was asked in a kit run.
    RefreshAsked,
    /// A case's extension resolves outside the checkout or into a store.
    ExtensionOutside,
    /// The kit's Pi started for a version read ended with another code.
    Ended { pin: String, code: Option<i32> },
}

impl fmt::Display for PiSaid {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let span = super::login::span;
        match self {
            Self::NotThePin { pin } => write!(
                out,
                "The live kit starts only a Pi its offline proof passed on, Pi {pin} (the kit's own); \
                 the version asked for is not it. `cargo xtask live pi-pin <version>` proves another"
            ),
            Self::PinBehind { pin } => write!(
                out,
                "A release's check runs the newest published Pi, and the kit's pin, Pi {pin}, is not it (or Pi's release service did not say): `cargo xtask live pi-pin newest` proves and pins the newest"
            ),
            Self::NotProvedHere { pin, platform } => write!(
                out,
                "The kit's Pi {pin} is not proved on {platform}: no live Pi case runs here"
            ),
            Self::NoProgram { program } => write!(
                out,
                "A live Pi run installs Pi with Node and npm found on the run's search path, and {program} is not there"
            ),
            Self::NodeTooOld { pin } => write!(
                out,
                "Node on the run's search path is older than the kit's Pi {pin} needs"
            ),
            Self::FamilyNotInRelease { pin, count } => write!(
                out,
                "The kit's Pi {pin} was not installed (step lock): {count} of its family's packages in the lock are not in its release file"
            ),
            Self::Uncovered { pin, count } => write!(
                out,
                "The kit's Pi {pin} was not installed (step lock): {count} packages of the lock have no hash"
            ),
            Self::NpmEnded { pin, code } => write!(
                out,
                "The kit's Pi {pin} was not installed (step install): npm ended with {}",
                code_said(*code)
            ),
            Self::LinksLeadOut { pin, count } => write!(
                out,
                "The kit's Pi {pin} was not installed (step links): {count} links of its program lead outside it"
            ),
            Self::VersionSaid { pin } => write!(
                out,
                "The kit's Pi {pin} was not installed (step verify): its launcher did not say {pin}"
            ),
            Self::StepFailed { pin, step } => write!(
                out,
                "The kit's Pi {pin} was not installed (step {}): a file of the run's root could not be made",
                step.name()
            ),
            Self::Changed { which } => write!(
                out,
                "The run's Pi is not started: {} is not the file the run registered",
                which.name()
            ),
            Self::NoBase { why } => write!(
                out,
                "The run's Pi has no root: the base {}. Name a base outside the home with --base <folder>",
                why.said()
            ),
            Self::RootNotPrivate => write!(
                out,
                "The run's Pi root is not the account's alone, so no login is written in it"
            ),
            Self::Above { name, folders } => write!(
                out,
                "The run's Pi is not started: {name} is {folders} folders above the base, and Pi or Node reads it from above{TMPDIR_OUTSIDE}"
            ),
            Self::AboveUnreadable { folders } => write!(
                out,
                "The run's Pi is not started: a folder {folders} above the base could not be looked at{TMPDIR_OUTSIDE}"
            ),
            Self::NotGround { why } => write!(
                out,
                "The run's Pi is not started: the folder it is given {}",
                why.said()
            ),
            Self::Mixed { other } => write!(
                out,
                "A real Pi is not seated beside a real {}: the other harnesses keep their project base below the account's home, and one rig has one project base",
                proper(*other)
            ),
            Self::MixedAtRelay { other } => write!(
                out,
                "A window of a real {} is not opened in a rig whose project base is the run's Pi ground",
                proper(*other)
            ),
            Self::NoRunsPi => write!(
                out,
                "A Pi window is not opened: this rig seated no Pi of the run's"
            ),
            Self::NotTheRunsPi => write!(
                out,
                "A Pi that is not the run's is not started"
            ),
            Self::UnknownWord => write!(
                out,
                "A Pi window is not opened: it is given a word the kit's table of Pi's launch does not know"
            ),
            Self::WordFile { flag } => write!(
                out,
                "A Pi window is not opened: the file its {flag} names is no file of the run's"
            ),
            Self::ChangedWhileHeld => write!(
                out,
                "A held Pi window is not opened: its folder is no ground of the run's at its release"
            ),
            Self::Path { at, why } => write!(
                out,
                "{} is not started in a run with a Pi: {}",
                capital(at.said()),
                why.said()
            ),
            Self::NoLogin { providers, others } => {
                let kept = if providers.is_empty() {
                    "none of Pi's own catalog".to_owned()
                } else {
                    providers.join(", ")
                };
                write!(
                    out,
                    "Pi keeps no login for that provider; it keeps logins for {kept} and {others} others. A kit run uses a login Pi itself keeps: log in to that provider in pi with /login, or name a model of a provider it keeps with --models pi=…"
                )
            }
            Self::KeyIsCommand => write!(
                out,
                "Pi's stored key for that provider is a command, which a kit window would run; a kit run takes a key Pi stores whole"
            ),
            Self::KeyHoldsVariable => write!(
                out,
                "Pi's stored key for that provider holds a variable, which a kit window would not find; a kit run takes a key Pi stores whole"
            ),
            Self::Short {
                provider,
                left,
                needs,
            } => write!(
                out,
                "Pi's login for {provider} has {} left, and the run needs {}: send one message on {provider} in pi (Pi renews a login when it uses it), then run again",
                span(*left),
                span(*needs)
            ),
            Self::RunsOn { provider, kind } => write!(
                out,
                "The kit's Pi runs on Pi's own `{provider}` login, {}",
                match kind {
                    LoginKind::Key => "an API key, charged by use",
                    LoginKind::OAuth => "an OAuth login",
                }
            ),
            Self::ChargedNotNamed { provider } => write!(
                out,
                "Pi's `{provider}` login is an API key, charged by use: a kit run takes it only where --models pi=… names a model of it"
            ),
            Self::LoginShape => write!(
                out,
                "Pi's stored login for that provider is of a shape the kit does not take"
            ),
            Self::OneProvider => write!(
                out,
                "A kit run's Pi windows are on the models of one provider, and the models asked for are not"
            ),
            Self::ModelNotInCatalog => write!(
                out,
                "The model asked for is not in the kit's Pi's own catalog; a kit run uses a model of Pi's own catalog"
            ),
            Self::NoModels { pin, kind } => write!(
                out,
                "The kit's Pi {pin} lists no model for that provider with the login copied ({})",
                match kind {
                    LoginKind::Key => "an API key",
                    LoginKind::OAuth => "an OAuth login",
                }
            ),
            Self::NotListed { pin, count } => write!(
                out,
                "The kit's Pi {pin} lists {count} models for that provider, and the model asked for is none of them"
            ),
            Self::ReadFailed { pin } => write!(
                out,
                "The kit's Pi {pin} did not give its model list"
            ),
            Self::RefreshAsked => write!(
                out,
                "A refresh of Pi's catalogs was asked in a kit run, which uses the pinned Pi's packaged catalog"
            ),
            Self::ExtensionOutside => write!(
                out,
                "A case's Pi extension is not copied: it resolves outside the checkout or into a store"
            ),
            Self::Ended { pin, code } => write!(
                out,
                "The kit's Pi {pin} ended with {}",
                code_said(*code)
            ),
        }
    }
}

fn code_said(code: Option<i32>) -> String {
    code.map_or_else(|| "no code".to_owned(), |code| format!("code {code}"))
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

const fn proper(harness: Harness) -> &'static str {
    match harness {
        Harness::Claude => "Claude Code",
        Harness::Codex => "Codex",
        Harness::Pi => "Pi",
        Harness::Devin => "Devin",
        Harness::Muse => "Muse Code",
        Harness::Agy => "agy",
    }
}

/// Every sentence of the closed list a reader of Pi rendered as text for a sink that carries
/// text ([`PiSaid::render`]): a text that is none of them is not printed where a sentence of the
/// list goes (`agents::validate_rows`).
static RENDERED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

impl PiSaid {
    /// The sentence as text, kept as one the closed list made.
    pub fn render(&self) -> String {
        let text = self.to_string();
        let mut held = RENDERED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !held.contains(&text) {
            held.push(text.clone());
        }
        text
    }

    /// Whether `text` is a sentence the closed list rendered ([`PiSaid::render`]).
    pub fn was_rendered(text: &str) -> bool {
        RENDERED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .any(|held| held == text)
    }

    /// What a failed read of Pi says: a refusal of the kit's own is its own sentence; anything
    /// else (what a helper, the daemon or Pi said) is the sentence of a read that gave no list.
    pub fn of_read(failed: &crate::Error) -> String {
        match failed {
            crate::Error::Pi(said) => said.render(),
            _ => PiSaid::ReadFailed {
                pin: super::own_pi::pin().version.clone(),
            }
            .render(),
        }
    }
}

impl From<PiSaid> for crate::Error {
    fn from(said: PiSaid) -> Self {
        crate::Error::Pi(said)
    }
}
