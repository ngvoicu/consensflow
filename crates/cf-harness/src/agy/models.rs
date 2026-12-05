//! The models agy offers, as `agy models` lists them: one line each, the slug `--model` takes and
//! the label (`gemini-4-neon-high            Gemini 4 Neon (High)`, docs/cli/headless). The
//! effort is part of each slug, as Devin's is; `--effort` also exists, "depending on the model",
//! and no list says which models take it, so a model here has no choice of effort. Signed out,
//! `agy models` fails ("Please sign in to view available models"): no login here lists nothing,
//! and no model is a default of agy's.

use std::path::PathBuf;
use std::time::Duration;

use cf_base::env::Env;
use cf_proto::agents::Harness;
use cf_proto::models::{ModelChoice, ModelListing};

use crate::contract::NoDefault;
use crate::detect::executable;
use crate::seams::processes::{Limits, Processes, Program};
use crate::seams::Time;

/// How the list is read, as the human could run it.
pub(crate) const HOW: &str = "agy models";

/// How long the list may take, and how much it may say.
const LIMITS: Limits = Limits {
    timeout: Duration::from_secs(30),
    max_buffer: 1 << 20,
};

/// The models `text`, what `agy models` printed, lists. Fails where it lists none.
pub(crate) fn parse(text: &str, at: i64) -> Result<ModelListing, String> {
    let mut models: Vec<ModelChoice> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        // A slug, then a tab (what agy prints) or at least two spaces (what its docs show), and the label; the doc's own `...` is no model.
        let Some((slug, label)) = line.split_once('\t').or_else(|| line.split_once("  ")) else {
            continue;
        };
        let (slug, label) = (slug.trim(), label.trim());
        if slug.is_empty()
            || label.is_empty()
            || slug.contains(char::is_whitespace)
            || !slug
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '/' | ':'))
            || models.iter().any(|model| model.id == slug)
        {
            continue;
        }
        models.push(ModelChoice::new(slug, label));
    }
    if models.is_empty() {
        return Err("agy lists no model".to_owned());
    }
    Ok(ModelListing::read(models, at, HOW))
}

/// The program that lists them: `agy models` with the environment the windows run in.
pub(crate) fn program(executable: PathBuf, env: &Env) -> Program {
    Program {
        executable,
        args: vec!["models".to_owned()],
        cwd: None,
        env: env.clone(),
    }
}

/// The models `program` lists, or why it could not say: agy's own words where it ended with one.
pub(crate) async fn read(
    processes: &dyn Processes,
    program: Program,
    at: i64,
) -> Result<ModelListing, String> {
    let listed = processes.run(program, LIMITS).await.map_err(|failed| {
        let said = failed.message.trim();
        let said = said.strip_prefix("Error: ").unwrap_or(said);
        format!("{HOW}: {said}")
    })?;
    parse(&listed, at)
}

/// The models the agy installed here lists for its login.
pub(crate) async fn listed(
    env: &Env,
    processes: &dyn Processes,
    time: &dyn Time,
) -> Result<ModelListing, String> {
    let executable = executable(Harness::Agy, env)?;
    let at = time.wall_ms();
    read(processes, program(PathBuf::from(executable), env), at).await
}

/// Whether `words` are agy refusing `asked` as a model it does not have: a pinned model it does
/// not know fails before any turn with `model X is not recognized as a known model or custom
/// model in settings` (docs/cli/headless).
pub(crate) fn gone(words: &str, asked: &str) -> bool {
    words.contains("is not recognized as a known model") && words.contains(asked)
}

/// The model agy starts a chief on where its model is gone: none is named, and agy picks its own
/// (`agy models` marks none as the default).
pub(crate) async fn default_model(
    _env: &Env,
    _processes: &dyn Processes,
    _time: &dyn Time,
) -> Result<Option<String>, NoDefault> {
    Ok(None)
}

#[cfg(test)]
mod tests;
