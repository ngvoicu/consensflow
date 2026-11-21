//! agy's input box, as its screen shows it (`tests/fixtures/agy/live`, 1.5.13): a rule across
//! the screen, the box's first line after its `>`, any more of a paste on lines under it, and a
//! rule again, with the footer under that. An empty box is a bare `>`: it draws no hint. The
//! words a conversation echoes (`> Reply with…`, under a short rule, above the spinner) are
//! drawn above it and are not the last `>` box.

use crate::shared::input_box::{boxed, Cursor, InputBox};

/// The prompt mark the box's first line begins with.
pub(crate) const MARK: char = '>';

/// What agy's input box holds, where `screen` shows one; none where it shows no box (a dialog,
/// a screen drawn halfway).
pub(crate) fn read(screen: &[String], _cursor: Option<Cursor>) -> Option<InputBox> {
    let boxed = boxed(screen, MARK)?;
    Some(if boxed.typed.is_empty() && !boxed.more {
        InputBox::Empty
    } else {
        InputBox::Holds
    })
}
