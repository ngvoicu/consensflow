//! How a harness got onto this machine, read from where its executable really
//! lives: the release feed to compare against, the words for the page, and the
//! command that brings it to the latest release the same way. None when the
//! method is not recognized, so the human updates it as they installed it.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use cf_base::env::Env;
use cf_base::json::from_slice_lossy;
use cf_base::path;
use cf_proto::agents::Harness;
use regex::Regex;
use serde_json::Value;

use crate::shared::paths::{home, set};
use crate::shared::pattern::compile;

/// What a release feed's answer is read as, by its name in Node's admin
/// (`source.format`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// JSON with the release in `version` (npm's registry, Devin's manifest).
    Npm,
    /// Homebrew's JSON for a cask, the release in `version`.
    Cask,
    /// Homebrew's JSON for a formula, the release in `versions.stable`.
    Formula,
    /// The release as plain text, white space around it taken off.
    Text,
}

impl Format {
    /// Its name, as Node's admin wrote it.
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Npm => "npm",
            Format::Cask => "cask",
            Format::Formula => "formula",
            Format::Text => "text",
        }
    }
}

/// Where the latest release of a harness is asked, how a CLI that got onto
/// this machine the way it did is updated, and how that is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The feed to ask: a GET of this address, with [`crate::admin::feed`]'s
    /// limits.
    pub url: String,
    /// How the feed's answer is read.
    pub format: Format,
    /// How the CLI was installed, for the page; none when not recognized.
    pub distribution: Option<String>,
    /// The command that updates it as it was installed: the program, then its
    /// arguments; none when the install method is not recognized.
    pub update: Option<Vec<String>>,
}

/// The command as a person pastes it into a terminal: the words that the shell would split or
/// read are quoted (single quotes; on Windows double quotes, run with `&` as PowerShell has it).
pub(super) fn command_line(argv: &[String]) -> String {
    let quoted = |word: &String| -> String {
        let plain = !word.is_empty()
            && word.chars().all(|c| {
                c.is_alphanumeric() || "-_./:@=+,%".contains(c) || (cfg!(windows) && c == '\\')
            });
        if plain {
            word.clone()
        } else if cfg!(windows) {
            format!("\"{}\"", word.replace('"', "\\\""))
        } else {
            format!("'{}'", word.replace('\'', "'\\''"))
        }
    };
    let words: Vec<String> = argv.iter().map(quoted).collect();
    let first_quoted = argv.first().is_some_and(|word| quoted(word) != *word);
    let line = words.join(" ");
    if cfg!(windows) && first_quoted {
        format!("& {line}")
    } else {
        line
    }
}

/// The name a harness goes by on the page.
pub(super) fn name(harness: Harness) -> &'static str {
    match harness {
        Harness::Claude => "Claude",
        Harness::Codex => "Codex",
        Harness::Pi => "Pi",
        Harness::Devin => "Devin",
        Harness::Muse => "Muse Code",
        Harness::Agy => "agy",
    }
}

/// Where a harness's own feed of releases is (`SOURCES`).
fn feed(harness: Harness) -> &'static str {
    match harness {
        Harness::Claude => "https://registry.npmjs.org/@anthropic-ai/claude-code/latest",
        Harness::Codex => "https://registry.npmjs.org/@openai/codex/latest",
        Harness::Pi => "https://registry.npmjs.org/@earendil-works/pi-coding-agent/latest",
        Harness::Devin => "https://static.devin.ai/cli/current/manifest.json",
        // The manifest of the channel its launcher follows; read by [`muse_source`].
        Harness::Muse => MUSE_CHANNELS,
        // agy updates itself (`agy update`) from a feed ConsensFlow does not read.
        Harness::Agy => "",
    }
}

/// The npm package a harness is installed as (`NPM_PACKAGES`); Devin and Muse have none.
fn npm_package(harness: Harness) -> Option<&'static str> {
    match harness {
        Harness::Claude => Some("@anthropic-ai/claude-code"),
        Harness::Codex => Some("@openai/codex"),
        Harness::Pi => Some("@earendil-works/pi-coding-agent"),
        Harness::Devin | Harness::Muse | Harness::Agy => None,
    }
}

/// Where a harness's own installer puts its CLI.
enum Place {
    /// In a folder: a part of a path written with `/`.
    Folder(&'static str),
    /// In Codex's standalone install, told as Codex tells it ([`is_codex_standalone`]).
    CodexStandalone,
}

impl Place {
    /// Whether the CLI at `real` (written with `/`, read where its links lead) is in this place,
    /// as the environment `env` it is run with says.
    fn holds(&self, real: &str, env: &Env) -> bool {
        match self {
            Place::Folder(part) => real.contains(part),
            Place::CodexStandalone => is_codex_standalone(real, env),
        }
    }
}

/// A harness's own installer (`OWN_INSTALLER`): the places it puts the CLI
/// in, each with the arguments of the command that updates what is in it.
/// Claude's is told apart another way. Pi has two: its earlier installer's
/// folder, which updates itself with `--self`, and the managed install its
/// installer writes today (`bin` of the agent folder), which says it is
/// updated with `pi update`. Codex's standalone installer is told as Codex
/// tells it, not by a folder name.
fn own_installer(harness: Harness) -> &'static [(Place, &'static [&'static str])] {
    match harness {
        // The first is a folder no Codex installer in `scripts/install` has ever made (its
        // history, March to November 2026), and where Codex answers `codex update` with "Could
        // not detect the Codex installation method"; kept, as Node's admin had it.
        Harness::Codex => &[
            (Place::Folder("/.codex/bin/"), &["update"]),
            (Place::CodexStandalone, &["update"]),
        ],
        Harness::Pi => &[
            (Place::Folder("/.pi/bin/"), &["update", "--self"]),
            (Place::Folder("/.pi/agent/bin/"), &["update"]),
        ],
        Harness::Devin => &[(Place::Folder("/devin/cli/"), &["update"])],
        // Muse's launcher updates itself ([`muse_source`]).
        Harness::Claude | Harness::Muse | Harness::Agy => &[],
    }
}

/// Any character `.` takes in a JavaScript pattern: not a line terminator.
const ANY: &str = r"[^\n\r\x{2028}\x{2029}]";

/// A Homebrew cask or formula: `/(.*)\/(Caskroom|Cellar)\/([^/]+)\//`.
static BREW: LazyLock<Regex> =
    LazyLock::new(|| compile(&format!(r"^({ANY}*)/(Caskroom|Cellar)/([^/]+)/")));

/// Claude's copy on Windows, in the home it was installed for:
/// `/^(.*)\/\.local\/bin\/claude\.exe$/i`, where `i` folds ASCII alone.
static COPIED: LazyLock<Regex> =
    LazyLock::new(|| compile(&format!(r"^({ANY}*)/(?i-u:\.local/bin/claude\.exe)$")));

/// A global npm install: `/^(.*)\/lib\/node_modules\//`.
static NPM: LazyLock<Regex> = LazyLock::new(|| compile(&format!(r"^({ANY}*)/lib/node_modules/")));

/// How `harness`'s CLI at `executable` was installed, and so where its
/// latest release is asked and what updates it (`releaseSource`).
pub fn release_source(harness: Harness, executable: &str, env: &Env) -> Source {
    // The layouts are spelled with `/`; Windows answers with `\`.
    let real = real_path(executable).replace('\\', "/");
    if let Some(brewed) = BREW.captures(&real) {
        let (prefix, kind, package) = (&brewed[1], &brewed[2], &brewed[3]);
        let expected: &[&str] = if harness == Harness::Claude {
            &["claude-code", "claude-code@latest"]
        } else {
            &[harness.as_str()]
        };
        if expected.contains(&package) {
            let cask = kind == "Caskroom";
            let mut update = vec![path::join(&[prefix, "bin", "brew"]), "upgrade".to_owned()];
            if cask {
                update.push("--cask".to_owned());
            }
            update.push(package.to_owned());
            return Source {
                url: format!(
                    "https://formulae.brew.sh/api/{}/{package}.json",
                    if cask { "cask" } else { "formula" }
                ),
                format: if cask { Format::Cask } else { Format::Formula },
                distribution: Some("Homebrew".to_owned()),
                update: Some(update),
            };
        }
    }
    // Claude's installer links ~/.local/bin/claude into ~/.local/share/claude/versions;
    // on Windows it copies the current version there as claude.exe instead.
    if harness == Harness::Claude && is_claude_installer(&real) {
        let channel = channel(env);
        return Source {
            url: format!("https://downloads.claude.ai/claude-code-releases/{channel}"),
            format: Format::Text,
            distribution: Some(format!("Claude's installer, {channel} channel")),
            update: Some(vec![executable.to_owned(), "update".to_owned()]),
        };
    }
    if harness == Harness::Muse {
        return muse_source(&real, env);
    }
    let npm = |distribution: Option<String>, update: Option<Vec<String>>| Source {
        url: feed(harness).to_owned(),
        format: Format::Npm,
        distribution,
        update,
    };
    if let (Some(installed), Some(package)) = (NPM.captures(&real), npm_package(harness)) {
        return npm(
            Some("npm".to_owned()),
            Some(vec![
                path::join(&[&installed[1], "bin", "npm"]),
                "install".to_owned(),
                "-g".to_owned(),
                format!("{package}@latest"),
            ]),
        );
    }
    if let (Some(package), true) = (npm_package(harness), env.on_windows()) {
        if let Some(prefix) = windows_npm_prefix(&real, harness.as_str(), package) {
            return npm(
                Some("npm".to_owned()),
                windows_npm_update(&prefix, package, env),
            );
        }
    }
    if let Some((_, arguments)) = own_installer(harness)
        .iter()
        .find(|(place, _)| place.holds(&real, env))
    {
        let mut update = vec![executable.to_owned()];
        update.extend(arguments.iter().map(|argument| (*argument).to_owned()));
        return npm(Some(format!("{}'s installer", name(harness))), Some(update));
    }
    if harness == Harness::Pi && is_pi_managed_install(&real) {
        return npm(
            Some("Pi's installer".to_owned()),
            Some(vec![executable.to_owned(), "update".to_owned()]),
        );
    }
    npm(None, None)
}

/// The prefix of the global npm install on Windows that the CLI at `real` (written with `/`) is
/// of, `name` its command and `package` its npm package, none where it is no such install.
///
/// npm's own layout there (`npm prefix -g`; the default is `%APPDATA%\npm`): the prefix holds the
/// shims of the global CLIs (`name.cmd`, `name.ps1` and `name`) and `node_modules` beside them,
/// the package in it, with no `lib` and no `bin`. So a shim of the CLI's name in a folder that
/// has `node_modules\<package>` beside it is the install, and so is a file of that package when
/// its shim is in the folder `node_modules` is in. A project's own install has its shims in
/// `node_modules\.bin`, which is neither.
fn windows_npm_prefix(real: &str, name: &str, package: &str) -> Option<String> {
    let file = Path::new(real);
    let shim_of = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| stem.eq_ignore_ascii_case(name));
    if let (true, Some(folder)) = (shim_of, file.parent()) {
        if folder
            .join("node_modules")
            .join(package)
            .join("package.json")
            .is_file()
        {
            return Some(folder.to_string_lossy().into_owned());
        }
    }
    let inside = format!("/node_modules/{package}/");
    let prefix = &real[..real.find(&inside)?];
    Path::new(prefix)
        .join(format!("{name}.cmd"))
        .is_file()
        .then(|| prefix.to_owned())
}

/// The command that updates the npm global install in `prefix` on Windows: the `npm.cmd` in the
/// prefix where there is one (a portable Node folder, nvm-windows's), else the first on the PATH
/// (the Node installer's is in `C:\Program Files\nodejs`, not in the prefix), told the prefix, so that
/// the install is updated where it is whatever prefix that npm has by its own settings (a PATH
/// can have another Node's npm first). None where no npm is found.
fn windows_npm_update(prefix: &str, package: &str, env: &Env) -> Option<Vec<String>> {
    let own = Path::new(prefix).join("npm.cmd");
    let npm = if own.is_file() {
        own
    } else {
        cf_process::on_path("npm", env)?
    };
    Some(vec![
        path::join(&[&npm.to_string_lossy()]),
        "install".to_owned(),
        "-g".to_owned(),
        "--prefix".to_owned(),
        path::join(&[prefix]),
        format!("{package}@latest"),
    ])
}

/// The user's home as Codex reads it (`dirs::home_dir()`, 0.167.0): on Windows the user's profile
/// folder, which the environment gives as `USERPROFILE`, and never `HOME`, which a shell (Git Bash:
/// `/c/Users/me`, or any folder it was told) sets for itself; elsewhere `HOME` where that is not
/// empty. Codex falls back to the account database where `HOME` is empty and the admin cannot,
/// so it has none then.
fn codex_user_home(env: &Env) -> Option<String> {
    let name = if env.on_windows() {
        "USERPROFILE"
    } else {
        "HOME"
    };
    set(env, name)
}

/// Whether the Codex at `real` (written with `/`, read where its links lead) is one of Codex's
/// standalone install, which `codex update` updates: its installer (`install.ps1`, `install.sh`,
/// Codex 0.167.0) puts a release in `packages/standalone/releases/<version>-<target>` of Codex's
/// home, a `current` link (a junction on Windows) to the one in use, and a folder on the PATH that
/// leads to `current`.
///
/// Codex tells it by that and nothing else (`codex-install-context`): its home is `CODEX_HOME`
/// where that is set (an absolute one, which must be a folder that is there), else `.codex` in the
/// user's home ([`codex_user_home`]), and both are read where they lead; the program is standalone when it is under `releases` of
/// `packages/standalone` there. The admin asks the same, with the environment Codex will be run
/// with, so that what it offers an Update of is what `codex update` will update, and not a Codex
/// that merely has such folders in its path (a project's, or a daemon's package inside one), or one
/// whose home the environment names otherwise, which would be answered "Could not detect the
/// Codex installation method".
fn is_codex_standalone(real: &str, env: &Env) -> bool {
    let chosen = match set(env, "CODEX_HOME") {
        Some(chosen) => {
            // A relative one is read against the folder Codex is started in, and `codex update`
            // runs its installer script in another (a temporary one), which reads the variable
            // there: two homes for one install, so none is offered an Update.
            let chosen = PathBuf::from(chosen);
            if !chosen.is_absolute() || !chosen.is_dir() {
                return false;
            }
            chosen
        }
        None => match codex_user_home(env) {
            Some(home) => PathBuf::from(path::join(&[&home, ".codex"])),
            None => return false,
        },
    };
    let Ok(codex_home) = fs::canonicalize(chosen) else {
        return false;
    };
    let releases = format!(
        "{}/packages/standalone/releases/",
        plain(&codex_home.to_string_lossy()).replace('\\', "/")
    );
    real.starts_with(&releases)
}

/// Where Muse's launcher asks for its releases: the manifest of a channel, the one
/// `MUSE_CHANNEL` names, else `muse-stable` (`install.sh`'s launcher, 1.4.13).
const MUSE_CHANNELS: &str = "https://api.meta.ai/muse-code/channels/muse-stable";

/// Muse Code's release feed and install: the manifest of the channel its launcher
/// follows (JSON, the release in `version`: `1.4.13-R6996.1`), and its own installer
/// where its launcher is where the installer puts it (`.local/bin/muse`, or
/// `Programs/muse` on Windows). No command updates it: the launcher updates itself
/// hourly, unless `MUSE_NO_AUTO_UPDATE` says not to.
fn muse_source(real: &str, env: &Env) -> Source {
    let url = match crate::shared::paths::set(env, "MUSE_CHANNEL") {
        Some(channel) => format!("https://api.meta.ai/muse-code/channels/{channel}"),
        None => MUSE_CHANNELS.to_owned(),
    };
    let installed =
        real.contains("/.local/bin/") || real.to_lowercase().contains("/programs/muse/");
    Source {
        url,
        format: Format::Npm,
        distribution: installed.then(|| format!("{}'s installer", name(Harness::Muse))),
        update: None,
    }
}

/// Whether the CLI at `real` (written with `/`) is the launcher of a Pi managed install in an
/// agent folder of any name: `bin/pi` beside `install/managed-install.json`, the file Pi's
/// installer writes there. It is the installer's own evidence, and holds where the app's
/// environment names no `PI_CODING_AGENT_DIR` (the shell that ran the installer had it) and
/// where a link in a folder of the PATH goes into the folder (`real` is where it goes). The
/// default folder is told by its name alone, above (T-141, P3-5).
fn is_pi_managed_install(real: &str) -> bool {
    let bin = Path::new(real).parent();
    let agent = bin
        .filter(|bin| bin.file_name().is_some_and(|name| name == "bin"))
        .and_then(Path::parent);
    agent.is_some_and(|agent| agent.join("install").join("managed-install.json").is_file())
}

/// Whether the CLI at `real` (written with `/`) was put where Claude's own
/// installer puts it: a link into its versions, or on Windows a copy of the
/// current version with the versions beside it.
fn is_claude_installer(real: &str) -> bool {
    real.contains("/claude/versions/")
        || COPIED.captures(real).is_some_and(|copied| {
            let versions = path::join(&[&copied[1], ".local", "share", "claude", "versions"]);
            Path::new(&versions).exists()
        })
}

/// The channel Claude's installer follows: `stable` when its settings say
/// so, else `latest`; also when they cannot be read.
///
/// Kept from Node on purpose: with neither `CLAUDE_CONFIG_DIR` nor a home in
/// the environment Node read the settings in `os.homedir()`, the process's
/// own; a Rust module may not read it, so the channel is `latest`.
fn channel(env: &Env) -> &'static str {
    let folder = match env.os("CLAUDE_CONFIG_DIR") {
        Some(folder) => folder.to_string_lossy().into_owned(),
        None => match home(env) {
            Ok(home) => path::join(&[&home, ".claude"]),
            Err(_) => return "latest",
        },
    };
    let stable = fs::read(path::join(&[&folder, "settings.json"]))
        .ok()
        .and_then(|bytes| from_slice_lossy(&bytes).ok())
        .is_some_and(|settings| {
            settings.get("autoUpdatesChannel").and_then(Value::as_str) == Some("stable")
        });
    if stable {
        "stable"
    } else {
        "latest"
    }
}

/// Where `executable` really is (`realpathSync`), or itself where there is
/// no such place.
///
/// Kept from Node on purpose: the system's own resolution, which names a
/// path on Windows as it is on disk, in the case and the long names it was
/// made with; Node's walk keeps a path as it was typed. The layouts read
/// folder names that either spelling has alike.
fn real_path(executable: &str) -> String {
    fs::canonicalize(executable).map_or_else(
        |_| executable.to_owned(),
        |real| plain(&real.to_string_lossy()),
    )
}

/// A path without the prefix Windows gives a resolved one, which Node never
/// writes: `\\?\C:\x` is `C:\x`, `\\?\UNC\server\share` is `\\server\share`.
fn plain(path: &str) -> String {
    if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{share}");
    }
    path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
}

#[cfg(test)]
mod tests;
