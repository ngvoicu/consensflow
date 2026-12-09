//! Where the text of a counted string lies in the buffer a call of the system wrote it to: the
//! pane host's read of another process's command line on Windows
//! (`NtQueryInformationProcess(ProcessCommandLineInformation)`) gives a `UNICODE_STRING`, an
//! address and a length in bytes, whose text should follow it in the caller's buffer. Nothing
//! is read where they do not say a place inside that buffer (the issue
//! `the-pane-hosts-windows-command-line-read-trusts-the-returned-pointer`). Plain arithmetic on
//! addresses, so that every platform's tests run it.

use std::ops::Range;

/// The size of a UTF-16 unit, in bytes.
const UNIT: usize = 2;

/// The units of a counted UTF-16 text that a call wrote into a buffer of `buffer_bytes` bytes at
/// address `buffer`, after a header of `header` bytes, the call having said the text is at
/// address `text` and `length` bytes long: their range in the buffer, counted in UTF-16 units
/// from its start. None where they do not lie whole inside it, after the header: a null
/// address, an odd length, an address that is not a unit's, one before the header's end, or
/// text that runs past the buffer's end, an overflow of any of these included.
pub(crate) fn counted_units(
    buffer: usize,
    buffer_bytes: usize,
    header: usize,
    text: usize,
    length: usize,
) -> Option<Range<usize>> {
    if text == 0 || !length.is_multiple_of(UNIT) {
        return None;
    }
    let start = text.checked_sub(buffer)?;
    let end = start.checked_add(length)?;
    // The buffer is the caller's: it ends where its address and size say, or it is no buffer.
    buffer.checked_add(buffer_bytes)?;
    if start < header || !start.is_multiple_of(UNIT) || end > buffer_bytes {
        return None;
    }
    Some(start / UNIT..end / UNIT)
}

#[cfg(test)]
mod tests {
    use super::counted_units;

    const AT: usize = 0x1000;

    #[test]
    fn a_text_inside_the_buffer_after_its_header_is_its_units() {
        assert_eq!(counted_units(AT, 64, 16, AT + 16, 8), Some(8..12));
        // To the buffer's last byte, and none of it.
        assert_eq!(counted_units(AT, 64, 16, AT + 16, 48), Some(8..32));
        assert_eq!(counted_units(AT, 64, 16, AT + 64, 0), Some(32..32));
    }

    #[test]
    fn a_text_that_is_not_whole_inside_the_buffer_is_none() {
        let cases = [
            ("a null address", counted_units(AT, 64, 16, 0, 8)),
            ("an odd length", counted_units(AT, 64, 16, AT + 16, 7)),
            ("an odd address", counted_units(AT, 64, 16, AT + 17, 8)),
            ("inside the header", counted_units(AT, 64, 16, AT + 8, 8)),
            ("before the buffer", counted_units(AT, 64, 16, AT - 16, 8)),
            ("past its end", counted_units(AT, 64, 16, AT + 16, 50)),
            ("begun past its end", counted_units(AT, 64, 16, AT + 66, 0)),
            (
                "an address that overflows",
                counted_units(AT, 64, 16, usize::MAX - 1, 4),
            ),
            (
                "a length that overflows",
                counted_units(AT, 64, 16, AT + 16, usize::MAX - 1),
            ),
            (
                "a buffer that overflows",
                counted_units(usize::MAX - 31, 64, 16, usize::MAX - 15, 4),
            ),
            (
                "a header past the buffer",
                counted_units(AT, 8, 16, AT + 16, 0),
            ),
        ];
        for (case, units) in cases {
            assert_eq!(units, None, "{case}");
        }
    }
}
