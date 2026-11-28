//! A lead's least text (leads step 7, brain `architecture/leads.md` §12): the chief's, made
//! from the same `chief.md`, less what is the chief's alone, plus what the lead leads. Its
//! goldens are its own; the chief's and the members' are `goldens_roles` and `role_leverage`,
//! which pass unchanged.

use cf_base::env::Env;
use cf_engine::roles::{
    lead_instructions_holding, role_instructions, role_instructions_on, RoleError, StaffRow,
};
use cf_proto::agents::{Harness, WorkTier};
use cf_proto::cf_word::CfWord;

use super::support::assert_same_text;

fn staff() -> Vec<StaffRow> {
    ["worker", "reviewer", "integrator"]
        .iter()
        .map(|role| StaffRow {
            name: format!("{role}-one"),
            model: None,
            roles: vec![(*role).to_owned()],
            work_tier: Some(WorkTier::Standard),
        })
        .collect()
}

fn held() -> Vec<&'static str> {
    vec!["worker", "reviewer", "integrator"]
}

fn lead(cf: &CfWord, others: &[(&str, &str)]) -> String {
    lead_instructions_holding(&staff(), &held(), cf, "the billing service", others).unwrap()
}

fn golden(name: &str) -> String {
    let file = format!(
        "{}/tests/goldens/lead-roles/{name}.md",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&file).unwrap_or_else(|_| panic!("no golden {file}"))
}

#[test]
fn a_lead_alone_has_its_own_text_whole() {
    assert_same_text(
        &lead(&CfWord::bare(), &[]),
        &golden("alone"),
        "a lead alone",
    );
}

#[test]
fn a_lead_beside_two_others_names_each_with_what_it_leads() {
    let others = [("lead-2", "the mobile app"), ("lead-3", "the docs")];
    assert_same_text(
        &lead(&CfWord::bare(), &others),
        &golden("beside-two"),
        "a lead beside two",
    );
}

#[test]
fn a_lead_is_given_less_than_the_chief_and_nothing_the_chief_alone_says() {
    let text = lead(&CfWord::bare(), &[]);
    for chief_only in [
        "Chief of Staff",
        "consensflow-chief",
        "--integrate",
        "The integrator lands",
        "Switch the chief",
        "Specmint",
        "{{cf}} history",
        "cf history",
        "the chief's own agent",
        "Nobody on your staff is an integrator",
    ] {
        assert!(!text.contains(chief_only), "{chief_only}: {text}");
    }
    // What the staff's other roles take stays: the lead hands out work to the same staff.
    assert!(text.contains("task add --tier <tier>"), "{text}");
    assert!(text.contains("task add --review"), "{text}");
    assert!(text.contains("tell @chief"), "{text}");
    assert!(text.contains("ask @chief"), "{text}");
    assert!(text.contains("the billing service"), "{text}");
    assert!(text.contains("name: consensflow-lead\n"), "{text}");
    assert!(
        !text.contains("{{"),
        "a slot is left unfilled in the lead's text"
    );
}

#[test]
fn a_lead_s_words_are_put_in_last_and_never_read_as_a_slot() {
    let text = lead_instructions_holding(
        &staff(),
        &held(),
        &CfWord::bare(),
        "{{staff}} and {{cf}}",
        &[("lead-2", "{{role_work}}")],
    )
    .unwrap();
    assert!(
        text.contains("for the human: {{staff}} and {{cf}}. "),
        "{text}"
    );
    assert!(text.contains("@lead-2 ({{role_work}})"), "{text}");
}

#[test]
fn the_chief_is_given_the_same_text_it_was_with_a_lead_in_the_project() {
    // The text builder's own two-word answers are the chief's: a lead changes none.
    let chief =
        role_instructions(&Env::default(), "chief", &staff(), &CfWord::bare(), None).unwrap();
    assert!(chief.contains("# ConsensFlow Chief of Staff\n"));
    assert!(!chief.contains("{{cf}}"));
    assert!(chief.contains("cf history"));
    assert!(chief.contains("Switch the chief, in the app"));
}

#[test]
fn the_word_lead_is_still_no_role_of_the_general_text_builder() {
    let refused = role_instructions_on(
        &Env::default(),
        "lead",
        &staff(),
        &CfWord::bare(),
        None,
        false,
        true,
    );
    assert!(
        matches!(refused, Err(RoleError::Unknown(ref role)) if role == "lead"),
        "{refused:?}"
    );
}

#[test]
fn a_lead_on_each_harness_is_given_the_commands_of_its_harness_shell() {
    let path = "C:/Program Files/ConsensFlow/cf.exe";
    for harness in Harness::ALL {
        for windows in [false, true] {
            let cf = CfWord::new(path, harness.shell(windows));
            let text = lead(&cf, &[]);
            assert!(
                text.contains(&format!("{} task done", cf.as_str())),
                "{text}"
            );
            assert!(
                text.contains(&format!("{} tell @chief", cf.as_str())),
                "{text}"
            );
        }
    }
}
