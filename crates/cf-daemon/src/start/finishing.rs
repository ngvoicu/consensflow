//! What the agents' API asks of the engine, which is built after the API (the windows it
//! opens are told where the API is): the question waits for the engine, and is answered
//! that the daemon is starting where it is asked before. It runs on the engine's executor,
//! begun where the request is read, as a page operation does.

use std::cell::OnceCell;
use std::rc::Rc;

use cf_base::refusal::Refusal;
use cf_engine::runtime::begin;
use cf_engine::Dispatcher;

use crate::api::context::{
    Accepting, Checking, CopiesBecause, Counting, Finishing, Landing, Opening, Step, Stepped,
};
use crate::seams::DaemonSpawn;

/// The API's finishing of a task (`cf task finish`): the engine's answer once `engine`
/// holds it.
pub(super) fn of(engine: &Rc<OnceCell<Rc<Dispatcher>>>, spawn: &Rc<DaemonSpawn>) -> Rc<Finishing> {
    let (engine, spawn) = (Rc::clone(engine), Rc::clone(spawn));
    Rc::new(move |project, number, by| {
        let (engine, spawn) = (engine.get().cloned(), Rc::clone(&spawn));
        Box::pin(async move {
            let Some(engine) = engine else {
                return Err(Refusal::with_status(
                    "starting",
                    "the daemon is starting: try again in a moment",
                    503,
                ));
            };
            let begun = begin(&*spawn, async move {
                engine.finish_task(project, number, &by).await
            })
            .await;
            begun.await.map_err(|failed| failed.refusal())
        })
    })
}

pub(super) fn checking(
    engine: &Rc<OnceCell<Rc<Dispatcher>>>,
    spawn: &Rc<DaemonSpawn>,
) -> Rc<Checking> {
    let (engine, spawn) = (Rc::clone(engine), Rc::clone(spawn));
    Rc::new(move |project, number, commit, check| {
        let (engine, spawn) = (engine.get().cloned(), Rc::clone(&spawn));
        Box::pin(async move {
            let Some(engine) = engine else {
                return Err(starting());
            };
            let begun = begin(&*spawn, async move {
                engine.check_feature(project, number, commit, check).await
            })
            .await;
            begun.await.map_err(|failed| failed.refusal())
        })
    })
}

/// Why a project's features can have no copy, as the engine, once it exists, asks git
/// ([`CopiesBecause`]).
pub(super) fn copies_because(
    engine: &Rc<OnceCell<Rc<Dispatcher>>>,
    spawn: &Rc<DaemonSpawn>,
) -> Rc<CopiesBecause> {
    let (engine, spawn) = (Rc::clone(engine), Rc::clone(spawn));
    Rc::new(move |project| {
        let (engine, spawn) = (engine.get().cloned(), Rc::clone(&spawn));
        Box::pin(async move {
            let Some(engine) = engine else {
                return Err(starting());
            };
            let begun = begin(&*spawn, async move { engine.copies_because(project).await }).await;
            begun.await.map_err(|failed| failed.refusal())
        })
    })
}

/// The API's `cf feature open` ([`Opening`]): begun apart from the request, so that a `cf`
/// that gives up waiting stops no making half way.
pub(super) fn opening(
    engine: &Rc<OnceCell<Rc<Dispatcher>>>,
    spawn: &Rc<DaemonSpawn>,
) -> Rc<Opening> {
    let (engine, spawn) = (Rc::clone(engine), Rc::clone(spawn));
    Rc::new(move |project, feature| {
        let (engine, spawn) = (engine.get().cloned(), Rc::clone(&spawn));
        Box::pin(async move {
            let Some(engine) = engine else {
                return Err(starting());
            };
            let begun = begin(&*spawn, async move {
                engine.open_feature(project, feature).await
            })
            .await;
            begun.await.map_err(|failed| failed.refusal())
        })
    })
}

/// The API's accept of a task with work in a copy ([`Accepting`]): begun apart from the
/// request, so that a `cf` that gives up waiting stops no merge half way (D1a decision 32).
pub(super) fn accepting(
    engine: &Rc<OnceCell<Rc<Dispatcher>>>,
    spawn: &Rc<DaemonSpawn>,
) -> Rc<Accepting> {
    let (engine, spawn) = (Rc::clone(engine), Rc::clone(spawn));
    Rc::new(move |project, number, by, checked| {
        let (engine, spawn) = (engine.get().cloned(), Rc::clone(&spawn));
        Box::pin(async move {
            let Some(engine) = engine else {
                return Err(starting());
            };
            let begun = begin(&*spawn, async move {
                engine
                    .accept_task(project, number, &by, checked.as_deref())
                    .await
            })
            .await;
            begun.await.map_err(|failed| failed.refusal())
        })
    })
}

/// The API's look at and landing of a feature ([`Landing`]): begun apart from the request,
/// so that a `cf` that gives up waiting stops no fast-forward half way.
pub(super) fn landing(
    engine: &Rc<OnceCell<Rc<Dispatcher>>>,
    spawn: &Rc<DaemonSpawn>,
) -> Rc<Landing> {
    let (engine, spawn) = (Rc::clone(engine), Rc::clone(spawn));
    Rc::new(move |project, number, by, step| {
        let (engine, spawn) = (engine.get().cloned(), Rc::clone(&spawn));
        Box::pin(async move {
            let Some(engine) = engine else {
                return Err(starting());
            };
            let begun = begin(&*spawn, async move {
                match step {
                    Step::Look => engine
                        .look_at_feature(project, number, &by)
                        .await
                        .map(|look| Stepped::Looked(Box::new(look))),
                    Step::Land => engine
                        .land_feature(project, number, &by)
                        .await
                        .map(Stepped::Land),
                }
            })
            .await;
            begun.await.map_err(|failed| failed.refusal())
        })
    })
}

/// What git counts of a feature's change, as the engine, once it exists, asks it
/// ([`Counting`]).
pub(super) fn counting(
    engine: &Rc<OnceCell<Rc<Dispatcher>>>,
    spawn: &Rc<DaemonSpawn>,
) -> Rc<Counting> {
    let (engine, spawn) = (Rc::clone(engine), Rc::clone(spawn));
    Rc::new(move |project, number| {
        let (engine, spawn) = (engine.get().cloned(), Rc::clone(&spawn));
        Box::pin(async move {
            let Some(engine) = engine else {
                return Err(starting());
            };
            let begun = begin(&*spawn, async move {
                engine.feature_change(project, number).await
            })
            .await;
            begun.await.map_err(|failed| failed.refusal())
        })
    })
}

/// What a request asked before the engine exists is told.
fn starting() -> Refusal {
    Refusal::with_status(
        "starting",
        "the daemon is starting: try again in a moment",
        503,
    )
}

/// What the engine `engine` holds, once it does, holds a window's task in the background
/// for ([`crate::api::context::Holding`]).
pub(super) fn held(engine: &Rc<OnceCell<Rc<Dispatcher>>>) -> Rc<crate::api::context::Holding> {
    let engine = Rc::clone(engine);
    Rc::new(move |participant| {
        let hold = engine.get()?.held_for(participant)?;
        Some((hold.task, hold.jobs, hold.agents))
    })
}

/// The generation of a member's window open on a task, as the engine, once it exists, says
/// ([`crate::api::context::FactWindow`]).
pub(super) fn fact_window(
    engine: &Rc<OnceCell<Rc<Dispatcher>>>,
) -> Rc<crate::api::context::FactWindow> {
    let engine = Rc::clone(engine);
    Rc::new(move |participant, number| engine.get()?.fact_window(participant, number))
}

/// Where the project's specs are kept for its chief, as the engine, once it exists, says
/// ([`crate::api::context::Specing`]).
pub(super) fn specs_folder(
    engine: &Rc<OnceCell<Rc<Dispatcher>>>,
) -> Rc<crate::api::context::Specing> {
    let engine = Rc::clone(engine);
    Rc::new(move |project, participant| engine.get()?.specs_folder(project, participant))
}

/// The ordinary chief's complete specs section, resolved by its adapter.
pub(super) fn ordinary_specs(
    engine: &Rc<OnceCell<Rc<Dispatcher>>>,
) -> Rc<crate::api::context::OrdinarySpecs> {
    let engine = Rc::clone(engine);
    Rc::new(move |project, participant| {
        let Some(engine) = engine.get() else {
            return Err(Refusal::with_status(
                "starting",
                "the daemon is starting: try again in a moment",
                503,
            ));
        };
        engine
            .ordinary_specs_section(project, participant)
            .map_err(|error| error.refusal())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::worked;

    #[test]
    fn an_ordinary_guide_asked_before_the_engine_exists_does_not_omit_specs() {
        let engine = Rc::new(OnceCell::new());
        let scene = crate::testing::scene();
        let chief = scene
            .project
            .participants
            .iter()
            .find(|p| p.role == "chief")
            .unwrap();
        let refused = ordinary_specs(&engine)(&scene.project, chief).unwrap_err();
        assert_eq!((refused.code, refused.status), ("starting", 503));
    }

    #[tokio::test]
    async fn a_finish_asked_before_the_engine_exists_is_told_the_daemon_is_starting() {
        let engine = Rc::new(OnceCell::new());
        let local = tokio::task::LocalSet::new();
        let refused = local
            .run_until(async {
                let worked = worked();
                of(&engine, &worked.spawn)(1, 1, "chief".to_owned()).await
            })
            .await
            .unwrap_err();
        assert_eq!(
            (refused.code, refused.status, refused.message.as_str()),
            (
                "starting",
                503,
                "the daemon is starting: try again in a moment"
            )
        );
    }
}
