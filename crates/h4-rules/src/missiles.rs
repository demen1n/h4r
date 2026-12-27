//! What flies when a unit shoots: only the look, the damage doesn't depend on it.
//!
//! From the exe (`decomp/missiles.md`): the table of creatures built at `256d90`, the
//! heroes' `32e1b0`, and the missiles that are lobbed, `3a2b30`.

use crate::battle::state::{BattleUnit, UnitKind};
use crate::effects::effect;
use crate::heroes::BASE_CLASSES;

/// A kind of missile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Missile {
    /// Its model is `combat_actor.missile.<name>`.
    pub name: &'static str,
    /// Flies in an arc; the others go straight.
    pub lobbed: bool,
    /// What is seen where it hits, if anything.
    pub impact: Option<Impact>,
}

/// Dust or an explosion: a model and its animations to play one after another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Impact {
    /// The full name after `combat_actor.`.
    pub model: &'static str,
    pub actions: &'static [&'static str],
}

const DUST: Impact = Impact { model: "missile.Boulder_Puff", actions: &["cast_spell"] };
/// The parts of the explosion are kept as those of a walk (`1d38c0`).
const EXPLOSION: Impact = Impact { model: "spells.Fireball", actions: &["prewalk", "walk", "postwalk"] };

/// A cloud has only one part (`317c60` looks for the first one of an explosion, then for this).
const CLOUD: Impact = Impact { model: "spells.cloud of confusion", actions: &["walk"] };
const GAS: Impact = Impact { model: "spells.choking gas", actions: &["walk"] };
/// One flame of a fire ring (`314af0`).
const FLAME: Impact = Impact { model: "spells.Fire Ring", actions: &["cast_spell"] };

/// One cell of quicksand opening; the last picture stays (`3f2270`).
pub const SAND: Impact = Impact { model: "spells.quicksand", actions: &["cast_spell"] };
/// The hand of displacement (`4607b0`).
const HAND: Impact = Impact { model: "spells.displacement", actions: &["cast_spell"] };

/// What is seen where a spell bursts: around a cell, or in many places of a ring; for
/// quicksand in each cell, for displacement behind whoever is pushed.
pub fn burst_of_spell(spell: u8) -> Option<Impact> {
    match spell {
        // fireball, inferno, kreegan fire
        0x2b | 0x42 | 0x43 => Some(EXPLOSION),
        // cloud of confusion; despair looks the same
        0x13 | effect::DESPAIR => Some(CLOUD),
        effect::CHOKING_GAS => Some(GAS),
        // fire ring
        0x29 => Some(FLAME),
        0x1c => Some(HAND),
        0x7b => Some(SAND),
        _ => None,
    }
}

/// Whether the damage of a spell has no picture over whoever it hits (`3181d0`, `314880`,
/// `466870`): the spell is seen on the field instead.
pub fn hits_without_picture(spell: u8) -> bool {
    // burning hands and armageddon have pictures of their own, not shown yet
    matches!(spell, 0x04 | 0x0e | 0x29 | 0x2b | 0x42 | 0x43)
}

const fn straight(name: &'static str) -> Missile {
    Missile { name, lobbed: false, impact: None }
}

const fn lobbed(name: &'static str) -> Missile {
    Missile { name, lobbed: true, impact: None }
}

const BOULDER: Missile = Missile { name: "boulder", lobbed: true, impact: Some(DUST) };
const FIREBALL: Missile = Missile { name: "fireball", lobbed: true, impact: Some(EXPLOSION) };

/// By creature id. The other creatures have none.
const CREATURES: [(usize, Missile); 17] = [
    (2, lobbed("heavy_bolt")),  // ballista
    (5, straight("beam")),      // beholder
    (8, lobbed("spear")),       // centaur
    (11, lobbed("arrow")),      // crossbowman
    (13, BOULDER),              // cyclops
    (14, lobbed("spittle")),    // venom spawn
    (20, lobbed("arrow")),      // elf
    (22, straight("fire_bolt")), // fire elemental
    (29, lobbed("pebble")),     // halfling
    (35, straight("magic")),    // mage
    (40, straight("magic")),    // monk
    (46, lobbed("axe")),        // orc
    (57, straight("lightning")), // titan
    (66, lobbed("thorn")),      // waspwort
    (68, straight("magic")),    // evil sorceress
    (69, BOULDER),              // gargantuan
    (71, FIREBALL),             // catapult
];

/// What a unit shoots. `None` for a creature that has no missile: its shot hits at once.
pub fn of_unit(unit: &BattleUnit) -> Option<Missile> {
    match &unit.kind {
        UnitKind::Creature { creature, .. } => of_creature(*creature),
        UnitKind::Hero { hero, .. } => {
            let magic = BASE_CLASSES.get(hero.class).is_some_and(|c| c.spellcaster);
            Some(if magic { straight("magic") } else { lobbed("arrow") })
        }
    }
}

pub fn of_creature(creature: usize) -> Option<Missile> {
    CREATURES.iter().find(|(id, _)| *id == creature).map(|(_, missile)| *missile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abilities;
    use crate::creatures::KEYWORDS;

    #[test]
    fn shooters_have_missiles() {
        for (id, keyword) in KEYWORDS.iter().enumerate().take(74) {
            let shoots = abilities::of_creature(id).contains(&abilities::RANGED);
            let expected = match *keyword {
                "medusa" => false, // she shoots with her gaze
                "mage" | "evil sorceress" => true, // in the game's table, but they only cast spells
                _ => shoots,
            };
            assert_eq!(of_creature(id).is_some(), expected, "{keyword}");
        }
    }
}
