//! Leaving a battle before its end: a retreat saves the heroes, a surrender saves everybody
//! for gold. Either way the army is at once at the nearest town.
//!
//! The rules are the game's (`3e6760`, `3e4700`, `17a470`, `17b0b0`, `179780`, `3fe550`,
//! `3fe690`; `decomp/leaving.md`). Where an army could go is worked out once, when the battle
//! begins ([`ways_out`]); [`crate::map_battle::MapBattle`] keeps the answer and asks about the
//! battle itself ([`forbidden`], [`price`]) when somebody wants to leave.

use h4_state::army::{Hero, MapArmy, Slot, SLOTS};
use h4_state::map::{Content, MapObject, ObjectId};
use h4_state::{GameState, Pos};

use crate::armies::free_door_where;
use crate::artifact_effects::{effects_of, worn_effects, Does};
use crate::battle::state::{BattleState, BattleUnit, UnitKind};
use crate::battle::Side;
use crate::hero_stats::skill::{CHARM, DIPLOMACY};
use crate::monster_zones::Zones;
use crate::movement::hostile;
use crate::creatures::CreatureStats;
use crate::tables::Tables;

/// How an army leaves a battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaving {
    /// All its creatures are lost, the heroes get away.
    Retreat,
    /// Everybody goes, and the enemy is paid for it.
    Surrender,
}

/// Why an army can't leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Nobody owns the army: it has nowhere to go.
    NoOwner,
    /// The garrison of this mine or gate has sworn to stay.
    Sworn(ObjectId),
    /// Nobody retreats out of a town they defend. They may still surrender.
    InTown,
    /// Monsters take no money.
    ToNeutral,
    /// There is room at the door of a town, but only in the zone of an enemy
    /// ([`crate::monster_zones`]).
    TownsThreatened,
    /// The player's towns are all full of armies around their doors.
    TownsBlocked,
    /// The only towns are nearer than [`TOO_NEAR`] tiles.
    TownTooNear,
    NoTown,
    /// This hero wears the shackles of war: nobody leaves while they are on the field.
    Shackled { side: Side, slot: usize, artifact: usize },
    /// Only heroes retreat, and there is none alive.
    NoHeroes,
    /// The price is more than the player has.
    TooExpensive { price: i32 },
}

/// Where an army goes from a battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refuge {
    pub town: ObjectId,
    /// The free place at its door.
    pub at: Pos,
}

/// What the map says about one side's leaving, whatever happens in the battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WayOut {
    pub retreat: Result<Refuge, Refusal>,
    pub surrender: Result<Refuge, Refusal>,
    /// The gold the player has.
    pub gold: i32,
}

impl WayOut {
    pub fn by(&self, how: Leaving) -> Result<Refuge, Refusal> {
        match how {
            Leaving::Retreat => self.retreat,
            Leaving::Surrender => self.surrender,
        }
    }
}

/// An army that has left a battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Escape {
    pub how: Leaving,
    pub refuge: Refuge,
    /// What the winner gets for it; nothing for a retreat.
    pub price: i32,
}

/// A town nearer than this to the battle is no refuge: the enemy would be there at once.
pub const TOO_NEAR: i32 = 10;
/// The surface and the underground are this far apart, squared (`3e4700`): a town on the other
/// level is better than none, but worse than any on this one.
const LEVELS_APART: i32 = 0x10000;
/// The number of the shackles' effect among [`Does::Other`].
const NOBODY_LEAVES: u8 = 0x24;
/// Percent of the price a surrender costs by the best mastery of a skill among the heroes (VA
/// `0x9946c4`, `0x9946dc`).
const CHARM_PERCENT: [i32; 5] = [90, 80, 75, 70, 65];
const DIPLOMACY_PERCENT: [i32; 5] = [80, 70, 60, 55, 50];

/// Where each side of a battle could go: the attacker, the defender (`3e6760`).
pub fn ways_out(state: &GameState, attacker: &MapArmy, defender: &MapArmy, creatures: &[CreatureStats]) -> [WayOut; 2] {
    let object = defender.garrison_of.and_then(|id| state.object(id));
    // The battle is where the defender is; its garrison is inside the object's door.
    let place = object.map_or(defender.at, door_of);
    let town = object.filter(|o| matches!(o.content, Content::Town(_)));
    let way = |army: &MapArmy, enemy: &MapArmy, defends: bool| {
        let gold = army.owner.and_then(|c| state.player(c)).map_or(0, |p| p.resources[0]);
        let nowhere = |why| WayOut { retreat: Err(why), surrender: Err(why), gold };
        if let Some(object) = object.filter(|o| defends && o.sworn) {
            return nowhere(Refusal::Sworn(object.id));
        }
        if army.owner.and_then(|c| state.player(c)).is_none() {
            return nowhere(Refusal::NoOwner);
        }
        let refuge = {
            // the enemy it fights now is busy and has no zone
            let safe = |at: Pos| {
                let there = MapArmy { at, ship: None, ..army.clone() };
                Zones::around(state, &there, creatures, |other| other.id != enemy.id).at(at).is_none()
            };
            nearest_town(state, army, place, Without { besieged: town.map(|t| t.id), nearer_than: TOO_NEAR }, safe)
        };
        WayOut {
            retreat: if defends && town.is_some() { Err(Refusal::InTown) } else { refuge },
            surrender: if enemy.owner.is_none() { Err(Refusal::ToNeutral) } else { refuge },
            gold,
        }
    };
    [way(attacker, defender, false), way(defender, attacker, true)]
}

pub(crate) fn door_of(object: &MapObject) -> Pos {
    object.doors.first().map_or(object.at, |door| door.inside)
}

/// The towns that somebody can't go to.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Without {
    /// Here the battle is.
    pub besieged: Option<ObjectId>,
    pub nearer_than: i32,
}

/// The nearest town of the army's team with room at its door (`3e4700`) in a place that is
/// `safe`: no enemy waits there.
pub(crate) fn nearest_town(
    state: &GameState,
    army: &MapArmy,
    from: Pos,
    without: Without,
    safe: impl Fn(Pos) -> bool,
) -> Result<Refuge, Refusal> {
    let (mut near, mut blocked, mut threatened) = (false, false, false);
    let mut best: Option<(i32, Refuge)> = None;
    let friendly = |o: &&MapObject| {
        matches!(o.content, Content::Town(_)) && o.owner.is_some() && !hostile(state, army.owner, o.owner) && Some(o.id) != without.besieged
    };
    for town in state.objects.iter().filter(friendly) {
        let door = door_of(town);
        let (rows, cols) = (door.row - from.row, door.col - from.col);
        let levels = i32::from(door.level.abs_diff(from.level));
        let distance = rows * rows + cols * cols + levels * LEVELS_APART;
        if distance < without.nearer_than * without.nearer_than {
            near = true;
        } else if best.is_some_and(|(nearest, _)| nearest < distance) {
            // of two equally near the game takes the later one
        } else if let Some(at) = free_door_where(state, town, Some(army.id), &safe) {
            best = Some((distance, Refuge { town: town.id, at }));
        } else if free_door_where(state, town, Some(army.id), |_| true).is_some() {
            threatened = true;
        } else {
            blocked = true;
        }
    }
    best.map(|(_, refuge)| refuge).ok_or(if threatened {
        Refusal::TownsThreatened
    } else if blocked {
        Refusal::TownsBlocked
    } else if near {
        Refusal::TownTooNear
    } else {
        Refusal::NoTown
    })
}

/// The living heroes an army brought to the battle.
fn heroes(battle: &BattleState) -> impl Iterator<Item = (&BattleUnit, usize, &Hero)> {
    battle.units().iter().filter(|u| u.alive()).filter_map(|u| match (&u.kind, u.slot) {
        (UnitKind::Hero { hero, .. }, Some(slot)) => Some((u, slot, hero)),
        _ => None,
    })
}

/// Who and what on the field keeps this side from leaving now (`179a90`, `17a470`).
pub fn forbidden(battle: &BattleState, side: Side, how: Leaving) -> Option<Refusal> {
    let holds = |does: &Does| *does == Does::Other(NOBODY_LEAVES);
    for (unit, slot, hero) in heroes(battle) {
        if worn_effects(hero).iter().any(|(_, does)| holds(does)) {
            let shackles = hero.equipped.iter().flatten().find(|&&a| effects_of(a).iter().any(|(_, does)| holds(does)));
            return Some(Refusal::Shackled { side: unit.side, slot, artifact: shackles.copied().unwrap_or_default() });
        }
    }
    (how == Leaving::Retreat && !heroes(battle).any(|(unit, ..)| unit.side == side)).then_some(Refusal::NoHeroes)
}

/// What one member of each slot costs in a surrender: a creature what it costs to hire, a hero
/// what it costs to bring back to life (`331b70`), dead ones too.
pub(crate) fn costs(army: &MapArmy, tables: &Tables) -> [i32; SLOTS] {
    std::array::from_fn(|slot| match &army.army.slots[slot] {
        Some(Slot::Creatures(stack)) => tables.creature_cost(stack.creature)[0],
        Some(Slot::Hero(hero)) => i32::try_from(hero.level).unwrap_or(i32::MAX).saturating_add(1).saturating_mul(500),
        None => 0,
    })
}

/// What it costs this side to surrender now (`179780`), from the [`costs`] of its slots: the
/// creatures still alive and all heroes, cheaper with charm or diplomacy, whichever helps more.
pub fn price(battle: &BattleState, side: Side, costs: &[i32; SLOTS]) -> i32 {
    let members = battle.units().iter().filter(|u| u.side == side);
    let total: i64 = members
        .filter_map(|u| {
            let count = if u.creature().is_some() { u.body.count.max(0) } else { 1 };
            Some(i64::from(costs[u.slot?]) * i64::from(count))
        })
        .sum();
    // Unlike the armies' talks below, the price counts the skills of dead heroes too.
    let best = |skill: u8| {
        let heroes = battle.units().iter().filter(|u| u.side == side && !u.summoned()).filter_map(|u| match &u.kind {
            UnitKind::Hero { hero, .. } => hero.skills.get(&skill).copied(),
            UnitKind::Creature { .. } => None,
        });
        heroes.max()
    };
    let percent = |skill, table: [i32; 5]| best(skill).map_or(100, |mastery| table[usize::from(mastery).min(4)]);
    let percent = percent(CHARM, CHARM_PERCENT).min(percent(DIPLOMACY, DIPLOMACY_PERCENT));
    i32::try_from(total * i64::from(percent) / 100).unwrap_or(i32::MAX)
}

/// Whether the enemy has no choice but to let this side go for its price: its best charmer or
/// diplomat is better than all of the enemy's (`179640`).
pub fn persuades(battle: &BattleState, side: Side) -> bool {
    let best = |of: Side| {
        let own = heroes(battle).filter(move |(unit, ..)| unit.side == of);
        own.flat_map(|(_, _, hero)| [CHARM, DIPLOMACY].map(|skill| hero.skills.get(&skill).copied())).flatten().max()
    };
    // `None`, nobody with either skill, is less than any mastery
    best(side) > best(side.other())
}
