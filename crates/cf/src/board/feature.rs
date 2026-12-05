//! `cf feature …`: a coordinator's feature, opened, its decisions noted, looked at and landed.

use std::ffi::OsString;
use std::io::Read;

use cf_base::js;
use cf_board::Board;
use cf_proto::carried::carried_line;
use serde_json::{json, Map, Value};

use super::brief;
use super::lines::copy_words;
use super::words::{require_text, split, task_number, Shape};
use super::{Failure, Said};

/// How the two commands are written.
const USAGE: &str = r#"cf feature open "what the person asked for" [--title "…"]  a feature of your own, on the board with its brief
cf feature decide T-9 "…"  note a decision that changes it, on its thread
cf feature look T-9  what landing it would bring onto the project's branch as it is now
cf feature land T-9  land exactly what you looked at, by a fast-forward of the project's branch
cf feature check T-9 [<commit>] --passed|--failed "what was checked" [--by T-31] [--file path]
(a brief or a decision may come from a file: --file brief.md, or - for standard input)"#;

const OPEN: Shape = Shape {
    valued: &[brief::FILE, "--title"],
    ..Shape::TEXT
};

const DECIDE: Shape = Shape {
    valued: &[brief::FILE],
    ..Shape::TEXT
};

pub fn command(
    rest: &[String],
    given: &[OsString],
    board: &Board,
    input: &mut dyn Read,
) -> Result<Said, Failure> {
    let (action, rest) = match rest.split_first() {
        Some((action, rest)) => (Some(action.as_str()), rest),
        None => (None, rest),
    };
    match action {
        Some("open") => open(rest, given, board, input),
        Some("decide") => decide(rest, given, board, input),
        Some("look") => look(rest, board),
        Some("land") => land(rest, board),
        Some("check") => check(rest, given, board, input),
        None | Some("help" | "--help" | "-h") => Ok(Said::usage(USAGE.to_owned())),
        Some(_) => Err(Failure::Usage(USAGE.to_owned())),
    }
}

fn open(
    rest: &[String],
    given: &[OsString],
    board: &Board,
    input: &mut dyn Read,
) -> Result<Said, Failure> {
    let words = split(rest, OPEN);
    if words.asks_for_help() {
        return Ok(Said::usage(USAGE.to_owned()));
    }
    let brief = require_text(brief::brief_of(&words, given, input)?, USAGE)?;
    let mut body = Map::new();
    body.insert("openFeature".into(), true.into());
    if let Some(title) = words.value("--title")? {
        body.insert("title".into(), title.into());
    }
    body.insert("body".into(), brief.clone().into());
    let created = board.post("/api/tasks", &Value::Object(body))?;
    let task = created.part("task")?;
    let number = js::text(task.get("number"));
    let feature = task.get("feature");
    let because = feature
        .and_then(|feature| feature.get("noCopyBecause"))
        .and_then(Value::as_str);
    let copy = match (because, feature.and_then(copy_words)) {
        (Some(because), _) => format!(" It has no branch: {because}."),
        (None, Some(copy)) => {
            format!(" Its {copy}; what is not committed in the project's folder is not in it.")
        }
        (None, None) => String::new(),
    };
    let carried: Vec<String> = created
        .part("carried")
        .ok()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|path| path.as_str().map(str::to_owned))
        .collect();
    let carried = carried_line(&carried).map_or_else(String::new, |line| format!(" {line}"));
    let text = format!(
        "T-{number} is your feature, on the board.{copy}{carried} Give its tasks with --feature T-{number}, note a decision with: {cf} feature decide T-{number} \"…\", and finish it with: {cf} task done T-{number} \"what you did and verified\".\n{sent}",
        cf = board.cf(),
        sent = brief::sent(&number, &brief)
    );
    Ok(Said::new(created.into_value(), text))
}

fn decide(
    rest: &[String],
    given: &[OsString],
    board: &Board,
    input: &mut dyn Read,
) -> Result<Said, Failure> {
    let words = split(
        rest,
        Shape {
            leading: 1,
            ..DECIDE
        },
    );
    if words.asks_for_help() {
        return Ok(Said::usage(USAGE.to_owned()));
    }
    let number = task_number(rest.first().map(String::as_str))?;
    let text = require_text(
        brief::brief_of(&split(&rest[1..], DECIDE), given, input)?,
        USAGE,
    )?;
    let sent = brief::sent(number, &text);
    let mut answer = board.post(
        &format!("/api/tasks/{number}/decide"),
        &json!({ "body": text }),
    )?;
    let message = answer.take("message")?;
    let said = format!(
        "m-{} noted on T-{number}; nobody is sent it and nothing waits.\n{sent}",
        js::text(message.get("id"))
    );
    Ok(Said::new(message, said))
}

/// The feature named by the one word `rest` holds, as `T-9` or `9`.
fn one_feature(rest: &[String]) -> Result<String, Failure> {
    if rest.len() != 1 {
        return Err(Failure::Usage(USAGE.to_owned()));
    }
    Ok(task_number(rest.first().map(String::as_str))?.to_string())
}

fn short(head: &str) -> &str {
    &head[..head.len().min(7)]
}

/// The most files a look names.
const FILES: usize = 50;

fn look(rest: &[String], board: &Board) -> Result<Said, Failure> {
    if rest
        .iter()
        .any(|word| matches!(word.as_str(), "--help" | "-h"))
    {
        return Ok(Said::usage(USAGE.to_owned()));
    }
    let number = one_feature(rest)?;
    let mut answer = board.post(&format!("/api/tasks/{number}/look"), &json!({}))?;
    let look = answer.take("look")?;
    let text = |key: &str| js::text(look.get(key)).into_owned();
    let (head, target, branch) = (text("head"), text("target"), text("branch"));
    let commits = look.get("commits").and_then(Value::as_u64).unwrap_or(0);
    let mut lines = vec![if commits == 0 {
        format!("T-{number} would land nothing: its branch has nothing {branch} does not.")
    } else {
        format!(
            "T-{number} would land {commits} {} on {branch}, from {} to {}, by a fast-forward:",
            if commits == 1 { "commit" } else { "commits" },
            short(&target),
            short(&head)
        )
    }];
    let subjects: Vec<&str> = look
        .get("subjects")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for subject in &subjects {
        lines.push(format!("  {subject}"));
    }
    if commits > subjects.len() as u64 {
        lines.push(format!("  and {} more", commits - subjects.len() as u64));
    }
    let files: Vec<&Value> = look
        .get("files")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .collect();
    if !files.is_empty() {
        let (added, removed) = files.iter().fold((0, 0), |(added, removed), file| {
            (
                added + file.get("added").and_then(Value::as_u64).unwrap_or(0),
                removed + file.get("removed").and_then(Value::as_u64).unwrap_or(0),
            )
        });
        lines.push(format!(
            "{} {} changed, {added} lines added, {removed} removed:",
            files.len(),
            if files.len() == 1 { "file" } else { "files" }
        ));
        for file in files.iter().take(FILES) {
            let path = js::text(file.get("path"));
            match (
                file.get("added").and_then(Value::as_u64),
                file.get("removed").and_then(Value::as_u64),
            ) {
                (Some(added), Some(removed)) => lines.push(format!("  {path} +{added} -{removed}")),
                _ => lines.push(format!("  {path} (binary)")),
            }
        }
        if files.len() > FILES {
            lines.push(format!("  and {} more", files.len() - FILES));
        }
    }
    let unaccepted: Vec<String> = look
        .get("unaccepted")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|task| {
            format!(
                "T-{} ({})",
                js::text(task.get("number")),
                js::text(task.get("state"))
            )
        })
        .collect();
    if !unaccepted.is_empty() {
        lines.push(format!(
            "Not accepted into it yet: {}.",
            unaccepted.join(", ")
        ));
    }
    lines.push(format!(
        "The whole change: git diff {target} {head}, in {}.",
        text("folder")
    ));
    if commits > 0 {
        lines.push(format!(
            "Land exactly this: {} feature land T-{number}",
            board.cf()
        ));
    }
    Ok(Said::new(look, lines.join("\n")))
}

fn land(rest: &[String], board: &Board) -> Result<Said, Failure> {
    if rest
        .iter()
        .any(|word| matches!(word.as_str(), "--help" | "-h"))
    {
        return Ok(Said::usage(USAGE.to_owned()));
    }
    let number = one_feature(rest)?;
    let answer = board.post(&format!("/api/tasks/{number}/land"), &json!({}))?;
    let value = answer.into_value();
    if let Some(held) = value.get("held") {
        let text = format!(
            "T-{number}'s landing waits for the person's approval (m-{}): it lands when they approve it, if neither branch moved since your look.",
            js::text(held.get("id"))
        );
        return Ok(Said::new(value.clone(), text));
    }
    let landed = value.get("landed").cloned().unwrap_or(Value::Null);
    let text = format!(
        "T-{number} landed: {} is at {} now, from {}.",
        js::text(landed.get("branch")),
        short(&js::text(landed.get("head"))),
        short(&js::text(landed.get("targetWas")))
    );
    Ok(Said::new(value, text))
}

#[derive(Debug, PartialEq)]
struct CheckArgs {
    number: u64,
    commit: Option<String>,
    passed: bool,
    words: String,
    by_task: Option<u64>,
}

fn check_args(
    rest: &[String],
    given: &[OsString],
    input: &mut dyn Read,
) -> Result<CheckArgs, Failure> {
    let shape = Shape {
        switches: &["--passed", "--failed"],
        valued: &["--by", brief::FILE],
        leading: 1,
    };
    let delimiter = rest.iter().position(|word| word == "--");
    let before_literal = delimiter.map_or(rest, |at| &rest[..at]);
    let parsed = split(before_literal, shape);
    if parsed.on("--passed") == parsed.on("--failed")
        || rest
            .iter()
            .take_while(|word| word.as_str() != "--")
            .filter(|s| *s == "--passed" || *s == "--failed")
            .count()
            != 1
    {
        return Err(Failure::Usage(USAGE.to_owned()));
    }
    let operands = parsed.operands();
    let number = task_number(operands.first().map(String::as_str))?;
    let has_commit = if parsed.given(brief::FILE) {
        operands.len() == 2
    } else if delimiter.is_some() {
        operands.len() >= 2
    } else {
        operands.len() >= 3
    };
    if parsed.given(brief::FILE) && operands.len() > 2 {
        return Err(Failure::Usage(USAGE.to_owned()));
    }
    let commit = has_commit.then(|| operands[1].clone());
    let parsed = split(
        rest,
        Shape {
            leading: if has_commit { 2 } else { 1 },
            ..shape
        },
    );
    let by_task = if parsed.given("--by") {
        Some(task_number(parsed.value("--by")?)?)
    } else {
        None
    };
    let words = require_text(brief::brief_of(&parsed, given, input)?, USAGE)?;
    Ok(CheckArgs {
        number,
        commit,
        passed: parsed.on("--passed"),
        words,
        by_task,
    })
}

fn check(
    rest: &[String],
    given: &[OsString],
    board: &Board,
    input: &mut dyn Read,
) -> Result<Said, Failure> {
    if matches!(rest, [help] if matches!(help.as_str(), "--help" | "-h")) {
        return Ok(Said::usage(USAGE.to_owned()));
    }
    let check = check_args(rest, given, input)?;
    let mut body = json!({"body": check.words, "passed": check.passed});
    if let Some(commit) = check.commit {
        body["commit"] = json!(commit);
    }
    if let Some(task) = check.by_task {
        body["byTask"] = json!(task);
    }
    let answer = board.post(&format!("/api/tasks/{}/check", check.number), &body)?;
    let value = answer.into_value();
    Ok(Said::new(
        value,
        format!("T-{}: check recorded.", check.number),
    ))
}

#[cfg(test)]
mod check_tests {
    use super::*;

    #[test]
    fn check_words_and_commit_can_surround_the_flags() {
        for (args, commit) in [
            (vec!["T-9", "--passed", "ran tests"], None),
            (
                vec!["T-9", "abc1234", "--passed", "ran tests"],
                Some("abc1234"),
            ),
            (
                vec!["T-9", "--passed", "abc1234", "ran tests"],
                Some("abc1234"),
            ),
        ] {
            let rest: Vec<String> = args.iter().map(|s| (*s).into()).collect();
            let given: Vec<OsString> = args.iter().map(OsString::from).collect();
            let got = check_args(&rest, &given, &mut std::io::empty()).unwrap();
            assert_eq!(got.number, 9);
            assert_eq!(got.commit.as_deref(), commit);
            assert_eq!(got.words, "ran tests");
            assert!(got.passed);
        }
    }

    #[test]
    fn check_flags_after_literal_delimiter_are_words() {
        let args = ["T-9", "--passed", "--", "--failed"];
        let rest: Vec<String> = args.iter().map(|s| (*s).into()).collect();
        let given: Vec<OsString> = args.iter().map(OsString::from).collect();
        let got = check_args(&rest, &given, &mut std::io::empty()).unwrap();
        assert_eq!(got.words, "--failed");
        assert!(got.passed);
    }

    #[test]
    fn check_literal_flags_with_and_without_commit() {
        for (args, commit, passed, words) in [
            (
                vec!["T-9", "deadbeef", "--passed", "--", "--failed"],
                Some("deadbeef"),
                true,
                "--failed",
            ),
            (
                vec!["T-9", "deadbeef", "--failed", "--", "--passed"],
                Some("deadbeef"),
                false,
                "--passed",
            ),
            (
                vec!["T-9", "--passed", "--", "--failed"],
                None,
                true,
                "--failed",
            ),
        ] {
            let rest: Vec<String> = args.iter().map(|s| (*s).into()).collect();
            let given: Vec<OsString> = args.iter().map(OsString::from).collect();
            let got = check_args(&rest, &given, &mut std::io::empty()).unwrap();
            assert_eq!(got.commit.as_deref(), commit);
            assert_eq!(got.passed, passed);
            assert_eq!(got.words, words);
        }
    }

    #[test]
    fn check_reads_a_file_or_stdin_and_refuses_ambiguous_flags() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), "from file\n").unwrap();
        let name = file.path().to_str().unwrap();
        let args = ["T-9", "abc1234", "--failed", "--by", "T-31", "--file", name];
        let rest: Vec<String> = args.iter().map(|s| (*s).into()).collect();
        let given: Vec<OsString> = args.iter().map(OsString::from).collect();
        let got = check_args(&rest, &given, &mut std::io::empty()).unwrap();
        assert_eq!(got.commit.as_deref(), Some("abc1234"));
        assert_eq!(got.words, "from file");
        assert_eq!(got.by_task, Some(31));
        assert!(!got.passed);
        let args = ["T-9", "--passed", "-"];
        let rest: Vec<String> = args.iter().map(|s| (*s).into()).collect();
        let given: Vec<OsString> = args.iter().map(OsString::from).collect();
        let got = check_args(&rest, &given, &mut "from stdin".as_bytes()).unwrap();
        assert_eq!(got.words, "from stdin");
        for args in [
            vec!["T-9", "words"],
            vec!["T-9", "--passed", "--failed", "words"],
            vec!["T-9", "--passed", "--by"],
        ] {
            let rest: Vec<String> = args.iter().map(|s| (*s).into()).collect();
            let given: Vec<OsString> = args.iter().map(OsString::from).collect();
            assert!(check_args(&rest, &given, &mut std::io::empty()).is_err());
        }
    }
}
