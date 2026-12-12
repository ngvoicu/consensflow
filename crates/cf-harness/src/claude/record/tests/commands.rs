//! A command typed at Claude's prompt while the conversation is idle
//! (`/compact`, `/model`, `/effort`): Claude Code writes, as user's records, the
//! words before it (`<local-command-caveat>`, a meta record), the command
//! (`<command-name>/…</command-name>`) and what it printed
//! (`<local-command-stdout>`), and runs no model after. Claude Code 2.1.303 writes
//! the bare `/compact` first, as it is typed, and the compaction's boundary and
//! summary before the rest. The output, a child of the command, ends the turn the
//! records before it began.
//!
//! The long run of 2026-10-19 (Claude Code 2.1.303): the chief, idle, was given a
//! `/compact`, and its window read at work from then to the end of the run, 80
//! minutes; a task's result was never handed to it. The records here are in the
//! shape of its transcript, their words made up.

use super::compaction::{compact_summary, compacted};
use super::*;

/// A record of Claude Code's own that is no message, of the type `kind`.
fn own(kind: &str) -> Value {
    json!({ "type": kind, "sessionId": SESSION })
}

/// The records Claude Code 2.1.303 writes after a prompt it takes, which say
/// nothing of the turn.
fn bookkeeping() -> Vec<Value> {
    let mut records = vec![having(
        own("last-prompt"),
        json!({ "lastPrompt": "/compact" }),
    )];
    records.extend(
        [
            "ai-title",
            "mode",
            "permission-mode",
            "atis-latch",
            "bridge-session",
        ]
        .map(own),
    );
    records
}

/// The bare command `typed`, as 2.1.303 writes it the moment it is typed.
fn bare(uuid: &str, parent: &str, typed: &str) -> Value {
    having(
        user(uuid, json!(parent), json!(typed)),
        json!({ "promptId": "p1" }),
    )
}

/// The words Claude Code writes before a command typed at its prompt.
fn caveat(uuid: &str, parent: &str) -> Value {
    having(
        user(
            uuid,
            json!(parent),
            json!("<local-command-caveat>The command below was typed at the prompt; no answer is wanted.</local-command-caveat>"),
        ),
        json!({ "isMeta": true }),
    )
}

/// The command `/name`, typed with the arguments `args`.
pub(super) fn typed_command(uuid: &str, parent: &str, name: &str, args: &str) -> Value {
    user(
        uuid,
        json!(parent),
        json!(format!(
            "<command-name>/{name}</command-name>\n            <command-message>{name}</command-message>\n            <command-args>{args}</command-args>"
        )),
    )
}

/// What a command printed, a child of the command `parent`, in the tag `tag`
/// (`stdout`, `stderr`).
fn printed_to(uuid: &str, parent: &str, tag: &str, words: &str) -> Value {
    user(
        uuid,
        json!(parent),
        json!(format!(
            "<local-command-{tag}>{words}</local-command-{tag}>"
        )),
    )
}

/// What a command printed to its output.
pub(super) fn printed(uuid: &str, parent: &str, words: &str) -> Value {
    printed_to(uuid, parent, "stdout", words)
}

/// What a command printed, written as the system's record (`local_command`), a
/// child of the command `parent`.
pub(super) fn printed_by_the_system(uuid: &str, parent: &str, words: &str) -> Value {
    of_session(json!({
        "type": "system", "subtype": "local_command", "isMeta": false, "level": "info",
        "content": format!("<local-command-stdout>{words}</local-command-stdout>"),
        "uuid": uuid, "parentUuid": parent,
    }))
}

/// An attachment of the type `kind`, and of the hook `event` where it names one.
fn attached(uuid: &str, parent: &str, kind: &str, event: Option<&str>) -> Value {
    let record = in_attachment(attachment(uuid, parent), "type", Some(json!(kind)));
    in_attachment(record, "hookEvent", event.map(|event| json!(event)))
}

/// A turn that ended: the user's `Hello`, the answer, the stop hooks' summary
/// and the duration (`d1`).
fn at_rest() -> Vec<Value> {
    vec![
        hello(),
        answer("a1", "u1"),
        summary("h1", "a1"),
        duration("d1", "h1"),
    ]
}

/// A `/compact` typed while idle, as 2.1.303 writes it: the bare command, the
/// records of the prompt, the boundary and the summary, the words before the
/// command, the command, and what it printed (the compaction's word and a
/// `PostCompact` hook's), with the attachments the next prompt is to have.
/// Split where the compaction runs.
fn compact_typed() -> (Vec<Value>, Vec<Value>) {
    let mut typed = vec![own("file-history-snapshot"), bare("c0", "d1", "/compact")];
    typed.extend(bookkeeping());
    let words = "\u{1b}[2mCompacted \u{1b}[22m\nPostCompact says: the probe's own words\u{1b}[22m";
    let mut compacting = vec![
        compacted("b1", "c0"),
        having(compact_summary("s2", "b1"), json!({ "promptId": "p1" })),
        caveat("k1", "s2"),
        typed_command("n1", "k1", "compact", ""),
        having(
            printed("o1", "n1", words),
            json!({ "repeatsCompactSummary": true }),
        ),
    ];
    let mut parent = "o1".to_owned();
    for (at, (kind, event)) in [
        ("file", None),
        ("file", None),
        ("deferred_tools_delta", None),
        ("agent_listing_delta", None),
        ("environment", None),
        ("model", None),
        ("hook_success", Some("SessionStart")),
    ]
    .into_iter()
    .enumerate()
    {
        let uuid = format!("t{at}");
        compacting.push(attached(&uuid, &parent, kind, event));
        parent = uuid;
    }
    compacting.extend(bookkeeping());
    compacting.push(own("cost-state"));
    (typed, compacting)
}

#[test]
fn a_compact_typed_while_idle_is_at_rest_once_claude_says_what_it_printed() {
    let (typed, compacting) = compact_typed();
    let mut records = at_rest();
    assert_eq!(settlement_of(&records), Settlement::Settled);
    records.extend(typed);
    assert_eq!(
        settlement_of(&records),
        Settlement::InFlight,
        "the compaction runs"
    );
    records.extend(compacting);
    assert_eq!(
        settlement_of(&records),
        Settlement::Settled,
        "the compaction is over"
    );
    // A task's result reaches the chief: a prompt, which opens a turn, and its answer.
    records.push(user(
        "u2",
        json!("t6"),
        json!("[ConsensFlow m-9] T-13 is done"),
    ));
    assert_eq!(settlement_of(&records), Settlement::InFlight);
    let answered = assistant(
        "a2",
        "u2",
        json!("m2"),
        json!([text(json!("Read"))]),
        json!("end_turn"),
    );
    records.extend([answered, duration("d2", "a2")]);
    assert_eq!(settlement_of(&records), Settlement::Settled);
}

#[test]
fn a_reader_that_looks_through_the_compaction_reads_it_at_rest_after() {
    let (typed, compacting) = compact_typed();
    let read = looks(&[&at_rest(), &typed, &compacting]);
    let state = |reading: &str| {
        serde_json::from_str::<Value>(reading).unwrap()["settlement"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(
        read.iter()
            .map(|reading| state(reading))
            .collect::<Vec<_>>(),
        ["settled", "in-flight", "settled"]
    );
}

#[test]
fn each_command_typed_while_idle_is_at_rest_at_its_output() {
    let local = |name: &str, args: &str, output: Value| {
        vec![
            caveat("k1", "d1"),
            typed_command("n1", "k1", name, args),
            output,
        ]
    };
    let shapes = [
        // 2.1.301.
        (
            "model",
            local("model", "haiku", printed("o1", "n1", "Set model to Haiku")),
        ),
        (
            "effort",
            local(
                "effort",
                "low",
                printed("o1", "n1", "Set effort level to low"),
            ),
        ),
        (
            "printed nothing",
            local("model", "", printed("o1", "n1", "")),
        ),
        (
            "an error",
            local(
                "model",
                "nonesuch",
                printed_to("o1", "n1", "stderr", "Model not found"),
            ),
        ),
        // 2.1.222: no bare command.
        ("compact", {
            let mut records = vec![compacted("b1", "d1"), compact_summary("s2", "b1")];
            records.extend([
                caveat("k1", "s2"),
                typed_command("n1", "k1", "compact", ""),
                printed("o1", "n1", "Compacted"),
            ]);
            records
        }),
    ];
    for (name, typed) in shapes {
        let mut records = at_rest();
        records.extend(typed.iter().take(typed.len() - 1).cloned());
        assert_eq!(
            settlement_of(&records),
            Settlement::InFlight,
            "{name}: the command runs"
        );
        records.push(typed[typed.len() - 1].clone());
        assert_eq!(settlement_of(&records), Settlement::Settled, "{name}");
    }
}

/// A `/compact` typed into a conversation with nothing to compact, as Claude Code
/// 2.1.304 writes it (the live run of 2026-10-20, `cancelled`, on a conversation
/// just cleared): no bare command, the words before the command, the command,
/// and what it printed as the system's record.
#[test]
fn a_compact_that_found_nothing_to_compact_is_at_rest_at_what_the_system_says_it_printed() {
    let mut records = at_rest();
    records.extend([
        own("file-history-snapshot"),
        caveat("k1", "d1"),
        typed_command("n1", "k1", "compact", ""),
    ]);
    assert_eq!(
        settlement_of(&records),
        Settlement::InFlight,
        "the command runs"
    );
    records.push(printed_by_the_system(
        "o1",
        "n1",
        "Nothing here to compact yet.",
    ));
    assert_eq!(settlement_of(&records), Settlement::Settled);
    // The next prompt is the user's, and opens a turn.
    records.push(user("u2", json!("o1"), json!("Hello again")));
    assert_eq!(settlement_of(&records), Settlement::InFlight);
}

#[test]
fn each_command_whose_output_the_system_writes_is_at_rest_after_it_and_one_it_writes_whole_never_began_a_turn(
) {
    // 2.1.219's `/reload-skills`: the command the user's, what it printed the system's.
    let mut reloaded = at_rest();
    reloaded.extend([
        caveat("k1", "d1"),
        typed_command("n1", "k1", "reload-skills", ""),
        printed_by_the_system("o1", "n1", "Reloaded the skills"),
    ]);
    assert_eq!(settlement_of(&reloaded), Settlement::Settled);
    // `/mcp`, `/plugin`: the command and what it printed both the system's, no turn.
    let mut dismissed = at_rest();
    let mut command = printed_by_the_system("n1", "d1", "x");
    command["content"] = json!("<command-name>/mcp</command-name>");
    dismissed.extend([
        command,
        printed_by_the_system("o1", "n1", "Dialog dismissed"),
    ]);
    assert_eq!(settlement_of(&dismissed), Settlement::Settled);
}

/// What one look at a transcript of `records` reads.
fn record_of(records: &[Value]) -> Record {
    let mut stage = Stage::new();
    stage.write(records);
    match &*stage.reader.look(&Options::default(), 0) {
        Reading::Known(record) => record.clone(),
        Reading::Unknown(reason) | Reading::Missing(reason) => panic!("unknown: {reason}"),
    }
}

/// A compaction cancelled with Escape, as Claude Code 2.1.304 writes it (the live suite
/// `commands-at-rest`, `cancelled`, 2026-10-20): the bare `/compact` as it was typed, and at
/// the Escape the words before a command, a sibling of it (the same parent), and nothing
/// more. Claude puts the `/compact` back in its input box, which the reading says.
#[test]
fn a_compaction_cancelled_with_escape_is_at_rest_at_the_words_before_a_command_beside_it() {
    let mut records = at_rest();
    records.extend([own("file-history-snapshot"), bare("c0", "d1", "/compact")]);
    records.extend(bookkeeping());
    let compacting = record_of(&records);
    assert_eq!(
        compacting.settlement,
        Settlement::InFlight,
        "the compaction runs"
    );
    assert!(!compacting.lines.put_back);
    records.push(caveat("k1", "d1"));
    let cancelled = record_of(&records);
    assert_eq!(
        cancelled.settlement,
        Settlement::Settled,
        "it was cancelled"
    );
    assert!(
        cancelled.lines.put_back,
        "the `/compact` is back in the box"
    );
    // What the human sends next is a prompt, the `/compact` Claude put back with it.
    records.extend([
        own("file-history-snapshot"),
        bare("c1", "k1", "/compact keep the plan"),
    ]);
    let sent = record_of(&records);
    assert_eq!(sent.settlement, Settlement::InFlight);
    assert!(!sent.lines.put_back);
    // A message the human sends instead, answered: its turn put nothing back.
    let mut answered = at_rest();
    answered.extend([bare("c0", "d1", "/compact"), caveat("k1", "d1")]);
    answered.extend([
        user("u2", json!("k1"), json!("Hello again")),
        assistant(
            "a2",
            "u2",
            json!("m2"),
            json!([text(json!("Hi again"))]),
            json!("end_turn"),
        ),
        summary("h2", "a2"),
        duration("d2", "h2"),
    ]);
    let read = record_of(&answered);
    assert_eq!(read.settlement, Settlement::Settled);
    assert!(!read.lines.put_back, "the box Claude put back was sent");
    // The human sends what the box holds, and it compacts: its turn ends at what the command
    // printed, with no answer, and put nothing back.
    let (typed, done) = compact_typed();
    let mut compacted = at_rest();
    compacted.extend([bare("x0", "d1", "/compact"), caveat("x1", "d1")]);
    compacted.extend(typed);
    compacted.extend(done);
    let read = record_of(&compacted);
    assert_eq!(read.settlement, Settlement::Settled);
    assert!(!read.lines.put_back, "the /compact the box held was sent");
    // A message sent instead and stopped with Escape before a word of it: the interrupt ends
    // its turn, and put nothing back that is still there.
    let mut stopped = at_rest();
    stopped.extend([
        bare("c0", "d1", "/compact"),
        caveat("k1", "d1"),
        user("u2", json!("k1"), json!("Hello again")),
        having(
            user(
                "u3",
                json!("u2"),
                json!([text(json!("[Request interrupted by user]"))]),
            ),
            json!({ "interruptedMessageId": "m2" }),
        ),
    ]);
    let read = record_of(&stopped);
    assert_eq!(read.settlement, Settlement::Settled);
    assert!(!read.lines.put_back, "a turn since the cancel");
}

#[test]
fn a_compaction_at_work_or_one_that_finished_is_never_read_cancelled() {
    let typed = || {
        let mut records = at_rest();
        records.push(bare("c0", "d1", "/compact"));
        records.extend(bookkeeping());
        records
    };
    let with = |more: Vec<Value>| {
        let mut records = typed();
        records.extend(more);
        record_of(&records)
    };
    let not_meta = lacking(caveat("k1", "d1"), "isMeta");
    for (why, more) in [
        (
            "the words, a child of the bare command",
            vec![caveat("k1", "c0")],
        ),
        ("words that are no meta record", vec![not_meta]),
        (
            "the words of another session",
            vec![having(caveat("k1", "d1"), json!({ "sessionId": "other" }))],
        ),
        (
            "a prompt between",
            vec![user("u2", json!("d1"), json!("Hello")), caveat("k1", "d1")],
        ),
        (
            "the model between",
            vec![
                assistant(
                    "a2",
                    "c0",
                    json!("m2"),
                    json!([text(json!("Compacting"))]),
                    Value::Null,
                ),
                caveat("k1", "d1"),
            ],
        ),
    ] {
        let read = with(more);
        assert_eq!(read.settlement, Settlement::InFlight, "{why}");
        assert!(!read.lines.put_back, "{why}");
    }
    // A compaction that finished writes the words after its boundary and summary, their
    // child: it ends at what the command printed, and puts nothing back.
    let finished = with(vec![
        compacted("b1", "c0"),
        compact_summary("s1", "b1"),
        caveat("k1", "s1"),
    ]);
    assert_eq!(finished.settlement, Settlement::InFlight, "not yet printed");
    assert!(!finished.lines.put_back);
    // A command that only begins as `/compact` is none.
    let mut other = at_rest();
    other.extend([bare("c0", "d1", "/compacted"), caveat("k1", "d1")]);
    assert_eq!(settlement_of(&other), Settlement::InFlight);
}

/// A command that goes on to ask the model what it printed, as 2.1.303's `/plan
/// <description>` does (Sol's look at round 1): the command, what it printed, and
/// then the model's turn, whose end ends it. Any command but the ones Claude does
/// by itself is read so: a skill, a command of the user's own, a name unknown.
#[test]
fn a_command_that_goes_on_to_the_model_is_at_work_from_what_it_printed_to_the_end_of_the_turn() {
    for (name, args) in [
        ("plan", "a plan for the release"),
        ("my-skill", ""),
        ("nonesuch", ""),
    ] {
        let mut records = at_rest();
        records.extend([
            caveat("k1", "d1"),
            typed_command("n1", "k1", name, args),
            printed("o1", "n1", "Planning the release"),
        ]);
        assert_eq!(
            settlement_of(&records),
            Settlement::InFlight,
            "/{name}: what it printed"
        );
        let mut by_the_system = records.clone();
        by_the_system.pop();
        by_the_system.push(printed_by_the_system("o1", "n1", "Planning"));
        assert_eq!(
            settlement_of(&by_the_system),
            Settlement::InFlight,
            "/{name}: what it printed, as the system's record"
        );
        records.push(assistant(
            "a2",
            "o1",
            json!("m2"),
            json!([text(json!("The plan:"))]),
            Value::Null,
        ));
        assert_eq!(
            settlement_of(&records),
            Settlement::InFlight,
            "/{name}: the model at work"
        );
        records.extend([
            assistant(
                "a3",
                "a2",
                json!("m2"),
                json!([text(json!("Done."))]),
                json!("end_turn"),
            ),
            duration("d2", "a3"),
        ]);
        assert_eq!(settlement_of(&records), Settlement::Settled, "/{name}");
    }
}

#[test]
fn a_model_turn_after_what_a_command_printed_is_at_work_until_its_answer() {
    // Should a command go on to run the model, its answer's records open the turn
    // again: the output ends nothing the model does after it.
    let mut records = at_rest();
    records.extend([
        caveat("k1", "d1"),
        typed_command("n1", "k1", "compact", ""),
        printed_by_the_system("o1", "n1", "Done"),
    ]);
    let working = assistant(
        "a2",
        "o1",
        json!("m2"),
        json!([tool_use(json!("t1"))]),
        Value::Null,
    );
    records.push(working);
    assert_eq!(settlement_of(&records), Settlement::InFlight);
    let answered = assistant(
        "a3",
        "a2",
        json!("m2"),
        json!([text(json!("Done"))]),
        json!("end_turn"),
    );
    records.extend([
        user(
            "r1",
            json!("a2"),
            json!([tool_result(json!("t1"), json!("ok"))]),
        ),
        answered,
        duration("d2", "a3"),
    ]);
    assert_eq!(settlement_of(&records), Settlement::Settled);
}

#[test]
fn the_output_ends_the_turn_only_where_it_follows_its_command_with_nothing_open() {
    let typed = |output: Value| {
        let mut records = at_rest();
        records.extend([
            caveat("k1", "d1"),
            typed_command("n1", "k1", "model", "haiku"),
            output,
        ]);
        settlement_of(&records)
    };
    let said = || printed("o1", "n1", "Set model to Haiku");
    assert_eq!(typed(said()), Settlement::Settled);
    for (why, output) in [
        ("a child of another record", printed("o1", "k1", "Set")),
        ("of no record", lacking(said(), "parentUuid")),
        (
            "of another session",
            having(said(), json!({ "sessionId": "other" })),
        ),
        (
            "on a sidechain",
            having(said(), json!({ "isSidechain": true })),
        ),
        ("of no main conversation", lacking(said(), "isSidechain")),
        (
            "with words before the tag",
            user(
                "o1",
                json!("n1"),
                json!(" <local-command-stdout>Set</local-command-stdout>"),
            ),
        ),
        (
            "the words before a command",
            user(
                "o1",
                json!("n1"),
                json!("<local-command-caveat>x</local-command-caveat>"),
            ),
        ),
    ] {
        assert_eq!(typed(output), Settlement::InFlight, "{why}");
    }
    // The output of a prompt, which no command is.
    let mut records = at_rest();
    records.extend([
        user("u2", json!("d1"), json!("Hello again")),
        printed("o1", "u2", "x"),
    ]);
    assert_eq!(settlement_of(&records), Settlement::InFlight);
}

#[test]
fn an_output_waits_while_the_stop_hooks_or_a_call_of_a_fragment_after_its_command_are_open() {
    // The command is the last pushed item, as a fragment of a message already
    // pushed pushes none: its stop hooks, or the call it opens, keep the output
    // of the command from ending the turn, as they keep a /clear's.
    let after = |first_stop: Value, fragment: Value| {
        let first = assistant(
            "a1",
            "u1",
            json!("m1"),
            json!([text(json!("Hi"))]),
            first_stop,
        );
        settlement_of(&[
            hello(),
            first,
            typed_command("n1", "a1", "model", "haiku"),
            fragment,
            printed("o1", "n1", "Set model to Haiku"),
        ])
    };
    let said = |content: Value, stop: Value| assistant("a2", "n1", json!("m1"), content, stop);
    let more = || json!([text(json!("More"))]);
    assert_eq!(
        after(json!("end_turn"), said(more(), json!("end_turn"))),
        Settlement::InFlight
    );
    assert_eq!(
        after(
            Value::Null,
            said(json!([tool_use(json!("t1"))]), Value::Null)
        ),
        Settlement::InFlight
    );
    assert_eq!(
        after(Value::Null, said(more(), Value::Null)),
        Settlement::Settled
    );
}

#[test]
fn a_command_that_is_a_prompt_prints_nothing_and_its_turn_ends_at_its_answer() {
    // A skill, or a command of the user's own: the command, the prompt it stands
    // for (a meta record), and the model's answer.
    let mut records = at_rest();
    records.extend([
        typed_command("n1", "d1", "review", ""),
        having(
            user("p1", json!("n1"), json!("Review the change.")),
            json!({ "isMeta": true }),
        ),
    ]);
    assert_eq!(settlement_of(&records), Settlement::InFlight);
    let answered = assistant(
        "a2",
        "p1",
        json!("m2"),
        json!([text(json!("Looks fine"))]),
        json!("end_turn"),
    );
    records.extend([answered, duration("d2", "a2")]);
    assert_eq!(settlement_of(&records), Settlement::Settled);
}

/// A look that falls between a command and the output it prints (the two records are written
/// apart): the turn reads in flight there, and the look after the output reads it at rest.
#[test]
fn a_look_between_a_command_and_its_output_does_not_keep_the_turn_open() {
    let state = |reading: &str| {
        serde_json::from_str::<Value>(reading).unwrap()["settlement"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for (why, before, command, output) in [
        (
            "as Claude Code writes them",
            vec![caveat("k1", "d1")],
            typed_command("n1", "k1", "model", "haiku"),
            printed("o1", "n1", "Set model to Haiku"),
        ),
        (
            "as the stand-in writes them",
            vec![],
            typed_command("n1", "d1", "model", ""),
            printed("o1", "n1", "Set model to Haiku"),
        ),
    ] {
        let mut typed = before;
        typed.push(command);
        let read = looks(&[&at_rest(), &typed, &[output]]);
        assert_eq!(
            read.iter()
                .map(|reading| state(reading))
                .collect::<Vec<_>>(),
            ["settled", "in-flight", "settled"],
            "{why}"
        );
    }
}

/// What a command typed at an idle prompt leaves as the user's records, named `name`, its
/// output written as a user's record (`system` false: `/model`, `/effort`, `/clear`) or as the
/// system's (`/compact` with nothing to compact, `/reload-skills`).
fn typed_line(name: &str, system: bool) -> Vec<Value> {
    let mut records = at_rest();
    let output = if system {
        printed_by_the_system("o1", "n1", "Printed")
    } else {
        printed("o1", "n1", "Printed")
    };
    records.extend([
        caveat("k1", "d1"),
        typed_command("n1", "k1", name, ""),
        output,
    ]);
    records
}

/// The reader's list of commands it ends at their output is closed (`QUIET_COMMAND`). A
/// command outside it that Claude writes as a user's echo and output, whatever it prints, is
/// read as the words of a prompt, whose turn the model's end alone ends: in flight at once,
/// and for as long as it is looked at, with nothing after it (T-2330). The names here stand
/// for any such command: what Claude Code 2.1.332 writes for `/usage`, `/help` and `/context`
/// is recorded (`typed-line-*.jsonl`, T-2342) and is NOT this shape, as the tests after this
/// one hold. A custom command can also be followed by a model turn.
#[test]
fn a_command_outside_the_closed_list_stays_in_flight_for_as_long_as_it_is_looked_at() {
    for name in ["project-review", "context", "usage", "help"] {
        for system in [false, true] {
            let records = typed_line(name, system);
            let mut stage = Stage::new();
            stage.write(&records);
            let mut says = Vec::new();
            // At once, a minute after, a day after: no time ends it.
            for now_ms in [0, 60_000, 86_400_000] {
                match &*stage.reader.look(&Options::default(), now_ms) {
                    Reading::Known(record) => says.push(record.settlement),
                    other => panic!("/{name}: {other:?}"),
                }
            }
            assert_eq!(
                says,
                [Settlement::InFlight; 3],
                "/{name}, output as the {} record",
                if system { "system's" } else { "user's" }
            );
        }
    }
}

/// The same lines of a listed command, in the same shapes, end at their output: the closed
/// list is the whole of the difference (a counter-case to the test above).
#[test]
fn the_listed_commands_in_the_same_shapes_are_at_rest_at_their_output() {
    for name in [
        "clear",
        "compact",
        "config",
        "cost",
        "doctor",
        "effort",
        "model",
        "recap",
        "reload-skills",
        "status",
    ] {
        for system in [false, true] {
            assert_eq!(
                settlement_of(&typed_line(name, system)),
                Settlement::Settled,
                "/{name}, system {system}"
            );
        }
    }
}

/// What ends a turn a command outside the list left in flight: the model's turn that comes
/// after it, as the next prompt of the person's begins and ends one.
#[test]
fn the_next_turn_ends_what_a_command_outside_the_list_left_in_flight() {
    let mut records = typed_line("project-review", false);
    assert_eq!(settlement_of(&records), Settlement::InFlight);
    records.extend([
        user("u2", json!("o1"), json!("Hello again")),
        assistant(
            "a2",
            "u2",
            json!("m2"),
            json!([text(json!("Hi"))]),
            json!("end_turn"),
        ),
        duration("d2", "a2"),
    ]);
    assert_eq!(settlement_of(&records), Settlement::Settled);
}

/// A command that writes only the system's records (`/mcp`, `/plugin`: no user's echo) begins
/// no turn at all: at rest before and after, so no look of any time can read it in flight.
#[test]
fn a_command_written_only_as_the_systems_records_is_never_in_flight() {
    let mut stage = Stage::new();
    let mut records = at_rest();
    stage.write(&records);
    let mut command = printed_by_the_system("n1", "d1", "x");
    command["content"] = json!("<command-name>/mcp</command-name>");
    records = vec![command];
    stage.append(&records);
    match &*stage.reader.look(&Options::default(), 0) {
        Reading::Known(record) => assert_eq!(record.settlement, Settlement::Settled),
        other => panic!("{other:?}"),
    }
}

/// The records Claude Code 2.1.332 wrote for `line` typed at an idle prompt (a live run,
/// T-2342; `tests/fixtures/claude/typed-line-<line>.jsonl`), after the turn of `at_rest`.
fn recorded(line: &str) -> Vec<Value> {
    let text = match line {
        "usage" => include_str!("../../../../tests/fixtures/claude/typed-line-usage.jsonl"),
        "context" => include_str!("../../../../tests/fixtures/claude/typed-line-context.jsonl"),
        "help" => include_str!("../../../../tests/fixtures/claude/typed-line-help.jsonl"),
        "shell" => include_str!("../../../../tests/fixtures/claude/typed-line-shell.jsonl"),
        other => panic!("no recording of /{other}"),
    };
    let mut typed: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    for record in &mut typed {
        record["sessionId"] = json!(SESSION);
    }
    typed[0]["parentUuid"] = json!("d1");
    let mut records = at_rest();
    records.extend(typed);
    records
}

/// `/usage` and `/help`, as Claude Code 2.1.332 wrote them (T-2342): the echo and the output
/// both the system's `local_command` records, nothing the user wrote and no model after. They
/// begin no turn, so the window is at rest before them, after the echo and after the output,
/// and no time makes it in flight, though `usage` and `help` are in no list.
#[test]
fn a_usage_or_a_help_typed_at_an_idle_prompt_never_leaves_the_window_in_flight() {
    for line in ["usage", "help"] {
        let records = recorded(line);
        let at_rest_len = at_rest().len();
        assert_eq!(
            records.len(),
            at_rest_len + 2,
            "/{line}: the echo and the output"
        );
        assert!(records[at_rest_len..]
            .iter()
            .all(|record| record["type"] == "system" && record["subtype"] == "local_command"));
        for upto in at_rest_len..=records.len() {
            let mut stage = Stage::new();
            stage.write(&records[..upto]);
            for now_ms in [0, 86_400_000] {
                match &*stage.reader.look(&Options::default(), now_ms) {
                    Reading::Known(record) => {
                        assert_eq!(record.settlement, Settlement::Settled, "/{line}, {upto}")
                    }
                    other => panic!("/{line}: {other:?}"),
                }
            }
        }
    }
}

/// `/context`, as Claude Code 2.1.332 wrote it (T-2342): the system's echo and output, then a
/// `user` record (`isMeta`, `rowSource` `local`, a child of the output) holding the same
/// report as markdown for the model's next turn. No assistant record follows: no model was
/// called. That record asks nothing of the model, so it begins no turn: the window is at rest
/// at every record of the line and at every time, and the next turn begins and ends as any.
#[test]
fn a_context_typed_at_an_idle_prompt_calls_no_model_and_is_at_rest() {
    let records = recorded("context");
    let typed = &records[at_rest().len()..];
    assert_eq!(typed.len(), 3);
    assert_eq!(typed[2]["type"], "user");
    assert_eq!(typed[2]["isMeta"], true);
    assert_eq!(typed[2]["rowSource"], "local");
    assert!(records
        .iter()
        .all(|record| record["type"] != "assistant" || record["uuid"] == "a1"));
    for upto in at_rest().len()..=records.len() {
        let mut stage = Stage::new();
        stage.write(&records[..upto]);
        for now_ms in [0, 60_000, 86_400_000] {
            match &*stage.reader.look(&Options::default(), now_ms) {
                Reading::Known(record) => {
                    assert_eq!(record.settlement, Settlement::Settled, "{upto} records")
                }
                other => panic!("{other:?}"),
            }
        }
    }
    let mut next = records;
    next.push(user("u2", json!("n1"), json!("Hello again")));
    assert_eq!(settlement_of(&next), Settlement::InFlight);
    next.extend([
        assistant(
            "a2",
            "u2",
            json!("m2"),
            json!([text(json!("Hi"))]),
            json!("end_turn"),
        ),
        duration("d2", "a2"),
    ]);
    assert_eq!(settlement_of(&next), Settlement::Settled);
}

/// A report as the first thing a window has: no turn ended before it, so the transcript has
/// no item and no turn. The report adds nothing the look reads: still no items (the adapter
/// takes an empty transcript for a window at its prompt), nothing in flight, whatever the
/// start: the recorded rows, a root echo with a null parent, or another command's pair first.
#[test]
fn a_report_as_the_first_thing_in_a_window_leaves_the_transcript_as_empty_as_it_was() {
    let usage = recorded("usage");
    let context = recorded("context");
    let typed = |rows: &[Value]| rows[at_rest().len()..].to_vec();
    let mut root = typed(&context);
    root[0]["parentUuid"] = Value::Null;
    let mut after_usage = typed(&usage);
    after_usage.extend(typed(&context));
    for (name, records) in [
        ("as recorded", typed(&context)),
        ("root echo", root),
        ("usage first", after_usage),
    ] {
        for upto in 1..=records.len() {
            let record = record_of(&records[..upto]);
            assert!(record.items.is_empty(), "{name}, {upto} records");
            assert_ne!(record.settlement, Settlement::InFlight, "{name}, {upto}");
        }
    }
}

/// A `/context` report that arrives while a turn is under way, with a piece of the model's
/// answer between the command's output and its report: the report is still known by its
/// parent, dropped, and the answer's end ends the turn. The two recordings are the
/// repository's (`typed-line-shell.jsonl`, `typed-line-context.jsonl`); only their
/// interleaving is constructed (nothing records a `/context` typed during a turn).
#[test]
fn a_report_under_way_through_a_turn_with_the_models_answer_between_leaves_the_turn_as_it_was() {
    let shell = recorded("shell");
    let context = recorded("context");
    let at = at_rest().len();
    let typed_shell = &shell[at..];
    let answer = typed_shell
        .iter()
        .position(|record| record["type"] == "assistant")
        .unwrap();
    let mut records = shell[..at].to_vec();
    records.extend_from_slice(&typed_shell[..answer]);
    // The command's echo and output, then the answer's record, then the report.
    records.extend_from_slice(&context[at..at + 2]);
    assert_eq!(settlement_of(&records), Settlement::InFlight);
    records.push(typed_shell[answer].clone());
    assert_eq!(settlement_of(&records), Settlement::InFlight);
    records.push(context[at + 2].clone());
    records.extend_from_slice(&typed_shell[answer + 1..]);
    assert_eq!(settlement_of(&records), Settlement::Settled);
    let record = record_of(&records);
    assert!(
        record.items.iter().any(|item| item.role
            == crate::shared::record::reading::Role::Assistant
            && item.complete),
        "the shell turn's answer completed"
    );
}

/// The command records remembered are the last 64: the 65th forgets the first. A report whose
/// parent was forgotten reads as it did before the rule (a prompt, in flight: the stated
/// limit); one under any remembered record, the latest or not, is a report and at rest.
#[test]
fn a_report_is_known_by_its_parent_among_the_last_64_command_records() {
    let at = at_rest().len();
    let context = recorded("context");
    let report_under = |parent: &str| {
        let mut records = at_rest();
        for n in 0..65 {
            records.push(printed_by_the_system(&format!("cmd-{n}"), "d1", "x"));
        }
        let mut report = context[at + 2].clone();
        report["parentUuid"] = json!(parent);
        report["uuid"] = json!("report-1");
        records.push(report);
        settlement_of(&records)
    };
    assert_eq!(report_under("cmd-0"), Settlement::InFlight, "forgotten");
    for n in [1, 2, 30, 63, 64] {
        assert_eq!(
            report_under(&format!("cmd-{n}")),
            Settlement::Settled,
            "cmd-{n}"
        );
    }
}

/// The `/context` report with its parent, its marks and its flags changed by `fields`, in
/// place of the recorded one (the third record of the line).
fn context_with(fields: Value) -> Vec<Value> {
    let mut records = recorded("context");
    let report = records.len() - 1;
    records[report] = having(records[report].clone(), fields);
    records
}

/// What the guard is made of: a `user` record that is a command's report held for the model's
/// next turn has `isMeta` true, `rowSource` `local`, and the system's `local_command` output
/// as its parent. Each part alone, taken away, gives a record that may ask the model
/// something (a skill's text, the prompt of a scheduled task, a companion of a message), and
/// that stays in flight, as before.
#[test]
fn a_meta_record_that_lacks_a_part_of_the_reports_shape_still_opens_a_turn() {
    // 2.1.331 and before write no `rowSource` that is known to be on this record (none is
    // recorded): today's reading holds.
    let mut without_row_source = recorded("context");
    let last = without_row_source.len() - 1;
    without_row_source[last]
        .as_object_mut()
        .unwrap()
        .remove("rowSource");
    assert_eq!(settlement_of(&without_row_source), Settlement::InFlight);
    // Another row source value (constructed variations on the recorded report).
    for row_source in ["recorded", "harness"] {
        assert_eq!(
            settlement_of(&context_with(json!({ "rowSource": row_source }))),
            Settlement::InFlight,
            "{row_source}"
        );
    }
    // Not meta.
    assert_eq!(
        settlement_of(&context_with(json!({ "isMeta": false }))),
        Settlement::InFlight
    );
    // Only the parent changed (constructed): a child of a user's record.
    let mut companion = recorded("context");
    let n = companion.len();
    companion[n - 1]["parentUuid"] = json!("u1");
    assert_eq!(settlement_of(&companion), Settlement::InFlight);
    // Only the parent changed (constructed): a child of a system record that is no command's
    // output, the turn's duration.
    let mut under_a_duration = recorded("context");
    let n = under_a_duration.len();
    under_a_duration[n - 1]["parentUuid"] = json!("d1");
    assert_eq!(settlement_of(&under_a_duration), Settlement::InFlight);
}

/// A report of this shape that the model is called after (constructed: no recording shows a
/// command that does it): the turn begins at the first record
/// that shows the call, as for any other, and ends as any turn does. Until that record the
/// reader reads rest (Claude's own status covers that gap, see the window tests).
#[test]
fn a_report_of_a_command_followed_by_the_model_is_in_flight_from_the_models_record() {
    let mut records = recorded("context");
    let report = records.last().unwrap()["uuid"].clone();
    let report = report.as_str().unwrap().to_owned();
    assert_eq!(settlement_of(&records), Settlement::Settled);
    records.push(assistant(
        "a2",
        &report,
        json!("m2"),
        json!([{ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "ls" } }]),
        json!("tool_use"),
    ));
    assert_eq!(settlement_of(&records), Settlement::InFlight);
    records.push(user(
        "r2",
        json!("a2"),
        json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "x" }]),
    ));
    assert_eq!(settlement_of(&records), Settlement::InFlight);
    records.extend([
        assistant(
            "a3",
            "r2",
            json!("m3"),
            json!([text(json!("Done"))]),
            json!("end_turn"),
        ),
        duration("d3", "a3"),
    ]);
    assert_eq!(settlement_of(&records), Settlement::Settled);
}

/// The kinds of meta `user` record that the model is asked after, each stays in flight from
/// the record itself. **Constructed, not recorded:** the skill's text (`sourceToolUseID`, a
/// child of the tool result that loaded it), the prompt a scheduled task fires (a child of
/// the system's `scheduled_task_fire`) and the retry nudge are shapes no fixture of this
/// repository shows; the words are made up. The caveat before a typed command is recorded in
/// fixtures (`compact-cancelled.jsonl`, `v268-clear.jsonl`), but its `/plan` sequence here is
/// assembled.
#[test]
fn the_meta_records_the_model_is_asked_after_stay_in_flight() {
    // A skill's text, inside a turn under way (constructed, not recorded).
    let mut skill = vec![
        hello(),
        assistant(
            "a1",
            "u1",
            json!("m1"),
            json!([{ "type": "tool_use", "id": "t1", "name": "Skill", "input": {} }]),
            json!("tool_use"),
        ),
        user(
            "r1",
            json!("a1"),
            json!([{ "type": "tool_result", "tool_use_id": "t1", "content": "Launching" }]),
        ),
    ];
    skill.push(having(
        user(
            "s1",
            json!("r1"),
            json!("Helper notes for the model: the helper lives in /x"),
        ),
        json!({ "isMeta": true, "sourceToolUseID": "t1" }),
    ));
    assert_eq!(settlement_of(&skill), Settlement::InFlight);
    skill.extend([answer("a2", "s1"), duration("d2", "a2")]);
    assert_eq!(settlement_of(&skill), Settlement::Settled);
    // A scheduled task's prompt, at rest before it (constructed, not recorded).
    let mut fired = at_rest();
    fired.push(of_session(json!({
        "type": "system", "subtype": "scheduled_task_fire", "uuid": "f1", "parentUuid": "d1",
    })));
    fired.push(having(
        user(
            "p1",
            json!("f1"),
            json!("Look at the board and report what moved"),
        ),
        json!({ "isMeta": true, "rowSource": "recorded" }),
    ));
    assert_eq!(settlement_of(&fired), Settlement::InFlight);
    // The nudge after a call that was no call (constructed, not recorded).
    let mut retry = at_rest();
    retry.push(having(
        user(
            "p1",
            json!("d1"),
            json!("Your last call was not understood. Call again."),
        ),
        json!({ "isMeta": true }),
    ));
    assert_eq!(settlement_of(&retry), Settlement::InFlight);
    // The caveat and a command outside the list that is a prompt (`/plan <words>`).
    let mut prompt = at_rest();
    prompt.extend([
        caveat("k1", "d1"),
        typed_command("n1", "k1", "plan", "a plan"),
    ]);
    assert_eq!(settlement_of(&prompt), Settlement::InFlight);
}

/// `!echo hi`, as Claude Code 2.1.332 wrote it (T-2342, run 4): two `user` records
/// (`rowSource` "local", no `isMeta`: `<bash-input>` and `<bash-stdout>`, the second a child of
/// the first, which is a child of the turn before), then a turn of the model's own: the shell
/// line's output is sent to the model, which answered (`assistant`, `end_turn`), followed by the
/// stop hooks' summary and `turn_duration`. So it IS a turn: in flight from the first record to
/// the model's end, settled after it, and the record is never held open.
#[test]
fn a_shell_line_is_a_turn_the_model_answers_and_ends() {
    let records = recorded("shell");
    let typed = &records[at_rest().len()..];
    let kinds: Vec<&str> = typed
        .iter()
        .map(|record| record["type"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"assistant"), "{kinds:?}");
    assert_eq!(
        typed
            .iter()
            .filter(|record| record["type"] == "user")
            .count(),
        2
    );
    for record in typed.iter().filter(|record| record["type"] == "user") {
        assert_eq!(record["rowSource"], "local");
        assert!(record.get("isMeta").is_none());
    }
    let upto = |kind: &str| {
        let at = typed
            .iter()
            .rposition(|record| record["type"] == kind)
            .unwrap();
        at_rest().len() + at + 1
    };
    assert_eq!(
        settlement_of(&records[..upto("user")]),
        Settlement::InFlight
    );
    assert_eq!(
        settlement_of(&records[..upto("assistant")]),
        Settlement::InFlight
    );
    assert_eq!(settlement_of(&records), Settlement::Settled);
}

/// The rows of a field record of a chief's window (Claude Code 2.1.332, T-2388;
/// `typed-recap-after-a-compaction.jsonl`): a turn's end, a compaction at rest with its
/// attachments, then a typed `/recap` (the caveat, the echo, the system's output). The first
/// row of the file is the one before the turn's end (row 17, `turn_duration`).
fn recap_record() -> Vec<Value> {
    include_str!("../../../../tests/fixtures/claude/typed-recap-after-a-compaction.jsonl")
        .lines()
        .map(|line| {
            let mut record: Value = serde_json::from_str(line).unwrap();
            if record.get("sessionId").is_some() {
                record["sessionId"] = json!(SESSION);
            }
            record
        })
        .collect()
}

/// The window the owner left at rest on 2026-11-27 by typing `/recap`: at rest from the turn's
/// end through the compaction and its attachments, and at rest again at `/recap`'s output
/// (row 58) and every row after it, at every time. `/recap` is in the closed list
/// (`QUIET_COMMAND`); without it the echo read as a turn that never ended.
#[test]
fn a_recap_typed_after_a_compaction_is_at_rest_at_its_output() {
    let records = recap_record();
    assert_eq!(records.len(), 68);
    assert_eq!(records[16]["subtype"], "turn_duration");
    assert_eq!(records[57]["subtype"], "local_command");
    for upto in (17..=55).chain(58..=68) {
        let mut stage = Stage::new();
        stage.write(&records[..upto]);
        for now_ms in [0, 86_400_000] {
            match &*stage.reader.look(&Options::default(), now_ms) {
                Reading::Known(record) => {
                    assert_eq!(record.settlement, Settlement::Settled, "{upto} rows")
                }
                other => panic!("{upto} rows: {other:?}"),
            }
        }
    }
}

#[test]
fn final_308_local_commands_settle_only_at_their_own_output() {
    for name in ["config", "cost", "status", "doctor"] {
        let mut records = at_rest();
        records.push(caveat("c2", "d1"));
        records.push(typed_command("u2", "c2", name, ""));
        records.push(printed_by_the_system("o2", "u2", "local output"));
        assert_eq!(settlement_of(&records), Settlement::Settled, "{name}");
    }
}
