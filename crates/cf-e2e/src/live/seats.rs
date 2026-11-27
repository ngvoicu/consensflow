//! The seating (K4, `live-kit-pi-of-its-own.md` section 5): a real Pi beside another real harness
//! is refused, before anything is installed, seeded, or asked for a version or a model.
//!
//! The other four harnesses keep their project base below the account's home, and their trust
//! rests on it; a run's Pi keeps its own in its root. One rig has one project base, so a run whose
//! intended real seats (the chief's among them) hold a real Pi and a real Claude Code, Codex, Devin
//! or Muse Code is refused here, by the one function every live path asks first ([`seated`]). A
//! stand-in beside a real Pi is allowed, a stand-in chief included, and so are several real Pis.
//! The relay refuses the same again, for every window after (`door::window_admitted_in`).
//!
//! A seating is one rig's: a run that rotates its seats over the harnesses, one rig after another,
//! judges each rig's seats on their own. A rig's configuration that holds the run's Pi beside
//! another real harness is refused again when it is built (`machine::rig`).

use super::machine::Harness;
use super::pi_said::PiSaid;

/// The token of a seating that was judged: made only here, and what
/// [`super::machine::installed_pi`] takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seated(Vec<Harness>);

impl Seated {
    /// The real harnesses seated.
    pub fn real(&self) -> &[Harness] {
        &self.0
    }

    /// Whether a real Pi is among them.
    pub fn has_pi(&self) -> bool {
        self.0.contains(&Harness::Pi)
    }
}

/// The real harnesses `real` of one rig (a run's intended real seats, the chief's among them),
/// judged: refused where a real Pi is beside another real harness.
pub fn seated(real: &[Harness]) -> std::result::Result<Seated, PiSaid> {
    judged(real)?;
    Ok(Seated(real.to_vec()))
}

/// The judgement of `real`.
pub fn judged(real: &[Harness]) -> std::result::Result<(), PiSaid> {
    if !real.contains(&Harness::Pi) {
        return Ok(());
    }
    match real.iter().find(|harness| **harness != Harness::Pi) {
        Some(other) => Err(PiSaid::Mixed { other: *other }),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Row 10: a real Pi beside each of the other four is refused by the judgement itself.
    #[test]
    fn a_real_pi_beside_each_other_real_harness_is_refused() {
        for other in [
            Harness::Claude,
            Harness::Codex,
            Harness::Devin,
            Harness::Muse,
        ] {
            assert_eq!(
                judged(&[Harness::Pi, other]),
                Err(PiSaid::Mixed { other }),
                "{other:?}"
            );
            assert_eq!(
                judged(&[other, Harness::Pi]),
                Err(PiSaid::Mixed { other }),
                "{other:?} first"
            );
        }
    }

    /// Row 10: several real Pis are seated, and so is any rig with no real Pi.
    #[test]
    fn several_real_pis_and_rigs_with_no_real_pi_are_seated() {
        assert_eq!(judged(&[Harness::Pi, Harness::Pi]), Ok(()));
        assert_eq!(
            judged(&[Harness::Claude, Harness::Codex, Harness::Muse]),
            Ok(())
        );
        assert_eq!(judged(&[]), Ok(()));
    }
}
