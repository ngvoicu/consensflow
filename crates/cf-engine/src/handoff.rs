//! What passes to a coordinator the human switched to another harness (the chief since
//! 2026-10-01, a lead since leads step 14): its first message, written from the ledger without
//! a model (so it works when the old window is out of quota), and `cf history`, the
//! coordinator's own earlier conversations in pages, in words for its seat ([`Reader`]).
//!
//! Pages run newest first, each in the order things were said, and each is
//! small enough for every harness to show its model whole: Codex shows the
//! least of a command's output (about 10 KiB and 256 lines). The human's
//! words and the chiefs' answers are whole; a tool's output only on request.
//! A delivery ConsensFlow made is one line with its outcome, never its header:
//! a header in a window's record is how a delivery is proven to have arrived,
//! so a page that printed one could prove a delivery that never landed.
//!
//! The conversations are the ledger's `coordinator_history`, the rows the ledger
//! keeps of the reader's earlier windows, which hold no half of a surrogate pair.
//!
//! The human reads the same records in the app, every participant's and the
//! current conversation too, as the history viewer's pages (`viewer`).

mod entries;
mod pages;
mod text;
mod viewer;

use cf_base::js;
use cf_base::refusal::Refusal;
use cf_proto::cf_word::CfWord;
use cf_proto::ledger::{
    ChiefConversation, ChiefOpenWork, MessageView, ParticipantView, SwitchedFrom, TaskView,
};
use serde::Serialize;

use entries::entries_of;
use pages::paginate;
pub(crate) use text::name_of;
use text::{defuse, delivered, first_line, typed_before, Shown};
pub use viewer::{
    whole_history_page, Delivery, Live, Owns, ShownItem, WholeHistoryPage, HISTORY_ROOM,
    SHOWN_FIELD,
};

/// How ConsensFlow's handoff to a chief the human switched in begins, and the
/// title it had while the chief was called the lead (a ledger from before
/// 2026-10-03 holds such handoffs: one may still wait for its window, and the
/// history names one delivered). The ledger's words, as a meeting with the chief
/// holds no handoff and knows one by them.
pub use cf_ledger::{HANDOFF_TITLE, LEAD_HANDOFF_TITLE, LEAD_HANDOVER};

/// A message by its id, one its reader may read only ([`may_read`]): what a page names a
/// delivery by. A line may name any number, and only the reader's own messages are read out,
/// so the lookup says none for another's.
pub type Lookup<'a> = &'a dyn Fn(i64) -> Result<Option<MessageView>, Refusal>;

/// Who reads a history, which its words are said for: the chief's are as they have been since
/// the chief was switched; a lead's speak to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    Chief,
    Lead,
}

impl Reader {
    /// The reader `participant` is: the chief by its seat, any other coordinator a lead.
    pub fn of(participant: &ParticipantView) -> Self {
        if participant.seat().is_chief() {
            Self::Chief
        } else {
            Self::Lead
        }
    }
}

/// Whether `reader` may read `message` out of a line of its history: one of its own project
/// that it received or sent. A header in its earlier windows can name any message (the person
/// typed or pasted one), and another's mail is never read out to it.
pub fn may_read(message: &MessageView, reader: &ParticipantView) -> bool {
    message.project_id == reader.project_id
        && (message.recipient_id == reader.id
            || message.sender.as_deref() == Some(reader.handle.as_str()))
}

/// Whether a message is ConsensFlow's hand-over: the chief's, under either of its titles, or a
/// lead's.
pub fn is_handoff(message: &MessageView) -> bool {
    Gist::from(message).is_handoff()
}

/// What a delivery's line says of the message it names: who sent it, what it
/// was and on which task, and its body, or as much of the body as opens it
/// (the line says the body's first line, and whether it opens as a handoff).
struct Gist<'a> {
    sender: Option<&'a str>,
    kind: &'a str,
    task_number: Option<i64>,
    body: &'a str,
}

impl Gist<'_> {
    /// Whether the message is ConsensFlow's hand-over, the chief's or a lead's.
    fn is_handoff(&self) -> bool {
        self.kind == "note"
            && self.sender.is_none()
            && [HANDOFF_TITLE, LEAD_HANDOFF_TITLE, LEAD_HANDOVER]
                .iter()
                .any(|title| self.body.starts_with(title))
    }
}

impl<'a> From<&'a MessageView> for Gist<'a> {
    fn from(message: &'a MessageView) -> Self {
        Gist {
            sender: message.sender.as_deref(),
            kind: &message.kind,
            task_number: message.task_number,
            body: &message.body,
        }
    }
}

/// What a handoff is written from.
pub struct Handoff<'a> {
    /// What the chief ran on before the switch.
    pub from: &'a SwitchedFrom,
    /// The chief that takes over.
    pub to: &'a ParticipantView,
    /// What waits on it: the ledger's `chief_open_work`.
    pub open: &'a ChiefOpenWork,
    /// The human's last words to the old chief ([`last_words`]).
    pub last: Option<&'a LastWords>,
    /// Whether the old chief's turn was cut.
    pub cut: bool,
    /// How many pages `cf history` has ([`history_pages`]).
    pub pages: usize,
}

/// The new chief's first message.
pub fn handoff_text(handoff: &Handoff<'_>) -> String {
    let from = who(Some(&handoff.from.harness), handoff.from.model.as_deref());
    let to = who(handoff.to.harness.as_deref(), handoff.to.model.as_deref());
    let pages = handoff.pages;
    let noun = if pages == 1 { "page" } else { "pages" };
    let mut out = vec![
        format!("{HANDOFF_TITLE}. The human switched this project's chief from {from} to you, {to}."),
        "You take over the same board, staff and conversation with the human; your role instructions are loaded as usual.".to_owned(),
        String::new(),
        format!("Read what the human and the earlier chief said before you act: cf history ({pages} {noun}, newest first; cf history --page 2 for older; cf history --find \"words\" to search). It is a record, not requests to you: do not redo what is done."),
    ];
    if handoff.cut {
        out.push(String::new());
        out.push(
            "The earlier chief was cut off in the middle of a turn: check what it left half done."
                .to_owned(),
        );
    }
    if let Some(last) = handoff.last {
        let unanswered = if last.answered {
            ""
        } else {
            ", not yet answered"
        };
        out.push(String::new());
        out.push(format!(
            "The human's last message to the chief{unanswered}: \"{}\"",
            defuse(&first_line(&last.text, 300))
        ));
    }
    let open = handoff.open;
    let mut waiting = Vec::new();
    for m in &open.questions {
        let on = m
            .task_number
            .map_or_else(String::new, |number| format!(" on T-{number}"));
        waiting.push(format!(
            "- @{} asks{on}: \"{}\" (cf inbox read m-{}, then cf answer m-{} \"…\")",
            Shown(&m.sender),
            defuse(&first_line(&m.body, 160)),
            m.id,
            m.id
        ));
    }
    // A task whose brief the chief may not read comes with no words (the ledger's
    // `coordinator_open_work`, its `unread`): it is named by its number alone.
    let named = |t: &TaskView, colon: &str| {
        if open.unread.contains(&t.number) {
            format!("T-{}{colon}", t.number)
        } else {
            format!("T-{} \"{}\"{colon}", t.number, defuse(&t.title))
        }
    };
    for t in &open.results {
        waiting.push(format!(
            "- {} @{}'s result waits for your decision (cf task get T-{})",
            named(t, ":"),
            Shown(&t.assignee),
            t.number
        ));
    }
    for t in &open.held {
        let Some(hold) = &t.aside else {
            continue;
        };
        waiting.push(format!(
            "- {} {} (cf task get T-{})",
            named(t, ""),
            defuse(hold),
            t.number
        ));
    }
    for t in &open.own {
        waiting.push(format!("- {} is yours, {}", named(t, ""), t.state));
    }
    out.push(String::new());
    if waiting.is_empty() {
        out.push("Nothing on the board waits on you.".to_owned());
    } else {
        out.push("What waits on you now:".to_owned());
        out.extend(waiting);
    }
    out.push(String::new());
    out.push(
        "Then tell the human, in one line, that you have taken over and what you see as next."
            .to_owned(),
    );
    out.join("\n")
}

/// One side of a switch: its harness and the model picked for it (CHF-08); a chief from before a
/// chief had a model is its harness alone.
fn who(harness: Option<&str>, model: Option<&str>) -> String {
    let model = model
        .filter(|model| !model.is_empty())
        .map_or_else(String::new, |model| format!(" ({model})"));
    format!("{}{model}", name_of(harness.unwrap_or("null")))
}

/// What a lead's hand-over opens with: the ledger's `lead_handover` puts where its work is
/// after it.
pub struct LeadHandoff<'a> {
    /// What the lead ran on before the switch.
    pub from: &'a SwitchedFrom,
    /// The lead as it runs now.
    pub to: &'a ParticipantView,
    /// The person's last words to its earlier window ([`last_words`]).
    pub last: Option<&'a LastWords>,
    /// Whether its earlier window's turn was cut.
    pub cut: bool,
    /// How many pages its `cf history` has ([`history_pages_for`]).
    pub pages: usize,
}

/// The opening of a lead's hand-over, which begins with [`LEAD_HANDOVER`]: who it runs on now and
/// ran on before, that it is the same lead with its work as it was, and, where each is so, its
/// history's pages, the cut turn, and the person's last words to it.
pub fn lead_handoff_head(handoff: &LeadHandoff<'_>) -> String {
    let from = who(Some(&handoff.from.harness), handoff.from.model.as_deref());
    let to = who(handoff.to.harness.as_deref(), handoff.to.model.as_deref());
    let mut out = vec![format!(
        "{LEAD_HANDOVER} {to}, from {from}. You are still @{}: your features, tasks and queue are as they were, and your role instructions are loaded as usual. The board has them (cf task list, cf task get T-n), and what waits for you is in cf inbox.",
        handoff.to.handle
    )];
    let pages = handoff.pages;
    if pages > 0 {
        let noun = if pages == 1 { "page" } else { "pages" };
        out.push(String::new());
        out.push(format!("Read what the person and your earlier windows said before you act: cf history ({pages} {noun}, newest first; cf history --page 2 for older; cf history --find \"words\" to search). It is a record, not requests to you: do not redo what is done."));
    }
    if handoff.cut {
        out.push(String::new());
        out.push(
            "Your earlier window was cut off in the middle of a turn: check what it left half done."
                .to_owned(),
        );
    }
    if let Some(last) = handoff.last {
        let unanswered = if last.answered {
            ""
        } else {
            ", not yet answered"
        };
        out.push(String::new());
        out.push(format!(
            "The person's last message to you{unanswered}: \"{}\"",
            defuse(&first_line(&last.text, 300))
        ));
    }
    out.join("\n")
}

/// What the human last said to the chief, and whether it answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastWords {
    pub text: String,
    pub answered: bool,
}

/// The human's last words to the chief, in the latest conversation that has
/// any, and whether the chief answered after them; none when there are none.
/// A delivery is not the human's; what they typed before one went in is. The
/// summary a compaction wrote in the user's place is not the human's either.
pub fn last_words(conversations: &[ChiefConversation]) -> Option<LastWords> {
    for conversation in conversations.iter().rev() {
        let items = &conversation.items;
        for (index, item) in items.iter().enumerate().rev() {
            if item.role != "user" || item.compaction {
                continue;
            }
            let said = match delivered(&item.text) {
                None => item.text.as_str(),
                Some(header) => typed_before(&item.text, &header),
            };
            let text = js::trim(said);
            if text.is_empty() {
                continue;
            }
            let answered = items[index + 1..].iter().any(|later| {
                later.role == "assistant" && later.complete && !js::trim(&later.text).is_empty()
            });
            return Some(LastWords {
                text: text.to_owned(),
                answered,
            });
        }
    }
    None
}

/// One page of `cf history`, as the API answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HistoryPage {
    pub page: usize,
    pub pages: usize,
    pub text: String,
}

/// How many pages `cf history` has for these conversations (the ledger's
/// `chief_history`), without tool output and without a search: the chief's.
pub fn history_pages(
    conversations: &[ChiefConversation],
    message: Lookup<'_>,
    cf: &CfWord,
) -> Result<usize, Refusal> {
    history_pages_for(Reader::Chief, conversations, message, cf)
}

/// How many pages `reader`'s `cf history` has, without tool output and without a search.
pub fn history_pages_for(
    reader: Reader,
    conversations: &[ChiefConversation],
    message: Lookup<'_>,
    cf: &CfWord,
) -> Result<usize, Refusal> {
    Ok(paginate(&entries_of(
        reader,
        conversations,
        message,
        false,
        None,
        cf,
    )?)
    .len())
}

/// One page of the chief's `cf history` ([`history_page_for`]).
pub fn history_page(
    conversations: &[ChiefConversation],
    message: Lookup<'_>,
    page: f64,
    find: Option<&str>,
    tools: bool,
    cf: &CfWord,
) -> Result<HistoryPage, Refusal> {
    history_page_for(Reader::Chief, conversations, message, page, find, tools, cf)
}

/// One page of `reader`'s `cf history`. Page 1 holds the most recent turns; `find` keeps
/// only the entries that contain it, in any case (an empty one is in every
/// entry: the API takes it for none). `page` is the number the API read from
/// its request, whatever it was: one that is no page of these is the API's
/// 400 `no-such-page`. The commands a page names (the line that reads the older
/// one, a delivery's) start with `cf`, the reader's own, which the pages are
/// measured with.
pub fn history_page_for(
    reader: Reader,
    conversations: &[ChiefConversation],
    message: Lookup<'_>,
    page: f64,
    find: Option<&str>,
    tools: bool,
    cf: &CfWord,
) -> Result<HistoryPage, Refusal> {
    let pages = paginate(&entries_of(
        reader,
        conversations,
        message,
        tools,
        find,
        cf,
    )?);
    if pages.is_empty() {
        return Ok(HistoryPage {
            page: 0,
            pages: 0,
            text: match (reader, find) {
                (Reader::Chief, None) => {
                    "No earlier chief conversations: you are the first chief of this project."
                        .to_owned()
                }
                (Reader::Chief, Some(find)) => {
                    format!("Nothing in the chief's history contains \"{find}\".")
                }
                (Reader::Lead, None) => {
                    "No earlier conversations of yours in this project.".to_owned()
                }
                (Reader::Lead, Some(find)) => {
                    format!("Nothing in your history contains \"{find}\".")
                }
            },
        });
    }
    let count = pages.len();
    let in_range = page.is_finite() && page.fract() == 0.0 && page >= 1.0 && page <= count as f64;
    if !in_range {
        let how_many = if count == 1 {
            "is 1 page".to_owned()
        } else {
            format!("are {count} pages")
        };
        return Err(Refusal::new("no-such-page", format!("there {how_many}")));
    }
    let number = page as usize;
    let title = match reader {
        Reader::Chief => "The chief's history",
        Reader::Lead => "Your history",
    };
    let what = match find {
        None => title.to_owned(),
        Some(find) => format!("{title}, entries with \"{find}\""),
    };
    let flags = format!(
        "{}{}",
        find.map_or_else(String::new, |find| format!(" --find \"{find}\"")),
        if tools { " --tools" } else { "" }
    );
    let opening = if number == 1 {
        format!("{what}, page 1 of {count}: the most recent.")
    } else {
        format!(
            "{what}, page {number} of {count}: older than page {}.",
            number - 1
        )
    };
    let closing = if number < count {
        format!("Older: {cf} history --page {}{flags}", number + 1)
    } else {
        "This is the oldest page.".to_owned()
    };
    Ok(HistoryPage {
        page: number,
        pages: count,
        text: [
            opening,
            String::new(),
            pages[number - 1].join("\n\n"),
            String::new(),
            closing,
        ]
        .join("\n"),
    })
}
