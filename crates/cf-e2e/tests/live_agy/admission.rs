//! The kit's look at agy's login, on a kept home a person made (a folder the kit did not make),
//! with the rig's stand-in agy as the program (T-2524, 1). On Windows agy finds its home by
//! `USERPROFILE`, which the process builder fills from scratch for a folder it did not make
//! unless the kit names it: a signed-in kept home read as unsigned.

use std::path::{Path, PathBuf};

use cf_e2e::live::agy_home;
use cf_e2e::Result;

/// The stand-in for agy, built for these tests.
const FAKE_AGY: &str = env!("CARGO_BIN_EXE_fake-agy");

/// A copy of the stand-in agy in a folder of the kit's own, which asks for a login as agy does.
fn asking_for_login() -> Result<(cf_e2e::door::Made, PathBuf)> {
    let (folder, started) = agy_home::own_copy(Path::new(FAKE_AGY))?;
    let mut marker = folder.path().join(agy_home::PROGRAM).into_os_string();
    marker.push(".needs-login");
    cf_e2e::door::write(PathBuf::from(marker), "")?;
    Ok((folder, started))
}

/// What the person's own sign-in leaves, made as a foreign party makes it (the kit writes none).
fn sign_in_file(kept: &Path) {
    let gemini = kept.join(".gemini");
    cf_e2e::standin_process::foreign_dir(&gemini);
    let app = gemini.join("antigravity-cli");
    cf_e2e::standin_process::foreign_dir(&app);
    cf_e2e::standin_process::foreign_write(app.join("antigravity-oauth-token"), "a login");
}

/// A signed-in kept home that no door made is seen as signed in, an unsigned one as unsigned, and
/// a program that cannot be started is an error and no "not signed in".
#[test]
fn a_signed_in_kept_home_of_the_persons_own_is_seen_as_signed_in() -> Result {
    let (_folder, program) = asking_for_login()?;
    let kept = cf_e2e::standin_process::unowned_tempdir();
    assert!(
        !agy_home::signed_in(&program, kept.path())?,
        "an empty kept home read as signed in"
    );
    sign_in_file(kept.path());
    assert!(
        agy_home::signed_in(&program, kept.path())?,
        "a signed-in kept home read as unsigned"
    );
    let gone = kept.path().join("no-such-program");
    assert!(agy_home::signed_in(&gone, kept.path()).is_err());
    Ok(())
}

/// Every home variable the kit names for a kept home agrees on it: on Windows the profile agy
/// reads, with its two halves; asked of either system on any machine.
#[test]
fn the_kept_home_is_named_by_the_profile_agy_reads_on_windows() {
    let kept = Path::new(r"C:\kept\agy-win");
    let vars = agy_home::home_vars_on(kept, true);
    let get = |name: &str| {
        vars.iter()
            .find(|(held, _)| *held == name)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(get("HOME"), kept.to_str());
    assert_eq!(get("USERPROFILE"), kept.to_str());
    assert_eq!(get("HOMEDRIVE"), Some("C:"));
    assert_eq!(get("HOMEPATH"), Some(r"\kept\agy-win"));
    // Elsewhere agy reads `HOME` alone.
    let elsewhere = agy_home::home_vars_on(Path::new("/kept/agy-mac"), false);
    assert_eq!(elsewhere, vec![("HOME", "/kept/agy-mac".to_owned())]);
}
