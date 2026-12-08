//! The roster's news (leads step 11c, `architecture/leads.md` section 9): a coordinator is told
//! once, at its next rest, of a change to what its own role text names, and of nothing else. One
//! case a cell of the audience table: the chief, the lead changed and the other lead, each
//! counted by the notes of its role that went in (delivered or read). Each coordinator's text
//! names the leads with what each leads, as the real texts do (`FakeRoles::with_scopes`).

use cf_engine::delivery_text::delivery_text;
use cf_engine::testing::Context;
use cf_harness::records::Role;
use cf_ledger::{
    Handover, MemberEdit, MessageView, NewChief, NewLead, NewMember, ProjectView, Read,
};
use cf_proto::cf_word::{CfWord, Shell};
use serde_json::json;

use super::{passes, role_notes, says, RULES};

/// The chief's, lead-1's and lead-2's notes of their roles.
type Counts = (usize, usize, usize);

struct Roster {
    context: Context,
    project: ProjectView,
    chief: i64,
    first: i64,
    second: i64,
}

impl Roster {
    /// A project of the chief, zeus a standard worker, and two leads, each window opened and at
    /// rest.
    fn new() -> Self {
        let context = Context::new();
        context.roles.with_scopes.set(true);
        let project = context
            .open_project(json!({
                "directory": "/work/app",
                "name": "app",
                "chief": { "harness": "claude-code", "model": "diana" },
                "staff": [{ "agent": "zeus", "harness": "claude-code", "roles": ["worker"], "tier": "standard" }],
            }))
            .unwrap()
            .expect("the project");
        let first = lead(&context, project.id, "payment reports");
        let second = lead(&context, project.id, "mobile");
        for handle in ["lead-1", "lead-2"] {
            context.note(project.id, "human", handle, "Read the board.");
        }
        Self::settle(&context);
        let chief = context.id(project.id, "chief");
        let roster = Self {
            context,
            project,
            chief,
            first,
            second,
        };
        roster.at_rest();
        roster
    }

    /// Every window answers what it was given, and the looks go on, until nothing is on its way.
    fn settle(context: &Context) {
        for _ in 0..4 {
            passes(context);
            for handle in ["chief", "lead-1", "lead-2"] {
                context.adapter.answer(handle, "Read.");
            }
        }
        passes(context);
    }

    fn at_rest(&self) {
        for id in [self.chief, self.first, self.second] {
            assert_eq!(
                self.context.dispatcher.activity(id).state,
                cf_engine::ActivityState::Idle
            );
        }
    }

    fn counts(&self) -> Counts {
        let count = |id| self.went_in(id).len();
        (count(self.chief), count(self.first), count(self.second))
    }

    /// The notes of `participant`'s role that went in: delivered or read, never one queued or
    /// withdrawn.
    fn went_in(&self, participant: i64) -> Vec<MessageView> {
        role_notes(&self.context, participant)
            .into_iter()
            .filter(|note| note.state == "delivered" || note.state == "read")
            .collect()
    }

    /// What each was told after `change`, at its next rest: its notes since.
    fn told_after(&self, change: impl FnOnce(&Self)) -> Counts {
        let before = self.counts();
        change(self);
        Self::settle(&self.context);
        let after = self.counts();
        (after.0 - before.0, after.1 - before.1, after.2 - before.2)
    }

    fn change_lead(&self, lead: i64, scope: Option<&str>, own_hands: Option<bool>) {
        self.context
            .ledger
            .borrow_mut()
            .change_lead(self.project.id, lead, scope, own_hands)
            .unwrap();
    }

    fn joins(&self, role: &str, tier: &str) {
        self.context
            .ledger
            .borrow_mut()
            .add_member(self.project.id, &member(role, tier))
            .unwrap();
    }

    fn sql(&self, statement: &str, id: i64) {
        self.context
            .ledger
            .borrow()
            .sqlite()
            .execute(statement, [id])
            .unwrap();
    }
}

fn lead(context: &Context, project: i64, scope: &str) -> i64 {
    context
        .ledger
        .borrow_mut()
        .add_lead(
            project,
            &NewLead {
                harness: "claude-code".to_owned(),
                model: None,
                effort: None,
                model_name: None,
                scope: scope.to_owned(),
                own_hands: false,
            },
        )
        .unwrap()
        .id
}

fn member(role: &str, tier: &str) -> NewMember {
    NewMember {
        model: None,
        effort: None,
        model_name: Some(format!("{role}-{tier}")),
        harness: "claude-code".to_owned(),
        designer: false,
        roles: vec![role.to_owned()],
        tier: tier.to_owned(),
    }
}

#[test]
fn a_lead_made_is_told_to_the_chief_and_the_other_leads() {
    let roster = Roster::new();
    let told = roster.told_after(|roster| {
        lead(&roster.context, roster.project.id, "billing");
    });
    assert_eq!(told, (1, 1, 1));
    roster.context.close();
}

#[test]
fn a_lead_removed_is_told_to_the_chief_and_the_other_leads() {
    let roster = Roster::new();
    let told = roster.told_after(|roster| {
        roster.sql(
            "UPDATE participant SET left_at = '2026-12-06T09:00:00.000Z' WHERE id = ?",
            roster.second,
        );
    });
    // The lead that left has no window to tell; the sibling that stays is told.
    assert_eq!(told, (1, 1, 0));
    roster.context.close();
}

/// Whether the project has a chief is in every lead's text: a chief gone, as the ledger's view
/// then says, is told to each lead.
#[test]
fn a_chief_gone_is_told_to_every_lead() {
    let roster = Roster::new();
    let told = roster.told_after(|roster| {
        roster.sql(
            "UPDATE participant SET left_at = '2026-12-06T09:00:00.000Z' WHERE id = ?",
            roster.chief,
        );
    });
    assert_eq!((told.1, told.2), (1, 1));
    roster.context.close();
}

#[test]
fn what_a_lead_leads_is_told_to_the_chief_that_lead_and_the_other_leads() {
    let roster = Roster::new();
    let told = roster.told_after(|roster| {
        roster.change_lead(roster.first, Some("payment reports and refunds"), None);
    });
    assert_eq!(told, (1, 1, 1));
    roster.context.close();
}

#[test]
fn a_lead_s_own_hands_is_told_to_the_chief_and_that_lead_and_not_the_other() {
    let roster = Roster::new();
    let told = roster.told_after(|roster| roster.change_lead(roster.first, None, Some(true)));
    assert_eq!(told, (1, 1, 0));
    roster.context.close();
}

#[test]
fn a_role_held_or_emptied_is_told_to_the_chief_and_every_lead() {
    let roster = Roster::new();
    assert_eq!(
        roster.told_after(|roster| roster.joins("reviewer", "standard")),
        (1, 1, 1)
    );
    assert_eq!(
        roster.told_after(|roster| {
            roster
                .context
                .ledger
                .borrow_mut()
                .remove_member(roster.project.id, "reviewer-standard")
                .unwrap();
        }),
        (1, 1, 1)
    );
    roster.context.close();
}

#[test]
fn the_rules_for_the_staff_are_told_to_the_chief_and_every_lead() {
    let roster = Roster::new();
    let told = roster.told_after(|roster| {
        roster
            .context
            .ledger
            .borrow_mut()
            .set_staff_rules(roster.project.id, Some(RULES))
            .unwrap();
    });
    assert_eq!(told, (1, 1, 1));
    roster.context.close();
}

/// The specs are the chief's: a lead's text has none.
#[test]
fn the_project_s_specs_are_told_to_the_chief_alone() {
    let roster = Roster::new();
    let told = roster.told_after(|roster| {
        says(
            &roster.context,
            roster.project.id,
            Some(true),
            "docs/specs",
            None,
        );
    });
    assert_eq!(told, (1, 0, 0));
    roster.context.close();
}

#[test]
fn one_slot_of_a_held_role_is_told_to_nobody() {
    let roster = Roster::new();
    assert_eq!(
        roster.told_after(|roster| roster.joins("worker", "light")),
        (0, 0, 0)
    );
    roster.context.close();
}

#[test]
fn a_member_s_model_effort_backup_or_vacation_is_told_to_nobody() {
    let roster = Roster::new();
    // An edit names the member after the model it runs on: the backup and the Vacation are of
    // that name.
    let mut name = String::new();
    assert_eq!(
        roster.told_after(|roster| {
            name = roster
                .context
                .ledger
                .borrow_mut()
                .edit_member(
                    roster.project.id,
                    "zeus",
                    &MemberEdit {
                        harness: "claude-code".to_owned(),
                        model: Some("claude-opus-5".to_owned()),
                        effort: Some("high".to_owned()),
                        model_name: None,
                        tier: "standard".to_owned(),
                    },
                )
                .unwrap()
                .handle;
        }),
        (0, 0, 0)
    );
    let backup = |roster: &Roster| {
        roster
            .context
            .ledger
            .borrow_mut()
            .add_backup(roster.project.id, &name, &member("worker", "standard"))
            .unwrap();
    };
    assert_eq!(roster.told_after(backup), (0, 0, 0));
    let vacation = |roster: &Roster| {
        roster
            .context
            .ledger
            .borrow_mut()
            .send_on_vacation(roster.project.id, &name, &[])
            .unwrap();
    };
    assert_eq!(roster.told_after(vacation), (0, 0, 0));
    let back = |roster: &Roster| {
        roster
            .context
            .ledger
            .borrow_mut()
            .bring_back(roster.project.id, &name)
            .unwrap();
    };
    assert_eq!(roster.told_after(back), (0, 0, 0));
    roster.context.close();
}

/// A coordinator's model and effort, then its harness (Pi, one the engine has an adapter for, so
/// a note would be written if the news compared it), are told to nobody; the looks still tell
/// the next change of the roster.
#[test]
fn a_coordinator_s_harness_model_or_effort_is_told_to_nobody() {
    let roster = Roster::new();
    let told = roster.told_after(|roster| {
        for id in [roster.chief, roster.first] {
            roster.sql(
                "UPDATE participant SET model = 'claude-opus-5', effort = 'high' WHERE id = ?",
                id,
            );
        }
    });
    assert_eq!(told, (0, 0, 0));
    let told = roster.told_after(|roster| {
        for id in [roster.chief, roster.first] {
            roster.sql(
                "UPDATE participant SET harness = 'pi', model = 'anthropic/claude-opus-5', effort = 'low' WHERE id = ?",
                id,
            );
        }
    });
    assert_eq!(told, (0, 0, 0));
    let told = roster.told_after(|roster| roster.change_lead(roster.second, Some("tablets"), None));
    assert_eq!(told, (1, 1, 1));
    roster.context.close();
}

/// A change while the windows are at work is told once, at each one's next rest; one changed
/// back before its note went in is told to nobody.
#[test]
fn a_change_at_work_is_told_once_at_rest_and_one_changed_back_not_at_all() {
    let roster = Roster::new();
    let at_work = |roster: &Roster| {
        for handle in ["chief", "lead-1", "lead-2"] {
            roster
                .context
                .note(roster.project.id, "human", handle, "Look again.");
        }
        for _ in 0..4 {
            passes(&roster.context);
        }
        for id in [roster.chief, roster.first, roster.second] {
            assert_eq!(
                roster.context.dispatcher.activity(id).state,
                cf_engine::ActivityState::Working
            );
        }
    };
    let told = roster.told_after(|roster| {
        at_work(roster);
        roster.change_lead(roster.first, Some("refunds"), None);
        passes(&roster.context);
        roster.change_lead(roster.first, Some("refunds and invoices"), None);
        passes(&roster.context);
    });
    assert_eq!(told, (1, 1, 1));
    // The one note says the scope as it was at the rest, not the one in between.
    for id in [roster.chief, roster.first, roster.second] {
        let note = roster.went_in(id).pop().expect("its note");
        assert!(
            note.body.contains("leads: refunds and invoices"),
            "{}",
            note.body
        );
        assert!(!note.body.contains("leads: refunds\n"), "{}", note.body);
    }
    let told = roster.told_after(|roster| {
        at_work(roster);
        roster.change_lead(roster.first, Some("chargebacks"), None);
        passes(&roster.context);
        roster.change_lead(roster.first, Some("refunds and invoices"), None);
        passes(&roster.context);
    });
    assert_eq!(told, (0, 0, 0));
    roster.context.close();
}

/// What a lead leads is the person's words: a scope that names `cf` commands reaches each note
/// verbatim (a note of a role is never made the window's `cf`: `MessageView::role`,
/// `delivery_text`), a long one makes the note print in parts that put together are its body, and
/// the ledger takes the reads of those parts by that count, the note read only after the last.
#[test]
fn a_scope_s_own_cf_words_reach_each_note_verbatim_and_its_parts_are_read_by_their_count() {
    let roster = Roster::new();
    let scope = format!(
        "Docs.{}",
        "\n\nKeep `cf staff`, cf task list and {{cf}} as written, word for word.".repeat(500)
    );
    assert!(scope.len() > 30_000);
    let told = roster.told_after(|roster| roster.change_lead(roster.first, Some(&scope), None));
    assert_eq!(told, (1, 1, 1));
    let cf = CfWord::new("/opt/consensflow/bin/cf", Shell::Posix);
    assert_ne!(cf.in_text(&scope), scope);
    for id in [roster.chief, roster.first, roster.second] {
        let note = roster.went_in(id).pop().expect("a note of its role");
        assert!(note.role, "{note:?}");
        assert!(note.body.contains(&scope));
        // A role's words go in as they were built, whatever the window's `cf`.
        let preview = delivery_text(&note, &[], &cf);
        assert!(!preview.contains("/opt/consensflow/bin/cf staff"));
        assert!(
            preview.contains("Keep `cf staff`, cf task list and {{cf}} as written"),
            "{preview}"
        );
        let parts = cf_base::role_read::role_parts(&note.body);
        assert!(parts.len() >= 2, "{} parts", parts.len());
        assert_eq!(
            parts.iter().map(|part| part.words).collect::<String>(),
            note.body
        );
        let of = parts.len();
        let mut ledger = roster.context.ledger.borrow_mut();
        // Another count is refused, and reads nothing.
        assert!(ledger
            .receive_read_part(id, note.id, 1, of + 1, Read::Inbox, &cf)
            .is_err());
        for part in 1..=of {
            assert_ne!(ledger.message(note.id).unwrap().unwrap().state, "read");
            ledger
                .receive_read_part(id, note.id, part, of, Read::Inbox, &cf)
                .unwrap();
        }
        assert_eq!(ledger.message(note.id).unwrap().unwrap().state, "read");
    }
    roster.context.close();
}

// ─── A removal told by its handover summary (leads step 10c) ─────────────────────────────────
//
// Each inheritor of a removal is told by its summary, which says the coordinators as they are
// after it: the roster's news leaves that removal out of what the inheritor was told while the
// summary is on its way or was had. A lost summary tells nothing and leaves the news as it was;
// a coordinator that inherited nothing hears of the removal by its role, as the (1, 1, 0) rule
// of 11c says; a lead or a chief added since compares as always.

impl Roster {
    /// The person removes `who`, the rest to `rest` (the default where none): its summaries.
    fn remove(&self, who: i64, rest: Option<&str>) -> Vec<MessageView> {
        self.context
            .remove_coordinator(
                self.project.id,
                who,
                Handover {
                    features: Vec::new(),
                    rest: rest.map(str::to_owned),
                },
            )
            .expect("removed")
            .notes
    }

    /// How many times `message` went into a window: the user turns that carry its header.
    fn pasted(&self, handle: &str, message: i64) -> usize {
        let header = format!("[ConsensFlow m-{message} ");
        self.context.adapter.try_agent(handle).map_or(0, |agent| {
            agent
                .items
                .iter()
                .filter(|item| item.role == Role::User && item.text.starts_with(&header))
                .count()
        })
    }
}

#[test]
fn a_lead_removed_is_told_to_its_inheritor_by_the_summary_alone_and_to_the_other_lead_by_its_role()
{
    let roster = Roster::new();
    let mut summaries = Vec::new();
    let told = roster.told_after(|roster| summaries = roster.remove(roster.second, None));
    assert_eq!(told, (0, 1, 0), "the chief inherits: its summary says it");
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].recipient_id, roster.chief);
    assert_eq!(roster.pasted("chief", summaries[0].id), 1);
    // Had, the summary still says it: later rests tell nothing more.
    let again = roster.told_after(|_| {});
    assert_eq!(again, (0, 0, 0));
    roster.context.close();
}

#[test]
fn a_lead_that_inherits_is_told_by_the_summary_and_the_chief_by_its_role() {
    let roster = Roster::new();
    let mut summaries = Vec::new();
    let told = roster.told_after(|roster| summaries = roster.remove(roster.second, Some("lead-1")));
    assert_eq!(told, (1, 0, 0));
    assert_eq!(summaries[0].recipient_id, roster.first);
    assert_eq!(roster.pasted("lead-1", summaries[0].id), 1);
    roster.context.close();
}

/// A summary still waiting when its inheritor comes to rest with nothing handed to it (held at
/// a gate here, as no summary is now: the state the window's rest can meet it in) says the
/// removal: the role's news at that rest leaves the removal out, and the summary, let go, goes
/// in once.
#[test]
fn a_summary_still_waiting_at_the_inheritor_s_rest_leaves_the_removal_out_of_its_role_s_news() {
    let roster = Roster::new();
    roster.context.adapter.busy("chief");
    let summaries = roster.remove(roster.second, None);
    passes(&roster.context);
    assert_eq!(roster.context.message(summaries[0].id).state, "queued");
    roster.sql(
        "UPDATE message SET state = 'gated' WHERE id = ?",
        summaries[0].id,
    );
    let before = roster.counts();
    roster.context.adapter.answer("chief", "Done.");
    Roster::settle(&roster.context);
    let after = roster.counts();
    assert_eq!(
        after.0 - before.0,
        0,
        "the waiting summary says it, not the role's news"
    );
    assert_eq!(roster.pasted("chief", summaries[0].id), 0);
    roster.sql(
        "UPDATE message SET state = 'queued' WHERE id = ?",
        summaries[0].id,
    );
    Roster::settle(&roster.context);
    assert_eq!(roster.pasted("chief", summaries[0].id), 1);
    assert_eq!(roster.counts().0, after.0, "and nothing more of it after");
    roster.context.close();
}

/// A summary lost before it went in told nothing: its inheritor hears of the removal by its
/// role, as one that inherited nothing does.
#[test]
fn a_lost_summary_leaves_the_removal_to_the_role_s_news() {
    let roster = Roster::new();
    roster.context.adapter.busy("chief");
    let summaries = roster.remove(roster.second, None);
    passes(&roster.context);
    assert_eq!(roster.context.message(summaries[0].id).state, "queued");
    roster.sql(
        "UPDATE message SET state = 'failed', reason = 'gave up' WHERE id = ?",
        summaries[0].id,
    );
    let before = roster.counts();
    roster.context.adapter.answer("chief", "Done.");
    Roster::settle(&roster.context);
    let after = roster.counts();
    assert_eq!(after.0 - before.0, 1, "the chief is told by its role");
    assert_eq!(roster.pasted("chief", summaries[0].id), 0);
    roster.context.close();
}

/// A change while the summary waits is told by the role's news, and nothing of the role's news
/// withdraws the summary: it goes in once.
#[test]
fn a_change_while_the_summary_waits_is_told_and_the_summary_is_never_withdrawn() {
    let roster = Roster::new();
    roster.context.adapter.busy("chief");
    let summaries = roster.remove(roster.second, None);
    roster.change_lead(roster.first, Some("payments and refunds"), None);
    passes(&roster.context);
    roster.context.adapter.answer("chief", "Done.");
    let before = roster.counts();
    Roster::settle(&roster.context);
    // Changed back and again while the chief works: a note of its role that waits is withdrawn
    // as ever, and the summary is not.
    roster.change_lead(roster.first, Some("payment reports"), None);
    Roster::settle(&roster.context);
    let after = roster.counts();
    assert!(
        after.0 > before.0,
        "the scope's change is told to the chief"
    );
    let summary = roster.context.message(summaries[0].id);
    assert!(
        summary.state == "delivered" || summary.state == "read",
        "{}",
        summary.state
    );
    assert_eq!(roster.pasted("chief", summaries[0].id), 1, "once");
    roster.context.close();
}

/// The chief removed: the lead that inherits is told by its summary, the other lead by its
/// role; a chief added after it is news to both, as any chief added is.
#[test]
fn a_chief_removed_then_one_added_the_summary_tells_its_inheritor_and_the_new_chief_is_news_to_every_lead(
) {
    let roster = Roster::new();
    let mut summaries = Vec::new();
    let told = roster.told_after(|roster| summaries = roster.remove(roster.chief, None));
    assert_eq!((told.1, told.2), (0, 1), "lead-1, the lowest, inherits");
    assert_eq!(summaries[0].recipient_id, roster.first);
    let told = roster.told_after(|roster| {
        roster
            .context
            .add_chief(
                roster.project.id,
                NewChief {
                    harness: "claude-code".to_owned(),
                    model: Some("diana".to_owned()),
                    effort: None,
                    model_name: None,
                },
                None,
            )
            .expect("a chief after the chief");
    });
    assert_eq!(
        (told.1, told.2),
        (1, 1),
        "a new chief is news to every lead"
    );
    roster.context.close();
}
