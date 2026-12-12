//! How a Devin window is launched, and the role it is given (Node's Devin
//! adapter suite, and the Devin cases of its role-skills suite).

use std::fs;
use std::path::Path;

use cf_base::path;
use cf_harness::contract::{Adapter, Agent, LaunchId, Prepared, Skill, Specs};
use cf_harness::testing::{called, finished};
use cf_proto::specs::Variant;
use serde_json::{json, Value};

use super::fixtures::*;
use crate::kept;

#[test]
fn launches_devin_on_its_own_config_in_full_permission_mode_with_the_task_in_a_prompt_file() {
    let home = Home::new();
    let plan = prepare(&home.adapter(), &Request::default()).unwrap();
    let root = home.folder();
    assert_eq!(plan.native_session, None, "Devin names the session itself");
    let mut argv = vec![home.executable.clone()];
    argv.extend(words(&["--config", &path::join(&[&root, "config.json"])]));
    argv.extend(words(&[
        "--model",
        "swe-1-6-slow",
        "--permission-mode",
        "dangerous",
        "--respect-workspace-trust",
        "false",
        "--prompt-file",
        &path::join(&[&root, "prompt.txt"]),
    ]));
    assert_eq!(plan.argv, argv);
    assert_eq!(
        fs::read_to_string(path::join(&[&root, "prompt.txt"])).unwrap(),
        TASK
    );
    assert_eq!(
        plan.env
            .iter()
            .find(|(name, _)| name == "CHISEL_PURE_ACP_WIRE_LOG"),
        Some(&(
            "CHISEL_PURE_ACP_WIRE_LOG".to_owned(),
            path::join(&[&root, "wire.jsonl"])
        ))
    );
    let config: Value =
        serde_json::from_str(&fs::read_to_string(path::join(&[&root, "config.json"])).unwrap())
            .unwrap();
    let mut hooks: Vec<&String> = config["hooks"].as_object().unwrap().keys().collect();
    hooks.sort();
    assert_eq!(hooks, ["PreToolUse", "SessionStart"]);
    assert_eq!(
        config["hooks"]["PreToolUse"][0]["matcher"],
        "ask_user_question"
    );
    assert_eq!(config["auto_update"], false);
}

#[test]
fn leaves_the_chiefs_question_tool_to_devins_own_dialog_where_the_human_answers_it() {
    let home = Home::new();
    prepare(&home.adapter(), &Request::chief()).unwrap();
    let config: Value = serde_json::from_str(
        &fs::read_to_string(path::join(&[&home.folder(), "config.json"])).unwrap(),
    )
    .unwrap();
    assert_eq!(config["hooks"]["PreToolUse"], json!([]));
}

#[test]
fn asks_devin_its_version_once_not_at_every_launch_and_refuses_one_too_old() {
    let home = Home::new();
    home.says("devin 3000.11.3 (9c803229faa4)");
    let adapter = home.adapter();
    let other = |n: u8| format!("3d4e5f60-7182-4394-8dbe-2f3a4b5c6d7{n}");
    let question = format!("{} --version", called(Path::new(&home.executable)));
    prepare_as(&adapter, &Request::default(), &other(1)).unwrap();
    prepare_as(&adapter, &Request::default(), &other(2)).unwrap();
    assert_eq!(
        home.asked(),
        std::slice::from_ref(&question),
        "one question for an unchanged Devin"
    );
    // An update gives the file another size and time: it is asked again.
    fs::write(&home.executable, "#!/bin/sh\n# an older Devin\nexit 0\n").unwrap();
    home.says("devin 3000.9.1 (00000000)");
    let Err(refused) = prepare_as(&adapter, &Request::default(), &other(3)) else {
        panic!("a Devin too old");
    };
    assert!(refused.contains("3000.10.21 or newer"), "{refused}");
    assert_eq!(home.asked(), std::slice::from_ref(&question));
}

#[test]
fn launches_a_catalog_agent_on_devins_own_id_the_family_with_its_level() {
    let home = Home::new();
    let request = Request {
        agent: Some(Agent {
            model: Some("claude-opus-5-5"),
            effort: Some("max"),
            ..Agent::default()
        }),
        ..Request::default()
    };
    let plan = prepare(&home.adapter(), &request).unwrap();
    let at = plan.argv.iter().position(|arg| arg == "--model").unwrap();
    assert_eq!(plan.argv[at + 1], "claude-opus-5-5-max");
}

#[test]
fn resumes_the_session_it_has() {
    let home = Home::new();
    let plan = prepare(&home.adapter(), &Request::resumed("mild-coin")).unwrap();
    assert_eq!(plan.native_session.as_deref(), Some("mild-coin"));
    assert_eq!(
        plan.argv[3..],
        words(&[
            "--resume",
            "mild-coin",
            "--model",
            "swe-1-6-slow",
            "--permission-mode",
            "dangerous",
            "--respect-workspace-trust",
            "false",
        ])
    );
}

#[test]
fn can_go_on_with_a_session_whose_store_holds_a_message_of_the_users_and_not_with_one_it_holds_none_of(
) {
    let home = Home::new();
    let devin = home.adapter();
    assert_eq!(
        finished(devin.resumable("calm-river")),
        Some(false),
        "Devin's store is not there yet: no session of it was written, so none has a message to go on with"
    );
    let store = home.store();
    assert_eq!(
        finished(devin.resumable("calm-river")),
        Some(false),
        "the store has no row of the session: Devin writes it with the first message"
    );
    store.begins("calm-river");
    assert_eq!(
        finished(devin.resumable("calm-river")),
        Some(false),
        "nothing was said in it"
    );
    store.says("calm-river", "system", "You are Devin.");
    assert_eq!(
        finished(devin.resumable("calm-river")),
        Some(false),
        "what Devin writes of itself is no turn"
    );
    store.begins("brisk-ember");
    store.says("brisk-ember", "user", "Write the parser");
    assert_eq!(finished(devin.resumable("brisk-ember")), Some(true));
}

/// T-1388 (Devin 3000.12.43, the Mac, 2026-11-10): `/compact` on a finished session leaves
/// its main chain a new one of system messages and the summary, with the messages it sums up
/// off the chain, and a session read for a message of the user's on it was taken for one
/// Devin holds nothing of: a follow-up for it was paused ("the conversation it follows
/// cannot be gone on in"), and any other task for its window began a new conversation.
#[test]
fn can_go_on_with_a_session_devin_compacted_though_its_chain_holds_no_message_of_the_users() {
    let home = Home::new();
    let devin = home.adapter();
    let store = home.store();
    store.begins("calm-river");
    store.says("calm-river", "system", "You are Devin.");
    store.begins("tall-pine");
    store.is_compacted("tall-pine");
    assert_eq!(
        finished(devin.resumable("tall-pine")),
        Some(true),
        "its summary is the conversation, which a window opened on it goes on in"
    );
    assert_eq!(
        finished(devin.resumable("calm-river")),
        Some(false),
        "what Devin writes of itself, and no summary of a conversation, is still no turn"
    );
}

#[test]
fn tells_devin_on_windows_to_name_files_the_way_its_file_tools_write_them_and_nowhere_else() {
    let role = "# ConsensFlow worker\n\nRole text for the test.";
    let role_of = |home: &Home| {
        let plan = prepare(&home.adapter(), &Request::default()).unwrap();
        let (_, file) = plan
            .env
            .iter()
            .find(|(name, _)| name == "CF_DEVIN_ROLE_FILE")
            .unwrap();
        fs::read_to_string(file).unwrap()
    };
    let windows = role_of(&Home::windows());
    assert!(windows.starts_with(role));
    assert!(windows.contains("never /c/\u{2026} paths"), "{windows}");
    // A Windows machine is Windows whatever its environment says.
    let elsewhere = role_of(&Home::new());
    assert_eq!(
        elsewhere,
        if cfg!(windows) {
            windows
        } else {
            role.to_owned()
        }
    );
}

#[test]
fn every_role_enters_devin_with_its_whole_text_already_loaded() {
    let staff = "| saved-worker | worker | Complex work |";
    for name in [
        "chief",
        "advisor",
        "worker",
        "reviewer",
        "tester",
        "designer",
        "frontend",
        "architect",
        "researcher",
        "integrator",
    ] {
        let home = Home::new();
        let content = if name == "chief" {
            format!("# ConsensFlow chief\n\n{staff}\n\nPreserve \"quotes\", `backticks`, $HOME\nand newlines.")
        } else {
            format!(
                "# ConsensFlow {name}\n\nPreserve \"quotes\", `backticks`, $HOME\nand newlines."
            )
        };
        let request = Request {
            role: name,
            instructions: content.clone(),
            ..Request::default()
        };
        let plan = prepare(&home.adapter(), &request).unwrap();
        let (_, file) = plan
            .env
            .iter()
            .find(|(var, _)| var == "CF_DEVIN_ROLE_FILE")
            .unwrap();
        assert!(
            file.replace('\\', "/")
                .ends_with(&format!("/consensflow-{name}/SKILL.md")),
            "{file}"
        );
        let loaded = fs::read_to_string(file).unwrap();
        assert!(loaded.contains(&content), "the whole role text is loaded");
        assert_eq!(loaded.contains(staff), name == "chief", "{name}");
    }
}

#[test]
fn gives_each_launch_a_role_file_of_its_own_one_chief_never_reads_another_projects_staff() {
    let home = Home::new();
    let adapter = home.adapter();
    let first = prepare_as(
        &adapter,
        &Request {
            instructions: "| saved-worker | worker |".to_owned(),
            ..Request::chief()
        },
        LAUNCH,
    )
    .unwrap();
    let second = prepare_as(
        &adapter,
        &Request {
            instructions: "no staff".to_owned(),
            ..Request::chief()
        },
        "3d4e5f60-7182-4394-8dbe-2f3a4b5c6d7e",
    )
    .unwrap();
    let file = |plan: &Prepared| {
        plan.env
            .iter()
            .find(|(name, _)| name == "CF_DEVIN_ROLE_FILE")
            .unwrap()
            .1
            .clone()
    };
    assert!(file(&first).starts_with(&home.folder()), "{}", file(&first));
    let (one, two) = (
        fs::read_to_string(file(&first)).unwrap(),
        fs::read_to_string(file(&second)).unwrap(),
    );
    assert!(one.starts_with("| saved-worker | worker |"));
    assert!(!two.contains("saved-worker"));
}

#[test]
fn refuses_a_window_without_its_role_text_and_writes_it_in_a_private_file() {
    let home = Home::new();
    let empty = Request {
        instructions: String::new(),
        ..Request::default()
    };
    // On Windows too: the note on naming files there is added to a role
    // text, never made one (seen against Node's launch on Windows, 2026-10-05).
    let refused = prepare(&home.adapter(), &empty);
    assert_eq!(
        refused.err().as_deref(),
        Some("the worker window needs its role text")
    );
    let home = Home::new();
    let plan = prepare(&home.adapter(), &Request::default()).unwrap();
    let (_, file) = plan
        .env
        .iter()
        .find(|(name, _)| name == "CF_DEVIN_ROLE_FILE")
        .unwrap();
    // Windows has no POSIX modes; its files answer 0o666 whatever the writer asked.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    #[cfg(not(unix))]
    let _ = file;
}

/// Where the skills of a launch's role are, for the launch `id`.
fn role_skills(home: &Home, id: &str) -> String {
    path::join(&[
        &home.root,
        "consensflow",
        "integrations",
        "devin",
        id,
        "role",
        ".claude",
        "skills",
    ])
}

#[test]
fn a_chief_given_specs_has_the_skill_kept_for_every_launch_and_devin_is_given_nothing_more_than_its_role_text_which_names_it(
) {
    const OFF: &str = "3d4e5f60-7182-4394-8dbe-2f3a4b5c6d70";
    const ON: &str = "3d4e5f60-7182-4394-8dbe-2f3a4b5c6d71";
    for variant in Variant::ALL {
        let home = Home::new();
        let adapter = home.adapter();
        let off = prepare_as(&adapter, &Request::chief(), OFF).unwrap();
        let chief = Request {
            specs: Some(variant),
            ..Request::chief()
        };
        let on = prepare_as(&adapter, &chief, ON).unwrap();
        let moved = |text: &str| text.replace(ON, OFF);
        assert_eq!(
            on.argv.iter().map(|arg| moved(arg)).collect::<Vec<_>>(),
            off.argv,
            "{variant:?}"
        );
        assert_eq!(
            on.env
                .iter()
                .map(|(name, value)| (name.clone(), moved(value)))
                .collect::<Vec<_>>(),
            off.env
        );
        assert_eq!(
            fs::read_dir(role_skills(&home, OFF)).unwrap().count(),
            1,
            "specs off: the role alone"
        );
        let consensflow = path::join(&[&home.root, "consensflow"]);
        let skill = path::join(&[&kept::skill(&consensflow, "devin", variant), "SKILL.md"]);
        assert_eq!(
            adapter.specmint(variant, ".specs").unwrap(),
            Skill::Own(skill.clone()),
            "{variant:?}: the place the role text names is the place written"
        );
        assert!(fs::read_to_string(&skill)
            .unwrap()
            .starts_with(&format!("---\nname: {}\n", variant.skill_name())));
        assert_eq!(
            fs::read_dir(role_skills(&home, ON)).unwrap().count(),
            1,
            "the role's skill alone: this one is kept beside no launch's"
        );
        // Devin reads the launches' folders for their wire logs, and a folder
        // that holds a copy of a skill is none of them.
        assert_eq!(
            kept::names_in(&path::join(&[&consensflow, "integrations", "devin"])),
            [OFF, ON],
            "{variant:?}: the folder of Devin's launches holds launches"
        );
    }
}

#[test]
#[cfg(unix)]
fn a_devin_that_has_the_variant_installed_in_its_config_or_the_agents_skills_is_given_nothing_of_ours_and_another_variant_installed_is_left_alone(
) {
    let home = Home::new();
    let adapter = home.adapter();
    let install = |folder: &str, name: &str| {
        let dir = path::join(&[&home.root, folder, name]);
        fs::create_dir_all(&dir).unwrap();
        let file = path::join(&[&dir, "SKILL.md"]);
        fs::write(&file, format!("---\nname: {name}\n---\nthe human's own\n")).unwrap();
        file
    };
    let own = install("config/devin/skills", "specmint-core-html");
    let shared = install("home/.agents/skills", "specmint-tdd");
    for (n, (variant, file)) in [(Variant::CoreHtml, &own), (Variant::Tdd, &shared)]
        .into_iter()
        .enumerate()
    {
        let id = format!("3d4e5f60-7182-4394-8dbe-2f3a4b5c6d8{n}");
        assert_eq!(
            adapter.specmint(variant, ".specs").unwrap(),
            Skill::Global(file.clone())
        );
        let chief = Request {
            specs: Some(variant),
            ..Request::chief()
        };
        prepare_as(&adapter, &chief, &id).unwrap();
        assert_eq!(
            fs::read_dir(role_skills(&home, &id)).unwrap().count(),
            1,
            "{variant:?}: nothing is written"
        );
    }
    let before = (fs::read(&own).unwrap(), fs::read(&shared).unwrap());
    let id = "3d4e5f60-7182-4394-8dbe-2f3a4b5c6d90";
    let chief = Request {
        specs: Some(Variant::Core),
        ..Request::chief()
    };
    prepare_as(&adapter, &chief, id).unwrap();
    assert_eq!(
        kept::names_in(&kept::skills(
            &path::join(&[&home.root, "consensflow"]),
            "devin",
            Variant::Core
        )),
        ["specmint-core"]
    );
    assert_eq!(
        (fs::read(&own).unwrap(), fs::read(&shared).unwrap()),
        before
    );
}

#[test]
#[cfg(unix)]
fn a_chief_of_a_project_whose_specs_are_in_another_folder_is_given_a_copy_that_names_it_whether_or_not_devin_has_the_variant_installed(
) {
    let home = Home::new();
    let adapter = home.adapter();
    // Installed by the human, and never edited for one project: its files call `.specs` the
    // folder (T-662).
    let dir = path::join(&[&home.root, "home/.agents/skills", "specmint-tdd"]);
    fs::create_dir_all(&dir).unwrap();
    let installed = path::join(&[&dir, "SKILL.md"]);
    let words = "---\nname: specmint-tdd\n---\nthe human's own, in .specs/registry.md\n";
    fs::write(&installed, words).unwrap();
    assert_eq!(
        adapter.specmint(Variant::Tdd, ".specs").unwrap(),
        Skill::Global(installed.clone())
    );
    let Skill::Own(copy) = adapter.specmint(Variant::Tdd, "docs/specs").unwrap() else {
        panic!("a copy of its own for another folder");
    };
    let chief = Request {
        specs: Some(Variant::Tdd),
        folder: "docs/specs",
        ..Request::chief()
    };
    prepare_as(&adapter, &chief, "3d4e5f60-7182-4394-8dbe-2f3a4b5c6d90").unwrap();
    kept::names_only(&copy, "docs/specs");
    assert_eq!(
        fs::read_to_string(&installed).unwrap(),
        words,
        "not touched"
    );
}

#[test]
fn a_chief_whose_window_is_open_is_given_the_skill_for_its_folder_where_a_launch_would_have_it() {
    let home = Home::new();
    let adapter = home.adapter();
    let variant = Variant::Tdd;
    let Skill::Own(file) = adapter.specmint(variant, "docs/specs").unwrap() else {
        panic!("a copy of its own for another folder");
    };
    assert!(
        fs::metadata(&file).is_err(),
        "nothing is written before the window is told"
    );
    let skill = Skill::Own(file.clone());
    let specs = Specs {
        variant,
        folder: "docs/specs",
        skill: &skill,
    };
    let id = LaunchId::new(LAUNCH).unwrap();
    adapter.place_specmint(&specs, &id).unwrap();
    kept::names_only(&file, "docs/specs");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../skill/specmint")
                .join(variant.as_str())
                .join("SKILL.md")
        )
        .unwrap()
        .replace(".specs", "docs/specs"),
        "the words a launch writes for the folder"
    );
    // Told again, it leaves what is there as it is.
    let first = fs::read(&file).unwrap();
    adapter.place_specmint(&specs, &id).unwrap();
    assert_eq!(fs::read(&file).unwrap(), first);
}

#[test]
fn a_leads_devin_window_is_opened_as_the_chiefs_and_never_as_a_members() {
    // Each seat with a handle of its own, as every real one has, so that nothing a window is
    // opened with can be read off the chief's.
    // Each on a home of its own, so that what a launch draws is the same.
    let handle_of = |role: &str| match role {
        "lead" => "lead-1",
        "worker" => "worker-1",
        _ => "chief",
    };
    let shape = |role: &'static str| {
        let home = Home::new();
        let plan = prepare(
            &home.adapter(),
            &Request {
                role,
                handle: handle_of(role),
                ..Request::chief()
            },
        )
        .unwrap();
        cf_harness::testing::shape_of(&plan, role, &home.root)
    };
    let chief = shape("chief");
    cf_harness::testing::assert_same_shape(&shape("lead"), &chief);
    assert_ne!(
        shape("worker"),
        chief,
        "a member's settings differ from a coordinator's, so the likeness above says something"
    );
}
