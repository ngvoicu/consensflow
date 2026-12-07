//! A message its window has not taken, told once by the pass from the ledger (T-2542): a brief
//! handed over [`UNTAKEN_MS`] ago that its window's record has not shown, or a message whose
//! window could not be read for that long. The rules of `arrival` run inside the window's own
//! step, and a window whose step does not run, or whose reads keep failing, is told of by none of
//! them: this asks the ledger, whatever the window's step does. Whoever gave the task hears it
//! once, with the way on they have today, and the task's card says it to the person while it
//! lasts. A window at work, out, or waiting on a dialog is not told of here: its own rules say
//! it. Nor is a task the person paused, one waiting on its needs, or a message a harness took
//! into its own queue.

use cf_ledger::{MessageView, NewNote, ProjectView, TaskView};
use serde_json::{json, Value};

use crate::dispatcher::Dispatcher;
use crate::record::Record;
use crate::seams::EngineError;
use crate::windows::ActivityState;

/// How long a message waits, handed over and not shown, or its window unread, before it is told.
pub(crate) const UNTAKEN_MS: i64 = 5 * 60_000;

/// What has held a message back for [`UNTAKEN_MS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// Handed over, and the window's record has not shown it.
    Unshown,
    /// Its window could not be read.
    Unread,
}

/// One message its window has not taken.
struct Untaken {
    message: MessageView,
    task: Option<TaskView>,
    why: Why,
}

/// The words a notice of `message` is known by, whichever held it back: told once for both.
fn heads(message: &MessageView) -> [String; 2] {
    [
        format!("(m-{}) was handed to", message.id),
        format!("m-{} to @{} has waited", message.id, message.recipient),
    ]
}

/// What the message is called: a task's brief by its task, any other by itself.
fn subject(message: &MessageView) -> String {
    match message.task_number {
        Some(number) if message.kind == "task" => format!("T-{number}'s brief (m-{})", message.id),
        Some(number) => format!("m-{} (T-{number})", message.id),
        None => format!("m-{}", message.id),
    }
}

impl Dispatcher {
    /// The messages of `project` its windows have not taken: each at most once.
    fn untaken(&self, project: &ProjectView) -> Result<Vec<Untaken>, EngineError> {
        if project.state != "open" {
            return Ok(Vec::new());
        }
        let now = self.now();
        let handed = self.seams.ledger.borrow().handed_unshown(project.id)?;
        let mut found: Vec<Untaken> = Vec::new();
        for (id, at) in handed {
            let Some(message) = self.seams.ledger.borrow().message(id)? else {
                continue;
            };
            let unshown = message.kind == "task" && now - at >= UNTAKEN_MS;
            if let Some(why) = self.held_back_for(&message, unshown) {
                found.push(Untaken {
                    message,
                    task: None,
                    why,
                });
            }
        }
        // A window unread for long: its message may never have been handed over at all.
        for participant in &project.participants {
            let Some(record) = self.record(participant.id) else {
                continue;
            };
            let unread = record
                .delivery
                .borrow()
                .unread
                .filter(|unread| now - unread.first >= UNTAKEN_MS)
                .map(|unread| unread.message);
            let Some(id) = unread.filter(|id| found.iter().all(|it| it.message.id != *id)) else {
                continue;
            };
            let Some(message) = self.seams.ledger.borrow().message(id)? else {
                continue;
            };
            if message.state != "delivering" {
                continue;
            }
            if self.held_back_for(&message, false) == Some(Why::Unread) {
                found.push(Untaken {
                    message,
                    task: None,
                    why: Why::Unread,
                });
            }
        }
        let mut kept = Vec::with_capacity(found.len());
        for mut untaken in found {
            if let Some(number) = untaken.message.task_number {
                let task = self
                    .seams
                    .ledger
                    .borrow()
                    .task(project.id, number)?
                    .map(|thread| thread.task);
                // A task the person paused, or one waiting on its needs, is not waiting on its
                // window.
                if task.as_ref().is_some_and(|task| {
                    !matches!(task.state.as_str(), "queued" | "working")
                        || !task.blocked_by.is_empty()
                }) {
                    continue;
                }
                untaken.task = task;
            }
            kept.push(untaken);
        }
        Ok(kept)
    }

    /// Why `message`, on its way, is held back for long by its window, where it is one this
    /// notice is for: none for a window whose own rules say its wait (at work, out, a dialog,
    /// the chief's own launch, a harness's queue, a record told of already).
    fn held_back_for(&self, message: &MessageView, unshown: bool) -> Option<Why> {
        let record = self.record(message.recipient_id);
        if let Some(record) = &record {
            if !Self::untold_here(record, message.id) {
                return None;
            }
        }
        let activity = self.activity(message.recipient_id);
        if matches!(
            activity.state,
            ActivityState::Working | ActivityState::Out | ActivityState::Waiting
        ) {
            return None;
        }
        let unread = record.as_ref().is_some_and(|record| {
            record.delivery.borrow().unread.is_some_and(|unread| {
                unread.message == message.id && self.now() - unread.first >= UNTAKEN_MS
            })
        });
        if unread {
            Some(Why::Unread)
        } else if unshown {
            Some(Why::Unshown)
        } else {
            None
        }
    }

    /// Whether the window's own rules have not told of, or taken over, `message`.
    fn untold_here(record: &Record, message: i64) -> bool {
        record
            .delivery
            .borrow()
            .delivering
            .as_ref()
            .filter(|delivering| delivering.message == message)
            .is_none_or(|delivering| {
                !delivering.receipt_told && !delivering.queued && !delivering.chief
            })
    }

    /// Who hears of `message`: whoever gave its task, else the chief, else the person; the
    /// human where that is the window the message waits for, as a note to it would queue
    /// behind it (T-1989, 26).
    fn untaken_told(
        &self,
        message: &MessageView,
        task: Option<&TaskView>,
    ) -> Result<String, EngineError> {
        let to = match task
            .map(|task| task.requester.clone())
            .filter(|requester| *requester != message.recipient)
        {
            Some(requester) => requester,
            None => self.chief_or_human(message.project_id)?,
        };
        Ok(if to == message.recipient {
            "human".to_owned()
        } else {
            to
        })
    }

    /// The way on that exists today for `to`: the person's Reassign; a chief or a lead has no
    /// Reassign, and cancels the task and adds it again.
    fn way_on(to: &str, task: Option<&TaskView>) -> String {
        match task {
            Some(task) if to == "human" => format!(
                " If the window shows no work on it, Reassign T-{n} from its card: it starts again in a fresh window.",
                n = task.number
            ),
            Some(task) => format!(
                " If the window shows no work on it, cancel the task with `cf task cancel T-{n}` and add it again with `cf task add`: it starts in a fresh window.",
                n = task.number
            ),
            None => " Look at the window.".to_owned(),
        }
    }

    /// Tells whoever gave each message of the open projects its window has not taken, once.
    pub(crate) fn tell_untaken(&self, projects: &[ProjectView]) -> Result<(), EngineError> {
        for project in projects {
            for untaken in self.untaken(project)? {
                let Untaken { message, task, why } = untaken;
                let to = self.untaken_told(&message, task.as_ref())?;
                let Some(told) = project.participants.iter().find(|p| p.handle == to) else {
                    continue;
                };
                let said = {
                    let ledger = self.seams.ledger.borrow();
                    let mut said = false;
                    for head in heads(&message) {
                        said |= ledger.note_since(told.id, message.id, &head)?.is_some();
                    }
                    said
                };
                if said {
                    continue;
                }
                let minutes = UNTAKEN_MS / 60_000;
                let what = match why {
                    Why::Unshown => format!(
                        "{} was handed to @{}'s window {minutes} min ago, and its record has not shown it.",
                        subject(&message),
                        message.recipient
                    ),
                    Why::Unread => format!(
                        "{} to @{} has waited {minutes} min since its window could first not be read, and its record has not shown it.",
                        subject(&message),
                        message.recipient
                    ),
                };
                let body = format!("{what}{}", Self::way_on(&to, task.as_ref()));
                self.seams.ledger.borrow_mut().note(
                    project.id,
                    &NewNote {
                        from: None,
                        to,
                        task: message.task_number,
                        body,
                    },
                )?;
                self.changed();
            }
        }
        Ok(())
    }

    /// What the card of the task on `participant`'s lane says while its window has not taken
    /// its message: the task, and the words. None otherwise.
    pub fn untaken_on(&self, participant: i64) -> Result<Option<Value>, EngineError> {
        let Some(project) = self.project_of(participant)? else {
            return Ok(None);
        };
        Ok(self.untaken_for_board(&project)?.remove(&participant))
    }

    /// Compute the board's untaken notices once for the project, in ledger order.
    pub fn untaken_for_board(
        &self,
        project: &ProjectView,
    ) -> Result<std::collections::BTreeMap<i64, Value>, EngineError> {
        let minutes = UNTAKEN_MS / 60_000;
        let mut notices = std::collections::BTreeMap::new();
        for untaken in self.untaken(project)? {
            let Some(task) = untaken.task else { continue };
            let words = match untaken.why {
                Why::Unshown => format!("its window has not taken its brief in {minutes} min: Reassign to start it fresh"),
                Why::Unread => format!("its window could not be read for {minutes} min: Reassign to start it fresh"),
            };
            notices
                .entry(untaken.message.recipient_id)
                .or_insert_with(|| json!({ "task": task.number, "words": words }));
        }
        Ok(notices)
    }
}
