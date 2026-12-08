//! What a coordinator's earlier conversations say, as the entries a page is made
//! of: each item rendered, a delivery as one line with its outcome, in words for its
//! reader's seat.

use cf_base::js;
use cf_base::refusal::Refusal;
use cf_proto::cf_word::CfWord;
use cf_proto::ledger::{ChiefConversation, HistoryItem};

use super::text::{defuse, delivered, first_line, name_of, typed_before, Shown};
use super::{Gist, Lookup, Reader};

/// Past this a number is no id the ledger could hold: 2^63.
const BEYOND_IDS: f64 = 9_223_372_036_854_775_808.0;

/// Entries in the order they were said: a heading for each conversation, and
/// each of its items that is shown. With `find`, no headings, and only the
/// entries that contain it, each after a line saying where it is from.
pub(super) fn entries_of(
    reader: Reader,
    conversations: &[ChiefConversation],
    message: Lookup<'_>,
    tools: bool,
    find: Option<&str>,
    cf: &CfWord,
) -> Result<Vec<String>, Refusal> {
    let mut entries = Vec::new();
    let needle = find.map(str::to_lowercase);
    for conversation in conversations {
        let view = &conversation.conversation;
        let harness = name_of(&view.harness);
        let when = format!("{} to {}", view.started_at, Shown(&view.ended_at));
        let left = if tools {
            0
        } else {
            conversation
                .items
                .iter()
                .filter(|item| item.role == "tool")
                .count()
        };
        if needle.is_none() {
            let outputs = if left == 1 { "output" } else { "outputs" };
            let left_out = if left > 0 {
                format!("; {left} tool {outputs} left out (--tools)")
            } else {
                String::new()
            };
            let whose = match reader {
                Reader::Chief => "The chief",
                Reader::Lead => "You",
            };
            entries.push(format!("── {whose} on {harness}, {when}{left_out} ──"));
        }
        for item in &conversation.items {
            let Some(shown) = render(reader, item, &view.harness, message, tools, cf)? else {
                continue;
            };
            match &needle {
                None => entries.push(shown),
                Some(needle) if shown.to_lowercase().contains(needle.as_str()) => {
                    let at = item.at.as_deref().unwrap_or(&when);
                    entries.push(format!("({harness}, {at})\n{shown}"));
                }
                Some(_) => {}
            }
        }
    }
    Ok(entries)
}

/// One item of a conversation as a page shows it, or none when it is left out.
fn render(
    reader: Reader,
    item: &HistoryItem,
    harness: &str,
    message: Lookup<'_>,
    tools: bool,
    cf: &CfWord,
) -> Result<Option<String>, Refusal> {
    let text = &item.text;
    if item.role == "tool" {
        return Ok(tools.then(|| format!("Tool output:\n{}", defuse(text))));
    }
    if item.role == "assistant" {
        let said = match reader {
            Reader::Chief => " chief:",
            Reader::Lead => " (you):",
        };
        return Ok(Some(format!("{}{said} {}", name_of(harness), defuse(text))));
    }
    // The harness's own words in the user's place: no human's, and no delivery.
    if item.compaction {
        return Ok(Some(format!("Compaction summary: {}", defuse(text))));
    }
    let Some(header) = delivered(text) else {
        let who = if item.role == "user" {
            "Human"
        } else {
            "In the window"
        };
        return Ok(Some(format!("{who}: {}", defuse(text))));
    };
    // What the human had typed before a delivery went in with it.
    let before = js::trim(typed_before(text, &header));
    let outcome = delivery_line(reader, header.id, message, cf)?;
    Ok(Some(if before.is_empty() {
        outcome
    } else {
        format!("Human: {}\n{outcome}", defuse(before))
    }))
}

/// A delivery as one line: what it was, and what came of it. `digits` are the
/// id the header names, read as `Number(digits)` was.
fn delivery_line(
    reader: Reader,
    digits: &str,
    message: Lookup<'_>,
    cf: &CfWord,
) -> Result<String, Refusal> {
    let (id, ledger_id) = message_id(digits);
    let found = match ledger_id {
        Some(ledger_id) => message(ledger_id)?,
        None => None,
    };
    Ok(match found {
        Some(m) => outcome_line(reader, &id, &Gist::from(&m), cf),
        None => format!("· m-{id}: a message ConsensFlow delivered (no longer on record)"),
    })
}

/// The id a delivery's header names by `digits`, read as `Number(digits)`
/// was: as a line writes it, and as the ledger holds one, where it could be one.
pub(super) fn message_id(digits: &str) -> (String, Option<i64>) {
    let number = js::number(digits);
    // No other number is the id of a message, and none of them has a line.
    let ledger_id = (number.fract() == 0.0 && number < BEYOND_IDS).then_some(number as i64);
    (js::number_text(number), ledger_id)
}

/// A delivered message `m`, named `id`, as one line: what it was, and what came of it, and the
/// command that reads it, which `cf` starts: the window's own, where a window is to run it.
pub(super) fn outcome_line(reader: Reader, id: &str, m: &Gist<'_>, cf: &CfWord) -> String {
    let from = m
        .sender
        .map_or_else(|| "ConsensFlow".to_owned(), |sender| format!("@{sender}"));
    let on = m
        .task_number
        .map_or_else(String::new, |number| format!(" on T-{number}"));
    let task = Shown(&m.task_number);
    let gist = || defuse(&first_line(m.body, 160));
    match m.kind {
        "result" => format!("· m-{id}: {from}'s result{on} ({cf} task get T-{task})"),
        "question" => {
            format!(
                "· m-{id}: {from} asked{on}: \"{}\" ({cf} inbox read m-{id})",
                gist()
            )
        }
        "task" => {
            let whom = match reader {
                Reader::Chief => "the chief",
                Reader::Lead => "you",
            };
            format!("· m-{id}: {from} gave {whom} T-{task}: \"{}\"", gist())
        }
        "answer" => format!("· m-{id}: {from} answered{on}: \"{}\"", gist()),
        _ if m.is_handoff() => match reader {
            Reader::Chief => format!("· m-{id}: the handoff that brought this chief in"),
            Reader::Lead => format!("· m-{id}: the hand-over that opened this window"),
        },
        _ => format!(
            "· m-{id}: a note from {from}{on}: \"{}\" ({cf} inbox read m-{id})",
            gist()
        ),
    }
}

#[cfg(test)]
mod tests {
    use cf_proto::ledger::MessageView;

    use super::*;

    #[test]
    fn an_id_no_message_can_have_names_no_message() {
        let nothing =
            |_: i64| -> Result<Option<MessageView>, Refusal> { panic!("no id to ask for") };
        for digits in ["99999999999999999999", "9223372036854775808"] {
            let line = delivery_line(Reader::Chief, digits, &nothing, &CfWord::bare()).unwrap();
            assert!(line.ends_with("(no longer on record)"), "{line}");
        }
        assert_eq!(
            delivery_line(
                Reader::Chief,
                "1000000000000000000000",
                &nothing,
                &CfWord::bare()
            )
            .unwrap(),
            "· m-1e+21: a message ConsensFlow delivered (no longer on record)"
        );
        assert_eq!(
            delivery_line(Reader::Chief, &"9".repeat(400), &nothing, &CfWord::bare()).unwrap(),
            "· m-Infinity: a message ConsensFlow delivered (no longer on record)"
        );
    }
}
