//! Blocking a hit: the minotaur's ability `block` (`1f3ad0`, `decomp/melee_attack.md`).
//!
//! A unit that can block throws a die before each hit it is about to take; if it comes up,
//! the hit does no damage at all. Its other consequences (a curse, a stone gaze) still
//! happen: the exe writes a blocked hit down like any other, with damage 0.
//!
//! In melee the target's die is thrown before the exchange starts, and the attacker's too
//! if it is going to be struck back. A block on either side also takes the blows apart:
//! the attacker strikes first, the answer comes after it.

use super::state::{BattleState, UnitId};
use crate::abilities;
use crate::effects::effect;

/// Purpose of the die (`203280`).
const PURPOSE: u32 = 0x11;

/// Chance of the ability, percent (`1eb4db`). It is the same for a hero with a shield that
/// gives the ability.
const CHANCE: i32 = 30;

impl BattleState {
    /// Throw the die: does this unit block the hit that is coming? A frozen or stunned
    /// unit doesn't, and without the ability no die is thrown.
    pub fn roll_block(&mut self, id: UnitId) -> bool {
        let Some(unit) = self.unit(id) else { return false };
        let able = unit.abilities().contains(&abilities::BLOCK)
            && !unit.has_effect(effect::FROZEN)
            && !unit.has_effect(effect::STUN);
        able && ((self.roll(id.0, 0, PURPOSE) % 100) as i32) < CHANCE
    }
}
