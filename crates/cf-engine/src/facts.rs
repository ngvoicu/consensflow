//! A question of fact in a member's window (design `leads`, section 8): a coordinator that does
//! not decide T-31 asks its window what it knows (`cf ask T-31 "…"`). It is taken only while
//! that window is open on T-31, in the generation [`Dispatcher::fact_window`] says; a fact not
//! yet in the window when that is no longer so is cancelled and its asker told
//! ([`Dispatcher::cancel_stale_facts`]), so no window is opened for one, and no later window of
//! the member is given one meant for an earlier.
//!
//! **The turn a fact begins is its asker's, never its task's.** The worker answers it with `cf
//! answer`, which reaches the asker as a message; what it writes in that turn is no result, no
//! report of a waiting or paused turn, no question to its giver and no earlier turn a later
//! result begins with. Every reader of a member's record for its task reads it with those turns
//! taken out ([`Dispatcher::without_facts`]): the turn's end, Finish, and a held task's window
//! that went on by itself.

use std::borrow::Cow;
use std::sync::Arc;

use cf_harness::contract::Observed;
use cf_harness::records::{Item, Reading, Role};
use cf_ledger::ParticipantView;

use crate::delivery_text::is_paste_of;
use crate::dispatcher::Dispatcher;
use crate::seams::EngineError;

impl Dispatcher {
    /// The generation of `participant`'s window open on T-`number` now: none where it has no
    /// window, or one that is closing, that never answered its open, that a failed Resume
    /// left, or that holds another task's work.
    pub fn fact_window(&self, participant: i64, number: i64) -> Option<i64> {
        let record = self.record(participant)?;
        let part = record.window.borrow();
        let pane = part.pane.as_ref()?;
        if part.retiring
            || part.abandoned.is_some()
            || part.failed_resume_window.is_some()
            || part.owner != Some(number)
        {
            return None;
        }
        i64::try_from(pane.generation).ok()
    }

    /// The facts to a member's window that may go no more, cancelled before anything is
    /// launched or delivered for it, each asker told.
    pub(crate) fn cancel_stale_facts(
        &self,
        participant: &ParticipantView,
    ) -> Result<(), EngineError> {
        if !participant.seat().is_member() {
            return Ok(());
        }
        let cancelled = self
            .seams
            .ledger
            .borrow_mut()
            .cancel_stale_facts(participant.id, &|number| {
                self.fact_window(participant.id, number)
            })?;
        if !cancelled.is_empty() {
            self.changed();
        }
        Ok(())
    }

    /// `observed` as a reader of the window's work on its task reads it: with every turn a
    /// fact began taken out, from the fact's paste to the next words the window was given.
    /// `observed` itself where the member was put no fact, or none of them is in its record.
    pub(crate) fn without_facts<'a>(
        &self,
        participant: &ParticipantView,
        observed: &'a Observed,
    ) -> Result<Cow<'a, Observed>, EngineError> {
        if !participant.seat().is_member() {
            return Ok(Cow::Borrowed(observed));
        }
        let facts = self.seams.ledger.borrow().facts_to(participant.id)?;
        if facts.is_empty() {
            return Ok(Cow::Borrowed(observed));
        }
        let Some(Reading::Known(record)) = observed.reading.as_deref() else {
            return Ok(Cow::Borrowed(observed));
        };
        let Some(kept) = without_fact_turns(&record.items, &facts) else {
            return Ok(Cow::Borrowed(observed));
        };
        let mut record = record.clone();
        // The places of the records stay one for one with the items kept.
        if let Some(places) = record.lines.places.as_mut() {
            if places.len() == record.items.len() {
                *places = kept.iter().map(|&at| places[at]).collect();
            }
        }
        record.items = kept.iter().map(|&at| record.items[at].clone()).collect();
        let mut kept = observed.clone();
        kept.reading = Some(Arc::new(Reading::Known(record)));
        Ok(Cow::Owned(kept))
    }
}

/// The indexes of `items` kept without the turns a paste of one of `facts` began: from that
/// paste up to the next words the window was given (a user's item that is no compaction's
/// summary: another paste, the person's words, a notice of its harness's that begins a turn).
/// None where no item is the paste of a fact.
pub(crate) fn without_fact_turns(items: &[Item], facts: &[i64]) -> Option<Vec<usize>> {
    let mut kept = Vec::with_capacity(items.len());
    let (mut skipping, mut any) = (false, false);
    for (at, item) in items.iter().enumerate() {
        if item.role == Role::User && !item.compaction {
            skipping = facts.iter().any(|&id| is_paste_of(&item.text, id, None));
            any |= skipping;
        }
        if !skipping {
            kept.push(at);
        }
    }
    any.then_some(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(role: Role, text: &str) -> Item {
        Item {
            id: Arc::from(text),
            role,
            text: Arc::from(text),
            complete: true,
            at: None,
            commentary: false,
            synthetic: false,
            compaction: false,
            detail: None,
        }
    }

    #[test]
    fn a_facts_turn_is_taken_out_up_to_the_next_words_the_window_was_given() {
        let items = vec![
            item(
                Role::User,
                "[ConsensFlow m-3 · T-1 · task from @chief]\nbuild it",
            ),
            item(Role::Assistant, "working on it"),
            item(
                Role::User,
                "[ConsensFlow m-9 · question from @lead-1]\nwhich branch?",
            ),
            item(Role::Tool, "m-10 answered @lead-1."),
            item(Role::Assistant, "told @lead-1 it is wt/a"),
            item(
                Role::User,
                "<task-notification>job ended</task-notification>",
            ),
            item(Role::Assistant, "the build passed"),
        ];
        let kept = without_fact_turns(&items, &[9]).expect("a fact's turn is in the record");
        let texts: Vec<&str> = kept.iter().map(|&at| &*items[at].text).collect();
        assert_eq!(
            texts,
            [
                "[ConsensFlow m-3 · T-1 · task from @chief]\nbuild it",
                "working on it",
                "<task-notification>job ended</task-notification>",
                "the build passed",
            ]
        );
        assert_eq!(
            without_fact_turns(&items, &[4]),
            None,
            "no fact's paste, no copy"
        );
    }
}
