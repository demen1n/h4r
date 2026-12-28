//! Friend, enemy, or neither (`decomp/hostility.md`).
//!
//! Two spells make "the other side" too simple a question. A berserk unit is nobody's friend.
//! A hypnotized one obeys the other side but still belongs to its own, so to everybody else
//! it is neither a friend nor an enemy: both sides may strike it, and both may bless or curse
//! it. That is why there are two questions here, and "not a friend" isn't "an enemy".

use super::state::BattleUnit;
use crate::abilities;
use crate::effects::effect;

impl BattleUnit {
    /// Whether this unit takes the other one for a friend (`00ccf0`). Not always mutual: a
    /// hypnotized unit is a friend of its new side, which doesn't trust it.
    pub fn has_friend(&self, other: &BattleUnit) -> bool {
        if self.id == other.id {
            return true;
        }
        let berserk = self.has_effect(effect::BERSERK) || other.has_effect(effect::BERSERK);
        !berserk && other.controller() == self.controller() && other.side == self.controller()
    }

    /// Whether this unit takes the other one for an enemy (`00cd80`). Berserk doesn't matter
    /// here: a berserk unit of our own side is no friend, but no enemy either.
    pub fn has_enemy(&self, other: &BattleUnit) -> bool {
        self.id != other.id && other.controller() != self.controller() && other.side != self.controller()
    }

    /// Whether nobody gives this unit orders, not even the player whose it is (`173680`):
    /// it is berserk by nature or by a spell.
    pub fn acts_by_itself(&self) -> bool {
        self.abilities().contains(&abilities::BERSERK) || self.has_effect(effect::BERSERK)
    }
}
