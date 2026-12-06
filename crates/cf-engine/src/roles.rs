//! The instructions each window the daemon opens starts with, one text per
//! role. The chief's is `skill/core/chief.md`, with the work tiers and the
//! staff it has filled in. Every member's is the shared text of
//! `skill/core/staff.md` with the role's own parts, so a rule all members keep
//! is written once.
//!
//! Both files are in the program, where Node read them at each launch. A chief
//! whose project has specs on has a section more ([`ProjectSpecs`]); no other
//! text has one. A project whose human wrote rules for its staff has them at the
//! end of every text of its windows, the chief's and every member's
//! ([`with_staff_rules`]). A harness that keeps the instructions a conversation
//! began with is given a text that changed since in a message of its own, which
//! says it in full (`role_change`). A chief whose window is open when its specs or the
//! staff's rules change is told in a note of the section that changed (`news`, and
//! `role_news` for when).

mod chief;
mod member;
pub(crate) mod news;
mod shells;
mod skill;
mod specs;

use cf_base::env::Env;
use cf_proto::agents::{WorkTier, WORK_TIERS};
use cf_proto::cf_word::{CfWord, CF_STANDS_FOR};
use cf_proto::ledger::{ParticipantView, ProjectView};

pub use skill::{held_roles, team_table, work_tier_list};
pub use specs::ProjectSpecs;

/// Whether a text names its window's `cf` by path once, at its start, and says `cf` after
/// it ("`cf` below stands for this command; type it in full every time"), or writes the path in
/// every command. One switch for every text: the members', the chief's and the guide.
pub const PATH_ONCE: bool = false;

/// What a text's commands start with: `cf`, where the path is said once ([`PATH_ONCE`]), else
/// the window's own word.
pub(crate) fn cf_in_text(cf: &CfWord) -> &str {
    if PATH_ONCE {
        "cf"
    } else {
        cf.as_str()
    }
}

/// The paragraph that says the path once, for the `{{cf_note}}` of a text: none where the
/// path is written in each command, or where a window has no path to say.
pub(crate) fn cf_note(cf: &CfWord) -> String {
    if PATH_ONCE && cf.as_str() != "cf" {
        format!(
            "{CF_STANDS_FOR}; type it in full every time:\n`{}`",
            cf.as_str()
        )
    } else {
        String::new()
    }
}

/// `text` with its `{{cf_note}}` and the paragraph break after it put in or taken out.
fn with_cf_note(text: String, cf: &CfWord) -> String {
    let note = cf_note(cf);
    if note.is_empty() {
        text.replacen("{{cf_note}}\n\n", "", 1)
    } else {
        text.replacen("{{cf_note}}", &note, 1)
    }
}

/// Whether this program runs on a Mac: the window's platform is the daemon's, since a window
/// is a process of the machine its daemon runs on.
pub fn on_a_mac() -> bool {
    cfg!(target_os = "macos")
}

/// A member of the staff as its chief reads it: its name, roles and work
/// tier, its sessions left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaffRow {
    pub name: String,
    /// The model it runs on as its harness names it, with its effort (`Opus · high`),
    /// where its name does not say so already: a member is named by its model (T-1263),
    /// so the table says it once. A member on its harness's default, or one that needs an
    /// edit, has a name that holds no model, and this says what it runs on.
    pub model: Option<String>,
    pub roles: Vec<String>,
    /// None for a tier no work tier is called: the ledger holds four, or none. An image
    /// designer has none to be called, and its table says so.
    pub work_tier: Option<WorkTier>,
}

/// Why a role has no text.
#[derive(Debug, thiserror::Error)]
pub enum RoleError {
    #[error("no role instructions for {0}")]
    Unknown(String),
    #[error("staff.md has no {slot} for the {role} role")]
    MissingSlot { role: String, slot: String },
    #[error("shells.md has no {slot} for the {shell} shell")]
    MissingShell { shell: String, slot: String },
    #[error("the chief's role has no marked part {0}")]
    MissingChiefPart(String),
    /// Node threw a TypeError reading a tier that is none of the four.
    #[error("{member} has no work tier to name in the staff table")]
    NoWorkTier { member: String },
}

/// A project's staff as its chief reads it: each member's name, the model it runs on,
/// its roles and its tier, sessions and backups left out (a backup holds no slot: it follows
/// its member, and is no second holder of one), and a participant on no harness, which no
/// window could open on.
pub fn staff_of(project: &ProjectView) -> Vec<StaffRow> {
    project
        .participants
        .iter()
        .filter(|member| {
            member.seat().is_member()
                && member.harness.is_some()
                && member.member_id.is_none()
                && member.backup_of.is_none()
        })
        .map(|member| StaffRow {
            name: member.handle.clone(),
            model: member
                .name_apart
                .then(|| cf_ledger::handles::runs_on(member)),
            roles: member.roles.clone(),
            // A member whose roles have no tier is said to have none: none of its tasks has one
            // (an image designer's: `--design`, no tier).
            work_tier: member
                .tier
                .as_deref()
                .and_then(work_tier)
                .filter(|_| !cf_ledger::roles::takes_no_tier(&member.roles)),
        })
        .collect()
}

/// The instructions a window of `role` starts with. `cf` is how a command of
/// this window starts, and every command the text teaches (`{{cf}}` in
/// `chief.md` and `staff.md`) starts with it: the window's own `cf` by its full
/// path, written as the window's shell takes it ([`CfWord`]). A shell that
/// re-reads the user's profile can find another `cf` first (another
/// ConsensFlow's, or the Cloud Foundry CLI: a Devin worker's `cf` was the live
/// app's older one, 2026-09-26), and no order of a `PATH` matters to a full
/// path. Where there is no path ([`CfWord::bare`]) the commands say `cf`, as a
/// shell finds it. The shell also decides the paragraphs on how a text is passed
/// to a command and how a removal is written (`shells.md`).
///
/// A chief whose project has specs on is given `specs`, and its text has the
/// section of them after the rest; a member's never does, whatever is given,
/// and a chief given none reads what it always did.
///
/// Kept from Node: the chief's text is `chief.md` with the staff table put in
/// where JavaScript's `replace` would also read `$&` and the like in it, which the
/// models' names a table holds may have: `replacen` reads none.
pub fn role_instructions(
    env: &Env,
    role: &str,
    staff: &[StaffRow],
    cf: &CfWord,
    specs: Option<&ProjectSpecs<'_>>,
) -> Result<String, RoleError> {
    role_instructions_for(env, role, staff, cf, specs, false)
}

/// The same role for a window on the machine this runs on.
pub fn role_instructions_for(
    env: &Env,
    role: &str,
    staff: &[StaffRow],
    cf: &CfWord,
    specs: Option<&ProjectSpecs<'_>>,
    own_hands: bool,
) -> Result<String, RoleError> {
    role_instructions_on(env, role, staff, cf, specs, own_hands, on_a_mac())
}

/// The same role with the person's choice of how the chief works and whether the window is on
/// a Mac (a member's text then has the paragraph on the home folder and the folders macOS asks
/// the person about).
pub fn role_instructions_on(
    _env: &Env,
    role: &str,
    staff: &[StaffRow],
    cf: &CfWord,
    specs: Option<&ProjectSpecs<'_>>,
    own_hands: bool,
    mac: bool,
) -> Result<String, RoleError> {
    built(role, staff, &held_roles(staff), cf, specs, own_hands, mac)
}

/// The same role with the chief's lines of the roles `held`, which need not be those of its
/// table: a note that tells a running chief of its roles keeps the staff table its window
/// launched with.
pub fn role_instructions_holding(
    _env: &Env,
    role: &str,
    staff: &[StaffRow],
    held: &[&str],
    cf: &CfWord,
    specs: Option<&ProjectSpecs<'_>>,
    own_hands: bool,
) -> Result<String, RoleError> {
    built(role, staff, held, cf, specs, own_hands, on_a_mac())
}

/// A lead can use every held role, including an integrator.
const NOT_A_LEADS: [&str; 0] = [];

/// The text a lead's window starts with, as `role_instructions_holding` gives the chief's: the
/// ordinary chief's from `chief.md`, with lead-specific marked parts, its scope and the
/// scopes of other leads. This compatibility entry gives the ordinary text with a chief;
/// `lead_instructions_for` selects the other modes. The general builder still refuses `lead`.
pub fn lead_instructions_holding(
    staff: &[StaffRow],
    held: &[&str],
    cf: &CfWord,
    scope: &str,
    others: &[(&str, &str)],
) -> Result<String, RoleError> {
    lead_instructions_for(staff, held, cf, scope, others, false, true)
}

/// A lead's instructions for its own working mode and the coordinators present.
pub fn lead_instructions_for(
    staff: &[StaffRow],
    held: &[&str],
    cf: &CfWord,
    scope: &str,
    others: &[(&str, &str)],
    own_hands: bool,
    has_chief: bool,
) -> Result<String, RoleError> {
    // ConsensFlow's own texts go in first. They hold `{{cf}}` themselves.
    let template = if own_hands {
        chief::lead_part("hands")?.to_owned()
    } else {
        chief::lead(!others.is_empty())?
    }
    .replacen("{{role_commands}}\n", &lead_commands(held)?, 1)
    .replacen("{{role_work}}", &lead_work(held)?, 1)
    .replacen(
        "{{chief_input}}",
        shells::paragraph(cf.shell(), "chief_input")?,
        1,
    )
    .replacen("{{tiers}}", &work_tier_list(), 1);
    let word = cf_in_text(cf);
    let scope = scope_in_text(scope, word);
    let note = cf_note(cf);
    let nobody = chief::lead_part("nobody")?.replace("{{cf}}", word);
    let table = skill::team_table_or(staff, &nobody)?;
    let others = others
        .iter()
        .map(|(handle, scope)| format!("@{handle} ({})", scope_in_text(scope, word)))
        .collect::<Vec<_>>()
        .join(", ");
    let others_line = if others.is_empty() {
        String::new()
    } else {
        // Its command first, then the scopes, which may say anything.
        chief::lead_part("others")?
            .replace("{{cf}}", word)
            .replacen("{{others}}", &others, 1)
    };
    // A fact is asked of a task another decides: the chief's, or a lead's beside it.
    let mut relation =
        chief::lead_part(if has_chief { "with_chief" } else { "no_chief" })?.to_owned();
    if has_chief || !others.is_empty() {
        relation.push_str("\n\n");
        relation.push_str(chief::lead_part("facts")?);
    }
    let relation = relation.replace("{{cf}}", word);
    let feature = chief::lead_part("feature")?.replace("{{cf}}", word);
    // The rest goes in by one pass over the template: a model's name, a scope or a path may
    // say anything, and nothing in it is read as a slot.
    member::fill(&template, |slot| match slot {
        "cf" => Ok(word),
        "cf_note" => Ok(&note),
        "staff" => Ok(&table),
        "scope" => Ok(&scope),
        "others" => Ok(&others),
        "others_line" => Ok(&others_line),
        "relation" => Ok(&relation),
        "feature" => Ok(&feature),
        _ => Err(RoleError::MissingChiefPart(format!("lead: {slot}"))),
    })
}

/// A scope remains whole in the ledger; role instructions have bounded size.
fn scope_in_text(scope: &str, cf: &str) -> String {
    match scope.char_indices().nth(300) {
        Some((end, _)) => format!("{}… (full scope: {cf} staff)", &scope[..end]),
        None => scope.to_owned(),
    }
}

/// Add the leads section only when the project has active leads.
pub fn with_chief_leads(
    text: String,
    project: &ProjectView,
    cf: &CfWord,
) -> Result<String, RoleError> {
    let word = cf_in_text(cf);
    let leads = project
        .participants
        .iter()
        .filter(|p| p.left_at.is_none())
        .filter_map(|p| {
            p.lead.as_ref().map(|lead| {
                format!(
                    "- @{}: {} (own hands: {})",
                    p.handle,
                    scope_in_text(&lead.scope, word),
                    if lead.own_hands { "on" } else { "off" }
                )
            })
        })
        .collect::<Vec<_>>();
    if leads.is_empty() {
        return Ok(text);
    }
    let section = chief::lead_part("chief_leads")?
        .replace("{{cf}}", word)
        .replace("{{leads}}", &leads.join("\n"));
    Ok(format!("{text}\n{section}\n"))
}

/// A task-specific addition to a member's role, absent for an ordinary task.
pub fn with_member_task(mut text: String, lead: Option<&str>, has_copy: bool) -> String {
    if let Some(lead) = lead {
        text.push_str(&format!(
            "\n@{lead} gave this task; ‘the chief’ in your instructions means @{lead} for this task.\n"
        ));
    }
    if has_copy {
        text.push_str("\nWork in your copy's folder on its branch, commit there, and never push or merge unless the brief says.\n");
    }
    text
}

/// A feature integrator prepares its owner's branch; the owner lands it.
pub fn with_feature_integrator(mut text: String, own_copy: bool) -> Result<String, RoleError> {
    text.push('\n');
    let part = if own_copy {
        "feature_integrator_copy"
    } else {
        "feature_integrator"
    };
    text.push_str(chief::lead_part(part)?);
    text.push('\n');
    Ok(text)
}

/// What a lead's text says of the roles `held` under "Choose the role, not the member", with its
/// `{{cf}}` still in it: the chief's without the architect's words on the chief's specs,
/// and asking the person for a member where nobody holds a role.
fn lead_commands(held: &[&str]) -> Result<String, RoleError> {
    let mut commands = skill::role_commands_without(held, &NOT_A_LEADS)?;
    for role in ["worker", "frontend", "architect", "integrator"] {
        if held.contains(&role) {
            let command = chief::role_part(role, "command")
                .ok_or_else(|| RoleError::MissingChiefPart(format!("{role}: command")))?;
            let replacement = command.replacen("--tier <tier>", "--tier <tier> --feature T-9", 1);
            let replacement = if role == "integrator" {
                replacement.replace("merged, checked, landed", "prepared and checked; you land")
            } else {
                replacement
            };
            commands = commands.replacen(command, &replacement, 1);
        }
    }
    Ok(commands)
}

fn lead_work(held: &[&str]) -> Result<String, RoleError> {
    let mut work = skill::role_work_without(held, &NOT_A_LEADS, chief::lead_part("unheld")?)?;
    if held.contains(&"integrator") {
        let original = chief::role_part("integrator", "work")
            .ok_or_else(|| RoleError::MissingChiefPart("integrator: work".to_owned()))?;
        work = work.replacen(original, chief::lead_part("integrator_work")?, 1);
    }
    if !held.contains(&"architect") {
        return Ok(work);
    }
    let specs = format!(" {}", chief::lead_part("specs")?);
    if !work.contains(&specs) {
        return Err(RoleError::MissingChiefPart(
            "architect: the words on specs".to_owned(),
        ));
    }
    Ok(work.replacen(&specs, "", 1))
}

/// The roles of `held` that `participant`'s text speaks of: all of them, but for a lead, whose
/// text says nothing of the roles `NOT_A_LEADS` names.
pub(crate) fn roles_said_to(
    participant: &ParticipantView,
    mut held: Vec<&'static str>,
) -> Vec<&'static str> {
    if participant.lead.is_some() {
        held.retain(|role| !NOT_A_LEADS.contains(role));
    }
    held
}

/// The leads of `project` in it now besides `lead`, as handle and what each leads: the lines of
/// a lead's text that name the others.
pub fn leads_beside<'a>(
    project: &'a ProjectView,
    lead: &ParticipantView,
) -> Vec<(&'a str, &'a str)> {
    project
        .participants
        .iter()
        .filter(|other| other.left_at.is_none() && other.id != lead.id)
        .filter_map(|other| Some((other.handle.as_str(), other.lead.as_ref()?.scope.as_str())))
        .collect()
}

fn built(
    role: &str,
    staff: &[StaffRow],
    held: &[&str],
    cf: &CfWord,
    specs: Option<&ProjectSpecs<'_>>,
    own_hands: bool,
    mac: bool,
) -> Result<String, RoleError> {
    // The staff's members, who have one window a task, hold the roles of the ledger's table.
    let seat = match cf_proto::seat::Seat::parse(role) {
        Some(seat) if seat.is_chief() || seat.is_member() => seat,
        _ => return Err(RoleError::Unknown(role.to_owned())),
    };
    if seat.is_member() {
        return member::text(role, cf, mac);
    }
    if own_hands {
        // The short text has no table, no tiers and no shell paragraph to fill: those are the
        // guide's (`guide_instructions`). The `cf` goes in last, so nothing in a path is read
        // as a slot.
        let chief = with_cf_note(chief::text(true)?.replace("{{cf}}", cf_in_text(cf)), cf);
        let specs = specs.map_or_else(String::new, |specs| specs.section_for(true));
        return Ok(chief + &specs);
    }
    let chief = filled(chief::text(false)?, staff, held, cf)?;
    Ok(chief + &specs.map_or_else(String::new, ProjectSpecs::section))
}

/// The board's guide a chief that does the work with its own hands reads on demand
/// (`cf guide`): the ordinary chief's text for the board, with the project's rules for its
/// staff after it, as they are now and the staff as it is now; where the project has specs on
/// (`specs_folder`, where they are kept), what the ordinary chief is told of specs and the
/// board comes before the rules. It is made from the same `chief.md` and the same specs text
/// as the ordinary chief's text, so the two cannot drift.
pub fn guide_instructions(
    staff: &[StaffRow],
    cf: &CfWord,
    specs_folder: Option<&str>,
    rules: Option<&str>,
) -> Result<String, RoleError> {
    let guide = filled(chief::guide(true)?, staff, &held_roles(staff), cf)?;
    let specs = specs_folder.map_or_else(String::new, ProjectSpecs::board_for);
    Ok(with_staff_rules(guide + &specs, "chief", rules))
}

/// The same guide for an ordinary chief, with its ordinary specs section and staff rules.
pub fn ordinary_guide_instructions(
    staff: &[StaffRow],
    cf: &CfWord,
    specs_section: Option<&str>,
    rules: Option<&str>,
) -> Result<String, RoleError> {
    let guide = filled(chief::guide(false)?, staff, &held_roles(staff), cf)?;
    Ok(with_staff_rules(
        guide + specs_section.unwrap_or_default(),
        "chief",
        rules,
    ))
}

/// `text`, a chief's, with the lines of the roles `held`, the shell paragraph, the work tiers,
/// the staff table and the window's `cf` put in its slots. The roles' lines go in first, as the
/// staff table holds names, and the `cf` goes in last, so nothing in a path is read as a slot.
fn filled(
    text: String,
    staff: &[StaffRow],
    held: &[&str],
    cf: &CfWord,
) -> Result<String, RoleError> {
    let text = text
        .replacen("{{role_commands}}\n", &skill::role_commands(held)?, 1)
        .replacen("{{role_work}}", &skill::role_work(held)?, 1)
        .replacen(
            "{{chief_input}}",
            shells::paragraph(cf.shell(), "chief_input")?,
            1,
        )
        .replacen("{{tiers}}", &work_tier_list(), 1)
        .replacen("{{staff}}", &team_table(staff)?, 1)
        .replace("{{cf}}", cf_in_text(cf));
    Ok(with_cf_note(text, cf))
}

/// The roles' section of a chief's text, as a note of its roles says it whole: the card lines
/// of the roles `held`, then their paragraphs, what is said of the roles nobody holds, with the
/// window's `cf` in them. The card lines are none where nobody holds a role.
pub(crate) fn role_section(held: &[&str], cf: &CfWord) -> Result<String, RoleError> {
    Ok(section_of(
        skill::role_commands(held)?,
        skill::role_work(held)?,
        cf,
    ))
}

/// [`role_section`] for a lead, said as its launch text says it.
pub(crate) fn lead_role_section(held: &[&str], cf: &CfWord) -> Result<String, RoleError> {
    let commands = lead_commands(held)?;
    Ok(section_of(commands, lead_work(held)?, cf))
}

fn section_of(commands: String, work: String, cf: &CfWord) -> String {
    let section = if commands.is_empty() {
        work
    } else {
        format!("{commands}\n{work}")
    };
    section.replace("{{cf}}", cf_in_text(cf))
}

/// The heading of the project's rules for its staff, in every text that has them.
pub use cf_harness::contract::STAFF_RULES_HEADING;

/// What a member's text says before the project's rules for its staff.
const STAFF_RULES_FOR_A_MEMBER: &str = "Every member of this project's staff is given these rules after its role, as you are. Follow them in every task, as you follow your role.";

/// What the chief's text says before the same rules.
const STAFF_RULES_FOR_THE_CHIEF: &str = "Every window of your staff opens with these rules in its instructions, after its role. They are the human's, written in Project settings: to change one, propose it to the human here.";

/// `instructions`, the text a window of `role` starts with, with the project's
/// rules for its staff after it, under their own heading, where the human wrote
/// some: a member is told to follow them, and the chief that every member has
/// them. The rules are the human's own words, as they are. Where there are none
/// the text is what it was, to the byte. Every window's text is given them here,
/// at its launch, whatever its harness (`Dispatcher::role_text`), so a text
/// that says a role again (`role_change`) says them too.
pub fn with_staff_rules(instructions: String, role: &str, rules: Option<&str>) -> String {
    let Some(rules) = rules else {
        return instructions;
    };
    let said = if cf_proto::seat::Seat::of(role).coordinates() {
        STAFF_RULES_FOR_THE_CHIEF
    } else {
        STAFF_RULES_FOR_A_MEMBER
    };
    format!("{instructions}\n{STAFF_RULES_HEADING}\n\n{said}\n\n{rules}\n")
}

/// The work tier a ledger's word names.
fn work_tier(word: &str) -> Option<WorkTier> {
    WORK_TIERS.into_iter().find(|tier| tier.as_str() == word)
}
