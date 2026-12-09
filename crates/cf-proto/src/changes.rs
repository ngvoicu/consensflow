//! What a task's and a feature's Changes answer the page (leads step 24b; D1a's C10):
//! `changes.list`, a page of the files changed, and `changes.file`, a part of one file's diff.
//! A field that has nothing to say is left out, never `null`, and a flag that is only ever
//! true is never `false`.

use serde::{Deserialize, Serialize};

/// What is compared: from `base` to `head`, and why that.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Against {
    /// `target`, `began`, `brought` or `before-landing`.
    pub kind: String,
    /// The branch, or the task or feature the commit is of.
    pub name: String,
    /// The commit compared from, 40 hex.
    pub base: String,
    /// The copy's branch head compared to, 40 hex.
    pub head: String,
    /// `gone` or `moved`: the folder was not read, and only committed work is compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree: Option<String>,
}

/// One file changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangedFile {
    pub path: String,
    /// `added`, `modified`, `deleted`, `typechange` or `unmerged`.
    pub status: String,
    /// Lines added and removed; left out for a binary file and where they were not counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u64>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub binary: bool,
    /// Its working-tree bytes differ from the branch's head.
    #[serde(default, skip_serializing_if = "is_false")]
    pub uncommitted: bool,
    /// New, and not added to git.
    #[serde(default, skip_serializing_if = "is_false")]
    pub untracked: bool,
}

/// A page of the files changed, in the order of their paths' bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangesPage {
    pub against: Against,
    pub files: Vec<ChangedFile>,
    /// The last path of a page that is not the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Files changed, the carried ones and the unlisted ones not counted.
    pub total: u64,
    /// Changed paths left out because they were carried in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried_hidden: Option<u64>,
    /// Changed paths longer than 4,096 bytes, left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlisted: Option<u64>,
    /// Git did not count some of this page's files in its time.
    #[serde(default, skip_serializing_if = "is_false")]
    pub counts_unread: bool,
}

/// Where a diff longer than its parts was cut: characters shown, of how many.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    pub shown: u64,
    pub total: u64,
}

/// A side over the bound: its bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TooLarge {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
}

/// A part of one file's diff; exactly one of `text`, `binary` and `too_large` is there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangePart {
    pub against: Against,
    /// 16 hex of the whole diff's SHA-256: the same in every part of one diff.
    pub stamp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The character the part begins at, as `history.part` counts them.
    pub from: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<Cut>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub binary: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub too_large: Option<TooLarge>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn against() -> Against {
        Against {
            kind: "target".to_owned(),
            name: "main".to_owned(),
            base: "a".repeat(40),
            head: "b".repeat(40),
            tree: None,
        }
    }

    #[test]
    fn a_page_leaves_out_what_has_nothing_to_say_and_names_its_fields_in_camel_case() {
        let page = ChangesPage {
            against: against(),
            files: vec![ChangedFile {
                path: "src/a.rs".to_owned(),
                status: "modified".to_owned(),
                added: Some(2),
                removed: Some(1),
                binary: false,
                uncommitted: true,
                untracked: false,
            }],
            next: None,
            total: 1,
            carried_hidden: Some(2),
            unlisted: None,
            counts_unread: false,
        };
        assert_eq!(
            serde_json::to_value(&page).unwrap(),
            json!({
                "against": { "kind": "target", "name": "main", "base": "a".repeat(40), "head": "b".repeat(40) },
                "files": [{ "path": "src/a.rs", "status": "modified", "added": 2, "removed": 1, "uncommitted": true }],
                "total": 1,
                "carriedHidden": 2,
            })
        );
    }

    #[test]
    fn a_part_says_too_large_in_camel_case_and_no_flag_is_ever_false() {
        let part = ChangePart {
            against: Against {
                tree: Some("gone".to_owned()),
                ..against()
            },
            stamp: "0123456789abcdef".to_owned(),
            text: None,
            from: 0,
            next: None,
            cut: None,
            binary: false,
            too_large: Some(TooLarge {
                before: None,
                after: Some(3_000_000),
            }),
        };
        let written = serde_json::to_value(&part).unwrap();
        assert_eq!(
            written,
            json!({
                "against": { "kind": "target", "name": "main", "base": "a".repeat(40), "head": "b".repeat(40), "tree": "gone" },
                "stamp": "0123456789abcdef",
                "from": 0,
                "tooLarge": { "after": 3_000_000 },
            })
        );
        assert_eq!(serde_json::from_value::<ChangePart>(written).unwrap(), part);
    }
}
