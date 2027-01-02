//! Armies walking on the adventure map: what a step costs, how much movement an army has,
//! the way to a tile, and the walk itself. All as in the exe, see `decomp/movement.md`.
//!
//! Movement is counted in points; a straight step over grass costs 100. Each member of
//! an army keeps its own movement left, in its own units, and the army can go as far as
//! its slowest member.
//!
//! An army at sea is on a ship ([`MapArmy::ship`]), and then every step over water costs the same.
//! A walk ends with stepping onto a ship or ashore ([`MoveEvent::Boarded`],
//! [`MoveEvent::Landed`]); what happens to the movement left then is in [`crate::ships`].
//!
//! Enemies stop who comes near ([`crate::monster_zones`]): a way that enters a zone ends there
//! or leads on to the enemy. Whoever ends a walk in a zone is attacked: after every walk, and
//! after the visit or the battle it may end with, ask [`crate::zone_attack::come`]. The rules
//! are the game's, see `decomp/monster_zones.md`.
//!
//! Objects are entered through their doors (marked edges of the model, `decomp/adv_object.md`):
//! an army that steps across one stays outside, and the walk ends with
//! [`MoveEvent::Entered`], or with an attack on whoever guards the object.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use h4_state::army::{Army, ArmyId, Bonuses, Boost, Hero, MapArmy, Slot, SLOTS};
use h4_state::fog::Sight;
use h4_state::map::{Door, MapObject, ObjectId, Tile};
use h4_state::ship::Aboard;
use h4_state::{Color, GameState, Pos};

use crate::artifact_effects::{self, worn_effects, Does};
use crate::creatures::CreatureStats;
use crate::hero_stats::skill;
use crate::map_magic;
use crate::monster_zones::{Mark, Zones};
use crate::passages::{self, Shortcut};
use crate::ships;
use crate::vision;

/// Number of terrain types (`h4_formats::map::TERRAIN_NAMES`).
pub const TERRAIN_TYPES: usize = 19;

/// Cost of a straight step on each terrain (rva `250e90`): 100 unless
/// the table at VA `0x985378` says otherwise.
const TERRAIN_COST: [i32; TERRAIN_TYPES] = [
    100, // water
    100, // grass
    125, // rough
    200, // swamp
    125, // volcanic
    175, // snow
    150, // sand
    100, // dirt
    100, // subterranean
    150, // river
    100, // lava river
    150, // ice river
    100, 100, 100, // magic terrains 12..=14
    125, 125, // 15, 16
    100, // 17
    125, // 18
];

pub fn terrain_cost(terrain: u8) -> i32 {
    TERRAIN_COST.get(terrain as usize).copied().unwrap_or(100)
}

/// The native terrain of each town type (`h4_rules::creatures::TOWN_TYPES` order),
/// table at VA `0x9845e8`: haven grass, academy snow, necropolis volcanic, asylum swamp,
/// preserve grass, stronghold rough.
const NATIVE_TERRAIN: [u8; 6] = [1, 5, 4, 3, 1, 2];

/// Is this terrain native to creatures of this town type (`23d9a0`)? Terrains from 9 up
/// (rivers, magic terrains) are nobody's.
pub fn is_native_terrain(alignment: usize, terrain: u8) -> bool {
    terrain < 9 && NATIVE_TERRAIN.get(alignment) == Some(&terrain)
}

/// Cost of a step for one creature (method of `t_creature`, rva `23d520`): on its
/// native terrain 50 less, but never below 100.
pub fn creature_move_cost(creature: &CreatureStats, terrain: u8) -> i32 {
    if is_native_terrain(creature.alignment, terrain) { native_cost(terrain) } else { terrain_cost(terrain) }
}

/// What a step costs on a terrain that is native to a creature, or made so by a bonus.
fn native_cost(terrain: u8) -> i32 {
    let cost = terrain_cost(terrain);
    if cost > 100 { (cost - 50).max(100) } else { cost }
}

/// Cost of a step on `terrain` for the whole army (method of
/// `t_creature_array`, rva `23f960`): the slowest creature decides, then any member that helps the army
/// (a hero with Pathfinding) can bring it down. Heroes don't count in the first part.
pub fn army_move_cost(army: &Army, creatures: &[CreatureStats], terrain: u8) -> i32 {
    let members = || army.slots.iter().zip(&army.bonuses).filter_map(|(slot, bonuses)| Some((slot.as_ref()?, bonuses)));
    let slowest_creature = members()
        .filter_map(|(slot, bonuses)| match slot {
            Slot::Creatures(s) if s.count > 0 => Some((s, bonuses.is_at_home_on(terrain))),
            _ => None,
        })
        .map(|(s, at_home)| match creatures.get(s.creature) {
            Some(c) if at_home => native_cost(terrain).min(creature_move_cost(c, terrain)),
            Some(c) => creature_move_cost(c, terrain),
            None => terrain_cost(terrain),
        })
        .max();
    let mut cost = slowest_creature.unwrap_or_else(|| terrain_cost(terrain));
    for (slot, bonuses) in members() {
        cost = cost.min(slot_army_move_cost(slot, bonuses, terrain));
        // the spell makes every land as easy as grass (`2536f0`)
        if bonuses.spells.contains(&map_magic::PATHFINDING) {
            cost = cost.min(100);
        }
    }
    cost
}

/// How much Pathfinding takes off a step's cost, by mastery (VA `0x98915c`): none,
/// basic, advanced, expert, master, grand master.
const PATHFINDING_REDUCTION: [i32; 6] = [0, 25, 50, 100, 100, 100];

/// How much further an army goes on land for a hero's Pathfinding, percent (VA `0x989144`,
/// without the skill in front).
const PATHFINDING_MOVEMENT: [i32; 6] = [100, 100, 100, 100, 125, 150];

/// Pathfinding mastery of a hero as an index into the tables above.
fn pathfinding(hero: &Hero) -> usize {
    hero.skills.get(&skill::PATHFINDING).map_or(0, |&mastery| usize::from(mastery.min(4)) + 1)
}

/// What one member makes the army pay (a virtual method of each member): the terrain cost for
/// creatures; for a living hero, less by their Pathfinding, but not below 100, and 100 on a
/// terrain that an artifact or a bonus makes easy (rva `331ac0`).
fn slot_army_move_cost(slot: &Slot, bonuses: &Bonuses, terrain: u8) -> i32 {
    let cost = terrain_cost(terrain);
    match slot {
        Slot::Hero(h) if cost > 100 && !h.dead => {
            let easy = bonuses.is_at_home_on(terrain) || worn_effects(h).iter().any(|&(_, does)| does == Does::EasyTerrain(terrain));
            if easy { 100 } else { (cost - PATHFINDING_REDUCTION[pathfinding(h)]).max(100) }
        }
        _ => cost,
    }
}

/// The army's cost of a straight step on each terrain, worked out once before a search
/// as the game does.
pub fn army_costs(army: &Army, creatures: &[CreatureStats]) -> [i32; TERRAIN_TYPES] {
    let mut costs = [0; TERRAIN_TYPES];
    for (t, c) in costs.iter_mut().enumerate() {
        *c = army_move_cost(army, creatures, t as u8);
    }
    costs
}

/// Cost of the step from `from` to `to` (the map path
/// search, rva `ffe39`): 75 onto a bridge; along a road (both tiles have one) 100 on dirt roads and
/// 75 on gravel and cobblestone; otherwise the army's cost of the terrain. A diagonal
/// step costs half as much again.
pub fn step_cost(costs: &[i32; TERRAIN_TYPES], from: &Tile, to: &Tile, diagonal: bool) -> i32 {
    let straight = if to.bridge {
        75
    } else if from.road != 0 && to.road != 0 {
        if to.road == 2 {
            100
        } else {
            75
        }
    } else {
        costs.get(to.terrain as usize).copied().unwrap_or(100)
    };
    if diagonal {
        straight + straight / 2
    } else {
        straight
    }
}

/// Cost of a straight step of a ship, over whatever water and ashore (`ffe39`).
const SAILING_COST: i32 = 100;

/// Whether an army is at sea: on a ship, or swimming there as neutral mermaids and sea monsters
/// do. An army of a player that stands in a river without a ship is on foot and can walk out.
pub(crate) fn is_at_sea(state: &GameState, army: &MapArmy) -> bool {
    army.ship.is_some() || army.owner.is_none() && state.map.tile(army.at).is_some_and(Tile::is_open_water)
}

/// What a step costs this army: [`step_cost`] on foot; at sea all tiles are alike.
pub(crate) fn cost_for(army: &MapArmy, costs: &[i32; TERRAIN_TYPES], from: &Tile, to: &Tile, diagonal: bool) -> i32 {
    if army.ship.is_none() && !from.is_open_water() {
        return step_cost(costs, from, to, diagonal);
    }
    if diagonal { SAILING_COST + SAILING_COST / 2 } else { SAILING_COST }
}

/// Movement of one member before bonuses (rva `250db0`):
/// `m * 11 / 25 + 1200`, at most 3000, where `m` is the combat movement: the creature's
/// Move from `table.creatures` times 100, or 2400 for a hero. A creature we have no
/// stats for counts as having 0 Move.
pub fn raw_movement(slot: &Slot, creatures: &[CreatureStats]) -> i32 {
    let combat_movement = match slot {
        Slot::Creatures(s) => creatures.get(s.creature).map_or(0, |c| c.movement * 100),
        Slot::Hero(_) => 2400,
    };
    (combat_movement * 11 / 25 + 1200).min(3000)
}

/// Movement a member gets for a day: its raw movement and what stables and such add to it
/// (`+0x24` of the member; the limit of 3000 doesn't hold for that part).
pub(crate) fn daily_movement(army: &Army, index: usize, slot: &Slot, creatures: &[CreatureStats]) -> i32 {
    raw_movement(slot, creatures) + army.bonuses[index].sum(Boost::Movement)
}

/// How much further an army sails for a hero's Seamanship, percent (VA `0x98912c`, without the
/// skill in front).
const SEAMANSHIP_MOVEMENT: [i32; 6] = [100, 125, 150, 200, 250, 300];

/// How far every ship sails in a day before skills (`250da0`, `3319f0`), and how much farther if
/// a lighthouse helps it (`242270`).
const SAILING: i32 = 1500;
const LIGHTHOUSE: i32 = 1000;

/// The army-wide factor `k` that turns a member's own movement into map points
/// (rva `250df0`): `bonus / raw + multiplier`.
/// On land the bonus is 0 for creatures and heroes alike, and the multiplier is the
/// largest of 1.0 and what the living heroes' Pathfinding and artifacts give (`331a60`).
/// At sea the multiplier is 0 and the bonus is the distance the ship sails: everybody on it
/// goes equally far, however fast they walk.
fn modifier(army: &Army, ship: Option<Aboard>, slot: &Slot, creatures: &[CreatureStats]) -> f64 {
    let living = || army.heroes().filter(|h| !h.dead);
    let (bonus, multiplier) = match ship {
        None => (0.0_f32, living().map(land_factor).fold(1.0, f32::max)),
        Some(ship) => {
            let sails = living().map(sea_bonus).fold(SAILING, i32::max);
            ((sails + if ship.lighthouse { LIGHTHOUSE } else { 0 }) as f32, 0.0)
        }
    };
    let raw = raw_movement(slot, creatures) as f32;
    // the game divides in x87 precision; f64 is close to it
    bonus as f64 / raw as f64 + multiplier as f64
}

fn land_factor(hero: &Hero) -> f32 {
    (PATHFINDING_MOVEMENT[pathfinding(hero)] + travel_bonus(hero, false)) as f32 * 0.01
}

/// How far a ship with this hero sails in a day.
fn sea_bonus(hero: &Hero) -> i32 {
    let seamanship = hero.skills.get(&skill::SEAMANSHIP).map_or(0, |&mastery| usize::from(mastery.min(4)) + 1);
    (SEAMANSHIP_MOVEMENT[seamanship] + travel_bonus(hero, true)) * SAILING / 100
}

/// What artifacts add to the army's movement on land or at sea, percent.
fn travel_bonus(hero: &Hero, sea: bool) -> i32 {
    artifact_effects::sum(hero, |does| match does {
        Does::Travel { percent, at_sea } if at_sea == sea => Some(percent),
        _ => None,
    })
}

/// The members that count: stacks with creatures and living heroes.
pub(crate) fn living(army: &Army) -> impl Iterator<Item = (usize, &Slot)> {
    army.slots.iter().enumerate().filter_map(|(i, s)| match s {
        Some(Slot::Creatures(c)) if c.count > 0 => Some((i, s.as_ref().expect("matched Some"))),
        Some(Slot::Hero(h)) if !h.dead => Some((i, s.as_ref().expect("matched Some"))),
        _ => None,
    })
}

/// Full movement of the army for a day (rva `241a10`): the smallest
/// `raw * k`, rounded.
pub fn max_movement(army: &MapArmy, creatures: &[CreatureStats]) -> i32 {
    let (army, ship) = (&army.army, army.ship);
    living(army)
        .map(|(i, slot)| {
            let k = modifier(army, ship, slot, creatures) as f32;
            (daily_movement(army, i, slot, creatures) as f64 * k as f64 + 0.5) as i32
        })
        .min()
        .unwrap_or(0)
}

/// Movement the army has left (`get_movement`, rva `241940`): the smallest of the
/// members' own movement left times `k`, rounded.
pub fn movement_left(army: &MapArmy, creatures: &[CreatureStats]) -> i32 {
    living(&army.army)
        .map(|(i, slot)| {
            let k = modifier(&army.army, army.ship, slot, creatures);
            (army.movement_left[i] as f64 * k + 0.5) as i32
        })
        .min()
        .unwrap_or(0)
}

/// What one member could still go today and could go in a whole day, as the frame of the map
/// shows it (rva `24c810`; there divided by 100). A dead hero can't go anywhere.
pub fn member_movement(army: &MapArmy, slot: usize, creatures: &[CreatureStats]) -> (i32, i32) {
    let Some((i, member)) = living(&army.army).find(|&(i, _)| i == slot) else { return (0, 0) };
    let k = modifier(&army.army, army.ship, member, creatures);
    let whole_day = f64::from(daily_movement(&army.army, i, member, creatures));
    ((f64::from(army.movement_left[i]) * k) as i32, (whole_day * k) as i32)
}

/// Take `cost` points from every member (rva `241870`): each loses
/// `cost / k` of its own movement, but not below 0.
pub fn spend_movement(army: &mut MapArmy, creatures: &[CreatureStats], cost: i32) {
    let mut left = army.movement_left;
    for (i, slot) in living(&army.army) {
        let k = modifier(&army.army, army.ship, slot, creatures);
        let after = (left[i] as f64 - cost as f64 / k) as f32;
        left[i] = after.max(0.0);
    }
    army.movement_left = left;
}

/// A new day: every member gets its full movement back, in its own units (`250ca0`).
pub fn refresh_movement(army: &mut MapArmy, creatures: &[CreatureStats]) {
    let mut left = [0.0; SLOTS];
    for (i, slot) in living(&army.army) {
        left[i] = daily_movement(&army.army, i, slot, creatures) as f32;
    }
    army.movement_left = left;
}

/// The eight neighbours of a tile; odd indices are the diagonals, as in the game's
/// direction enum (the cost rule checks `direction & 1`).
pub const DIRECTIONS: [(i32, i32); 8] = [(-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1)];

/// The neighbour of a tile in one of the [`DIRECTIONS`].
pub(crate) fn step(from: Pos, direction: usize) -> Pos {
    let (rows, cols) = DIRECTIONS[direction];
    Pos { row: from.row + rows, col: from.col + cols, ..from }
}

/// Whether an army may step from `here` into an object that stands on `inside`: what is on land
/// is for those on foot, what floats is for ships (`fee80`).
pub(crate) fn door_is_near(state: &GameState, army: &MapArmy, here: Pos, inside: Pos) -> bool {
    match is_at_sea(state, army) {
        false => state.map.tile(inside).is_some_and(|t| !t.is_open_water()),
        true => state.map.tile(inside).is_some_and(Tile::is_water) && has_open_water(state, here, inside),
    }
}

/// Whether a ship has water on both sides of a step: it doesn't cut across corners of land
/// (`fee80`).
fn has_open_water(state: &GameState, here: Pos, next: Pos) -> bool {
    let water = |at: Pos| state.map.tile(at).is_some_and(|t| t.inside && t.is_water());
    here.row == next.row || here.col == next.col || water(Pos { row: here.row, ..next }) && water(Pos { col: here.col, ..next })
}

/// [`obstacle`] on the way from a tile beside: some steps of a ship are impossible although it
/// could be on both tiles.
pub(crate) fn obstacle_between(state: &GameState, army: &MapArmy, here: Pos, next: Pos) -> Obstacle {
    let what = obstacle(state, army, next);
    if !is_at_sea(state, army) {
        return what;
    }
    let to_water = state.map.tile(next).is_some_and(Tile::is_water);
    let under_bridge = state.map.tile(here).is_some_and(|t| t.bridge);
    let barred = match what {
        // The ship would stay behind under the bridge, where others walk. (In the game the bridge is
        // a level of its own, and both have their place.)
        Obstacle::Shore => under_bridge,
        _ => to_water && !has_open_water(state, here, next),
    };
    if barred { Obstacle::Impassable } else { what }
}

/// What is in the way of `army` stepping onto `at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Obstacle {
    /// Nothing: the step can be made.
    None,
    /// Off the map, an object, or for somebody on foot water or a river.
    Impassable,
    /// A ship with nobody on it, which the army can board (or take, if it is at sea itself).
    /// Only the last step of a way leads there.
    Ship,
    /// Land where an army at sea can leave its ship. Only the last step of a way leads there.
    Shore,
    /// An army of the same team (meeting it would merge or trade, not done yet).
    Friend(ArmyId),
    /// An army of someone else, or neutral monsters: stepping there means a fight.
    Enemy(ArmyId),
}

/// Whether two players' armies would fight: neutral ones with everybody, and teams apart.
pub fn hostile(state: &GameState, a: Option<Color>, b: Option<Color>) -> bool {
    let team = |c: Option<Color>| c.and_then(|c| state.player(c)).map(|p| p.team);
    a != b && (team(a).is_none() || team(a) != team(b))
}

/// Who has to be beaten to enter an object, for armies of `owner`.
pub fn hostile_garrison(state: &GameState, object: ObjectId, owner: Option<Color>) -> Option<ArmyId> {
    let guard = state.garrison(object)?;
    (living(&guard.army).next().is_some() && hostile(state, owner, guard.owner)).then_some(guard.id)
}

/// Whether an object has a door on the side where the army moves: at sea or on land.
pub fn has_door_for(state: &GameState, army: &MapArmy, object: &MapObject) -> bool {
    object.doors.iter().any(|door| door_is_near(state, army, door.outside, door.inside))
}

/// The object that covers a tile and can be entered.
pub fn enterable_at(state: &GameState, at: Pos) -> Option<&MapObject> {
    state.objects.iter().find(|o| !o.doors.is_empty() && (o.blocks.contains(&at) || o.doors.iter().any(|d| d.inside == at)))
}

pub fn obstacle(state: &GameState, army: &MapArmy, at: Pos) -> Obstacle {
    let Some(tile) = state.map.tile(at) else { return Obstacle::Impassable };
    let free = match is_at_sea(state, army) {
        // below a bridge, not onto it
        true if tile.is_navigable() => if state.ship_at(at).is_some() { Obstacle::Ship } else { Obstacle::None },
        true if tile.is_walkable() => Obstacle::Shore,
        false if tile.is_walkable() => Obstacle::None,
        // on foot only somebody's ship makes water a place to go to
        false if tile.is_navigable() => if state.ship_at(at).is_some() { Obstacle::Ship } else { Obstacle::Impassable },
        _ => return Obstacle::Impassable,
    };
    match state.army_at(at) {
        Some(other) if other.id == army.id => Obstacle::None,
        // what swims by itself is out of reach for those on foot, a ship isn't
        Some(other) if !is_at_sea(state, army) && is_at_sea(state, other) && other.ship.is_none() => Obstacle::Impassable,
        Some(other) if !hostile(state, army.owner, other.owner) => Obstacle::Friend(other.id),
        Some(other) => Obstacle::Enemy(other.id),
        None => free,
    }
}

/// The cheapest way for army `id` to `to`, as the tiles to step on (without the start).
/// Ends on an enemy army if `to` holds one (that last step is the attack). If `to` is a
/// tile of an object that can be entered, the path ends inside its nearest door. `None` if
/// there is no way. Movement left doesn't matter: the path may take several days.
///
/// A plain shortest-path search (Dijkstra) on the step costs. The game's search also
/// weighs days and its own order of neighbours, so on ties it may pick a different but
/// equally cheap path; that is still to be compared.
///
/// It takes the zones of all enemies into account, seen or not. An army that already stands in
/// one may leave it, as [`move_army`] lets it.
pub fn find_path(state: &GameState, id: ArmyId, to: Pos, creatures: &[CreatureStats]) -> Option<Vec<Pos>> {
    path_between(state, id, to, creatures, Knows::Everything)
}

/// The same for somebody who knows only what `sight` says: the way doesn't lead through places
/// never seen (`979b0`), and armies that can't be seen aren't walked around, nor are their
/// zones. The army may run into them.
///
/// From inside a zone it finds only the way to the enemy there: so the game does with a
/// person's clicks (`ff580`).
pub fn find_known_path(state: &GameState, id: ArmyId, to: Pos, creatures: &[CreatureStats], sight: &Sight) -> Option<Vec<Pos>> {
    path_between(state, id, to, creatures, Knows::Sight(sight))
}

/// What a search for a way takes into account.
#[derive(Clone, Copy)]
enum Knows<'a> {
    Everything,
    /// Only what this team sees.
    Sight(&'a Sight),
    /// Everything but zones. So walks an army that attacks somebody in its zone.
    NoZones,
}

/// The cheapest way that no zone bars, however long.
pub(crate) fn way_past_zones(state: &GameState, id: ArmyId, to: Pos, creatures: &[CreatureStats]) -> Option<Vec<Pos>> {
    path_between(state, id, to, creatures, Knows::NoZones)
}

fn path_between(state: &GameState, id: ArmyId, to: Pos, creatures: &[CreatureStats], knows: Knows) -> Option<Vec<Pos>> {
    let army = state.army(id)?;
    let from = army.at;
    if from.level != to.level || !state.map.contains(to) {
        return None;
    }
    if from == to {
        return Some(Vec::new());
    }
    Some(search(state, army, Some(to), creatures, knows, false).way_from(from)?.path)
}

/// A way that may lead through passages ([`crate::passages`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Way {
    /// The tiles to step on, as [`find_path`] gives them. If the way leads through a passage
    /// they end inside its door, and the rest has to be asked for on the other side.
    pub path: Vec<Pos>,
    /// Which exit to take there.
    pub exit: Option<ObjectId>,
}

/// The cheapest way like [`find_path`], but through passages too, and to other levels. So
/// looks the game's computer player for its ways (`ff580`); a person has to go to the passage
/// first and to choose the exit.
pub fn find_way(state: &GameState, id: ArmyId, to: Pos, creatures: &[CreatureStats]) -> Option<Way> {
    let army = state.army(id)?;
    if !state.map.contains(to) {
        return None;
    }
    if army.at == to {
        return Some(Way { path: Vec::new(), exit: None });
    }
    search(state, army, Some(to), creatures, Knows::Everything, true).way_from(army.at)
}

/// How far everything is from an army, through passages if that is nearer. One search for all places, for those who
/// have to compare many of them.
pub struct Distances {
    search: Search,
    /// The same if there were no zones; where there are passages, also on foot alone. A strong
    /// guard at a passage must not hide a weak one on the long way round.
    past_zones: Vec<Search>,
    /// Who walks, and what the ground costs it.
    army: MapArmy,
    costs: [i32; TERRAIN_TYPES],
}

impl Distances {
    pub fn from_army(state: &GameState, id: ArmyId, creatures: &[CreatureStats]) -> Option<Distances> {
        let army = state.army(id)?;
        let search = search(state, army, None, creatures, Knows::Everything, true);
        let mut past_zones = vec![self::search(state, army, None, creatures, Knows::NoZones, true)];
        if !past_zones[0].through.is_empty() {
            past_zones.push(self::search(state, army, None, creatures, Knows::NoZones, false));
        }
        Some(Distances { search, past_zones, costs: army_costs(&army.army, creatures), army: army.clone() })
    }

    /// Movement points to come into an object, by its nearest door.
    pub fn to_object(&self, state: &GameState, object: &MapObject) -> Option<i32> {
        let near = object.doors.iter().filter(|d| door_is_near(state, &self.army, d.outside, d.inside));
        near.filter_map(|d| self.with_last_step(state, d.outside, d.inside)).min()
    }

    /// Who has to be beaten first to come to an object: the first enemy whose zone the way
    /// there leads through, and how far it is to the object. There may be one on the way through
    /// passages and another on the way on foot.
    pub fn guards_before(&self, state: &GameState, object: &MapObject) -> Vec<(ArmyId, i32)> {
        self.past_zones.iter().filter_map(|ways| self.guard_on(ways, state, object)).collect()
    }

    fn guard_on(&self, ways: &Search, state: &GameState, object: &MapObject) -> Option<(ArmyId, i32)> {
        let outside = object.doors.iter().map(|d| d.outside).filter(|&at| ways.covers(at));
        let (far, door) = outside.map(|at| (ways.best[ways.index(at)], at)).min_by_key(|&(far, _)| far)?;
        let far = i32::try_from(far).ok()?;
        // back from the door; the last enemy met this way is the first one on the way there
        let mut guard = None;
        let mut at = Some(door);
        while let Some(here) = at {
            at = ways.came_from[ways.index(here)];
            // the army may leave a zone it stands in
            if at.is_some() {
                guard = self.search.zone_holder(state, here).or(guard);
            }
        }
        guard.map(|guard| (guard, far))
    }

    /// Movement points to attack an army on this tile.
    pub fn to_army(&self, state: &GameState, at: Pos) -> Option<i32> {
        let beside = DIRECTIONS.iter().map(|&(dr, dc)| Pos { row: at.row + dr, col: at.col + dc, ..at });
        beside.filter_map(|from| self.with_last_step(state, from, at)).min()
    }

    /// The nearest free tile beside this one and the movement points to come there: to meet an
    /// own army.
    pub fn beside(&self, at: Pos) -> Option<(i32, Pos)> {
        let tiles = DIRECTIONS.iter().map(|&(dr, dc)| Pos { row: at.row + dr, col: at.col + dc, ..at });
        let near = tiles.filter(|&tile| self.search.covers(tile)).filter_map(|tile| {
            Some((i32::try_from(self.search.best[self.search.index(tile)]).ok()?, tile))
        });
        near.min_by_key(|&(far, _)| far)
    }

    fn with_last_step(&self, state: &GameState, from: Pos, to: Pos) -> Option<i32> {
        if !self.search.covers(from) {
            return None;
        }
        let total = self.search.best[self.search.index(from)];
        let way_on = self.search.zone_at(from).filter(|_| total > 0);
        if way_on.is_some_and(|mark| step(from, mark.toward) != to) {
            return None;
        }
        let diagonal = from.row != to.row && from.col != to.col;
        let step = cost_for(&self.army, &self.costs, state.map.tile(from)?, state.map.tile(to)?, diagonal);
        i32::try_from(total).ok()?.checked_add(step)
    }
}

/// How far an army is from the doors of these objects, in movement points, if no zone stopped it.
/// Those it can't come to are left out. Somebody who stands at the door doesn't make it farther:
/// then the way up to them counts.
pub fn past_zones<'a>(
    state: &GameState,
    id: ArmyId,
    objects: impl Iterator<Item = &'a MapObject>,
    creatures: &[CreatureStats],
) -> Vec<(ObjectId, i32)> {
    let Some(army) = state.army(id) else { return Vec::new() };
    let ways = search(state, army, None, creatures, Knows::NoZones, true);
    let far = |object: &MapObject| {
        let outside = object.doors.iter().map(|d| d.outside);
        let near = outside.flat_map(|at| match state.army_at(at) {
            Some(_) => DIRECTIONS.iter().map(|&(dr, dc)| Pos { row: at.row + dr, col: at.col + dc, ..at }).collect(),
            None => vec![at],
        });
        let far = near.filter(|&at| ways.covers(at)).map(|at| ways.best[ways.index(at)]).min()?;
        Some((object.id, i32::try_from(far).ok()?))
    };
    objects.filter_map(far).collect()
}

/// What a search for ways has found, by tile.
struct Search {
    size: i32,
    /// The one level that was looked at; `None`: all of them.
    level: Option<u8>,
    /// The cost to each tile, `i64::MAX` where there is no way.
    best: Vec<i64>,
    came_from: Vec<Option<Pos>>,
    /// Tiles that are reached out of a passage, not from the tile beside them.
    through: HashMap<Pos, Shortcut>,
    /// Where the way to the target ends.
    reached: Option<Pos>,
    /// The zones it kept to, one for each level it looked at.
    zones: Vec<Zones>,
}

impl Search {
    /// Whether this tile was looked at.
    fn covers(&self, p: Pos) -> bool {
        let on_map = (0..self.size).contains(&p.row) && (0..self.size).contains(&p.col);
        on_map && self.level.is_none_or(|level| level == p.level) && self.index(p) < self.best.len()
    }

    fn index(&self, p: Pos) -> usize {
        // a single level is the first one in the lists
        let level = if self.level.is_some() { 0 } else { i32::from(p.level) };
        ((level * self.size + p.row) * self.size + p.col) as usize
    }

    fn zone_at(&self, p: Pos) -> Option<Mark> {
        self.zones.iter().find_map(|zones| zones.at(p))
    }

    fn zone_holder(&self, state: &GameState, p: Pos) -> Option<ArmyId> {
        self.zones.iter().find_map(|zones| zones.holder(state, p))
    }

    /// The way that was found to the target, up to the first passage.
    fn way_from(&self, start: Pos) -> Option<Way> {
        let mut at = self.reached?;
        let mut way = Way { path: vec![at], exit: None };
        loop {
            // what comes behind a passage is another walk
            if let Some(shortcut) = self.through.get(&at) {
                way = Way { path: vec![shortcut.inside], exit: Some(shortcut.exit) };
            }
            match self.came_from[self.index(at)] {
                Some(prev) if prev != start => {
                    way.path.push(prev);
                    at = prev;
                }
                _ => break,
            }
        }
        way.path.reverse();
        Some(way)
    }
}

/// Search from where the army stands until `to` is reached, or without it everywhere: on the
/// army's level, or if it may go through passages (`travels`) wherever they lead.
fn search(state: &GameState, army: &MapArmy, to: Option<Pos>, creatures: &[CreatureStats], knows: Knows, travels: bool) -> Search {
    let from = army.at;
    let sight = if let Knows::Sight(sight) = knows { Some(sight) } else { None };
    let known = |at: Pos| sight.is_none_or(|s| s.explored(at));
    // an ally's army is always seen
    let sees = |other: &MapArmy| {
        sight.is_none_or(|s| !hostile(state, army.owner, other.owner) || vision::notices(s, other.at, &other.army))
    };
    let army_at = |at: Pos| state.army_at(at).filter(|a| sees(a));
    let shortcuts = if travels { passages::shortcuts(state) } else { Vec::new() };
    // most maps need only one level
    let level = shortcuts.iter().all(|s| s.to.level == from.level).then_some(from.level);
    let levels = level.map_or(0..state.map.levels, |level| level..level + 1);
    let mut zones = Vec::new();
    if !matches!(knows, Knows::NoZones) {
        zones.extend(levels.clone().map(|level| {
            // as if the army stood there
            let walker = MapArmy { at: Pos { level, ..from }, ..army.clone() };
            Zones::around(state, &walker, creatures, sees)
        }));
    }
    // Doors in the way are walked around: only the target is entered.
    // An army standing on the object (some maps have them) is met first.
    let target = to.filter(|&to| army_at(to).is_none()).and_then(|to| enterable_at(state, to)).map_or(&[][..], |o| &o.doors);
    let all_doors: HashSet<(Pos, Pos)> =
        state.objects.iter().flat_map(|o| &o.doors).map(|d| (d.outside, d.inside)).collect();
    let costs = army_costs(&army.army, creatures);
    let size = state.map.size;
    let n = (size * size) as usize * levels.len();
    let mut found = Search { size, level, best: vec![i64::MAX; n], came_from: vec![None; n], through: HashMap::new(), reached: None, zones };
    // the heap gives the smallest total first; the tile position breaks ties so the
    // result doesn't depend on how the heap orders equal entries
    let mut queue = BinaryHeap::new();
    let start = found.index(from);
    found.best[start] = 0;
    queue.push(Reverse((0_i64, from.level, from.row, from.col)));
    while let Some(Reverse((total, level, row, col))) = queue.pop() {
        let here = Pos { level, row, col };
        if total > found.best[found.index(here)] {
            continue; // an outdated entry: a cheaper way here was found meanwhile
        }
        let arrived = if target.is_empty() { Some(here) == to } else { target.iter().any(|d| d.inside == here) };
        if arrived {
            found.reached = Some(here);
            break;
        }
        // nobody walks through an army: an enemy tile can only be the last step
        if here != from && army_at(here).is_some() {
            continue;
        }
        let tile = state.map.tile(here).expect("only tiles on the map are queued");
        // out of a zone only the way to its army goes on
        let held = found.zone_at(here).filter(|_| here != from || sight.is_some());
        for dir in 0..DIRECTIONS.len() {
            let next = step(here, dir);
            if held.is_some_and(|mark| mark.toward != dir) || !known(next) {
                continue;
            }
            let door = all_doors.contains(&(here, next)) && army_at(next).is_none();
            let entering = if door {
                target.contains(&Door { outside: here, inside: next }) && door_is_near(state, army, here, next)
            } else {
                match obstacle_between(state, army, here, next) {
                    Obstacle::None => true,
                    // afterwards the army goes on another day, and perhaps another way
                    Obstacle::Ship | Obstacle::Shore => Some(next) == to,
                    Obstacle::Enemy(_) => Some(next) == to || army_at(next).is_none(),
                    Obstacle::Impassable | Obstacle::Friend(_) => false,
                }
            };
            let Some(next_tile) = state.map.tile(next) else { continue };
            let total = total + cost_for(army, &costs, tile, next_tile, dir % 2 == 1) as i64;
            // The step into a passage is paid like any other, the rest of the way is free.
            let passages = if door && door_is_near(state, army, here, next) { &shortcuts[..] } else { &[] };
            let passing = passages.iter().filter(|s| s.outside == here && s.inside == next);
            let ways = entering.then_some((next, None)).into_iter().chain(passing.map(|s| (s.to, Some(*s))));
            for (to, shortcut) in ways {
                let index = found.index(to);
                if total >= found.best[index] {
                    continue;
                }
                found.best[index] = total;
                found.came_from[index] = Some(here);
                match shortcut {
                    Some(shortcut) => found.through.insert(to, shortcut),
                    None => found.through.remove(&to),
                };
                queue.push(Reverse((total, to.level, to.row, to.col)));
            }
        }
    }
    found
}

/// What happened on a walk, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum MoveEvent {
    /// The army stepped onto `to`, paying `cost` points.
    Stepped { to: Pos, cost: i32 },
    /// The army stopped before `at` because it has no movement left.
    OutOfMovement { at: Pos },
    /// The next tile can't be entered (the map changed since the path was found).
    Blocked { at: Pos },
    /// The army stopped before `at`: there it would come into the zone of an enemy that it
    /// hadn't seen and notices now.
    Noticed { enemy: ArmyId, at: Pos },
    /// The army stopped before `at`: it is in the zone of this enemy and can only walk on
    /// towards it.
    Held { enemy: ArmyId, at: Pos },
    /// The next tile holds an army that isn't ours: the walk ends and a battle should
    /// follow. The army has paid for the step, but stays where it is, also when it wins.
    Attack { defender: ArmyId },
    /// The army came through a door of the object, which nobody hostile guards: it stays
    /// outside, though it has paid for the step, and the visit follows
    /// ([`crate::objects::visit`]).
    Entered { object: ObjectId },
    /// The army is on the ship that lay at `at`, and usually too tired to sail today
    /// ([`ships::board`]). The walk ends.
    Boarded { at: Pos, cost: i32 },
    /// The army has gone ashore at `at`, and its ship stays where it was. The walk ends.
    Landed { at: Pos, cost: i32 },
    /// The army, at sea itself, has made the empty ship at `at` its player's. It paid for the
    /// step, but stays where it is.
    ShipTaken { at: Pos },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveError {
    NoSuchArmy(ArmyId),
    /// Two tiles of the path (or the start and the first) don't touch.
    NotAdjacent { from: Pos, to: Pos },
}

/// Every tile of a path has to touch the one before it.
fn check_path(start: Pos, path: &[Pos]) -> Result<(), MoveError> {
    let mut from = start;
    for &to in path {
        let far = (to.row - from.row).abs().max((to.col - from.col).abs());
        if to.level != from.level || far != 1 {
            return Err(MoveError::NotAdjacent { from, to });
        }
        from = to;
    }
    Ok(())
}

/// Walk army `id` along `path` as far as its movement goes.
///
/// A step is made only if it costs no more than the movement left, and attacking an
/// army on the next tile needs the same: with 50 points left a step of 100 is not made,
/// and with nothing left there is no attack (`decomp/movement.md`, "Ходьба"). This is
/// the rule for players' (and the AI's) armies. The walk ends early at an enemy
/// army ([`MoveEvent::Attack`]), at something in the way, or when movement runs out; the
/// steps made until then count. An error means the path makes no sense, and then the army
/// hasn't moved at all.
///
/// Zones of enemies stop it as well (`1438f0`). Those its team sees let it only walk on to
/// the enemy. One that isn't seen, but would be noticed from near, is noticed before its zone
/// is entered. Those who hide too well for that aren't: neutral ones of them, and players'
/// armies hiding just a level too well, stop the army on the first tile of the zone.
///
/// The walk may leave the army in a zone: see [`who_attacks`].
pub fn move_army(state: &mut GameState, id: ArmyId, path: &[Pos], creatures: &[CreatureStats]) -> Result<Vec<MoveEvent>, MoveError> {
    walk(state, id, path, creatures, true)
}

/// The same, but no zone stops the army: so walk the neutral ones in their turn
/// ([`crate::neutral_turn`]). They pay for their steps like everybody.
pub fn move_past_zones(state: &mut GameState, id: ArmyId, path: &[Pos], creatures: &[CreatureStats]) -> Result<Vec<MoveEvent>, MoveError> {
    walk(state, id, path, creatures, false)
}

fn walk(
    state: &mut GameState,
    id: ArmyId,
    path: &[Pos],
    creatures: &[CreatureStats],
    heeds_zones: bool,
) -> Result<Vec<MoveEvent>, MoveError> {
    let mut events = Vec::new();
    let army = state.army(id).ok_or(MoveError::NoSuchArmy(id))?;
    check_path(army.at, path)?;
    let costs = army_costs(&army.army, creatures);
    // As in the game, what is seen at the start counts for the whole walk.
    let zones = Zones::around(state, army, creatures, |_| heeds_zones);
    let seen_zones = Zones::around(state, army, creatures, |other| heeds_zones && sees(state, army, other));
    let scouting = vision::army_scouting(&army.army, creatures);
    let held = held_at(state, path, &zones, &seen_zones);
    let mut last_step = false;
    for (i, &next) in path.iter().enumerate() {
        if last_step {
            break;
        }
        let real = zones.at(next).filter(|mark| mark.distance > 0);
        let unseen = real.filter(|_| real != seen_zones.at(next)).and_then(|_| zones.holder(state, next));
        if let Some(enemy) = unseen.and_then(|e| state.army(e)) {
            let hides_better = vision::army_stealth(&enemy.army) - scouting;
            if hides_better <= 0 {
                events.push(MoveEvent::Noticed { enemy: enemy.id, at: next });
                break;
            }
            last_step = hides_better == 1 || enemy.owner.is_none();
        }
        if let Some((_, enemy)) = held.filter(|&(at, _)| at == i) {
            events.push(MoveEvent::Held { enemy, at: next });
            break;
        }
        let army = state.army(id).ok_or(MoveError::NoSuchArmy(id))?;
        let here = army.at;
        let (dr, dc) = (next.row - here.row, next.col - here.col);
        let door = state.door_between(here, next).map(|o| o.id).filter(|_| state.army_at(next).is_none());
        let what = match door {
            Some(_) if !door_is_near(state, army, here, next) => Obstacle::Impassable,
            Some(object) => hostile_garrison(state, object, army.owner).map_or(Obstacle::None, Obstacle::Enemy),
            None => obstacle_between(state, army, here, next),
        };
        if matches!(what, Obstacle::Impassable | Obstacle::Friend(_)) {
            events.push(MoveEvent::Blocked { at: next });
            break;
        }
        // The original checks the points before the step or the attack: the step (or
        // the attack) happens only if its cost fits into what is left.
        let from_tile = state.map.tile(here).copied().unwrap_or(Tile::EMPTY);
        let to_tile = state.map.tile(next).copied().unwrap_or(Tile::EMPTY);
        let cost = cost_for(army, &costs, &from_tile, &to_tile, dr != 0 && dc != 0);
        if cost > movement_left(army, creatures) {
            events.push(MoveEvent::OutOfMovement { at: next });
            break;
        }
        // An attack and a visit cost as much as the step there would, though the army doesn't
        // make it (`144bf0`).
        let army = state.army_mut(id).expect("looked up above");
        spend_movement(army, creatures, cost);
        if let Obstacle::Enemy(defender) = what {
            events.push(MoveEvent::Attack { defender });
            break;
        }
        if let Some(object) = door {
            events.push(MoveEvent::Entered { object });
            break;
        }
        match what {
            Obstacle::Ship if army.ship.is_some() => {
                let owner = army.owner;
                if let Some(ship) = state.ships.iter_mut().find(|s| s.at == next) {
                    ship.owner = owner;
                }
                events.push(MoveEvent::ShipTaken { at: next });
                break;
            }
            Obstacle::Ship => {
                ships::board(state, id, next);
                vision::pass_by(state, id, next);
                events.push(MoveEvent::Boarded { at: next, cost });
                break;
            }
            Obstacle::Shore => {
                ships::land(state, id, next);
                vision::pass_by(state, id, next);
                events.push(MoveEvent::Landed { at: next, cost });
                break;
            }
            _ => {}
        }
        army.at = next;
        vision::pass_by(state, id, next);
        events.push(MoveEvent::Stepped { to: next, cost });
    }
    vision::refresh(state, creatures);
    Ok(events)
}

/// How many steps of `path` army `id` can make today as far as its team knows: what
/// [`move_army`] would do if nobody unseen was on the way. An attack or a door at the end counts
/// as a step, as there. Besides the movement left only the zones of enemies that the team sees
/// are looked at, so the answer tells nothing about others.
pub fn steps_today(state: &GameState, id: ArmyId, path: &[Pos], creatures: &[CreatureStats]) -> usize {
    let Some(army) = state.army(id) else { return 0 };
    let costs = army_costs(&army.army, creatures);
    let tile = |at: Pos| state.map.tile(at).copied().unwrap_or(Tile::EMPTY);
    // a copy walks: each member counts its movement in its own units and rounds it, so adding
    // up the costs and comparing once could differ by a point
    let mut walker = army.clone();
    let zones = Zones::around(state, army, creatures, |other| sees(state, army, other));
    let free = held_at(state, path, &zones, &zones).map_or(path.len(), |(at, _)| at);
    for (i, &next) in path[..free].iter().enumerate() {
        let diagonal = next.row != walker.at.row && next.col != walker.at.col;
        let cost = cost_for(&walker, &costs, &tile(walker.at), &tile(next), diagonal);
        if cost > movement_left(&walker, creatures) {
            return i;
        }
        spend_movement(&mut walker, creatures, cost);
        walker.at = next;
    }
    free
}

/// Where on a path the zone of an enemy stops the walk, and which enemy: once inside the zone
/// each step has to be the one that leads to it.
fn held_at(state: &GameState, path: &[Pos], zones: &Zones, seen_zones: &Zones) -> Option<(usize, ArmyId)> {
    // the enemy, where it stands, and the only tile to go on to
    let mut held: Option<(ArmyId, Pos, Pos)> = None;
    for (i, &at) in path.iter().enumerate() {
        let way_on = zones.at(at).map_or(at, |mark| step(at, mark.toward));
        match &mut held {
            Some((enemy, stands, next)) if at != *next && at != *stands => return Some((i, *enemy)),
            Some((_, _, next)) => *next = way_on,
            None if seen_zones.at(at).is_some() => {
                let enemy = zones.holder(state, at).and_then(|id| state.army(id));
                held = enemy.map(|enemy| (enemy.id, enemy.at, way_on));
            }
            None => {}
        }
    }
    None
}

/// What a person means by a click on `at`: right beside an enemy that is that enemy, since the
/// army couldn't stand there in peace (`f7130`). Without `sight` everything is seen.
pub fn target_meant(state: &GameState, id: ArmyId, at: Pos, creatures: &[CreatureStats], sight: Option<&Sight>) -> Pos {
    let seen = |other: &MapArmy| sight.is_none_or(|s| vision::notices(s, other.at, &other.army));
    let Some(army) = state.army(id).filter(|_| state.map.tile(at).is_some_and(Tile::is_walkable)) else { return at };
    if state.army_at(at).is_some_and(|a| a.id == id || seen(a)) || enterable_at(state, at).is_some() {
        return at;
    }
    let beside = Zones::around(state, army, creatures, seen).at(at).map(|mark| step(at, mark.toward));
    beside.filter(|&next| state.army_at(next).is_some_and(|a| seen(a) && hostile(state, army.owner, a.owner))).unwrap_or(at)
}

/// Whether the team of an army sees another one. Without any fog kept, everybody sees all.
fn sees(state: &GameState, army: &MapArmy, other: &MapArmy) -> bool {
    let sight = state.team_of(army.owner).and_then(|team| state.sight.get(&team));
    sight.is_none_or(|sight| vision::notices(sight, other.at, &other.army))
}

/// Who attacks this army where it stands: the enemy in whose zone it has ended its walk
/// (`f85e0`). Neutral armies always attack, those of players only if the army sees them
/// (`1260f0`).
///
/// In the battle the army that came is the attacker and the enemy the defender, though it was the
/// enemy who wanted it (`1473e0`).
///
/// This only looks; [`crate::zone_attack::come`] brings the enemy.
pub fn who_attacks(state: &GameState, id: ArmyId, creatures: &[CreatureStats]) -> Option<ArmyId> {
    let army = state.army(id).filter(|a| a.garrison_of.is_none() && living(&a.army).next().is_some())?;
    let zones = Zones::around(state, army, creatures, |_| true);
    let enemy = state.army(zones.holder(state, army.at)?)?;
    if enemy.owner.is_some() && !sees(state, army, enemy) {
        return None;
    }
    // It comes on foot, however far, and no zone stops it.
    let path = path_between(state, enemy.id, army.at, creatures, Knows::NoZones);
    path.map(|_| enemy.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::army::{Hero, Stack};
    use h4_state::map::{terrain, AdventureMap};

    /// A creature with the given Move and town type, the rest doesn't matter here.
    fn creature(movement: i32, alignment: usize) -> CreatureStats {
        CreatureStats {
            keyword: String::new(),
            name: String::new(),
            level: 1,
            hit_points: 10,
            damage_low: 1,
            damage_high: 2,
            attack: 5,
            defense: 5,
            speed: 5,
            movement,
            shots: 0,
            spell_points: 0,
            spell_power: 0,
            weekly_growth: 10,
            alignment,
            experience: 5,
        }
    }

    fn hero() -> Slot {
        Slot::Hero(Hero::new(0, true))
    }

    const SWAMP: u8 = 3;
    const SNOW: u8 = 5;

    #[test]
    fn native_terrain_halves_the_penalty() {
        let academy = creature(20, 1); // native to snow
        let haven = creature(20, 0);
        assert_eq!(creature_move_cost(&academy, SNOW), 125);
        assert_eq!(creature_move_cost(&haven, SNOW), 175);
        // grass costs 100 anyway: being native doesn't make it cheaper
        assert_eq!(creature_move_cost(&haven, 1), 100);
    }

    #[test]
    fn slowest_creature_sets_the_army_cost() {
        let stats = vec![creature(20, 1), creature(20, 0)];
        let army = Army::of(&[Stack { creature: 0, count: 3 }, Stack { creature: 1, count: 3 }]);
        assert_eq!(army_move_cost(&army, &stats, SNOW), 175);
        let natives = Army::of(&[Stack { creature: 0, count: 3 }]);
        assert_eq!(army_move_cost(&natives, &stats, SNOW), 125);
        // a lone hero pays the plain terrain cost
        let mut alone = Army::default();
        alone.slots[0] = Some(hero());
        assert_eq!(army_move_cost(&alone, &stats, SWAMP), 200);
    }

    #[test]
    fn steps() {
        let costs = [100; TERRAIN_TYPES];
        let grass = Tile::EMPTY;
        let gravel = Tile { road: 1, ..Tile::EMPTY };
        let dirt_road = Tile { road: 2, ..Tile::EMPTY };
        assert_eq!(step_cost(&costs, &grass, &grass, false), 100);
        assert_eq!(step_cost(&costs, &grass, &grass, true), 150);
        // a road counts only if the step starts on one too
        assert_eq!(step_cost(&costs, &grass, &gravel, false), 100);
        assert_eq!(step_cost(&costs, &gravel, &gravel, false), 75);
        assert_eq!(step_cost(&costs, &gravel, &gravel, true), 112);
        assert_eq!(step_cost(&costs, &gravel, &dirt_road, false), 100);
        assert_eq!(step_cost(&costs, &grass, &Tile { bridge: true, ..Tile::EMPTY }, false), 75);
    }

    /// A river across the map: only a bridge, or land that reaches across it, lets an army
    /// over. Lava and ice are ground like any other.
    #[test]
    fn a_river_is_crossed_where_it_can_be() {
        let stats = vec![creature(27, 3)];
        let across = |change: &dyn Fn(&mut Tile)| {
            let (mut g, id) = game_with(Army::of(&[Stack { creature: 0, count: 5 }]));
            refresh_movement(g.army_mut(id).unwrap(), &stats);
            for row in 0..10 {
                g.map.tile_mut(Pos { level: 0, row, col: 7 }).unwrap().terrain = terrain::RIVER;
            }
            let crossing = Pos { level: 0, row: 5, col: 7 };
            change(g.map.tile_mut(crossing).unwrap());
            let path = find_path(&g, id, Pos { level: 0, row: 5, col: 9 }, &stats);
            // a path made up by somebody doesn't lead over it either
            let steps = [Pos { col: 6, ..crossing }, crossing];
            let walked = move_army(&mut g, id, &steps, &stats).unwrap();
            assert_eq!(path.is_none(), walked.last() == Some(&MoveEvent::Blocked { at: crossing }), "{walked:?}");
            path.map(|p| p.len())
        };
        assert_eq!(across(&|_| {}), None);
        assert_eq!(across(&|t| t.road = 1), None);
        assert_eq!(across(&|t| t.bridge = true), Some(4));
        assert_eq!(across(&|t| t.dry = true), Some(4));
        assert_eq!(across(&|t| t.terrain = 10), Some(4), "lava");
        assert_eq!(across(&|t| t.terrain = 11), Some(4), "ice");
    }

    /// Whoever gets into a river without a ship can get out.
    #[test]
    fn an_army_in_the_river_can_leave_it() {
        let stats = vec![creature(27, 3)];
        let (mut g, id) = game_with(Army::of(&[Stack { creature: 0, count: 5 }]));
        g.map.tile_mut(Pos { level: 0, row: 5, col: 5 }).unwrap().terrain = terrain::RIVER;
        assert!(find_path(&g, id, Pos { level: 0, row: 5, col: 8 }, &stats).is_some());
    }

    #[test]
    fn raw_movement_of_creatures_and_heroes() {
        let stats = vec![creature(27, 3), creature(80, 3)];
        let bandits = Slot::Creatures(Stack { creature: 0, count: 1 });
        // 2700 * 11 / 25 + 1200
        assert_eq!(raw_movement(&bandits, &stats), 2388);
        // capped
        assert_eq!(raw_movement(&Slot::Creatures(Stack { creature: 1, count: 1 }), &stats), 3000);
        assert_eq!(raw_movement(&hero(), &stats), 2256);
    }

    /// A 10×10 grass map with one army of the given stacks at (5, 5).
    fn game_with(army: Army) -> (GameState, ArmyId) {
        let mut g = GameState::new(AdventureMap::new(10, 1), Vec::new());
        let id = g.add_army(Some(0), Pos { level: 0, row: 5, col: 5 }, army);
        (g, id)
    }

    #[test]
    fn slowest_member_limits_the_army() {
        let stats = vec![creature(27, 3), creature(10, 3)];
        let mut army = Army::of(&[Stack { creature: 0, count: 5 }, Stack { creature: 1, count: 5 }]);
        army.slots[3] = Some(hero());
        let (mut g, id) = game_with(army);
        assert_eq!(max_movement(g.army(id).unwrap(), &stats), 1640); // 1000 * 11 / 25 + 1200
        refresh_movement(g.army_mut(id).unwrap(), &stats);
        assert_eq!(movement_left(g.army(id).unwrap(), &stats), 1640);
        spend_movement(g.army_mut(id).unwrap(), &stats, 150);
        assert_eq!(movement_left(g.army(id).unwrap(), &stats), 1490);
        spend_movement(g.army_mut(id).unwrap(), &stats, 5000);
        assert_eq!(movement_left(g.army(id).unwrap(), &stats), 0);
    }

    #[test]
    fn a_step_needs_its_full_cost() {
        let stats = vec![creature(0, 3)]; // raw movement 1200
        let (mut g, id) = game_with(Army::of(&[Stack { creature: 0, count: 1 }]));
        refresh_movement(g.army_mut(id).unwrap(), &stats);
        // back and forth between two grass tiles, 100 a step: exactly 12 steps fit
        let back_and_forth: Vec<Pos> =
            (0..20).map(|i| Pos { level: 0, row: 5, col: if i % 2 == 0 { 6 } else { 5 } }).collect();
        let events = move_army(&mut g, id, &back_and_forth, &stats).unwrap();
        let walked = events.iter().filter(|e| matches!(e, MoveEvent::Stepped { .. })).count();
        assert_eq!(walked, 12);
        assert!(matches!(events.last(), Some(MoveEvent::OutOfMovement { .. })));
        assert_eq!(movement_left(g.army(id).unwrap(), &stats), 0);

        // with 150 left a step of 100 is made, the next one isn't: 50 stay unused
        refresh_movement(g.army_mut(id).unwrap(), &stats);
        spend_movement(g.army_mut(id).unwrap(), &stats, 1050);
        let here = g.army(id).unwrap().at;
        let two = [Pos { col: here.col + 1, ..here }, Pos { col: here.col + 2, ..here }];
        let events = move_army(&mut g, id, &two, &stats).unwrap();
        assert_eq!(events, [MoveEvent::Stepped { to: two[0], cost: 100 }, MoveEvent::OutOfMovement { at: two[1] }]);
        assert_eq!(movement_left(g.army(id).unwrap(), &stats), 50);
    }

    /// What is promised for today is what the walk does, whatever is left and whoever walks.
    #[test]
    fn steps_today_are_the_steps_made() {
        let stats = vec![creature(0, 3), creature(27, 1)];
        let mut slow = Army::of(&[Stack { creature: 0, count: 1 }]);
        slow.slots[3] = Some(hero());
        // with grand master Pathfinding movement is counted in units of a point and a half
        let mut guide = Hero::new(0, true);
        guide.skills.insert(skill::PATHFINDING, 4);
        let mut guided = Army::of(&[Stack { creature: 1, count: 1 }]);
        guided.slots[0] = Some(Slot::Hero(guide));
        for army in [slow, guided] {
            let (mut g, id) = game_with(army);
            // ground of all kinds, a road across it
            for row in 0..10 {
                for col in 0..10 {
                    let tile = g.map.tile_mut(Pos { level: 0, row, col }).unwrap();
                    tile.terrain = [1, SWAMP, SNOW, 2, 6][((row * 3 + col) % 5) as usize];
                    tile.road = u8::from(row == 5);
                }
            }
            let start = g.army(id).unwrap().at;
            // around the start again and again, with straight and diagonal steps
            let around = [(5, 6), (6, 7), (7, 6), (7, 5), (6, 4), (5, 4), (4, 5), (5, 5)];
            let path: Vec<Pos> = around.iter().cycle().take(80).map(|&(row, col)| Pos { level: 0, row, col }).collect();
            for spent in (0..3000).step_by(37) {
                let mut game = g.clone();
                refresh_movement(game.army_mut(id).unwrap(), &stats);
                spend_movement(game.army_mut(id).unwrap(), &stats, spent);
                let promised = steps_today(&game, id, &path, &stats);
                assert!(promised < path.len());
                assert_eq!(game.army(id).unwrap().at, start);
                let events = move_army(&mut game, id, &path, &stats).unwrap();
                let made = events.iter().filter(|e| matches!(e, MoveEvent::Stepped { .. })).count();
                assert_eq!(promised, made, "{spent} spent");
            }
        }
    }

    #[test]
    fn a_broken_path_moves_nobody() {
        let stats = vec![creature(0, 3)];
        let (mut g, id) = game_with(Army::of(&[Stack { creature: 0, count: 1 }]));
        refresh_movement(g.army_mut(id).unwrap(), &stats);
        let before = g.clone();
        let here = g.army(id).unwrap().at;
        let (next, far) = (Pos { col: here.col + 1, ..here }, Pos { col: here.col + 4, ..here });
        // the first step is fine, the second isn't
        assert_eq!(move_army(&mut g, id, &[next, far], &stats), Err(MoveError::NotAdjacent { from: next, to: far }));
        assert_eq!(move_army(&mut g, id, &[here], &stats), Err(MoveError::NotAdjacent { from: here, to: here }));
        assert_eq!(g, before);
    }

    #[test]
    fn attacking_needs_movement_too() {
        let stats = vec![creature(0, 3)]; // raw movement 1200
        let (mut g, id) = game_with(Army::of(&[Stack { creature: 0, count: 1 }]));
        let next = Pos { level: 0, row: 5, col: 6 };
        let monster = g.add_army(None, next, Army::of(&[Stack { creature: 0, count: 9 }]));

        // nothing left: no attack (the issue #79 case)
        assert_eq!(steps_today(&g, id, &[next], &stats), 0);
        let events = move_army(&mut g, id, &[next], &stats).unwrap();
        assert_eq!(events, [MoveEvent::OutOfMovement { at: next }]);

        // less than the step costs: still no attack
        refresh_movement(g.army_mut(id).unwrap(), &stats);
        spend_movement(g.army_mut(id).unwrap(), &stats, 1150);
        let events = move_army(&mut g, id, &[next], &stats).unwrap();
        assert_eq!(events, [MoveEvent::OutOfMovement { at: next }]);

        // exactly the cost of the step: the attack happens, and the army stays put
        refresh_movement(g.army_mut(id).unwrap(), &stats);
        spend_movement(g.army_mut(id).unwrap(), &stats, 1100);
        assert_eq!(steps_today(&g, id, &[next], &stats), 1);
        let events = move_army(&mut g, id, &[next], &stats).unwrap();
        assert_eq!(events, [MoveEvent::Attack { defender: monster }]);
        assert_eq!(g.army(id).unwrap().at, Pos { level: 0, row: 5, col: 5 });
    }

    #[test]
    fn paths_go_around_objects_and_end_on_enemies() {
        let stats = vec![creature(20, 3)];
        let (mut g, id) = game_with(Army::of(&[Stack { creature: 0, count: 1 }]));
        // a wall in column 6, rows 3..=7
        for row in 3..=7 {
            g.map.tile_mut(Pos { level: 0, row, col: 6 }).unwrap().blocked = true;
        }
        let to = Pos { level: 0, row: 5, col: 7 };
        let path = find_path(&g, id, to, &stats).unwrap();
        assert_eq!(path.last(), Some(&to));
        assert!(path.iter().all(|p| p.col != 6 || !(3..=7).contains(&p.row)));

        // a monster on the target: the path ends there, the walk stops in front of it
        let monster = g.add_army(None, to, Army::of(&[Stack { creature: 0, count: 9 }]));
        let path = find_path(&g, id, to, &stats).unwrap();
        assert_eq!(path.last(), Some(&to));
        refresh_movement(g.army_mut(id).unwrap(), &stats);
        let events = move_army(&mut g, id, &path, &stats).unwrap();
        assert_eq!(events.last(), Some(&MoveEvent::Attack { defender: monster }));
        assert_ne!(g.army(id).unwrap().at, to);
        // nobody walks through it, nor past it: its zone reaches to the edge of the map
        assert_eq!(find_path(&g, id, Pos { level: 0, row: 5, col: 9 }, &stats), None);
    }
}
