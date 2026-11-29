//! The chief's texts. The ordinary one is `skill/core/chief.md`, to the byte. With the
//! project's "Do with your own hands" switch on the chief is given a short text instead
//! (`skill/core/chief-own-hands.md`), and the board's guide, which it reads on demand
//! (`cf guide`), is `chief.md` again, so that there is one text of the board and the two
//! cannot drift: the guide is `chief.md` with its four marked parts (the opening, the
//! duty, what it never does, and the description of its frontmatter) said for a chief that
//! works with its own hands and uses the board when the human asks.
//!
//! After the body, `chief.md` holds each role's own parts, marked as `staff.md` marks a
//! member's: `command`, its line in "Your commands"; `work`, its paragraphs under "Choose the
//! role, not the member"; and `absent`, what is said where nobody holds it. A role the staff
//! holds is given its two parts, and no other role's text is in the chief's (`skill`).

use super::{member, RoleError};

const CHIEF: &str = include_str!("../../../../skill/core/chief.md");
const OWN_HANDS: &str = include_str!("../../../../skill/core/chief-own-hands.md");
const LEAD: &str = include_str!("../../../../skill/core/lead.md");

/// Where the body ends and the roles' parts begin: the comment that opens them.
const ROLE_PARTS: &str = "\n<!-- Each role's own lines";

/// The text of `chief.md` without the roles' parts.
fn body() -> Result<&'static str, RoleError> {
    CHIEF
        .split_once(ROLE_PARTS)
        .map(|(body, _)| body)
        .ok_or_else(|| RoleError::MissingChiefPart("the roles' parts".to_owned()))
}

/// The part `slot` of `role` after the body, its last line end not included.
pub(super) fn role_part(role: &str, slot: &str) -> Option<&'static str> {
    let (_, parts) = CHIEF.split_once(ROLE_PARTS)?;
    member::split(parts)
        .1
        .into_iter()
        .find(|(part_role, part_slot, _)| *part_role == role && *part_slot == slot)
        .map(|(_, _, part)| part.trim_end_matches('\n'))
}

/// A part's name and the markers around the ordinary wording in `chief.md`.
const PARTS: [(&str, &str, &str); 10] = [
    (
        "description",
        "# own_hands: description\n",
        "# own_hands: end_description\n",
    ),
    (
        "opening",
        "<!-- own_hands: opening -->\n",
        "<!-- own_hands: end_opening -->\n",
    ),
    (
        "duty",
        "<!-- own_hands: duty -->\n",
        "<!-- own_hands: end_duty -->\n",
    ),
    (
        "never",
        "<!-- own_hands: never -->\n",
        "<!-- own_hands: end_never -->\n",
    ),
    // What a lead's text says another way (`lead.md`): the line for a window its agent
    // started, the chief's `cf history` line, what is kept after a resume and of the model's
    // switch, who is asked on the board, whose tasks arrive as messages, and whom to ask for
    // a member nobody is. With `never` above. The chief's text and the guide keep them as
    // `chief.md` has them.
    (
        "child",
        "<!-- lead: child -->\n",
        "<!-- lead: end_child -->\n",
    ),
    (
        "history",
        "<!-- lead: history -->\n",
        "<!-- lead: end_history -->\n",
    ),
    ("keep", "<!-- lead: keep -->\n", "<!-- lead: end_keep -->\n"),
    (
        "asked",
        "<!-- lead: asked -->\n",
        "<!-- lead: end_asked -->\n",
    ),
    (
        "own_tasks",
        "<!-- lead: own_tasks -->\n",
        "<!-- lead: end_own_tasks -->\n",
    ),
    (
        "shortage",
        "<!-- lead: shortage -->\n",
        "<!-- lead: end_shortage -->\n",
    ),
];

/// The chief's text with its slots (`{{cf}}` and the rest) still in it: the ordinary one,
/// or the short one of a chief that does the work with its own hands.
pub(super) fn text(own_hands: bool) -> Result<String, RoleError> {
    if own_hands {
        return Ok(format!("{}\n", own_part("own_hands", "text")?));
    }
    assembled(|_| Ok(None))
}

/// A lead's text, with its slots still in it, `{{scope}}` and `{{others}}` too: the chief's,
/// from the same `chief.md`, with the parts a lead says another way taken from `lead.md`
/// and the chief's `cf history` line left out. `others` is whether the project has other
/// leads, whose line the text then has.
pub(super) fn lead(others: bool) -> Result<String, RoleError> {
    let text = assembled(|name| match name {
        "description" | "child" | "keep" | "asked" | "own_tasks" | "never" | "shortage" => {
            lead_part(name).map(|part| Some(part.to_owned()))
        }
        "opening" => {
            let mut opening = lead_part("opening")?.to_owned();
            if others {
                opening.push_str("\n\n");
                opening.push_str(lead_part("others")?);
            }
            Ok(Some(opening))
        }
        "history" => Ok(Some(String::new())),
        _ => Ok(None),
    })?;
    // Its own name and heading, in place of the Chief of Staff's.
    Ok(text
        .replacen("name: consensflow-chief\n", "name: consensflow-lead\n", 1)
        .replacen("# ConsensFlow Chief of Staff\n", "# ConsensFlow lead\n", 1))
}

/// The board's guide, with its slots still in it: the ordinary text with its four marked
/// parts said for a chief that uses the board when the human asks, and no frontmatter
/// (it is read by a command, not loaded as a skill).
pub(super) fn guide(own_hands: bool) -> Result<String, RoleError> {
    let whole = assembled(|name| {
        (own_hands && matches!(name, "opening" | "duty" | "never"))
            .then(|| own_part("guide", name).map(str::to_owned))
            .transpose()
    })?;
    let missing = || RoleError::MissingChiefPart("frontmatter".to_owned());
    let (_, body) = whole
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n\n"))
        .ok_or_else(missing)?;
    Ok(body.to_owned())
}

/// `chief.md` with its marked parts replaced: each part `chosen` gives a text for comes from
/// there, the others stay as `chief.md` has them. A part chosen empty leaves its lines out.
fn assembled(
    chosen: impl Fn(&str) -> Result<Option<String>, RoleError>,
) -> Result<String, RoleError> {
    let mut chief = body()?.to_owned();
    for (name, start, end) in PARTS {
        let missing = || RoleError::MissingChiefPart(name.to_owned());
        let (before, marked) = chief.split_once(start).ok_or_else(missing)?;
        let (ordinary, after) = marked.split_once(end).ok_or_else(missing)?;
        let part = match chosen(name)? {
            Some(part) => part,
            None => ordinary.trim_end_matches('\n').to_owned(),
        };
        chief = if part.is_empty() {
            format!("{before}{after}")
        } else {
            format!("{before}{part}\n{after}")
        };
    }
    Ok(chief)
}

/// One part of `lead.md`: its text, the end of its last line not included.
pub(super) fn lead_part(slot: &str) -> Result<&'static str, RoleError> {
    marked_part(LEAD, "lead", slot)
}

/// One part of `chief-own-hands.md`: its text, the end of its last line not included.
fn own_part(role: &str, slot: &str) -> Result<&'static str, RoleError> {
    marked_part(OWN_HANDS, role, slot)
}

/// The part `slot` of `role` in `file`, the end of its last line not included.
fn marked_part(file: &'static str, role: &str, slot: &str) -> Result<&'static str, RoleError> {
    let (_, parts) = member::split(file);
    parts
        .into_iter()
        .find(|(part_role, part_slot, _)| *part_role == role && *part_slot == slot)
        .map(|(_, _, part)| part.trim_end_matches('\n'))
        .ok_or_else(|| RoleError::MissingChiefPart(format!("{role}: {slot}")))
}
