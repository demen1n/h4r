//! What a hit does besides its damage: poison, curses, stun, fire shield, vampires...
//! (`decomp/after_hit.md`; `1760f0`, `1531b0`, `154740`).
//!
//! The exe writes every blow down first (who, whom, how much, how many struck) and deals
//! with the list when all the blows of the moment have fallen ([`resolve_hits`]): two
//! stacks that strike each other at once both get their due. For each blow the damage
//! turns into losses, then the abilities of the attacker work on a target that is still
//! alive. What comes back at the attacker, and kills that aren't damage, waits until the
//! whole list is through; vampires drink in between.

use super::area_spells::half;
use super::luck::TargetLuck;
use super::state::{BattleState, Losses, UnitId, UnitKind};
use super::unit_effects::damage_through_resistance;
use crate::abilities;
use crate::artifact_effects::{element, worn_effects, Does};
use crate::effects::effect;

/// Purposes of the battle dice (`203280`) rolled here.
mod purpose {
    pub const RANDOM_CURSE: u32 = 0x0c;
    pub const STUN: u32 = 0x12;
    pub const FREEZE: u32 = 0x13;
    pub const STONE_GAZE: u32 = 0x14;
    pub const DEVOUR: u32 = 0x15;
    pub const BLINDING: u32 = 0x16;
    pub const HYPNOTIZE: u32 = 0x17;
}

/// The curses of the ability `random_curse`, in the exe's order (`152a20`).
const RANDOM_CURSES: [u8; 9] = [
    effect::MISFORTUNE,
    effect::CANCELLATION,
    effect::CURSE,
    effect::RAY_OF_SUFFERING,
    effect::SLOW,
    effect::SORROW,
    effect::WEAKNESS,
    effect::COWARDICE,
    effect::FORGETFULNESS,
];

/// Lightning of a thunderbird, per bird that struck.
const LIGHTNING_DAMAGE: i32 = 30;

/// A blow or a shot whose damage is pending ([`BattleState::add_damage`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub striker: UnitId,
    pub victim: UnitId,
    /// Damage the victim accepted.
    pub damage: i32,
    /// The victim blocked it ([`super::block`]): no damage, but the rest still happens.
    pub blocked: bool,
    /// What the victim's luck did to the damage.
    pub luck: TargetLuck,
    /// Creatures in the striking stack at that moment.
    pub strikers: i32,
    pub ranged: bool,
}

/// Something that happened to a unit after a hit, for whoever shows the battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterHit {
    /// It got an effect ([`crate::spells::KEYWORDS`]).
    Effect { unit: UnitId, effect: u8 },
    /// It took more damage, from this effect: fire shield, lightning.
    Damage { unit: UnitId, effect: u8, losses: Losses },
    /// Creatures turned to stone or eaten.
    Killed { unit: UnitId, by_stone: bool, losses: Losses },
    /// A spell didn't get through its resistance.
    Resisted { unit: UnitId },
    /// A vampire drank, or somebody was healed by a spell.
    Healed { unit: UnitId, revived: i32, healed: i32 },
    /// Its guardian angel brought back so many of those it has just lost.
    Saved { unit: UnitId, revived: i32 },
    /// A spell brought a new unit.
    Appeared { unit: UnitId, spell: u8 },
    /// The spell used up the last bodies of a stack: nothing is left of it on the field.
    Vanished { unit: UnitId },
    /// A spell put it elsewhere: footprint corners. Pushed there, or simply gone and there.
    Carried { unit: UnitId, from: (i32, i32), to: (i32, i32), pushed: bool },
    /// There is quicksand on the field now where the spell was aimed.
    Quicksand,
}

/// What has to wait until the whole list of hits is through.
enum Delayed {
    Damage { unit: UnitId, effect: u8, damage: i32 },
    /// What the magic mirror of `mirror` sends back, if it is still alive then.
    Reflected { mirror: UnitId, unit: UnitId, effect: u8, damage: i32 },
    Kill { unit: UnitId, by_stone: bool, number: i32 },
    Effect { unit: UnitId, effect: u8 },
}

/// The poison of a hit (`1760f0`), right after its damage was accepted and before anything
/// is applied: a quarter of the damage.
pub fn poison_from_hit(state: &mut BattleState, hit: &Hit) -> Result<(), String> {
    if has_ability(state, hit.striker, abilities::POISON)
        && state.can_be_affected(Some(hit.striker), effect::POISON, hit.victim)
    {
        let mut poison = hit.damage;
        if has_ability(state, hit.victim, abilities::DEATH_PROTECTION) {
            poison >>= 1;
        }
        state.add_poison(hit.victim, poison >> 2)?;
    }
    Ok(())
}

/// Turn hits that fell together into losses, with everything that follows (`176160`).
/// The losses come in the order of the hits; pending damage of a unit falls all at once,
/// so somebody hit twice has all of it in the first.
pub fn resolve_hits(state: &mut BattleState, hits: &[Hit]) -> Result<(Vec<Losses>, Vec<AfterHit>), String> {
    let (mut losses, mut after, mut delayed) = (Vec::new(), Vec::new(), Vec::new());
    for hit in hits {
        losses.push(resolve_hit(state, hit, &mut after, &mut delayed)?);
    }
    state.settle(&mut after)?;
    for hit in hits {
        drink(state, hit, &mut after)?;
    }
    for action in delayed {
        act_later(state, action, &mut after)?;
        state.settle(&mut after)?;
    }
    Ok((losses, after))
}

fn resolve_hit(
    state: &mut BattleState,
    hit: &Hit,
    after: &mut Vec<AfterHit>,
    delayed: &mut Vec<Delayed>,
) -> Result<Losses, String> {
    let &Hit { striker, victim, damage, strikers, ranged, .. } = hit;

    if let Some(poison) = strength(state, striker, effect::POISON_ATTACK) {
        if state.can_be_affected(Some(striker), effect::POISON, victim) {
            let halved = has_ability(state, victim, abilities::DEATH_PROTECTION);
            state.add_poison(victim, if halved { poison >> 1 } else { poison })?;
        }
    }
    // `1f2800`: whoever hurts it feels half of the pain.
    if has_effect(state, victim, effect::PAIN_MIRROR) && state.can_be_affected(None, effect::PAIN_MIRROR, striker) {
        let pain = (resisted(state, striker, effect::PAIN_MIRROR, damage) + 1) >> 1;
        if damage > 0 {
            delayed.push(Delayed::Damage { unit: striker, effect: effect::PAIN_MIRROR, damage: pain });
        }
    }
    if !ranged {
        burn_back(state, hit, delayed);
    }

    let poisoned_before = strength(state, victim, effect::POISON);
    let losses = state.apply_damage(victim)?;
    if !is_alive(state, victim) {
        return Ok(losses);
    }
    if strength(state, victim, effect::POISON) != poisoned_before {
        after.push(AfterHit::Effect { unit: victim, effect: effect::POISON });
    }

    let attacker_can = |state: &BattleState, ability| has_ability(state, striker, ability);
    let mut cast = |state: &mut BattleState, id| -> Result<(), String> {
        let affected = state.cast_by_ability(striker, id, victim)?;
        after.extend(affected.into_iter().map(|unit| AfterHit::Effect { unit, effect: id }));
        Ok(())
    };
    let is_body = [abilities::UNDEAD, abilities::MECHANICAL, abilities::ELEMENTAL]
        .iter()
        .all(|&kind| !has_ability(state, victim, kind));

    if attacker_can(state, abilities::RANDOM_CURSE) {
        let possible: Vec<u8> = RANDOM_CURSES
            .into_iter()
            .filter(|&id| {
                state.can_be_affected(Some(striker), id, victim)
                    && state.unit(victim).is_some_and(|u| !u.has_effect(id))
            })
            .collect();
        if !possible.is_empty() {
            let die = state.roll(victim.0, striker.0, purpose::RANDOM_CURSE) as usize;
            cast(state, possible[die % possible.len()])?;
        }
    }
    if attacker_can(state, abilities::STONE_GAZE) {
        let power = state.unit(victim).map_or(0, |u| u.stone_gaze_power());
        // Per mille for each of the attackers.
        let chance = state.effectiveness(striker, effect::STONE_GAZE, victim) * power / 100;
        // Too few to turn half a creature: not even a roll.
        if chance.saturating_mul(strikers) >= 500 {
            let number = successes(state, hit, purpose::STONE_GAZE, |die| ((die % 1000) as i32) < chance);
            delayed.push(Delayed::Kill { unit: victim, by_stone: true, number });
        }
    }
    if attacker_can(state, abilities::WEAKNESS) && is_body {
        cast(state, effect::WEAKNESS)?;
    }
    // Artifacts of a hero.
    let wears = match state.unit(striker).map(|u| &u.kind) {
        Some(UnitKind::Hero { hero, .. }) => {
            (worn_effects(hero), i32::try_from(hero.level).unwrap_or(i32::MAX))
        }
        _ => Default::default(),
    };
    for &(_, does) in &wears.0 {
        match does {
            Does::CastOnHit(id, attacks) if attacks.include(ranged) => cast(state, id)?,
            _ => {}
        }
    }
    for &(_, does) in &wears.0 {
        let Does::ExtraDamage { base, a_level, element, attacks } = does else { continue };
        if !attacks.include(ranged) {
            continue;
        }
        let power = base.saturating_add(a_level.saturating_mul(wears.1));
        match element {
            element::LIGHTNING => lightning(state, striker, victim, power, delayed),
            element::FIRE => fire(state, victim, power, delayed),
            _ => {} // the exe has nothing for the rest
        }
    }
    let stuns = if ranged { abilities::RANGED_STUN } else { abilities::STUNNING };
    if attacker_can(state, stuns) && is_body {
        let left = state.unit(victim).and_then(|u| u.total_hits()).unwrap_or(0);
        let die = (state.roll(victim.0, striker.0, purpose::STUN) % 100) as i32;
        if i64::from(die) < i64::from(damage) * 100 / i64::from((left + damage).max(1)) - 5 {
            state.add_effect(victim, effect::STUN, 0)?;
            after.push(AfterHit::Effect { unit: victim, effect: effect::STUN });
        }
    }
    if ranged {
        return Ok(losses);
    }

    // From here on only what needs a touch.
    let mut cast = |state: &mut BattleState, id| -> Result<(), String> {
        let affected = state.cast_by_ability(striker, id, victim)?;
        after.extend(affected.into_iter().map(|unit| AfterHit::Effect { unit, effect: id }));
        Ok(())
    };
    if attacker_can(state, abilities::AGING) {
        cast(state, effect::AGING)?;
    }
    if attacker_can(state, abilities::BLINDING)
        && state.roll(victim.0, striker.0, purpose::BLINDING) % 100 < 30
    {
        cast(state, effect::BLIND)?;
    }
    if attacker_can(state, abilities::CURSE) {
        cast(state, effect::CURSE)?;
    }
    if attacker_can(state, abilities::FREEZE)
        && state.can_be_affected(None, effect::FROZEN, victim)
        && state.roll(victim.0, striker.0, purpose::FREEZE) % 100 < 30
        && state.gets_through(striker, effect::FROZEN, victim)
    {
        delayed.push(Delayed::Effect { unit: victim, effect: effect::FROZEN });
    }
    if attacker_can(state, abilities::DEVOURING) {
        // At most one for every ten that bite.
        let number = successes(state, hit, purpose::DEVOUR, |die| die % 10 == 0).min((strikers + 9) / 10);
        if number > 0 {
            delayed.push(Delayed::Kill { unit: victim, by_stone: false, number });
        }
    }
    if attacker_can(state, abilities::HYPNOTIZE)
        && state.roll(victim.0, striker.0, purpose::HYPNOTIZE) % 10 < 3
        && state.gets_through(striker, effect::SHORT_HYPNOTISM, victim)
    {
        state.add_effect(victim, effect::SHORT_HYPNOTISM, 0)?;
        // It isn't there if the victim was hypnotized before: then it came back.
        if state.unit(victim).is_some_and(|u| u.has_effect(effect::SHORT_HYPNOTISM)) {
            after.push(AfterHit::Effect { unit: victim, effect: effect::SHORT_HYPNOTISM });
        }
    }
    if attacker_can(state, abilities::BINDING)
        && is_alive(state, striker)
        && !has_ability(state, victim, abilities::INSUBSTANTIAL)
    {
        state.hold(striker, victim)?;
        after.push(AfterHit::Effect { unit: victim, effect: effect::BINDING });
    }
    if attacker_can(state, abilities::LIGHTNING) {
        lightning(state, striker, victim, strikers.saturating_mul(LIGHTNING_DAMAGE), delayed);
    }
    if let Some(power) = strength(state, striker, effect::FIREBREATHING) {
        fire(state, victim, power, delayed);
    }
    Ok(losses)
}

/// Lightning with a hit: a spell like any other (`21ae60`, `2146f0`), resisted, and a mirror
/// sends half of it back.
fn lightning(state: &BattleState, striker: UnitId, victim: UnitId, power: i32, delayed: &mut Vec<Delayed>) {
    if !state.can_be_affected(None, effect::LIGHTNING, victim) {
        return;
    }
    let damage = resisted(state, victim, effect::LIGHTNING, power);
    delayed.push(Delayed::Damage { unit: victim, effect: effect::LIGHTNING, damage });
    let are_enemies = |a: UnitId, b: UnitId| state.unit(a).map(|u| u.controller()) != state.unit(b).map(|u| u.controller());
    if state.unit(victim).is_some_and(|u| u.has_magic_mirror())
        && are_enemies(striker, victim)
        && is_alive(state, striker)
        && state.can_be_affected(None, effect::LIGHTNING, striker)
    {
        let damage = resisted(state, striker, effect::LIGHTNING, half(power));
        delayed.push(Delayed::Reflected { mirror: victim, unit: striker, effect: effect::LIGHTNING, damage });
    }
}

/// Fire that comes with a hit.
fn fire(state: &BattleState, victim: UnitId, power: i32, delayed: &mut Vec<Delayed>) {
    if state.can_be_affected(None, effect::FIRE_AURA, victim) {
        let damage = resisted(state, victim, effect::FIRE_AURA, power);
        delayed.push(Delayed::Damage { unit: victim, effect: effect::FIREBREATHING, damage });
    }
}

/// Fire shield and holy retribution: who strikes with a hand gets it burnt. Both work even
/// if the target dies of the blow.
fn burn_back(state: &BattleState, hit: &Hit, delayed: &mut Vec<Delayed>) {
    let &Hit { striker, victim, damage, .. } = hit;
    if has_ability(state, victim, abilities::FIRE_SHIELD) && state.can_be_affected(None, effect::FIRE_SHIELD, striker) {
        let mut burn = (damage + 3) >> 2;
        // The game asks the owner of the shield here, not the one who burns.
        if has_ability(state, victim, abilities::CHAOS_PROTECTION) {
            burn = (burn + 1) >> 1;
        }
        delayed.push(Delayed::Damage { unit: striker, effect: effect::FIRE_SHIELD, damage: burn });
    }
    if let Some(power) = strength(state, victim, effect::HOLY_RETRIBUTION) {
        if state.can_be_affected(None, effect::HOLY_RETRIBUTION, striker) {
            let damage = resisted(state, striker, effect::HOLY_RETRIBUTION, power);
            delayed.push(Delayed::Damage { unit: striker, effect: effect::HOLY_RETRIBUTION, damage });
        }
    }
}

/// A vampire gets half of the blood back (`154740`).
fn drink(state: &mut BattleState, hit: &Hit, after: &mut Vec<AfterHit>) -> Result<(), String> {
    let &Hit { striker, victim, damage, ranged, .. } = hit;
    let vampire = has_ability(state, striker, abilities::VAMPIRE);
    let thirsty = vampire || strength(state, striker, effect::VAMPIRIC_TOUCH).is_some();
    let has_blood = [abilities::MECHANICAL, abilities::UNDEAD, abilities::ELEMENTAL]
        .iter()
        .all(|&kind| !has_ability(state, victim, kind));
    if ranged || !thirsty || !has_blood || !is_alive(state, striker) {
        return Ok(());
    }
    let mut blood = (damage + 1) >> 1;
    if has_ability(state, victim, abilities::DEATH_PROTECTION) {
        blood = (blood + 1) >> 1;
    }
    // Only born vampires bring their own back.
    let (revived, healed) = state.heal(striker, blood, vampire)?;
    if revived != 0 || healed != 0 {
        after.push(AfterHit::Healed { unit: striker, revived, healed });
    }
    Ok(())
}

fn act_later(state: &mut BattleState, action: Delayed, after: &mut Vec<AfterHit>) -> Result<(), String> {
    match action {
        Delayed::Damage { unit, effect, damage } if is_alive(state, unit) => {
            state.add_damage(unit, damage, false)?;
            let losses = state.apply_damage(unit)?;
            after.push(AfterHit::Damage { unit, effect, losses });
        }
        Delayed::Reflected { mirror, unit, effect, damage } if is_alive(state, mirror) => {
            act_later(state, Delayed::Damage { unit, effect, damage }, after)?;
        }
        Delayed::Kill { unit, by_stone, number } if is_alive(state, unit) && number > 0 => {
            let losses = state.kill(unit, number)?;
            after.push(AfterHit::Killed { unit, by_stone, losses });
        }
        Delayed::Effect { unit, effect } if is_alive(state, unit) => {
            state.add_effect(unit, effect, 0)?;
            after.push(AfterHit::Effect { unit, effect });
        }
        // It died in the meantime.
        _ => {}
    }
    Ok(())
}

/// One die for every attacker; more than a hundred roll a hundred dice and the result is
/// scaled up. `wins` says which dice count.
fn successes(state: &mut BattleState, hit: &Hit, purpose: u32, wins: impl Fn(u32) -> bool) -> i32 {
    let dice = hit.strikers.min(100);
    let mut lucky = 0;
    for _ in 0..dice {
        if wins(state.roll(hit.victim.0, hit.striker.0, purpose)) {
            lucky += 1;
        }
    }
    if hit.strikers > 100 {
        (i64::from(lucky) * i64::from(hit.strikers) / 100) as i32
    } else {
        lucky
    }
}

fn is_alive(state: &BattleState, id: UnitId) -> bool {
    state.unit(id).is_some_and(|u| u.alive())
}

fn has_ability(state: &BattleState, id: UnitId, ability: u8) -> bool {
    state.unit(id).is_some_and(|u| u.abilities().contains(&ability))
}

fn has_effect(state: &BattleState, id: UnitId, effect: u8) -> bool {
    strength(state, id, effect).is_some()
}

fn strength(state: &BattleState, id: UnitId, effect: u8) -> Option<i32> {
    Some(state.unit(id)?.effect(effect)?.strength)
}

/// What is left of an effect's damage after the target's resistance.
fn resisted(state: &BattleState, target: UnitId, effect: u8, damage: i32) -> i32 {
    let school = state.spells().get(effect).and_then(|r| r.school);
    state.unit(target).map_or(0, |unit| damage_through_resistance(unit, school, damage))
}
