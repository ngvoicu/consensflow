//! The folders of a copy that are a build's, freed when its task is cancelled (D1a decisions 43
//! and 44; leads step 24's section 5.1). The person names them in Project settings; each is a
//! path relative to the project's folder, judged by its text alone and the same on every system,
//! so a ledger reads the same on the Mac and on Windows. Whether one is a real folder of a copy,
//! with no link on the way, is asked in that copy at each freeing.

use cf_proto::ledger::ProjectView;
use rusqlite::params;
use serde_json::json;

use super::known_project;
use crate::model::LedgerError;
use crate::store::Store;

/// The most build folders a project names.
pub const BUILD_FOLDERS_MOST: usize = 20;

/// The longest a build folder's path is, in characters.
const LONGEST: usize = 200;

/// The names Windows keeps for its devices, with or without an ending.
const DEVICES: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

fn refused(entry: &str, why: &str) -> LedgerError {
    LedgerError::refused_with(
        "invalid-build-folder",
        format!("\"{entry}\" is not a folder inside the project: {why}"),
        400,
    )
}

/// `entry` made normal: white space at its ends gone, every `\` read as `/`, `/` at its end gone.
fn normal(entry: &str) -> String {
    entry
        .trim()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_owned()
}

/// Why `entry`, made normal, names no folder inside the project; none where it does.
fn why_not(entry: &str) -> Option<String> {
    if entry.is_empty() {
        return Some("it names nothing".to_owned());
    }
    if entry.starts_with('/') {
        return Some("it is not relative to the project's folder".to_owned());
    }
    let parts: Vec<&str> = entry.split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return Some("it steps out of, or around, the project's folder".to_owned());
    }
    if parts.iter().any(|part| part.contains(':')) {
        return Some("a name cannot hold a colon".to_owned());
    }
    if parts.iter().any(|part| part.eq_ignore_ascii_case(".git")) {
        return Some("git's own folder is never freed".to_owned());
    }
    for part in &parts {
        if let Some(found) = part
            .chars()
            .find(|c| c.is_control() || matches!(c, '"' | '<' | '>' | '|' | '?' | '*'))
        {
            return Some(if found.is_control() {
                "a name cannot hold a control character".to_owned()
            } else {
                format!("a name cannot hold {found}")
            });
        }
    }
    if parts
        .iter()
        .any(|part| part.ends_with(' ') || part.ends_with('.'))
    {
        return Some("a name cannot end in a space or a dot".to_owned());
    }
    for part in &parts {
        let stem = part.split('.').next().unwrap_or_default();
        if DEVICES
            .iter()
            .any(|device| stem.eq_ignore_ascii_case(device))
        {
            return Some(format!("{part} is a device's name on Windows"));
        }
    }
    if entry.chars().count() > LONGEST {
        return Some(format!("it is longer than {LONGEST} characters"));
    }
    None
}

/// The build folders `folders` name, each made normal and checked, an entry there twice kept
/// once: refused whole at the first that fails.
pub fn parse_build_folders(folders: &[String]) -> Result<Vec<String>, LedgerError> {
    let mut kept: Vec<String> = Vec::new();
    for entry in folders {
        let made = normal(entry);
        if let Some(why) = why_not(&made) {
            return Err(refused(&made, &why));
        }
        if kept.contains(&made) {
            continue;
        }
        if kept.len() == BUILD_FOLDERS_MOST {
            return Err(refused(
                &made,
                &format!("a project names {BUILD_FOLDERS_MOST} build folders at most"),
            ));
        }
        kept.push(made);
    }
    Ok(kept)
}

/// The person names the project's build folders, all at once (`project.build_folders`): in a
/// project of any state. Nothing is written where the list is refused.
pub(crate) fn set_build_folders(
    store: &mut Store,
    id: i64,
    folders: &[String],
) -> Result<ProjectView, LedgerError> {
    let folders = parse_build_folders(folders)?;
    store.write(|store| {
        let before = store.project_row(id)?.build_folders;
        if before != folders {
            let at = store.at();
            store.db.execute(
                "UPDATE project SET build_folders = ?, updated_at = ? WHERE id = ?",
                params![serde_json::to_string(&folders)?, at, id],
            )?;
            store.log(id, "project.build_folders", json!({ "folders": folders }))?;
        }
        known_project(store, id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn why(entry: &str) -> String {
        match parse_build_folders(&[entry.to_owned()]) {
            Err(LedgerError::Refused(refusal)) => {
                assert_eq!(refusal.code, "invalid-build-folder");
                assert_eq!(refusal.status, 400);
                refusal.message
            }
            other => panic!("{entry:?} was taken: {other:?}"),
        }
    }

    #[test]
    fn each_kind_of_entry_that_is_no_folder_inside_the_project_is_refused_with_its_why() {
        for (entry, words) in [
            (
                "  ",
                "\"\" is not a folder inside the project: it names nothing",
            ),
            (
                "/",
                "\"\" is not a folder inside the project: it names nothing",
            ),
            ("/abs/target", "it is not relative to the project's folder"),
            (
                "\\\\server\\share",
                "it is not relative to the project's folder",
            ),
            ("a//b", "it steps out of, or around, the project's folder"),
            (
                "./target",
                "it steps out of, or around, the project's folder",
            ),
            (
                "../target",
                "it steps out of, or around, the project's folder",
            ),
            (
                "a/../../b",
                "it steps out of, or around, the project's folder",
            ),
            ("C:\\target", "a name cannot hold a colon"),
            ("file:stream", "a name cannot hold a colon"),
            (".git", "git's own folder is never freed"),
            ("sub/.GIT/objects", "git's own folder is never freed"),
            ("bad\tname", "a name cannot hold a control character"),
            ("a*b", "a name cannot hold *"),
            ("a?b", "a name cannot hold ?"),
            ("a|b", "a name cannot hold |"),
            ("a<b", "a name cannot hold <"),
            ("a>b", "a name cannot hold >"),
            ("a\"b", "a name cannot hold \""),
            ("target. ", "a name cannot end in a space or a dot"),
            ("target./x", "a name cannot end in a space or a dot"),
            ("name /x", "a name cannot end in a space or a dot"),
            ("CON", "CON is a device's name on Windows"),
            ("x/nul.txt", "nul.txt is a device's name on Windows"),
            ("Com7", "Com7 is a device's name on Windows"),
            ("lpt9.log/x", "lpt9.log is a device's name on Windows"),
        ] {
            let said = why(entry);
            assert!(said.ends_with(words), "{entry:?}: {said}");
        }
        assert!(why(&"a".repeat(201)).ends_with("it is longer than 200 characters"));
        assert!(parse_build_folders(&["a".repeat(200)]).is_ok());
        // Names that only look like a device's are names.
        assert!(parse_build_folders(&["console".into(), "com10".into(), "lpt".into()]).is_ok());
    }

    #[test]
    fn entries_are_made_normal_and_kept_once_in_the_order_named() {
        let kept = parse_build_folders(&[
            " target/ ".into(),
            "app\\node_modules\\".into(),
            "target".into(),
            "dist//".into(),
        ])
        .unwrap();
        assert_eq!(kept, ["target", "app/node_modules", "dist"]);
        assert_eq!(parse_build_folders(&[]).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn twenty_folders_are_named_at_most_and_the_twenty_first_is_refused() {
        let mut folders: Vec<String> = (0..20).map(|n| format!("f{n}")).collect();
        folders.push("f0".into());
        assert_eq!(parse_build_folders(&folders).unwrap().len(), 20);
        folders.push("f20".into());
        assert_eq!(
            why_many(&folders),
            "\"f20\" is not a folder inside the project: a project names 20 build folders at most"
        );
    }

    fn why_many(folders: &[String]) -> String {
        match parse_build_folders(folders) {
            Err(LedgerError::Refused(refusal)) => refusal.message,
            other => panic!("taken: {other:?}"),
        }
    }
}
