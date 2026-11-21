//! agy's input box, as its screen shows it (`tests/fixtures/agy/live`, 1.5.13): a rule across
//! the screen, the box's first line after its `>`, any more of a paste on lines under it, and a
//! rule again, with the footer under that. An empty box is a bare `>`: it draws no hint. The
//! box is picked by its rules, the last pair with a `>` row right under the upper one: a line of
//! the paste that begins with `>` (a quotation) is no box of its own, and the words a
//! conversation echoes (`> Reply with…`, above the spinner) are not the last ruled box.

use crate::shared::input_box::{is_rule, Cursor, InputBox};

/// The prompt mark the box's first line begins with.
pub(crate) const MARK: char = '>';

/// The rows of the last ruled box on `screen`: the row after its upper rule, which begins with
/// the mark, and its lower rule's row. None where the last two rules hold no such box (a dialog,
/// a screen drawn halfway).
fn ruled(screen: &[String]) -> Option<(usize, usize)> {
    let mut rules = screen
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, line)| is_rule(line))
        .map(|(at, _)| at);
    let lower = rules.next()?;
    let upper = rules.next()?;
    screen[upper + 1]
        .trim_start()
        .starts_with(MARK)
        .then_some((upper + 1, lower))
}

/// What agy's input box holds, where `screen` shows one; none where it shows no box.
pub(crate) fn read(screen: &[String], _cursor: Option<Cursor>) -> Option<InputBox> {
    let (first, lower) = ruled(screen)?;
    let typed = screen[first].trim_start().trim_start_matches(MARK).trim();
    let more = screen[first + 1..lower]
        .iter()
        .any(|line| !line.trim().is_empty());
    Some(if typed.is_empty() && !more {
        InputBox::Empty
    } else {
        InputBox::Holds
    })
}

/// The words the box holds, for the human told of a delivery held for them: its first line after
/// the mark and the lines under it, a line break between two.
pub(crate) fn words(screen: &[String], cursor: Option<Cursor>) -> Option<String> {
    let (first, lower) = ruled(screen)?;
    if read(screen, cursor)? == InputBox::Empty {
        return Some(String::new());
    }
    let typed = screen[first].trim_start().trim_start_matches(MARK).trim();
    let words = std::iter::once(typed)
        .chain(screen[first + 1..lower].iter().map(|line| line.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    Some(words.trim_end().to_owned())
}
