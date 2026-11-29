//! A chief whose project has specs on is told where its Specmint skill is and
//! is given the skill at its launch: a project that has them off, and every member,
//! are asked about nothing and given nothing, and what one project says is not
//! another's. A change applies at the chief's next launch (a Resume, a switch) as the
//! launch's own text, and a chief whose window is open is told of it at its next rest,
//! in a note, without a new launch (`role_news`); what the human said as the project
//! opened applies at its first launch, since it is kept in the write that makes the
//! project. Node's dispatcher had no specs, so no trace holds these.

use cf_engine::testing::{Context, Made};
use cf_ledger::{ProjectView, SpecsChange};
use cf_proto::specs::{AppSpecs, Variant};
use serde_json::{json, Value};

/// The request that opens a project at `directory`, with `said` among its
/// words: apollo its chief, and zeus a worker.
fn request_at(directory: &str, said: &Value) -> Value {
    let mut request = json!({
        "directory": directory,
        "name": directory.trim_start_matches('/'),
        "chief": { "harness": "claude-code", "model": "claude-opus-5" },
        "staff": [{ "agent": "zeus", "harness": "claude-code", "roles": ["worker"], "tier": "standard" }],
    });
    if let (Some(request), Some(said)) = (request.as_object_mut(), said.as_object()) {
        request.extend(said.clone());
    }
    request
}

/// A project at `directory`: apollo its chief, and zeus a worker.
fn project_at(context: &Context, directory: &str) -> ProjectView {
    context
        .open_project(request_at(directory, &json!({})))
        .unwrap()
        .expect("the project")
}

/// The project says this of its specs.
fn says(context: &Context, project: i64, on: Option<bool>, folder: &str, variant: Option<Variant>) {
    let change = SpecsChange {
        on,
        folder: (!folder.is_empty()).then(|| folder.to_owned()),
        variant,
    };
    context
        .ledger
        .borrow_mut()
        .set_specs(project, &change)
        .unwrap();
}

/// The human turned specs on or off for every project, and named no folder or variant.
fn app_says(context: &Context, on: bool) {
    app_names(context, on, "", None);
}

/// The human turned specs on or off for every project, and named the folder and
/// the variant a project uses that names its own (a blank folder names none).
fn app_names(context: &Context, on: bool, folder: &str, variant: Option<Variant>) {
    *context.app_settings.app_specs.borrow_mut() = AppSpecs {
        on,
        folder: (!folder.is_empty()).then(|| folder.to_owned()),
        variant,
    };
}

/// The human closes the project and resumes it: the chief's window opens again.
fn relaunch(context: &Context, project: i64) {
    context.close_project(project).unwrap();
    context.resume_project(project).unwrap();
}

/// The dispatcher's passes go on with the chief of `project` at rest, after a change of
/// what it is to be given: its window is neither closed nor opened again, and it is told
/// of the change in one note, whatever the passes (`role_news`). What it is given at a
/// launch is the next launch's.
fn tells_the_running_chief_without_a_new_launch(context: &Context, project: i64) {
    let chief = context.id(project, "chief");
    let launched = launches(context, project, "chief").len();
    let killed = context.host.killed().len();
    let notes = context.ledger.borrow().role_notes_to(chief).unwrap().len();
    for _ in 0..6 {
        context.pass().unwrap();
    }
    assert_eq!(launches(context, project, "chief").len(), launched);
    assert_eq!(context.host.killed().len(), killed, "no window was closed");
    assert_eq!(
        context.ledger.borrow().role_notes_to(chief).unwrap().len(),
        notes + 1,
        "it is told once"
    );
    let told = context.message(
        *context
            .ledger
            .borrow()
            .role_notes_to(chief)
            .unwrap()
            .last()
            .unwrap(),
    );
    assert_eq!(told.state, "delivered", "{told:?}");
}

/// The launches the adapter was asked for `role` in `project`, oldest first.
fn launches(context: &Context, project: i64, role: &str) -> Vec<Value> {
    context
        .adapter
        .prepared()
        .into_iter()
        .filter(|launch| launch["role"] == role && launch["project"]["id"] == project)
        .collect()
}

/// The last launch of the chief of `project`.
fn chief_launch(context: &Context, project: i64) -> Value {
    launches(context, project, "chief").pop().expect("a launch")
}

#[test]
fn the_ordinary_guide_s_specs_section_uses_the_chiefs_current_harness_and_settings() {
    for harness in ["claude-code", "codex", "pi", "devin", "muse"] {
        let context = Context::made(Made {
            harnesses: vec!["claude-code", "codex", "pi", "devin", "muse"],
            ..Made::default()
        });
        let mut request = request_at("/work/app", &json!({}));
        request["chief"]["harness"] = json!(harness);
        let project = context.open_project(request).unwrap().unwrap();
        let chief = project
            .participants
            .iter()
            .find(|p| p.role == "chief")
            .unwrap();
        assert!(context
            .dispatcher
            .ordinary_specs_section(&project, chief)
            .unwrap()
            .is_none());
        says(
            &context,
            project.id,
            Some(true),
            "docs/specs",
            Some(Variant::TddHtml),
        );
        let current = context.project(project.id);
        let chief = current
            .participants
            .iter()
            .find(|p| p.role == "chief")
            .unwrap();
        let section = context
            .dispatcher
            .ordinary_specs_section(&current, chief)
            .unwrap()
            .unwrap();
        assert!(
            section.contains("Specmint skill `specmint-tdd-html`"),
            "{harness}: {section}"
        );
        assert!(section.contains("/consensflow/integrations/specmint/fake/tdd-html-docs-specs/.claude/skills/specmint-tdd-html/SKILL.md"));
        assert!(section.contains("Your specs and their registry are in `docs/specs`"));
        assert!(section.contains("Use a spec when the human asks"));
        let member = current
            .participants
            .iter()
            .find(|p| p.role != "chief")
            .unwrap();
        assert!(context
            .dispatcher
            .ordinary_specs_section(&current, member)
            .unwrap()
            .is_none());
    }
}

#[test]
fn a_chief_of_a_project_with_specs_off_is_told_nothing_of_them_and_no_adapter_is_asked_where_the_skill_is(
) {
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    relaunch(&context, project.id);
    for launch in launches(&context, project.id, "chief") {
        assert_eq!(launch["instructions"], "instructions for chief");
        assert!(launch.get("specs").is_none(), "{launch}");
    }
    // The project says no, whatever the human turned on for every project.
    app_says(&context, true);
    says(&context, project.id, Some(false), "", None);
    relaunch(&context, project.id);
    let launch = chief_launch(&context, project.id);
    assert_eq!(launch["instructions"], "instructions for chief");
    assert!(launch.get("specs").is_none());
    assert_eq!(
        context.adapter.specmint_asked.borrow().len(),
        0,
        "asked where a skill is only for a chief that is given one"
    );
}

#[test]
fn a_chief_of_a_project_with_specs_on_is_told_where_the_skill_is_at_its_next_rest_and_given_it_at_its_next_launch(
) {
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    let first = chief_launch(&context, project.id);
    assert!(first.get("specs").is_none());
    // The human says it while the chief runs, and the dispatcher goes on: its window is as it was,
    // and the chief is told of it at its rest.
    says(
        &context,
        project.id,
        Some(true),
        "docs/specs",
        Some(Variant::TddHtml),
    );
    tells_the_running_chief_without_a_new_launch(&context, project.id);
    assert_eq!(launches(&context, project.id, "chief").len(), 1);
    assert_eq!(
        context.adapter.specmint_asked.borrow().len(),
        1,
        "asked where the skill is, to tell it"
    );
    // Its next launch has it.
    relaunch(&context, project.id);
    let launch = chief_launch(&context, project.id);
    let skill = "/consensflow/integrations/specmint/fake/tdd-html-docs-specs/.claude/skills/specmint-tdd-html/SKILL.md";
    assert_eq!(
        launch["specs"],
        json!({ "variant": "tdd-html", "folder": "docs/specs", "skill": skill, "installed": false })
    );
    assert_eq!(
        launch["instructions"],
        format!("instructions for chief with specs: tdd-html in docs/specs at {skill}")
    );
    assert_eq!(
        *context.adapter.specmint_asked.borrow(),
        [Variant::TddHtml, Variant::TddHtml],
        "once for the note, once for the launch"
    );
    assert_eq!(
        *context.adapter.specmint_folders.borrow(),
        ["docs/specs", "docs/specs"]
    );
}

#[test]
fn a_chief_is_given_the_specs_its_project_was_opened_with_at_its_very_first_launch() {
    let context = Context::new();
    let opened = context
        .open_project(request_at(
            "/work/app",
            &json!({ "specs": { "on": true, "folder": "docs/specs", "variant": "tdd-html" } }),
        ))
        .unwrap()
        .expect("the project");
    // The chief launched once, as the project opened: nothing relaunched it.
    assert_eq!(launches(&context, opened.id, "chief").len(), 1);
    let launch = chief_launch(&context, opened.id);
    let skill = "/consensflow/integrations/specmint/fake/tdd-html-docs-specs/.claude/skills/specmint-tdd-html/SKILL.md";
    assert_eq!(
        launch["specs"],
        json!({ "variant": "tdd-html", "folder": "docs/specs", "skill": skill, "installed": false })
    );
    assert_eq!(
        launch["instructions"],
        format!("instructions for chief with specs: tdd-html in docs/specs at {skill}")
    );
    // The project says so, as it does when the human says it afterwards.
    assert_eq!(
        serde_json::to_value(&opened).unwrap()["specs"],
        json!({ "on": true, "folder": "docs/specs", "variant": "tdd-html" })
    );
}

#[test]
fn a_chief_of_a_project_opened_with_specs_is_told_and_given_what_one_is_whose_specs_were_said_after_a_resume(
) {
    let context = Context::new();
    let said = json!({ "on": true, "folder": "docs/specs", "variant": "tdd" });
    let opened = context
        .open_project(request_at("/work/opened", &json!({ "specs": said })))
        .unwrap()
        .expect("the project");
    let later = project_at(&context, "/work/later");
    says(
        &context,
        later.id,
        Some(true),
        "docs/specs",
        Some(Variant::Tdd),
    );
    relaunch(&context, later.id);
    // The same words, the same skill, whether the human said it as the project opened or after:
    // no agent is told anything of specs that an agent was not told before.
    let first = chief_launch(&context, opened.id);
    let after = chief_launch(&context, later.id);
    assert_eq!(first["specs"], after["specs"]);
    assert_eq!(first["instructions"], after["instructions"]);
    assert_eq!(first["role"], after["role"]);
}

#[test]
fn a_project_opened_with_specs_off_or_unsaid_launches_a_chief_told_nothing_of_them() {
    let context = Context::new();
    app_says(&context, true);
    let off = context
        .open_project(request_at(
            "/work/off",
            &json!({ "specs": { "on": false } }),
        ))
        .unwrap()
        .expect("the project");
    let launch = chief_launch(&context, off.id);
    assert!(launch.get("specs").is_none(), "{launch}");
    // Unsaid, it follows the app's setting, which here is on.
    let follows = context
        .open_project(request_at("/work/follows", &json!({ "specs": null })))
        .unwrap()
        .expect("the project");
    assert!(chief_launch(&context, follows.id).get("specs").is_some());
}

#[test]
fn specs_the_ledger_refuses_make_no_project_and_launch_no_chief() {
    let context = Context::new();
    let refused = context
        .open_project(request_at(
            "/work/app",
            &json!({ "specs": { "on": true, "folder": "../elsewhere" } }),
        ))
        .expect_err("a refusal");
    assert_eq!(
        refused.to_string(),
        "the specs folder is a folder inside the project: it stays inside it, with no `..`"
    );
    assert!(context.ledger.borrow().projects().unwrap().is_empty());
    assert!(
        context.adapter.prepared().is_empty(),
        "no window was asked for"
    );
    assert!(context.adapter.specmint_asked.borrow().is_empty());
}

#[test]
fn a_member_is_never_given_specs_whatever_the_project_says() {
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    says(&context, project.id, Some(true), "", Some(Variant::Core));
    app_says(&context, true);
    context.pool_task(project.id, "worker", "Write the parser");
    for _ in 0..6 {
        context.pass().unwrap();
    }
    let worker = launches(&context, project.id, "worker").pop().unwrap();
    assert_eq!(worker["instructions"], "instructions for worker");
    assert!(worker.get("specs").is_none(), "{worker}");
    let chief = context.id(project.id, "chief");
    assert_eq!(
        context.ledger.borrow().role_notes_to(chief).unwrap().len(),
        1,
        "the running chief is told, and the member is told nothing"
    );
    let worker_id = context.id(project.id, "zeus");
    assert!(context
        .ledger
        .borrow()
        .role_notes_to(worker_id)
        .unwrap()
        .is_empty());
    relaunch(&context, project.id);
    assert!(chief_launch(&context, project.id).get("specs").is_some());
    assert_eq!(
        context.adapter.specmint_asked.borrow().len(),
        2,
        "the chief alone asked: for the note that told it, and for its launch"
    );
}

#[test]
fn the_app_s_default_applies_where_the_project_says_nothing_and_the_project_s_own_word_wins_either_way(
) {
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    let on = |context: &Context| chief_launch(context, project.id).get("specs").is_some();
    // (what the project says, what the human turned on for every project, whether the chief is given specs)
    let table = [
        (None, false, false),
        (None, true, true),
        (Some(true), false, true),
        (Some(true), true, true),
        (Some(false), false, false),
        (Some(false), true, false),
    ];
    for (own, default, given) in table {
        app_says(&context, default);
        says(&context, project.id, own, "", None);
        relaunch(&context, project.id);
        assert_eq!(
            on(&context),
            given,
            "the project says {own:?}, the app {default}"
        );
    }
    // Where the project leaves the folder and the variant unsaid they are the documented ones.
    app_says(&context, true);
    says(&context, project.id, None, "", None);
    relaunch(&context, project.id);
    let launch = chief_launch(&context, project.id);
    assert_eq!(launch["specs"]["variant"], "core");
    assert!(
        launch["instructions"]
            .as_str()
            .unwrap()
            .contains(" in .specs at "),
        "{launch}"
    );
}

/// The words a chief's role text and its launch have of specs kept in `folder`
/// and planned with `variant`, as the fake adapter says them.
fn is_given(launch: &Value, variant: &str, folder: &str) {
    // A project whose folder is another has a copy of its own, in a place of its own.
    let kept = if folder == ".specs" {
        variant.to_owned()
    } else {
        format!("{variant}-{}", folder.replace('/', "-"))
    };
    let skill = format!(
        "/consensflow/integrations/specmint/fake/{kept}/.claude/skills/specmint-{variant}/SKILL.md"
    );
    assert_eq!(
        launch["specs"],
        json!({ "variant": variant, "folder": folder, "skill": skill, "installed": false }),
        "{launch}"
    );
    assert_eq!(
        launch["instructions"],
        format!("instructions for chief with specs: {variant} in {folder} at {skill}")
    );
}

#[test]
fn a_project_that_names_no_folder_or_variant_uses_the_app_s_and_what_it_names_wins_part_by_part() {
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    app_names(&context, true, "docs/specs", Some(Variant::CoreHtml));
    let launched = |context: &Context| {
        relaunch(context, project.id);
        chief_launch(context, project.id)
    };
    // It names nothing, and follows the app on whether, in which folder and with which variant.
    says(&context, project.id, None, "", None);
    is_given(&launched(&context), "core-html", "docs/specs");
    // On and naming nothing else is the same.
    says(&context, project.id, Some(true), "", None);
    is_given(&launched(&context), "core-html", "docs/specs");
    // Its own folder, and the app's variant.
    says(&context, project.id, Some(true), "plans", None);
    is_given(&launched(&context), "core-html", "plans");
    // Its own variant, and the app's folder.
    says(&context, project.id, Some(true), "", Some(Variant::Tdd));
    is_given(&launched(&context), "tdd", "docs/specs");
    // Both its own.
    says(
        &context,
        project.id,
        Some(true),
        "plans",
        Some(Variant::TddHtml),
    );
    is_given(&launched(&context), "tdd-html", "plans");
    // Off is off, whatever the app names.
    says(
        &context,
        project.id,
        Some(false),
        "plans",
        Some(Variant::TddHtml),
    );
    assert!(launched(&context).get("specs").is_none());
}

#[test]
fn what_the_app_names_goes_where_the_app_names_nothing_is_the_documented_default() {
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    says(&context, project.id, Some(true), "", None);
    // The app names only the folder, and then only the variant, and then neither.
    app_names(&context, false, "docs", None);
    is_given(&relaunched(&context, project.id), "core", "docs");
    app_names(&context, false, "", Some(Variant::Tdd));
    is_given(&relaunched(&context, project.id), "tdd", ".specs");
    app_names(&context, false, "", None);
    is_given(&relaunched(&context, project.id), "core", ".specs");
}

/// The chief's launch after a close and a Resume.
fn relaunched(context: &Context, project: i64) -> Value {
    relaunch(context, project);
    chief_launch(context, project)
}

#[test]
fn a_project_that_said_a_variant_keeps_it_when_the_app_names_another_and_a_change_reaches_the_running_chief_and_the_next_launch(
) {
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    says(&context, project.id, Some(true), "", Some(Variant::Tdd));
    app_names(&context, true, "docs", Some(Variant::CoreHtml));
    is_given(&relaunched(&context, project.id), "tdd", "docs");
    // The app changes what it names while the chief runs, and the dispatcher goes on: the
    // chief is told its folder moved, and its variant is its project's own.
    app_names(&context, true, "elsewhere", Some(Variant::TddHtml));
    tells_the_running_chief_without_a_new_launch(&context, project.id);
    // Its next launch has the project's own variant, and the app's new folder.
    is_given(&relaunched(&context, project.id), "tdd", "elsewhere");
}

#[test]
fn the_roster_is_asked_what_the_app_says_unless_the_project_says_off() {
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    app_names(&context, true, "docs", Some(Variant::CoreHtml));
    let asked = |context: &Context| context.app_settings.app_specs_asked.get();
    let before = asked(&context);
    says(
        &context,
        project.id,
        Some(false),
        "plans",
        Some(Variant::Tdd),
    );
    relaunch(&context, project.id);
    for _ in 0..4 {
        context.pass().unwrap();
    }
    assert_eq!(
        asked(&context),
        before,
        "off needs nothing of the app's, at a launch or at a running chief's looks"
    );
    for own in [None, Some(true)] {
        says(&context, project.id, own, "", None);
        let before = asked(&context);
        relaunch(&context, project.id);
        assert!(asked(&context) > before, "{own:?}");
    }
    // A member's launch asks nothing of it: with the chief's project saying off, nothing
    // else would.
    says(&context, project.id, Some(false), "", None);
    relaunch(&context, project.id);
    context.pool_task(project.id, "worker", "Write the parser");
    let before = asked(&context);
    for _ in 0..4 {
        context.pass().unwrap();
    }
    assert_eq!(asked(&context), before);
}

#[test]
fn two_projects_keep_their_own_settings_and_each_chief_is_given_its_own() {
    let context = Context::new();
    let first = project_at(&context, "/work/first");
    let second = project_at(&context, "/work/second");
    says(&context, first.id, Some(true), "plans", Some(Variant::Tdd));
    says(
        &context,
        second.id,
        Some(false),
        "elsewhere",
        Some(Variant::CoreHtml),
    );
    relaunch(&context, first.id);
    relaunch(&context, second.id);
    let one = chief_launch(&context, first.id);
    let two = chief_launch(&context, second.id);
    assert_eq!(one["specs"]["variant"], "tdd");
    assert!(
        one["instructions"]
            .as_str()
            .unwrap()
            .contains("tdd in plans at "),
        "{one}"
    );
    assert!(two.get("specs").is_none(), "{two}");
    assert_eq!(two["instructions"], "instructions for chief");
    // Turning the second on leaves the first as it was.
    says(&context, second.id, Some(true), "", Some(Variant::CoreHtml));
    relaunch(&context, second.id);
    assert_eq!(
        chief_launch(&context, second.id)["specs"]["variant"],
        "core-html"
    );
    assert_eq!(chief_launch(&context, first.id)["specs"]["variant"], "tdd");
}

#[test]
fn a_skill_the_harness_has_installed_is_the_one_the_window_is_given_and_its_text_names_that_file() {
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    says(&context, project.id, Some(true), "", Some(Variant::Tdd));
    let installed = "/home/me/.claude/skills/specmint-tdd/SKILL.md";
    *context.adapter.specmint_installed.borrow_mut() = Some(installed.to_owned());
    relaunch(&context, project.id);
    let launch = chief_launch(&context, project.id);
    assert_eq!(
        launch["specs"],
        json!({ "variant": "tdd", "folder": ".specs", "skill": installed, "installed": true })
    );
    assert_eq!(
        launch["instructions"],
        format!("instructions for chief with specs: tdd in .specs at {installed}")
    );
}

#[test]
fn a_skill_the_harness_has_installed_serves_only_a_project_that_keeps_its_specs_where_it_says() {
    // The installed copy calls `.specs` the folder and is never edited for one project:
    // a chief of a project on `docs/specs` that was pointed at it went by it (T-662).
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    says(
        &context,
        project.id,
        Some(true),
        "docs/specs",
        Some(Variant::Tdd),
    );
    let installed = "/home/me/.claude/skills/specmint-tdd/SKILL.md";
    *context.adapter.specmint_installed.borrow_mut() = Some(installed.to_owned());
    relaunch(&context, project.id);
    let launch = chief_launch(&context, project.id);
    is_given(&launch, "tdd", "docs/specs");
    assert_eq!(launch["specs"]["installed"], false, "{launch}");
    assert!(
        !launch["instructions"].as_str().unwrap().contains(installed),
        "the text does not name the installed copy: {launch}"
    );
    assert_eq!(*context.adapter.specmint_folders.borrow(), ["docs/specs"]);
    // The same project with its specs in `.specs` is given the installed one, as it was.
    says(
        &context,
        project.id,
        Some(true),
        ".specs",
        Some(Variant::Tdd),
    );
    relaunch(&context, project.id);
    let launch = chief_launch(&context, project.id);
    assert_eq!(launch["specs"]["installed"], true, "{launch}");
}

#[test]
fn a_lead_is_never_given_specs_whatever_the_project_says_and_the_chief_still_is() {
    let context = Context::new();
    let project = project_at(&context, "/work/app");
    says(&context, project.id, Some(true), "", Some(Variant::Core));
    app_says(&context, true);
    context
        .ledger
        .borrow_mut()
        .add_lead(
            project.id,
            &cf_ledger::NewLead {
                harness: "claude-code".to_owned(),
                model: Some("claude-opus-5".to_owned()),
                effort: None,
                model_name: None,
                scope: "the billing service".to_owned(),
                own_hands: false,
            },
        )
        .unwrap();
    let view = context.project(project.id);
    let by = |handle: &str| {
        view.participants
            .iter()
            .find(|participant| participant.handle == handle)
            .unwrap()
    };
    assert!(by("lead-1").lead.is_some());
    assert!(context
        .dispatcher
        .specs_folder(&view, by("chief"))
        .is_some());
    assert_eq!(context.dispatcher.specs_folder(&view, by("lead-1")), None);
    assert!(context
        .dispatcher
        .ordinary_specs_section(&view, by("lead-1"))
        .unwrap()
        .is_none());
}
