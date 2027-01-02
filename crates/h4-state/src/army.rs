//! Armies: up to seven slots, each holding a stack of creatures or a hero.
//!
//! In Heroes IV a hero is not a commander standing beside the army but one of its seven
//! members, fighting in battle like a creature. An army without heroes can walk the map
//! too (wandering monsters, or troops sent off on their own).

use crate::map::ObjectId;
use crate::ship::Aboard;
use crate::{Color, Pos};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// How many members an army has room for.
pub const SLOTS: usize = 7;

/// How many places a hero has for things to wear.
pub const EQUIPMENT: usize = 14;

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
    /// The spells the hero knows (`h4_rules::spells::KEYWORDS`).
    pub spells: BTreeSet<u8>,
    /// Spell points left; how many there can be is a rule (`HeroStats::spell_points`).
    pub spell_points: i32,
    /// How much of all its spell points wells and pools of the map have given back today, in
    /// percent: together they don't give more than the best of them (the game's `+0x7e8`).
    pub recharged: i32,
    /// Permanent bonuses in table units (1 attack = one point of the creature table):
    /// what the map gave the hero, later also visited places.
    pub bonuses: HeroBonuses,
    /// Towns and their buildings that have already made the hero better: each does it once. Also
    /// the schools of the map, with the number of the lesson (`h4_rules::academies`).
    pub taught_in: BTreeSet<(ObjectId, usize)>,
    /// What the hero wears (`h4_rules::artifacts::KEYWORDS`), by place: the first
    /// [`EQUIPMENT`] names of `h4_rules::artifacts::SLOTS`. Only this works.
    pub equipped: [Option<usize>; EQUIPMENT],
    /// Artifacts that are only carried.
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
            spells: BTreeSet::new(),
            spell_points: 0,
            recharged: 0,
            bonuses: HeroBonuses::default(),
            taught_in: BTreeSet::new(),
            equipped: [None; EQUIPMENT],
            backpack: Vec::new(),
        }
    }

    /// The class the hero has now: the advanced one, if any.
    pub fn current_class(&self) -> usize {
        self.advanced_class.unwrap_or(self.class)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
// A hero takes much more room than a stack, but there are only seven slots in an army: a
// `Box` would save nothing worth the trouble.
#[allow(clippy::large_enum_variant)]
pub enum Slot {
    Creatures(Stack),
    Hero(Hero),
}

/// What a [`Bonus`] is added to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Boost {
    Luck,
    Morale,
    /// Movement points of the member itself, in its own units, every day.
    Movement,
    /// This terrain (`crate::map::terrain`) is like its native one.
    NativeLand(u8),
}

/// Who gave a bonus. A member can't have two from the same source, and the game doesn't look
/// which one of them it was: the stables of a town and those on the map are the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BonusSource {
    Stables,
    Oasis,
    WateringHole,
    RallyFlag,
    /// The building of a town; there is no abbey on the map.
    Abbey,
    Rainbow,
    Oyster,
    CloverField,
    DolphinSchool,
    FaerieRing,
    FountainOfFortune,
    FountainOfYouth,
    Buoy,
    BlattnerStone,
    IdolOfFortune,
    /// A temple of this alignment (0 life .. 4 nature): each alignment is a source of its own.
    Temple { alignment: u8 },
    /// A lodge, hut or camp that lends horses for this terrain.
    Pathfinders { terrain: u8 },
}

/// Something a member of an army has for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bonus {
    pub source: BonusSource,
    pub boost: Boost,
    pub amount: i32,
    /// Days it still works, today included. `None`: until the next battle is over.
    pub days_left: Option<u32>,
}

/// All that a member of an army has for a while.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bonuses {
    /// In the order they came.
    pub list: Vec<Bonus>,
    /// Spells that lie on it (row of `table.Spells`): those of fountains work in the next
    /// battle, and some work on the map (`h4_rules::map_magic::ON_THE_MAP`).
    pub spells: BTreeSet<u8>,
}

impl Bonuses {
    /// All it has of this kind together.
    pub fn sum(&self, boost: Boost) -> i32 {
        self.list.iter().filter(|b| b.boost == boost).map(|b| b.amount).sum()
    }

    /// The terrains that bonuses make as good as the native one.
    pub fn native_lands(&self) -> impl Iterator<Item = u8> + '_ {
        self.list.iter().filter_map(|b| match b.boost {
            Boost::NativeLand(terrain) => Some(terrain),
            _ => None,
        })
    }

    pub fn is_at_home_on(&self, terrain: u8) -> bool {
        self.native_lands().any(|land| land == terrain)
    }

    pub fn has_from(&self, source: BonusSource) -> bool {
        self.list.iter().any(|b| b.source == source)
    }
}

/// Seven places, some of them empty. The position matters: it is the order in the army
/// window and the start position in battle.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Army {
    pub slots: [Option<Slot>; SLOTS],
    /// What the member in each slot has for a while; nothing for empty slots.
    pub bonuses: [Bonuses; SLOTS],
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

/// What an army that nobody commands does in the turn of the neutral armies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Errand {
    /// It stays at its place, attacks who comes near, and goes back.
    Guard,
    /// It walks about, no farther than `radius` tiles from its place if there is a limit.
    Wander { radius: Option<i32> },
}

/// How a neutral army patrols (`GameState::patrols`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patrol {
    pub errand: Errand,
    /// Where it stood when the game began: the place it guards or wanders around.
    pub home: Pos,
    /// Which way a wandering army walked last, an index into the eight directions of
    /// `h4_rules::movement::DIRECTIONS`. It likes to go on in the same way.
    pub heading: Option<usize>,
}

impl Patrol {
    /// Of armies that the map has told nothing: they wander wherever they like.
    pub fn at(home: Pos) -> Patrol {
        Patrol { errand: Errand::Wander { radius: None }, home, heading: None }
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
    /// Where a person has told it to go and it hasn't come yet. The game saves it with the
    /// army too (`1232c0`).
    #[serde(default)]
    pub goal: Option<Pos>,
    /// The ship it is on. Then it stands on water; an army without one never does.
    #[serde(default)]
    pub ship: Option<Aboard>,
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
