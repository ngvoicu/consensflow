//! The person removes a coordinator (leads step 10c, `[LEAD-18]`; `leads-removal-handover`
//! section 6, leads section 7): one retirement, and no message typed twice. The engine holds the
//! coordinator's record alone, closes its window (settling what was on its way), then one ledger
//! write hands everything over; a request the write would refuse closes no window, a window the
//! host will not close refuses the removal with nothing of it written, a second removal of the
//! same coordinator is refused as one that left, and a launch asked for before the removal opens
//! no window.

use cf_engine::testing::Context;
use cf_harness::records::Role;
use cf_ledger::{Handover, NewLead};

fn passes(c: &Context) {
    for _ in 0..6 {
        c.pass().unwrap();
    }
}

fn new_lead(scope: &str) -> NewLead {
    NewLead {
        harness: "claude-code".to_owned(),
        model: Some("claude-opus-5".to_owned()),
        effort: None,
        model_name: None,
        scope: scope.to_owned(),
        own_hands: false,
    }
}

/// A project of the chief, zeus and lead-1, the two coordinators' windows up and at rest.
struct Two {
    c: Context,
    project: i64,
    chief: i64,
    lead: i64,
}

fn two() -> Two {
    let c = Context::new();
    let project = c.with_staff(&["zeus"]).id;
    passes(&c);
    let lead = c.add_lead(project, new_lead("the reports")).unwrap().id;
    passes(&c);
    let chief = c.id(project, "chief");
    let two = Two {
        c,
        project,
        chief,
        lead,
    };
    two.settle();
    assert!(
        two.c.dispatcher.pane(two.chief).is_some(),
        "the chief is up"
    );
    assert!(two.c.dispatcher.pane(two.lead).is_some(), "lead-1 is up");
    two
}

impl Two {
    /// Every coordinator's window answers what it was given, until nothing is on its way.
    fn settle(&self) {
        for _ in 0..4 {
            passes(&self.c);
            for handle in ["chief", "lead-1"] {
                if self.c.adapter.try_agent(handle).is_some() {
                    self.c.adapter.answer(handle, "Read.");
                }
            }
        }
        passes(&self.c);
    }

    fn count(&self, sql: &str) -> i64 {
        self.c
            .ledger
            .borrow()
            .sqlite()
            .query_row(sql, [], |row| row.get(0))
            .unwrap()
    }

    /// Whether lead-1 is still in the project, by its row.
    fn lead_in(&self) -> bool {
        self.count(&format!(
            "SELECT COUNT(*) FROM participant WHERE id = {} AND left_at IS NULL",
            self.lead
        )) == 1
    }

    /// Everything a removal writes, counted: rows of `handover`, `coordinator.removed` events.
    fn removal_rows(&self) -> (i64, i64) {
        (
            self.count("SELECT COUNT(*) FROM handover"),
            self.count("SELECT COUNT(*) FROM event WHERE kind = 'coordinator.removed'"),
        )
    }

    fn revoked(&self, token: &str) -> usize {
        self.c
            .recorder
            .calls("credentials", &["revoke"])
            .into_iter()
            .filter(|(_, args)| args[0] == token)
            .count()
    }

    fn killed(&self, handle: &str) -> usize {
        let pane = format!("p{}-{handle}", self.project);
        self.c
            .host
            .killed()
            .into_iter()
            .filter(|killed| killed.id == pane)
            .count()
    }

    fn launches(&self, handle: &str) -> usize {
        self.c
            .adapter
            .prepared()
            .into_iter()
            .filter(|launch| launch["participant"]["handle"] == handle)
            .count()
    }
}

/// The messages pasted into `handle`'s windows, by their ids, oldest first.
fn pasted(c: &Context, handle: &str) -> Vec<i64> {
    let Some(agent) = c.adapter.try_agent(handle) else {
        return Vec::new();
    };
    agent
        .items
        .iter()
        .filter(|item| item.role == Role::User)
        .filter_map(|item| {
            let rest = item.text.strip_prefix("[ConsensFlow m-")?;
            rest.split(' ').next()?.parse().ok()
        })
        .collect()
}

/// How many times `message` was handed to `handle`'s window, arrived or not: the adapter's
/// `deliver`s into one of its panes that carry its header.
fn typed(c: &Context, handle: &str, message: i64) -> usize {
    let header = format!("[ConsensFlow m-{message} ");
    c.recorder
        .calls("adapter:claude-code", &["deliver"])
        .into_iter()
        .filter(|(_, body)| {
            body[0]["pane"]["id"]
                .as_str()
                .is_some_and(|id| cf_engine::testing::window_of(id, handle))
                && body[0]["text"]
                    .as_str()
                    .is_some_and(|text| text.contains(&header))
        })
        .count()
}

fn times(ids: &[i64], id: i64) -> usize {
    ids.iter().filter(|each| **each == id).count()
}

#[test]
fn a_lead_s_open_window_closes_first_then_one_write_hands_over_and_its_mail_goes_in_once_to_the_inheritor(
) {
    let two = two();
    let launched = two.launches("lead-1");
    // Mail no window saw: addressed again to the inheritor, and typed once, there.
    let note = two
        .c
        .note(two.project, "human", "lead-1", "Look at the totals.");
    let removed = two
        .c
        .remove_coordinator(two.project, two.lead, Handover::default())
        .expect("removed");
    assert_eq!(removed.who.id, two.lead);
    assert_eq!(removed.who.handle, "lead-1");
    assert!(removed.who.left_at.is_some(), "as it left");
    assert!(!two.lead_in());
    assert_eq!(two.killed("lead-1"), 1, "its window closed, once");
    assert!(two.c.dispatcher.pane(two.lead).is_none(), "no window of it");
    assert_eq!(two.revoked("token-lead-1"), 1, "its token acts no longer");
    assert_eq!(two.removal_rows(), (1, 1));
    assert_eq!(removed.notes.len(), 1, "one summary");
    let summary = removed.notes[0].id;
    assert_eq!(removed.notes[0].recipient_id, two.chief);
    assert_eq!(two.c.message(note.id).recipient_id, two.chief);

    two.settle();
    let chief = pasted(&two.c, "chief");
    assert_eq!(times(&chief, summary), 1, "the summary goes in once");
    assert_eq!(
        times(&chief, note.id),
        1,
        "the mail goes in once, to the inheritor"
    );
    assert_eq!(times(&pasted(&two.c, "lead-1"), note.id), 0);
    assert_eq!(two.launches("lead-1"), launched, "never launched again");
    assert_eq!(two.killed("lead-1"), 1);
    two.c.close();
}

#[test]
fn a_message_on_its_way_into_the_window_is_given_back_and_goes_in_once_to_the_inheritor() {
    let two = two();
    // lead-1's harness takes the paste, and its record does not show it yet.
    two.c.adapter.with("lead-1", |agent| agent.arrive = false);
    let note = two
        .c
        .note(two.project, "human", "lead-1", "Look at the totals.");
    for _ in 0..3 {
        two.c.pass().unwrap();
        if two.c.message(note.id).state == "delivering" {
            break;
        }
    }
    assert_eq!(two.c.message(note.id).state, "delivering");
    two.c
        .remove_coordinator(two.project, two.lead, Handover::default())
        .expect("removed");
    let now = two.c.message(note.id);
    assert_eq!(
        now.recipient_id, two.chief,
        "addressed again: no window saw it"
    );
    assert_eq!(now.state, "queued");
    two.settle();
    assert_eq!(
        times(&pasted(&two.c, "chief"), note.id),
        1,
        "once, to the chief"
    );
    assert_eq!(times(&pasted(&two.c, "lead-1"), note.id), 0);
    assert_eq!(two.c.message(note.id).state, "delivered");
    two.c.close();
}

#[test]
fn a_closed_project_s_lead_is_removed_with_no_window_and_its_inheritor_is_told_at_the_resume() {
    let two = two();
    two.c.close_project(two.project).unwrap();
    two.c.settle();
    assert!(two.c.dispatcher.pane(two.lead).is_none());
    let killed = two.killed("lead-1");
    let removed = two
        .c
        .remove_coordinator(two.project, two.lead, Handover::default())
        .expect("removed in a closed project");
    assert_eq!(two.killed("lead-1"), killed, "no window to close");
    assert_eq!(two.removal_rows(), (1, 1));
    let summary = removed.notes[0].id;
    assert_eq!(
        two.c.message(summary).state,
        "queued",
        "waits for the Resume"
    );
    two.c.resume_project(two.project).unwrap();
    two.settle();
    assert_eq!(times(&pasted(&two.c, "chief"), summary), 1);
    assert_eq!(
        two.launches("lead-1"),
        1,
        "the Resume opens no window of it"
    );
    two.c.close();
}

#[test]
fn a_window_the_host_will_not_close_refuses_the_removal_and_nothing_of_it_is_written() {
    let two = two();
    two.c.host.refuse_kills.set(true);
    let refused = two
        .c
        .remove_coordinator(two.project, two.lead, Handover::default())
        .unwrap_err();
    assert_eq!(refused.refusal().code, "window-kept");
    assert_eq!(refused.refusal().status, 409);
    assert_eq!(
        refused.to_string(),
        "@lead-1's window would not close: close it and remove it again"
    );
    assert_eq!(two.removal_rows(), (0, 0), "nothing of the removal");
    assert!(two.lead_in());
    assert_eq!(two.revoked("token-lead-1"), 0, "its token still acts");
    assert!(
        two.c.dispatcher.pane(two.lead).is_some(),
        "its window is kept"
    );
    // The window and the project go on: lead-1 takes its mail, and a removal tried again goes.
    two.c.host.refuse_kills.set(false);
    let note = two.c.note(two.project, "human", "lead-1", "Still there?");
    two.settle();
    assert_eq!(times(&pasted(&two.c, "lead-1"), note.id), 1);
    two.c
        .remove_coordinator(two.project, two.lead, Handover::default())
        .expect("removed once the host closes it");
    assert_eq!(two.removal_rows(), (1, 1));
    two.c.close();
}

/// A paste on its way into a window the host keeps stays on its way there: not given back to be
/// pasted a second time into the window that stays, nor said to be removed. Given back only once
/// the window is gone, it goes in once, to the inheritor.
#[test]
fn a_paste_on_its_way_into_a_window_the_host_keeps_stays_there_and_is_given_back_only_once_it_closes(
) {
    let two = two();
    two.c.adapter.with("lead-1", |agent| agent.arrive = false);
    let note = two
        .c
        .note(two.project, "human", "lead-1", "Look at the totals.");
    for _ in 0..3 {
        two.c.pass().unwrap();
        if two.c.message(note.id).state == "delivering" {
            break;
        }
    }
    assert_eq!(two.c.message(note.id).state, "delivering");
    assert_eq!(typed(&two.c, "lead-1", note.id), 1);
    two.c.host.refuse_kills.set(true);
    let refused = two
        .c
        .remove_coordinator(two.project, two.lead, Handover::default())
        .unwrap_err();
    assert_eq!(refused.refusal().code, "window-kept");
    let kept = two.c.message(note.id);
    assert_eq!(
        (kept.state.as_str(), kept.recipient_id),
        ("delivering", two.lead),
        "still on its way into the window that stays"
    );
    let said_removed = format!(
        "SELECT COUNT(*) FROM message WHERE id = {} AND reason LIKE '%was removed%'",
        note.id
    );
    assert_eq!(two.count(&said_removed), 0, "no one was removed");
    two.c.pass().unwrap();
    assert_eq!(
        typed(&two.c, "lead-1", note.id),
        1,
        "never pasted a second time"
    );
    two.c.host.refuse_kills.set(false);
    two.c
        .remove_coordinator(two.project, two.lead, Handover::default())
        .expect("removed once the host closes it");
    let now = two.c.message(note.id);
    assert_eq!(
        (now.state.as_str(), now.recipient_id),
        ("queued", two.chief)
    );
    two.settle();
    assert_eq!(
        times(&pasted(&two.c, "chief"), note.id),
        1,
        "once, to the chief"
    );
    assert_eq!(typed(&two.c, "lead-1", note.id), 1);
    two.c.close();
}

#[test]
fn a_request_the_write_would_refuse_closes_no_window_and_writes_nothing() {
    let two = two();
    let refusals = [
        (
            Handover {
                features: Vec::new(),
                rest: Some("lead-9".to_owned()),
            },
            "unknown-inheritor",
        ),
        (
            Handover {
                features: Vec::new(),
                rest: Some("lead-1".to_owned()),
            },
            "unknown-inheritor",
        ),
        (
            Handover {
                features: Vec::new(),
                rest: Some("zeus".to_owned()),
            },
            "unknown-inheritor",
        ),
        (
            Handover {
                features: vec![(99, "chief".to_owned())],
                rest: None,
            },
            "not-its-feature",
        ),
    ];
    for (handover, code) in refusals {
        let refused = two
            .c
            .remove_coordinator(two.project, two.lead, handover.clone())
            .unwrap_err();
        assert_eq!(refused.refusal().code, code, "{handover:?}");
        assert_eq!(two.killed("lead-1"), 0, "{handover:?}: its window stays");
        assert!(two.c.dispatcher.pane(two.lead).is_some());
        assert_eq!(two.removal_rows(), (0, 0));
    }
    // The last coordinator: the chief alone, once lead-1 has gone.
    two.c
        .remove_coordinator(two.project, two.lead, Handover::default())
        .unwrap();
    let killed = two.killed("chief");
    let refused = two
        .c
        .remove_coordinator(two.project, two.chief, Handover::default())
        .unwrap_err();
    assert_eq!(refused.refusal().code, "last-coordinator");
    assert_eq!(
        refused.to_string(),
        "a project keeps one coordinator: add another first"
    );
    assert_eq!(two.killed("chief"), killed, "the chief's window stays");
    assert!(two.c.dispatcher.pane(two.chief).is_some());
    assert_eq!(two.removal_rows(), (1, 1));
    two.c.close();
}

#[test]
fn two_removals_of_one_coordinator_at_once_retire_it_once_and_the_second_is_refused_as_removed() {
    let two = two();
    let first = two
        .c
        .begin_remove_coordinator(two.project, two.lead, Handover::default());
    let second = two
        .c
        .begin_remove_coordinator(two.project, two.lead, Handover::default());
    two.c.settle();
    let answers = [first.take().unwrap(), second.take().unwrap()];
    let gone: Vec<_> = answers.iter().filter(|answer| answer.is_ok()).collect();
    assert_eq!(gone.len(), 1, "one retirement: {answers:?}");
    let refused = answers
        .iter()
        .find_map(|answer| answer.as_ref().err())
        .expect("the other refused");
    assert_eq!(refused.refusal().code, "lead-removed");
    assert_eq!(refused.to_string(), "@lead-1 was removed");
    assert_eq!(two.killed("lead-1"), 1);
    assert_eq!(two.revoked("token-lead-1"), 1);
    assert_eq!(two.removal_rows(), (1, 1));
    assert_eq!(
        two.count("SELECT COUNT(*) FROM handover WHERE note_id IS NOT NULL"),
        1,
        "one summary"
    );
    two.c.close();
}

/// Where a launch of lead-1 waits while it is removed: as it is prepared, or as its window opens.
#[derive(Debug, Clone, Copy)]
enum Waits {
    Prepared,
    Opening,
}

#[test]
fn a_launch_asked_for_before_the_removal_opens_no_window_of_the_one_who_left_and_hands_it_nothing()
{
    for waits in [Waits::Prepared, Waits::Opening] {
        let two = two();
        // lead-1's window closed by itself; the person asks for it again, and its launch takes
        // long, where `waits` says.
        two.c.exit("lead-1");
        two.c.settle();
        assert!(two.c.dispatcher.pane(two.lead).is_none());
        let release = match waits {
            Waits::Prepared => two
                .c
                .adapter
                .prepare_holds
                .hold(|args| args[0]["participant"]["handle"] == "lead-1"),
            Waits::Opening => two.c.host.open_holds.hold(|_| true),
        };
        let opened = two.c.host.opened().len();
        let killed = two.killed("lead-1");
        let pasted_before = pasted(&two.c, "lead-1").len();
        two.c.reopen_lead(two.project, two.lead).unwrap();
        two.c.settle();
        // Meanwhile the removal is written (the engine's own waits for the launch's hold; the
        // ledger's alone stands for one that went in between).
        two.c
            .ledger
            .borrow_mut()
            .remove_coordinator(two.project, two.lead, &Handover::default())
            .expect("removed");
        release.open();
        two.c.settle();
        passes(&two.c);
        let windows = two.c.host.opened()[opened..]
            .iter()
            .filter(|open| open.pane.id.contains("lead-1"))
            .count();
        match waits {
            Waits::Prepared => assert_eq!(windows, 0, "{waits:?}: no window opens"),
            Waits::Opening => assert_eq!(
                two.killed("lead-1") - killed,
                windows,
                "{waits:?}: the window that opened is closed"
            ),
        }
        assert!(two.c.dispatcher.pane(two.lead).is_none(), "{waits:?}");
        assert_eq!(
            pasted(&two.c, "lead-1").len(),
            pasted_before,
            "{waits:?}: handed nothing"
        );
        two.c.close();
    }
}

/// Leads step 13b: the person's meeting is with the chief, so the chief's removal ends it in the
/// removal's write, and a chief added after has its mail typed in; a lead's removal keeps it.
#[test]
fn a_chief_removed_in_a_meeting_ends_it_and_the_chief_added_after_has_its_mail() {
    let two = two();
    two.c
        .ledger
        .borrow_mut()
        .set_meeting(two.project, true)
        .unwrap();
    let removed = two
        .c
        .remove_coordinator(two.project, two.chief, Handover::default())
        .expect("removed");
    assert_eq!(removed.who.handle, "chief-1");
    assert_eq!(two.c.project(two.project).meeting, None, "ended with it");
    two.settle();
    two.c
        .add_chief(
            two.project,
            cf_ledger::NewChief {
                harness: "claude-code".to_owned(),
                model: Some("claude-opus-5".to_owned()),
                effort: None,
                model_name: None,
            },
            None,
        )
        .expect("a chief");
    two.settle();
    let note = two.c.note(two.project, "human", "chief", "Welcome aboard.");
    two.settle();
    assert_eq!(two.c.message(note.id).state, "delivered", "not held");
    assert_eq!(typed(&two.c, "chief", note.id), 1, "typed in once");
    two.c.close();
}

#[test]
fn a_lead_removed_in_the_chief_s_meeting_leaves_the_meeting_on() {
    let two = two();
    two.c
        .ledger
        .borrow_mut()
        .set_meeting(two.project, true)
        .unwrap();
    two.c
        .remove_coordinator(two.project, two.lead, Handover::default())
        .expect("removed");
    assert!(two.c.project(two.project).meeting.is_some(), "kept");
    let note = two.c.note(two.project, "human", "chief", "Still here?");
    two.settle();
    assert_eq!(typed(&two.c, "chief", note.id), 0, "held by the meeting");
    two.c.close();
}
