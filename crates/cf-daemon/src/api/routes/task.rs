//! One task: `GET /api/tasks/<n>`, its `/transcript`, and the `POST`s that move
//! it (`done`, `accept`, `reopen`, `edit`, `cancel`, `pause`, `resume`, `finish`, `tell`). It
//! reads the task first, so an unknown one is 404 before anything else is
//! asked; and it takes the task as it was then, awaiting the body after: who
//! may do what is decided on the task as it was read, and the ledger decides on
//! it as it is. The number is the digits as the path had them, read as
//! `Number(...)` reads them.
//!
//! A read changes nothing: an answer in the thread that `cf` printed is
//! received when `cf` says it wrote it whole (`POST /api/answers/read`), not
//! when the thread was served. What the human has not passed on is not for an
//! agent to read: the thread leaves out a gated message, and the brief is
//! not given to a caller who did not write it while it waits at the gate,
//! nor its first line, the task's title, which says it waits instead.
//! Who wrote the brief reads it, and the chief reads one no lead wrote (the human's).
//! Nor is what waits for the Resume: while the project is closed, the thread
//! leaves out a message no window was handed yet, and the brief while it is one
//! but for those who wrote it ([`Waits`]). The transcript is read a page at a
//! time and searched as well (`pages`).

mod pages;

use cf_base::js;
use cf_ledger::{LedgerError, Links, MessageView, NewQuestion, TaskEdit, TaskThread, TaskView};
use hyper::Method;
use serde_json::{json, Map, Value};

use super::{Answer, Caller, Context, Failure, Request, TaskAction};
use crate::api::context::{Step, Stepped};
use crate::api::views::{value, MessageSummary, TaskSummary};
use crate::api::waits::{Waits, WAITS};
use cf_engine::LandAnswer;
use pages::Asked;

/// A task in one of these states has a window a `tell` reaches.
const WINDOWED: [&str; 3] = ["working", "waiting", "paused"];

/// A task in this state has no window yet: a `tell` keeps its words for the one
/// coming up.
const QUEUED: &str = "queued";

/// A task in this state is on the board for a window nobody has yet: a `tell` adds
/// its words to the brief the window that takes it is given.
const OPEN: &str = "open";

/// What a task's title says in place of its brief's first line while the brief
/// waits at the human's gate, for a caller who did not write it.
pub const GATED: &str = "(this waits for the human to pass it on)";

/// The most items of a transcript one request may ask for: a page's.
#[allow(clippy::cast_precision_loss)]
const MOST_ITEMS: f64 = pages::PER_PAGE as f64;

/// How many it gives when it is asked for none that is a number.
const DEFAULT_ITEMS: f64 = 10.0;

/// The largest whole number a double holds exactly (`Number.MAX_SAFE_INTEGER`):
/// no task has a number past it, and past it digits are not what JavaScript
/// writes for the number.
const MOST_EXACT: f64 = 9_007_199_254_740_991.0;

pub(super) async fn handle(
    context: &Context,
    caller: &Caller,
    mut request: Request,
    digits: &str,
    action: Option<TaskAction>,
) -> Result<Answer, Failure> {
    let asked = js::number(digits);
    let found = match whole(asked) {
        Some(number) => context.ledger.borrow().task(caller.project.id, number)?,
        None => None,
    };
    let Some(mut task) = found else {
        return Err(Failure::refuse(
            404,
            "unknown-task",
            format!("no task T-{} in this project", js::number_text(asked)),
        ));
    };
    let get = request.method == Method::GET;
    if action.is_none() && get {
        // The thread as far as the human has let it go: a gated message waits
        // unseen, and so does the brief while it is one of them, but for those
        // who wrote it. While the project is closed, so does a message no window
        // was handed yet, and the brief while it is one, but for those who wrote
        // it; so does one the chief's meeting holds, for the chief. A message
        // whose text waits is in the thread as a line that says so, never its
        // text, but for an answer, which `cf` would take for received, and a brief
        // ([`Waits::in_thread`]).
        let waits = Waits::now(context, caller)?;
        let held_back = brief_waits(&task, &waits);
        context.ledger.borrow().visible_feature_messages(
            caller.project.id,
            &caller.participant.handle,
            &mut task,
        )?;
        task.messages = std::mem::take(&mut task.messages)
            .into_iter()
            .filter_map(|message| waits.in_thread(message))
            .collect();
        if let Some(held) = held_back {
            let seen = context.ledger.borrow().sees_brief(
                caller.project.id,
                task.task.number,
                &caller.participant.handle,
            )?;
            if !seen {
                task.task.body.clear();
                task.task.title = held.to_owned();
            }
        }
        let mut shown = value(&task)?;
        if ledger_result_queued(context, caller, task.task.number)? {
            shown["resultQueued"] = json!(true);
        }
        return Ok(Answer::ok(json!({ "task": shown })));
    }
    if action == Some(TaskAction::Transcript) && get {
        return transcript(context, caller, &task, &request);
    }
    let Some(action) = action.filter(|_| request.method == Method::POST) else {
        return Err(Failure::refuse(
            404,
            "unknown-route",
            "no such task command",
        ));
    };
    let body = request.json().await?;
    let words = body.get("body").and_then(Value::as_str);
    let title = asked_title(body.get("title"))?;
    // A window decides only what is its own to decide: said before any work is done, and said
    // again by the write. A caller that may not move the task at all is refused as it was. A
    // decision on a feature is its owner's, which the ledger says.
    if !matches!(
        action,
        TaskAction::Done
            | TaskAction::Decide
            | TaskAction::Look
            | TaskAction::Land
            | TaskAction::Check
    ) && coordinates_or_gave(caller, &task.task.requester)
    {
        context.ledger.borrow().check_decider(
            caller.project.id,
            task.task.number,
            &caller.participant.handle,
            word(action),
        )?;
    }
    match action {
        TaskAction::Done => done(context, caller, &task, words.unwrap_or_default()).await,
        TaskAction::Decide => decide(context, caller, &task, words.unwrap_or_default()),
        TaskAction::Look => step(context, caller, &task, Step::Look).await,
        TaskAction::Land => step(context, caller, &task, Step::Land).await,
        TaskAction::Check => {
            let passed = body.get("passed").and_then(Value::as_bool).ok_or_else(|| {
                Failure::refuse(400, "check-result-needed", "a check needs passed or failed")
            })?;
            let by_task = match body.get("byTask") {
                None | Some(Value::Null) => None,
                Some(Value::Number(number)) => {
                    Some(number.as_i64().filter(|n| *n > 0).ok_or_else(|| {
                        Failure::refuse(400, "not-a-task", "byTask must be a task number")
                    })?)
                }
                _ => {
                    return Err(Failure::refuse(
                        400,
                        "not-a-task",
                        "byTask must be a task number",
                    ))
                }
            };
            let commit = match body.get("commit") {
                None | Some(Value::Null) => None,
                Some(Value::String(commit)) => Some(commit.clone()),
                _ => return Err(Failure::refuse(400, "not-a-commit", "commit must be text")),
            };
            let check = cf_ledger::NewCheck {
                head: String::new(),
                passed,
                words: words.unwrap_or_default().to_owned(),
                by_task,
                recorded_by: caller.participant.handle.clone(),
            };
            let checked =
                (context.checking)(caller.project.id, task.task.number, commit, check).await?;
            (context.kick)();
            Ok(Answer::ok(
                json!({ "task": value(&TaskSummary::from(&checked))? }),
            ))
        }
        _ if !coordinates_or_gave(caller, &task.task.requester) => Err(Failure::refuse(
            403,
            "not-a-coordinator",
            format!(
                "only the chief or @{} may {} T-{}",
                task.task.requester,
                word(action),
                task.task.number
            ),
        )),
        TaskAction::Tell => tell(context, caller, &task, words),
        TaskAction::Pause if words.is_some_and(|words| !words.is_empty()) => {
            pause_with_words(context, caller, &task, words.unwrap_or_default())
        }
        TaskAction::Finish => finish(context, caller, &task).await,
        TaskAction::Edit => edit(context, caller, &task, &body, title.as_deref()),
        TaskAction::Accept
            if context
                .ledger
                .borrow()
                .needs_bring_in(caller.project.id, task.task.number)? =>
        {
            bring_in(
                context,
                caller,
                &task,
                words.unwrap_or_default(),
                title.as_deref(),
            )
            .await
        }
        _ => moved(
            context,
            caller,
            &task,
            action,
            words.unwrap_or_default(),
            title.as_deref(),
        ),
    }
}

/// The title a request gives (`title`, with `edit`, `reopen` or `resume`): the brief's first
/// line otherwise. None when it gives none; a title that is no text, or says nothing, is
/// refused before anything is moved, so a refused title leaves the task as it was.
fn asked_title(given: Option<&Value>) -> Result<Option<String>, Failure> {
    match given {
        None => Ok(None),
        Some(Value::String(title)) => Ok(Some(cf_ledger::model::checked_title(title)?)),
        Some(_) => Err(LedgerError::refused(
            "invalid-text",
            "title must be text, not empty, at most 1000000 characters",
        )
        .into()),
    }
}

/// Whether the task's brief still waits, and what its title says in place of the
/// brief's first line while it does: for the human to pass it on (a task message
/// for the window that has the task is held at the gate, [`GATED`]), or for the
/// Resume (one no window was handed yet, read while the project is closed,
/// [`Waits`] and [`WAITS`]), and none was received by the window. A window that
/// received the brief has it, and a later task message that waits (the words of a
/// resume) does not take it back. The brief is `TaskView.body`, and its first line
/// the title (Calliope's review of the merge, T-408: a window of a closed project
/// read a line of a brief it was never handed in the title): the human and the
/// board read them from the ledger, and so do the chief and whoever gave the task,
/// who wrote it; an agent who did not does not until it has passed.
pub(super) fn brief_waits(task: &TaskThread, waits: &Waits) -> Option<&'static str> {
    let window = task.task.assignee.as_deref()?;
    let mut held = None;
    for message in task
        .messages
        .iter()
        .filter(|message| message.kind == "task" && message.recipient == window)
    {
        match message.state.as_str() {
            "delivered" | "read" => return None,
            "gated" => held = Some(GATED),
            _ if waits.holds(message) => held = held.or(Some(WAITS)),
            _ => {}
        }
    }
    held
}

/// What the task's window did so far, from ConsensFlow's own copy, for whoever
/// gave the task: the last items, or a page of them, searched or not (`pages`).
fn transcript(
    context: &Context,
    caller: &Caller,
    task: &TaskThread,
    request: &Request,
) -> Result<Answer, Failure> {
    if !coordinates_or_gave(caller, &task.task.requester) {
        return Err(Failure::refuse(
            403,
            "not-a-coordinator",
            format!(
                "only the chief or @{} may read what T-{}'s window did",
                task.task.requester, task.task.number
            ),
        ));
    }
    let (project, number) = (caller.project.id, task.task.number);
    // What a coordinator's own window did is that coordinator's alone.
    context
        .ledger
        .borrow()
        .check_reader(project, number, &caller.participant.handle)?;
    if let Some(asked) = Asked::of(request.param("page"), request.param("find")) {
        let whole = context.ledger.borrow().transcript(project, number, None)?;
        return Ok(Answer::ok(asked.answer(whole)?));
    }
    let last = items_of(request.param("last"));
    let transcript = context
        .ledger
        .borrow()
        .transcript(project, number, Some(last))?;
    Ok(Answer::ok(value(&transcript)?))
}

/// `Math.min(50, Math.max(1, Number(last) || 10))`: how many items were asked
/// for. None, or what is no number or is 0, is ten. A fraction is read as
/// `rows.slice(rows.length - last)` read it: the ledger counts from the
/// whole item before it, so it gives the next whole number of items.
fn items_of(asked: Option<&str>) -> usize {
    let number = asked.map_or(0.0, js::number);
    let number = if number.is_nan() || number == 0.0 {
        DEFAULT_ITEMS
    } else {
        number
    };
    // Between 1 and 50, and whole: the cast loses nothing.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    return number.clamp(1.0, MOST_ITEMS).ceil() as usize;
}

/// `POST /api/tasks/<n>/decide`: a decision of the feature's owner, a line of its thread
/// that is delivered to nobody.
fn decide(
    context: &Context,
    caller: &Caller,
    task: &TaskThread,
    words: &str,
) -> Result<Answer, Failure> {
    let noted = context.ledger.borrow_mut().decide_on_feature(
        caller.project.id,
        task.task.number,
        &caller.participant.handle,
        words,
    )?;
    (context.changed)();
    let mut answer = Map::new();
    answer.insert("message".to_owned(), value(&MessageSummary::from(&noted))?);
    Ok(Answer::created(Value::Object(answer)))
}

/// `POST /api/tasks/<n>/look` and `/land`: a feature's owner looks at what would land, or
/// lands it. Whose a feature is, the ledger says; git, the engine alone reads.
async fn step(
    context: &Context,
    caller: &Caller,
    task: &TaskThread,
    step: Step,
) -> Result<Answer, Failure> {
    let stepped = (context.landing)(
        caller.project.id,
        task.task.number,
        caller.participant.handle.clone(),
        step,
    )
    .await;
    (context.kick)();
    let mut answer = Map::new();
    match stepped? {
        Stepped::Looked(look) => {
            answer.insert("look".to_owned(), value(&*look)?);
        }
        Stepped::Land(LandAnswer::Landed {
            task,
            head,
            branch,
            target_was,
        }) => {
            answer.insert("task".to_owned(), value(&TaskSummary::from(&*task))?);
            answer.insert(
                "landed".to_owned(),
                json!({ "head": head, "branch": branch, "targetWas": target_was }),
            );
        }
        Stepped::Land(LandAnswer::Held(message)) => {
            answer.insert("held".to_owned(), value(&MessageSummary::from(&*message))?);
        }
    }
    Ok(Answer::ok(Value::Object(answer)))
}

/// `POST /api/tasks/<n>/done`: the assignee's answer finishes the task. Only
/// its assignee may finish it. The chief's own step is accepted with it, and
/// the answer names what was still on its way and is withdrawn (`withdrawn`:
/// its brief, and any answer or note carried on it), and its brief if it was
/// being typed in and may still land once (`landing`), each as a message.
async fn done(
    context: &Context,
    caller: &Caller,
    task: &TaskThread,
    words: &str,
) -> Result<Answer, Failure> {
    // Whose a feature is, the ledger says in the write.
    if task.task.feature.is_none()
        && task.task.assignee.as_deref() != Some(caller.participant.handle.as_str())
    {
        return Err(Failure::refuse(
            403,
            "not-yours",
            format!(
                "T-{} is assigned to @{}",
                task.task.number,
                task.task.assignee.as_deref().unwrap_or("null")
            ),
        ));
    }
    // A feature's one result says what git counts of its change, which only the engine asks.
    let change = match task.task.feature {
        Some(_) => (context.counting)(caller.project.id, task.task.number).await?,
        None => None,
    };
    let done = context.ledger.borrow_mut().record_feature_result_by(
        caller.project.id,
        task.task.number,
        caller.participant.id,
        words,
        change.as_ref(),
    )?;
    (context.kick)();
    let mut answer = Map::new();
    answer.insert("task".to_owned(), value(&TaskSummary::from(&done.task))?);
    for (key, messages) in [("withdrawn", &done.withdrawn), ("landing", &done.landing)] {
        if !messages.is_empty() {
            let named: Result<Vec<_>, _> = messages
                .iter()
                .map(|message| value(&MessageSummary::from(message)))
                .collect();
            answer.insert(key.to_owned(), Value::Array(named?));
        }
    }
    Ok(Answer::ok(Value::Object(answer)))
}

/// `POST /api/tasks/<n>/tell`: put this to the task's window, and stop nothing. The words are a
/// note kept for the window (`Ledger::tell_queued`): they go in after the brief of a task still
/// queued; at rest, before anything is taken as its result, for a task at work or waiting (the
/// window owes no answer); and with the resume of a task paused. A task still open has no window
/// to keep them for, nor a message to carry them: they are added to its brief
/// (`Ledger::tell_open`), and the answer holds the task alone. Which of them it is, is read
/// again once the words are in: the task may have gone on while they came (its brief arrived,
/// its resume queued it again, the daemon gave it a window). A task that went where no tell
/// reaches is told as it was read, and the ledger refuses it in its own words.
fn tell(
    context: &Context,
    caller: &Caller,
    task: &TaskThread,
    words: Option<&str>,
) -> Result<Answer, Failure> {
    let number = task.task.number;
    let telling = readable(context, caller, task)?;
    if telling.state == OPEN {
        let told = context.ledger.borrow_mut().tell_open(
            caller.project.id,
            number,
            &caller.participant.handle,
            words.unwrap_or_default(),
        )?;
        (context.changed)();
        let mut answer = Map::new();
        answer.insert("task".to_owned(), value(&TaskSummary::from(&told))?);
        return Ok(Answer::ok(Value::Object(answer)));
    }
    reaching(&telling)?;
    // Whatever is no text is no words: the ledger refuses it as it refuses a blank one.
    let told = context.ledger.borrow_mut().tell_queued(
        caller.project.id,
        number,
        &caller.participant.handle,
        words.unwrap_or_default(),
    )?;
    (context.kick)();
    told_back(context, caller, number, &told, &[])
}

/// `cf task pause T-n "…"`: stop the task and put the words to its window as a question. The
/// agent is interrupted as for any pause, reads the question once idle, and its answer comes
/// back as a message; the chief resumes the task with its words, or finishes it. An urgent
/// question pauses its task itself, in the same step; on a task already paused it is put at
/// once. A task still queued has no turn to stop and a task still open no window: the answer
/// names `cf tell`. A task at work (or waiting for an answer) on the turn before the words that
/// resumed it, which have not gone in, is not stopped either: the words are kept behind them,
/// as a pause here would withdraw those (T-1153's F5).
fn pause_with_words(
    context: &Context,
    caller: &Caller,
    task: &TaskThread,
    words: &str,
) -> Result<Answer, Failure> {
    let number = task.task.number;
    let telling = readable(context, caller, task)?;
    if matches!(telling.state.as_str(), OPEN | QUEUED) {
        return Err(Failure::refuse(
            409,
            "no-turn-to-stop",
            format!(
                "T-{number} is {}: its window has no turn to stop. To put words to it: cf tell T-{number} \"…\"",
                telling.state
            ),
        ));
    }
    let window = reaching(&telling)?;
    let behind_words = context
        .ledger
        .borrow()
        .resume_words_not_in(caller.project.id, number)?
        .is_some();
    let (told, withdrawn) = if behind_words {
        let told = context.ledger.borrow_mut().tell_queued(
            caller.project.id,
            number,
            &caller.participant.handle,
            words,
        )?;
        (told, Vec::new())
    } else {
        context.ledger.borrow_mut().ask_naming(
            caller.project.id,
            &NewQuestion {
                from: Some(caller.participant.handle.clone()),
                to: window,
                body: Some(words.to_owned()),
                task: Some(number),
                questions: None,
                urgent: true,
            },
        )?
    };
    (context.kick)();
    // The words the pause took back: what the ledger's own statement cancelled.
    let withdrawn: Vec<i64> = withdrawn.iter().map(|told| told.id).collect();
    told_back(context, caller, number, &told, &withdrawn)
}

/// The task as the tell reads it: as it is now, where a tell reaches it, else as it was read
/// before the body came in (the ledger refuses it in its own words).
fn readable(context: &Context, caller: &Caller, task: &TaskThread) -> Result<TaskView, Failure> {
    let fresh = context
        .ledger
        .borrow()
        .task(caller.project.id, task.task.number)?;
    Ok(fresh
        .as_ref()
        .map(|thread| &thread.task)
        .filter(|now| tellable(now))
        .unwrap_or(&task.task)
        .clone())
}

/// The handle of the window a tell reaches, or why it reaches none.
fn reaching(task: &TaskView) -> Result<String, Failure> {
    match &task.assignee {
        Some(assignee) if reaches(task) => Ok(assignee.clone()),
        _ => {
            let way = match (task.state.as_str(), &task.assignee) {
                ("done" | "failed", _) => {
                    format!("; cf task reopen T-{} \"…\" sends it on", task.number)
                }
                // Paused before any window had it: its resume carries words into the brief.
                ("paused", None) => format!(
                    " before any window had it; resume it with your words: cf task resume T-{} \"…\"",
                    task.number
                ),
                _ => String::new(),
            };
            Err(Failure::refuse(
                409,
                "no-window",
                format!(
                    "T-{} has no window to tell: it is {}{way}",
                    task.number, task.state
                ),
            ))
        }
    }
}

/// What a tell or a pause with words answers: the message that carries the words, and the task
/// as it is now: paused, at work, or still queued with the words kept.
fn told_back(
    context: &Context,
    caller: &Caller,
    number: i64,
    told: &MessageView,
    withdrawn: &[i64],
) -> Result<Answer, Failure> {
    let now = context
        .ledger
        .borrow()
        .task(caller.project.id, number)?
        .ok_or_else(|| {
            Failure::Internal("Cannot read properties of null (reading 'number')".to_owned())
        })?;
    let mut answer = Map::new();
    answer.insert("message".to_owned(), value(&MessageSummary::from(told))?);
    answer.insert("task".to_owned(), value(&TaskSummary::from(&now.task))?);
    if !withdrawn.is_empty() {
        answer.insert("toldWithdrawn".to_owned(), json!(withdrawn));
    }
    Ok(Answer::ok(Value::Object(answer)))
}

/// `POST /api/tasks/<n>/finish`: what the worker of a working task said last is its result,
/// and what its turn left running is not ended (the owner's decision of 2026-10-18: the
/// chief can finish any working task; a paused one too, whose worker's turn ended with an
/// answer after the tell that paused it). Only the engine reads the window, so it is asked,
/// and answers with the task done, or with why it is not one to finish (neither working nor
/// paused, no member's open window works on it, no complete answer since its latest message).
/// `jobs` and `agents` count what the worker's harness still counted running.
async fn finish(context: &Context, caller: &Caller, task: &TaskThread) -> Result<Answer, Failure> {
    let asked = (context.finish)(
        caller.project.id,
        task.task.number,
        caller.participant.handle.clone(),
    )
    .await?;
    (context.kick)();
    let mut answer = Map::new();
    answer.insert("task".to_owned(), value(&TaskSummary::from(&asked.task))?);
    answer.insert("jobs".to_owned(), json!(asked.jobs));
    answer.insert("agents".to_owned(), json!(asked.agents));
    // The words told its window while it was at work that had not gone in, which the finish
    // withdrew (`toldWithdrawn`, not `withdrawn`: that is a chief's own step's).
    if !asked.withdrawn.is_empty() {
        answer.insert(
            "toldWithdrawn".to_owned(),
            json!(asked
                .withdrawn
                .iter()
                .map(|told| told.id)
                .collect::<Vec<_>>()),
        );
    }
    Ok(Answer::ok(Value::Object(answer)))
}

/// Whether a tell reaches the task's window: one that has it, which it stops,
/// or one coming up, which it keeps the words for.
fn reaches(task: &TaskView) -> bool {
    task.assignee.is_some() && (WINDOWED.contains(&task.state.as_str()) || task.state == QUEUED)
}

/// Whether a tell reaches the task at all: its window, or, for a task still open, its
/// brief, which the words are added to.
fn tellable(task: &TaskView) -> bool {
    task.state == OPEN || reaches(task)
}

/// The moves of a task a coordinator makes with the ledger's own words: accept
/// its result, cancel it, pause it, resume it, give it back. A cancel says
/// which of the words the caller told the task's window went with it, the
/// window never having had them (`dropped`, when any did): the ledger tells
/// everyone else who told it some. An accept of a task the chief or the human
/// finished while its window was counted running jobs or agents says how many
/// (`running`, when any): the close of the window after the accept ends them (T-691).
fn moved(
    context: &Context,
    caller: &Caller,
    task: &TaskThread,
    action: TaskAction,
    words: &str,
    title: Option<&str>,
) -> Result<Answer, Failure> {
    let (project, number) = (caller.project.id, task.task.number);
    let by = caller.participant.handle.as_str();
    let mut ledger = context.ledger.borrow_mut();
    // A feature's overseer may reopen it while only its author may edit its title.
    // Refuse the edit before moving it, so a failed title change leaves no half move.
    if title.is_some()
        && task.task.feature.is_some()
        && matches!(action, TaskAction::Accept | TaskAction::Reopen)
    {
        ledger.check_decider(project, number, by, "edit")?;
    }
    let mut dropped = Vec::new();
    let mut running = (0, 0);
    let mut told_withdrawn: Vec<i64> = Vec::new();
    // Read before the decision, which withdraws a result still queued for the caller.
    let result_queued = matches!(
        action,
        TaskAction::Accept | TaskAction::Cancel | TaskAction::Reopen
    ) && ledger.result_queued_for(project, number, by)?;
    let moved = match action {
        TaskAction::Accept => {
            // Read before the accept, whose close of the window ends what it still runs.
            running = ledger.left_running(project, number)?;
            // Read in the same borrow as the accept: nothing moves between.
            let failed = ledger
                .task(project, number)?
                .is_some_and(|thread| thread.task.state == "failed");
            if failed {
                ledger.accept_failed_task(project, number, by, words)?
            } else {
                ledger.accept_task(project, number, by)?
            }
        }
        TaskAction::Cancel => {
            // Read in the same borrow as the cancel: nothing is pasted between.
            dropped = ledger
                .told_unreceived(project, number)?
                .into_iter()
                .filter(|told| told.sender.as_deref() == Some(by))
                .map(|told| told.id)
                .collect();
            ledger.cancel_task(project, number, by)?
        }
        TaskAction::Pause => {
            // What its window's turn left running, which a pause does not end: said at
            // once, as the task's line says it once the pause is paid (RS-25).
            running = task
                .task
                .assignee
                .as_deref()
                .and_then(|assignee| {
                    caller
                        .project
                        .participants
                        .iter()
                        .find(|p| p.handle == assignee)
                })
                .and_then(|assignee| (context.held)(assignee.id))
                .filter(|held| held.0 == number)
                .map_or((0, 0), |held| (held.1 as i64, held.2 as i64));
            let (paused, withdrawn) = ledger.pause_task_naming(project, number, Some(by), None)?;
            told_withdrawn = withdrawn.iter().map(|told| told.id).collect();
            paused
        }
        TaskAction::Resume => ledger.resume_task(project, number, Some(by), words)?.task,
        // `reopen`; and what Node's last branch took any other word for, which
        // only `transcript` is, and only when it is posted.
        _ => ledger.reopen_task(project, number, by, words)?.task,
    };
    // The title is given once the move is made, and the move is refused before it.
    let moved = match title {
        Some(title) if !matches!(action, TaskAction::Edit) || !js::trim(words).is_empty() => {
            ledger.retitle_task(project, number, by, title)?
        }
        _ => moved,
    };
    drop(ledger);
    (context.kick)();
    let mut answer = Map::new();
    answer.insert("task".to_owned(), value(&TaskSummary::from(&moved))?);
    if !told_withdrawn.is_empty() {
        answer.insert("toldWithdrawn".to_owned(), json!(told_withdrawn));
    }
    if !dropped.is_empty() {
        answer.insert("dropped".to_owned(), json!(dropped));
    }
    if result_queued {
        answer.insert("resultQueued".to_owned(), json!(true));
    }
    if running != (0, 0) {
        answer.insert(
            "running".to_owned(),
            json!({ "jobs": running.0, "agents": running.1 }),
        );
    }
    Ok(Answer::ok(Value::Object(answer)))
}

/// The accept of a task whose work is in a copy: the engine brings it into its target (the
/// feature's branch, or the project's), and the task is accepted once it is there; a refusal
/// changes nothing on the board. The answer is the plain accept's, with what was brought.
async fn bring_in(
    context: &Context,
    caller: &Caller,
    task: &TaskThread,
    words: &str,
    title: Option<&str>,
) -> Result<Answer, Failure> {
    let (project, number) = (caller.project.id, task.task.number);
    let by = caller.participant.handle.clone();
    let (result_queued, running, failed) = {
        let ledger = context.ledger.borrow();
        let failed = ledger
            .task(project, number)?
            .is_some_and(|thread| thread.task.state == "failed");
        (
            ledger.result_queued_for(project, number, &by)?,
            ledger.left_running(project, number)?,
            failed,
        )
    };
    let checked = failed.then(|| words.to_owned());
    let accepted = (context.accepting)(project, number, by.clone(), checked).await;
    (context.kick)();
    let mut moved = accepted?;
    if let Some(title) = title {
        moved = context
            .ledger
            .borrow_mut()
            .retitle_task(project, number, &by, title)?;
    }
    let mut answer = Map::new();
    answer.insert("task".to_owned(), value(&TaskSummary::from(&moved))?);
    if let Some(brought) = &moved.brought {
        answer.insert(
            "brought".to_owned(),
            json!({ "head": brought.head, "into": brought.into }),
        );
    }
    if result_queued {
        answer.insert("resultQueued".to_owned(), json!(true));
    }
    if running != (0, 0) {
        answer.insert(
            "running".to_owned(),
            json!({ "jobs": running.0, "agents": running.1 }),
        );
    }
    Ok(Answer::ok(Value::Object(answer)))
}

/// Whether T-`number`'s result is still queued for the caller.
fn ledger_result_queued(context: &Context, caller: &Caller, number: i64) -> Result<bool, Failure> {
    Ok(context.ledger.borrow().result_queued_for(
        caller.project.id,
        number,
        &caller.participant.handle,
    )?)
}

/// `edit`: the brief, the tier, or both of a task before any window has its brief
/// (open, queued, or paused), in one step. A tier is read as `cf task add` reads one,
/// and a task whose tier nobody holds goes to the nearest, which is said (`asked`, and
/// `heldBy`, the members of the tier it went to). Whatever is no text is no words and
/// no tier: the ledger refuses it in its own words.
fn edit(
    context: &Context,
    caller: &Caller,
    task: &TaskThread,
    request: &Map<String, Value>,
    title: Option<&str>,
) -> Result<Answer, Failure> {
    // A brief that is no text is no words: the ledger refuses it as it refuses an empty one.
    let words = match request.get("body") {
        None | Some(Value::Null) => None,
        Some(Value::String(words)) => Some(words.clone()),
        Some(_) => Some(String::new()),
    };
    let tier = match request.get("tier") {
        None | Some(Value::Null) => None,
        Some(tier) => Some(cf_ledger::model::parse_tier(Some(tier))?.to_owned()),
    };
    let purpose = match request.get("purpose") {
        None | Some(Value::Null) => None,
        Some(Value::String(purpose)) => Some(purpose.clone()),
        Some(_) => {
            return Err(Failure::refuse(
                400,
                "invalid-purpose",
                "a purpose is one of the words critical work names",
            ))
        }
    };
    let edit = TaskEdit {
        body: words,
        tier,
        purpose,
        needs: links(request.get("needs"), "needs")?,
        before: links(request.get("before"), "before")?,
    };
    let (project, number) = (caller.project.id, task.task.number);
    let by = caller.participant.handle.as_str();
    let mut ledger = context.ledger.borrow_mut();
    // A title alone changes the title of a task in any state, and nothing else.
    let no_words = edit
        .body
        .as_deref()
        .is_none_or(|words| js::trim(words).is_empty());
    if let Some(title) = title.filter(|_| {
        no_words
            && edit.tier.is_none()
            && edit.purpose.is_none()
            && edit.needs.is_none()
            && edit.before.is_none()
    }) {
        let retitled = ledger.retitle_task(project, number, by, title)?;
        drop(ledger);
        (context.kick)();
        return Ok(Answer::ok(
            json!({ "task": value(&TaskSummary::from(&retitled))? }),
        ));
    }
    let edited = ledger.edit_task_with(project, number, by, &edit)?;
    // The title is given once the edit is made, and the edit is refused before it.
    let now = match title {
        Some(title) => ledger.retitle_task(project, number, by, title)?,
        None => edited.task.clone(),
    };
    drop(ledger);
    (context.kick)();
    let mut answer = Map::new();
    answer.insert("task".to_owned(), value(&TaskSummary::from(&now))?);
    if let Some(asked) = &edited.asked {
        answer.insert("asked".to_owned(), json!(asked));
        answer.insert("heldBy".to_owned(), json!(edited.holders));
    }
    if let Some(waiting) = &edited.waiting {
        answer.insert("waiting".to_owned(), json!(waiting));
    }
    Ok(Answer::ok(Value::Object(answer)))
}

/// A list of task numbers to change as `cf task edit` asks: the list itself replaces
/// the one the task has, `{"add": [5], "remove": [6]}` changes it. Whatever else is no
/// list of task numbers, and the ledger's words for it are `invalid-needs`.
fn links(asked: Option<&Value>, field: &str) -> Result<Option<Links>, Failure> {
    let numbers = |list: Option<&Value>, field: &str| -> Result<Vec<i64>, Failure> {
        Ok(
            cf_ledger::model::parse_numbers(list.or(Some(&Value::Null)), field)?
                .into_iter()
                .filter_map(|number| i64::try_from(number).ok())
                .collect(),
        )
    };
    Ok(match asked {
        None | Some(Value::Null) => None,
        Some(Value::Object(change)) => Some(Links::Change {
            add: match change.get("add") {
                None => Vec::new(),
                add => numbers(add, field)?,
            },
            remove: match change.get("remove") {
                None => Vec::new(),
                remove => numbers(remove, field)?,
            },
        }),
        Some(list) => Some(Links::Set(numbers(Some(list), field)?)),
    })
}

/// Whether the window coordinates or gave the task: one that does neither is refused in main's
/// words before any of the three checks is asked (who decides, who reads, who sees), each of
/// which the ledger answers (`check_decider`, `check_reader`, `sees_brief`).
pub(super) fn coordinates_or_gave(caller: &Caller, requester: &str) -> bool {
    caller.participant.seat().coordinates() || requester == caller.participant.handle
}

/// A task route's last word, as the path spells it.
fn word(action: TaskAction) -> &'static str {
    match action {
        TaskAction::Done => "done",
        TaskAction::Accept => "accept",
        TaskAction::Reopen => "reopen",
        TaskAction::Edit => "edit",
        TaskAction::Cancel => "cancel",
        TaskAction::Pause => "pause",
        TaskAction::Resume => "resume",
        TaskAction::Finish => "finish",
        TaskAction::Tell => "tell",
        TaskAction::Transcript => "transcript",
        TaskAction::Decide => "decide",
        TaskAction::Look => "look",
        TaskAction::Land => "land",
        TaskAction::Check => "check",
    }
}

/// `number` as a task number the ledger can look for: a whole number a double
/// holds exactly. No task has any other number: a fraction, a number too big,
/// NaN and infinity name none.
pub(super) fn whole(number: f64) -> Option<i64> {
    if number.is_finite() && number.fract() == 0.0 && number.abs() <= MOST_EXACT {
        // A whole number the double holds exactly: the cast loses nothing.
        #[allow(clippy::cast_possible_truncation)]
        return Some(number as i64);
    }
    None
}

#[cfg(test)]
mod tests;
