//! What it is worth to the simple AI where the units stand: the part of it that chooses
//! where to push, teleport or lay quicksand. Ours, not the game's, like the rest of it.
//!
//! These spells take no lives, so trying them out shows no gain. They change how soon each
//! unit can strike. So that is what is counted here: a turn an enemy spends on walking is a
//! gain, a turn one of ours does is a loss, and a unit's turn is worth [`TURN_SHARE`] of
//! the unit.

use super::worth;
use crate::abilities;
use crate::battle::action::{movement_of, place_is_free, teleport_paths, turns_to_strike, Options};
use crate::battle::area_spells::SpellTarget;
use crate::battle::casting::{Aim, SpellOption};
use crate::battle::moving_spells::push_direction;
use crate::battle::path::flags;
use crate::battle::state::{BattleState, BattleUnit, UnitId};
use crate::battle::Side;

/// The share of a unit's worth that one turn of it brings. Measured: the median gain of a
/// blow or a shot over 40 battles of the example `ai_turns`.
const TURN_SHARE: f64 = 0.1;
/// Whoever is further than this many turns away counts as this far.
const FAR: f64 = 4.;
/// What a shooter loses when an enemy stands next to it and it has to strike instead: half
/// of its turn.
const SHOOTER_HELD: f64 = 0.5;
/// The price of a step on plain ground, in movement points.
const STEP: f64 = 100.;
/// Places for a teleported unit are tried in steps of so many cells. A blow reaches further
/// than that, so no neighbourhood is missed.
const PLACE_STEP: i32 = 3;
/// How many enemies are considered for quicksand: every one takes several path searches.
const SAND_TARGETS: usize = 3;

/// What matters here about a living unit on the field.
struct Fighter {
    id: UnitId,
    ours: bool,
    worth: f64,
    /// Footprint corner and side, in cells.
    at: (i32, i32),
    size: i32,
    movement: f64,
    /// How far its blow gets, in cells between the edges.
    reach: f64,
    shoots: bool,
    /// Has spells to cast, so it needn't go anywhere.
    casts: bool,
}

impl Fighter {
    /// The free cells between it, if it stood at `at`, and another one.
    fn gap(&self, at: (i32, i32), other: &Fighter, other_at: (i32, i32)) -> f64 {
        let half = f64::from(self.size) / 2.;
        let other_half = f64::from(other.size) / 2.;
        let dx = f64::from(at.0) + half - f64::from(other_at.0) - other_half;
        let dy = f64::from(at.1) + half - f64::from(other_at.1) - other_half;
        dx.hypot(dy) - half - other_half
    }
}

/// Where everybody stands. Distances are straight lines: that is rough, but hundreds of
/// places can be compared.
pub(super) struct Places(Vec<Fighter>);

impl Places {
    pub(super) fn new(battle: &BattleState, side: Side) -> Result<Places, String> {
        let mut fighters = Vec::new();
        for unit in battle.units().iter().filter(|u| u.alive()) {
            let Some(place) = unit.position else { continue };
            let has = |ability| unit.abilities().contains(&ability);
            fighters.push(Fighter {
                id: unit.id,
                ours: unit.controller() == side,
                worth: worth(unit),
                at: place.at,
                size: i32::from(place.size),
                movement: f64::from(movement_of(battle, unit.id)?),
                reach: if has(abilities::LONG_WEAPON) { 6. } else { 2. },
                shoots: has(abilities::RANGED) && unit.body.shots > 0,
                casts: !battle.castable(unit.id)?.is_empty(),
            });
        }
        Ok(Places(fighters))
    }

    /// What the turns lost by the enemy are worth, minus those lost by us.
    pub(super) fn value(&self) -> f64 {
        self.value_with(None)
    }

    /// The same, if one unit stood elsewhere.
    fn value_with(&self, moved: Option<(UnitId, (i32, i32))>) -> f64 {
        let at = |f: &Fighter| moved.filter(|m| m.0 == f.id).map_or(f.at, |m| m.1);
        let lost = |fighter: &Fighter| {
            let foes = self.0.iter().filter(|other| other.ours != fighter.ours);
            let nearest = |from: &Fighter, reach: &dyn Fn(&Fighter) -> f64| {
                foes.clone().map(|foe| from.gap(at(from), foe, at(foe)) - reach(foe)).min_by(f64::total_cmp)
            };
            if fighter.shoots {
                // Those next to it keep it from shooting.
                let held = nearest(fighter, &|foe| foe.reach + 1.).is_some_and(|gap| gap < 0.);
                return if held { SHOOTER_HELD } else { 0. };
            }
            if fighter.casts {
                return 0.;
            }
            let Some(way) = nearest(fighter, &|_| fighter.reach) else { return 0. };
            // The turn in which it strikes isn't lost. Parts of a turn count too: with whole
            // ones a small push seemed to win a turn far too often, and lost battles.
            (way.max(0.) * STEP / fighter.movement.max(1.) - 1.).clamp(0., FAR - 1.)
        };
        let sum = |ours: bool| self.0.iter().filter(|f| f.ours == ours).map(|f| f.worth * lost(f)).sum::<f64>();
        TURN_SHARE * (sum(false) - sum(true))
    }

    /// The best of these places for a unit, if it's better than where the unit stands.
    fn best<T>(&self, unit: UnitId, places: impl Iterator<Item = (T, (i32, i32))>) -> Option<T> {
        let mut best = (self.value(), None);
        for (order, at) in places {
            let value = self.value_with(Some((unit, at)));
            if value > best.0 {
                best = (value, Some(order));
            }
        }
        best.1
    }
}

/// For displacement and teleport: the best place for each unit they can be cast on.
/// `stay` keeps our own units where they are.
pub(super) fn carries(
    battle: &BattleState,
    side: Side,
    spell: &SpellOption,
    stay: bool,
) -> Result<Vec<SpellTarget>, String> {
    let places = Places::new(battle, side)?;
    let mut found = Vec::new();
    for &unit in &spell.targets {
        if stay && battle.unit(unit).is_some_and(|u| u.controller() == side) {
            continue;
        }
        if spell.aim == Aim::Push {
            let ways = (0..360).step_by(45).map(push_direction);
            let pushes = ways.filter_map(|direction| Some((direction, battle.push_place(unit, direction)?)));
            found.extend(places.best(unit, pushes).map(|direction| SpellTarget::Push { unit, direction }));
        } else {
            let paths = teleport_paths(battle, unit)?;
            let on_grid = |(x, y): (i32, i32)| x % PLACE_STEP == 0 && y % PLACE_STEP == 0;
            let free = paths
                .map
                .cells()
                .filter(|(at, cell)| on_grid(*at) && cell.flags & flags::REACHED != 0 && cell.cost > 0)
                .filter(|(at, _)| place_is_free(battle, unit, *at));
            found.extend(places.best(unit, free.map(|(at, _)| (at, at))).map(|to| SpellTarget::Teleport { unit, to }));
        }
    }
    Ok(found)
}

/// Strokes of quicksand around the enemies that come on foot, with what they are worth. The
/// ways are searched for in earnest here: sand only matters if there is no way around it.
pub(super) fn strokes(
    battle: &BattleState,
    options: &Options,
    side: Side,
    spell: &SpellOption,
) -> Result<Vec<(SpellTarget, f64)>, String> {
    let places = Places::new(battle, side)?;
    let is_walker = |f: &&Fighter| {
        let flies = |u: &BattleUnit| u.abilities().iter().any(|a| [abilities::FLYING, abilities::TELEPORT].contains(a));
        !f.shoots && !f.casts && battle.unit(f.id).is_some_and(|u| !flies(u))
    };
    let mut enemies: Vec<&Fighter> = places.0.iter().filter(is_walker).filter(|f| !f.ours).collect();
    enemies.sort_by(|a, b| b.worth.total_cmp(&a.worth));
    let lost = |battle: &BattleState, id| -> Result<f64, String> {
        Ok(turns_to_strike(battle, id)?.map_or(FAR, f64::from).min(FAR))
    };

    let mut found = Vec::new();
    for enemy in enemies.into_iter().take(SAND_TARGETS) {
        let Some(cells) = ring(battle, &places, enemy, spell.power) else { continue };
        let target = SpellTarget::Sand(cells);
        let mut sandy = battle.clone();
        let action = crate::battle::action::Action::Cast { spell: spell.spell, target: target.clone() };
        crate::battle::action::perform(&mut sandy, options, action)?;
        if lost(&sandy, enemy.id)? <= lost(battle, enemy.id)? {
            continue;
        }
        // Others may have to go through it as well, ours too.
        let mut gain = 0.;
        for walker in places.0.iter().filter(is_walker) {
            let turns = lost(&sandy, walker.id)? - lost(battle, walker.id)?;
            gain += TURN_SHARE * walker.worth * if walker.ours { -turns } else { turns };
        }
        found.push((target, gain));
    }
    Ok(found)
}

/// So many cells around a unit, the nearest ring first. If the last ring isn't full, its gap
/// is on the side away from us. `None` if there isn't room for all the sand.
fn ring(battle: &BattleState, places: &Places, enemy: &Fighter, cells: i32) -> Option<Vec<(i32, i32)>> {
    let cells = usize::try_from(cells).ok().filter(|&n| n > 0)?;
    let near = |f: &&Fighter| enemy.gap(enemy.at, f, f.at);
    let goal = places.0.iter().filter(|f| f.ours).min_by(|a, b| near(a).total_cmp(&near(b)))?;
    // Doubled, so that the middle of an even footprint is a whole number.
    let to_goal = |(x, y): (i32, i32)| (2 * (x - goal.at.0) + 1 - goal.size).pow(2) + (2 * (y - goal.at.1) + 1 - goal.size).pow(2);
    let mut stroke = Vec::new();
    for margin in 1..=3 {
        let (left, right) = (enemy.at.0 - margin, enemy.at.0 + enemy.size - 1 + margin);
        let (top, bottom) = (enemy.at.1 - margin, enemy.at.1 + enemy.size - 1 + margin);
        let mut around: Vec<(i32, i32)> = (left..right).map(|x| (x, top)).collect();
        around.extend((top..bottom).map(|y| (right, y)));
        around.extend((left + 1..=right).rev().map(|x| (x, bottom)));
        around.extend((top + 1..=bottom).rev().map(|y| (left, y)));
        // Begin with the cell farthest from us, so that both ends of the stroke are there.
        let farthest = (0..around.len()).max_by_key(|&i| to_goal(around[i]))?;
        around.rotate_left(farthest);
        around.retain(|&cell| battle.takes_sand(cell));
        let extra = around.len().saturating_sub(cells - stroke.len());
        around.drain(..extra / 2);
        around.truncate(cells - stroke.len());
        stroke.extend(around);
        if stroke.len() == cells {
            return Some(stroke);
        }
    }
    None
}
