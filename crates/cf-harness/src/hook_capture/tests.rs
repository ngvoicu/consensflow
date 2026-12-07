use std::fs;

use super::*;

#[test]
fn a_hook_writes_its_event_and_payload_as_a_line_and_says_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("events.jsonl");
    let said = event_hook(
        &mut br#"{"conversation_id":"c1"}"#.as_slice(),
        Some(&file),
        Some("SessionStart"),
    );
    assert_eq!(said, None);
    event_hook(&mut "not json".as_bytes(), Some(&file), Some("Stop"));
    let lines: Vec<Value> = fs::read_to_string(&file)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        lines[0],
        json!({"event": "SessionStart", "payload": {"conversation_id": "c1"}})
    );
    assert_eq!(lines[1], json!({"event": "Stop", "payload": "not json"}));
}

#[test]
fn a_hook_with_no_file_or_no_event_writes_nothing() {
    assert_eq!(event_hook(&mut "{}".as_bytes(), None, Some("Stop")), None);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("events.jsonl");
    assert_eq!(event_hook(&mut "{}".as_bytes(), Some(&file), None), None);
    assert!(!file.exists());
}

// ---- T-2585 part 1, moved by T-2606: agy's lost working folder made again by the hook ----

use std::path::PathBuf;

const LAUNCH: &str = "0f1e2d3c-4b5a-4968-8776-655443322110";
const OTHER_LAUNCH: &str = "11111111-2222-4333-8444-555555555555";
const THIS_LAUNCH: &str = "22222222-3333-4444-8555-666666666666";

/// A home with ConsensFlow's agy launches' folder, and the events file of this launch in it.
struct Launches {
    root: tempfile::TempDir,
}

impl Launches {
    fn new() -> Self {
        let launches = Self {
            root: tempfile::tempdir().unwrap(),
        };
        fs::create_dir_all(launches.folder().join(THIS_LAUNCH)).unwrap();
        launches
    }

    fn folder(&self) -> PathBuf {
        self.root.path().join("integrations").join("agy")
    }

    fn events(&self) -> PathBuf {
        self.folder().join(THIS_LAUNCH).join("events.jsonl")
    }
}

/// The hook called for `event` with a payload whose working folder is `cwd`.
fn hooked(events: &Path, event: &str, cwd: &Path) {
    let payload = json!({"conversationId": "c-1", "cwd": cwd.to_str().unwrap(),
        "initialNumSteps": 186});
    event_hook(
        &mut payload.to_string().as_bytes(),
        Some(events),
        Some(event),
    );
}

/// Every path under `root`, as a sorted list.
fn tree(root: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(path.clone());
            }
            all.push(path);
        }
    }
    all.sort();
    all
}

/// A resumed conversation works for life in the role folder of the launch that made it, gone
/// with that launch's window: the first event of the resumed window (the first message's
/// `PreInvocation`, which agy waits for before it calls the model) makes it again, empty and
/// owner-only, before its line is written. By either spelling of the home (`/var` and
/// `/private/var` on the Mac), and whatever event carries the folder.
#[test]
fn an_event_whose_working_folder_is_a_lost_role_folder_makes_it_again_before_its_line() {
    for (event, real) in [("PreInvocation", false), ("SessionStart", true)] {
        let launches = Launches::new();
        let base = if real {
            fs::canonicalize(launches.folder()).unwrap()
        } else {
            launches.folder()
        };
        let role = base.join(LAUNCH).join("role");
        hooked(&launches.events(), event, &role);
        let made = launches.folder().join(LAUNCH).join("role");
        assert!(made.is_dir(), "{event}: the working folder is there again");
        assert_eq!(fs::read_dir(&made).unwrap().count(), 0, "and empty");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for folder in [&made, &made.parent().unwrap().to_path_buf()] {
                let mode = fs::metadata(folder).unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o700, "{} is owner-only", folder.display());
            }
        }
        let line: Value =
            serde_json::from_str(fs::read_to_string(launches.events()).unwrap().trim()).unwrap();
        assert_eq!(line["event"], event, "and the line is written");
    }
}

/// No path but a launch's role folder under the agy launches' folder that holds the events
/// file is ever made: not a folder inside it, beside it, another way up, another harness's, nor
/// one under a folder that is not `integrations/agy`.
#[test]
fn no_other_path_is_ever_made() {
    let launches = Launches::new();
    let root = launches.root.path().to_path_buf();
    let folder = launches.folder();
    let cwds = [
        folder.join(LAUNCH).join("role").join("deeper"),
        folder.join(LAUNCH).join("other"),
        folder.join(LAUNCH),
        folder.join("not-a-launch-id").join("role"),
        folder.join(LAUNCH.to_uppercase()).join("role"),
        folder
            .join(LAUNCH)
            .join("..")
            .join(OTHER_LAUNCH)
            .join("role"),
        folder.join("..").join("agy").join(LAUNCH).join("role"),
        root.join("integrations")
            .join("claude")
            .join(LAUNCH)
            .join("role"),
        root.join("agy").join(LAUNCH).join("role"),
        root.join("elsewhere")
            .join("integrations")
            .join("agy")
            .join(LAUNCH)
            .join("role"),
        PathBuf::from("integrations/agy").join(LAUNCH).join("role"),
        PathBuf::from(format!("{}/{LAUNCH}/role/", folder.display())).join(".."),
    ];
    for cwd in cwds {
        let before = tree(&root);
        hooked(&launches.events(), "PreInvocation", &cwd);
        let made: Vec<PathBuf> = tree(&root)
            .into_iter()
            .filter(|path| !before.contains(path) && *path != launches.events())
            .collect();
        assert!(made.is_empty(), "{} made {made:?}", cwd.display());
    }
    // An events file outside a folder named `integrations/agy` mends nothing.
    let stray = root.join("other").join("launches");
    fs::create_dir_all(stray.join(THIS_LAUNCH)).unwrap();
    let before = tree(&root);
    hooked(
        &stray.join(THIS_LAUNCH).join("events.jsonl"),
        "PreInvocation",
        &stray.join(LAUNCH).join("role"),
    );
    let made: Vec<PathBuf> = tree(&root)
        .into_iter()
        .filter(|path| !before.contains(path) && !path.ends_with("events.jsonl"))
        .collect();
    assert!(made.is_empty(), "made {made:?}");
}

/// A launch's folder that is a link to elsewhere is not walked through: nothing is made there.
#[cfg(unix)]
#[test]
fn a_launch_folder_that_is_a_link_is_not_walked_through() {
    let launches = Launches::new();
    let elsewhere = launches.root.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, launches.folder().join(LAUNCH)).unwrap();
    hooked(
        &launches.events(),
        "PreInvocation",
        &launches.folder().join(LAUNCH).join("role"),
    );
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

/// A hook that runs late, after its window closed and its launch's folder went, makes nothing
/// again: not its own launch's working folder, nor the events file there. A launch forgotten
/// stays forgotten (T-2617).
#[test]
fn a_late_hook_of_a_forgotten_launch_makes_nothing_again() {
    let launches = Launches::new();
    fs::remove_dir(launches.folder().join(THIS_LAUNCH)).unwrap();
    let before = tree(launches.root.path());
    let own = launches.folder().join(THIS_LAUNCH).join("role");
    hooked(&launches.events(), "Stop", &own);
    let lost = launches.folder().join(LAUNCH).join("role");
    hooked(&launches.events(), "Stop", &lost);
    assert_eq!(tree(launches.root.path()), before, "nothing is made");
}

/// A launch folder that is a link, or an events file that is one, is written through by no
/// hook, and no folder is mended for it (T-2628, 9).
#[cfg(unix)]
#[test]
fn a_hook_writes_and_mends_through_no_link() {
    let launches = Launches::new();
    let elsewhere = launches.root.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::remove_dir(launches.folder().join(THIS_LAUNCH)).unwrap();
    std::os::unix::fs::symlink(&elsewhere, launches.folder().join(THIS_LAUNCH)).unwrap();
    let lost = launches.folder().join(LAUNCH).join("role");
    hooked(&launches.events(), "Stop", &lost);
    assert_eq!(
        fs::read_dir(&elsewhere).unwrap().count(),
        0,
        "nothing written there"
    );
    assert!(!lost.exists(), "nothing mended");

    let launches = Launches::new();
    let outside = launches.root.path().join("outside.txt");
    fs::write(&outside, "untouched").unwrap();
    std::os::unix::fs::symlink(&outside, launches.events()).unwrap();
    hooked(&launches.events(), "Stop", &lost);
    assert_eq!(fs::read_to_string(&outside).unwrap(), "untouched");
}

/// The hook mends an earlier launch's working folder only, never its own launch's: a close
/// between its look and the folder's making would make the closing launch again (T-2628, 9).
#[test]
fn a_hook_never_mends_its_own_launchs_folder() {
    let launches = Launches::new();
    let own = launches.folder().join(THIS_LAUNCH).join("role");
    hooked(&launches.events(), "PreInvocation", &own);
    assert!(!own.exists());
}
