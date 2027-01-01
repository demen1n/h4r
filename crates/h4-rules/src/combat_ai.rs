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
//! - where to strike from matters to those who hit several units at once (dragons, hydras):
//!   they try every place, the others take the nearest;
//! - while its own shooters can shoot and the enemy has none, it lets the enemy come;
//! - spells are tried the same way and compared with the attacks; as an effect that stays on
//!   a unit takes nothing at once, it counts as a share of what that unit is worth;
//! - spells that move units or make quicksand count by the turns both sides lose on the way
//!   (the module `places`);
//! - attackers of a castle strike its gate when they can't do anything better; its defenders
//!   stay behind the closed gate unless they are being shot at;
//! - otherwise, out of reach, it first waits for the enemy to come closer, then walks to the nearest
//!   target; it defends only when it can't get anywhere.

use crate::abilities;
use crate::battle::action::{options, perform, Action, ActionReport, Options};
use crate::battle::after_hit::AfterHit;
use crate::battle::area_strike::spread;
use crate::battle::area_spells::SpellTarget;
use crate::battle::casting::{Aim, SpellOption};
use crate::battle::fire_field::ShotRules;
use crate::battle::path::flags;
use crate::battle::state::{BattleState, BattleUnit, UnitId, UnitKind};
use crate::battle::Side;
use crate::effects::{effect, flag};

mod places;

use places::Places;

/// How good an action is in principle; the score only compares actions of one rank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    /// Stay and defend.
    Hold,
    /// Come closer to an enemy.
    Approach,
    /// Let the others move first.
    Wait,
    /// Strike, shoot or cast a spell this turn.
    Attack,
}

/// An action the AI thought about.
#[derive(Debug, Clone, PartialEq)]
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

/// The share of a unit's worth that a blessing on it saves or a curse takes: our guess.
const EFFECT_SHARE: f64 = 0.1;
/// The same for curses that make it lose its turns.
const HELPLESS_SHARE: f64 = 0.3;
const MAKE_HELPLESS: [u8; 3] = [effect::BLIND, effect::HYPNOTIZE, effect::BERSERK];

/// The share of the fallen of a unit that somebody who raises the dead is expected to get:
/// our guess.
const RAISED_SHARE: f64 = 0.2;

/// Choose what the active unit does.
pub fn decide(battle: &BattleState) -> Result<Decision, String> {
    decide_with(battle, &options(battle)?)
}

/// [`decide`] with the options already worked out.
pub fn decide_with(battle: &BattleState, options: &Options) -> Result<Decision, String> {
    let unit = battle.unit(options.unit).ok_or("unknown battle unit")?;
    let mut considered = vec![Considered { action: Action::Defend, rank: Rank::Hold, score: 0. }];

    // The rules also let it attack its own berserk units and those it has hypnotized.
    let foe = |id| battle.unit(id).is_some_and(|u| u.controller() != unit.controller());
    let holds_castle = holds_castle(battle, unit);
    let outer_row = battle.siege().map_or(0, |siege| siege.outer_row);
    let mut attacks: Vec<Action> = options.shots.iter().filter(|s| foe(s.target)).map(|s| Action::Shoot { target: s.target }).collect();
    for enemy in battle.units().iter().filter(|u| u.controller() != unit.controller()) {
        // One place per enemy is enough for most: the nearest. They differ only in who can
        // reach us there afterwards, and this AI doesn't look that far. Who hits several
        // units at once hits others from another place.
        let mut places: Vec<_> = options.strikes.iter().filter(|s| s.target == enemy.id).collect();
        if holds_castle {
            places.retain(|s| s.stand_at.0 < outer_row);
        }
        places.sort_by_key(|s| (s.cost, s.stand_at));
        let Some(place) = places.first() else { continue };
        let action = Action::Strike { target: place.target, stand_at: place.stand_at };
        if place.now {
            let worth_trying = if spread(unit.abilities()).is_some() { places.len() } else { 1 };
            let now = places.iter().take(worth_trying).filter(|s| s.now);
            attacks.extend(now.map(|s| Action::Strike { target: s.target, stand_at: s.stand_at }));
        } else {
            considered.push(Considered { action, rank: Rank::Approach, score: -f64::from(place.cost) });
        }
    }
    for action in attacks {
        let score = try_out(battle, options, &action, unit.controller())?;
        considered.push(Considered { action, rank: Rank::Attack, score });
    }
    for spell in &options.spells {
        for target in places_to_try(battle, options, spell)? {
            let action = Action::Cast { spell: spell.spell, target };
            let score = try_out(battle, options, &action, unit.controller())?;
            // A useless spell isn't worth the turn; attacks are made even at a loss.
            if score > 0. {
                considered.push(Considered { action, rank: Rank::Attack, score });
            }
        }
        if spell.aim == Aim::Draw {
            for (target, score) in places::strokes(battle, options, unit.controller(), spell)? {
                if score > 0. {
                    let action = Action::Cast { spell: spell.spell, target };
                    considered.push(Considered { action, rank: Rank::Attack, score });
                }
            }
        }
    }
    if !considered.iter().any(|c| c.rank == Rank::Attack) {
        considered.extend(climb_tower(battle, options, unit));
    }
    // The other places at the gate are as good; they only leave less room for the next one.
    if let Some(place) = options.gate.iter().min_by_key(|place| (place.cost, place.stand_at)) {
        let action = Action::StrikeGate { stand_at: place.stand_at };
        // Better than an attack at a loss, worse than any other.
        let (rank, score) = if place.now { (Rank::Attack, 0.) } else { (Rank::Approach, -f64::from(place.cost)) };
        considered.push(Considered { action, rank, score });
    } else if let Some(step) = step_closer(battle, options, unit) {
        considered.push(step);
    }
    if holds_castle || shooters_win(battle, unit.controller()) {
        // Holding is all that is left besides attacks.
        considered.retain(|c| c.rank != Rank::Approach);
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
        .map(|c| c.action.clone())
        .find(|action| perform(&mut battle.clone(), options, action.clone()).is_ok())
        .ok_or("the unit can't even defend")?;
    Ok(Decision { unit: options.unit, action, considered })
}

/// Where a spell is worth trying. For one aimed at a place: the middles of the enemies it can
/// catch and the points halfway between two of them, where it may catch both.
fn places_to_try(battle: &BattleState, options: &Options, spell: &SpellOption) -> Result<Vec<SpellTarget>, String> {
    Ok(match spell.aim {
        Aim::Unit => spell.targets.iter().map(|&t| SpellTarget::Unit(t)).collect(),
        Aim::All | Aim::Caster => vec![SpellTarget::Nobody],
        Aim::Push | Aim::Teleport => {
            let side = battle.unit(options.unit).ok_or("unknown battle unit")?.controller();
            // Our own don't go to meet an enemy that has to come to us.
            places::carries(battle, side, spell, shooters_win(battle, side))?
        }
        // Trying it out shows nothing: it is judged apart.
        Aim::Draw => Vec::new(),
        // Whom to save and at whose cost is beyond it.
        Aim::Martyr => Vec::new(),
        Aim::Sacrifice => {
            let pairs = |&victim: &UnitId| {
                let heirs = battle.heirs(options.unit, victim);
                heirs.into_iter().map(move |heir| SpellTarget::Sacrifice { victim, heir })
            };
            spell.targets.iter().flat_map(pairs).collect()
        }
        Aim::Front => {
            let places = options.strikes.iter().filter(|s| s.now && spell.targets.contains(&s.target));
            places.map(|s| SpellTarget::Near { target: s.target, stand_at: s.stand_at }).collect()
        }
        Aim::Around { .. } | Aim::Ring => {
            let middles: Vec<(i32, i32)> = spell
                .targets
                .iter()
                .filter_map(|&id| battle.unit(id)?.position)
                .map(|p| (p.at.0 + i32::from(p.size) / 2, p.at.1 + i32::from(p.size) / 2))
                .collect();
            let mut found = Vec::new();
            if spell.aim == Aim::Ring {
                // Around anybody, of ours too: enemies often stand around them.
                let units = battle.units().iter().map(|u| u.id);
                found.extend(units.filter(|&id| battle.can_ring(options.unit, spell.spell, id)).map(SpellTarget::Unit));
            }
            for (i, a) in middles.iter().enumerate() {
                for b in &middles[i..] {
                    let cell = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
                    if let Some(target) = battle.aim_spell(options.unit, spell.spell, cell) {
                        if !found.contains(&target) {
                            found.push(target);
                        }
                    }
                }
            }
            found
        }
    })
}

/// Whether time is on this side: it has somebody who can shoot now and the enemy has nobody
/// with shots left. Then the enemy has to come, and whoever walks out to meet it only gives
/// up the first strike. Shots run out, so this doesn't last forever.
fn shooters_win(battle: &BattleState, side: Side) -> bool {
    let armed = |u: &&BattleUnit| u.alive() && u.abilities().contains(&abilities::RANGED) && u.body.shots > 0;
    let threatened = |u: &BattleUnit| {
        let own = |id| battle.unit(id).map_or(Vec::new(), |u| u.abilities().to_vec());
        let effects = |id| battle.unit(id).map_or(Vec::new(), |u| u.effect_ids().into_iter().map(u16::from).collect());
        // Not on the field, it doesn't shoot either.
        battle.threats_against(u.id, &own, &effects).map_or(true, |threats| !threats.is_empty())
    };
    let mut enemies = battle.units().iter().filter(|u| u.controller() != side);
    let mut ours = battle.units().iter().filter(|u| u.controller() == side);
    !enemies.any(|u| armed(&u)) && ours.any(|u| armed(&u) && !threatened(u) && sees_somebody(battle, u))
}

/// Whether a shooter can shoot at an enemy from where it stands. Asked only at a castle: in
/// the open field there is always somebody, or soon will be.
fn sees_somebody(battle: &BattleState, shooter: &BattleUnit) -> bool {
    if battle.closed_gate().is_none() {
        return true;
    }
    let own = |id| battle.unit(id).map_or(Vec::new(), |u| u.abilities().to_vec());
    let effects = |id| battle.unit(id).map_or(Vec::new(), |u| u.effect_ids().into_iter().map(u16::from).collect());
    let rules = ShotRules { abilities: &own, effects: &effects };
    let mut enemies = battle.units().iter().filter(|u| u.controller() != shooter.controller() && u.alive());
    enemies.any(|u| battle.shot_penalty(shooter.id, u.id, &rules).is_ok_and(|penalty| penalty > 0))
}

/// Whether a unit should stay in the castle: the gate is closed and nobody shoots at it from
/// outside. Going out only opens the way in.
fn holds_castle(battle: &BattleState, unit: &BattleUnit) -> bool {
    let Some(siege) = battle.siege().filter(|_| battle.closed_gate().is_some()) else { return false };
    let armed = |u: &BattleUnit| u.alive() && u.abilities().contains(&abilities::RANGED) && u.body.shots > 0;
    unit.controller() == Side::Defender
        && unit.position.is_some_and(|p| p.at.0 < siege.outer_row)
        && !battle.units().iter().any(|u| u.controller() == Side::Attacker && armed(u))
}

/// A shooter of the castle with nobody to shoot at goes to the nearest free tower.
fn climb_tower(battle: &BattleState, options: &Options, unit: &BattleUnit) -> Option<Considered> {
    let shooter = unit.abilities().contains(&abilities::RANGED) && unit.body.shots > 0;
    if battle.siege().is_none() || unit.controller() != Side::Defender || !shooter || battle.tower_of(unit.id).is_some() {
        return None;
    }
    let goes_up = |flags: u32| flags & flags::TOWER != 0 && flags & flags::REACHED != 0 && flags & flags::OCCUPIED == 0;
    let steps = options.paths.map.cells().filter(|(_, cell)| goes_up(cell.flags) && i64::from(cell.cost) <= i64::from(options.movement));
    let (at, _) = steps.min_by_key(|&(at, cell)| (cell.cost, at))?;
    Some(Considered { action: Action::MoveTo { at }, rank: Rank::Attack, score: 0. })
}

/// The average gain of an attack over a few trials. The options only offer attacks that
/// can be made, so an error here is a mistake in the rules and is passed on, not hidden.
fn try_out(battle: &BattleState, options: &Options, action: &Action, side: Side) -> Result<f64, String> {
    let before = balance(battle, side);
    let mut gain = 0.;
    for trial in 0..TRIALS {
        let mut copy = battle.with_other_dice(trial);
        let report = perform(&mut copy, options, action.clone())?;
        gain += balance(&copy, side) - before;
        if let ActionReport::Cast(report) = report.report {
            gain += report.after.iter().map(|after| promise(battle, &copy, after, side)).sum::<f64>();
            if report.after.iter().any(|after| matches!(after, AfterHit::Carried { .. })) {
                gain += Places::new(&copy, side)?.value() - Places::new(battle, side)?.value();
            }
        }
    }
    Ok(gain / f64::from(TRIALS))
}

/// What an effect left by a spell is going to bring, as [`balance`] counts. `tried` is the
/// battle after the spell.
fn promise(battle: &BattleState, tried: &BattleState, after: &AfterHit, side: Side) -> f64 {
    let AfterHit::Effect { unit, effect } = *after else { return 0. };
    let Some(target) = battle.unit(unit) else { return 0. };
    if effect == effect::SACRED_GROUND {
        // No blessing for an army: it only keeps the fallen of this unit from being raised.
        let raises = |ours: bool| {
            let mut raisers = battle.units().iter().filter(|u| (u.controller() == side) == ours);
            f64::from(u8::from(raisers.any(|u| battle.can_raise_dead(u.id))))
        };
        return RAISED_SHARE * worth_of_fallen(target) * (raises(false) - raises(true));
    }
    let is = |flags| battle.spells().has(effect, flags);
    let good = f64::from(u8::from(is(flag::BLESSING))) - f64::from(u8::from(is(flag::CURSE)));
    let ours = if target.controller() == side { 1. } else { -1. };
    let share = if MAKE_HELPLESS.contains(&effect) { HELPLESS_SHARE } else { EFFECT_SHARE };
    if effect == effect::GUARDIAN_ANGEL {
        // Half of the creatures it can bring back: they may not fall at all.
        let lives = tried.unit(unit).and_then(|u| u.effect(effect)).map_or(0, |angel| angel.strength);
        return ours * worth(target) * f64::from(lives) / f64::from(target.body.count.max(1)) / 2.;
    }
    good * ours * share * worth(target)
}

/// Whether it is time to leave the battle, if one can. As in the game (`1e1bc0`) the enemy is
/// twice as strong, and the end is near; how the game foresees that isn't ported (#127). Here:
/// one more round of the enemy's blows takes about all the hit points that are left.
pub fn is_hopeless(battle: &BattleState, side: Side) -> bool {
    // attack and defense in the units of the creature table; blows grow with one and shrink
    // with the other
    let blow = |u: &BattleUnit| match &u.kind {
        UnitKind::Creature { stats, .. } => f64::from(stats.damage_low + stats.damage_high) / 2. * f64::from(stats.attack),
        UnitKind::Hero { stats, .. } => {
            f64::from(stats.damage_low + stats.damage_high) / 2. * f64::from(stats.attack.melee.max(stats.attack.ranged)) * 10.
        }
    };
    let defense = |u: &BattleUnit| match &u.kind {
        UnitKind::Creature { stats, .. } => f64::from(stats.defense),
        UnitKind::Hero { stats, .. } => f64::from(stats.defense.melee) * 10.,
    };
    let (mut worths, mut blows, mut endurance) = ([0.; 2], 0., 0.);
    for unit in battle.units().iter().filter(|u| u.alive()) {
        if unit.controller() == side {
            worths[0] += worth(unit);
            endurance += f64::from(unit.total_hits().unwrap_or(0)) * defense(unit);
        } else {
            worths[1] += worth(unit);
            blows += blow(unit) * f64::from(unit.body.count);
        }
    }
    worths[1] >= worths[0] * 2. && blows >= endurance
}

/// What our units are worth minus what the enemy's are.
fn balance(battle: &BattleState, side: Side) -> f64 {
    battle.units().iter().map(|u| if u.side == side { worth(u) } else { -worth(u) }).sum()
}

/// A unit's worth in experience, the game's own measure of strength. Half of it goes with
/// the creatures and half with the hit points: a wounded creature is worth less, but
/// finishing it off counts too, as only then does it stop striking.
fn worth(unit: &BattleUnit) -> f64 {
    let hits = f64::from(unit.total_hits().unwrap_or(0)) / f64::from(unit.hit_points().max(1));
    worth_of_one(unit) * (f64::from(unit.body.count) + hits) / 2.
}

fn worth_of_one(unit: &BattleUnit) -> f64 {
    f64::from(match &unit.kind {
        UnitKind::Creature { stats, .. } => stats.experience,
        // the experience for killing a hero (`battle::rewards`)
        UnitKind::Hero { hero, .. } => i32::try_from(hero.level).unwrap_or(i32::MAX - 1).saturating_add(1).saturating_mul(100),
    })
}

/// Of heroes nothing: nobody makes undead of them.
fn worth_of_fallen(unit: &BattleUnit) -> f64 {
    if unit.creature().is_none() {
        return 0.;
    }
    worth_of_one(unit) * f64::from(unit.fallen())
}

/// A move for when no enemy can be reached at all, say because our own troops stand
/// around it: the reachable corner nearest to an enemy, if it's nearer than here.
fn step_closer(battle: &BattleState, options: &Options, unit: &BattleUnit) -> Option<Considered> {
    let foe = |id| battle.unit(id).is_some_and(|u| u.controller() != unit.controller());
    if options.strikes.iter().any(|s| foe(s.target)) {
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
