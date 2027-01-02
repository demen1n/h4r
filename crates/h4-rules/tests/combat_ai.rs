//! The simple combat AI and the actions it chooses from. Runs without the game: the
//! creatures have made-up numbers under real ids, as abilities go by id.
use h4_rules::battle::action::{next_turn, options, perform, Action, ActionReport};
use h4_rules::battle::deployment::Formation;
use h4_rules::battle::move_command::AttackOrder;
use h4_rules::battle::state::{BattleState, UnitId, UnitPosition};
use h4_rules::battle::Side;
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::combat_ai::{decide, Decision, Rank};
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::Pos;

fn id(keyword: &str) -> usize {
    KEYWORDS.iter().position(|k| *k == keyword).unwrap()
}

fn creatures() -> Vec<CreatureStats> {
    KEYWORDS
        .iter()
        .map(|k| CreatureStats {
            keyword: k.to_string(),
            name: String::new(),
            level: 1,
            hit_points: 10,
            damage_low: 2,
            damage_high: 4,
            attack: 10,
            defense: 10,
            speed: 5,
            movement: 20,
            shots: if *k == "crossbowman" { 12 } else { 0 },
            spell_points: 0,
            spell_power: 0,
            weekly_growth: 10,
            alignment: 0,
            experience: 20,
        })
        .collect()
}

fn army(number: u32, stacks: &[(&str, i32)]) -> MapArmy {
    let stacks: Vec<Stack> = stacks.iter().map(|&(k, count)| Stack { creature: id(k), count }).collect();
    MapArmy {
        id: ArmyId(number),
        owner: None,
        at: Pos { level: 0, row: 0, col: 0 },
        army: Army::of(&stacks),
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None,
    }
}

fn battle(ours: &MapArmy, theirs: &MapArmy, seed: u32) -> BattleState {
    let field = BattlefieldGrid::standard(CellSurface::default());
    BattleState::from_armies(ours, theirs, &creatures(), field, seed).unwrap()
}

/// A battle with the units at these corners, all 4 cells wide, the first turn begun.
fn placed(ours: &[(&str, i32)], theirs: &[(&str, i32)], at: &[(i32, i32)]) -> BattleState {
    let mut battle = battle(&army(1, ours), &army(2, theirs), 7);
    let ids: Vec<UnitId> = battle.units().iter().map(|u| u.id).collect();
    for (id, &at) in ids.into_iter().zip(at) {
        battle.deploy(id, UnitPosition { at, size: 4 }).unwrap();
    }
    next_turn(&mut battle).unwrap();
    battle
}

/// Pass turns until this unit acts.
fn until_turn_of(battle: &mut BattleState, id: UnitId) {
    while battle.turns().active != Some(id) {
        battle.finish_turn().unwrap();
        next_turn(battle).unwrap();
    }
}

fn unit(battle: &BattleState, side: Side, slot: usize) -> UnitId {
    battle.units().iter().find(|u| u.side == side && u.slot == Some(slot)).unwrap().id
}

fn target(decision: &Decision) -> UnitId {
    match &decision.action {
        Action::Strike { target, .. } | Action::Shoot { target } => *target,
        other => panic!("not an attack: {other:?}"),
    }
}

#[test]
fn it_strikes_the_better_target_in_reach() {
    // Two neighbours: one orc about to die that can't answer afterwards, and forty.
    let mut b = placed(&[("squire", 10)], &[("orc", 1), ("orc", 40)], &[(50, 50), (50, 55), (50, 45)]);
    let me = unit(&b, Side::Attacker, 0);
    until_turn_of(&mut b, me);
    let decision = decide(&b).unwrap();
    assert_eq!(target(&decision), unit(&b, Side::Defender, 0), "{decision:?}");
    assert_eq!(decision.considered[0].rank, Rank::Attack);
    assert!(decision.considered[0].score > decision.considered[1].score);
}

#[test]
fn a_shooter_shoots_from_afar_and_strikes_when_threatened() {
    let mut b = placed(&[("crossbowman", 10)], &[("orc", 10)], &[(70, 50), (40, 50)]);
    let me = unit(&b, Side::Attacker, 0);
    until_turn_of(&mut b, me);
    assert!(matches!(decide(&b).unwrap().action, Action::Shoot { .. }));

    let mut b = placed(&[("crossbowman", 10)], &[("orc", 10)], &[(50, 50), (45, 50)]);
    let me = unit(&b, Side::Attacker, 0);
    until_turn_of(&mut b, me);
    assert!(options(&b).unwrap().shots.is_empty());
    assert!(matches!(decide(&b).unwrap().action, Action::Strike { .. }));
}

#[test]
fn out_of_reach_it_waits_once_and_then_comes_closer() {
    let mut b = placed(&[("squire", 10)], &[("orc", 10)], &[(80, 50), (30, 50)]);
    let me = unit(&b, Side::Attacker, 0);
    until_turn_of(&mut b, me);
    assert_eq!(decide(&b).unwrap().action, Action::Wait);
    let choices = options(&b).unwrap();
    perform(&mut b, &choices, Action::Wait).unwrap();
    next_turn(&mut b).unwrap();
    until_turn_of(&mut b, me);

    let choices = options(&b).unwrap();
    assert!(!choices.can_wait);
    let decision = decide(&b).unwrap();
    assert_eq!(decision.considered[0].rank, Rank::Approach);
    let report = perform(&mut b, &choices, decision.action).unwrap().report;
    assert!(matches!(report, ActionReport::Struck(AttackOrder::Approached(_))), "{report:?}");
    assert!(b.unit(me).unwrap().position.unwrap().at.0 < 80);
}

#[test]
fn thinking_changes_nothing_and_does_not_see_the_dice() {
    let mut b = placed(&[("squire", 10)], &[("orc", 10)], &[(50, 50), (50, 55)]);
    let me = unit(&b, Side::Attacker, 0);
    until_turn_of(&mut b, me);
    let before = b.clone();
    let decision = decide(&b).unwrap();
    assert_eq!(b, before);
    assert_eq!(decide(&b).unwrap(), decision);

    // The same battle with other dice ahead is judged the same.
    let mut other = battle(&army(1, &[("squire", 10)]), &army(2, &[("orc", 10)]), 12345);
    for (from, to) in b.units().iter().zip([0, 1]) {
        let id = other.units()[to].id;
        other.deploy(id, from.position.unwrap()).unwrap();
    }
    next_turn(&mut other).unwrap();
    until_turn_of(&mut other, me);
    assert_eq!(decide(&other).unwrap().considered, decision.considered);
}

#[test]
fn a_unit_may_die_of_the_answer_to_its_attack() {
    let mut b = placed(&[("squire", 1)], &[("orc", 100)], &[(50, 50), (50, 55)]);
    let me = unit(&b, Side::Attacker, 0);
    until_turn_of(&mut b, me);
    let decision = decide(&b).unwrap();
    assert!(matches!(decision.action, Action::Strike { .. }), "it attacks even at a loss");
    let choices = options(&b).unwrap();
    perform(&mut b, &choices, decision.action).unwrap();
    assert!(!b.unit(me).unwrap().alive());
    assert_eq!(b.turns().active, None);
    assert_eq!(b.result().unwrap().winner, Some(Side::Defender));
}

#[test]
fn a_wrong_order_changes_nothing() {
    let mut b = placed(&[("squire", 10)], &[("orc", 10)], &[(80, 50), (30, 50)]);
    let choices = options(&b).unwrap();
    let before = b.clone();
    let enemy = b.units().iter().find(|u| u.id != choices.unit).unwrap().id;
    for action in [
        Action::Shoot { target: enemy },
        Action::Strike { target: enemy, stand_at: (50, 50) },
        Action::MoveTo { at: (-5, 400) },
    ] {
        assert!(perform(&mut b, &choices, action.clone()).is_err(), "{action:?}");
        assert_eq!(b, before);
    }
    // options of a turn that is over
    perform(&mut b, &choices, Action::Defend).unwrap();
    next_turn(&mut b).unwrap();
    assert!(perform(&mut b, &choices, Action::Defend).is_err());
}

#[test]
fn nobody_walks_out_while_its_shooters_win_from_afar() {
    let squires = |theirs| {
        let mut b = placed(&[("squire", 10), ("crossbowman", 10)], &[(theirs, 10)], &[(80, 50), (80, 60), (30, 50)]);
        let me = unit(&b, Side::Attacker, 0);
        until_turn_of(&mut b, me);
        decide(&b).unwrap().considered.iter().any(|c| c.rank == Rank::Approach)
    };
    assert!(!squires("orc"));
    // With shooters on both sides standing still only gives them targets.
    assert!(squires("crossbowman"));
}

#[test]
fn a_dragon_looks_for_the_place_to_burn_two_from() {
    // The second stack stands behind the first one, seen from one side only.
    let mut b = placed(&[("black dragon", 3)], &[("squire", 30), ("squire", 30)], &[(60, 50), (50, 50), (50, 45)]);
    let me = unit(&b, Side::Attacker, 0);
    until_turn_of(&mut b, me);
    let choices = options(&b).unwrap();
    let decision = decide(&b).unwrap();
    let ActionReport::Struck(AttackOrder::Attacked { melee, .. }) = perform(&mut b, &choices, decision.action).unwrap().report
    else {
        panic!("it can reach them")
    };
    assert_eq!(melee.strikes[0].others.len(), 1, "{:?}", decision.considered);
}

/// The AI against itself: every battle ends, by the rules, and the same way each time.
#[test]
fn it_plays_whole_battles_to_the_end() {
    let mut ours = army(1, &[("squire", 20), ("crossbowman", 15), ("griffin", 6), ("pikeman", 10)]);
    ours.army.slots[4] = Some(Slot::Hero(Hero { level: 5, ..Hero::new(0, true) }));
    let theirs = army(2, &[("orc", 25), ("crossbowman", 10), ("skeleton", 20), ("vampire", 5), ("troll", 8)]);
    for seed in [1, 2] {
        let play = || {
            let mut b = battle(&ours, &theirs, seed);
            let sizes: Vec<_> = b.units().iter().zip([4, 4, 6, 4, 4, 5, 4, 4, 4, 5]).map(|(u, s)| (u.id, s)).collect();
            b.deploy_initial([Formation::Loose; 2], &sizes).unwrap();
            while b.result().is_none() {
                next_turn(&mut b).unwrap().expect("someone is alive");
                let choices = options(&b).unwrap();
                let decision = decide(&b).unwrap();
                perform(&mut b, &choices, decision.action).unwrap();
                assert!(b.turns().round < 40, "the battle doesn't end");
            }
            b
        };
        let end = play();
        // The log and the dice of a played battle still agree.
        BattleState::from_json(&end.to_json().unwrap()).unwrap();
        assert_eq!(end, play());
    }
}

#[test]
fn the_reach_covers_what_the_unit_can_walk_to_in_a_turn() {
    let battle = placed(&[("pikeman", 5)], &[("orc", 5)], &[(50, 40), (50, 52)]);
    let options = options(&battle).unwrap();
    let reach = options.reach(&battle);
    let steps = options.movement / 100;
    assert!(reach.contains(&(50, 46)), "a few steps toward the enemy");
    assert!(!reach.contains(&(51, 54)), "the enemy stands there");
    assert!(!reach.contains(&(51, 41)), "the unit's own place");
    // straight on it covers its footprint beyond the last step, and no more
    assert!(reach.iter().all(|&(x, _)| x <= 50 + steps + 3));
    assert!(reach.iter().any(|&(x, _)| x == 50 + steps + 3 || x == 50 + steps + 2));
}
