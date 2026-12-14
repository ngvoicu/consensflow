//! The Specmint skill a Claude chief is given where its project has specs on:
//! ConsensFlow's own copy, kept where it is the same for every launch and given
//! to Claude via `permissions.additionalDirectories` in `--settings` (no
//! `--add-dir`, which would prompt on every start), and nothing else of the
//! launch moves; or the human's own, where Claude has the variant installed,
//! and then none is written.

use std::fs;
use std::path::Path;

use cf_base::path;
use cf_harness::contract::{Adapter, LaunchId, Prepared, Skill, Specs};
use cf_proto::specs::Variant;
use serde_json::Value;

use super::{prepare, Home, Request, LAUNCH};
use crate::kept;

/// The additional directories Claude's launch settings file declares, and no `--add-dir` flag.
fn additional_directories(plan: &Prepared) -> Vec<String> {
    assert!(
        !plan.argv.iter().any(|arg| arg == "--add-dir"),
        "Claude must not pass --add-dir: {:?}",
        plan.argv
    );
    let at = plan
        .argv
        .iter()
        .position(|arg| arg == "--settings")
        .unwrap();
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&plan.argv[at + 1]).unwrap()).unwrap();
    settings["permissions"]["additionalDirectories"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// The names in the skills folder of a launch's role: the role's own skill,
/// and nothing of Specmint, which is kept elsewhere.
fn role_skills(home: &Home) -> Vec<String> {
    kept::names_in(&path::join(&[
        &home.launch_folder(),
        "role",
        ".claude",
        "skills",
    ]))
}

#[test]
fn a_chief_given_specs_has_the_skill_kept_for_every_launch_and_claude_is_given_that_folder_as_one_more_and_nothing_else_of_its_launch_moves(
) {
    for variant in Variant::ALL {
        let home = Home::new();
        let off = prepare(&home.adapter(), &Request::chief()).unwrap();
        assert_eq!(additional_directories(&off), Vec::<String>::new());
        assert_eq!(
            role_skills(&home),
            ["consensflow-chief"],
            "with specs off the launch holds the role alone"
        );
        let request = Request {
            specs: Some(variant),
            ..Request::chief()
        };
        let on = prepare(&home.adapter(), &request).unwrap();
        let root = kept::root(home.var("CONSENSFLOW_HOME"), "claude", variant);
        assert_eq!(
            on.argv, off.argv,
            "{variant:?}: the command line carries no --add-dir"
        );
        assert_eq!(
            additional_directories(&on),
            [root.as_str()],
            "{variant:?}: the copy's root is declared in settings permissions.additionalDirectories"
        );
        assert_eq!((on.env, on.drop_env), (off.env, off.drop_env));
        assert_eq!(
            role_skills(&home),
            ["consensflow-chief"],
            "{variant:?}: the role's folder is the role's alone"
        );
        let skill = kept::skill(home.var("CONSENSFLOW_HOME"), "claude", variant);
        assert_eq!(
            kept::names_in(&path::join(&[&root, ".claude", "skills"])),
            [variant.skill_name()],
            "{variant:?}: Claude finds the skill under the folder's own `.claude/skills`"
        );
        assert_eq!(
            fs::read(path::join(&[&skill, "SKILL.md"])).unwrap(),
            fs::read(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../skill/specmint")
                    .join(variant.as_str())
                    .join("SKILL.md")
            )
            .unwrap(),
            "{variant:?}: the variant as it is vendored"
        );
        assert_eq!(
            home.adapter().specmint(variant, ".specs").unwrap(),
            Skill::Own(path::join(&[&skill, "SKILL.md"])),
            "{variant:?}: the place the role text names is the place written"
        );
    }
}

#[test]
fn a_second_launch_of_the_chief_is_given_the_same_folder_and_writes_nothing_of_it_again() {
    let home = Home::new();
    let request = Request {
        specs: Some(Variant::Tdd),
        ..Request::chief()
    };
    let first = prepare(&home.adapter(), &request).unwrap();
    let root = kept::root(home.var("CONSENSFLOW_HOME"), "claude", Variant::Tdd);
    // Nothing is to be written: a file made read-only has no write to take.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let skill = kept::skill(home.var("CONSENSFLOW_HOME"), "claude", Variant::Tdd);
        let file = path::join(&[&skill, "SKILL.md"]);
        fs::set_permissions(file, fs::Permissions::from_mode(0o400)).unwrap();
    }
    let second = prepare(&home.adapter(), &request).unwrap();
    assert_eq!(second.argv, first.argv);
    assert_eq!(additional_directories(&second), [root]);
}

#[test]
fn a_chief_whose_claude_has_the_variant_installed_is_given_nothing_of_it_and_a_variant_installed_that_is_not_the_one_is_left_as_it_is(
) {
    let home = Home::new();
    let skills = path::join(&[home.var("CLAUDE_CONFIG_DIR"), "skills"]);
    let skill = |name: &str| {
        let folder = path::join(&[&skills, name]);
        fs::create_dir_all(&folder).unwrap();
        let file = path::join(&[&folder, "SKILL.md"]);
        fs::write(
            &file,
            format!("---\nname: {name}\n---\nthe human's own {name}\n"),
        )
        .unwrap();
        file
    };
    let tdd = skill("specmint-tdd");
    let adapter = home.adapter();
    // The variant the project chose is installed: that copy is the window's.
    assert_eq!(
        adapter.specmint(Variant::Tdd, ".specs").unwrap(),
        Skill::Global(tdd.clone())
    );
    // An adapter of its own for each launch: the session it names is its own too.
    let off = prepare(&home.adapter(), &Request::chief()).unwrap();
    let request = Request {
        specs: Some(Variant::Tdd),
        ..Request::chief()
    };
    let on = prepare(&home.adapter(), &request).unwrap();
    assert_eq!(on.argv, off.argv, "Claude is told no more than it was");
    assert_eq!(additional_directories(&on), Vec::<String>::new());
    assert!(
        !Path::new(home.var("CONSENSFLOW_HOME"))
            .join("integrations")
            .join("specmint")
            .exists(),
        "nothing of ConsensFlow's is written"
    );
    // Another variant is chosen: the installed one is no copy of it, and is not touched.
    let request = Request {
        specs: Some(Variant::Core),
        ..Request::chief()
    };
    let before = fs::read(&tdd).unwrap();
    assert!(matches!(
        adapter.specmint(Variant::Core, ".specs").unwrap(),
        Skill::Own(_)
    ));
    let own = prepare(&home.adapter(), &request).unwrap();
    assert_eq!(own.argv, off.argv);
    assert_eq!(
        additional_directories(&own),
        [kept::root(
            home.var("CONSENSFLOW_HOME"),
            "claude",
            Variant::Core
        )]
    );
    assert_eq!(
        kept::names_in(&kept::skills(
            home.var("CONSENSFLOW_HOME"),
            "claude",
            Variant::Core
        )),
        ["specmint-core"]
    );
    assert_eq!(
        fs::read(&tdd).unwrap(),
        before,
        "the human's own is as it was"
    );
}

#[test]
fn a_chief_of_a_project_whose_specs_are_in_another_folder_is_given_a_copy_that_names_it_whether_or_not_claude_has_the_variant_installed(
) {
    let home = Home::new();
    // Installed by the human, and never edited for one project: its files call `.specs` the
    // folder (T-662).
    let folder = path::join(&[home.var("CLAUDE_CONFIG_DIR"), "skills", "specmint-core"]);
    fs::create_dir_all(&folder).unwrap();
    let installed = path::join(&[&folder, "SKILL.md"]);
    let words = "---\nname: specmint-core\n---\nthe human's own, in .specs/registry.md\n";
    fs::write(&installed, words).unwrap();
    let adapter = home.adapter();
    assert_eq!(
        adapter.specmint(Variant::Core, ".specs").unwrap(),
        Skill::Global(installed.clone())
    );
    let Skill::Own(copy) = adapter.specmint(Variant::Core, "docs/specs").unwrap() else {
        panic!("a copy of its own for another folder");
    };
    let request = Request {
        specs: Some(Variant::Core),
        folder: "docs/specs",
        ..Request::chief()
    };
    let on = prepare(&home.adapter(), &request).unwrap();
    let dirs = additional_directories(&on);
    assert!(
        dirs.iter()
            .any(|dir| copy.starts_with(dir.as_str()) && dir.contains("specmint")),
        "Claude's settings declare the folder the copy is kept in: {dirs:?}"
    );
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
