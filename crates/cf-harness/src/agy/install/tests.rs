use std::fs;

use cf_base::env::Env;

use super::*;

const LAUNCH: &str = "11111111-1111-4111-8111-111111111111";

fn env_in(home: &Path) -> Env {
    Env::from_vars([("HOME", home.to_string_lossy().into_owned())])
}

#[test]
fn a_launch_writes_its_role_and_hooks_in_consensflows_own_folder_and_nowhere_else() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let env = env_in(home.path());
    let launch = LaunchId::new(LAUNCH).unwrap();
    let installed = write(
        &env,
        &launch,
        "chief",
        "You are the chief.",
        "/work/proj",
        "/app/cf",
        None,
    )
    .unwrap();
    let rule = fs::read_to_string(&installed.rule).unwrap();
    assert!(rule.starts_with("---\ntrigger: always_on\n"), "{rule}");
    assert!(rule.contains("You are the chief."));
    let hooks: Value = serde_json::from_slice(
        &fs::read(Path::new(&installed.add_dir).join(".agents/hooks.json")).unwrap(),
    )
    .unwrap();
    let quote = if env.on_windows() { '"' } else { '\'' };
    for event in EVENTS {
        let command = hooks[GROUP][event][0]["command"].as_str().unwrap();
        assert!(
            command.starts_with(&format!("{quote}/app/cf{quote} hook capture ")),
            "{command}"
        );
        assert!(
            command.ends_with(&format!("{quote}{event}{quote}")),
            "{command}"
        );
    }
    assert!(installed
        .add_dir
        .starts_with(&*home.path().to_string_lossy().into_owned()));
    assert!(installed
        .add_dir
        .replace('\\', "/")
        .contains("integrations/agy/"));
    // Neither the project nor agy's own folder is touched.
    assert_eq!(fs::read_dir(project.path()).unwrap().count(), 0);
    assert!(!home.path().join(".gemini").exists());
}

#[test]
fn a_role_with_no_text_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let launch = LaunchId::new(LAUNCH).unwrap();
    let refused = write(
        &env_in(home.path()),
        &launch,
        "worker",
        "",
        "/work/proj",
        "/app/cf",
        None,
    )
    .unwrap_err();
    assert!(refused.contains("needs its role text"), "{refused}");
}

/// On Windows agy runs a hook through `cmd /s /c "<line>"` (T-2524, read from agy 1.5.21's
/// binary), which does not read a single quote as one: every word is double-quoted. A path with
/// spaces, `&` or `^` is given as it is, which native `cmd` keeps inside double quotes; a word with
/// `%` or `"`, which it does not, is refused rather than written.
#[test]
fn on_windows_a_hook_is_double_quoted_for_cmd_a_path_with_spaces_and_and_or_caret_is_kept_and_percent_is_refused(
) {
    for cf in [
        r"C:\Program Files\ConsensFlow\cf.exe",
        r"C:\R&D ^x\Con sens\cf.exe",
    ] {
        let hooks = hooks_json(cf, r"C:\Users\a&b ^c\events.jsonl", true).unwrap();
        for event in EVENTS {
            assert_eq!(
                hooks[GROUP][event][0]["command"],
                format!(r#""{cf}" hook capture "C:\Users\a&b ^c\events.jsonl" "{event}""#)
            );
        }
    }
    for bad in ["100%", "a\"b", "%PATH%"] {
        let refused = hooks_json(r"C:\cf.exe", bad, true).unwrap_err();
        assert!(refused.contains("cmd.exe"), "{refused}");
    }
    // The others keep the shell's single quotes.
    let posix = hooks_json("/app/cf", "/e/events.jsonl", false).unwrap();
    assert_eq!(
        posix[GROUP]["Stop"][0]["command"],
        "'/app/cf' hook capture '/e/events.jsonl' 'Stop'"
    );
}

/// Native `cmd`, as agy 1.5.21 starts it (`cmd /s /c "<line>"`), gives a program every word of a
/// hook as it was written, a path with spaces, `&` and `^` among them (T-2524).
#[cfg(windows)]
#[test]
#[allow(clippy::disallowed_methods)] // The test's own `cmd`, which it waits for.
fn native_cmd_gives_a_program_each_word_of_the_hook_as_written() {
    use std::os::windows::process::CommandExt as _;
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path().join("R&D ^x y");
    fs::create_dir_all(&dir).unwrap();
    let out = dir.join("said.txt");
    let program = dir.join("cf.cmd");
    fs::write(
        &program,
        "@echo off\r\n>\"%~dp0said.txt\" echo %1;%2;%3;%4\r\n",
    )
    .unwrap();
    let events = dir.join("ev&ents ^.jsonl");
    let line = cf_hook_cmd(
        &program.to_string_lossy(),
        "capture",
        &[&events.to_string_lossy(), "Stop"],
    )
    .unwrap();
    let ran = std::process::Command::new("cmd")
        .args(["/s", "/c"])
        .raw_arg(format!("\"{line}\""))
        .status()
        .unwrap();
    assert!(ran.success());
    let said = fs::read_to_string(out).unwrap();
    assert_eq!(
        said.trim(),
        format!("hook;capture;\"{}\";\"Stop\"", events.display())
    );
}

/// The rule names the window's working folder before the role's text, and says to run commands
/// there: agy starts them in the first of its saved folders, which is ConsensFlow's (T-2585).
#[test]
fn the_rule_names_the_folder_the_window_works_in_before_the_role() {
    let home = tempfile::tempdir().unwrap();
    let launch = LaunchId::new(LAUNCH).unwrap();
    let copy = "/work/copies/T-12";
    let installed = write(
        &env_in(home.path()),
        &launch,
        "worker",
        "You are a worker.",
        copy,
        "/app/cf",
        None,
    )
    .unwrap();
    let rule = fs::read_to_string(&installed.rule).unwrap();
    let said = format!(
        "You work in `{copy}`: run every command there (`cd` into it first, or give whole paths), because agy may start a command in another folder."
    );
    let at = rule.find(&said).unwrap_or_else(|| panic!("{rule}"));
    assert!(at < rule.find("You are a worker.").unwrap(), "{rule}");
}

/// T-2606: a resumed launch writes where it began as the first line of its events file, before
/// agy can send any event: its conversation, and one more than the largest step its transcript
/// held. A fresh launch writes none.
#[test]
fn a_resumed_launch_writes_where_it_began_before_any_event() {
    let home = tempfile::tempdir().unwrap();
    let env = env_in(home.path());
    let launch = LaunchId::new(LAUNCH).unwrap();
    let resumed = Resumed {
        conversation: "c-1",
        steps: 186,
    };
    let installed = write(
        &env,
        &launch,
        "worker",
        "You are a worker.",
        "/work/proj",
        "/app/cf",
        Some(&resumed),
    )
    .unwrap();
    let text = fs::read_to_string(&installed.events).unwrap();
    let first: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    let at = first["resumed"]["at"]
        .as_u64()
        .expect("when the mark was written");
    assert!(at > 0);
    assert_eq!(
        first,
        json!({"event": "Resumed", "resumed": {"conversation": "c-1", "steps": 186, "at": at}})
    );
    assert_eq!(text.lines().count(), 1, "{text}");
    let _ = resumed_line;
    assert!(first.get("payload").is_none(), "no payload: no hook's word");
    let fresh = LaunchId::new("22222222-2222-4222-8222-222222222222").unwrap();
    let installed = write(
        &env,
        &fresh,
        "worker",
        "You are a worker.",
        "/work/proj",
        "/app/cf",
        None,
    )
    .unwrap();
    assert!(!installed.events.exists(), "a fresh launch writes no mark");
}

/// T-2637: a new mark of a conversation is written after the latest one on disk, though the
/// clock went back or both came in one millisecond: of two marks at one step the newer launch is
/// told apart.
#[test]
fn a_mark_is_written_after_the_latest_mark_of_its_conversation() {
    assert_eq!(mark_at(500, None), 500);
    assert_eq!(mark_at(500, Some(400)), 500);
    assert_eq!(mark_at(500, Some(500)), 501, "one millisecond");
    assert_eq!(mark_at(500, Some(900)), 901, "the clock went back");
    assert_eq!(mark_at(500, Some(u64::MAX)), u64::MAX);

    let home = tempfile::tempdir().unwrap();
    let env = env_in(home.path());
    let later = u64::try_from(cf_base::time::Clock::now_ms(
        &mut cf_base::time::SystemClock,
    ))
    .unwrap()
        + 3_600_000;
    let resumed = Resumed {
        conversation: "c-1",
        steps: 4,
    };
    let earlier = write(
        &env,
        &LaunchId::new("22222222-2222-4222-8222-222222222222").unwrap(),
        "worker",
        "You are a worker.",
        "/work/proj",
        "/app/cf",
        None,
    )
    .unwrap();
    fs::write(
        &earlier.events,
        format!("{}\n", resumed_line(&resumed, later)),
    )
    .unwrap();
    let installed = write(
        &env,
        &LaunchId::new(LAUNCH).unwrap(),
        "worker",
        "You are a worker.",
        "/work/proj",
        "/app/cf",
        Some(&resumed),
    )
    .unwrap();
    let text = fs::read_to_string(&installed.events).unwrap();
    let first: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(first["resumed"]["at"], later + 1);
}
