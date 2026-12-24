//! A simple combat AI, so that there is someone to play against.
//!
//! **This is ours, not the game's.** The original AI (`combat_ai.cpp`) weighs its actions
//! in its own way and is to be ported later. What will stay is the border: an AI is a
//! function from a battle to a [`Decision`]. It reads the battle and its
//! [`Options`](crate::battle::action::Options), changes nothing, and the combat rules know
//! nothing about it.
//!
//! How this one thinks:
//! - it tries every attack on a copy of the battle and compares what both sides lose, so
//!   retaliation, first strike, extra strikes and penalties count without being written
//!   down here a second time;
//! - the copies roll their own dice: the AI must not see what the real battle will roll;
//! - it always attacks when it can, even at a loss, so a battle comes to an end;
//! - out of reach, it first waits for the enemy to come closer, then walks to the nearest
//!   target; it defends only when it can't get anywhere.

use crate::battle::action::{options, perform, Action, Options};
use crate::battle::path::flags;
use crate::battle::state::{BattleState, BattleUnit, UnitId, UnitKind};
use crate::battle::Side;

/// How good an action is in principle; the score only compares actions of one rank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    /// Stay and defend.
    Hold,
    /// Come closer to an enemy.
    Approach,
    /// Let the others move first.
    Wait,
    /// Strike or shoot this turn.
    Attack,
}

/// An action the AI thought about.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Considered {
    pub action: Action,
    pub rank: Rank,
    /// For attacks: experience the enemy loses minus what we lose. For approaching: minus
    /// the way there.
    pub score: f64,
}

/// The AI's answer, with everything it was chosen from, best first.
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub unit: UnitId,
    pub action: Action,
    pub considered: Vec<Considered>,
}

/// How many times each attack is tried.
const TRIALS: u32 = 3;

/// Choose what the active unit does.
pub fn decide(battle: &BattleState) -> Result<Decision, String> {
    decide_with(battle, &options(battle)?)
}

/// [`decide`] with the options already worked out.
pub fn decide_with(battle: &BattleState, options: &Options) -> Result<Decision, String> {
    let unit = battle.unit(options.unit).ok_or("unknown battle unit")?;
    let mut considered = vec![Considered { action: Action::Defend, rank: Rank::Hold, score: 0. }];

    let mut attacks: Vec<Action> = options.shots.iter().map(|s| Action::Shoot { target: s.target }).collect();
    for enemy in battle.units().iter().filter(|u| u.controller() != unit.controller()) {
        // One place per enemy is enough: the nearest. They differ only in who can reach
        // us there afterwards, and this AI doesn't look that far.
        let nearest = options.strikes.iter().filter(|s| s.target == enemy.id).min_by_key(|s| (s.cost, s.stand_at));
        let Some(place) = nearest else { continue };
        let action = Action::Strike { target: place.target, stand_at: place.stand_at };
        if place.now {
            attacks.push(action);
        } else {
            considered.push(Considered { action, rank: Rank::Approach, score: -f64::from(place.cost) });
        }
    }
    for action in attacks {
        let score = try_out(battle, options, action, unit.controller())?;
        considered.push(Considered { action, rank: Rank::Attack, score });
    }
    if let Some(step) = step_closer(battle, options, unit) {
        considered.push(step);
    }
    let can_advance = considered.iter().any(|c| c.rank == Rank::Approach);
    if options.can_wait && can_advance {
        considered.push(Considered { action: Action::Wait, rank: Rank::Wait, score: 0. });
    }

    // The sort is stable, so equal actions keep the order above and the choice is always
    // the same for the same battle.
    considered.sort_by(|a, b| b.rank.cmp(&a.rank).then(b.score.total_cmp(&a.score)));
    // A walk can turn out impossible (the way is taken up to where the movement ends);
    // then the next best will do.
    let action = considered
        .iter()
        .map(|c| c.action)
        .find(|&action| perform(&mut battle.clone(), options, action).is_ok())
        .ok_or("the unit can't even defend")?;
    Ok(Decision { unit: options.unit, action, considered })
}

/// The average gain of an attack over a few trials. The options only offer attacks that
/// can be made, so an error here is a mistake in the rules and is passed on, not hidden.
fn try_out(battle: &BattleState, options: &Options, action: Action, side: Side) -> Result<f64, String> {
    let before = balance(battle, side);
    let mut gain = 0.;
    for trial in 0..TRIALS {
        let mut copy = battle.with_other_dice(trial);
        perform(&mut copy, options, action)?;
        gain += balance(&copy, side) - before;
    }
    Ok(gain / f64::from(TRIALS))
}

/// What our units are worth minus what the enemy's are.
fn balance(battle: &BattleState, side: Side) -> f64 {
    battle.units().iter().map(|u| if u.side == side { worth(u) } else { -worth(u) }).sum()
}

/// A unit's worth in experience, the game's own measure of strength. Half of it goes with
/// the creatures and half with the hit points: a wounded creature is worth less, but
/// finishing it off counts too, as only then does it stop striking.
fn worth(unit: &BattleUnit) -> f64 {
    let each = match &unit.kind {
        UnitKind::Creature { stats, .. } => stats.experience,
        // the experience for killing a hero (`battle::rewards`)
        UnitKind::Hero { hero, .. } => i32::try_from(hero.level).unwrap_or(i32::MAX - 1).saturating_add(1).saturating_mul(100),
    };
    let hits = f64::from(unit.total_hits().unwrap_or(0)) / f64::from(unit.hit_points().max(1));
    f64::from(each) * (f64::from(unit.body.count) + hits) / 2.
}

/// A move for when no enemy can be reached at all, say because our own troops stand
/// around it: the reachable corner nearest to an enemy, if it's nearer than here.
fn step_closer(battle: &BattleState, options: &Options, unit: &BattleUnit) -> Option<Considered> {
    if !options.strikes.is_empty() {
        return None;
    }
    let here = unit.position?;
    let center = |at: (i32, i32), size: u8| (at.0 * 2 + i32::from(size), at.1 * 2 + i32::from(size));
    let enemies: Vec<(i32, i32)> = battle
        .units()
        .iter()
        .filter(|u| u.controller() != unit.controller() && u.alive())
        .filter_map(|u| u.position.map(|p| center(p.at, p.size)))
        .collect();
    let distance = |at: (i32, i32)| {
        let c = center(at, here.size);
        enemies.iter().map(|e| (e.0 - c.0).pow(2) + (e.1 - c.1).pow(2)).min()
    };
    let mut best = (distance(here.at)?, None);
    for x in 0..battle.field().row_count() as i32 {
        let Some((start, end)) = battle.field().row_bounds(x) else { continue };
        for y in start..end {
            let Some(cell) = options.paths.map.cell((x, y)) else { continue };
            let free = cell.flags & flags::REACHED != 0 && cell.flags & flags::OCCUPIED == 0;
            if !free || i64::from(cell.cost) > i64::from(options.movement) {
                continue;
            }
            if let Some(d) = distance((x, y)).filter(|&d| d < best.0) {
                best = (d, Some((x, y)));
            }
        }
    }
    let at = best.1?;
    Some(Considered { action: Action::MoveTo { at }, rank: Rank::Approach, score: -f64::from(best.0).sqrt() })
}
