//! `cf` inside a window the daemon opened: the agents' commands on the
//! board, each a request to the daemon's API as the window's participant,
//! answered in a sentence or, with `--json` anywhere, as the API's JSON.
//! A command written wrong exits 2, one the board refused or could not take
//! exits 1. Every command, and `cf task`'s each, answers `--help` and `-h`
//! with its usage and asks the board nothing: it tells the word from text by
//! what else the command was given (`words::Split::asks_for_help`).

mod brief;
mod cut;
mod feature;
mod lines;
mod task;
mod transcript;
mod usage;
mod words;

use std::ffi::OsString;
use std::io::{self, Read, Write};

use cf_base::time::{Clock, SystemClock};
use cf_board::{Board, BoardError};
use cf_proto::cf_word::CfWord;
use cf_proto::questions::{ASKED_AT, ASKED_THEN_END_THE_TURN};
use serde_json::{json, Map, Value};

use cf_base::js;
use cf_base::role_read::{guide_part, printed_part, role_read_whole};
use lines::{list, message_line, printed_body};
use usage::usage;
use words::{message_id, quoted, require_text, split, task_number, Shape};

/// The flags of `cf note`.
const NOTE: Shape = Shape {
    switches: &["--human"],
    valued: &[brief::FILE],
    ..Shape::TEXT
};

/// The flags of `cf ask`.
const ASK: Shape = Shape {
    valued: &[brief::FILE],
    ..Shape::TEXT
};

/// The flags of `cf ask` whose first word names who is asked, its words from standard input or
/// a file.
const ASK_ADDRESSED: Shape = Shape {
    valued: &[brief::FILE],
    ..Shape::NUMBERED
};

/// The flags of `cf answer`, which names its message first.
const ANSWER: Shape = Shape {
    valued: &[brief::FILE],
    ..Shape::NUMBERED
};

/// The flags of the chief's `cf tell`, which names its task first.
const TELL: Shape = Shape {
    valued: &[brief::FILE],
    ..Shape::NUMBERED
};

/// The flags of a member's `cf tell`, whose words are all its text.
const MEMBER_TELL: Shape = Shape {
    valued: &[brief::FILE],
    ..Shape::TEXT
};

/// The flags of `cf inbox read`, which names its message first.
const INBOX_READ: Shape = Shape {
    valued: &["--part"],
    ..Shape::NUMBERED
};

/// The flags of `cf guide`.
const GUIDE: Shape = Shape {
    valued: &["--part"],
    switches: &[],
    leading: 0,
};

/// The flags of `cf history`.
const HISTORY: Shape = Shape {
    switches: &["--tools"],
    valued: &["--page", "--find"],
    leading: 0,
};

/// Why a command did not do what it was asked.
#[derive(Debug)]
pub enum Failure {
    /// The command was written wrong.
    Usage(String),
    /// The board refused it or could not be reached, or its text could not be read.
    Failed(String),
}

impl From<BoardError> for Failure {
    fn from(cause: BoardError) -> Self {
        Failure::Failed(cause.to_string())
    }
}

/// What a command answers: the API's data for `--json`, a sentence otherwise,
/// and the messages the output carries whole, if it is one that does.
pub struct Said {
    data: Value,
    text: String,
    wrote: Option<Wrote>,
    /// Whether every word of `text` is `cf`'s own (a usage), so that each command it names
    /// is started by the window's `cf` as it is printed. What holds a task's, a message's or
    /// the human's words is not: those are printed as they were written.
    own: bool,
}

/// The messages a command's output carries whole, and how it was read: what
/// `cf` says to the board, once the output is complete, to have them received,
/// if its window reads all of the output (`seen`).
struct Wrote {
    via: &'static str,
    answers: Vec<i64>,
    seen: fn(&str) -> bool,
    /// The part of the role that was printed, and of how many, where it was printed in
    /// parts (`cf_base::role_read::role_parts`). JSON prints it whole, and is said read as
    /// a whole.
    part: Option<(usize, usize)>,
}

impl Said {
    fn new(data: Value, text: String) -> Self {
        Self {
            data,
            text,
            wrote: None,
            own: false,
        }
    }

    /// A usage: `cf`'s own words, in the sentence and in the JSON's `usage`.
    fn usage(text: String) -> Self {
        Self {
            own: true,
            ..Self::new(json!({ "usage": text }), text)
        }
    }

    /// This output as it is printed in the window of `cf`: where it is all `cf`'s own words,
    /// each command it names started by the window's `cf`.
    fn in_words_of(mut self, cf: &CfWord) -> Self {
        if self.own {
            self.text = cf.in_text(&self.text).into_owned();
            if let Some(usage) = self.data.get("usage").and_then(Value::as_str) {
                self.data["usage"] = json!(cf.in_text(usage));
            }
        }
        self
    }

    /// Of an output that carries the whole body of each of `answers` (one that
    /// cuts them, or leaves them out, has none to say): those are the ones it
    /// wrote whole, `via` the way it was read.
    fn having_written(mut self, via: &'static str, answers: Vec<i64>) -> Self {
        self.wrote = Some(Wrote {
            via,
            answers,
            seen: cut::seen_whole,
            part: None,
        });
        self
    }

    /// Of an output that carries whole the role the note `id` told its window
    /// in part, or `part` of it (its number, and of how many): it is read whole by the
    /// windows a role goes to by a note up to a bound of its own, past the one every
    /// harness shows (`role_read_whole`).
    fn having_written_a_role(mut self, id: i64, part: Option<(usize, usize)>) -> Self {
        self.wrote = Some(Wrote {
            via: "inbox",
            answers: vec![id],
            seen: role_read_whole,
            part,
        });
        self
    }
}

impl Wrote {
    /// The output is complete: the board is told which messages it carried
    /// whole, and one it says so of is received, as the way it was read
    /// receives it. What the board says back is of no use to a command that has
    /// printed what it was asked to (a daemon of Node's knows no such route): it
    /// is not raised, and a message not acknowledged waits to be pasted, as an
    /// unread one does.
    /// A role printed in parts is said read by the part printed, and of how many, but
    /// where the output was its JSON (`json`), which holds it whole.
    fn acknowledge(&self, board: &Board, json: bool) {
        if self.answers.is_empty() {
            return;
        }
        let said = match self.part.filter(|_| !json) {
            Some((part, parts)) => json!({
                "answers": self.answers, "via": self.via, "part": part, "parts": parts,
            }),
            None => json!({ "answers": self.answers, "via": self.via }),
        };
        let _ = board.post("/api/answers/read", &said);
    }
}

/// What `cf <path…> --help` answers: the usage of that command, and nothing
/// asked of the board.
fn help_of(path: &[&str]) -> Said {
    Said::usage(usage::of(path))
}

/// Runs the command in `given`, its words as the system gave them, against
/// `board`, reading a `-` text from `input`, answering with the API's JSON when
/// `json` asks: the exit code. Only a failure to write `out` or `err` is an
/// error. The answers an output carried whole are acknowledged to the board
/// once all of it is written, and not when it was not: a read is not a
/// receipt. Nor when the output is one that a harness may cut before its model
/// reads it (`cut`): what was printed is measured, the text or the JSON,
/// whichever it was. The words are read as text, what is none replaced; a file
/// a brief is read from is named by its word as it was given (`brief`).
pub fn run(
    given: &[OsString],
    json: bool,
    board: &Board,
    input: &mut dyn Read,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> io::Result<u8> {
    let words: Vec<String> = given
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    match command(&words, given, board, input).map(|said| said.in_words_of(board.cf())) {
        Ok(Said {
            data, text, wrote, ..
        }) => {
            let printed = if json {
                let data = cf_base::json::js_order(data);
                format!("{}\n", serde_json::to_string_pretty(&data)?)
            } else {
                format!("{text}\n")
            };
            out.write_all(printed.as_bytes())?;
            out.flush()?;
            if let Some(wrote) = wrote.filter(|wrote| (wrote.seen)(&printed)) {
                wrote.acknowledge(board, json);
            }
            Ok(0)
        }
        // What `cf` says of a command written wrong, and what the board refused (its own
        // words, the daemon's and the ledger's: `cf task resume T-3 "…"`), start each command
        // they name with the window's `cf`.
        Err(Failure::Usage(message)) => {
            writeln!(err, "cf: {}", board.cf().in_text(&message))?;
            Ok(2)
        }
        Err(Failure::Failed(message)) => {
            writeln!(err, "cf: {}", board.cf().in_text(&message))?;
            Ok(1)
        }
    }
}

/// The command in `words`, which `given` spells as the system gave them.
fn command(
    words: &[String],
    given: &[OsString],
    board: &Board,
    input: &mut dyn Read,
) -> Result<Said, Failure> {
    let (verb, rest) = match words.split_first() {
        Some((verb, rest)) => (verb.as_str(), rest),
        None => ("help", words),
    };
    match verb {
        "help" | "--help" | "-h" => Ok(Said::usage(usage().to_string())),
        "task" => task::command(rest, given, board, input),
        "feature" => feature::command(rest, given, board, input),
        "inbox" => inbox(rest, board),
        "note" => note(rest, given, board, input),
        "ask" => ask(rest, given, board, input),
        "tell" => tell(rest, given, board, input),
        "answer" => answer(rest, given, board, input),
        "staff" => staff(rest, board),
        "history" => history(rest, board),
        "guide" => guide(rest, board),
        "whoami" => whoami(rest, board),
        other => Err(Failure::Usage(format!(
            "unknown command {}: use task, inbox, ask, note, tell, answer, staff, whoami or history",
            quoted(other)
        ))),
    }
}

/// `--part` named a part the message does not have.
fn a_part_there_is_not(word: &str) -> Failure {
    Failure::Usage(format!(
        "--part {} is no part of this message: it takes the number of a part a role is printed in, the first 1, as the line under each part says",
        quoted(word)
    ))
}

/// `cf inbox read m-N` prints a message whole, and so says it wrote it whole
/// when it still waited to be pasted: the board decides what that receives. It
/// says so too of a role that went into its window in part (the board answers
/// `"role": true` of a note that tells its reader a role), once it was
/// delivered: the role is told once the window has read it. A role too long to be read
/// whole in one piece it prints in parts, each within the bound it is read whole at, with
/// the line that says the next part's command (`--part N`, the first by default), and says
/// read the part it printed (T-1513). `cf inbox` lists
/// first lines, cut, and says nothing of what it printed: no preview is a body,
/// and a list does not know which are.
fn inbox(rest: &[String], board: &Board) -> Result<Said, Failure> {
    let reading = rest.first().map(String::as_str) == Some("read");
    let asked = if reading { INBOX_READ } else { Shape::TEXT };
    let words = if reading {
        rest.get(1..).unwrap_or_default()
    } else {
        rest
    };
    let split = split(words, asked);
    if split.asks_for_help() {
        return Ok(help_of(&["inbox"]));
    }
    if reading {
        let id = message_id(rest.get(1).map(String::as_str))?;
        let part = match split.value("--part")? {
            None => 1,
            Some(word) => word
                .parse::<usize>()
                .ok()
                .filter(|&part| part > 0)
                .ok_or_else(|| a_part_there_is_not(word))?,
        };
        let path = format!("/api/inbox/{id}");
        let mut answer = board.get(&path)?;
        let role = answer.value().get("role") == Some(&Value::Bool(true));
        let message = answer.take("message")?;
        let line = message_line(&message);
        let body = if role {
            js::text(message.get("body")).into_owned()
        } else {
            printed_body(&message, board.cf())
        };
        // A role is printed in the parts it is read whole in; any other message, and a role
        // that is read whole in one, in one piece, as it always was.
        let (text, parts) = if role {
            printed_part(&line, &body, part, board.cf().as_str(), id as i64)
                .ok_or_else(|| a_part_there_is_not(&part.to_string()))?
        } else if part == 1 && is_fact(&message) && reads_as_recipient(board, &message)? {
            // A question of fact says what it is under its words, as its paste does.
            let from = format!("@{}", js::text(message.get("sender")));
            let id = message
                .get("id")
                .and_then(Value::as_i64)
                .unwrap_or_default();
            let footer = cf_proto::questions::fact_footer(&from, id, board.cf().as_str());
            (format!("{line}\n\n{body}{footer}"), 1)
        } else if part == 1 {
            (format!("{line}\n\n{body}"), 1)
        } else {
            return Err(a_part_there_is_not(&part.to_string()));
        };
        // A role is said read by its own bound and as the part it is in every state its
        // note is still to be read in: back in the queue, on its way or delivered. The board
        // logs every part printed and tells the role once the conversation printed them all
        // and its paste went in, so a part printed before the note is delivered counts too.
        // A role read already is as any message.
        let unread = matches!(
            message.get("state").and_then(Value::as_str),
            Some("queued" | "delivering" | "delivered")
        );
        let told = message
            .get("id")
            .and_then(Value::as_i64)
            .filter(|_| role && unread);
        let waiting = lines::waiting_message(&message);
        let said = Said::new(message, text);
        let in_parts = (parts > 1).then_some((part, parts));
        return Ok(match told {
            Some(id) => said.having_written_a_role(id, in_parts),
            None => said.having_written("inbox", waiting),
        });
    }
    let mut answer = board.get("/api/inbox")?;
    let messages = answer.take("messages")?;
    let text = match answer.list(Some(&messages), "messages")? {
        [] => "Your inbox is empty.".to_string(),
        all => all.iter().map(message_line).collect::<Vec<_>>().join("\n"),
    };
    Ok(Said::new(messages, text))
}

fn note(
    rest: &[String],
    given: &[OsString],
    board: &Board,
    input: &mut dyn Read,
) -> Result<Said, Failure> {
    let words = split(rest, NOTE);
    if words.asks_for_help() {
        return Ok(help_of(&["note"]));
    }
    let human = words.on("--human");
    if !human {
        board.require_writes()?;
        if !caller_is_chief(board)? {
            return Err(Failure::Usage("members use cf tell \"…\"".into()));
        }
    }
    let what = require_text(
        brief::brief_of(&words, given, input)?,
        "cf note \"what to know\"",
    )?;
    send_note(board, what, human)
}

/// A note takes the daemon's existing route, which chooses its recipient and task.
fn send_note(board: &Board, what: String, human: bool) -> Result<Said, Failure> {
    let mut body = body_of(what);
    if human {
        body.insert("to".into(), "human".into());
    }
    let message = posted(board, "/api/notes", body)?;
    let text = format!(
        "m-{} noted to @{}; nothing waits on it.",
        js::text(message.get("id")),
        js::text(message.get("recipient"))
    );
    Ok(Said::new(message, text))
}

/// The daemon identifies the bearer token's participant, not an environment hint.
fn caller_seat(board: &Board) -> Result<cf_proto::seat::Seat, Failure> {
    let answer = board.get("/api/whoami")?;
    let role = answer
        .part("participant")?
        .get("role")
        .and_then(Value::as_str)
        .ok_or_else(|| answer.lacks("participant.role"))?;
    match cf_proto::seat::Seat::parse(role) {
        Some(seat) if seat.coordinates() || seat.is_member() => Ok(seat),
        _ => Err(answer.lacks("known participant.role").into()),
    }
}

fn caller_is_chief(board: &Board) -> Result<bool, Failure> {
    Ok(caller_seat(board)?.coordinates())
}

fn ask(
    rest: &[String],
    given: &[OsString],
    board: &Board,
    input: &mut dyn Read,
) -> Result<Said, Failure> {
    // The asking begins here: the board places the question by this moment.
    let asked_at = SystemClock.now_ms();
    let words = split(rest, ASK);
    if words.asks_for_help() {
        return Ok(help_of(&["ask"]));
    }
    // Nobody asks the human on the board: the chief asks them in its terminal.
    if rest.iter().any(|word| word == "--human") {
        return Err(Failure::Usage(
            "the human is not asked with cf ask: the chief asks them in its own terminal".into(),
        ));
    }
    // A name or a task first, and the words from standard input or a file: the name goes apart
    // from the words, for the board reads no file for one. Words written out go as they are,
    // a name among them, and the board reads a coordinator's first word (a member's never).
    let addressed = addressed_by(rest);
    let question = match &addressed {
        Some((_, rest)) => brief::brief_of(rest, given, input)?,
        None => brief::brief_of(&words, given, input)?,
    };
    let question = require_text(question, "cf ask \"your question\"")?;
    let mut body = body_of(question);
    body.insert(ASKED_AT.into(), asked_at.into());
    if let Some((to, _)) = addressed {
        body.insert("to".into(), to.into());
    }
    let mut answer = board.post("/api/questions", &Value::Object(body))?;
    let mail = answer
        .value()
        .get("mail")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let message = answer.take("message")?;
    let (id, to) = (
        js::text(message.get("id")),
        js::text(message.get("recipient")),
    );
    let text = match mail.as_deref() {
        // A coordinator's question waits for nothing: its answer is a message to it.
        Some("fact") => format!(
            "m-{id} asked @{to}'s window a question of fact; its answer comes to you as a message, and nothing waits on it."
        ),
        Some(_) => format!(
            "m-{id} asked @{to}; its answer comes to you as a message, and nothing waits on it."
        ),
        None => format!("m-{id} asked @{to}. {ASKED_THEN_END_THE_TURN}"),
    };
    Ok(Said::new(message, text))
}

/// The name (`@lead-1`, `@chief`) or task (`T-31`) the words of `cf ask` begin with, where the
/// words that follow come from standard input (`-`) or a file (`--file`), and the words split
/// with that name apart. None where the words are written out, or a `--` came first.
fn addressed_by(rest: &[String]) -> Option<(String, words::Split)> {
    let words = split(rest, ASK_ADDRESSED);
    let operands = words.operands();
    let first = operands.first().filter(|_| !words.literal())?;
    let task = first
        .strip_prefix("T-")
        .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()));
    if !task && !(first.len() > 1 && first.starts_with('@')) {
        return None;
    }
    let from_a_file = words.given(brief::FILE) && operands.len() == 1;
    let from_input = !words.given(brief::FILE) && operands.len() == 2 && operands[1] == "-";
    let first = first.clone();
    (from_a_file || from_input).then_some((first, words))
}

fn tell(
    rest: &[String],
    given: &[OsString],
    board: &Board,
    input: &mut dyn Read,
) -> Result<Said, Failure> {
    let number = task_number(rest.first().map(String::as_str)).ok();
    let member_words = split(rest, MEMBER_TELL);
    let chief_words = split(rest, TELL);
    if member_words.asks_for_help() || (number.is_some() && chief_words.asks_for_help()) {
        return Ok(help_of(&["tell"]));
    }
    board.require_writes()?;
    let seat = caller_seat(board)?;
    if !seat.coordinates() {
        // A lone "T-3" (or "3") is itself valid text, as it was for a note.
        if number.is_some() && rest.len() > 1 {
            return Err(Failure::Usage(
                "members tell without a task number: cf tell \"…\"".into(),
            ));
        }
        let what = require_text(
            brief::brief_of(&member_words, given, input)?,
            "cf tell \"what to know\"",
        )?;
        return send_note(board, what, false);
    }
    // A coordinator names another coordinator first: a note with no task, to it.
    if let Some(named) = rest
        .first()
        .filter(|word| word.len() > 1 && word.starts_with('@') && !chief_words.literal())
    {
        let what = require_text(
            brief::brief_of(&chief_words, given, input)?,
            &format!("cf tell {named} \"what to know\""),
        )?;
        let mut body = body_of(what);
        body.insert("named".into(), named.as_str().into());
        let message = match board.post("/api/notes", &Value::Object(body)) {
            Ok(mut answer) => answer.take("message")?,
            // A name that is no coordinator's is the command written wrong, in main's words.
            Err(refused) if refused.code() == Some("not-named") => {
                return Err(Failure::Usage(refused.to_string()));
            }
            Err(failed) => return Err(failed.into()),
        };
        let text = format!(
            "m-{} told @{}; nothing waits on it.",
            js::text(message.get("id")),
            js::text(message.get("recipient"))
        );
        return Ok(Said::new(message, text));
    }
    let number = number.ok_or_else(|| {
        let words = if seat.is_chief() {
            "the chief names the task: cf tell T-3 \"…\""
        } else {
            "name the task or who it is for: cf tell T-3 \"…\" · cf tell @chief \"…\""
        };
        Failure::Usage(words.into())
    })?;
    let what = require_text(
        brief::brief_of(&chief_words, given, input)?,
        "cf tell T-<n> \"what to put to its window now\"",
    )?;
    let sent = brief::sent(number, &what);
    let mut answer = board.post(
        &format!("/api/tasks/{number}/tell"),
        &Value::Object(body_of(what)),
    )?;
    // A task still open has no message for the words: they are added to its brief, and the
    // answer holds the task alone.
    if answer.value().get("message").is_none() {
        let task = answer.take("task")?;
        let text = format!(
            "T-{number} is open: no window has it yet, so your words are added to its brief and go, once, to whichever window takes it. Nothing is paused, and nothing waits for an answer.\n{sent}"
        );
        return Ok(Said::new(task, text));
    }
    let message = answer.take("message")?;
    let (id, window) = (
        js::text(message.get("id")),
        js::text(message.get("recipient")),
    );
    // A tell stops nothing: the words are kept for the window, which has not got the task yet
    // (queued), is at work on it, or is paused on it.
    let state = answer.take("task")?;
    let text = match state.get("state").and_then(Value::as_str) {
        Some("working" | "waiting") => format!(
            "T-{number} goes on working; your words go in before its result is taken: m-{id} waits for @{window}'s window. Nothing is paused, and nothing waits for an answer. To stop it and ask: {} task pause T-{number} \"…\".",
            board.cf()
        ),
        Some("paused") => format!(
            "T-{number} is paused: m-{id} waits for @{window}'s window and goes in with its resume."
        ),
        _ => format!(
            "T-{number} is queued: m-{id} waits for @{window}'s window and goes in after its brief. Nothing is paused, and nothing waits for an answer."
        ),
    };
    Ok(Said::new(
        message,
        format!("{text} A pause or finish may withdraw it first and name it.\n{sent}"),
    ))
}

fn answer(
    rest: &[String],
    given: &[OsString],
    board: &Board,
    input: &mut dyn Read,
) -> Result<Said, Failure> {
    let words = split(rest, ANSWER);
    if words.asks_for_help() {
        return Ok(help_of(&["answer"]));
    }
    let id = message_id(rest.first().map(String::as_str))?;
    let mut body = Map::new();
    body.insert("question".into(), id.into());
    body.insert(
        "body".into(),
        require_text(
            brief::brief_of(&words, given, input)?,
            "cf answer m-<id> \"your answer\"",
        )?
        .into(),
    );
    let message = posted(board, "/api/answers", body)?;
    let gated = message.get("state").and_then(Value::as_str) == Some("gated");
    let text = format!(
        "m-{} answered @{}{}",
        js::text(message.get("id")),
        js::text(message.get("recipient")),
        if gated {
            "; the human passes it on first."
        } else {
            "."
        }
    );
    Ok(Said::new(message, text))
}

fn staff(rest: &[String], board: &Board) -> Result<Said, Failure> {
    if split(rest, Shape::TEXT).asks_for_help() {
        return Ok(help_of(&["staff"]));
    }
    let mut answer = board.get("/api/staff")?;
    let leads = answer
        .value()
        .get("leads")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    // The switch is the chief's: a project of leads with no chief has none to say.
    let chiefless = !leads.is_empty() && answer.value().get("chief").is_none_or(Value::is_null);
    let own_hands =
        answer.value().get("ownHands").and_then(Value::as_bool) == Some(true) && !chiefless;
    let slots = slot_lines(
        answer
            .value()
            .get("slots")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice),
    );
    let members = answer.take("members")?;
    let text = match answer.list(Some(&members), "members")? {
        [] => "No members are on this project's staff yet; the human adds them in the app."
            .to_string(),
        all => all
            .iter()
            .filter(|member| member.get("backupOf").is_none_or(Value::is_null))
            .flat_map(|member| {
                let handle = member.get("handle");
                std::iter::once(member).chain(all.iter().filter(move |backup| {
                    backup
                        .get("backupOf")
                        .is_some_and(|owner| !owner.is_null() && Some(owner) == handle)
                }))
            })
            .map(|member| {
                let hold = staff_hold(member);
                let vacation = if member
                    .get("vacationSince")
                    .is_some_and(|value| !value.is_null())
                {
                    " · on Vacation"
                } else {
                    ""
                };
                if let Some(owner) = member.get("backupOf").and_then(Value::as_str) {
                    let tasks = list(member.get("backupTasks"))
                        .iter()
                        .filter_map(Value::as_i64)
                        .map(|number| format!("T-{number}"))
                        .collect::<Vec<_>>();
                    let covering = if tasks.is_empty() {
                        String::new()
                    } else {
                        format!(" · covering {}", tasks.join(", "))
                    };
                    return format!(
                        "  @{} · backup of @{owner} · {} · {}{vacation}{hold}{covering}",
                        js::text(member.get("handle")),
                        js::text(member.get("harnessName")),
                        runs_on(member)
                    );
                }
                // A name that holds the model and effort says no more of them: the member's
                // roles, its tier and its harness follow it. One whose name holds none (a
                // designer on its harness's default, a member that needs an edit) says what
                // it runs on.
                let apart = member.get("nameApart").and_then(Value::as_bool) == Some(true);
                let runs = if apart {
                    format!(" · {}", runs_on(member))
                } else {
                    String::new()
                };
                // An image designer has no tier (a design task has none): the board says null.
                let tier = match member.get("tier") {
                    None | Some(Value::Null) => String::new(),
                    tier => format!(" · {}", js::text(tier)),
                };
                // Each role by its name: the frontend designer and the image designer are
                // never one word (spec new-roles).
                let roles = list(member.get("roles"))
                    .iter()
                    .map(|role| {
                        let id = js::text(Some(role));
                        cf_ledger::roles::name_of(&id).to_owned()
                    })
                    .collect::<Vec<_>>()
                    .join("+");
                format!(
                    "@{}{runs} · {roles}{tier} · {}{vacation}{hold}",
                    js::text(member.get("handle")),
                    js::text(member.get("harnessName"))
                )
            })
            .collect::<Vec<_>>()
            .join("\n"),
    };
    let text = if slots.is_empty() {
        text
    } else {
        format!("{slots}\n{text}")
    };
    let text = if own_hands {
        format!("The chief works with its own hands; work goes on the board only on the person's word.\n{text}")
    } else {
        text
    };
    if leads.is_empty() {
        return Ok(Said::new(members, text));
    }
    // With a lead, the coordinators after the members (leads step 11c): the chief where the
    // project has one, then each lead, each with what it runs on and its own hands, and what
    // each lead leads whole on a line of its own (a role text carries its first 300 characters
    // and sends here for the rest).
    let chief = answer
        .value()
        .get("chief")
        .filter(|chief| !chief.is_null())
        .cloned();
    let rows = chief
        .iter()
        .chain(&leads)
        .map(|coordinator| {
            let own = if coordinator.get("ownHands").and_then(Value::as_bool) == Some(true) {
                "on"
            } else {
                "off"
            };
            let line = format!(
                "@{} · {} · {} · own hands: {own}",
                js::text(coordinator.get("handle")),
                js::text(coordinator.get("harnessName")),
                runs_on(coordinator)
            );
            match coordinator.get("scope") {
                Some(scope) => format!("{line}\n  leads: {}", js::text(Some(scope))),
                None => line,
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut said = json!({ "members": members, "leads": leads });
    if let Some(chief) = chief {
        said["chief"] = chief;
    }
    Ok(Said::new(said, format!("{text}\nCoordinators:\n{rows}")))
}

/// A live hold from the API, using only the closed, validated account-refusal form.
fn staff_hold(member: &Value) -> String {
    let Some(until) = member.get("outUntil").and_then(Value::as_str) else {
        return String::new();
    };
    let words = match member.get("outKind").and_then(Value::as_str) {
        Some("account") => {
            let form = member.get("outForm").and_then(|form| {
                cf_proto::hold::HoldForm::checked(
                    form.get("kind")?.as_str()?,
                    form.get("status").and_then(Value::as_u64),
                    form.get("code").and_then(Value::as_str),
                )
            });
            match form {
                Some(form) => format!("account unavailable ({})", form.words()),
                None => "account unavailable".to_owned(),
            }
        }
        Some("moved") => "model moved; needs attention".to_owned(),
        Some("busy") => format!("model busy until {until}"),
        _ => format!("out of quota until {until}"),
    };
    format!(" · {words}")
}

/// The slots, one line a role: each tier shows its holder, `empty`, or every holder with the
/// rule where the update left several in one slot (`architecture/staff-slots.md`, section 3).
fn slot_lines(slots: &[Value]) -> String {
    let mut roles: Vec<(String, Vec<String>)> = Vec::new();
    let mut overflow = Vec::new();
    for slot in slots {
        let role = js::text(slot.get("role")).into_owned();
        let holders: Vec<String> = list(slot.get("holders"))
            .iter()
            .map(|handle| format!("@{}", js::text(Some(handle))))
            .collect();
        let name = cf_ledger::roles::name_of(&role).to_owned();
        let tier = slot.get("tier").and_then(Value::as_str);
        let shown = match holders.as_slice() {
            [] => "empty".to_owned(),
            [one] => one.clone(),
            many => many.join(" + "),
        };
        if holders.len() > 1 {
            let count = [
                "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
            ]
            .get(holders.len())
            .map_or_else(|| holders.len().to_string(), |word| (*word).to_owned());
            let which = tier.map_or_else(
                || format!("The {name} slot"),
                |tier| format!("The {tier} {name} slot"),
            );
            let together = match holders.as_slice() {
                [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
                [] => String::new(),
            };
            overflow.push(if tier.is_some() {
                format!(
                    "  {which} holds {count} members, {together}: a role and tier holds one. Edit all but one to another tier, or remove the {name} role from them; removing a member cancels the tasks it holds. All take work until then."
                )
            } else {
                format!(
                    "  {which} holds {count} members, {together}: a project has one image designer. Remove all but one; removing a member cancels the tasks it holds. All take work until then."
                )
            });
        }
        let piece = match tier {
            Some(tier) => format!("{tier}: {shown}"),
            None => shown,
        };
        match roles.last_mut() {
            Some((last, pieces)) if *last == name => pieces.push(piece),
            _ => roles.push((name, vec![piece])),
        }
    }
    if roles.is_empty() {
        return String::new();
    }
    let mut lines: Vec<String> = roles
        .iter()
        .map(|(name, pieces)| format!("  {name}: {}", pieces.join(" · ")))
        .collect();
    lines.extend(overflow);
    lines.join("\n")
}

/// What a member of `cf staff` runs on where its name does not say it (spec harness-models,
/// HMD-12): its model as its harness's list names it, its id, and its effort
/// (`gpt-6-astra · high`), or its harness's default model, or that it needs an edit.
fn runs_on(member: &Value) -> String {
    let mut shown = js::text(member.get("modelName")).into_owned();
    if let Some(effort) = member.get("effort").and_then(Value::as_str) {
        shown = format!("{shown} · {effort}");
    }
    shown
}

fn history(rest: &[String], board: &Board) -> Result<Said, Failure> {
    let words = split(rest, HISTORY);
    if words.asks_for_help() {
        return Ok(help_of(&["history"]));
    }
    let mut query = form_urlencoded::Serializer::new(String::new());
    if let Some(page) = words.value("--page")? {
        query.append_pair("page", page);
    }
    if let Some(find) = words.value("--find")? {
        query.append_pair("find", find);
    }
    if words.on("--tools") {
        query.append_pair("tools", "1");
    }
    // The page says the commands it names (`Older: cf history --page 2`) started by the
    // window's `cf`, which its length is made with.
    if board.cf().as_str() != "cf" {
        query.append_pair("cf", board.cf().as_str());
    }
    let query = query.finish();
    let path = if query.is_empty() {
        "/api/history".to_string()
    } else {
        format!("/api/history?{query}")
    };
    let page = board.get(&path)?.into_value();
    let text = js::text(page.get("text")).into_owned();
    Ok(Said::new(page, text))
}

/// `cf guide`: the board's guide, which a chief that does the work with its own hands reads
/// before its first board command. It prints in parts, each within what every harness shows
/// whole, with the command for the next under it (`--part N`, the first by default).
fn guide(rest: &[String], board: &Board) -> Result<Said, Failure> {
    let words = split(rest, GUIDE);
    if words.asks_for_help() {
        return Ok(help_of(&["guide"]));
    }
    let part = match words.value("--part")? {
        None => 1,
        Some(word) => word
            .parse::<usize>()
            .ok()
            .filter(|&part| part > 0)
            .ok_or_else(|| a_guide_part_there_is_not(word))?,
    };
    let answer = board.get("/api/guide")?.into_value();
    let guide = js::text(answer.get("text")).into_owned();
    let (text, _) = guide_part(&guide, part, board.cf().as_str())
        .ok_or_else(|| a_guide_part_there_is_not(&part.to_string()))?;
    Ok(Said::new(json!({ "text": &text }), text))
}

/// `--part` named a part the guide does not have.
fn a_guide_part_there_is_not(word: &str) -> Failure {
    Failure::Usage(format!(
        "--part {} is no part of the guide: it takes the number of a part, the first 1, as the line under each part says",
        quoted(word)
    ))
}

fn whoami(rest: &[String], board: &Board) -> Result<Said, Failure> {
    if split(rest, Shape::TEXT).asks_for_help() {
        return Ok(help_of(&["whoami"]));
    }
    let answer = board.get("/api/whoami")?;
    let me = answer.value();
    let participant = me.get("participant");
    let task = match me.get("task") {
        Some(Value::Null) => String::new(),
        Some(task) => {
            format!(
                ", on T-{}: {}",
                js::text(task.get("number")),
                js::text(task.get("title"))
            )
        }
        None => return Err(answer.lacks("task").into()),
    };
    // A window in a copy is told the copy beside the project's folder; one in the project's
    // folder reads as before.
    let copy = match me.get("copy") {
        Some(copy) => format!(
            "; working in {} on branch {}, a copy of the project's folder {}",
            js::text(copy.get("folder")),
            js::text(copy.get("branch")),
            js::text(me.get("project").and_then(|it| it.get("directory"))),
        ),
        None => String::new(),
    };
    let mut text = format!(
        "@{} ({}) in project {}{task}{copy}",
        js::text(participant.and_then(|it| it.get("handle"))),
        js::text(participant.and_then(|it| it.get("role"))),
        js::text(me.get("project").and_then(|it| it.get("name"))),
    );
    // A lead is told what it leads, whole, and its own hands (leads step 11c).
    if let Some(lead) = participant.and_then(|it| it.get("lead")) {
        let own = if lead.get("ownHands").and_then(Value::as_bool) == Some(true) {
            "on"
        } else {
            "off"
        };
        text = format!(
            "{text}\nYou lead: {}\nOwn hands: {own}",
            js::text(lead.get("scope"))
        );
    }
    Ok(Said::new(answer.into_value(), text))
}

/// The text a command was given, or standard input when it is `-`: a brief
/// in a quoted heredoc (`cf task add --tier standard - <<'BRIEF'`) reaches
/// the board as written, where the shell would run the backticks and `$( )`
/// of a double-quoted one. The final line ending is the heredoc's, not the text's: a `\n`,
/// or the `\r\n` that PowerShell and `type` end what they pipe with.
/// The commands that give a window work take a file as well (`brief`). The bytes are decoded as
/// `brief::words_of` says, for a file and for standard input alike.
fn text_of(text: String, input: &mut dyn Read) -> Result<String, Failure> {
    if text != "-" {
        return Ok(text);
    }
    let mut bytes = Vec::new();
    input
        .read_to_end(&mut bytes)
        .map_err(|cause| Failure::Failed(format!("cannot read standard input ({cause})")))?;
    brief::words_of(&bytes)
        .map_err(|why| Failure::Failed(format!("cannot read standard input: {why}")))
}

/// Whether the caller is the one `message` is put to: only its recipient is told how to answer
/// it, not the asker reading what it sent.
fn reads_as_recipient(board: &Board, message: &Value) -> Result<bool, Failure> {
    let me = board.get("/api/whoami")?;
    let handle = me
        .value()
        .get("participant")
        .and_then(|participant| participant.get("handle"))
        .and_then(Value::as_str);
    Ok(handle.is_some() && handle == message.get("recipient").and_then(Value::as_str))
}

/// Whether `message`, as the board gives it, is a question of fact to a member's window: a plain
/// question with no task, to a member (`MessageView::is_fact`).
fn is_fact(message: &Value) -> bool {
    message.get("kind").and_then(Value::as_str) == Some("question")
        && message.get("taskNumber").is_none_or(Value::is_null)
        && message.get("urgent") != Some(&Value::Bool(true))
        && message
            .get("recipientRole")
            .and_then(Value::as_str)
            .is_some_and(|role| cf_proto::seat::Seat::of(role).is_member())
}

/// `{ body }`, the request most commands send.
fn body_of(text: String) -> Map<String, Value> {
    let mut body = Map::new();
    body.insert("body".into(), text.into());
    body
}

/// POSTs `body` to `path`: the message the API answers with.
fn posted(board: &Board, path: &str, body: Map<String, Value>) -> Result<Value, Failure> {
    Ok(board.post(path, &Value::Object(body))?.take("message")?)
}

#[cfg(test)]
mod tests;
