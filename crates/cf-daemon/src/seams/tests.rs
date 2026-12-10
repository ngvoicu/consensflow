//! The daemon's seams of the engine: what a window starts with, the ids and
//! files of a launch, an adapter for each harness, and where the engine's work
//! runs: on the executor, drained and driven, a panic in it written down.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::task::{Context, Poll, Waker};

use cf_engine::runtime::next_turn;
use cf_harness::contract::Work;
use cf_harness::testing::Fakes;
use cf_proto::agents::Harness;
use tokio::sync::Notify;
use tokio::task::LocalSet;

use super::*;
use crate::files::{Log, Trace};
use crate::testing::{scene, worked, Worked};

fn participant<'a>(project: &'a ProjectView, handle: &str) -> &'a ParticipantView {
    project
        .participants
        .iter()
        .find(|participant| participant.handle == handle)
        .unwrap()
}

#[test]
fn a_window_starts_with_its_url_project_participant_and_the_bundle_first_on_its_path() {
    let scene = scene();
    // The app named its Node to the daemon before the deletion release, and
    // the daemon passed it on to every window; nothing is bundled to name now,
    // and a variable left in the environment reaches no window.
    let env = Env::from_vars([
        ("CONSENSFLOW_NODE", "/opt/consensflow/node"),
        ("PATH", "/usr/bin:/bin"),
        ("HOME", "/home/me"),
    ]);
    let window = WindowEnv::new(&env, "http://127.0.0.1:4242", "/opt/consensflow/bin");
    let started = window.env(participant(&scene.project, "zeus"), &scene.project);
    let delimiter = if cfg!(windows) { ';' } else { ':' };
    assert_eq!(
        started,
        [
            (
                "CONSENSFLOW_URL".to_owned(),
                "http://127.0.0.1:4242".to_owned()
            ),
            (
                "CONSENSFLOW_PROJECT".to_owned(),
                scene.project.id.to_string()
            ),
            ("CONSENSFLOW_PARTICIPANT".to_owned(), "zeus".to_owned()),
            (
                "PATH".to_owned(),
                format!("/opt/consensflow/bin{delimiter}/usr/bin:/bin")
            ),
        ]
    );
}

#[test]
fn a_daemon_with_no_path_gives_its_windows_the_bundle_alone() {
    let scene = scene();
    for env in [Env::default(), Env::from_vars([("PATH", "")])] {
        let window = WindowEnv::new(&env, "http://127.0.0.1:1", "/bundle/bin");
        let started = window.env(participant(&scene.project, "chief"), &scene.project);
        assert_eq!(
            started.last(),
            Some(&("PATH".to_owned(), "/bundle/bin".to_owned()))
        );
    }
}

/// What the app took of a terminal's environment for its daemon reaches every window's
/// pane, which the pane host starts from the app's own environment (T-540): the names
/// the app said, first, so that ConsensFlow's own and the harness's win over them; never
/// a variable of ConsensFlow's, nor the PATH twice, nor one the daemon does not have.
#[test]
fn every_window_is_given_what_the_app_took_of_a_terminals_environment_before_its_own() {
    let scene = scene();
    let env = Env::from_vars([
        (
            TERMINAL_ENV,
            r#"["LANG","PNPM_HOME","EMPTY_BY_THE_RC","CONSENSFLOW_URL","CONSENSFLOW_HOME","Path","NOT_THERE"]"#,
        ),
        ("LANG", "en_GB.UTF-8"),
        ("PNPM_HOME", "/home/me/Library/pnpm"),
        ("CONSENSFLOW_URL", "http://elsewhere"),
        // One of ConsensFlow's that is no window's: the app's own, never given to a window.
        ("CONSENSFLOW_HOME", "/elsewhere/consensflow"),
        ("Path", "/rc/bin"),
        ("PATH", "/usr/bin"),
        ("NOT_NAMED", "kept out"),
        ("EMPTY_BY_THE_RC", ""),
    ]);
    let window = WindowEnv::new(&env, "http://127.0.0.1:4242", "/bundle/bin");
    let started = window.env(participant(&scene.project, "zeus"), &scene.project);
    let names: Vec<&str> = started.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "LANG",
            "PNPM_HOME",
            "EMPTY_BY_THE_RC",
            "CONSENSFLOW_URL",
            "CONSENSFLOW_PROJECT",
            "CONSENSFLOW_PARTICIPANT",
            "PATH"
        ]
    );
    assert_eq!(started[0].1, "en_GB.UTF-8");
    assert_eq!(started[2].1, "", "an rc's `export NAME=` is given as it is");
    assert_eq!(
        started[3].1, "http://127.0.0.1:4242",
        "ConsensFlow's own address"
    );
    // A daemon the app said nothing to gives what it always gave.
    let plain = WindowEnv::new(&Env::from_vars([("LANG", "C")]), "http://127.0.0.1:1", "/b");
    let started = plain.env(participant(&scene.project, "zeus"), &scene.project);
    assert!(
        !started.iter().any(|(name, _)| name == "LANG"),
        "{started:?}"
    );
}

/// A terminal asked inside an agent's shell has its session's variables, every harness's
/// (T-971): the app names them with the rest it took, and no window is given one, which it
/// would be taken for. The pane host takes them out of what a pane inherits.
#[test]
fn no_window_is_given_a_harness_session_a_terminal_was_asked_in() {
    let scene = scene();
    let marked: Vec<&str> = Harness::ALL
        .into_iter()
        .flat_map(Harness::session_variables)
        .copied()
        .collect();
    let mut named = vec!["LANG"];
    named.extend(&marked);
    let mut vars = vec![
        (
            TERMINAL_ENV.to_owned(),
            serde_json::to_string(&named).unwrap(),
        ),
        ("LANG".to_owned(), "en_GB.UTF-8".to_owned()),
    ];
    vars.extend(
        marked
            .iter()
            .map(|name| ((*name).to_owned(), "the-parent's".to_owned())),
    );
    let window = WindowEnv::new(&Env::from_vars(vars), "http://127.0.0.1:1", "/bundle/bin");
    let started = window.env(participant(&scene.project, "zeus"), &scene.project);
    let names: Vec<&str> = started.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "LANG",
            "CONSENSFLOW_URL",
            "CONSENSFLOW_PROJECT",
            "CONSENSFLOW_PARTICIPANT",
            "PATH"
        ]
    );
}

/// The roles a project's staff holds, as the engine gives a chief's text them.
fn held(project: &ProjectView) -> Vec<&'static str> {
    cf_engine::roles::held_roles(&cf_engine::roles::staff_of(project))
}

#[test]
fn own_hands_selects_the_chiefs_text_and_keeps_the_members_text() {
    let scene = scene();
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned());
    let mut project = scene.project.clone();
    let chief = participant(&project, "chief").clone();
    let worker = participant(&project, "zeus").clone();
    let ordinary = texts
        .instructions(&chief, &project, &held(&project), None)
        .unwrap();
    let member = texts
        .instructions(&worker, &project, &held(&project), None)
        .unwrap();
    project.own_hands = true;
    let own = texts
        .instructions(&chief, &project, &held(&project), None)
        .unwrap();
    assert!(
        own.contains("staff of agents, on a ConsensFlow board"),
        "{own}"
    );
    let word = if cf_engine::roles::PATH_ONCE {
        "cf"
    } else {
        "/bundle/bin/cf"
    };
    assert!(own.contains(&format!("run `{word} guide`")), "{own}");
    assert!(own.contains("`/bundle/bin/cf`"), "the path is said: {own}");
    assert!(own.lines().count() < 40, "{own}");
    assert!(
        !own.contains("## Reviews") && !own.contains("| zeus |"),
        "{own}"
    );
    assert!(
        !own.contains("You do not change the project yourself"),
        "{own}"
    );
    assert_eq!(
        texts
            .instructions(&worker, &project, &held(&project), None)
            .unwrap(),
        member
    );
    project.own_hands = false;
    assert_eq!(
        texts
            .instructions(&chief, &project, &held(&project), None)
            .unwrap(),
        ordinary
    );
}

#[test]
fn a_chief_is_given_the_roles_it_is_handed_and_not_those_of_the_table() {
    let scene = scene();
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned());
    let chief = participant(&scene.project, "chief");
    let table = held(&scene.project);
    assert_eq!(table, vec!["worker"], "the scene's staff is one worker");
    let own = texts
        .instructions(chief, &scene.project, &table, None)
        .unwrap();
    assert!(!own.contains("--advice"), "{own}");
    let handed = texts
        .instructions(chief, &scene.project, &["worker", "advisor"], None)
        .unwrap();
    assert!(handed.contains("--advice"), "the advisor handed: {handed}");
    assert!(
        !handed.contains("| advisor |"),
        "its table is the project's: {handed}"
    );
    let none = texts
        .instructions(chief, &scene.project, &["advisor"], None)
        .unwrap();
    assert!(
        !none.contains("task add --tier "),
        "no worker handed: {none}"
    );
}

#[test]
fn the_chief_is_given_its_staff_and_every_role_the_cf_of_its_window() {
    let scene = scene();
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned());
    let chief = texts
        .instructions(
            participant(&scene.project, "chief"),
            &scene.project,
            &held(&scene.project),
            None,
        )
        .unwrap();
    assert!(
        chief.contains("| zeus | worker | Standard work |"),
        "{chief}"
    );
    let word = if cf_engine::roles::PATH_ONCE {
        "cf"
    } else {
        "/bundle/bin/cf"
    };
    assert!(
        chief.contains(&format!("\n    {word} task add --tier ")),
        "{chief}"
    );
    assert!(
        chief.contains("`/bundle/bin/cf`"),
        "its window's cf: {chief}"
    );
    assert!(!chief.contains("This window's cf"), "{chief}");
    assert!(!chief.contains("specs"), "specs off: told nothing of them");
    let worker = texts
        .instructions(
            participant(&scene.project, "zeus"),
            &scene.project,
            &held(&scene.project),
            None,
        )
        .unwrap();
    assert!(
        worker.contains(&format!("\n    {word} ask \"…\" ")),
        "{worker}"
    );
    assert!(
        worker.contains("`/bundle/bin/cf`"),
        "its window's cf: {worker}"
    );
}

/// The default install of Windows (`install.ps1`) is in `Program Files`, a path with a space: a
/// quoted word is one word to bash and a string to PowerShell, which runs it only after `&`.
#[test]
fn a_windows_first_word_is_the_path_as_its_harness_s_shell_runs_a_program_by_it() {
    let scene = scene();
    let spaced = "C:/Program Files/ConsensFlow/bin/cf.exe";
    let member_of = |harness: Option<Harness>| {
        let mut member = participant(&scene.project, "zeus").clone();
        member.harness = harness.map(|harness| harness.kind().to_owned());
        member
    };
    let texts = |windows| RoleTexts::new(Env::default(), spaced.to_owned()).on_windows(windows);
    for windows in [false, true] {
        for harness in Harness::ALL {
            let powershell = windows && matches!(harness, Harness::Codex | Harness::Muse);
            let expected = if powershell {
                format!("& '{spaced}'")
            } else {
                format!("'{spaced}'")
            };
            let member = member_of(Some(harness));
            assert_eq!(
                texts(windows).cf(&member).as_str(),
                expected,
                "{harness:?}, windows {windows}"
            );
            let text = texts(windows)
                .instructions(&member, &scene.project, &held(&scene.project), None)
                .unwrap();
            let word = if cf_engine::roles::PATH_ONCE {
                "cf"
            } else {
                expected.as_str()
            };
            assert!(
                text.contains(&format!("\n    {word} ask \"…\" ")),
                "{harness:?}, windows {windows}: {text}"
            );
            assert!(
                text.contains(&format!("`{expected}`")),
                "{harness:?}, windows {windows}, its window's cf: {text}"
            );
        }
        // A participant that names no harness (or one this build does not run) is a bash-like
        // shell's.
        assert_eq!(
            texts(windows).cf(&member_of(None)).as_str(),
            format!("'{spaced}'")
        );
    }
    // A path every shell takes as one word is that word, in each.
    let plain = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned()).on_windows(true);
    for harness in Harness::ALL {
        assert_eq!(
            plain.cf(&member_of(Some(harness))).as_str(),
            "/bundle/bin/cf"
        );
    }
}

#[test]
fn a_chief_given_specs_is_given_the_section_of_them_and_a_member_given_them_is_not() {
    let scene = scene();
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned());
    let specs = ProjectSpecs {
        variant: cf_proto::specs::Variant::CoreHtml,
        folder: "plans",
        skill: "/skills/specmint-core-html/SKILL.md",
    };
    let chief = texts
        .instructions(
            participant(&scene.project, "chief"),
            &scene.project,
            &held(&scene.project),
            Some(&specs),
        )
        .unwrap();
    assert!(chief.contains("## This project's specs"), "{chief}");
    assert!(
        chief.contains("/skills/specmint-core-html/SKILL.md"),
        "{chief}"
    );
    assert!(chief.contains("`plans`"), "{chief}");
    let worker = texts
        .instructions(
            participant(&scene.project, "zeus"),
            &scene.project,
            &held(&scene.project),
            Some(&specs),
        )
        .unwrap();
    assert!(!worker.contains("specs"), "{worker}");
}

#[test]
fn a_role_that_has_no_text_fails_its_launch_in_the_words_of_why() {
    let scene = scene();
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned());
    let mut human = participant(&scene.project, "zeus").clone();
    human.role = "human".to_owned();
    let failed = texts
        .instructions(&human, &scene.project, &held(&scene.project), None)
        .unwrap_err();
    assert_eq!(failed, "no role instructions for human");
}

#[test]
fn every_launch_has_an_id_of_its_own_in_the_shape_of_a_uuid() {
    let ids = RandomLaunchIds::new();
    let drawn: Vec<LaunchId> = (0..20).map(|_| ids.draw().unwrap()).collect();
    for id in &drawn {
        assert_eq!(id.as_str().len(), 36);
        assert_eq!(LaunchId::new(id.as_str()).as_ref(), Some(id));
    }
    for (at, id) in drawn.iter().enumerate() {
        assert!(!drawn[..at].contains(id), "{}", id.as_str());
    }
}

/// A system that gives no randomness.
struct NoEntropy;

impl Entropy for NoEntropy {
    fn fill(&self, _bytes: &mut [u8]) -> Result<(), String> {
        Err("unavailable".to_owned())
    }
}

#[test]
fn a_system_that_gives_no_randomness_gives_no_launch_id_and_says_so() {
    let ids = RandomLaunchIds::with_entropy(Box::new(NoEntropy));
    assert_eq!(
        ids.draw(),
        Err("the system gave no randomness: unavailable".to_owned())
    );
}

#[test]
fn a_launch_s_files_are_forgotten_from_every_harness_s_folder() {
    let home = tempfile::tempdir().unwrap();
    let launch = RandomLaunchIds::new().draw().unwrap();
    for harness in ["claude", "pi", "devin"] {
        let folder = home
            .path()
            .join("integrations")
            .join(harness)
            .join(launch.as_str());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("settings.json"), "{}").unwrap();
    }
    let kept = home
        .path()
        .join("integrations")
        .join("claude")
        .join("not-a-launch");
    std::fs::create_dir_all(&kept).unwrap();
    let errors = Rc::new(Errors::new(
        Rc::new(Log::new(home.path())),
        Rc::new(Trace::new(home.path())),
    ));
    LaunchFolders::new(home.path().to_path_buf(), errors).forget(&launch);
    for harness in ["claude", "pi", "devin"] {
        let folder = home
            .path()
            .join("integrations")
            .join(harness)
            .join(launch.as_str());
        assert!(!folder.exists(), "{harness}");
    }
    assert!(kept.exists(), "what is no launch's stays");
}

#[test]
fn every_harness_whose_windows_open_has_its_adapter_and_no_other_word_has() {
    let home = tempfile::tempdir().unwrap();
    let services = Fakes::new(&Env::default()).services(&Env::default(), home.path());
    let adapters = HarnessAdapters::new(&services);
    for harness in Harness::ALL {
        assert!(
            adapters.adapter(harness.kind()).is_some(),
            "{}",
            harness.kind()
        );
    }
    // The CLI's own name is not the ledger's word for Claude.
    assert!(adapters.adapter("claude").is_none());
    for word in ["", "image", "kimi", "Codex", "mystery"] {
        assert!(adapters.adapter(word).is_none(), "{word:?}");
    }
}

#[tokio::test]
async fn work_spawned_waits_for_a_drain_and_a_drain_runs_it_in_the_order_it_was_woken() {
    LocalSet::new()
        .run_until(async {
            let worked = worked();
            let order = Rc::new(RefCell::new(Vec::new()));
            let chain = Rc::clone(&order);
            worked.spawn.spawn(Box::pin(async move {
                for turn in 0..4 {
                    chain.borrow_mut().push(turn);
                    next_turn().await;
                }
            }));
            let other = Rc::clone(&order);
            worked
                .spawn
                .spawn(Box::pin(async move { other.borrow_mut().push(10) }));
            assert!(order.borrow().is_empty(), "nothing runs until a drain");
            // The local set gets no turn: the whole chain is one drain's.
            worked.spawn.drain();
            assert_eq!(*order.borrow(), [0, 10, 1, 2, 3]);
        })
        .await;
}

#[tokio::test]
async fn a_panic_in_work_apart_is_written_down_and_the_work_after_it_runs() {
    let home = {
        let local = LocalSet::new();
        local
            .run_until(async {
                let worked = worked();
                let ran = Rc::new(Cell::new(0));
                let counted = Rc::clone(&ran);
                worked
                    .spawn
                    .spawn(Box::pin(async { panic!("a launch went wrong") }));
                worked.spawn.apart("a window's exit failed", async {
                    panic!("an exit went wrong");
                });
                worked
                    .spawn
                    .spawn(Box::pin(async move { counted.set(counted.get() + 1) }));
                worked.spawn.drain();
                assert_eq!(ran.get(), 1, "the work after it ran");
                worked.home
            })
            .await
    };
    let log = std::fs::read_to_string(home.path().join("daemon.log")).unwrap();
    assert!(log.contains("error a task failed"), "{log}");
    assert!(log.contains("panic: a launch went wrong"), "{log}");
    assert!(log.contains("error a window's exit failed"), "{log}");
    assert!(log.contains("panic: an exit went wrong"), "{log}");
    let trace = crate::files::settled_trace(home.path()).unwrap();
    assert!(
        trace.contains(r#""reason":"a task failed: a launch went wrong""#),
        "{trace}"
    );
}

/// A wait the test ends by hand: it keeps the waker it was polled with, and is
/// ready once it has been ended.
#[derive(Default)]
struct Hand {
    ended: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

impl Hand {
    fn wait(self: &Rc<Self>) -> Work<'static, ()> {
        let this = Rc::clone(self);
        Box::pin(poll_fn(move |context| {
            if this.ended.get() {
                return Poll::Ready(());
            }
            *this.waker.borrow_mut() = Some(context.waker().clone());
            Poll::Pending
        }))
    }

    /// Wakes whoever waits, with nothing to say yet.
    fn wake(&self) {
        let waker = self.waker.borrow_mut().take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// The wait is over, and whoever waits is woken.
    fn end(&self) {
        self.ended.set(true);
        self.wake();
    }
}

#[tokio::test]
async fn a_wait_its_relay_woke_with_nothing_to_say_has_its_answer_from_its_relay_again() {
    LocalSet::new()
        .run_until(async {
            let Worked { spawn, .. } = worked();
            let hand = Rc::new(Hand::default());
            let mut waiting = spawn.arrival(hand.wait());
            // The test is the work that awaits it, and polls it by hand.
            let poll = |waiting: &mut Work<'static, ()>| {
                waiting
                    .as_mut()
                    .poll(&mut Context::from_waker(Waker::noop()))
            };
            assert!(poll(&mut waiting).is_pending());
            // It wakes with nothing to say: its relay tells the work, which
            // polls it and finds it waits still.
            hand.wake();
            for _ in 0..5 {
                tokio::task::yield_now().await;
            }
            assert!(poll(&mut waiting).is_pending());
            // Now it ends. A poll that is not its relay's, made before the
            // relay ran, does not take the answer: the relay's wake does.
            hand.end();
            assert!(poll(&mut waiting).is_pending(), "not before its relay");
            for _ in 0..5 {
                tokio::task::yield_now().await;
            }
            assert!(poll(&mut waiting).is_ready());
        })
        .await;
}

#[tokio::test]
async fn work_woken_from_outside_a_drain_is_run_by_the_driver() {
    LocalSet::new()
        .run_until(async {
            let worked = worked();
            let (gate, ran) = (Rc::new(Notify::new()), Rc::new(Cell::new(false)));
            let (held, marked) = (Rc::clone(&gate), Rc::clone(&ran));
            worked.spawn.spawn(Box::pin(async move {
                held.notified().await;
                marked.set(true);
            }));
            worked.spawn.drain();
            assert!(!ran.get(), "it waits for the gate");
            // What a timer or a socket does: wakes it, and nobody drains.
            gate.notify_one();
            for _ in 0..5 {
                tokio::task::yield_now().await;
            }
            assert!(ran.get(), "the driver ran it");
        })
        .await;
}

#[test]
fn a_window_is_told_how_a_command_starts_in_it_for_its_harness_and_the_platform() {
    // The default install of Windows has a space in its path: the word of a Git Bash harness
    // is one quoted word, and of Codex's and Muse's PowerShell an `&` call (T-1049).
    let scene = scene();
    let spaced = "C:/Program Files/ConsensFlow/bin/cf.exe";
    let member_of = |harness: Harness| {
        let mut member = participant(&scene.project, "zeus").clone();
        member.harness = Some(harness.kind().to_owned());
        member
    };
    let told = |windows: bool, harness: Harness| {
        let window = WindowEnv::new(&Env::default(), "http://127.0.0.1:1", "/bundle/bin")
            .with_cf(spaced, windows);
        window
            .env(&member_of(harness), &scene.project)
            .into_iter()
            .filter(|(name, _)| name == "CONSENSFLOW_CF")
            .map(|(_, word)| word)
            .collect::<Vec<_>>()
    };
    for harness in Harness::ALL {
        assert_eq!(told(false, harness), [format!("'{spaced}'")]);
        let on_windows = if matches!(harness, Harness::Codex | Harness::Muse) {
            format!("& '{spaced}'")
        } else {
            format!("'{spaced}'")
        };
        assert_eq!(told(true, harness), [on_windows], "{harness:?}");
    }
    // A daemon that was given no `cf` tells no window of one.
    let silent = WindowEnv::new(&Env::default(), "http://127.0.0.1:1", "/bundle/bin");
    assert!(silent
        .env(participant(&scene.project, "zeus"), &scene.project)
        .iter()
        .all(|(name, _)| name != "CONSENSFLOW_CF"));
}

/// A lead of `scene`'s project: the chief's row made a lead's, as a ledger's read says one
/// (`lead` only on a lead).
fn lead_of(scene: &crate::testing::Scene, id: i64, handle: &str, scope: &str) -> ParticipantView {
    let mut lead = participant(&scene.project, "chief").clone();
    lead.id = id;
    lead.handle = handle.to_owned();
    lead.role = "lead".to_owned();
    lead.lead = Some(cf_proto::ledger::LeadView {
        scope: scope.to_owned(),
        own_hands: false,
    });
    lead
}

#[test]
fn a_lead_is_given_its_own_text_with_its_scope_and_the_leads_beside_it_and_never_the_chiefs() {
    let scene = scene();
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned());
    let mut project = scene.project.clone();
    let first = lead_of(&scene, 91, "lead-1", "the billing service");
    let second = lead_of(&scene, 92, "lead-2", "the mobile app");
    let mut gone = lead_of(&scene, 93, "lead-3", "the docs");
    gone.left_at = Some("2026-11-27T10:00:00.000Z".to_owned());
    project.participants.extend([first.clone(), second, gone]);
    let chief = texts
        .instructions(
            participant(&project, "chief"),
            &project,
            &held(&project),
            None,
        )
        .unwrap();
    let text = texts
        .instructions(&first, &project, &held(&project), None)
        .unwrap();
    assert!(text.contains("name: consensflow-lead\n"), "{text}");
    assert!(
        text.contains("You lead one part of this project for the human: the billing service."),
        "{text}"
    );
    assert!(text.contains("@lead-2 (the mobile app)"), "{text}");
    assert!(
        !text.contains("@lead-1 ("),
        "it names no other than the others: {text}"
    );
    assert!(
        !text.contains("the docs"),
        "a lead that left is no lead beside it: {text}"
    );
    assert!(
        text.contains("/bundle/bin/cf task done") || cf_engine::roles::PATH_ONCE,
        "{text}"
    );
    assert_ne!(text, chief);
    assert!(chief.contains("@lead-1"), "{chief}");
    assert!(chief.contains("the billing service"), "{chief}");
    assert!(
        chief.contains("Give a lead work by telling it (`/bundle/bin/cf tell @lead-N \"…\"`)")
            || cf_engine::roles::PATH_ONCE,
        "{chief}"
    );
    assert!(!chief.contains("feature check"), "{chief}");
    assert!(!chief.contains("the docs"), "{chief}");
    // The chief is taught to reach its leads and their workers, never itself.
    for taught in ["ask @lead-N \"…\"", "tell @lead-N \"…\"", "ask T-31 \"…\""] {
        assert!(chief.contains(taught), "{taught}: {chief}");
    }
    for never in ["ask @chief", "tell @chief"] {
        assert!(!chief.contains(never), "{never}: {chief}");
    }
    // The lead reaches the chief and the lead beside it.
    for taught in [
        "ask @chief \"…\"",
        "tell @chief \"…\"",
        "ask @lead-N \"…\"",
        "ask T-31 \"…\"",
    ] {
        assert!(text.contains(taught), "{taught}: {text}");
    }
}

#[test]
fn a_lead_is_given_no_specs_and_no_own_hands_text_whatever_the_project_says() {
    let scene = scene();
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned());
    let mut project = scene.project.clone();
    let lead = lead_of(&scene, 91, "lead-1", "the billing service");
    project.participants.push(lead.clone());
    let plain = texts
        .instructions(&lead, &project, &held(&project), None)
        .unwrap();
    let specs = cf_engine::roles::ProjectSpecs {
        variant: cf_proto::specs::Variant::Core,
        folder: "plans",
        skill: "/skills/specmint/SKILL.md",
    };
    project.own_hands = true;
    assert_eq!(
        texts
            .instructions(&lead, &project, &held(&project), Some(&specs))
            .unwrap(),
        plain
    );
}

#[test]
fn lead_modes_are_independent_and_the_chiefs_roster_reflects_them() {
    let scene = scene();
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned());
    let mut project = scene.project.clone();
    let first = lead_of(&scene, 91, "lead-1", &"🐝".repeat(5_000));
    let second = lead_of(&scene, 92, "lead-2", "mobile");
    project.participants.extend([first.clone(), second.clone()]);
    let render = |project: &ProjectView, who: &ParticipantView| {
        texts
            .instructions(who, project, &held(project), None)
            .unwrap()
    };
    let lead2_before = render(&project, &second);
    let chief_before = render(&project, participant(&project, "chief"));
    let mut hands = first.clone();
    hands.lead.as_mut().unwrap().own_hands = true;
    project
        .participants
        .iter_mut()
        .find(|p| p.id == first.id)
        .unwrap()
        .lead = hands.lead.clone();
    let chief_after = render(&project, participant(&project, "chief"));
    assert!(chief_before.contains("own hands: off"));
    assert!(chief_after.contains("own hands: on"));
    assert!(chief_after.contains("full scope:"));
    assert!(!chief_after.contains(&"🐝".repeat(301)));
    assert_ne!(render(&project, &first), render(&project, &hands));
    assert_eq!(render(&project, &second), lead2_before);
    let own_lead = render(&project, &hands);
    project.own_hands = true;
    assert_eq!(render(&project, &hands), own_lead);
    assert_ne!(
        render(&project, participant(&project, "chief")),
        chief_after
    );
}

#[test]
fn a_chief_with_no_leads_keeps_its_role_text_byte_for_byte_in_both_modes() {
    let scene = scene();
    let env = Env::default();
    let texts = RoleTexts::new(env.clone(), "/bundle/bin/cf".to_owned());
    for own_hands in [false, true] {
        let mut project = scene.project.clone();
        project.own_hands = own_hands;
        let chief = participant(&project, "chief");
        let expected = cf_engine::roles::role_instructions_holding(
            &env,
            "chief",
            &cf_engine::roles::staff_of(&project),
            &held(&project),
            &texts.cf(chief),
            None,
            own_hands,
        )
        .unwrap();
        assert_eq!(
            texts
                .instructions(chief, &project, &held(&project), None)
                .unwrap(),
            expected
        );
    }
}

#[test]
fn chief_with_leads_matches_its_mode_goldens() {
    let scene = scene();
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned()).on_windows(false);
    for own_hands in [false, true] {
        for count in [1, 3] {
            let mut project = scene.project.clone();
            project.own_hands = own_hands;
            for n in 1..=count {
                let mut lead = lead_of(&scene, 90 + n, &format!("lead-{n}"), &format!("scope {n}"));
                lead.lead.as_mut().unwrap().own_hands = n == 2;
                project.participants.push(lead);
            }
            let text = texts
                .instructions(
                    participant(&project, "chief"),
                    &project,
                    &held(&project),
                    None,
                )
                .unwrap();
            for never in ["ask @chief", "tell @chief"] {
                assert!(!text.contains(never), "{never}: {text}");
            }
            for taught in ["ask @lead-N \"…\"", "tell @lead-N \"…\"", "ask T-31 \"…\""] {
                assert!(text.contains(taught), "{taught}: {text}");
            }
            let mode = if own_hands { "hands" } else { "plain" };
            let path = format!(
                "{}/tests/goldens/lead-chief/{mode}-{count}.md",
                env!("CARGO_MANIFEST_DIR")
            );
            let expected =
                std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing {path}"));
            assert_eq!(text, expected, "{path}");
        }
    }
}

#[test]
fn a_row_with_the_role_lead_and_nothing_a_lead_has_is_given_no_text() {
    let scene = scene();
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned());
    let mut project = scene.project.clone();
    let mut lead = lead_of(&scene, 91, "lead-1", "x");
    lead.lead = None;
    project.participants.push(lead.clone());
    assert_eq!(
        texts
            .instructions(&lead, &project, &held(&project), None)
            .unwrap_err(),
        "no role instructions for lead"
    );
}

/// The most a lead's text can be made of here: three leads whose scopes are as long as the
/// text carries, in characters of four bytes, a member in every role, the most rules in the
/// bytes JSON makes longest, and Windows' longer `cf`. Every one of the three opens through
/// each harness's real adapter, and what Muse Code is given fits its hooks.
#[test]
fn three_leads_with_the_longest_scopes_each_open_on_all_five_harnesses() {
    use cf_harness::contract::{Adapter, Launch, LaunchId};
    use cf_harness::muse::{parts, MOST_PARTS};
    use cf_harness::testing::{
        fake_window_executable, finished, ChildScript, Ends, Fakes, FIRST_MESSAGE_MS,
    };

    let scene = scene();
    let mut ledger = scene.context.ledger.borrow_mut();
    // The scene's own zeus holds the standard worker slot.
    for (at, role) in cf_ledger::roles::ids()
        .into_iter()
        .filter(|role| *role != "worker")
        .enumerate()
    {
        ledger
            .add_member(
                scene.project.id,
                &cf_ledger::NewMember {
                    model: Some("claude-sonnet-5".to_owned()),
                    effort: None,
                    model_name: Some(format!("gpt-6-1-sol-xhigh-{at}")),
                    harness: "claude-code".to_owned(),
                    designer: role == "designer",
                    roles: vec![role.to_owned()],
                    tier: "standard".to_owned(),
                },
            )
            .unwrap();
    }
    let longest = "\u{1f41d}".repeat(5_000);
    for _ in 0..cf_ledger::MOST_LEADS {
        ledger
            .add_lead(
                scene.project.id,
                &cf_ledger::NewLead {
                    harness: "claude-code".to_owned(),
                    model: None,
                    effort: None,
                    model_name: None,
                    scope: longest.clone(),
                    own_hands: false,
                },
            )
            .unwrap();
    }
    let project = ledger.project(scene.project.id).unwrap().unwrap();
    drop(ledger);
    let line = "\"\\".repeat(25);
    let rules = vec![line; 150].join("\n");
    let rules = format!(
        "{rules}{}",
        "\"".repeat(cf_ledger::STAFF_RULES_MAX_BYTES - rules.len())
    );
    let texts = RoleTexts::new(
        Env::default(),
        "C:/Users/someone/AppData/Local/ConsensFlow/cli/bin/cf.exe".to_owned(),
    )
    .on_windows(true);

    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join(".local").join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    for program in ["claude", "codex", "pi", "devin", "muse"] {
        fake_window_executable(&bin.join(program));
    }
    std::fs::write(bin.join(".muse-version"), "1.4.13-R6000.1\n").unwrap();
    std::fs::write(
        bin.join(format!(
            "muse-bin-1.4.13-R6000.1{}",
            if cfg!(windows) { ".exe" } else { "" }
        )),
        "binary",
    )
    .unwrap();
    fake_window_executable(&bin.join("agy"));
    let at = |name: &str| home.path().join(name).to_string_lossy().into_owned();
    let env = Env::from_vars([
        ("HOME", home.path().to_string_lossy().into_owned()),
        ("USERPROFILE", home.path().to_string_lossy().into_owned()),
        ("PATH", bin.to_string_lossy().into_owned()),
        ("CONSENSFLOW_HOME", at("consensflow")),
        ("CLAUDE_CONFIG_DIR", at("claude-config")),
        ("CODEX_HOME", at("codex-home")),
        ("XDG_DATA_HOME", at("data")),
        ("XDG_CONFIG_HOME", at("config")),
        ("APPDATA", at("appdata")),
    ]);

    for (number, lead) in project
        .participants
        .iter()
        .filter(|participant| participant.lead.is_some())
        .enumerate()
    {
        let text = cf_engine::roles::with_staff_rules(
            texts
                .instructions(lead, &project, &held(&project), None)
                .unwrap(),
            &lead.role,
            Some(&rules),
        );
        assert_eq!(text.matches("full scope:").count(), 3, "{}", lead.handle);
        assert!(!text.contains(&"🐝".repeat(301)), "{}", lead.handle);
        let hooks = parts(&text).len();
        println!(
            "@{}: {} bytes, {hooks} of {MOST_PARTS} Muse hooks",
            lead.handle,
            text.len()
        );
        assert!(
            hooks <= MOST_PARTS / 2,
            "@{}: {hooks} hooks of {MOST_PARTS}",
            lead.handle
        );
        for harness in cf_proto::agents::Harness::ALL {
            let fakes = Fakes::new(&env);
            fakes
                .processes
                .run_answer("codex --version", Ok("codex-cli 0.150.0\n".to_owned()));
            fakes.processes.run_answer(
                "codex queue --help",
                Ok("Usage: codex queue --thread <id> --message <text>\n".to_owned()),
            );
            for _ in 0..4 {
                fakes.processes.child(
                    "codex",
                    ChildScript {
                        lines: vec![
                            r#"{"id":1,"result":{}}"#.to_owned(),
                            r#"{"id":2,"result":{"config":{"developer_instructions":""}}}"#
                                .to_owned(),
                        ],
                        ends: Ends::Asked,
                    },
                );
            }
            fakes.processes.every_answer(
                &cf_harness::testing::called(&bin.join(if cfg!(windows) {
                    "devin.cmd"
                } else {
                    "devin"
                })),
                Ok("devin 3000.10.22\n".to_owned()),
            );
            let services = fakes.services(&env, home.path());
            let adapter: std::rc::Rc<dyn Adapter> = cf_harness::launch::adapter(harness, &services);
            let id = LaunchId::new(&format!(
                "{:08}-1111-4111-8111-111111111111",
                number * 10 + harness as usize
            ))
            .unwrap();
            let directory = home.path().to_string_lossy().into_owned();
            let launch = Launch {
                id: &id,
                project: project.id,
                handle: &lead.handle,
                role: &lead.role,
                directory: &directory,
                also: &[],
                resume: None,
                previous_gone: false,
                message: None,
                agent: None,
                instructions: &text,
                specs: None,
                compaction: None,
                advisor_off: false,
                suggestion_off: false,
                first_message_ms: FIRST_MESSAGE_MS,
                starts_given_up: 0,
            };
            if let Err(why) = finished(adapter.prepare(&launch)) {
                panic!("@{} on {}: {why}", lead.handle, harness.as_str());
            }
        }
    }
}

/// Review T-2615, 4: a chief added to a project its leads coordinate is given, in its real
/// first role, each lead there with what it leads; and each lead's own text goes from the
/// words of a project with no chief to those of one with a chief.
#[test]
fn a_chief_added_to_a_project_of_leads_is_given_its_leads_in_its_role() {
    let dir = tempfile::tempdir().unwrap();
    let mut ledger = cf_ledger::open_ledger(
        &dir.path().join("consensflow.db"),
        cf_ledger::Options::default(),
    )
    .unwrap();
    let lead = |scope: &str| cf_ledger::NewLead {
        harness: "claude-code".into(),
        model: None,
        effort: None,
        model_name: None,
        scope: scope.into(),
        own_hands: false,
    };
    let project = ledger
        .create_project(&cf_ledger::NewProject {
            directory: "/work/app".into(),
            name: "app".into(),
            chief: None,
            leads: vec![lead("the payment site"), lead("the reports api")],
            staff: Vec::new(),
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
    let texts = RoleTexts::new(Env::default(), "/bundle/bin/cf".to_owned());
    let lead_text = |ledger: &cf_ledger::Ledger| {
        let view = ledger.project(project).unwrap().unwrap();
        texts
            .instructions(participant(&view, "lead-1"), &view, &[], None)
            .unwrap()
    };
    let before = lead_text(&ledger);
    ledger
        .add_chief(
            project,
            &cf_ledger::NewChief {
                harness: "claude-code".into(),
                model: Some("claude-opus-5".into()),
                effort: None,
                model_name: None,
            },
            None,
        )
        .unwrap();
    let view = ledger.project(project).unwrap().unwrap();
    let chief = texts
        .instructions(participant(&view, "chief"), &view, &[], None)
        .unwrap();
    for line in [
        "- @lead-1: the payment site (own hands: off)",
        "- @lead-2: the reports api (own hands: off)",
    ] {
        assert!(chief.contains(line), "{line}: {chief}");
    }
    let after = lead_text(&ledger);
    assert_ne!(before, after, "a lead's text says it has a chief now");
}
