//! A lead's least text (leads step 7, brain `architecture/leads.md` §12): the chief's, made
//! from the same `chief.md`, less what is the chief's alone, plus what the lead leads. Its
//! goldens are its own; the chief's and the members' are `goldens_roles` and `role_leverage`,
//! which pass unchanged.

use cf_base::env::Env;
use cf_engine::roles::{
    lead_instructions_for, lead_instructions_holding, role_instructions, role_instructions_on,
    with_member_task, RoleError, StaffRow,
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

/// Under a lead the integrator is the chief's: it merges, checks and lands as its brief says.
#[test]
fn a_lead_uses_the_integrator_as_the_chief_does() {
    let text = lead(&CfWord::bare(), &[]);
    assert!(
        text.contains("task add --integrate --tier <tier> \"…\"   accepted work for the integrator: merged, checked, landed"),
        "{text}"
    );
    assert!(
        text.contains("The integrator lands accepted work"),
        "{text}"
    );
    assert!(!text.contains("prepares and checks"), "{text}");
    assert!(!text.contains("you land"), "{text}");
}

/// A lead is told of no feature, branch or copy of ConsensFlow's: every window opens in the
/// project's folder, and git is the agents' own.
#[test]
fn a_lead_is_told_no_feature_workflow_and_that_consensflow_does_nothing_with_git() {
    for own_hands in [false, true] {
        for has_chief in [false, true] {
            let text = lead_instructions_for(
                &staff(),
                &held(),
                &CfWord::bare(),
                "billing",
                &[("lead-2", "mobile")],
                own_hands,
                has_chief,
            )
            .unwrap();
            for gone in [
                "feature open",
                "feature decide",
                "--feature",
                "feature look",
                "feature land",
                "feature check",
                "--of T-",
                "--lead",
                "handed feature",
                "your copy",
            ] {
                assert!(!text.contains(gone), "{gone}: {text}");
            }
            assert!(
                text.contains("in the project's folder and does nothing with git"),
                "{text}"
            );
        }
    }
}

#[test]
fn a_lead_is_taught_the_mail_its_roster_has_a_recipient_for() {
    for own_hands in [false, true] {
        for has_chief in [false, true] {
            for beside in [false, true] {
                for harness in Harness::ALL {
                    let cf = CfWord::new("cf", harness.shell(false));
                    let others: &[(&str, &str)] =
                        if beside { &[("lead-2", "mobile")] } else { &[] };
                    let text = lead_instructions_for(
                        &staff(),
                        &held(),
                        &cf,
                        "billing",
                        others,
                        own_hands,
                        has_chief,
                    )
                    .unwrap();
                    let word = cf.as_str();
                    let case = format!(
                        "hands {own_hands}, chief {has_chief}, beside {beside}, {harness:?}"
                    );
                    for chief in [
                        format!("{word} ask @chief \"…\""),
                        format!("{word} tell @chief \"…\""),
                    ] {
                        assert_eq!(text.contains(&chief), has_chief, "{case}: {chief}: {text}");
                    }
                    for lead in [
                        format!("{word} ask @lead-N \"…\""),
                        format!("{word} tell @lead-N \"…\""),
                    ] {
                        assert_eq!(text.contains(&lead), beside, "{case}: {lead}: {text}");
                    }
                    let fact = format!("{word} ask T-31 \"…\"");
                    assert_eq!(
                        text.matches(&fact).count(),
                        usize::from(has_chief || beside),
                        "{case}: {text}"
                    );
                    // Never a chief that is not there, nor a lead beside it that is not.
                    assert_eq!(text.contains("@chief"), has_chief, "{case}: {text}");
                    assert_eq!(text.contains("@lead-"), beside, "{case}: {text}");
                }
            }
        }
    }
}

#[test]
fn a_lead_knows_its_mode_and_whether_there_is_a_chief() {
    for own_hands in [false, true] {
        for has_chief in [false, true] {
            let text = lead_instructions_for(
                &staff(),
                &held(),
                &CfWord::bare(),
                "billing",
                &[],
                own_hands,
                has_chief,
            )
            .unwrap();
            assert_eq!(text.contains("## The staff"), !own_hands, "{text}");
            assert_eq!(text.contains("@chief"), has_chief, "{text}");
            assert_eq!(
                text.contains("chief reads the project's evidence"),
                has_chief,
                "{text}"
            );
            assert!(text.contains("does nothing with git"), "{text}");
            if own_hands {
                assert!(text.contains("worktree"), "{text}");
            }
        }
    }
}

#[test]
fn the_lead_mode_goldens_cover_chief_and_siblings() {
    for (name, own_hands, has_chief, beside) in [
        ("hands-chief", true, true, false),
        ("plain-no-chief", false, false, false),
        ("hands-no-chief", true, false, false),
        ("hands-chief-beside", true, true, true),
        ("plain-no-chief-beside", false, false, true),
        ("hands-no-chief-beside", true, false, true),
    ] {
        let others: &[(&str, &str)] = if beside {
            &[("lead-2", "the mobile app")]
        } else {
            &[]
        };
        let text = lead_instructions_for(
            &staff(),
            &held(),
            &CfWord::bare(),
            "the billing service",
            others,
            own_hands,
            has_chief,
        )
        .unwrap();
        assert_same_text(&text, &golden(name), name);
    }
}

#[test]
fn member_task_goldens_cover_the_giver_on_each_harness() {
    for harness in Harness::ALL {
        let cf = CfWord::new("cf", harness.shell(false));
        let baseline =
            role_instructions_on(&Env::default(), "worker", &[], &cf, None, false, true).unwrap();
        for (name, giver) in [("member-chief", None), ("member-lead", Some("lead-1"))] {
            let text = with_member_task(baseline.clone(), giver);
            assert_same_text(&text, &golden(name), name);
        }
    }
}

#[test]
fn long_scopes_are_cut_on_character_boundaries_in_each_lead_text() {
    let prefix = format!("{}🐝", "a".repeat(299));
    let scope = format!("{prefix}{}", "界".repeat(4_700));
    for harness in Harness::ALL {
        let cf = CfWord::new("cf", harness.shell(false));
        let text = lead_instructions_holding(&staff(), &held(), &cf, &scope, &[("lead-2", &scope)])
            .unwrap();
        let expected = format!("{prefix}… (full scope: cf staff)");
        assert_eq!(text.matches(&expected).count(), 2);
        assert!(!text.contains(&scope));
    }
    let short = "🐝".repeat(300);
    let text = lead_instructions_holding(&staff(), &held(), &CfWord::bare(), &short, &[]).unwrap();
    assert!(text.contains(&short));
    assert!(!text.contains("full scope:"));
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
        "Switch the chief",
        "Specmint",
        "the chief's own agent",
        "Nobody on your staff is an integrator",
    ] {
        assert!(!text.contains(chief_only), "{chief_only}: {text}");
    }
    // Its own history, in its words, once the person switched it (leads step 14).
    assert!(
        text.contains(
            "    cf history                    after the person switched you to another harness"
        ),
        "{text}"
    );
    assert!(!text.contains("earlier chief"), "{text}");
    // What the staff's other roles take stays: the lead hands out work to the same staff.
    assert!(text.contains("task add --tier <tier>"), "{text}");
    assert!(text.contains("task add --review"), "{text}");
    assert!(
        text.contains("chief reads the project's evidence"),
        "{text}"
    );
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
            assert!(text.contains(&format!("{} history", cf.as_str())), "{text}");
        }
    }
}

/// Every slot a lead's template has, and the chief's own.
const SLOTS: [&str; 9] = [
    "{{role_commands}}",
    "{{role_work}}",
    "{{chief_input}}",
    "{{tiers}}",
    "{{staff}}",
    "{{cf}}",
    "{{cf_note}}",
    "{{scope}}",
    "{{others}}",
];

#[test]
fn a_scope_holding_any_slot_is_the_person_s_words_alone_and_beside_others() {
    for slot in SLOTS {
        let scope = format!("documentation for {slot} and on");
        let theirs = format!("the app, not {slot}");
        let alone =
            lead_instructions_holding(&staff(), &held(), &CfWord::bare(), &scope, &[]).unwrap();
        assert!(
            alone.contains(&format!("for the human: {scope}. ")),
            "{slot}, alone: {alone}"
        );
        let beside = lead_instructions_holding(
            &staff(),
            &held(),
            &CfWord::bare(),
            &scope,
            &[("lead-2", &theirs)],
        )
        .unwrap();
        assert!(
            beside.contains(&format!("for the human: {scope}. ")),
            "{slot}, own: {beside}"
        );
        assert!(
            beside.contains(&format!(
                "The other leads, each with what it leads: @lead-2 ({theirs})."
            )),
            "{slot}, theirs: {beside}"
        );
    }
}

/// The lead's text with a staff that holds `roles`.
fn with_roles(roles: &[&str]) -> String {
    let staff: Vec<StaffRow> = roles
        .iter()
        .map(|role| StaffRow {
            name: format!("{role}-one"),
            model: None,
            roles: vec![(*role).to_owned()],
            work_tier: (*role != "designer").then_some(WorkTier::Standard),
        })
        .collect();
    lead_instructions_holding(&staff, roles, &CfWord::bare(), "the billing service", &[]).unwrap()
}

#[test]
fn a_lead_s_text_says_where_it_works_and_asks_the_person_for_staff() {
    let every: Vec<&str> = cf_ledger::roles::ids().into_iter().collect();
    for roles in [every.as_slice(), &["worker"], &[]] {
        let text = with_roles(roles);
        assert!(text.contains("from the chief by message"), "{text}");
        assert!(text.contains("does nothing with git"), "{text}");
        assert!(!text.contains("Where you write a spec"), "{text}");
        assert!(!text.contains("Switch the chief"), "{text}");
    }
    assert!(with_roles(&[]).contains("Ask the person for the members"));
}

/// The commands a lead is given are the chief's, whole: nothing puts a task under a feature.
#[test]
fn a_lead_gives_the_staff_the_chiefs_commands_whole() {
    let text = lead(&CfWord::bare(), &[]);
    assert!(text.contains("task add --tier <tier> \"…\""), "{text}");
    assert!(
        text.contains("task add --integrate --tier <tier> \"…\""),
        "{text}"
    );
    assert!(!text.contains("--feature T-9"), "{text}");
}

/// Every window, the lead's and the staff's, opens in the project's folder; where work needs a
/// branch or a worktree, its brief says so and whoever does it does it.
#[test]
fn a_lead_knows_every_window_opens_in_the_projects_folder() {
    for own_hands in [false, true] {
        let text = lead_instructions_for(
            &staff(),
            &held(),
            &CfWord::bare(),
            "billing",
            &[],
            own_hands,
            true,
        )
        .unwrap();
        assert!(
            text.contains("ConsensFlow opens every window, yours and the staff's, in the project's folder and does nothing with git: where work needs a branch, a worktree, a commit or a merge, its brief says so and whoever does the work does it."),
            "{text}"
        );
        assert!(!text.contains("no branch"), "{text}");
        assert!(!text.contains("skip look and land"), "{text}");
    }
}
