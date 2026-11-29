//! The heir of a recipient (leads step 3, T-2451's finding 6).

#![allow(clippy::unwrap_used)]

use crate::{open_ledger, Ledger, NewChief, NewLead, NewMember, NewProject, Options};

fn a_project() -> (tempfile::TempDir, Ledger, i64) {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = open_ledger(&dir.path().join("consensflow.db"), Options::default()).unwrap();
    let project = ledger
        .create_project(&NewProject {
            directory: "/work/app".to_owned(),
            name: "app".to_owned(),
            chief: NewChief {
                harness: "claude-code".to_owned(),
                model: None,
                effort: None,
                model_name: None,
            },
            staff: vec![NewMember {
                model: None,
                effort: None,
                model_name: Some("zeus".to_owned()),
                harness: "claude-code".to_owned(),
                designer: false,
                roles: vec!["worker".to_owned()],
                tier: "standard".to_owned(),
            }],
            gate: false,
            wake_up: None,
            specs: None,
            staff_rules: None,
            compaction: None,
            advisor_tool: false,
            prompt_suggestion: false,
            own_hands: false,
        })
        .unwrap()
        .id;
    (dir, ledger, project)
}

fn heir(ledger: &Ledger, project: i64, handle: &str) -> String {
    let who = ledger
        .store_for_tests()
        .participant_by_handle(project, handle)
        .unwrap();
    super::heir_of(ledger.store_for_tests(), &who)
        .unwrap()
        .handle
}

/// The heir of a participant still in the project is itself, whatever its seat; a lead that
/// left is answered for by the chief (T-2451's finding 6).
#[test]
fn a_recipient_in_the_project_is_its_own_heir_and_a_removed_lead_s_is_the_chief() {
    let (_dir, mut ledger, project) = a_project();
    let lead = ledger
        .add_lead(
            project,
            &NewLead {
                harness: "claude-code".into(),
                model: None,
                effort: None,
                model_name: None,
                scope: "the site".into(),
                own_hands: false,
            },
        )
        .unwrap()
        .handle;
    for handle in ["chief", lead.as_str(), "zeus", "human"] {
        assert_eq!(heir(&ledger, project, handle), handle, "{handle}");
    }
    // A row read before the lead's removal: the heir is asked of the row as it is now.
    let read = ledger
        .store_for_tests()
        .participant_by_handle(project, &lead)
        .unwrap();
    ledger
        .store_for_tests()
        .db
        .execute(
            "UPDATE participant SET left_at = '2026-11-28T09:00:00.000Z' WHERE id = ?",
            [read.id],
        )
        .unwrap();
    assert_eq!(
        super::heir_of(ledger.store_for_tests(), &read)
            .unwrap()
            .handle,
        "chief"
    );
}
