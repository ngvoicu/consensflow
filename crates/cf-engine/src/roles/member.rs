//! A member's instructions: the shared text of `skill/core/staff.md` with
//! each `{{slot}}` filled from the part under `<!-- role: slot -->`, and
//! `{{cf}}`, in the shared text and in each part, the word its commands start
//! with.
//!
//! JavaScript split the file with `/^<!-- (\w+): (\w+) -->\n/m` and filled the
//! slots with `/\{\{(\w+)\}\}/g`, `\w` being ASCII. Both are read here by
//! hand, for the file's own line ends: it holds no CR, U+2028 or U+2029,
//! which JavaScript's `^` would also take for the start of a line.

use std::collections::HashMap;

use cf_proto::cf_word::CfWord;

use super::{shells, RoleError};

/// `skill/core/staff.md`.
const STAFF: &str = include_str!("../../../../skill/core/staff.md");

/// `role`'s window instructions, from the shared text of `staff.md`, its
/// commands starting with `cf`, and the paragraphs that depend on the shell of
/// the window's `cf` as `shells.md` has them.
pub(super) fn text(role: &str, cf: &CfWord, mac: bool) -> Result<String, RoleError> {
    let input = shells::paragraph(cf.shell(), "member_input")?;
    let removal = shells::paragraph(cf.shell(), "removal")?;
    // The paragraph for a window on a Mac is none for any other.
    let home = if mac {
        shells::mac_paragraph("home")?
    } else {
        ""
    };
    let note = super::cf_note(cf);
    filled(
        STAFF,
        role,
        super::cf_in_text(cf),
        &[
            ("member_input", input),
            ("removal", removal),
            ("mac_only", home),
            ("cf_note", &note),
        ],
    )
}

/// `staff`, the shared text, for `role`: each slot from the part under its marker, and each
/// of `shell_parts` (the slot and its text, in which `{{cf}}` is read as in a part).
fn filled(
    staff: &str,
    role: &str,
    cf: &str,
    shell_parts: &[(&'static str, &str)],
) -> Result<String, RoleError> {
    let (head, parts) = split(staff);
    let mut own = HashMap::from([("role", role.to_owned()), ("cf", cf.to_owned())]);
    for (slot, text) in shell_parts {
        own.insert(*slot, text.replace("{{cf}}", cf));
    }
    for (part_role, slot, text) in parts {
        if part_role == role {
            // A part is inserted as it is, never read for slots again: its `cf` is
            // put in here, and a path is never taken for a slot.
            own.insert(slot, text.trim_end_matches('\n').replace("{{cf}}", cf));
        }
    }
    // The comment that opens the file says what it is for, and is no text.
    let head = head
        .strip_prefix("<!--")
        .and_then(|rest| rest.split_once("-->\n"))
        .map_or(head, |(_, rest)| rest);
    let head = if head.ends_with('\n') {
        format!("{}\n", head.trim_end_matches('\n'))
    } else {
        head.to_owned()
    };
    fill(&head, |slot| {
        own.get(slot)
            .map(String::as_str)
            .ok_or_else(|| RoleError::MissingSlot {
                role: role.to_owned(),
                slot: slot.to_owned(),
            })
    })
}

/// The text before the first marker, and each marker's role and slot with the
/// text after it, up to the next marker.
pub(super) fn split(staff: &str) -> (&str, Vec<(&str, &str, &str)>) {
    let mut markers = Vec::new();
    let mut at = 0;
    for line in staff.split_inclusive('\n') {
        if let Some((role, slot)) = marker(line) {
            markers.push((at, at + line.len(), role, slot));
        }
        at += line.len();
    }
    let head = markers.first().map_or(staff, |first| &staff[..first.0]);
    let parts = markers
        .iter()
        .enumerate()
        .map(|(number, &(_, end, role, slot))| {
            let next = markers.get(number + 1).map_or(staff.len(), |next| next.0);
            (role, slot, &staff[end..next])
        })
        .collect();
    (head, parts)
}

/// The role and slot a marker line names, `<!-- worker: title -->` and its
/// line end.
fn marker(line: &str) -> Option<(&str, &str)> {
    let inside = line.strip_prefix("<!-- ")?.strip_suffix(" -->\n")?;
    let (role, slot) = inside.split_once(": ")?;
    (is_word(role) && is_word(slot)).then_some((role, slot))
}

fn is_word(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// `text` with each `{{word}}` replaced by what `slot` says of the word: one pass over `text`,
/// so nothing that goes in is read for slots again.
pub(super) fn fill<'a>(
    text: &str,
    slot: impl Fn(&str) -> Result<&'a str, RoleError>,
) -> Result<String, RoleError> {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        filled.push_str(&rest[..open]);
        let inside = &rest[open + 2..];
        let word = inside
            .bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            .count();
        if word > 0 && inside[word..].starts_with("}}") {
            let text = slot(&inside[..word])?;
            filled.push_str(text);
            rest = &inside[word + 2..];
            // A slot left empty takes its paragraph break with it.
            if text.is_empty()
                && rest.starts_with("\n\n")
                && (filled.is_empty() || filled.ends_with("\n\n"))
            {
                rest = &rest[2..];
            }
        } else {
            // Not a slot: the match is tried again from the next character.
            filled.push('{');
            rest = &rest[open + 1..];
        }
    }
    filled.push_str(rest);
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "<!-- about
this -->
# {{title}} for {{role}}
{{{role}}}

<!-- worker: title -->
the worker
<!-- worker: extra -->
more

<!-- advisor: title -->
the advisor
";

    #[test]
    fn a_slot_left_empty_takes_its_paragraph_break_with_it() {
        let text = "one\n\n{{a}}\n\ntwo\n\n{{b}}\n\nthree {{a}}\n\nfour";
        let none = |_: &str| Ok("");
        assert_eq!(fill(text, none).unwrap(), "one\n\ntwo\n\nthree \n\nfour");
        // A slot with something in it, or in the middle of a line, keeps what follows it.
        let some = |_: &str| Ok("x");
        assert_eq!(
            fill(text, some).unwrap(),
            "one\n\nx\n\ntwo\n\nx\n\nthree x\n\nfour"
        );
    }

    #[test]
    fn a_marker_is_a_whole_line_of_two_words() {
        assert_eq!(
            marker("<!-- worker: title -->\n"),
            Some(("worker", "title"))
        );
        assert_eq!(marker("<!-- worker: title -->"), None);
        assert_eq!(marker("<!--  worker: title -->\n"), None);
        assert_eq!(marker("<!-- worker title -->\n"), None);
        assert_eq!(marker("<!-- a: b: c -->\n"), None);
        assert_eq!(marker("<!-- wörker: title -->\n"), None);
        assert_eq!(marker("<!-- : title -->\n"), None);
    }

    #[test]
    fn the_file_is_split_at_its_markers_into_a_head_and_each_part() {
        let (head, parts) = split(SAMPLE);
        assert_eq!(
            head,
            "<!-- about\nthis -->\n# {{title}} for {{role}}\n{{{role}}}\n\n"
        );
        assert_eq!(
            parts,
            [
                ("worker", "title", "the worker\n"),
                ("worker", "extra", "more\n\n"),
                ("advisor", "title", "the advisor\n"),
            ]
        );
    }

    #[test]
    fn a_role_gets_the_head_with_its_slots_filled_and_the_opening_comment_gone() {
        assert_eq!(
            filled(SAMPLE, "worker", "cf", &[]).unwrap(),
            "# the worker for worker\n{worker}\n"
        );
        assert_eq!(
            filled(SAMPLE, "advisor", "cf", &[]).unwrap(),
            "# the advisor for advisor\n{advisor}\n"
        );
    }

    #[test]
    fn the_cf_is_put_in_the_shared_text_and_in_each_part_and_a_path_is_no_slot() {
        let text = "run {{cf}} a\n<!-- worker: more -->\nthen {{cf}} b\n\n";
        let text = format!("# {{{{more}}}} and {{{{cf}}}} c\n{text}");
        assert_eq!(
            filled(&text, "worker", "/bin/cf", &[]).unwrap(),
            "# then /bin/cf b and /bin/cf c\nrun /bin/cf a\n"
        );
        // A path that reads as a slot is text.
        assert_eq!(
            filled(&text, "worker", "/{{role}}/cf", &[]).unwrap(),
            "# then /{{role}}/cf b and /{{role}}/cf c\nrun /{{role}}/cf a\n"
        );
    }

    #[test]
    fn a_slot_the_role_does_not_have_is_named() {
        let text = "# {{title}} {{extra}}\n<!-- worker: title -->\nw\n";
        assert_eq!(
            filled(text, "worker", "cf", &[]).unwrap_err().to_string(),
            "staff.md has no extra for the worker role"
        );
        assert_eq!(
            filled(text, "pm", "cf", &[]).unwrap_err().to_string(),
            "staff.md has no title for the pm role"
        );
    }

    #[test]
    fn a_brace_that_opens_no_slot_is_text() {
        let slots = |word: &str| -> Result<&'static str, RoleError> {
            Ok(if word == "a" { "A" } else { "?" })
        };
        assert_eq!(
            fill("{{a}} {a} {{ a}} {{a }} {{}} {{a}", slots).unwrap(),
            "A {a} {{ a}} {{a }} {{}} {{a}"
        );
        assert_eq!(fill("{{{a}}}", slots).unwrap(), "{A}");
        assert_eq!(fill("{{é}} {{a_1}}", slots).unwrap(), "{{é}} ?");
    }
}
