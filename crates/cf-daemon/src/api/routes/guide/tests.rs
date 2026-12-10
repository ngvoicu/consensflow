//! `GET /api/guide`: the chief's, with the staff and rules as they are now.

use std::rc::Rc;

use hyper::Method;

use crate::api::context::Context;
use crate::testing::{scene, Scene};

async fn guide(context: &Rc<Context>, token: &str) -> (u16, serde_json::Value) {
    let screens = crate::screens::testing::inert();
    crate::testing::said(
        crate::api::handle(
            context,
            &screens,
            crate::testing::request(Method::GET, "/api/guide", Some(token), ""),
        )
        .await,
    )
}

fn write_rules(scene: &Scene, rules: Option<&str>) {
    scene
        .context
        .ledger
        .borrow_mut()
        .set_staff_rules(scene.project.id, rules)
        .unwrap();
}

#[tokio::test]
async fn the_guide_follows_the_project_s_own_hands_switch() {
    let scene = scene();
    assert!(!scene.project.own_hands);
    write_rules(&scene, Some("- A current staff rule."));
    *scene.specs_folder.borrow_mut() = Some("docs/specs".to_owned());
    let specs = format!(
        "\n## This project's specs\n\nSpecs are on; the skill is /skills/specmint/SKILL.md.\n{}",
        cf_engine::roles::ProjectSpecs::board_for("docs/specs")
    );
    *scene.ordinary_specs.borrow_mut() = Some(specs.clone());
    let text = guide(&scene.context, &scene.chief).await.1["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        text.contains("You run this project for the human as its Chief of Staff"),
        "an ordinary chief must get the ordinary opening: {text}"
    );
    assert!(text.contains("You do not change the project yourself"));
    assert!(!text.contains("Use the board only when the\nhuman explicitly asks you to"));
    assert!(text.contains(&specs));
    assert!(text.ends_with("- A current staff rule.\n"));

    scene
        .context
        .ledger
        .borrow_mut()
        .set_own_hands(scene.project.id, true)
        .unwrap();
    let text = guide(&scene.context, &scene.chief).await.1["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(text.contains("Use the board only when the\nhuman explicitly asks you to"));
    assert!(!text.contains("You do not change the project yourself"));
    assert!(text.contains(&cf_engine::roles::ProjectSpecs::board_for("docs/specs")));
    assert!(!text.contains("the skill is /skills/specmint/SKILL.md"));
    assert!(text.ends_with("- A current staff rule.\n"));

    scene
        .context
        .ledger
        .borrow_mut()
        .set_own_hands(scene.project.id, false)
        .unwrap();
    let text = guide(&scene.context, &scene.chief).await.1["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(text.contains("You do not change the project yourself"));
    assert!(!text.contains("Use the board only when the\nhuman explicitly asks you to"));
    assert!(text.contains(&specs));
    assert!(text.ends_with("- A current staff rule.\n"));
}

#[tokio::test]
async fn the_chief_is_given_the_guide_with_the_staff_and_no_frontmatter() {
    let scene = scene();
    scene
        .context
        .ledger
        .borrow_mut()
        .set_own_hands(scene.project.id, true)
        .unwrap();
    let (status, said) = guide(&scene.context, &scene.chief).await;
    assert_eq!(status, 200);
    let text = said["text"].as_str().unwrap();
    assert!(text.starts_with("# ConsensFlow Chief of Staff\n\nThis is the guide to the board"));
    assert!(text.contains("zeus"), "the staff as it is: {text}");
    assert!(text.contains("task add --tier"));
    assert!(!text.contains("{{") && !text.contains("---\nname:"));
    assert!(!text.contains("The project's rules for the staff"));
    assert_eq!(scene.kicks.get(), 0);
}

#[tokio::test]
async fn the_project_s_rules_for_its_staff_are_in_the_guide_as_they_are_now() {
    let scene = scene();
    scene
        .context
        .ledger
        .borrow_mut()
        .set_own_hands(scene.project.id, true)
        .unwrap();
    write_rules(&scene, Some("- Push to origin only."));
    let text = guide(&scene.context, &scene.chief).await.1["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(text.ends_with("- Push to origin only.\n"), "{text}");
    write_rules(&scene, Some("- Another rule."));
    let text = guide(&scene.context, &scene.chief).await.1["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(text.ends_with("- Another rule.\n") && !text.contains("Push to origin"));
}

#[tokio::test]
async fn where_the_project_has_specs_on_the_guide_tells_the_chief_what_an_ordinary_chief_is_told_of_them(
) {
    let scene = scene();
    scene
        .context
        .ledger
        .borrow_mut()
        .set_own_hands(scene.project.id, true)
        .unwrap();
    let text = guide(&scene.context, &scene.chief).await.1["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        !text.contains("Use a spec when the human asks"),
        "off: {text}"
    );
    *scene.specs_folder.borrow_mut() = Some("docs/specs".to_owned());
    write_rules(&scene, Some("- Push to origin only."));
    let text = guide(&scene.context, &scene.chief).await.1["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let board = cf_engine::roles::ProjectSpecs::board_for("docs/specs");
    let at = text.find(&board).expect("the specs and the board");
    assert!(
        text[at + board.len()..].contains("- Push to origin only."),
        "the rules come after"
    );
    assert!(
        !text.contains("Specs are on in this project"),
        "where the skill is stays in the short text: {text}"
    );
}

#[tokio::test]
async fn an_ordinary_guide_is_refused_when_its_specs_cannot_be_resolved() {
    let mut scene = scene();
    Rc::get_mut(&mut scene.context).unwrap().ordinary_specs = Rc::new(|_, _| {
        Err(cf_base::refusal::Refusal::with_status(
            "starting",
            "try again",
            503,
        ))
    });
    let (status, said) = guide(&scene.context, &scene.chief).await;
    assert_eq!(status, 503);
    assert_eq!(said["error"], "starting");
}

#[tokio::test]
async fn a_member_is_told_the_guide_is_the_chief_s() {
    let scene = scene();
    let (status, said) = guide(&scene.context, &scene.zeus).await;
    assert_eq!(status, 403);
    assert_eq!(said["error"], "not-the-chief");
}

#[tokio::test]
async fn a_lead_gets_its_own_guide_in_each_working_mode() {
    for own_hands in [false, true] {
        for has_chief in [false, true] {
            let scene = scene();
            scene
                .context
                .ledger
                .borrow_mut()
                .add_member(
                    scene.project.id,
                    &cf_ledger::NewMember {
                        model: Some("claude-sonnet-5".to_owned()),
                        effort: None,
                        model_name: Some("integrator".to_owned()),
                        harness: "claude-code".to_owned(),
                        designer: false,
                        roles: vec!["integrator".to_owned()],
                        tier: "standard".to_owned(),
                    },
                )
                .unwrap();
            let lead = scene
                .context
                .ledger
                .borrow_mut()
                .add_lead(
                    scene.project.id,
                    &cf_ledger::NewLead {
                        harness: "claude-code".to_owned(),
                        model: Some("claude-opus-5".to_owned()),
                        effort: None,
                        model_name: None,
                        scope: "the billing service".to_owned(),
                        own_hands,
                    },
                )
                .unwrap();
            if !has_chief {
                scene.context.ledger.borrow().sqlite().execute(
                "UPDATE participant SET left_at = '2026-12-05' WHERE project_id = ? AND role = 'chief'",
                [scene.project.id],
            ).unwrap();
            }
            let token = scene
                .context
                .credentials
                .issue(scene.project.id, lead.id)
                .unwrap();
            let (status, said) = guide(&scene.context, &token).await;
            assert_eq!(status, 200, "{said}");
            let text = said["text"].as_str().unwrap();
            assert!(text.contains("the billing service"), "{text}");
            assert!(
                text.contains("in the project's folder and does nothing with git"),
                "{text}"
            );
            for gone in [
                "feature land",
                "no branch",
                "skip look and land",
                "--feature",
            ] {
                assert!(!text.contains(gone), "{gone}: {text}");
            }
            if !own_hands {
                assert!(
                    text.contains("The integrator lands accepted work"),
                    "{text}"
                );
            }
            assert!(!text.contains("Chief of Staff"), "{text}");
            assert_eq!(text.contains("## The staff"), !own_hands, "{text}");
            assert_eq!(text.contains("ask @chief \"…\""), has_chief, "{text}");
            assert_eq!(text.contains("tell @chief \"…\""), has_chief, "{text}");
            assert_eq!(
                text.contains("chief reads the project's evidence"),
                has_chief,
                "{text}"
            );
            // It is the only lead: no lead beside it to name, and a fact only of the chief's tasks.
            assert!(!text.contains("@lead-"), "{text}");
            assert_eq!(text.contains("ask T-31 \"…\""), has_chief, "{text}");
        }
    }
}

#[tokio::test]
async fn the_chiefs_guide_has_its_active_leads_before_the_rules_and_none_without_them() {
    for own_hands in [false, true] {
        let scene = scene();
        scene
            .context
            .ledger
            .borrow_mut()
            .set_own_hands(scene.project.id, own_hands)
            .unwrap();
        write_rules(&scene, Some("- Push to origin only."));
        let alone = guide(&scene.context, &scene.chief).await.1["text"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(!alone.contains("## The leads"), "{alone}");
        assert!(!alone.contains("ask T-31"), "{alone}");
        scene
            .context
            .ledger
            .borrow_mut()
            .add_lead(
                scene.project.id,
                &cf_ledger::NewLead {
                    harness: "claude-code".to_owned(),
                    model: None,
                    effort: None,
                    model_name: None,
                    scope: "the billing service".to_owned(),
                    own_hands: false,
                },
            )
            .unwrap();
        let text = guide(&scene.context, &scene.chief).await.1["text"]
            .as_str()
            .unwrap()
            .to_owned();
        let leads = text.find("## The leads").expect("the leads section");
        assert!(
            text[leads..].contains("@lead-1: the billing service"),
            "{text}"
        );
        for taught in ["ask @lead-N \"…\"", "tell @lead-N \"…\"", "ask T-31 \"…\""] {
            assert!(text.contains(taught), "{taught}: {text}");
        }
        assert!(text.ends_with("- Push to origin only.\n"), "{text}");
        let heading = format!("\n{}", cf_engine::roles::STAFF_RULES_HEADING);
        let (before, after) = (alone.find(&heading).unwrap(), text.find(&heading).unwrap());
        assert!(leads < after, "the leads come before the rules: {text}");
        assert_eq!(
            &text[..before],
            &alone[..before],
            "the guide before them is as it was"
        );
        assert_eq!(
            &text[after..],
            &alone[before..],
            "the rules are as they were"
        );
    }
}
