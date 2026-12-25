//! Armies: up to seven slots, each holding a stack of creatures or a hero.
//!
//! In Heroes IV a hero is not a commander standing beside the army but one of its seven
//! members, fighting in battle like a creature. An army without heroes can walk the map
//! too (wandering monsters, or troops sent off on their own).

use crate::map::ObjectId;
use crate::{Color, Pos};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How many members an army has room for.
pub const SLOTS: usize = 7;

/// Identifies an army on the map for the whole game (see `GameState::next_army_id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ArmyId(pub u32);

/// A number of creatures of one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stack {
    /// Creature id: index into the game's creature enum (`h4_rules::creatures::KEYWORDS`).
    pub creature: usize,
    pub count: i32,
}

/// A skill at a certain mastery: something to learn, or to have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skill {
    /// Number in the game's skill enum (`h4_rules::hero_stats::SKILLS`).
    pub skill: u8,
    /// 0 basic .. 4 grandmaster.
    pub mastery: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hero {
    /// Portrait id, which also gives the default name and biography; -1 if none was set.
    pub portrait: i16,
    /// The map's own name for the hero; empty means the default for the portrait.
    pub name: String,
    /// Base class, index into `h4_rules::heroes::BASE_CLASSES`. The hero keeps its alignment
    /// and looks for good.
    pub class: usize,
    /// What the hero has become by its skills, index into `h4_rules::heroes::CLASSES`.
    #[serde(default)]
    pub advanced_class: Option<usize>,
    pub male: bool,
    pub level: u32,
    pub experience: u32,
    /// Levels gained whose skill has not been chosen yet.
    pub skill_choices: u32,
    /// What there is to choose from now; empty until somebody looks at it
    /// (`h4_rules::skills::next_choice`).
    #[serde(default)]
    pub offered: Vec<Skill>,
    /// The level at which the primary skill "combat" was last offered: it comes back after
    /// some levels (the game's `+0x69c`).
    #[serde(default)]
    pub combat_offered_at: u32,
    /// Damage taken and not healed yet; a living hero is well again the next day.
    pub wounds: i32,
    /// Killed in a battle its army won. A dead hero stays in the army but does nothing
    /// until a town brings it back.
    pub dead: bool,
    /// Skills the hero has: number in the game's skill enum
    /// (`h4_rules::hero_stats::SKILLS`) → mastery, 0 basic .. 4 grandmaster.
    pub skills: BTreeMap<u8, u8>,
    /// Permanent bonuses in table units (1 attack = one point of the creature table):
    /// what the map gave the hero, later also visited places.
    pub bonuses: HeroBonuses,
    /// Artifacts found on the way (`h4_rules::artifacts::KEYWORDS`). Carried only: putting
    /// them on and what they do isn't there yet.
    #[serde(default)]
    pub backpack: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeroBonuses {
    pub attack: i32,
    pub defense: i32,
    pub speed: i32,
    pub spell_points: i32,
}

impl Hero {
    /// A nameless hero of level 1 without skills. The starting skills of the class are a
    /// rule: `h4_rules::hero_stats::starting_skills`.
    pub fn new(class: usize, male: bool) -> Hero {
        Hero {
            portrait: -1,
            name: String::new(),
            class,
            advanced_class: None,
            male,
            level: 1,
            experience: 0,
            skill_choices: 0,
            offered: Vec::new(),
            combat_offered_at: 0,
            wounds: 0,
            dead: false,
            skills: BTreeMap::new(),
            bonuses: HeroBonuses::default(),
            backpack: Vec::new(),
        }
    }

    /// The class the hero has now: the advanced one, if any.
    pub fn current_class(&self) -> usize {
        self.advanced_class.unwrap_or(self.class)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Slot {
    Creatures(Stack),
    Hero(Hero),
}

/// Seven places, some of them empty. The position matters: it is the order in the army
/// window and the start position in battle.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Army {
    pub slots: [Option<Slot>; SLOTS],
}

impl Army {
    /// An army of these creature stacks in the first slots (at most seven are used).
    pub fn of(stacks: &[Stack]) -> Army {
        let mut army = Army::default();
        for (slot, s) in army.slots.iter_mut().zip(stacks) {
            *slot = Some(Slot::Creatures(*s));
        }
        army
    }

    /// No one left: every slot is empty.
    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    pub fn heroes(&self) -> impl Iterator<Item = &Hero> {
        self.slots.iter().filter_map(|s| match s {
            Some(Slot::Hero(h)) => Some(h),
            _ => None,
        })
    }

    pub fn stacks(&self) -> impl Iterator<Item = &Stack> {
        self.slots.iter().filter_map(|s| match s {
            Some(Slot::Creatures(c)) => Some(c),
            _ => None,
        })
    }
}

/// An army standing on the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MapArmy {
    pub id: ArmyId,
    /// The player it belongs to; `None` for neutral monsters.
    pub owner: Option<Color>,
    pub at: Pos,
    pub army: Army,
    /// Movement left this turn, per slot, each in the slot's own units: the game keeps a
    /// float per stack (`+0x70`), full is the stack's raw movement, and the army's
    /// movement is worked out from all of them (`h4_rules::movement`). Filled in by the
    /// rules at the start of each day; 0 for empty slots.
    pub movement_left: [f32; SLOTS],
    /// Daily growth of a neutral stack not yet worth a whole creature, in 1/256 of one
    /// (the game's `+0xa4` of the stack), per slot.
    pub growth_remainder: [i32; SLOTS],
    /// The town, mine or dwelling this army guards from inside. It stands on no tile then:
    /// `at` is where the object is, and it is met by entering the object.
    #[serde(default)]
    pub garrison_of: Option<ObjectId>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_of_an_army() {
        let mut army = Army::of(&[Stack { creature: 3, count: 10 }, Stack { creature: 4, count: 2 }]);
        assert_eq!(army.stacks().count(), 2);
        assert_eq!(army.heroes().count(), 0);
        army.slots[6] = Some(Slot::Hero(Hero::new(0, true)));
        assert_eq!(army.heroes().count(), 1);
        army.slots = Default::default();
        assert!(army.is_empty());
    }
}
