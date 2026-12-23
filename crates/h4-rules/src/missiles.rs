//! What flies when a unit shoots: only the look, the damage doesn't depend on it.
//!
//! From the exe (`decomp/missiles.md`): the table of creatures built at `256d90`, the
//! heroes' `32e1b0`, and the missiles that are lobbed, `3a2b30`.

use crate::battle::state::{BattleUnit, UnitKind};
use crate::heroes::BASE_CLASSES;

/// A kind of missile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Missile {
    /// Its model is `combat_actor.missile.<name>`.
    pub name: &'static str,
    /// Flies in an arc; the others go straight.
    pub lobbed: bool,
    /// The model shown where it hits, if any: boulders raise dust.
    pub impact: Option<&'static str>,
}

const fn straight(name: &'static str) -> Missile {
    Missile { name, lobbed: false, impact: None }
}

const fn lobbed(name: &'static str) -> Missile {
    Missile { name, lobbed: true, impact: None }
}

const BOULDER: Missile = Missile { name: "boulder", lobbed: true, impact: Some("missile.Boulder_Puff") };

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
    (71, lobbed("fireball")),   // catapult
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
