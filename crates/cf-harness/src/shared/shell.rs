//! What a harness's config says to a shell: one word of a command line, and the
//! command of a `cf hook`.

/// `value` as one word of a shell's line: single-quoted, each quote of its own closed
/// around.
pub(crate) fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// The command a harness's config runs for `cf hook <hook> <args>`: the window's own `cf`
/// by its whole path (`pane_cf`, quoted) and never the word `cf`, which the shell a hook
/// runs in can find another program for (a profile puts its own folders first on the
/// `PATH`, as a Devin member's login zsh and a Claude Code member's login Git Bash do,
/// 2026-10-31). Each argument is quoted.
pub(crate) fn cf_hook(pane_cf: &str, hook: &str, args: &[&str]) -> String {
    let mut command = format!("{} hook {hook}", quote(pane_cf));
    for arg in args {
        command.push(' ');
        command.push_str(&quote(arg));
    }
    command
}

/// `value` as one word of the line `cmd.exe` is given (`cmd /s /c "<line>"`, how agy 1.5.21 runs a
/// hook on Windows, read from its binary): double-quoted. Inside double quotes `cmd` keeps `&`,
/// `^`, `|`, `<`, `>` and spaces as they are (shown on zeewin2, T-2524, with a path holding all of
/// them), so a path with any of them is given as it is. What does not survive is `"` itself (no
/// Windows file name holds one) and `%`, which `cmd` expands inside quotes too: a word with either
/// is refused.
pub(crate) fn cmd_quote(value: &str) -> Result<String, String> {
    match value.chars().find(|c| matches!(c, '"' | '%')) {
        Some(bad) => Err(format!(
            "{value} holds {bad:?}, which cmd.exe reads as its own inside double quotes and a hook of agy's cannot be given"
        )),
        None => Ok(format!("\"{value}\"")),
    }
}

/// [`cf_hook`] for a harness whose hooks `cmd.exe` runs (agy's, on Windows).
pub(crate) fn cf_hook_cmd(pane_cf: &str, hook: &str, args: &[&str]) -> Result<String, String> {
    let mut command = format!("{} hook {hook}", cmd_quote(pane_cf)?);
    for arg in args {
        command.push(' ');
        command.push_str(&cmd_quote(arg)?);
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shell_word_is_quoted_with_each_quote_of_its_own_closed_around() {
        assert_eq!(quote("/a b/cf"), "'/a b/cf'");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("''"), r"''\'''\'''");
        assert_eq!(quote(""), "''");
    }

    #[test]
    fn a_hook_is_run_by_the_whole_path_of_the_cf_and_each_argument_is_one_word() {
        assert_eq!(
            cf_hook(
                "/Applications/ConsensFlow.app/Contents/Resources/cli/bin/cf",
                "claude",
                &[]
            ),
            "'/Applications/ConsensFlow.app/Contents/Resources/cli/bin/cf' hook claude"
        );
        assert_eq!(
            cf_hook("/a b/cf", "muse-session", &["/r o/le.md", "it's"]),
            r"'/a b/cf' hook muse-session '/r o/le.md' 'it'\''s'"
        );
    }
}
