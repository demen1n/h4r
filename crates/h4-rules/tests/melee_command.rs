//! The melee command on a battle: simultaneous retaliation, the retaliation
//! flag, extra strikes and snapshot replay. Uses fixture stats, no game data.

use h4_rules::battle::melee::Striker;
use h4_rules::battle::melee_command::{
    melee_attack, ranged_attack, shoot, MeleeContext, RangedContext, ShotContext, StackRules, UNLIMITED_SHOTS,
};
use h4_rules::battle::state::{BattleState, UnitId, UnitPosition};
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::creatures::CreatureStats;
use h4_state::army::{Army, ArmyId, MapArmy, Stack, SLOTS};
use h4_state::Pos;

fn stats() -> Vec<CreatureStats> {
    vec![CreatureStats {
        keyword: "fixture".into(),
        name: "Fixture creature".into(),
        level: 1,
        hit_points: 10,
        damage_low: 2,
        damage_high: 4,
        attack: 4,
        defense: 4,
        speed: 6,
        movement: 20,
        shots: 8,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 10,
        alignment: 0,
        experience: 7,
    }]
}

fn army(id: u32, count: i32) -> MapArmy {
    MapArmy {
        id: ArmyId(id),
        owner: Some(0),
        at: Pos { level: 0, row: 3, col: 4 },
        army: Army::of(&[Stack { creature: 0, count }]),
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None,
    }
}

fn battle(attackers: i32, defenders: i32) -> (BattleState, UnitId, UnitId) {
    let mut state = BattleState::from_armies(
        &army(10, attackers),
        &army(20, defenders),
        &stats(),
        BattlefieldGrid::standard(CellSurface::default()),
        4321,
    )
    .unwrap();
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    state.deploy(ids[0], UnitPosition { at: (48, 48), size: 1 }).unwrap();
    state.deploy(ids[1], UnitPosition { at: (49, 48), size: 1 }).unwrap();
    (state, ids[0], ids[1])
}

#[test]
fn a_plain_attack_is_answered_once_and_both_sides_lose_creatures() {
    let (mut state, a, t) = battle(20, 20);
    let report = melee_attack(&mut state, a, t, &MeleeContext { moved: 10, ..Default::default() }).unwrap();
    assert_eq!(report.strikes.len(), 2);
    assert_eq!(report.strikes[0].by, Striker::Attacker);
    assert!(report.strikes[1].retaliation);
    assert!(report.strikes.iter().all(|s| s.damage > 0));
    // The answer came from the whole stack: both lost something.
    assert!(state.unit(t).unwrap().total_hits().unwrap() < 200);
    assert!(state.unit(a).unwrap().total_hits().unwrap() < 200);
    assert!(state.retaliation_flag(t).unwrap().retaliated);
}

#[test]
fn a_second_attack_in_the_same_round_is_not_answered() {
    let (mut state, a, t) = battle(20, 20);
    melee_attack(&mut state, a, t, &MeleeContext { moved: 10, ..Default::default() }).unwrap();
    let report = melee_attack(&mut state, a, t, &MeleeContext { moved: 10, ..Default::default() }).unwrap();
    assert_eq!(report.strikes.len(), 1);
}

#[test]
fn extra_strikes_come_after_the_answer_and_are_not_answered() {
    let (mut state, a, t) = battle(100, 100);
    let ctx = MeleeContext {
        moved: 10,
        attacker: StackRules { abilities: vec![0x46], ..Default::default() }, // strikes twice
        ..Default::default()
    };
    let report = melee_attack(&mut state, a, t, &ctx).unwrap();
    let who: Vec<_> = report.strikes.iter().map(|s| (s.by, s.retaliation)).collect();
    assert_eq!(
        who,
        [(Striker::Attacker, false), (Striker::Defender, true), (Striker::Attacker, false)]
    );
}

#[test]
fn a_stack_cannot_attack_its_own_side_or_a_dead_one() {
    let (mut state, a, t) = battle(1, 1);
    assert!(melee_attack(&mut state, a, a, &MeleeContext::default()).is_err());
    state.kill(t, 1).unwrap();
    assert!(melee_attack(&mut state, a, t, &MeleeContext::default()).is_err());
}

#[test]
fn the_flag_and_dice_survive_a_snapshot() {
    let (mut state, a, t) = battle(20, 20);
    melee_attack(&mut state, a, t, &MeleeContext { moved: 10, ..Default::default() }).unwrap();
    let mut loaded = BattleState::from_json(&state.to_json().unwrap()).unwrap();
    assert_eq!(loaded, state);
    let ctx = MeleeContext { moved: 10, ..Default::default() };
    let first = melee_attack(&mut state, t, a, &ctx).unwrap();
    let second = melee_attack(&mut loaded, t, a, &ctx).unwrap();
    assert_eq!(first, second);
}

#[test]
fn the_flag_is_forgotten_a_round_later_at_the_attackers_place_in_the_order() {
    use h4_rules::battle::initiative::InitiativeStats;
    let (mut state, a, t) = battle(20, 20);
    let stats = [
        (a, InitiativeStats { speed: 8, morale: 0 }),
        (t, InitiativeStats { speed: 6, morale: 0 }),
    ];
    state.begin_initiative_round(&stats).unwrap();
    assert_eq!(state.begin_next_turn().unwrap(), Some(a));
    melee_attack(&mut state, a, t, &MeleeContext { moved: 10, ..Default::default() }).unwrap();
    assert!(state.retaliation_flag(t).unwrap().retaliated);
    state.finish_turn().unwrap();
    // The target's own turn in the same round does not clear it.
    assert_eq!(state.begin_next_turn().unwrap(), Some(t));
    assert!(state.retaliation_flag(t).unwrap().retaliated);
    state.finish_turn().unwrap();
    assert_eq!(state.begin_next_turn().unwrap(), None);
    // Next round: it goes when the attacker's turn comes round again.
    state.begin_initiative_round(&stats).unwrap();
    assert_eq!(state.begin_next_turn().unwrap(), Some(a));
    assert!(!state.retaliation_flag(t).unwrap().retaliated);
}

#[test]
fn target_luck_rolls_one_logged_die_and_changes_the_accepted_damage() {
    use h4_rules::battle::luck::TargetLuck;
    use h4_rules::battle::state::CombatEvent;
    let (mut state, a, t) = battle(20, 20);
    // No hit, no die.
    assert_eq!(state.add_damage_with_luck(t, a, 0, false, 5).unwrap(), (0, TargetLuck::Normal));
    assert!(!state.events().iter().any(|e| matches!(e, CombatEvent::Rolled { purpose: 0x1b, .. })));
    // Luck 10 helps on every die (0..9): two thirds of 30.
    let (accepted, luck) = state.add_damage_with_luck(t, a, 30, false, 10).unwrap();
    assert_eq!((accepted, luck), (20, TargetLuck::Lucky));
    assert!(state.events().iter().any(
        |e| matches!(e, CombatEvent::Rolled { first, second, purpose: 0x1b, .. } if *first == t.0 && *second == a.0)
    ));
    // Luck -10 hurts on every die: one and a half times 30.
    let (accepted, luck) = state.add_damage_with_luck(a, t, 30, false, -10).unwrap();
    assert_eq!((accepted, luck), (45, TargetLuck::Unlucky));
}

fn shots_left(state: &BattleState, id: UnitId) -> i32 {
    state.unit(id).unwrap().body.shots
}

#[test]
fn a_shot_divides_the_damage_by_the_penalty_and_spends_one_shot() {
    let (state, a, t) = battle(20, 200);
    let hit = |penalty: i32| {
        let mut s = state.clone();
        let report = shoot(&mut s, a, t, &ShotContext { penalty, ..Default::default() }).unwrap();
        (report.strike.damage, shots_left(&s, a))
    };
    let (full, shots) = hit(1);
    assert!(full > 1);
    assert_eq!(shots, 7);
    // Same dice, so the same hit before the division (which truncates).
    assert_eq!(hit(2).0, (full / 2).max(1));
    assert_eq!(hit(4).0, (full / 4).max(1));
}

#[test]
fn a_shot_never_does_less_than_one_damage() {
    let (mut state, a, t) = battle(1, 200);
    let report = shoot(&mut state, a, t, &ShotContext { penalty: 1000, ..Default::default() }).unwrap();
    assert_eq!(report.strike.damage, 1);
}

#[test]
fn unlimited_shots_cost_nothing_and_a_refused_or_empty_shot_is_an_error() {
    let (mut state, a, t) = battle(20, 200);
    let unlimited = ShotContext {
        attacker: StackRules { abilities: vec![UNLIMITED_SHOTS], ..Default::default() },
        penalty: 1,
        ..Default::default()
    };
    shoot(&mut state, a, t, &unlimited).unwrap();
    assert_eq!(shots_left(&state, a), 8);
    // Penalty 0: the shot cannot be made, nothing is rolled or spent.
    let before = state.clone();
    assert!(shoot(&mut state, a, t, &ShotContext { penalty: 0, ..Default::default() }).is_err());
    assert_eq!(state, before);
    // Out of shots.
    for _ in 0..8 {
        shoot(&mut state, a, t, &ShotContext { penalty: 1, ..Default::default() }).unwrap();
    }
    assert!(shoot(&mut state, a, t, &ShotContext { penalty: 1, ..Default::default() }).is_err());
}

#[test]
fn a_shot_rolls_the_targets_luck_and_is_not_answered() {
    use h4_rules::battle::luck::TargetLuck;
    use h4_rules::battle::state::CombatEvent;
    let (mut state, a, t) = battle(20, 200);
    let ctx = ShotContext { penalty: 1, target_luck: 10, ..Default::default() };
    let report = shoot(&mut state, a, t, &ctx).unwrap();
    assert_eq!(report.strike.luck, TargetLuck::Lucky);
    assert!(state.events().iter().any(|e| matches!(e, CombatEvent::Rolled { purpose: 0x1b, .. })));
    // The shooter lost nothing and no retaliation flag was set.
    assert_eq!(state.unit(a).unwrap().total_hits(), Some(200));
    assert!(!state.retaliation_flag(t).unwrap().retaliated);
}

#[test]
fn a_shooter_turns_toward_its_target_before_the_damage() {
    use h4_rules::battle::state::CombatEvent;
    let (mut state, a, t) = battle(20, 200);
    // The attacker starts facing 0; the target stands one row further, direction 4.
    assert_eq!(state.unit(a).unwrap().facing, 0);
    assert_eq!(state.facing_toward(a, t), Ok(4));
    let target_facing = state.unit(t).unwrap().facing;
    shoot(&mut state, a, t, &ShotContext { penalty: 1, ..Default::default() }).unwrap();
    assert_eq!(state.unit(a).unwrap().facing, 4);
    assert_eq!(state.unit(t).unwrap().facing, target_facing, "the target doesn't turn");
    // The turn comes before the first roll of the hit.
    let events = state.events();
    let turned = events.iter().position(|e| matches!(e, CombatEvent::Turned { unit, facing: 4 } if *unit == a));
    let rolled = events.iter().position(|e| matches!(e, CombatEvent::Rolled { .. }));
    assert!(turned.unwrap() < rolled.unwrap());
}

// A whole ranged attack: the target shooting back (`decomp/return_fire.md`).

const RANGED: u8 = 0x33;
const RANGED_FIRST_STRIKE: u8 = 0x34;
const SHOOTS_TWICE: u8 = 0x3b;
const UNLIMITED_RETALIATION: u8 = 0x4e;

fn shooter(extra: &[u8]) -> StackRules {
    let mut abilities = vec![RANGED];
    abilities.extend_from_slice(extra);
    StackRules { abilities, ..Default::default() }
}

fn exchange(attacker: StackRules, target: StackRules) -> RangedContext {
    RangedContext { attacker, target, penalty: 1, return_penalty: 1, ..Default::default() }
}

#[test]
fn a_shooter_shoots_back_at_once_with_its_whole_stack() {
    let (mut state, a, t) = battle(20, 20);
    let report = ranged_attack(&mut state, a, t, &exchange(shooter(&[]), shooter(&[]))).unwrap();
    assert_eq!(report.shots.len(), 2);
    assert_eq!(report.shots[0].strike.by, Striker::Attacker);
    assert_eq!(report.shots[1].strike.by, Striker::Defender);
    assert!(report.shots[1].strike.retaliation);
    assert!(report.shots[1].strike.damage > 0);
    assert!(state.retaliation_flag(t).unwrap().retaliated);
    // Each side spent one shot.
    assert_eq!((shots_left(&state, a), shots_left(&state, t)), (7, 7));
}

#[test]
fn the_simultaneous_answer_rolls_against_the_stack_before_losses() {
    // A huge attacker would leave the target with almost nothing; the answer is still
    // as strong as from an untouched target.
    let (mut state, a, t) = battle(400, 20);
    let report = ranged_attack(&mut state, a, t, &exchange(shooter(&[]), shooter(&[]))).unwrap();
    assert_eq!(report.shots.len(), 2);
    assert!(!state.unit(t).unwrap().alive());
    assert!(report.shots[1].strike.damage >= 20 * 2, "20 creatures roll at least 2 each");
}

#[test]
fn only_one_shot_back_a_round_and_none_without_the_ranged_ability() {
    let (mut state, a, t) = battle(200, 200);
    let ctx = exchange(shooter(&[]), shooter(&[]));
    assert_eq!(ranged_attack(&mut state, a, t, &ctx).unwrap().shots.len(), 2);
    assert_eq!(ranged_attack(&mut state, a, t, &ctx).unwrap().shots.len(), 1);

    let (mut state, a, t) = battle(200, 200);
    let melee_target = exchange(shooter(&[]), StackRules::default());
    assert_eq!(ranged_attack(&mut state, a, t, &melee_target).unwrap().shots.len(), 1);
    assert!(!state.retaliation_flag(t).unwrap().retaliated);

    // A threatened shooter doesn't shoot back.
    let (mut state, a, t) = battle(200, 200);
    let threatened = RangedContext { target_threats: 1, ..exchange(shooter(&[]), shooter(&[])) };
    assert_eq!(ranged_attack(&mut state, a, t, &threatened).unwrap().shots.len(), 1);
}

#[test]
fn unlimited_retaliation_keeps_shooting_back() {
    let (mut state, a, t) = battle(200, 200);
    let ctx = exchange(shooter(&[]), shooter(&[UNLIMITED_RETALIATION]));
    for _ in 0..3 {
        assert_eq!(ranged_attack(&mut state, a, t, &ctx).unwrap().shots.len(), 2);
    }
    assert!(!state.retaliation_flag(t).unwrap().retaliated);
}

#[test]
fn ranged_first_strike_lands_before_the_answer() {
    // The attacker's first shot kills the target: no answer.
    let (mut state, a, t) = battle(400, 5);
    let ctx = exchange(shooter(&[RANGED_FIRST_STRIKE]), shooter(&[]));
    let report = ranged_attack(&mut state, a, t, &ctx).unwrap();
    assert_eq!(report.shots.len(), 1);
    assert!(!state.unit(t).unwrap().alive());
    assert_eq!(state.unit(a).unwrap().total_hits(), Some(4000));

    // The target survives: it answers after its losses.
    let (mut state, a, t) = battle(5, 200);
    let report = ranged_attack(&mut state, a, t, &ctx).unwrap();
    assert_eq!(report.shots.len(), 2);
    assert!(report.shots[1].strike.retaliation);
    assert!(report.shots[0].strike.losses.killed > 0 || report.shots[0].strike.damage > 0);

    // Both shoot first: back to the simultaneous answer.
    let (mut state, a, t) = battle(400, 5);
    let both = exchange(shooter(&[RANGED_FIRST_STRIKE]), shooter(&[RANGED_FIRST_STRIKE]));
    assert_eq!(ranged_attack(&mut state, a, t, &both).unwrap().shots.len(), 2);
}

#[test]
fn the_second_shot_comes_after_the_answer_and_is_not_answered() {
    let (mut state, a, t) = battle(200, 200);
    let report = ranged_attack(&mut state, a, t, &exchange(shooter(&[SHOOTS_TWICE]), shooter(&[]))).unwrap();
    let order: Vec<_> = report.shots.iter().map(|s| (s.strike.by, s.strike.retaliation)).collect();
    assert_eq!(
        order,
        [(Striker::Attacker, false), (Striker::Defender, true), (Striker::Attacker, false)]
    );
    assert_eq!(shots_left(&state, a), 6);
}

#[test]
fn ranged_first_strike_counts_the_shots_again_after_the_first() {
    // Two shots left, shoots twice: the simultaneous path shoots twice, the
    // first-strike path takes the count again after spending one and shoots once.
    let (mut base, a, t) = battle(20, 200);
    for _ in 0..6 {
        shoot(&mut base, a, t, &ShotContext { penalty: 1, ..Default::default() }).unwrap();
    }
    assert_eq!(shots_left(&base, a), 2);
    let mut plain = base.clone();
    let report = ranged_attack(&mut plain, a, t, &exchange(shooter(&[SHOOTS_TWICE]), StackRules::default())).unwrap();
    assert_eq!(report.shots.len(), 2);
    let mut first = base.clone();
    let ctx = exchange(shooter(&[SHOOTS_TWICE, RANGED_FIRST_STRIKE]), shooter(&[]));
    let report = ranged_attack(&mut first, a, t, &ctx).unwrap();
    let by: Vec<_> = report.shots.iter().map(|s| s.strike.by).collect();
    assert_eq!(by, [Striker::Attacker, Striker::Defender]);
}

mod heroes {
    use super::*;
    use h4_rules::hero_stats::{skill, starting_skills};
    use h4_state::army::{Hero, Slot};
    use std::collections::BTreeMap;

    /// A hero alone against the fixture's stack.
    fn hero_against(hero: Hero, defenders: i32) -> (BattleState, UnitId, UnitId) {
        let mut mine = army(10, 1);
        mine.army.slots[0] = Some(Slot::Hero(hero));
        let field = BattlefieldGrid::standard(CellSurface::default());
        let mut state = BattleState::from_armies(&mine, &army(20, defenders), &stats(), field, 4321).unwrap();
        let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
        state.deploy(ids[0], UnitPosition { at: (48, 48), size: 1 }).unwrap();
        state.deploy(ids[1], UnitPosition { at: (49, 48), size: 1 }).unwrap();
        (state, ids[0], ids[1])
    }

    fn rules(state: &BattleState, id: UnitId) -> StackRules {
        StackRules { abilities: state.unit(id).unwrap().abilities().to_vec(), ..Default::default() }
    }

    #[test]
    fn a_hero_strikes_and_is_answered() {
        // The fixture's defense is 4, 0.4 in the exe's units. A knight without combat
        // skills has attack 1.0, so 16..=24 damage becomes 40..=60.
        let knight = Hero { skills: starting_skills(0), ..Hero::new(0, true) };
        let (mut state, hero, stack) = hero_against(knight, 20);
        let ctx = MeleeContext { attacker: rules(&state, hero), moved: 10, ..Default::default() };
        let report = melee_attack(&mut state, hero, stack, &ctx).unwrap();
        assert_eq!(report.strikes.len(), 2);
        assert!((40..=60).contains(&report.strikes[0].damage), "{report:?}");
        // The answer: 20 creatures of 2..=4 with attack 0.4 against defense 1.0.
        assert!((16..=32).contains(&report.strikes[1].damage), "{report:?}");
        assert_eq!(state.unit(hero).unwrap().total_hits(), Some(100 - report.strikes[1].damage));
    }

    #[test]
    fn a_grandmaster_of_melee_strikes_first_and_twice() {
        let master = Hero { skills: BTreeMap::from([(skill::COMBAT, 4)]), ..Hero::new(10, true) };
        let (mut state, hero, stack) = hero_against(master, 50);
        let ctx = MeleeContext { attacker: rules(&state, hero), moved: 10, ..Default::default() };
        let report = melee_attack(&mut state, hero, stack, &ctx).unwrap();
        assert!(report.strikes.iter().filter(|s| s.by == Striker::Attacker).count() == 2);
        assert_eq!(report.strikes[0].by, Striker::Attacker);
    }

    #[test]
    fn an_archer_shoots_and_spends_shots() {
        let archer = Hero { skills: starting_skills(8), ..Hero::new(8, true) };
        let (mut state, hero, stack) = hero_against(archer, 20);
        let ctx = ShotContext { attacker: rules(&state, hero), penalty: 1, ..Default::default() };
        // Ranged attack 1.0 with basic archery: the same 40..=60, luck 0 changes nothing.
        let report = shoot(&mut state, hero, stack, &ctx).unwrap();
        assert!((40..=60).contains(&report.strike.damage), "{report:?}");
        assert_eq!(shots_left(&state, hero), 11);
    }

    #[test]
    fn enough_creatures_kill_a_hero() {
        let (mut state, hero, stack) = hero_against(Hero::new(3, false), 400);
        let ctx = MeleeContext { target: rules(&state, hero), moved: 10, ..Default::default() };
        melee_attack(&mut state, stack, hero, &ctx).unwrap();
        assert!(!state.unit(hero).unwrap().alive());
    }
}

/// The stack `t` defends and then `a` acts, with the dice as in any other call.
fn defended(defends: bool) -> (BattleState, UnitId, UnitId) {
    use h4_rules::battle::initiative::InitiativeStats;
    let (mut state, a, t) = battle(100, 100);
    // the defender is faster, so it has its turn first
    let speeds = [(a, 1), (t, 9)].map(|(id, speed)| (id, InitiativeStats { speed, morale: 0 }));
    state.begin_initiative_round(&speeds).unwrap();
    assert_eq!(state.begin_next_turn().unwrap(), Some(t));
    if defends {
        state.defend().unwrap();
    } else {
        state.finish_turn().unwrap();
    }
    assert_eq!(state.begin_next_turn().unwrap(), Some(a));
    (state, a, t)
}

#[test]
fn defending_reduces_damage_from_strikes_and_shots() {
    let strike = |defends, effects: Vec<u16>| {
        let (mut state, a, t) = defended(defends);
        let target = StackRules { effects, ..Default::default() };
        let ctx = MeleeContext { moved: 10, target, ..Default::default() };
        let report = melee_attack(&mut state, a, t, &ctx).unwrap();
        (report.strikes[0].damage, report.strikes[1].damage)
    };
    let (plain, answer) = strike(false, vec![]);
    let (stance, stance_answer) = strike(true, vec![]);
    let (better, _) = strike(true, vec![0x1f]);
    // the same dice against a defense 1.25 and 1.875 times as high
    assert_eq!(stance, (f64::from(plain) / 1.25) as i32);
    assert_eq!(better, (f64::from(plain) / 1.875) as i32);
    // the answer is struck at the attacker, who doesn't defend
    assert_eq!(answer, stance_answer);

    let shot = |defends| {
        let (mut state, a, t) = defended(defends);
        shoot(&mut state, a, t, &ShotContext { penalty: 1, ..Default::default() }).unwrap().strike.damage
    };
    assert_eq!(shot(true), (f64::from(shot(false)) / 1.25) as i32);
}

/// An attacker, the target next to it, another defender right behind the target, and beside
/// the target a friend of the attacker.
fn crowd() -> (BattleState, [UnitId; 4]) {
    let two = |id| MapArmy { army: Army::of(&[Stack { creature: 0, count: 50 }; 2]), ..army(id, 1) };
    let field = BattlefieldGrid::standard(CellSurface::default());
    let mut state = BattleState::from_armies(&two(10), &two(20), &stats(), field, 4321).unwrap();
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    for (id, at) in ids.iter().zip([(48, 48), (49, 49), (49, 48), (50, 48)]) {
        state.deploy(*id, UnitPosition { at, size: 1 }).unwrap();
    }
    (state, [ids[0], ids[1], ids[2], ids[3]])
}

fn attack_with(ability: u8) -> (BattleState, [UnitId; 4], Vec<Vec<UnitId>>) {
    let (mut state, ids) = crowd();
    let attacker = StackRules { abilities: vec![ability], ..Default::default() };
    let ctx = MeleeContext { moved: 10, attacker, ..Default::default() };
    let report = melee_attack(&mut state, ids[0], ids[2], &ctx).unwrap();
    let others = report.strikes.iter().map(|s| s.others.iter().map(|o| o.victim).collect()).collect();
    (state, ids, others)
}

#[test]
fn a_breath_goes_through_the_target_and_only_the_target_answers() {
    let (state, [_, friend, _, behind], others) = attack_with(0x09);
    assert_eq!(others, [vec![behind], vec![]]); // the blow, then the answer
    assert!(state.unit(behind).unwrap().total_hits().unwrap() < 500);
    assert_eq!(state.unit(friend).unwrap().total_hits(), Some(500));
}

#[test]
fn a_hydra_strikes_the_enemies_around_and_an_arc_breath_friends_too() {
    let (_, [_, _, _, behind], others) = attack_with(0x1d);
    assert_eq!(others[0], [behind]);
    let (state, [_, friend, target, behind], others) = attack_with(0x54);
    // Row by row: the friend stands a row nearer than the one behind.
    assert_eq!(others[0], [friend, behind]);
    for id in [friend, target, behind] {
        assert!(state.unit(id).unwrap().total_hits().unwrap() < 500);
    }
}
