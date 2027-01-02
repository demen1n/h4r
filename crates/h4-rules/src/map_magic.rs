//! Casting spells on the map (`decomp/map_magic.md`): what a hero can cast from its book now, on
//! whom, and what it does.
//!
//! Nothing but spell points limits it: a hero may cast again and again, before and after walking.
//! [`can_cast`] says why a spell can't be cast, or what it has to be aimed at; [`cast`] does it.
//! Afterwards the caller looks at the map anew: the army may stand elsewhere.
//!
//! Some spells lie on members of an army for a while, [`ON_THE_MAP`]. They are kept with the
//! spells of fountains ([`h4_state::army::Bonuses::spells`]), but a battle doesn't know them:
//! - pathfinding and visions end with the turn of the army's owner ([`end_turn`]);
//! - mire waits until the owner's next turn, takes half of the movement then and is gone
//!   ([`wade`]).

use h4_state::army::{ArmyId, Hero, MapArmy, Slot};
use h4_state::map::ObjectId;
use h4_state::{Color, GameState, Pos};

use crate::armies::MOST_ARMIES;
use crate::battle::unit_effects::{creature_resistance, hero_resistance};
use crate::bonuses::members;
use crate::creatures::CreatureStats;
use crate::leaving::{door_of, nearest_town, Refuge, Without};
use crate::monster_zones::Zones;
use crate::movement::{daily_movement, hostile, living};
use crate::random::GlobalRandom;
use crate::special_buildings::{self, Gift};
use crate::spells::SpellRecord;
use crate::tables::Tables;
use crate::{artifact_effects, leaving, magic, vision};

pub const BIND_WOUND: u8 = 0x08;
pub const DIVINE_INTERVENTION: u8 = 0x1e;
pub const HEAL: u8 = 0x38;
pub const MASS_HEALING: u8 = 0x58;
pub const MIRE: u8 = 0x65;
pub const PATHFINDING: u8 = 0x6c;
pub const REGENERATION: u8 = 0x83;
pub const SUMMON_BOAT: u8 = 0x9e;
pub const TOWN_GATE: u8 = 0xb5;
pub const VISIONS: u8 = 0xb7;

/// Spells that lie on members of an army and do nothing in a battle.
pub const ON_THE_MAP: [u8; 3] = [MIRE, PATHFINDING, VISIONS];

/// How far away an army may be to lead it into the mire, in tiles (VA `0x979e18`).
const MIRE_RANGE: i32 = 15;
/// What is left of a day's movement in the mire (VA `0x978c1c`).
const MIRED: f32 = 0.5;
/// How much stronger the grail of a town makes the spells of its school, percent (VA `0x9708ec`).
const GRAIL: [i32; 5] = [50, 50, 50, 50, 25];

/// Why a spell can't be cast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    NoHero,
    Dead,
    /// The hero doesn't know it, or not enough about its school.
    Unknown,
    /// It is for battles, or nobody casts it at all.
    NotOnTheMap,
    NoPoints,
    NobodyWounded,
    EverybodyHasIt,
    NobodyNear,
    /// The spell that calls a ship isn't done yet (#412).
    NoShips,
    NoTown,
    /// Somebody stands at the doors of all towns.
    NoRoom,
    TooManyArmies,
    /// This can't be its target.
    BadTarget,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Refusal::NoHero => "no hero there",
            Refusal::Dead => "the hero is dead",
            Refusal::Unknown => "the hero can't cast this",
            Refusal::NotOnTheMap => "this is a spell for battles",
            Refusal::NoPoints => "not enough spell points",
            Refusal::NobodyWounded => "no hero here is wounded",
            Refusal::EverybodyHasIt => "the spell works on everybody here already",
            Refusal::NobodyNear => "no enemy army near by can be led into the mire",
            Refusal::NoShips => "ships can't be called yet",
            Refusal::NoTown => "no town to go to",
            Refusal::NoRoom => "there is no room at any town",
            Refusal::TooManyArmies => "there are too many armies already",
            Refusal::BadTarget => "the spell can't be aimed there",
        })
    }
}

/// What a spell has to be aimed at before it can be cast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asks {
    Nothing,
    /// A hero in one of these slots of the caster's army. If there is only one, the game doesn't
    /// ask.
    Hero(Vec<usize>),
    /// One of these armies. The caller leaves out those that the player doesn't see.
    Army(Vec<ArmyId>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Nothing,
    Hero(usize),
    Army(ArmyId),
}

/// What a spell has done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// Heroes lost so many wounds: slot, wounds.
    Healed(Vec<(usize, i32)>),
    /// The spell lies on these members of the army now.
    LiesOn { army: ArmyId, slots: Vec<usize> },
    /// The army stands at a town. What the town gave its heroes: slot, gift.
    Arrived { at: Pos, town: ObjectId, gifts: Vec<(usize, Gift)> },
}

/// Everything about a cast that doesn't depend on its target.
struct Caster<'a> {
    army: &'a MapArmy,
    hero: &'a Hero,
    record: &'a SpellRecord,
}

fn caster<'a>(state: &'a GameState, army: ArmyId, slot: usize, spell: u8, tables: &'a Tables) -> Result<Caster<'a>, Refusal> {
    let army = state.army(army).ok_or(Refusal::NoHero)?;
    let Some(Some(Slot::Hero(hero))) = army.army.slots.get(slot) else { return Err(Refusal::NoHero) };
    if hero.dead {
        return Err(Refusal::Dead);
    }
    let info = tables.spells.get(usize::from(spell)).ok_or(Refusal::Unknown)?;
    if !info.on_map {
        return Err(Refusal::NotOnTheMap);
    }
    if !hero.spells.contains(&spell) || !magic::has_skill_for(hero, &info.record) {
        return Err(Refusal::Unknown);
    }
    Ok(Caster { army, hero, record: &info.record })
}

/// Spell points the hero pays for a spell, on the map.
pub fn cost(hero: &Hero, spell: u8, tables: &Tables) -> i32 {
    tables.spells.get(usize::from(spell)).map_or(0, |info| artifact_effects::spell_cost(hero, spell, &info.record))
}

/// How strong a spell of this hero is. Its player's grail helps the spells of a school (`fe30`).
pub fn power(state: &GameState, owner: Option<Color>, hero: &Hero, spell: u8, tables: &Tables) -> i32 {
    let Some(record) = tables.spells.get(usize::from(spell)).map(|info| &info.record) else { return 0 };
    // schools are numbered like the towns that teach them
    let grail = owner.zip(record.school).map_or(0, |(color, school)| {
        let school = usize::from(school);
        if special_buildings::has_grail(state, color, school) { GRAIL.get(school).copied().unwrap_or(0) } else { 0 }
    });
    magic::spell_power(hero, spell, record, grail)
}

/// Whether the hero in this slot can cast a spell now, and at what it has to be aimed.
pub fn can_cast(state: &GameState, army: ArmyId, slot: usize, spell: u8, tables: &Tables) -> Result<Asks, Refusal> {
    let Caster { army, hero, record } = caster(state, army, slot, spell, tables)?;
    if artifact_effects::spell_cost(hero, spell, record) > hero.spell_points {
        return Err(Refusal::NoPoints);
    }
    let wounded = |dead_too: bool| {
        let hurt = army.army.slots.iter().enumerate().filter(move |(_, member)| {
            matches!(member, Some(Slot::Hero(h)) if h.wounds > 0 && (dead_too || !h.dead))
        });
        hurt.map(|(slot, _)| slot).collect::<Vec<_>>()
    };
    match spell {
        BIND_WOUND | HEAL | REGENERATION => {
            let heroes = wounded(false);
            if heroes.is_empty() { Err(Refusal::NobodyWounded) } else { Ok(Asks::Hero(heroes)) }
        }
        // the wounds of the dead count here, although nothing can be done for them (`1077c0`)
        MASS_HEALING | DIVINE_INTERVENTION if wounded(true).is_empty() => Err(Refusal::NobodyWounded),
        MASS_HEALING | DIVINE_INTERVENTION => Ok(Asks::Nothing),
        PATHFINDING => {
            let everybody = members(&army.army).all(|slot| army.army.bonuses[slot].spells.contains(&PATHFINDING));
            if everybody { Err(Refusal::EverybodyHasIt) } else { Ok(Asks::Nothing) }
        }
        // casting it once more is possible, and a waste
        VISIONS => Ok(Asks::Nothing),
        MIRE => {
            let armies: Vec<ArmyId> = state.armies.iter().filter(|a| can_be_mired(state, army, a)).map(|a| a.id).collect();
            if armies.is_empty() { Err(Refusal::NobodyNear) } else { Ok(Asks::Army(armies)) }
        }
        TOWN_GATE => gate(state, army, &tables.creatures).map(|_| Asks::Nothing),
        SUMMON_BOAT => Err(Refusal::NoShips),
        _ => Err(Refusal::NotOnTheMap),
    }
}

/// Where somebody is: a garrison at the door of its building.
fn place(state: &GameState, army: &MapArmy) -> Pos {
    army.garrison_of.and_then(|id| state.object(id)).map_or(army.at, door_of)
}

/// Whether an army can be led into the mire (`1062c0`): an enemy that stands on the map not too
/// far away, and somebody in it isn't mired yet and doesn't resist all magic.
fn can_be_mired(state: &GameState, caster: &MapArmy, army: &MapArmy) -> bool {
    let (from, to) = (place(state, caster), army.at);
    let (rows, cols) = (to.row - from.row, to.col - from.col);
    army.garrison_of.is_none()
        && hostile(state, caster.owner, army.owner)
        && from.level == to.level
        && rows * rows + cols * cols <= MIRE_RANGE * MIRE_RANGE
        && resistances(state, army).iter().any(|&(_, resistance)| resistance < 100)
}

/// The members of an army that aren't mired yet, and how many percent of magic they resist.
fn resistances(state: &GameState, army: &MapArmy) -> Vec<(usize, i32)> {
    let dampening = special_buildings::dampening(state, army);
    let free = living(&army.army).filter(|&(slot, _)| !army.army.bonuses[slot].spells.contains(&MIRE));
    free.map(|(slot, member)| match member {
        Slot::Creatures(stack) => (slot, creature_resistance(stack.creature)),
        Slot::Hero(hero) => (slot, hero_resistance(hero, dampening)),
    })
    .collect()
}

/// Where a town gate leads (`108960`): to the nearest town of the team with room at its door,
/// if possible out of the reach of enemies.
fn gate(state: &GameState, army: &MapArmy, creatures: &[CreatureStats]) -> Result<Refuge, Refusal> {
    if army.garrison_of.is_some() {
        let on_the_map = state.armies.iter().filter(|a| a.owner == army.owner && a.garrison_of.is_none());
        if on_the_map.count() >= MOST_ARMIES {
            return Err(Refusal::TooManyArmies);
        }
    }
    let from = place(state, army);
    let safe = |at: Pos| {
        let there = MapArmy { at, garrison_of: None, ship: None, ..army.clone() };
        Zones::around(state, &there, creatures, |_| true).at(at).is_none()
    };
    let found = nearest_town(state, army, from, Without::default(), safe)
        .or_else(|_| nearest_town(state, army, from, Without::default(), |_| true));
    found.map_err(|why| match why {
        leaving::Refusal::TownsBlocked => Refusal::NoRoom,
        _ => Refusal::NoTown,
    })
}

/// Cast a spell and pay for it. An `Err` changes nothing and costs nothing.
pub fn cast(
    state: &mut GameState,
    (army, slot): (ArmyId, usize),
    spell: u8,
    target: Target,
    tables: &Tables,
    rng: &mut GlobalRandom,
) -> Result<Done, Refusal> {
    let aimed = match (can_cast(state, army, slot, spell, tables)?, target) {
        (Asks::Nothing, Target::Nothing) => true,
        (Asks::Hero(heroes), Target::Hero(hero)) => heroes.contains(&hero),
        (Asks::Army(armies), Target::Army(army)) => armies.contains(&army),
        _ => false,
    };
    if !aimed {
        return Err(Refusal::BadTarget);
    }
    let Caster { army: here, hero, .. } = caster(state, army, slot, spell, tables)?;
    let (cost, power) = (cost(hero, spell, tables), power(state, here.owner, hero, spell, tables));
    let done = match (spell, target) {
        (TOWN_GATE, _) => pass_gate(state, army, tables)?,
        (MIRE, Target::Army(enemy)) => mire(state, enemy, rng)?,
        _ => {
            let here = state.army_mut(army).ok_or(Refusal::NoHero)?;
            match (spell, target) {
                (REGENERATION, Target::Hero(hero)) => heal(here, |slot| slot == hero, i32::MAX),
                (_, Target::Hero(hero)) => heal(here, |slot| slot == hero, power),
                (MASS_HEALING | DIVINE_INTERVENTION, _) => heal(here, |_| true, power),
                (VISIONS, _) => lay_on(here, &[slot], VISIONS),
                _ => lay_on(here, &members(&here.army).collect::<Vec<_>>(), spell),
            }
        }
    };
    if let Some(Some(Slot::Hero(hero))) = state.army_mut(army).map(|a| &mut a.army.slots[slot]) {
        hero.spell_points -= cost;
    }
    // the army may stand elsewhere, or see those who hide
    vision::refresh(state, &tables.creatures);
    Ok(done)
}

/// Living heroes lose wounds (`1068e0`, `1077c0`).
fn heal(army: &mut MapArmy, whom: impl Fn(usize) -> bool, most: i32) -> Done {
    let mut healed = Vec::new();
    for (slot, member) in army.army.slots.iter_mut().enumerate().filter(|(slot, _)| whom(*slot)) {
        if let Some(Slot::Hero(hero)) = member {
            let wounds = hero.wounds.min(most);
            if !hero.dead && wounds > 0 {
                hero.wounds -= wounds;
                healed.push((slot, wounds));
            }
        }
    }
    Done::Healed(healed)
}

fn lay_on(army: &mut MapArmy, slots: &[usize], spell: u8) -> Done {
    for &slot in slots {
        army.army.bonuses[slot].spells.insert(spell);
    }
    Done::LiesOn { army: army.id, slots: slots.to_vec() }
}

/// Every member may resist by chance, and the caster pays all the same (`105fa0`).
fn mire(state: &mut GameState, enemy: ArmyId, rng: &mut GlobalRandom) -> Result<Done, Refusal> {
    let resistances = state.army(enemy).map(|a| resistances(state, a)).ok_or(Refusal::BadTarget)?;
    let sinks = |&(_, resistance): &(usize, i32)| (rng.next() % 100) as i32 >= resistance;
    let sunk: Vec<usize> = resistances.into_iter().filter(sinks).map(|(slot, _)| slot).collect();
    state.army_mut(enemy).map(|army| lay_on(army, &sunk, MIRE)).ok_or(Refusal::BadTarget)
}

/// The army stands at a town, as after any other way there: it is healed, the dead come back, and
/// the heroes learn (`496360`). It costs no movement. The game doesn't ask whether it has come
/// into the zone of an enemy.
fn pass_gate(state: &mut GameState, id: ArmyId, tables: &Tables) -> Result<Done, Refusal> {
    let army = state.army(id).ok_or(Refusal::NoHero)?;
    let Refuge { town, at } = gate(state, army, &tables.creatures)?;
    let army = state.army_mut(id).ok_or(Refusal::NoHero)?;
    army.garrison_of = None;
    army.at = at;
    army.goal = None;
    // nobody sails to a town by magic: the ship is gone (`108e11`)
    army.ship = None;
    for member in army.army.slots.iter_mut().flatten() {
        if let Slot::Hero(hero) = member {
            hero.dead = false;
            hero.wounds = 0;
        }
    }
    let guests = magic::pupils(state, town, Some(id));
    let gifts = special_buildings::welcome(state, town, &guests, tables);
    let gifts = gifts.into_iter().filter(|(army, ..)| *army == id).map(|(_, slot, gift)| (slot, gift)).collect();
    Ok(Done::Arrived { at, town, gifts })
}

/// The turn of a player ends, and with it some spells on the armies (`2536b0`).
pub(crate) fn end_turn(state: &mut GameState, owner: Option<Color>, creatures: &[CreatureStats]) {
    let mut ended = false;
    for army in state.armies.iter_mut().filter(|a| a.owner == owner) {
        for member in &mut army.army.bonuses {
            ended |= member.spells.remove(&PATHFINDING);
            ended |= member.spells.remove(&VISIONS);
        }
    }
    if ended {
        vision::refresh(state, creatures);
    }
}

/// An army begins its turn. Whoever is mired has only half of its movement today (`253640`).
pub(crate) fn wade(army: &mut MapArmy, creatures: &[CreatureStats]) {
    for slot in 0..army.army.slots.len() {
        if !army.army.bonuses[slot].spells.remove(&MIRE) {
            continue;
        }
        if let Some(member) = &army.army.slots[slot] {
            army.movement_left[slot] = daily_movement(&army.army, slot, member, creatures) as f32 * MIRED;
        }
    }
}
