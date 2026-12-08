//! agy's windows. Each launch runs `agy` in full permission (`--dangerously-skip-permissions`,
//! the posture of every harness: decisions/2026-09-19-yolo-everywhere), on its agent's model and
//! effort. It is handed two workspace folders (`--add-dir`): the project's, and then one of
//! ConsensFlow's own with the role text and hooks ([`super::install`]), so that nothing is
//! written into the person's project or into agy's global `~/.gemini`. A conversation is resumed with
//! `--conversation <id>`, only where agy kept its transcript ([`Adapter::resumable`]): agy opens
//! another conversation on an id it does not know. No prompt and no first message is on the
//! command line, fresh or resumed (T-2606): agy makes a fresh window's conversation at its first
//! message, which is pasted once the window's input box is drawn ([`FirstMessage::Delivered`]).
//!
//! **agy names no key that empties its input box** (T-2648, agy 1.5.25, live): Control-U (`0x15`)
//! deletes from the cursor to the start of the cursor's line only (its box is Bubble Tea's
//! `textarea`), and agy's binary and changelog name no action that empties the whole box. So no
//! key is written into an agy window before a paste ([`Input::Pasted`]'s `clear` is none), here
//! or anywhere: a paste of ours that may be in its box holds the window for the person.
//!
//! Not proven (T-1861 step 1, no login could run agy): the key that interrupts, how it reads a
//! paste, its self-updater (which has a lock and a last-check file in its data folder, and no
//! switch that stops it was found), the Windows install, and that its members have no question
//! tool. Each stands as the default of every window until a signed-in run shows it.

use std::rc::Rc;

use cf_base::env::Env;
use cf_proto::agents::Harness;
use cf_proto::models::ModelListing;
use cf_proto::specs::Variant;

use super::install::{self, Resumed};
use super::window::{trust_folders, AgyWindow};
use crate::contract::{
    Adapter, FirstMessage, Input, Launch, LaunchId, NoDefault, Prepared, Skill, Specs, Work,
};
use crate::detect::executable;
use crate::seams::Services;
use crate::shared::paths::agents_skills;
use crate::shared::resumable::transcript_kept;
use crate::shared::{specmint, window_args};

/// The variable agy's binary names for switching its updater off (a string of 1.5.13, found
/// with `strings`: `AGY_CLI_DISABLE_AUTO_UPDATE`). Unproven: a run that signs in has not shown
/// that the updater stays still with it set; `agy models` creates its updater folder either way.
pub(super) const NO_UPDATE: (&str, &str) = ("AGY_CLI_DISABLE_AUTO_UPDATE", "1");

/// agy, as the engine launches its windows.
pub struct AgyAdapter {
    services: Services,
}

impl AgyAdapter {
    /// The adapter of the windows the engine's `services` serve.
    pub fn new(services: &Services) -> Self {
        Self {
            services: services.clone(),
        }
    }

    fn env(&self) -> &Env {
        &self.services.env
    }
}

/// The folders agy keeps the skills a person installed in, which a chief given specs finds its
/// Specmint in where it is there (docs: `~/.gemini/skills`, `~/.gemini/antigravity-cli/skills`).
fn skill_roots(env: &Env) -> Vec<String> {
    let mut roots = Vec::new();
    if let Ok(home) = super::record::agy_home(env) {
        for parts in [
            [".gemini", "skills"].as_slice(),
            [".gemini", "antigravity-cli", "skills"].as_slice(),
        ] {
            let mut all = vec![home.as_str()];
            all.extend(parts);
            roots.push(cf_base::path::join(&all));
        }
    }
    roots.extend(agents_skills(env).ok());
    roots
}

impl Adapter for AgyAdapter {
    /// agy keeps the machine's one login (its keyring entry), which all its windows use.
    fn one_login(&self) -> bool {
        true
    }

    /// agy keeps a conversation's transcript from its first message, and opens another
    /// conversation on an id it does not know: one it kept no transcript of is opened afresh.
    fn resumable<'a>(&'a self, session: &'a str) -> Work<'a, Option<bool>> {
        transcript_kept(&*self.services.records, Harness::Agy, session)
    }

    fn models(&self, _fetch: bool) -> Work<'_, Result<ModelListing, String>> {
        Box::pin(super::models::listed(
            self.env(),
            &*self.services.processes,
            &*self.services.time,
        ))
    }

    fn model_gone(&self, words: &str, asked: &str) -> bool {
        super::models::gone(words, asked)
    }

    fn default_model(&self) -> Work<'_, Result<Option<String>, NoDefault>> {
        Box::pin(super::models::default_model(
            self.env(),
            &*self.services.processes,
            &*self.services.time,
        ))
    }

    fn prepare<'a>(&'a self, launch: &'a Launch<'a>) -> Work<'a, Result<Prepared, String>> {
        Box::pin(async move {
            let env = self.env();
            let pane_cf = self.services.bundle.pane_cf.clone();
            // The program is found, the launch's files written and the project's folder made real
            // on the plan's own thread: each can wait, and the engine's thread must not (T-2203).
            let (executable, installed, specmint_copy, folders) = crate::shared::off_thread::plan(
                env,
                launch,
                crate::shared::off_thread::step::FILES,
                move |env, launch| {
                    let executable = executable(Harness::Agy, env)?;
                    // Where a resumed launch begins, read from agy's transcript as it is now: its
                    // record reads every turn before it as history (T-2606).
                    let resumed = launch.resume.and_then(|conversation| {
                        let steps = super::record::steps_kept(env, conversation)?;
                        Some(Resumed {
                            conversation,
                            steps,
                        })
                    });
                    let installed = install::write(
                        env,
                        launch.id,
                        launch.role,
                        launch.instructions,
                        launch.directory,
                        &pane_cf,
                        resumed.as_ref(),
                    )?;
                    let copy = specmint::write_own(Harness::Agy, env, launch)?;
                    let folders = trust_folders(launch.directory);
                    Ok::<_, String>((executable, installed, copy, folders))
                },
            )
            .await??;
            // The project too, so that it is a workspace folder of the conversation (T-2495). The
            // order decides nothing of where agy runs a command: it saves a conversation's
            // folders sorted by address and works in the first, ConsensFlow's role folder
            // wherever that sorts first; the rule names the project's folder instead, and the
            // capture hook makes a lost role folder again (`hook_capture`, T-2585, T-2606).
            let mut argv = vec![
                executable,
                "--add-dir".to_owned(),
                launch.directory.to_owned(),
                "--add-dir".to_owned(),
                installed.add_dir.clone(),
            ];
            if let Some(copy) = specmint_copy {
                argv.extend(["--add-dir".to_owned(), copy.root]);
            }
            let agent = launch.agent.unwrap_or_default();
            let open = if launch.resume.is_none() {
                window_args::start
            } else {
                window_args::resume
            };
            let invocation = open(Harness::Agy, agent, launch.resume, None)
                .ok_or_else(|| "an agy window opens on a conversation id".to_owned())?;
            argv.extend(invocation.args);
            Ok(Prepared {
                argv,
                env: vec![(NO_UPDATE.0.to_owned(), NO_UPDATE.1.to_owned())],
                drop_env: invocation
                    .drop_env
                    .iter()
                    .map(|&name| name.to_owned())
                    .collect(),
                native_session: launch.resume.map(str::to_owned),
                window: Rc::new(AgyWindow::new(
                    &self.services,
                    launch.resume,
                    installed.events,
                    launch.directory,
                    folders,
                )),
            })
        })
    }

    fn first_message(&self) -> FirstMessage {
        FirstMessage::Delivered
    }

    fn input(&self) -> Input {
        Input::Pasted { clear: None }
    }

    fn specmint(&self, variant: Variant, folder: &str) -> Result<Skill, String> {
        let env = self.env();
        specmint::place(
            Harness::Agy,
            env,
            variant,
            folder,
            specmint::installed(&skill_roots(env), variant),
        )
    }

    fn place_specmint(&self, specs: &Specs<'_>, id: &LaunchId) -> Result<(), String> {
        specmint::write_own_of(Harness::Agy, self.env(), Some(*specs), id).map(|_| ())
    }
}

#[cfg(test)]
mod tests;
