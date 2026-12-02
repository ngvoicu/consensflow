//! A test's engine with agy's production adapter registered in place of the fake: its windows are
//! opened and read by the adapter the daemon runs, and its records are read from the transcript
//! files the test writes, so that what agy's adapter says of a window, a delivery and a result is
//! what the dispatcher acts on (T-1903's reproductions, rebuilt as tests, T-1906).

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use cf_base::env::Env;
use cf_harness::contract::{Adapter, Records, TurnLeft, Work};
use cf_harness::records::{Boundary, LastCall, Options, Reading};
use cf_harness::testing::{fake_executable, Fakes, LocalRecords};
use cf_proto::agents::Harness;

use super::context::Context;
use crate::dispatcher::Dispatcher;
use crate::seams::Adapters;

/// The table the engine is made with, with agy's production adapter in agy's place.
struct WithAgy {
    agy: Rc<dyn Adapter>,
    others: Rc<dyn Adapters>,
}

impl Adapters for WithAgy {
    fn adapter(&self, kind: &str) -> Option<Rc<dyn Adapter>> {
        if kind == "agy" {
            Some(Rc::clone(&self.agy))
        } else {
            self.others.adapter(kind)
        }
    }
}

/// The records the engine looks at with no window open: agy's are the files of its transcripts
/// and the hooks' events (the production reader); the others' stay the fake's.
struct WithAgyRecords {
    agy: Rc<LocalRecords>,
    others: Rc<dyn Records>,
}

impl WithAgyRecords {
    fn of(&self, harness: Harness) -> &dyn Records {
        if harness == Harness::Agy {
            &*self.agy
        } else {
            &*self.others
        }
    }
}

impl Records for WithAgyRecords {
    fn look<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
        options: &'a Options,
    ) -> Work<'a, Arc<Reading>> {
        self.of(harness).look(harness, session, options)
    }

    fn last_call<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
    ) -> Work<'a, Option<Arc<LastCall>>> {
        self.of(harness).last_call(harness, session)
    }

    fn has_transcript<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
    ) -> Work<'a, Result<bool, String>> {
        self.of(harness).has_transcript(harness, session)
    }

    fn transcript_boundary<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
    ) -> Work<'a, Result<Option<Boundary>, String>> {
        self.of(harness).transcript_boundary(harness, session)
    }

    fn transcript_left<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
    ) -> Work<'a, Result<Option<Boundary>, String>> {
        self.of(harness).transcript_left(harness, session)
    }

    fn took<'a>(
        &'a self,
        harness: Harness,
        session: &'a str,
        pasted: &'a str,
        at_ms: i64,
    ) -> Work<'a, Option<bool>> {
        self.of(harness).took(harness, session, pasted, at_ms)
    }

    fn turn_cut<'a>(&'a self, harness: Harness, session: &'a str) -> Work<'a, Option<TurnLeft>> {
        self.of(harness).turn_cut(harness, session)
    }
}

/// The mark the rig writes beside a stand-in's launcher, which alone lifts agy's gate.
fn mark(launcher: &Path, program: &Path) {
    fs::write(
        cf_proto::agents::stand_in_mark(launcher),
        program.to_string_lossy().as_bytes(),
    )
    .expect("the stand-in's mark written");
}

/// The environment of a home `root` that holds the rig's stand-in for agy the way the rig seats
/// it: a launcher on the PATH that runs the program `CF_TEST_AGY` names.
pub fn stand_in_env(root: &Path) -> Env {
    let bin = root.join("bin");
    fs::create_dir_all(&bin).expect("a folder for the launcher");
    let program = fake_executable(&root.join("stand-in-agy"));
    if cfg!(windows) {
        let launcher = bin.join("agy.cmd");
        fs::write(
            &launcher,
            format!("@echo off\r\n\"{}\" %*\r\n", program.display()),
        )
        .expect("a launcher written");
        mark(&launcher, &program);
    } else {
        let launcher = bin.join("agy");
        fs::write(&launcher, "#!/bin/sh\nexec \"$CF_TEST_AGY\" \"$@\"\n")
            .expect("a launcher written");
        mark(&launcher, &program);
        #[cfg(unix)]
        fs::set_permissions(
            &launcher,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .expect("a launcher made executable");
    }
    let path = root.to_str().expect("a path");
    Env::from_vars([
        ("HOME", path),
        ("CONSENSFLOW_HOME", path),
        ("PATH", bin.to_str().expect("a path")),
        ("CF_TEST_AGY", program.to_str().expect("a path")),
    ])
}

impl Context {
    /// The engine with agy's production adapter registered, for a home `root` (the tree the
    /// hooks' events and the transcripts are kept in): the adapter's windows run on the context's
    /// clock.
    pub fn with_production_agy(&mut self, root: &Path) {
        let env = stand_in_env(root);
        let fakes = Fakes::new(&env);
        let mut services = fakes.services(&env, root);
        services.time = Rc::clone(&self.timers) as Rc<_>;
        let records = Rc::new(LocalRecords::new(
            env.clone(),
            Rc::clone(&self.timers) as Rc<_>,
        ));
        services.records = Rc::clone(&records) as Rc<dyn Records>;
        let agy = cf_harness::launch::adapter(Harness::Agy, &services);
        let adapters = Rc::new(WithAgy {
            agy,
            others: Rc::clone(&self.seams.adapters),
        });
        self.seams.adapters = adapters;
        self.seams.records = Rc::new(WithAgyRecords {
            agy: records,
            others: Rc::clone(&self.seams.records),
        });
        self.dispatcher = Dispatcher::new(self.seams.clone());
        self.host.attach(&self.dispatcher);
    }

    /// Where the hook of the launch numbered `n` writes its events, in a home `root` (the
    /// context numbers launches from 1).
    pub fn agy_events(root: &Path, n: usize) -> PathBuf {
        root.join(format!("integrations/agy/00000000-0000-4000-8000-{n:012}"))
            .join("events.jsonl")
    }
}
