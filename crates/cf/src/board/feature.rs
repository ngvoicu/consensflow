//! `cf feature …`: a coordinator's feature, opened and its decisions noted.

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
