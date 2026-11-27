//! `cargo xtask live pi-pin <version|newest>`: the way to a newer Pi for the live kit (K4,
//! `live-kit-pi-of-its-own.md` section 1). It takes that version's three files from Pi's release
//! service (`https://pi.dev/api/installer/releases/<version>`, `…/package.json`,
//! `…/package-lock.json`), runs the offline proof on them (`cf_e2e::pi_proof`, with the kit's
//! current pin as the version before), and writes the pin and `proved` only when it passed: a bump
//! is that one commit. Asked for the pin's own version, it runs the proof on the pin as it is and
//! adds this platform to `proved`: how a platform is proved for a pin.
//!
//! The proof installs each version from the npm registry into a root of its own and runs it
//! offline; no live case runs, no login of the account's is read.

use std::ffi::OsString;
use std::fs;
use std::path::Path;

use crate::context::Context;
use crate::dispatch::{Console, Failure};
use crate::process;

/// The release service the three files come from.
const SERVICE: &str = "https://pi.dev/api/installer/releases";

/// Where the pin and the version before it are kept, from the checkout's root.
const PIN: &str = "crates/cf-e2e/pi/pin";
const BEFORE: &str = "crates/cf-e2e/pi/before";

/// The three files of a release, as the service gives them.
const FILES: [(&str, &str); 3] = [
    ("release.json", ""),
    ("package.json", "/package.json"),
    ("package-lock.json", "/package-lock.json"),
];

/// The platform this is, as `proved` names it.
const fn platform() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

/// Whether `word` is a version Pi publishes (`1.7.0`), digits and dots alone.
fn is_version(word: &str) -> bool {
    let parts: Vec<&str> = word.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// The version a release file says.
fn version_of(release: &str) -> Option<String> {
    let release: serde_json::Value = serde_json::from_str(release).ok()?;
    release["version"]
        .as_str()
        .map(str::to_owned)
        .filter(|v| is_version(v))
}

/// `url`, as `curl` fetches it.
fn fetched(context: &Context, url: &str) -> Result<String, Failure> {
    let got = process::capture(
        &process::Invocation::new("curl", &context.root).args(["-fsS", "--max-time", "30", url]),
        &context.env,
    )?;
    if got.code != 0 {
        return Err(Failure::Usage(format!(
            "pi-pin: Pi's release service did not give {url} (curl ended {})",
            got.code
        )));
    }
    Ok(got.stdout)
}

/// The words a run is given: one, `newest` or a version.
fn asked(args: &[OsString]) -> Result<String, Failure> {
    let words: Vec<String> = args
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    match words.as_slice() {
        [word] if word == "newest" || is_version(word) => Ok(word.clone()),
        _ => Err(Failure::Usage(
            "usage: cargo xtask live pi-pin <version|newest>".to_owned(),
        )),
    }
}

/// `cargo xtask live pi-pin <version|newest>`.
pub fn run(context: &Context, args: &[OsString], console: &mut Console) -> Result<i32, Failure> {
    let root = &context.root;
    let word = asked(args)?;
    let version = if word == "newest" {
        version_of(&fetched(context, &format!("{SERVICE}/latest"))?).ok_or_else(|| {
            Failure::Usage("pi-pin: Pi's release service named no version".to_owned())
        })?
    } else {
        word
    };
    let pinned = version_of(&fs::read_to_string(root.join(PIN).join("release.json"))?);
    let candidate = (pinned.as_deref() != Some(version.as_str()))
        .then(|| root.join("app/src-tauri/target/pi-pin").join(&version));
    if let Some(folder) = &candidate {
        if folder.exists() {
            fs::remove_dir_all(folder)?;
        }
        fs::create_dir_all(folder)?;
        for (name, path) in FILES {
            let text = fetched(context, &format!("{SERVICE}/{version}{path}"))?;
            fs::write(folder.join(name), text)?;
        }
        if version_of(&fs::read_to_string(folder.join("release.json"))?).as_deref()
            != Some(version.as_str())
        {
            return Err(Failure::Usage(format!(
                "pi-pin: the release file the service gave is not of {version}"
            )));
        }
    }
    writeln!(
        console.err,
        "pi-pin: the offline proof of Pi {version} on {}{}",
        platform(),
        if candidate.is_some() {
            ", with the kit's pin as the version before it"
        } else {
            ""
        }
    )?;
    let mut proof = process::cargo(root).args([
        "test",
        "-p",
        "cf-e2e",
        "--lib",
        "-j",
        "4",
        "--",
        "--ignored",
        "--test-threads",
        "1",
        "pi_proof",
    ]);
    if let Some(folder) = &candidate {
        proof = proof.var("CF_PI_PROOF_CANDIDATE", folder);
    }
    let code = process::run_cargo(&proof, &context.env)?;
    if code != 0 {
        writeln!(
            console.err,
            "pi-pin: the proof did not pass on Pi {version}: the pin and proved are as they were"
        )?;
        return Ok(code);
    }
    let pin = root.join(PIN);
    match &candidate {
        Some(folder) => {
            let before = root.join(BEFORE);
            for (name, _) in FILES {
                fs::copy(pin.join(name), before.join(name))?;
                fs::copy(folder.join(name), pin.join(name))?;
            }
            fs::copy(folder.join("catalog.json"), pin.join("catalog.json"))?;
            write_proved(&pin, &[platform()])?;
        }
        None => {
            let mut proved = proved_of(&pin)?;
            if !proved.iter().any(|named| named == platform()) {
                proved.push(platform().to_owned());
            }
            let named: Vec<&str> = proved.iter().map(String::as_str).collect();
            write_proved(&pin, &named)?;
        }
    }
    writeln!(
        console.out,
        "pi-pin: Pi {version} is the kit's pin, proved on {}; commit {PIN} and {BEFORE}",
        proved_of(&pin)?.join(", ")
    )?;
    Ok(0)
}

const PROVED_HEAD: &str = "# The platforms the offline proof (`cargo xtask live pi-pin`) passed on for this version, one a\n# line: macos, linux, windows. A live run starts this Pi only on a platform named here.\n";

fn proved_of(pin: &Path) -> Result<Vec<String>, Failure> {
    Ok(fs::read_to_string(pin.join("proved"))?
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_owned)
        .collect())
}

fn write_proved(pin: &Path, platforms: &[&str]) -> Result<(), Failure> {
    let mut text = PROVED_HEAD.to_owned();
    for platform in platforms {
        text.push_str(platform);
        text.push('\n');
    }
    fs::write(pin.join("proved"), text)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_is_asked_by_one_version_or_newest_and_nothing_else() {
        let words = |list: &[&str]| -> Vec<OsString> { list.iter().map(OsString::from).collect() };
        assert_eq!(asked(&words(&["1.7.0"])).unwrap(), "1.7.0");
        assert_eq!(asked(&words(&["newest"])).unwrap(), "newest");
        for wrong in [&["1.7"][..], &["v1.7.0"], &["1.7.0", "x"], &[], &["latest"]] {
            assert!(asked(&words(wrong)).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_release_file_says_its_version_only_where_it_is_one() {
        assert_eq!(
            version_of(r#"{"version":"1.7.0"}"#).as_deref(),
            Some("1.7.0")
        );
        assert_eq!(version_of(r#"{"version":"1.7.0; rm"}"#), None);
        assert_eq!(version_of("not json"), None);
    }
}
