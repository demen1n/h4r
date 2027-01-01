//! The melee attack and the shot commands on a [`BattleState`]: the plan from `battle::melee`
//! (who strikes, in what order), the retaliation check from `battle::retaliation`,
//! and the damage chain `attack_hit` → `add_damage` → `apply_damage`.
//!
//! What is *not* here yet (all of it is an input the caller gives, or a plain
//! default, never a guess about the exe):
//!
//! - the approach and `moved` from pathfinding (#62): the caller says how far the
//!   attacker moved;
//! - the martyr redirect;
//! - the creature abilities and effects of each stack: the table has no ability
//!   lists in `CreatureStats`, so the caller passes them in [`StackRules`].

use crate::abilities;
use crate::battle::after_hit::{poison_from_hit, resolve_hits, AfterHit, Hit};
use crate::battle::area_strike::{others_struck, spread, Spread};
use crate::battle::fire_field::{position_in_sixteenths, ShotRules};
use crate::battle::luck::TargetLuck;
use crate::battle::melee::{
    abilities as melee_abilities, number_of_attacks, plan_melee_attack, plan_ranged_attack, AttackCount,
    Continuation, MeleeSituation, RangedSituation, ReturnFire, Striker,
};
use crate::battle::retaliation::{
    can_retaliate, can_shoot, effects as retaliation_effects, Footprint, RetaliationCheck,
};
use crate::battle::shooting::footprint_center;
use crate::battle::state::{BattleState, Losses, UnitId, UnitKind};
use crate::battle::unit_effects::{attack_with_effects, damage_with_effects, defense_with_effects, Surroundings};
use crate::effects::effect;
use crate::damage::{
    attack_hit, creature_defense_bonus, creature_offense, tenth, Attacker, Defender, HitOptions, School,
};

/// What the rules know about one stack beyond its table stats.
#[derive(Debug, Clone)]
pub struct StackRules {
    /// Numbers of the game's creature ability enum.
    pub abilities: Vec<u8>,
    /// Effects on the stack besides those the battle state keeps
    /// ([`crate::battle::unit_effects`]), for fixtures; normally empty.
    pub effects: Vec<u16>,
    /// The school of the creature (its alignment), for wards.
    pub school: School,
}

impl StackRules {
    /// A unit's own abilities and school (its alignment).
    pub fn of_unit(battle: &BattleState, id: UnitId) -> StackRules {
        let unit = battle.unit(id);
        let school = match unit.map(|u| u.alignment()) {
            Some(0) => School::Life,
            Some(1) => School::Order,
            Some(2) => School::Death,
            Some(3) => School::Chaos,
            Some(4) => School::Nature,
            _ => School::Might,
        };
        let abilities = unit.map_or(Vec::new(), |u| u.abilities().to_vec());
        StackRules { abilities, effects: Vec::new(), school }
    }
}

/// The effects on a unit, as the rules of attack want them.
pub(super) fn effects_of(battle: &BattleState, id: UnitId) -> Vec<u16> {
    battle.unit(id).map_or(Vec::new(), |u| u.effect_ids().into_iter().map(u16::from).collect())
}

/// The rules of a stack with the effects that are on it right now: a blow may have put new
/// ones on since the attack began.
fn with_effects(battle: &BattleState, id: UnitId, rules: &StackRules) -> StackRules {
    let mut effects = effects_of(battle, id);
    effects.extend(&rules.effects);
    StackRules { effects, ..rules.clone() }
}

impl Default for StackRules {
    fn default() -> Self {
        Self { abilities: Vec::new(), effects: Vec::new(), school: School::Might }
    }
}

/// Inputs of one melee attack that the battle state does not hold.
#[derive(Debug, Clone, Default)]
pub struct MeleeContext {
    pub attacker: StackRules,
    pub target: StackRules,
    /// How far the attacker moved this turn (`charging` and the target's first
    /// strike look at it; see `MeleeSituation::moved`).
    pub moved: i32,
}

/// One strike that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrikeReport {
    pub by: Striker,
    /// The same two as units: whose blow it was and who took it.
    pub striker: UnitId,
    pub victim: UnitId,
    pub retaliation: bool,
    /// The blow fell at the same moment as the one before it in the report.
    pub simultaneous: bool,
    /// Damage the victim accepted (can be less than rolled).
    pub damage: i32,
    /// The victim blocked the hit ([`crate::battle::block`]).
    pub blocked: bool,
    /// What the victim's luck did to the damage.
    pub luck: TargetLuck,
    pub losses: Losses,
    /// Everybody else the same blow hit: breath, hydra, three heads
    /// ([`crate::battle::area_strike`]), an area shot. They don't strike back.
    pub others: Vec<Struck>,
    /// The point (1/16 of a cell) an area shot fell on ([`crate::battle::area_shot`]).
    /// `None`: it was meant for the victim itself.
    pub fell_on: Option<(i32, i32)>,
    /// What the blow did besides ([`crate::battle::after_hit`]). For two simultaneous
    /// blows all of it is in the second.
    pub after: Vec<AfterHit>,
}

/// One unit hit by a blow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Struck {
    pub victim: UnitId,
    pub damage: i32,
    pub blocked: bool,
    pub luck: TargetLuck,
    pub losses: Losses,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MeleeReport {
    pub strikes: Vec<StrikeReport>,
}

/// Everything one strike needs, copied out of the state so the dice can borrow it.
struct Fighter {
    id: UnitId,
    attacker: Attacker,
    defender: Defender,
}

fn fighter(state: &BattleState, id: UnitId, rules: &StackRules, ranged: bool) -> Result<Fighter, String> {
    let rules = with_effects(state, id, rules);
    let unit = state.unit(id).ok_or("unknown battle unit")?;
    let (damage_low, damage_high, offense, defense_basic, defense_bonus, defense_reduction) = match &unit.kind {
        UnitKind::Creature { stats, .. } => (
            stats.damage_low,
            stats.damage_high,
            creature_offense(stats.attack, ranged, &rules.abilities),
            tenth(stats.defense),
            creature_defense_bonus(ranged, &rules.abilities),
            1.0,
        ),
        UnitKind::Hero { stats, .. } => (
            stats.damage_low,
            stats.damage_high,
            stats.attack.of(ranged),
            stats.defense.of(ranged),
            1.0,
            stats.defense_reduction.of(ranged),
        ),
    };
    let effects: Vec<u8> = rules.effects.iter().filter_map(|&e| u8::try_from(e).ok()).collect();
    let (damage_low, damage_high) = damage_with_effects(damage_low, damage_high, &effects);
    let aura = state.aura(id);
    let around = Surroundings {
        attack: aura.attack,
        defense: aura.defense,
        footing: state.footing(id),
        in_tower: state.tower_of(id).is_some(),
        at_sea: false, // battles at sea: #197
    };
    let offense = attack_with_effects(offense, ranged, &around, &effects);
    // The stance and the effects change the defense itself (`1f1a80`), not the separate
    // bonus that `defense_reduction` can cancel: a hero's skill doesn't help against them.
    let defense_basic = defense_with_effects(defense_basic, ranged, state.is_defending(id), &around, &effects);
    let total = unit.total_hits().ok_or("stack has no hit points")?;
    Ok(Fighter {
        id,
        attacker: Attacker {
            id: id.0,
            number: unit.body.count,
            damage_low,
            damage_high,
            offense,
            defense_reduction,
            school: rules.school,
            abilities: rules.abilities.clone(),
            giant_bonus_effect: effects.contains(&effect::SLAYER),
        },
        defender: Defender {
            id: id.0,
            defense_basic,
            defense_bonus,
            abilities: rules.abilities.clone(),
            // The wards against the other schools are among the abilities.
            warded_against: [(effect::PROTECTION_FROM_ORDER, School::Order), (effect::PROTECTION_FROM_NATURE, School::Nature)]
                .into_iter()
                .filter(|(ward, _)| effects.contains(ward))
                .map(|(_, school)| school)
                .collect(),
            // `1f60f0`: a creature of the fourth level.
            giant: matches!(&unit.kind, UnitKind::Creature { stats, .. } if stats.level >= 4),
            total_hit_points: total,
        },
    })
}

/// Roll one strike's damage (the dice go through the battle, so they are logged).
/// Nothing is applied yet: simultaneous strikes both roll before any loss.
///
/// The exe passes the damage roll whether a castle wall stands between the two
/// (`1701f0` from the striker's center to the victim's, [`crate::battle::wall_line`]).
fn roll_strike(state: &mut BattleState, from: &Fighter, to: &Fighter, moved: i32) -> Result<i32, String> {
    let (start, end) = (footprint(state, from.id)?.center(), footprint(state, to.id)?.center());
    let (across_wall, wall_multiplier) = state.across_wall(start, end);
    Ok(roll_hit(state, from, to, HitOptions { moved, across_wall, wall_multiplier, ..HitOptions::default() }))
}

/// The gate as the victim of a blow: what its own methods answer (`155c90`, `23d420`).
pub(super) fn gate_defender(id: u32, left: i32) -> Defender {
    Defender {
        id,
        defense_basic: 1.,
        defense_bonus: 1.,
        abilities: vec![abilities::MECHANICAL],
        warded_against: Vec::new(),
        giant: false,
        total_hit_points: left,
    }
}

/// The damage of a blow on a castle gate with this ID, its middle (in 1/16 of a cell) and the
/// hits it has left. The closed gate itself is a wall in the way.
pub(super) fn roll_gate_blow(
    state: &mut BattleState,
    striker: UnitId,
    (id, middle, left): (u32, (i32, i32), i32),
    moved: i32,
) -> Result<i32, String> {
    let from = fighter(state, striker, &StackRules::of_unit(state, striker), false)?;
    let (across_wall, wall_multiplier) = state.across_wall(footprint(state, striker)?.center(), middle);
    // The attacker's half is of no use: the gate never strikes.
    let gate = Fighter { id: UnitId(id), attacker: from.attacker.clone(), defender: gate_defender(id, left) };
    Ok(roll_hit(state, &from, &gate, HitOptions { moved, across_wall, wall_multiplier, ..HitOptions::default() }))
}

/// One blow up to the pending damage: the victim, then everybody else it reaches
/// (`16cfa0`, `16da90`), each with its own roll. The victim's hit comes first.
/// `blocked`: the victim's block die, thrown before the blow. An arc blow (`16cfa0`)
/// throws the dice of everybody it reaches itself, the victim's once more.
fn blow(
    state: &mut BattleState,
    from: &Fighter,
    to: &Fighter,
    from_rules: &StackRules,
    moved: i32,
    blocked: bool,
) -> Result<Vec<Hit>, String> {
    let blocked = if matches!(spread(&from_rules.abilities), Some(Spread::Arc { .. })) { state.roll_block(to.id) } else { blocked };
    let others = others_struck(state, from.id, to.id, &from_rules.abilities);
    let damage = roll_strike(state, from, to, moved)?;
    let mut hits = vec![melee_hit(state, from, to.id, damage, blocked)?];
    for id in others {
        let other = fighter(state, id, &StackRules::of_unit(state, id), false)?;
        let blocked = state.roll_block(id);
        let damage = roll_strike(state, from, &other, moved)?;
        hits.push(melee_hit(state, from, id, damage, blocked)?);
    }
    Ok(hits)
}

/// The end of the damage routine (`175ea0`): a blocked hit does nothing, any other goes
/// through the victim's luck.
fn melee_hit(
    state: &mut BattleState,
    from: &Fighter,
    victim: UnitId,
    damage: i32,
    blocked: bool,
) -> Result<Hit, String> {
    let luck = state.luck(victim);
    let (damage, luck) = if blocked {
        (0, TargetLuck::Normal)
    } else {
        state.add_damage_with_luck(victim, from.id, damage, false, luck)?
    };
    let hit = Hit { striker: from.id, victim, damage, blocked, luck, strikers: from.attacker.number, ranged: false };
    poison_from_hit(state, &hit)?;
    Ok(hit)
}

/// The victims of one blow with their losses: the main one, then the others.
fn struck(hits: &[Hit], losses: &[Losses]) -> (Struck, Vec<Struck>) {
    let mut all: Vec<Struck> = hits
        .iter()
        .zip(losses)
        .map(|(h, &losses)| Struck { victim: h.victim, damage: h.damage, blocked: h.blocked, luck: h.luck, losses })
        .collect();
    let main = all.remove(0); // a blow always has its victim first
    (main, all)
}

fn roll_hit(state: &mut BattleState, from: &Fighter, to: &Fighter, options: HitOptions) -> i32 {
    // The per-step log of the damage chain is for debugging; the battle log
    // keeps the dice.
    let mut steps = Vec::new();
    attack_hit(&from.attacker, &to.defender, &options, state, &mut steps)
}

fn footprint(state: &BattleState, id: UnitId) -> Result<Footprint, String> {
    let position = state
        .unit(id)
        .and_then(|u| u.position)
        .ok_or("both stacks must be deployed")?;
    // The check works in 16ths of a cell.
    Ok(Footprint {
        position: state.exact_corner(position),
        size: i32::from(position.size),
    })
}

fn creature_shots(state: &BattleState, id: UnitId) -> i32 {
    state.unit(id).map_or(0, |u| u.body.shots)
}

/// Run a whole melee attack of `attacker` on `target`, in the order the exe
/// uses (`decomp/melee_attack.md`): the plan, the strikes (a retaliation is
/// simultaneous unless first strike says otherwise), the delayed retaliation,
/// then the attacker's extra strikes, which are never answered.
///
/// The retaliation flag is set on the target the way the exe does it. A stack
/// that dies stops the exchange; its answer is lost only if it died before it
/// could strike (simultaneous strikes both happen).
pub fn melee_attack(
    state: &mut BattleState,
    attacker: UnitId,
    target: UnitId,
    ctx: &MeleeContext,
) -> Result<MeleeReport, String> {
    let (a_unit, t_unit) = (
        state.unit(attacker).ok_or("unknown attacker")?,
        state.unit(target).ok_or("unknown target")?,
    );
    if a_unit.has_friend(t_unit) {
        return Err("a stack cannot attack a friend".into());
    }
    if !a_unit.alive() || !t_unit.alive() {
        return Err("both stacks must be alive".into());
    }
    let (attacker_now, target_now) =
        (with_effects(state, attacker, &ctx.attacker), with_effects(state, target, &ctx.target));
    let attacks = number_of_attacks(&AttackCount {
        ranged: false,
        abilities: &ctx.attacker.abilities,
        effects: &attacker_now.effects,
        shots: creature_shots(state, attacker),
    });
    // The target's block die is thrown whether or not it can answer; the attacker's only
    // if it will be struck back (`16ede0`).
    let target_blocks = state.roll_block(target);
    let flag = state.retaliation_flag(target).ok_or("unknown target")?;
    let can_answer = can_retaliate(&RetaliationCheck {
        n: 1,
        ranged: false,
        target_flag: flag,
        target_effects: &target_now.effects,
        target_strength_9a: strength(state, target, effect::STUN),
        target_strength_ba: strength(state, target, effect::FROZEN),
        target_abilities: &ctx.target.abilities,
        attacker_abilities: &ctx.attacker.abilities,
        attacker_effects: &attacker_now.effects,
        attacker: footprint(state, attacker)?,
        target: footprint(state, target)?,
        ..Default::default()
    });
    let attacker_blocks = can_answer && state.roll_block(attacker);
    let target_can_act = can_act(state, target, &ctx.target);
    let plan = plan_melee_attack(&MeleeSituation {
        can_retaliate: can_answer,
        attacker_abilities: &ctx.attacker.abilities,
        defender_abilities: &ctx.target.abilities,
        defender_can_act: target_can_act,
        attacker_blocks,
        defender_blocks: target_blocks,
        moved: ctx.moved,
        attacks,
    });
    let unlimited = !plan.mark_retaliated.unwrap_or(true);
    if let Some(value) = plan.mark_retaliated {
        state.set_retaliated(target, value)?;
    }

    let mut report = MeleeReport::default();
    // The plan's own strikes: one alone, or two together.
    let rolled: Vec<(Striker, bool, bool)> = plan
        .strikes
        .iter()
        .map(|s| (s.by, s.sequential, s.retaliation))
        .collect();
    let simultaneous = rolled.len() == 2;
    if simultaneous {
        // Both roll against the stacks as they stand, then both are applied.
        // Each striker turns toward its victim (`16e520` → `1684a0`).
        face(state, attacker, target)?;
        face(state, target, attacker)?;
        let a = fighter(state, attacker, &ctx.attacker, false)?;
        let t = fighter(state, target, &ctx.target, false)?;
        let by_attacker = blow(state, &a, &t, &ctx.attacker, ctx.moved, target_blocks)?;
        let by_target = blow(state, &t, &a, &ctx.target, 0, attacker_blocks)?;
        let blows = [
            (Striker::Attacker, attacker, target, by_attacker, false),
            (Striker::Defender, target, attacker, by_target, true),
        ];
        let all: Vec<Hit> = blows.iter().flat_map(|b| b.3.iter().copied()).collect();
        let (losses, mut after) = resolve_hits(state, &all)?;
        let mut losses = losses.as_slice();
        for (by, striker, victim, hits, second) in blows {
            let (mine, rest) = losses.split_at(hits.len());
            losses = rest;
            let (main, others) = struck(&hits, mine);
            report.strikes.push(StrikeReport {
                by,
                striker,
                victim,
                retaliation: second,
                simultaneous: second,
                damage: main.damage,
                blocked: main.blocked,
                luck: main.luck,
                losses: main.losses,
                others,
                fell_on: None,
                after: if second { std::mem::take(&mut after) } else { Vec::new() },
            });
        }
    } else if let Some(&(by, _, retaliation)) = rolled.first() {
        let blocked = if by == Striker::Attacker { target_blocks } else { attacker_blocks };
        strike(state, &mut report, attacker, target, ctx, (by, retaliation), blocked)?;
    }

    match plan.then {
        Continuation::EndMeleeAttack { strikes_left } => {
            extra_strikes(state, &mut report, attacker, target, ctx, strikes_left)?;
        }
        Continuation::BeginRetaliation => {
            // The target answers now if it is still alive and able to act.
            let alive = state.unit(target).is_some_and(|u| u.alive())
                && state.unit(attacker).is_some_and(|u| u.alive());
            if alive && can_act(state, target, &ctx.target) {
                state.set_retaliated(target, !unlimited)?;
                strike(state, &mut report, attacker, target, ctx, (Striker::Defender, true), attacker_blocks)?;
            }
            extra_strikes(state, &mut report, attacker, target, ctx, attacks - 1)?;
        }
    }
    Ok(report)
}

/// "Can act" without the alive part (rva `155ea0`): none of the effects 0x0b, 0xba, 0x9a.
pub(super) fn can_act(state: &BattleState, id: UnitId, rules: &StackRules) -> bool {
    !with_effects(state, id, rules).effects.iter().any(|e| {
        *e == 0x0b || *e == retaliation_effects::INCAPACITATING_BA || *e == retaliation_effects::INCAPACITATING_9A
    })
}

fn strength(state: &BattleState, id: UnitId, effect: u8) -> i32 {
    state.unit(id).and_then(|u| u.effect(effect)).map_or(0, |e| e.strength)
}

fn alive(state: &BattleState, id: UnitId) -> bool {
    state.unit(id).is_some_and(|u| u.alive())
}

/// One strike on its own: roll, add the damage, turn it into losses.
fn strike(
    state: &mut BattleState,
    report: &mut MeleeReport,
    attacker: UnitId,
    target: UnitId,
    ctx: &MeleeContext,
    (by, retaliation): (Striker, bool),
    blocked: bool,
) -> Result<(), String> {
    let (from, to, from_rules, to_rules, moved) = match by {
        Striker::Attacker => (attacker, target, &ctx.attacker, &ctx.target, ctx.moved),
        Striker::Defender => (target, attacker, &ctx.target, &ctx.attacker, 0),
    };
    if !state.unit(from).is_some_and(|u| u.alive()) || !state.unit(to).is_some_and(|u| u.alive()) {
        return Ok(());
    }
    face(state, from, to)?;
    let f = fighter(state, from, from_rules, false)?;
    let t = fighter(state, to, to_rules, false)?;
    let hits = blow(state, &f, &t, from_rules, moved, blocked)?;
    let (losses, after) = resolve_hits(state, &hits)?;
    let (main, others) = struck(&hits, &losses);
    report.strikes.push(StrikeReport {
        by,
        striker: from,
        victim: to,
        retaliation,
        simultaneous: false,
        damage: main.damage,
        blocked: main.blocked,
        luck: main.luck,
        losses: main.losses,
        others,
        fell_on: None,
        after,
    });
    Ok(())
}

/// A striker turns toward its victim before the blow: the strike animation (`16e520`)
/// takes the direction from the striker's center to the victim's (`1684a0`).
fn face(state: &mut BattleState, who: UnitId, whom: UnitId) -> Result<(), String> {
    let facing = state.facing_toward(who, whom)?;
    state.turn(who, facing)
}

/// The attacker's further strikes: nobody answers them, but the target may block each.
fn extra_strikes(
    state: &mut BattleState,
    report: &mut MeleeReport,
    attacker: UnitId,
    target: UnitId,
    ctx: &MeleeContext,
    count: i32,
) -> Result<(), String> {
    for _ in 0..count.max(0) {
        if !can_act(state, attacker, &ctx.attacker) || !alive(state, target) {
            break;
        }
        let blocked = state.roll_block(target);
        strike(state, report, attacker, target, ctx, (Striker::Attacker, false), blocked)?;
    }
    Ok(())
}

/// `unlimited_shots`: a shot costs nothing (checked before the shots field is decreased).
pub const UNLIMITED_SHOTS: u8 = 0x4f;

/// Inputs of one shot that the battle state does not hold.
#[derive(Debug, Clone, Default)]
pub struct ShotContext {
    pub attacker: StackRules,
    pub target: StackRules,
    /// The distance penalty from [`crate::battle::shooting::shot_range_penalty`];
    /// 0 means the shot cannot be made. The caller supplies the battlefield view
    /// that function needs.
    pub penalty: i32,
    /// The target's luck number for its luck roll (#66).
    pub target_luck: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShotReport {
    pub strike: StrikeReport,
}

/// One shot of `attacker` at `target`, the order of the exe's damage routine
/// (rva `175ea0`, ranged branch, `decomp/shooting.md`):
///
/// ```text
/// one shot fewer unless unlimited_shots (rva 168933, in the shot animation's start)
/// damage = attack_hit(ranged, moved 0, normal luck)
/// if penalty > 1: damage /= penalty          // truncating
/// damage = max(damage, 1)
/// accepted = add_damage(damage, luck roll of the target: yes, permanent: no)
/// then the losses
/// ```
///
/// Before the damage the shooter turns toward the target: the shot animation
/// (`168ae0` → `168720`, action `ranged`) takes the direction `11ede0` from the
/// shooter's footprint center to the center of what the shot hits, both in 1/16 of a
/// cell — the same direction as [`BattleState::facing_toward`] (the centers differ
/// from `1684a0`'s only by a power-of-two scale). The exe aims at the object the line
/// of fire actually hits (`16fe00`), which can be an obstacle in the way; here the
/// target is always the stack, a blocked line isn't modelled.
///
/// This is one shot alone, never answered. A whole ranged attack — the number of
/// shots, the target shooting back — is [`ranged_attack`].
pub fn shoot(
    state: &mut BattleState,
    attacker: UnitId,
    target: UnitId,
    ctx: &ShotContext,
) -> Result<ShotReport, String> {
    check_shot(state, attacker, target, ctx.penalty)?;
    let hit = fire(state, attacker, target, &ctx.attacker, &ctx.target, ctx.penalty, ctx.target_luck)?;
    let (losses, after) = land(state, hit)?;
    let strike = StrikeReport {
        by: Striker::Attacker,
        striker: attacker,
        victim: target,
        retaliation: false,
        simultaneous: false,
        damage: hit.damage,
        blocked: hit.blocked,
        luck: hit.luck,
        losses,
        others: Vec::new(),
        fell_on: None,
        after,
    };
    Ok(ShotReport { strike })
}

fn check_shot(state: &BattleState, attacker: UnitId, target: UnitId, penalty: i32) -> Result<(), String> {
    let (a_unit, t_unit) = (
        state.unit(attacker).ok_or("unknown attacker")?,
        state.unit(target).ok_or("unknown target")?,
    );
    if a_unit.has_friend(t_unit) {
        return Err("a stack cannot shoot a friend".into());
    }
    if !a_unit.alive() || !t_unit.alive() {
        return Err("both stacks must be alive".into());
    }
    if penalty <= 0 {
        return Err("the shot cannot be made".into());
    }
    if creature_shots(state, attacker) <= 0 {
        return Err("the stack has no shots left".into());
    }
    Ok(())
}

/// One shot up to the pending damage: spend the shot, turn, roll, divide by the
/// penalty, the victim's luck roll, `add_damage`. Losses are not applied here, so two
/// shots fired together both roll against whole stacks.
fn fire(
    state: &mut BattleState,
    from: UnitId,
    to: UnitId,
    from_rules: &StackRules,
    to_rules: &StackRules,
    penalty: i32,
    victim_luck: i32,
) -> Result<Hit, String> {
    if !from_rules.abilities.contains(&UNLIMITED_SHOTS) {
        state.spend_shot(from)?;
    }
    face(state, from, to)?;
    shot_at(state, from, to, from_rules, to_rules, penalty, victim_luck)
}

/// What one shot does to one unit (`175ea0`), pending: the damage, the block, the luck.
fn shot_at(
    state: &mut BattleState,
    from: UnitId,
    to: UnitId,
    from_rules: &StackRules,
    to_rules: &StackRules,
    penalty: i32,
    victim_luck: i32,
) -> Result<Hit, String> {
    let f = fighter(state, from, from_rules, true)?;
    let t = fighter(state, to, to_rules, true)?;
    let blocked = state.roll_block(to);
    let mut damage = roll_hit(state, &f, &t, HitOptions { ranged: true, ..HitOptions::default() });
    // `cmp ecx, 1; jle`: a penalty of 0 or 1 doesn't divide (a shot back needs no aim).
    if penalty > 1 {
        damage /= penalty;
    }
    damage = damage.max(1);
    let (damage, luck) = if blocked {
        (0, TargetLuck::Normal)
    } else {
        state.add_damage_with_luck(to, from, damage, false, victim_luck)?
    };
    let hit = Hit { striker: from, victim: to, damage, blocked, luck, strikers: f.attacker.number, ranged: true };
    poison_from_hit(state, &hit)?;
    Ok(hit)
}

/// One area shot up to the pending damage (`169130`): everybody in the circle takes a roll
/// of his own, with his own distance penalty, and then the shot is spent. Whoever is
/// hidden behind another has no penalty at all: the line of fire doesn't reach him, and a
/// penalty of 0 doesn't divide.
fn fire_area(
    state: &mut BattleState,
    from: UnitId,
    from_rules: &StackRules,
    point: (i32, i32),
) -> Result<Vec<Hit>, String> {
    let blast = state.blast(from).ok_or("this unit doesn't shoot at areas")?;
    let mut hits = Vec::new();
    for victim in state.caught_in(blast, point) {
        let to_rules = StackRules::of_unit(state, victim);
        let penalty = {
            let abilities = |id| StackRules::of_unit(state, id).abilities;
            let effects = |id| effects_of(state, id);
            state.shot_penalty(from, victim, &ShotRules { abilities: &abilities, effects: &effects })?
        };
        let luck = state.luck(victim);
        hits.push(shot_at(state, from, victim, from_rules, &to_rules, penalty, luck)?);
    }
    if !from_rules.abilities.contains(&UNLIMITED_SHOTS) {
        state.spend_shot(from)?;
    }
    let facing = state.facing_to_point(from, point)?;
    state.turn(from, facing)?;
    Ok(hits)
}

/// The report of one shot from what it hit; `None` if that was nobody.
fn shot_report(
    by: Striker,
    (retaliation, simultaneous): (bool, bool),
    fell_on: Option<(i32, i32)>,
    hits: &[Hit],
    losses: &[Losses],
    after: Vec<AfterHit>,
) -> Option<ShotReport> {
    let first = hits.first()?;
    let (main, others) = struck(hits, losses);
    let strike = StrikeReport {
        by,
        striker: first.striker,
        victim: main.victim,
        retaliation,
        simultaneous,
        damage: main.damage,
        blocked: main.blocked,
        luck: main.luck,
        losses: main.losses,
        others,
        fell_on,
        after,
    };
    Some(ShotReport { strike })
}

/// A whole ranged attack on an area (`1692d0`): `point` is where the shots fall, in 1/16 of
/// a cell. Nobody answers it, friends in the circle are hit as well. Further shots fall on
/// the same point while somebody is left there (`169930`).
pub fn area_attack(state: &mut BattleState, attacker: UnitId, point: (i32, i32)) -> Result<RangedReport, String> {
    let rules = StackRules::of_unit(state, attacker);
    let blast = state.blast(attacker).ok_or("this unit doesn't shoot at areas")?;
    if creature_shots(state, attacker) <= 0 {
        return Err("the stack has no shots left".into());
    }
    let attacks = number_of_attacks(&AttackCount {
        ranged: true,
        abilities: &rules.abilities,
        effects: &with_effects(state, attacker, &rules).effects,
        shots: creature_shots(state, attacker),
    });
    let mut report = RangedReport::default();
    for _ in 0..attacks {
        if !alive(state, attacker) || state.caught_in(blast, point).is_empty() {
            break;
        }
        let hits = fire_area(state, attacker, &rules, point)?;
        let (losses, after) = resolve_hits(state, &hits)?;
        report.shots.extend(shot_report(Striker::Attacker, (false, false), Some(point), &hits, &losses, after));
    }
    Ok(report)
}

/// A shot that fell alone: its losses and what else it did.
fn land(state: &mut BattleState, hit: Hit) -> Result<(Losses, Vec<AfterHit>), String> {
    let (losses, after) = resolve_hits(state, &[hit])?;
    Ok((losses[0], after))
}

/// Inputs of a whole ranged attack that the battle state does not hold.
#[derive(Debug, Clone, Default)]
pub struct RangedContext {
    pub attacker: StackRules,
    pub target: StackRules,
    /// The attacker's distance penalty against the target
    /// ([`crate::battle::shooting::shot_range_penalty`]); 0 means it can't shoot.
    pub penalty: i32,
    /// The same penalty for the target shooting back at the attacker. The exe divides
    /// only by a penalty above 1, so 0 here is a shot back at full damage.
    pub return_penalty: i32,
    /// Luck numbers of the two stacks, for the luck roll of whoever is hit (#66).
    pub attacker_luck: i32,
    pub target_luck: i32,
    /// The target's count in the battlefield's threat map (`10d200`): how many creatures
    /// threaten it ([`BattleState::threats_against`], `battle::threats`). Anything but 0
    /// keeps it from shooting back.
    pub target_threats: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RangedReport {
    /// Every shot in the order it was fired (a shot back has `retaliation` set).
    pub shots: Vec<ShotReport>,
}

/// A whole ranged attack of `attacker` on `target`, as the exe runs it
/// (`decomp/return_fire.md`; shot start `1693d0`, shot back `168d00`, the delayed
/// answer `169ca0`, the further shots `169930`):
///
/// - the number of shots is [`number_of_attacks`] for a ranged attack;
/// - the target shoots back once, if [`plan_ranged_attack`] allows it — usually
///   **together** with the first shot (both roll before any loss), after it with the
///   attacker's `ranged_first_strike`; shooting back sets the retaliation flag (not
///   with `unlimited_retaliation`) and costs the target a shot;
/// - the attacker's other shots follow while both stacks stand; nobody answers them.
///
/// Read from the disassembly, not executed against the exe. Not here: the line of
/// fire hitting something else on the way (the exe shoots back at whatever the line
/// from the target to the attacker meets first). A target that shoots at areas answers
/// with one around the attacker; as an attacker it goes through [`area_attack`].
pub fn ranged_attack(
    state: &mut BattleState,
    attacker: UnitId,
    target: UnitId,
    ctx: &RangedContext,
) -> Result<RangedReport, String> {
    check_shot(state, attacker, target, ctx.penalty)?;
    let shots_now = |state: &BattleState| {
        number_of_attacks(&AttackCount {
            ranged: true,
            abilities: &ctx.attacker.abilities,
            effects: &with_effects(state, attacker, &ctx.attacker).effects,
            shots: creature_shots(state, attacker),
        })
    };
    let attacks = shots_now(state);
    let retaliated = |state: &BattleState| -> Result<bool, String> {
        Ok(state.retaliation_flag(target).ok_or("unknown target")?.retaliated)
    };
    let target_can_shoot = |state: &BattleState| {
        can_shoot(&ctx.target.abilities, &with_effects(state, target, &ctx.target).effects, creature_shots(state, target), ctx.target_threats)
    };
    let target_can_act = can_act(state, target, &ctx.target);
    let plan = plan_ranged_attack(&RangedSituation {
        target_retaliated: retaliated(state)?,
        target_can_shoot: target_can_shoot(state),
        target_can_act,
        attacker_abilities: &ctx.attacker.abilities,
        target_abilities: &ctx.target.abilities,
    });
    let keep_flag = !ctx.target.abilities.contains(&melee_abilities::UNLIMITED_RETALIATION);
    let shot = |hit: Hit, losses: Losses, after| {
        shot_report(Striker::Attacker, (false, false), None, &[hit], &[losses], after)
    };
    // Where the target's shot back falls, if it shoots at areas: the attacker's middle.
    let back_at = match state.blast(target) {
        Some(_) => {
            let position = state.unit(attacker).and_then(|u| u.position).ok_or("the unit is not on the field")?;
            Some(footprint_center(position_in_sixteenths(position), i32::from(position.size)))
        }
        None => None,
    };
    let shoot_back = |state: &mut BattleState| match back_at {
        Some(point) => fire_area(state, target, &ctx.target, point),
        None => fire(state, target, attacker, &ctx.target, &ctx.attacker, ctx.return_penalty, ctx.attacker_luck)
            .map(|hit| vec![hit]),
    };

    let mut report = RangedReport::default();
    let further = match plan {
        ReturnFire::Simultaneous => {
            let to_target =
                fire(state, attacker, target, &ctx.attacker, &ctx.target, ctx.penalty, ctx.target_luck)?;
            state.set_retaliated(target, keep_flag)?;
            let back = shoot_back(state)?;
            let mut landed = vec![to_target];
            landed.extend(&back);
            let (losses, after) = resolve_hits(state, &landed)?;
            report.shots.extend(shot(to_target, losses[0], Vec::new()));
            report.shots.extend(shot_report(Striker::Defender, (true, true), back_at, &back, &losses[1..], after));
            attacks - 1
        }
        ReturnFire::None | ReturnFire::AfterFirstShot => {
            let hit =
                fire(state, attacker, target, &ctx.attacker, &ctx.target, ctx.penalty, ctx.target_luck)?;
            let (losses, after) = land(state, hit)?;
            report.shots.extend(shot(hit, losses, after));
            if plan == ReturnFire::None {
                attacks - 1
            } else {
                // `169ca0`: both stacks still stand and the target can act, then the
                // shot back checks everything again (`168d00`).
                if alive(state, attacker) && alive(state, target) && can_act(state, target, &ctx.target)
                    && !retaliated(state)?
                    && target_can_shoot(state)
                {
                    state.set_retaliated(target, keep_flag)?;
                    let back = shoot_back(state)?;
                    let (losses, after) = resolve_hits(state, &back)?;
                    report.shots.extend(shot_report(Striker::Defender, (true, false), back_at, &back, &losses, after));
                }
                // The count is taken again here, after the first shot was spent: with
                // fewer shots than attacks this is one less than the other paths give.
                shots_now(state) - 1
            }
        }
    };
    // `169930`: one more shot while the attacker stands; it stops when the target fell.
    for _ in 0..further.max(0) {
        if !alive(state, attacker) || !alive(state, target) {
            break;
        }
        let hit = fire(state, attacker, target, &ctx.attacker, &ctx.target, ctx.penalty, ctx.target_luck)?;
        let (losses, after) = land(state, hit)?;
        report.shots.extend(shot(hit, losses, after));
    }
    Ok(report)
}
