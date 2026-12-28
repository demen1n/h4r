//! The turn of a unit under the berserk spell (`173d90`, `decomp/hostility.md`): it goes for
//! whoever is nearest, friend or foe. Creatures that are berserk by nature think like any
//! other the computer moves; only nobody else can give them orders
//! ([`BattleUnit::acts_by_itself`](super::state::BattleUnit::acts_by_itself)).

use super::action::{perform, shoot_at, Action, Options, Performed};
use super::fire_field::{position_in_sixteenths, ShotRules};
use super::melee_command::effects_of;
use super::retaliation::can_shoot;
use super::shooting::{edge_distance, footprint_center};
use super::state::{BattleState, BattleUnit, UnitId, UnitPosition};
use crate::effects::effect;

/// What the dice that choose between equally near ones are for.
const CHOOSE_TO_STRIKE: u32 = 0x19;
const CHOOSE_TO_SHOOT: u32 = 0x1a;

/// Play the turn of the active unit if it is under the berserk spell. `None` if it isn't, and
/// then nothing has happened. `options` must come from this same battle.
pub fn take_turn(battle: &mut BattleState, options: &Options) -> Result<Option<Performed>, String> {
    let unit = options.unit;
    if !battle.unit(unit).ok_or("unknown battle unit")?.has_effect(effect::BERSERK) {
        return Ok(None);
    }
    let shots = nearest_to_shoot(battle, unit)?;
    if !shots.is_empty() {
        let (target, penalty) = shots[choose(battle, unit, CHOOSE_TO_SHOOT, shots.len())];
        // Even a cyclops shoots at this one only, not at the area around it.
        return shoot_at(battle, unit, target, penalty).map(Some);
    }
    let strikes = nearest_to_strike(options);
    if !strikes.is_empty() {
        let action = strikes[choose(battle, unit, CHOOSE_TO_STRIKE, strikes.len())].clone();
        if let Ok(done) = perform(battle, options, action) {
            return Ok(Some(done));
        }
        // The way is taken up to where the movement ends: it can't get any closer.
    }
    let action = if options.can_wait { Action::Wait } else { Action::Defend };
    perform(battle, options, action).map(Some)
}

/// The game rolls even if there is only one to choose.
fn choose(battle: &mut BattleState, unit: UnitId, purpose: u32, count: usize) -> usize {
    battle.roll(0, unit.0, purpose) as usize % count
}

/// The nearest of those it can shoot, with the penalties (`173b40`). Empty if it can't shoot.
fn nearest_to_shoot(battle: &BattleState, unit: UnitId) -> Result<Vec<(UnitId, i32)>, String> {
    let me = battle.unit(unit).ok_or("unknown battle unit")?;
    let abilities = |id| battle.unit(id).map_or(Vec::new(), |u: &BattleUnit| u.abilities().to_vec());
    let effects = |id| effects_of(battle, id);
    let threats = battle.threats_against(unit, &abilities, &effects)?.len();
    let threats = i32::try_from(threats).expect("a battle has few units");
    if !can_shoot(me.abilities(), &effects(unit), me.body.shots, threats) {
        return Ok(Vec::new());
    }
    let rules = ShotRules { abilities: &abilities, effects: &effects };
    let mut nearest = Vec::new();
    let mut least = i32::MAX;
    for other in battle.units().iter().filter(|u| u.id != unit && u.alive() && u.position.is_some()) {
        if battle.is_cowed_by(unit, other.id) || other.has_effect(effect::SANCTUARY) {
            continue;
        }
        let penalty = battle.shot_penalty(unit, other.id, &rules)?;
        let (Some(from), Some(to)) = (me.position, other.position) else { continue };
        if penalty == 0 {
            continue;
        }
        let distance = distance_between(from, to);
        if distance < least {
            nearest.clear();
            least = distance;
        }
        if distance == least {
            nearest.push((other.id, penalty));
        }
    }
    Ok(nearest)
}

/// Cells between the edges of two footprints (`1f17d0`).
fn distance_between(from: UnitPosition, to: UnitPosition) -> i32 {
    let size = i32::from(from.size);
    edge_distance(footprint_center(position_in_sixteenths(from), size), size, position_in_sixteenths(to), to.size.into())
}

/// Blows at those it takes the least movement to get to, one each (`173740`).
fn nearest_to_strike(options: &Options) -> Vec<Action> {
    let Some(least) = options.strikes.iter().map(|s| s.cost).min() else { return Vec::new() };
    let mut nearest = Vec::new();
    let mut seen = Vec::new();
    for place in options.strikes.iter().filter(|s| s.cost == least) {
        if !seen.contains(&place.target) {
            seen.push(place.target);
            nearest.push(Action::Strike { target: place.target, stand_at: place.stand_at });
        }
    }
    nearest
}
