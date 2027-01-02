//! The turn of the armies that belong to nobody: after the last player's turn and before the
//! new day (`decomp/neutral_turn.md`, read in the exe: `80a90`).
//!
//! One after another, in the order of the map's list, they look around as far as half of their
//! movement brings them:
//! - **Guards** ([`Errand::Guard`], what the map says nothing else about) attack whoever of the
//!   players is near their place and not twice as strong as they are, and then go back.
//! - **Wanderers** walk a little way, usually on in the same direction, and attack whom they meet.
//!
//! A battle is for the caller to fight, so [`NeutralTurn::next`] gives one walk at a time:
//!
//! ```text
//! let mut turn = NeutralTurn::begin(&state);
//! while let Some(walk) = turn.next(&mut state, &tables, &mut rng) {
//!     // the last event of the walk: fight or visit, as after `movement::move_army`;
//!     // then `zone_attack::come` as well, unless there were no events
//! }
//! turns::end_turn(&mut state, &tables, &mut rng);
//! ```
//!
//! It isn't part of the state: a game can't be saved before all of them have moved.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::f64::consts::PI;

use h4_state::army::{Army, ArmyId, Boost, Errand, MapArmy, Patrol, Slot};
use h4_state::map::ObjectId;
use h4_state::{GameState, Pos};

use crate::abilities;
use crate::battle::morale::{army_morale, ArmyMember};
use crate::equipment;
use crate::hero_stats::{skill, stats_of_hero};
use crate::heroes::BASE_CLASSES;
use crate::map_magic;
use crate::monster_zones::Zones;
use crate::movement::{self, living, step, MoveEvent, DIRECTIONS};
use crate::random::GlobalRandom;
use crate::tables::Tables;
use crate::vision::{army_scouting, army_stealth};

/// How many steps a guard goes from its place: its radius is 3, and the search allows one more.
const GUARD_STEPS: u32 = 4;
/// Wanderers look no farther than this many tiles, squared (`81315`).
const SIGHT_SQUARED: i32 = 36;
/// How far, as an angle, a wanderer may turn from its last direction: a bit less than a right
/// angle (`78b20`).
const TURN: f64 = PI * 0.49_f32 as f64;
/// Directions with this many tiles less than the best one aren't considered (`81956`).
const NEARLY_AS_WIDE: i32 = 5;
/// How often a wanderer that finds no way tries another direction.
const TRIES: usize = 3;

/// What one neutral army has just done. It has already moved in the state.
#[derive(Debug, Clone, PartialEq)]
pub struct NeutralWalk {
    pub army: ArmyId,
    /// As from [`movement::move_army`]. Empty if the army was put back to its place without a
    /// way there.
    pub events: Vec<MoveEvent>,
}

/// The turn under way.
#[derive(Debug, Clone)]
pub struct NeutralTurn {
    /// Those who have not moved yet.
    waiting: VecDeque<ArmyId>,
    /// What the last one has still to do.
    then: Option<Then>,
}

#[derive(Debug, Clone, Copy)]
enum Then {
    /// A guard goes back.
    GoHome(ArmyId),
    /// A wanderer has walked, and looks once more whether there is somebody to attack.
    LookAgain { army: ArmyId, movement: i32 },
}

impl NeutralTurn {
    /// Call it when the last player of the day has ended their turn
    /// ([`crate::turns::is_last_of_day`]).
    pub fn begin(state: &GameState) -> NeutralTurn {
        let neutral = state.armies.iter().filter(|a| a.owner.is_none() && a.garrison_of.is_none());
        NeutralTurn { waiting: neutral.map(|a| a.id).collect(), then: None }
    }

    /// The next walk of a neutral army, `None` when all are done or the game is over. Armies that
    /// stay where they are aren't mentioned.
    pub fn next(&mut self, state: &mut GameState, tables: &Tables, rng: &mut GlobalRandom) -> Option<NeutralWalk> {
        loop {
            if state.standing.is_over() {
                return None;
            }
            // whoever has fallen in a battle since is not there any more
            let walk = match self.then.take() {
                Some(Then::GoHome(id)) => go_home(state, id, tables),
                Some(Then::LookAgain { army, movement }) => attack_once_more(state, army, movement, tables, rng),
                None => {
                    let id = self.waiting.pop_front()?;
                    self.set_out(state, id, tables, rng)
                }
            };
            if walk.is_some() {
                return walk;
            }
        }
    }

    fn set_out(&mut self, state: &mut GameState, id: ArmyId, tables: &Tables, rng: &mut GlobalRandom) -> Option<NeutralWalk> {
        map_magic::wade(state.army_mut(id)?, &tables.creatures);
        let army = state.army(id)?;
        let patrol = patrol_of(state, army);
        // it wants to come back, or to go on from there
        let movement = movement::movement_left(army, &tables.creatures) / 2;
        match patrol.errand {
            Errand::Guard if state.guards_stay => None,
            Errand::Guard => {
                let way = guards_target(state, army, movement, tables)?;
                self.then = Some(Then::GoHome(id));
                walk(state, id, &way, tables)
            }
            Errand::Wander { radius } => {
                let (way, strolls) = wander(state, id, patrol, radius, movement, tables, rng)?;
                if strolls {
                    self.then = Some(Then::LookAgain { army: id, movement });
                }
                walk(state, id, &way, tables)
            }
        }
    }
}

fn patrol_of(state: &GameState, army: &MapArmy) -> Patrol {
    state.patrols.get(&army.id).copied().unwrap_or(Patrol::at(army.at))
}

fn walk(state: &mut GameState, army: ArmyId, way: &[Pos], tables: &Tables) -> Option<NeutralWalk> {
    match movement::move_past_zones(state, army, way, &tables.creatures) {
        Ok(events) => Some(NeutralWalk { army, events }),
        // the way was just found for this army, so this would be a bug here
        Err(e) => {
            log::error!("a neutral army can't walk: {e:?}");
            None
        }
    }
}

/// A guard is at its place again, whatever it takes: if it can't walk there, it is put there
/// (`f9cc0`).
fn go_home(state: &mut GameState, id: ArmyId, tables: &Tables) -> Option<NeutralWalk> {
    let army = state.army(id)?;
    let home = patrol_of(state, army).home;
    // two armies on one tile can't be; the game doesn't seem to ask
    if army.at == home || state.army_at(home).is_some() {
        return None;
    }
    let way = movement::way_past_zones(state, id, home, &tables.creatures).unwrap_or_default();
    let done = walk(state, id, &way, tables);
    if let Some(army) = state.army_mut(id) {
        army.at = home;
    }
    done
}

/// Something a neutral army could come to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Met {
    Army(ArmyId),
    Object(ObjectId),
}

/// A tile that an army can come to.
struct Reached {
    at: Pos,
    cost: i32,
    steps: u32,
    /// Where it comes from, an index into the same list. `None` beside the start.
    from: Option<usize>,
    /// Who or what is there; the way ends with it.
    met: Option<Met>,
}

/// All tiles that `army` can come to, in the order in which the search first touches them. It
/// goes on from tiles that cost up to `movement`, so the last step may cost more. `allowed` tells
/// for a tile and the number of steps there whether the army goes so far.
///
/// The game's queue (`ff580`) takes equally far tiles in another order than ours: where the
/// order decides who is attacked or which tile a die means, the result may differ.
fn reach(state: &GameState, army: &MapArmy, movement: i32, tables: &Tables, allowed: impl Fn(Pos, u32) -> bool) -> Vec<Reached> {
    // Asking the state about every step would go through all objects and armies of the map
    // each time.
    let near = |at: Pos| at.level == army.at.level;
    let doors: HashMap<(Pos, Pos), ObjectId> =
        state.objects.iter().flat_map(|o| o.doors.iter().filter(|d| near(d.outside)).map(|d| ((d.outside, d.inside), o.id))).collect();
    let armies: HashMap<Pos, ArmyId> =
        state.armies.iter().filter(|a| near(a.at) && a.garrison_of.is_none()).map(|a| (a.at, a.id)).collect();
    let costs = movement::army_costs(&army.army, &tables.creatures);
    let mut found: Vec<Reached> = Vec::new();
    let mut index: HashMap<Pos, usize> = HashMap::new();
    let mut queue = BinaryHeap::from([Reverse((0, army.at.row, army.at.col))]);
    while let Some(Reverse((cost, row, col))) = queue.pop() {
        let here = Pos { row, col, ..army.at };
        let from = index.get(&here).copied();
        let steps = match from.map(|i| &found[i]) {
            Some(r) if r.cost < cost || r.met.is_some() => continue,
            Some(r) => r.steps,
            None => 0, // the start
        };
        if cost > movement {
            break; // so are all that are still queued
        }
        let Some(tile) = state.map.tile(here) else { continue };
        for dir in 0..DIRECTIONS.len() {
            let next = step(here, dir);
            if next == army.at || !allowed(next, steps + 1) {
                continue;
            }
            let Some(next_tile) = state.map.tile(next) else { continue };
            let met = match (armies.get(&next), doors.get(&(here, next))) {
                (None, Some(_)) if !movement::door_is_near(state, army, here, next) => continue,
                (None, Some(&object)) => Some(Met::Object(object)),
                (None, None) if !goes_over(state, army, here, next) => continue,
                // somebody on a ship can be attacked from the shore, and the other way round
                (Some(_), _) if movement::obstacle_between(state, army, here, next) == movement::Obstacle::Impassable => continue,
                (other, _) => other.map(|&id| Met::Army(id)),
            };
            let cost = cost + movement::cost_for(army, &costs, tile, next_tile, dir % 2 == 1);
            let reached = Reached { at: next, cost, steps: steps + 1, from, met };
            match index.get(&next) {
                Some(&i) if found[i].cost <= cost => continue,
                Some(&i) => found[i] = reached,
                None => {
                    index.insert(next, found.len());
                    found.push(reached);
                }
            }
            queue.push(Reverse((cost, next.row, next.col)));
        }
    }
    found
}

/// Whether a neutral army can walk or sail on over this step, where nobody stands. It neither
/// boards an empty ship nor goes ashore (`fee80`).
fn goes_over(state: &GameState, army: &MapArmy, here: Pos, next: Pos) -> bool {
    movement::obstacle_between(state, army, here, next) == movement::Obstacle::None
}

/// The tiles to step on to come to one of the reached.
fn way_to(found: &[Reached], target: usize) -> Vec<Pos> {
    let mut way: Vec<Pos> = std::iter::successors(Some(target), |&i| found[i].from).map(|i| found[i].at).collect();
    way.reverse();
    way
}

/// The zones of the armies that it could come to. They are a few tiles wide, so whoever stands
/// farther than this doesn't matter.
fn zones_near(state: &GameState, army: &MapArmy, tables: &Tables) -> Zones {
    const FAR: i32 = 20;
    Zones::around(state, army, &tables.creatures, |other| {
        (other.at.row - army.at.row).abs().max((other.at.col - army.at.col).abs()) <= FAR
    })
}

/// Whether a neutral army attacks what it could come to: armies of players that it sees, and
/// what belongs to a player if a living hero leads it. In both cases only if the others are worth
/// less than twice as much.
fn is_prey(state: &GameState, army: &MapArmy, met: Met, tables: &Tables) -> bool {
    let dares = |other: &Army| value(other, tables) < 2. * value(&army.army, tables);
    match met {
        Met::Army(id) => state.army(id).is_some_and(|other| {
            other.owner.is_some()
                && living(&other.army).next().is_some()
                && army_stealth(&other.army) <= army_scouting(&army.army, &tables.creatures)
                && dares(&other.army)
        }),
        Met::Object(id) => {
            let owned = state.object(id).is_some_and(|o| o.owner.is_some());
            let guards = state.garrison(id).filter(|g| living(&g.army).next().is_some());
            owned && equipment::finder(&army.army).is_some() && guards.is_none_or(|g| dares(&g.army))
        }
    }
}

/// The way of a guard to whom it attacks (`81f00`). Of several it is the last one the search
/// finds: the game goes on looking, so the farthest wins.
fn guards_target(state: &GameState, army: &MapArmy, movement: i32, tables: &Tables) -> Option<Vec<Pos>> {
    // Large maps have hundreds of guards, and hardly any has somebody near: don't search then.
    let near = |at: Pos| at.level == army.at.level && (at.row - army.at.row).abs().max((at.col - army.at.col).abs()) <= GUARD_STEPS as i32;
    let anybody = state.armies.iter().any(|a| a.owner.is_some() && near(a.at));
    if !anybody && !state.objects.iter().any(|o| o.owner.is_some() && o.doors.iter().any(|d| near(d.inside))) {
        return None;
    }
    let found = reach(state, army, movement, tables, |_, steps| steps <= GUARD_STEPS);
    let zones = zones_near(state, army, tables);
    let target = found.iter().rposition(|r| {
        r.met.is_some_and(|met| {
            // it doesn't go into a building that somebody's army stands before
            let safe = matches!(met, Met::Army(_)) || zones.at(r.at).is_none();
            safe && is_prey(state, army, met, tables)
        })
    });
    target.map(|target| way_to(&found, target))
}

/// Where a wanderer goes, as [`look_around`] finds it.
enum Way {
    /// Nowhere: there is no free tile in its direction.
    None,
    Stroll(Vec<Pos>),
    Attack(Vec<Pos>),
}

/// The way of a wanderer today, and whether it only strolls (`80cf0`). `None` if it stays.
fn wander(
    state: &mut GameState,
    id: ArmyId,
    mut patrol: Patrol,
    radius: Option<i32>,
    movement: i32,
    tables: &Tables,
    rng: &mut GlobalRandom,
) -> Option<(Vec<Pos>, bool)> {
    let army = state.army(id)?;
    let start = army.at;
    let mut way = Way::None;
    for _ in 0..TRIES {
        // every fourth time it doesn't care about its direction
        let anywhere = rng.next().is_multiple_of(4);
        let heading = patrol.heading.filter(|_| !anywhere);
        let seen = look_around(state, army, &patrol, radius, movement, Look { heading, anywhere, only_attack: false }, tables, rng);
        way = seen.0;
        match &way {
            Way::None if patrol.heading.is_none() => break,
            Way::None => patrol.heading = Some(seen.1),
            Way::Stroll(way) | Way::Attack(way) => {
                if anywhere {
                    patrol.heading = way.last().map(|&end| direction_to(start, end));
                } else if patrol.heading.is_none() {
                    patrol.heading = Some(seen.1);
                }
                break;
            }
        }
    }
    let (way, strolls) = match way {
        Way::None => (None, false),
        Way::Attack(way) => (Some(way), false),
        Way::Stroll(way) => {
            // sometimes it just stays, and forgets where it wanted to go
            let days = if radius.is_none() { 4 } else { 3 };
            if rng.next().is_multiple_of(days) {
                return None;
            }
            (Some(way), true)
        }
    };
    state.patrols.insert(id, patrol);
    way.map(|way| (way, strolls))
}

/// After a stroll: is there somebody now? It has walked, but looks as far as before.
fn attack_once_more(state: &mut GameState, id: ArmyId, movement: i32, tables: &Tables, rng: &mut GlobalRandom) -> Option<NeutralWalk> {
    let army = state.army(id)?;
    let patrol = patrol_of(state, army);
    let Errand::Wander { radius } = patrol.errand else { return None };
    let look = Look { heading: patrol.heading, anywhere: false, only_attack: true };
    match look_around(state, army, &patrol, radius, movement, look, tables, rng).0 {
        Way::Attack(way) => walk(state, id, &way, tables),
        Way::None | Way::Stroll(_) => None,
    }
}

/// What a wanderer looks for.
#[derive(Clone, Copy)]
struct Look {
    /// It strolls only about this way.
    heading: Option<usize>,
    /// It strolls to any tile. Without that and without a heading it chooses a direction first.
    anywhere: bool,
    only_attack: bool,
}

/// Look where to go from here (`810e0`): the nearest prey, else a tile by chance. Returns also
/// a direction with much room, for the next time.
#[allow(clippy::too_many_arguments)] // one place, called twice; a struct would only hide them
fn look_around(
    state: &GameState,
    army: &MapArmy,
    patrol: &Patrol,
    radius: Option<i32>,
    movement: i32,
    look: Look,
    tables: &Tables,
    rng: &mut GlobalRandom,
) -> (Way, usize) {
    let start = army.at;
    // The search keeps to a square around where the army stands now ...
    let square = |at: Pos| radius.is_none_or(|r| (at.row - start.row).abs() <= r + 1 && (at.col - start.col).abs() <= r + 1);
    // ... and what it goes to is within a circle around its place.
    let near_home = |at: Pos| radius.is_none_or(|r| distance_squared(at, patrol.home) <= r * r);
    let found = reach(state, army, movement, tables, |at, _| square(at));
    let zones = zones_near(state, army, tables);

    let mut room = [0; DIRECTIONS.len()];
    let mut prey: Option<usize> = None;
    // free tiles, each with its direction
    let mut free: Vec<(usize, usize)> = Vec::new();
    for (i, r) in found.iter().enumerate() {
        if prey.is_some_and(|best| found[best].cost < r.cost) || distance_squared(r.at, start) > SIGHT_SQUARED || !near_home(r.at) {
            continue;
        }
        let direction = direction_to(start, r.at);
        room[direction] += 1;
        match r.met {
            Some(met) if is_prey(state, army, met, tables) => prey = Some(i),
            Some(_) => {}
            None => {
                let ahead = look.heading.is_none_or(|heading| turn(start, r.at, heading) <= TURN);
                if !look.only_attack && prey.is_none() && zones.at(r.at).is_none() && ahead {
                    free.push((i, direction));
                }
            }
        }
    }
    let direction = widest(&room, rng);
    if let Some(prey) = prey {
        return (Way::Attack(way_to(&found, prey)), direction);
    }
    if look.heading.is_none() && !look.anywhere {
        free.retain(|&(_, d)| d == direction);
    }
    let way = match free[..] {
        [] => Way::None,
        [(only, _)] => Way::Stroll(way_to(&found, only)),
        _ => Way::Stroll(way_to(&found, free[rng.below(free.len())].0)),
    };
    (way, direction)
}

/// The direction with the most tiles, or by chance one of those with nearly as many.
///
/// As the game does it, with its mistake: if the first direction alone has the most, the largest
/// number is never noted and stays 0, and it chooses among those with hardly any tiles.
fn widest(room: &[i32; DIRECTIONS.len()], rng: &mut GlobalRandom) -> usize {
    let (mut best, mut most) = (0, 0);
    for (direction, &tiles) in room.iter().enumerate().skip(1) {
        if room[best] <= tiles {
            (best, most) = (direction, tiles);
        }
    }
    let nearly: Vec<usize> = (0..room.len()).filter(|&d| (most - room[d]).abs() < NEARLY_AS_WIDE).collect();
    match nearly[..] {
        [] => 0,
        [only] => only,
        _ => nearly[rng.below(nearly.len())],
    }
}

fn distance_squared(a: Pos, b: Pos) -> i32 {
    (a.row - b.row).pow(2) + (a.col - b.col).pow(2)
}

/// The angle under which one tile is seen from another, -π..=π.
fn angle(from: Pos, to: Pos) -> f64 {
    f64::from(to.col - from.col).atan2(f64::from(to.row - from.row))
}

/// The nearest of the eight [`DIRECTIONS`].
fn direction_to(from: Pos, to: Pos) -> usize {
    let eighths = (angle(from, to) + PI) / (2. * PI) * 8.;
    // exactly between two directions can't be: tiles have whole numbers
    (8 - eighths.round() as usize) % 8
}

/// How far a tile is off a direction, 0..=π.
fn turn(from: Pos, to: Pos, direction: usize) -> f64 {
    let ahead = PI - direction as f64 * PI / 4.;
    let off = (angle(from, to) - ahead).abs();
    if off > PI { 2. * PI - off } else { off }
}

/// What an army is worth to the game's computer (`241c90`): creatures their experience, a hero
/// the root of attack times defense, a bit more with luck, morale and skills of command.
///
/// Not complete: for a hero the game takes instead of its attack a number of its own (`+0xa0`
/// doubled) if that is larger. Nothing was found that sets it.
pub fn value(army: &Army, tables: &Tables) -> f32 {
    let members: Vec<ArmyMember> = living(army)
        .filter_map(|(_, slot)| match slot {
            Slot::Creatures(s) => tables.creatures.get(s.creature).map(|c| ArmyMember {
                alignment: c.alignment,
                count: s.count,
                undead: abilities::of_creature(s.creature).contains(&abilities::UNDEAD),
            }),
            Slot::Hero(h) => BASE_CLASSES.get(h.class).map(|c| ArmyMember { alignment: c.alignment, count: 1, undead: false }),
        })
        .collect();
    let commanded = 1. + command(army);
    // a tenth of 0.07 for each point (VA `0x97a7ac`), a tenth of 0.25 for luck (`0x97a7b0`)
    let spirit = |alignment: usize, bonus: i32| (army_morale(alignment, &members) + bonus).clamp(-10, 10) as f32 * 0.1 * 0.07;
    living(army)
        .map(|(i, slot)| {
            let (luck, morale) = (army.bonuses[i].sum(Boost::Luck), army.bonuses[i].sum(Boost::Morale));
            match slot {
                Slot::Creatures(s) => {
                    let Some(c) = tables.creatures.get(s.creature) else { return 0. };
                    let mut more = 1. + luck.clamp(-10, 10) as f32 * 0.1 * 0.25;
                    // without a bonus the game doesn't even look at the morale
                    if morale != 0 {
                        more += spirit(c.alignment, morale);
                    }
                    (c.experience * s.count) as f32 * more * commanded
                }
                Slot::Hero(hero) => {
                    let Ok(stats) = stats_of_hero(hero) else { return 0. };
                    let attack = (stats.damage_low + stats.damage_high) as f32 * stats.attack.melee.max(stats.attack.ranged);
                    let health = stats.hit_points as f32;
                    let defense = ((health * stats.defense.melee) as i32 + (health * stats.defense.ranged) as i32) / 2;
                    ((attack as i32 as f32) * defense as f32).sqrt() * (1. + spirit(stats.alignment, morale))
                }
            }
        })
        .sum()
}

/// What tactics and leadership of the best hero make the creatures better, as a share
/// (`1197c0`).
fn command(army: &Army) -> f32 {
    /// By mastery (VA `0x97a7b8`). The game reads one place too far, so a grandmaster is worse
    /// than a master.
    const SHARE: [f32; 5] = [0.4, 0.6, 0.8, 1., 0.3];
    let (mut tactics, mut defense, mut leader) = (None, None, None);
    for hero in army.heroes().filter(|h| !h.dead) {
        let has = |skill: u8| hero.skills.get(&skill).copied();
        defense = defense.max(has(skill::DEFENSE));
        // compared with the skill in defense instead of the last leader, another mistake
        if has(skill::LEADERSHIP) > defense {
            leader = has(skill::LEADERSHIP).map(|leadership| (leadership, has(skill::TACTICS)));
        }
        tactics = tactics.max(has(skill::TACTICS));
    }
    let share = |mastery: u8| SHARE[usize::from(mastery.min(4))];
    let by_tactics = tactics.map_or(0., |m| f32::from(m + 1) * 0.01 * share(m));
    // the share goes by the leader's tactics; without them it is the entry before the table
    let by_leader = leader.map_or(0., |(m, tactics)| f32::from(m + 1) * 0.1 * 0.07 * tactics.map_or(0.2, share));
    by_tactics + by_leader
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The directions of the game itself (`tools/testbench/neutral_turn.py`).
    #[test]
    fn as_in_the_exe() {
        let vectors = include_str!("../tests/neutral_turn_vectors.tsv");
        let start = Pos { level: 0, row: 20, col: 20 };
        let mut compared = 0;
        for line in vectors.lines().filter(|l| !l.starts_with('#')) {
            let (given, expected) = line.split_once(" -> ").unwrap();
            let (kind, given) = given.split_once(' ').unwrap();
            let given: Vec<i64> = given.split(' ').map(|n| n.parse().unwrap()).collect();
            let ours = if kind == "D" {
                let to = Pos { row: 20 + given[0] as i32, col: 20 + given[1] as i32, ..start };
                let ahead: String = (0..8).map(|heading| if turn(start, to, heading) <= TURN { '1' } else { '0' }).collect();
                format!("{} {ahead}", direction_to(start, to))
            } else {
                let mut rng = GlobalRandom::new(given[0] as u32);
                let room = std::array::from_fn(|i| given[i + 1] as i32);
                format!("{} {}", widest(&room, &mut rng), rng.state)
            };
            assert_eq!(ours, expected, "{line}");
            compared += 1;
        }
        assert_eq!(compared, 712);
    }
}
