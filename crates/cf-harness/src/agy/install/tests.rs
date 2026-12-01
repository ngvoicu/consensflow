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
    let installed = write(&env, &launch, "chief", "You are the chief.", "/app/cf").unwrap();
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
    let refused = write(&env_in(home.path()), &launch, "worker", "", "/app/cf").unwrap_err();
    assert!(refused.contains("needs its role text"), "{refused}");
}

/// On Windows agy runs a hook through `cmd.exe /d /s /c` (T-2523, read from agy 1.5.21's binary),
/// which does not read a single quote as one: every word is double-quoted, and a word cmd.exe
/// would read as its own is refused rather than written.
#[test]
fn on_windows_a_hook_is_double_quoted_for_cmd_exe_and_a_word_it_would_read_as_its_own_is_refused() {
    let hooks = hooks_json(
        r"C:\Program Files\ConsensFlow\cf.exe",
        r"C:\Users\x\events.jsonl",
        true,
    )
    .unwrap();
    for event in EVENTS {
        assert_eq!(
            hooks[GROUP][event][0]["command"],
            format!(
                r#""C:\Program Files\ConsensFlow\cf.exe" hook capture "C:\Users\x\events.jsonl" "{event}""#
            )
        );
    }
    for bad in ["100%", "a&b", "a\"b", "a^b"] {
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
