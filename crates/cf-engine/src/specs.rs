//! What a chief's launch is given of its project's specs. A project's specs are
//! on when it says so, or says nothing and the human turned them on for every
//! project, and they are kept in the folder and planned with the variant the
//! project names, else the ones the human named for every project, else the
//! documented ones (`cf_proto::specs`); only its chief is given them. They are in the
//! text of a launch (a Resume, a switch), and a chief whose window is open when the
//! setting changes is told in a note at its next rest (`role_news`).
//! The harness says where its window finds the Specmint skill of the project's
//! variant and folder ([`Adapter::specmint`]); that place is named in the chief's role
//! text ([`ProjectSpecs`]) and given the adapter, which has the skill there,
//! written or its own, when it prepares the window ([`Launch::specs`]). The
//! place is the harness's, the variant's and the folder's, never a launch's, so the
//! role text of a chief whose project's specs did not change is the same at every
//! launch. The folder is in it because the skill's own files name `.specs`: a
//! project's folder wins only if the chief is given a copy that names it (T-662).
//! A project with specs off, and every member, are asked about nothing and given
//! nothing: their launch is as it was.

use cf_harness::contract::{Adapter, Skill, Specs};
use cf_ledger::{works_with_own_hands, ParticipantView, ProjectView};
use cf_proto::specs::{AppSpecs, SpecsSetting};

use crate::dispatcher::Dispatcher;
use crate::roles::{with_staff_rules, ProjectSpecs};
use crate::seams::EngineError;

/// The text a launch's window starts with, and the specs it was written for:
/// a chief whose project has specs on has the section of them in its text, and
/// its launch is given the skill the section names.
pub(crate) struct RoleText {
    pub(crate) specs: Option<ChiefSpecs>,
    pub(crate) instructions: String,
}

/// A chief's specs: what the project's setting says, and where the skill is.
pub(crate) struct ChiefSpecs {
    setting: SpecsSetting,
    skill: Skill,
}

impl ChiefSpecs {
    /// What the project says of them.
    pub(crate) fn setting(&self) -> &SpecsSetting {
        &self.setting
    }

    /// What the chief's text says of them.
    pub(crate) fn text(&self) -> ProjectSpecs<'_> {
        ProjectSpecs {
            variant: self.setting.variant,
            folder: &self.setting.folder,
            skill: self.skill.path(),
        }
    }

    /// What the adapter is given of them.
    pub(crate) fn launch(&self) -> Specs<'_> {
        Specs {
            variant: self.setting.variant,
            folder: &self.setting.folder,
            skill: &self.skill,
        }
    }
}

impl Dispatcher {
    /// The text `participant`'s window starts with in `project`, with the specs
    /// its chief is given, and the project's rules for its staff after it. Asked
    /// once for a launch, where the skill is named in the text and is the
    /// adapter's to write; every launch, resume and replacement of a role, on
    /// every harness, has its text from here.
    pub(crate) fn role_text(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        adapter: &dyn Adapter,
    ) -> Result<RoleText, EngineError> {
        let held = crate::roles::held_roles(&crate::roles::staff_of(project));
        let specs = self.specs_setting(project, participant);
        self.role_text_holding(project, participant, adapter, &held, specs)
    }

    /// [`Dispatcher::role_text`] with the lines of the roles `held` and the specs `setting`
    /// says, which need not be those `project` has now: what a note says a running chief
    /// now holds beside the staff table its window launched with (`role_news`).
    pub(crate) fn role_text_holding(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        adapter: &dyn Adapter,
        held: &[&str],
        setting: Option<SpecsSetting>,
    ) -> Result<RoleText, EngineError> {
        let specs = self.specs_of(setting, adapter)?;
        let told = specs.as_ref().map(ChiefSpecs::text);
        let instructions = self
            .seams
            .roles
            .instructions(participant, project, held, told.as_ref())
            .map_err(|cause| EngineError::said("no-role-text", cause))?;
        // A coordinator that does the work with its own hands has no rules in its role: they
        // bind the staff's work, not its own (the chief reads them in `cf guide`). Each by its
        // own switch.
        let rules = project
            .staff_rules
            .as_deref()
            .filter(|_| !works_with_own_hands(project, participant));
        let instructions = if participant.seat().is_member() {
            let task = self.seams.ledger.borrow().task_given(participant.id)?;
            let lead = task.as_ref().and_then(|task| {
                project
                    .participants
                    .iter()
                    .find(|p| {
                        p.handle == task.task.requester && p.left_at.is_none() && p.lead.is_some()
                    })
                    .map(|p| p.handle.as_str())
            });
            let own_copy = task.as_ref().is_some_and(|task| task.task.copy.is_some());
            let instructions = crate::roles::with_member_task(instructions, lead, own_copy);
            if participant.role == "integrator"
                && task.as_ref().is_some_and(|task| task.task.under.is_some())
            {
                crate::roles::with_feature_integrator(instructions, own_copy)
                    .map_err(|cause| EngineError::said("no-role-text", cause.to_string()))?
            } else {
                instructions
            }
        } else {
            instructions
        };
        let instructions = with_staff_rules(instructions, &participant.role, rules);
        Ok(RoleText {
            specs,
            instructions,
        })
    }

    /// What `project` says of specs for `participant` now: none for any member, and
    /// none for a chief whose project has them off. What the app says (whether, the
    /// folder and the variant) is read from the app's settings unless the project says off,
    /// which nothing the app says could change. A running chief is told when this
    /// changes under it ([`Dispatcher::tell_role_news`]).
    pub(crate) fn specs_setting(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
    ) -> Option<SpecsSetting> {
        if !participant.seat().is_chief() {
            return None;
        }
        let says_off = project.specs.as_ref().and_then(|specs| specs.on) == Some(false);
        let app = if says_off {
            AppSpecs::default()
        } else {
            self.seams.app_settings.app_specs()
        };
        project.specs_setting(&app)
    }

    /// Where `project`'s specs are kept for `participant`, a chief, now: none where its
    /// project has them off. The board's guide tells a chief with its own hands what an
    /// ordinary chief's text says of specs and the board where this is some.
    pub fn specs_folder(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
    ) -> Option<String> {
        self.specs_setting(project, participant)
            .map(|setting| setting.folder)
    }

    /// The ordinary chief's complete specs section, with its harness's current skill path.
    /// A missing adapter or skill is an error rather than a silently incomplete guide.
    pub fn ordinary_specs_section(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
    ) -> Result<Option<String>, EngineError> {
        if self.specs_setting(project, participant).is_none() {
            return Ok(None);
        }
        let harness = participant.harness.as_deref().unwrap_or_default();
        let adapter = self.seams.adapters.adapter(harness).ok_or_else(|| {
            EngineError::said(
                "no-adapter",
                format!("ConsensFlow cannot open {harness} windows"),
            )
        })?;
        Ok(self
            .chief_specs(project, participant, adapter.as_ref())?
            .map(|specs| specs.text().section()))
    }

    /// The specs `participant`'s launch is given in `project`: none for any
    /// member, and none for a chief whose project has them off. What the app
    /// says (whether, the folder and the variant) is read from its settings unless
    /// the project says off, which nothing the app says could change.
    pub(crate) fn chief_specs(
        &self,
        project: &ProjectView,
        participant: &ParticipantView,
        adapter: &dyn Adapter,
    ) -> Result<Option<ChiefSpecs>, EngineError> {
        self.specs_of(self.specs_setting(project, participant), adapter)
    }

    /// The specs of `setting`, with where `adapter`'s window finds the skill: none where
    /// there is no setting.
    fn specs_of(
        &self,
        setting: Option<SpecsSetting>,
        adapter: &dyn Adapter,
    ) -> Result<Option<ChiefSpecs>, EngineError> {
        let Some(setting) = setting else {
            return Ok(None);
        };
        let skill = adapter
            .specmint(setting.variant, &setting.folder)
            .map_err(|cause| EngineError::said("launch-failed", cause))?;
        Ok(Some(ChiefSpecs { setting, skill }))
    }
}
