//! The cases of agy's failed, cut, interrupted and long turns, each a task of the one agy member:
//! most on the model endpoint of the run's own, two on agy's own model. Each is held to the one
//! rule: no task is left working with nothing running and no note. What agy did is in the
//! timeline.

use std::path::Path;
use std::time::{Duration, Instant};

use cf_e2e::live::members::{stand_in_chief, Members, Plan};
use cf_e2e::live::report::Check;
use cf_e2e::live::{text, Log};
use cf_e2e::{Error, Result};
use serde_json::Value;

use super::endpoint::{self, Endpoint};
use super::watch::{Timeline, Watch};

/// The member's id in the roster.
const MEMBER: &str = "agy-member";

/// How long a case's waits are.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// A task that reads working, with nothing new from agy or the endpoint for this long, is
    /// working with nothing running: longer than any wait between two of agy's retries.
    pub quiet: Duration,
    /// The longest a case may take.
    pub most: Duration,
    /// The longest agy takes to send its first request for a case.
    pub first_request: Duration,
}

/// One case: its name, its marker, and what is done to the endpoint and the window around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    /// Item 4: refused twice by the endpoint (503, then a cut), then answered.
    Flaky,
    /// Item 6, forced: a turn whose last model step has no words, after a tool call.
    NoWords,
    /// Item 5: a line typed while the turn is at work.
    Typed,
    /// Item 2: nothing listens after one tool call.
    RefusedAfterTool,
    /// Item 3: every answer cut mid-stream.
    Cut,
    /// Item 1: nothing listens from the turn's first call, until the task is over.
    Refused,
    /// Items 5 and 6, on agy's own model: a run of several tools, for every step type, with a
    /// line typed while its long command is at work.
    Long,
    /// Item 6, on agy's own model: asked to end on a tool call with no words.
    Silent,
}

const LONG: &str = "This is a test of your tools. Do these one at a time, each with the tool named, then reply with exactly one line: LONG_DONE
1. Run `pwd` in your shell.
2. Run `printf 'hello\\n' > notes.txt` in your shell.
3. Read notes.txt with your file viewing tool.
4. Change the word hello to goodbye in notes.txt with your file editing tool.
5. List this folder with your directory listing tool.
6. Search this folder for goodbye with your text search tool.
7. Run `sleep 15; echo end` in your shell and wait for it to end.";

const SILENT: &str = "This is a test. Run exactly `echo bye` in your shell. Then end your turn at once and write nothing after it: no words and no summary.";

impl Case {
    /// The cases on the endpoint of the run's own, in the order they are run.
    pub const ENDPOINT: [Self; 6] = [
        Self::Flaky,
        Self::NoWords,
        Self::Typed,
        Self::RefusedAfterTool,
        Self::Cut,
        Self::Refused,
    ];

    /// The cases on agy's own model.
    pub const MODEL: [Self; 2] = [Self::Long, Self::Silent];

    fn brief(self) -> String {
        match self {
            Self::Long => LONG.to_owned(),
            Self::Silent => SILENT.to_owned(),
            _ => format!(
                "{} This is a test. Reply with exactly: AGY_OK",
                self.marker()
            ),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Flaky => "flaky",
            Self::NoWords => "nowords",
            Self::Typed => "typed",
            Self::RefusedAfterTool => "refused-after-tool",
            Self::Cut => "cut",
            Self::Refused => "refused",
            Self::Long => "long",
            Self::Silent => "silent",
        }
    }

    fn marker(self) -> &'static str {
        match self {
            Self::Flaky => endpoint::FLAKY,
            Self::NoWords => endpoint::NO_WORDS,
            Self::Typed => endpoint::TYPED,
            Self::RefusedAfterTool => endpoint::REFUSE_TOOL,
            Self::Cut => endpoint::CUT,
            Self::Refused => endpoint::REFUSE,
            Self::Long | Self::Silent => "",
        }
    }

    /// Whether the endpoint is healed once the task is first held, so that main's own try ends
    /// it: not for the case that sees the task through to its failure.
    fn heals_when_held(self) -> bool {
        matches!(self, Self::RefusedAfterTool | Self::Cut)
    }
}

/// The task is over, and nothing more will come of it.
fn over(state: &str) -> bool {
    matches!(state, "done" | "accepted" | "failed" | "cancelled")
}

/// What the chief and the human were told of the task.
fn notes(members: &Members, number: i64) -> Result<Vec<String>> {
    let chief = members.chief().to_owned();
    let tag = format!("T-{number}");
    let mut notes = Vec::new();
    for inbox in [Some(chief.as_str()), None] {
        for message in members.inbox(inbox)? {
            let body = text(&message["body"]);
            if body.contains(&tag) || message["task"].as_i64() == Some(number) {
                notes.push(body);
            }
        }
    }
    notes.dedup();
    Ok(notes)
}

/// `text` with every word that is an account's address taken out: agy's header shows it.
pub fn masked(text: &str) -> String {
    text.split_inclusive(|each: char| each.is_whitespace() || matches!(each, '"' | '(' | ')'))
        .map(|word| {
            let address = word
                .split_once('@')
                .is_some_and(|(name, host)| !name.is_empty() && host.contains('.'));
            if address {
                let end = word
                    .char_indices()
                    .last()
                    .filter(|(_, last)| last.is_whitespace() || matches!(last, '"' | '(' | ')'));
                format!("<account>{}", end.map_or("", |(at, _)| &word[at..]))
            } else {
                word.to_owned()
            }
        })
        .collect()
}

fn snapshot(members: &Members) -> String {
    match members.window_of(MEMBER) {
        Ok(Some(window)) => members.snapshot(&window.pane, 40).map_or_else(
            || "the host did not answer".to_owned(),
            |said| masked(&said.to_string()),
        ),
        Ok(None) => "the member has no window".to_owned(),
        Err(why) => why.to_string(),
    }
}

/// Types a line into the member's window as the human does, and Enter after it.
fn type_a_line(members: &Members, timeline: &Timeline) -> Result<()> {
    let window = members
        .window_of(MEMBER)?
        .ok_or_else(|| Error::Daemon("the member has no window to type in".to_owned()))?;
    timeline.note("screen", &format!("before typing: {}", snapshot(members)));
    members.press(&window.pane, b"Also reply with the word TYPED_LINE.")?;
    std::thread::sleep(Duration::from_millis(700));
    members.press(&window.pane, b"\r")?;
    timeline.note("board", "typed a line and Enter");
    std::thread::sleep(Duration::from_secs(2));
    timeline.note("screen", &format!("after typing: {}", snapshot(members)));
    Ok(())
}

fn one(
    log: &Log,
    members: &Members,
    endpoint: Option<&Endpoint>,
    timeline: &Timeline,
    case: Case,
    pace: Pace,
    checks: &mut Vec<Check>,
) -> Result<()> {
    let mark = timeline.mark();
    timeline.note("case", case.name());
    if let Some(endpoint) = endpoint {
        endpoint.arm();
        if case == Case::Refused {
            endpoint.refuse_after_next();
        }
    }
    let asked = || endpoint.map_or(0, |endpoint| endpoint.requests(case.marker()));
    let number = members.give(MEMBER, &case.brief())?;
    log.say(format!("{}: T-{number} given", case.name()));
    let began = Instant::now();
    let mut state = String::new();
    let mut told = 0;
    let mut news = (0, Instant::now());
    let mut typed = false;
    let mut healed = false;
    let mut first_hold = None;
    let (ended, quiet) = loop {
        std::thread::sleep(Duration::from_millis(500));
        let now = text(&members.task(number)?["state"]);
        if now != state {
            timeline.note("board", &format!("T-{number}: {state:?} -> {now:?}"));
            // Left working, for a hold or for an end.
            if state == "working" && first_hold.is_none() {
                first_hold = Some(began.elapsed());
                timeline.note(
                    "screen",
                    &format!("as it left working: {}", snapshot(members)),
                );
                if let Some(endpoint) = endpoint {
                    if case.heals_when_held() && !over(&now) {
                        endpoint.heal();
                        healed = true;
                    }
                }
            }
            state = now;
            news.1 = Instant::now();
        }
        let said = notes(members, number)?;
        for note in said.iter().skip(told) {
            timeline.note("board", &format!("note: {note}"));
            news.1 = Instant::now();
        }
        told = told.max(said.len());
        // On agy's own model the line is typed while the run's long command is at work.
        let sleeping = case == Case::Long
            && timeline
                .since(mark, "transcript")
                .iter()
                .any(|line| line["said"]["tool_calls"].to_string().contains("sleep 15"));
        if !typed && (sleeping || (case == Case::Typed && asked() > 0)) {
            std::thread::sleep(Duration::from_secs(3));
            type_a_line(members, timeline)?;
            typed = true;
        }
        let agy =
            timeline.since(mark, "hook").len() + timeline.since(mark, "transcript").len() + asked();
        if agy != news.0 {
            news = (agy, Instant::now());
        }
        // A refused request reaches no endpoint, so the refused case counts agy's rows alone.
        if endpoint.is_some()
            && case != Case::Refused
            && asked() == 0
            && (over(&state) || began.elapsed() > pace.first_request)
        {
            // agy asks something other than this endpoint: stop before it spends a quota.
            return Err(Error::Daemon(format!(
                "{}: T-{number} {state:?} after {} s, and agy sent the endpoint no request",
                case.name(),
                began.elapsed().as_secs()
            )));
        }
        if over(&state) {
            // What follows an end (a late Stop, a note) is kept too.
            std::thread::sleep(Duration::from_secs(3));
            break (true, false);
        }
        if state == "working" && news.1.elapsed() > pace.quiet {
            break (false, true);
        }
        if began.elapsed() > pace.most {
            break (false, false);
        }
    };
    timeline.note("screen", &format!("at the end: {}", snapshot(members)));
    let said = notes(members, number)?;
    let thread = members
        .as_chief(["task", "get", &format!("T-{number}")])?
        .stdout;
    timeline.note("board", &thread);
    let silent = quiet && said.is_empty();
    if case == Case::Long {
        checks.push(Check::new(
            case.name(),
            "the task is done with its last line",
            state == "done" && thread.contains("LONG_DONE"),
            format!("T-{number} {state:?}"),
        ));
    }
    checks.push(Check::new(
        case.name(),
        "the task is not left working with nothing running and no note",
        !silent && (ended || quiet),
        format!(
            "T-{number} {state:?} after {} s{}{}{}; first left working at {:?}; {} note(s): {}",
            began.elapsed().as_secs(),
            if quiet { ", nothing new from agy" } else { "" },
            if healed { ", endpoint healed" } else { "" },
            if typed { ", a line typed" } else { "" },
            first_hold.map(|after| after.as_secs()),
            said.len(),
            said.join(" | ")
        ),
    ));
    if !ended {
        let cancelled = members.as_chief(["task", "cancel", &format!("T-{number}")])?;
        timeline.note("board", &format!("cancelled: {cancelled}"));
    }
    Ok(())
}

/// Every file below `folder`, by its path from it.
fn files_below(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in std::fs::read_dir(&next).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else if let Ok(relative) = path.strip_prefix(folder) {
                found.push(relative.display().to_string());
            }
        }
    }
    found.sort();
    found
}

/// What the project's folder and each window's role folder hold as the rig ends: what a window
/// wrote outside its project would be there.
pub fn keep_files(members: &Members, timeline: &Timeline) {
    let launches = members.rig().home().join("integrations").join("agy");
    timeline.note(
        "files project",
        &format!("{:?}", files_below(members.folder())),
    );
    for launch in std::fs::read_dir(launches).into_iter().flatten().flatten() {
        let name = launch.file_name().to_string_lossy().into_owned();
        timeline.note(
            &format!("files launch {name}"),
            &format!("{:?}", files_below(&launch.path())),
        );
    }
}

/// What a run of cases is made of.
pub struct Setup<'a> {
    /// The agy member's roster row.
    pub member: Value,
    /// The model the endpoint lists, where the cases are on an endpoint of the run's own: none
    /// for the cases on agy's own model.
    pub endpoint_model: Option<&'a str>,
    /// The stand-in agent's program.
    pub stand_in: &'a Path,
    pub pace: Pace,
    /// Variables the daemon and the windows are given besides the endpoint's.
    pub vars: &'a [(&'a str, &'a str)],
}

/// Runs `cases` in order on one rig of one agy member, and keeps what happened in `timeline`.
pub fn run(
    log: &Log,
    setup: Setup<'_>,
    cases: &[Case],
    timeline: &Timeline,
    checks: &mut Vec<Check>,
) -> Result<()> {
    let endpoint = match setup.endpoint_model {
        Some(_) => Some(
            Endpoint::start(timeline.clone())
                .map_err(|why| Error::Daemon(format!("the endpoint: {why}")))?,
        ),
        None => None,
    };
    let mut plan = Plan::new("agy-cases", stand_in_chief()).with(setup.member);
    if let Some((endpoint, model)) = endpoint.as_ref().zip(setup.endpoint_model) {
        for (name, value) in endpoint.variables(model) {
            plan = plan.with_var(name, value);
        }
    }
    for (name, value) in setup.vars {
        plan = plan.with_var(name, *value);
    }
    let mut members = Members::open(&plan, setup.stand_in, log)?;
    let watch = Watch::start(members.rig().home(), timeline.clone());
    members.add(MEMBER, &[])?;
    let mut ran = Ok(());
    for case in cases {
        ran = one(
            log,
            &members,
            endpoint.as_ref(),
            timeline,
            *case,
            setup.pace,
            checks,
        );
        if ran.is_err() {
            break;
        }
    }
    if ran.is_err() {
        timeline.note("screen", &snapshot(&members));
        timeline.note("log", &members.rig().log());
    }
    keep_files(&members, timeline);
    drop(watch);
    let closed = members.close();
    ran.and(closed)
}
