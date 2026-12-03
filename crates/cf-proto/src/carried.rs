//! The line that names what was carried into a copy, as the engine says it in a window and as
//! `cf feature open` answers it: one wording for both.

/// The most paths the line names; the rest are counted.
const MOST_NAMED: usize = 100;

/// "Carried into it from the project's folder, and not to be committed: a, b." for `paths`;
/// none where nothing was carried. A path's control characters read as `?`, so that no
/// file's name writes a line of its own into a window.
pub fn carried_line(paths: &[String]) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let named: Vec<String> = paths
        .iter()
        .take(MOST_NAMED)
        .map(|path| path.replace(char::is_control, "?"))
        .collect();
    let more = paths.len().saturating_sub(MOST_NAMED);
    let rest = if more == 0 {
        String::new()
    } else {
        format!(", and {more} more")
    };
    Some(format!(
        "Carried into it from the project's folder, and not to be committed: {}{rest}.",
        named.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_each_path_and_counts_what_is_past_the_most() {
        assert_eq!(carried_line(&[]), None);
        assert_eq!(
            carried_line(&["CLAUDE.md".to_owned(), "a\nb".to_owned()]).unwrap(),
            "Carried into it from the project's folder, and not to be committed: CLAUDE.md, a?b."
        );
        let many: Vec<String> = (0..MOST_NAMED + 2).map(|n| n.to_string()).collect();
        let line = carried_line(&many).unwrap();
        assert!(line.ends_with("99, and 2 more."), "{line}");
    }
}
