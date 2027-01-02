//! Friends, enemies and those who are neither: the berserk and the hypnotized. Fixture
//! creatures that borrow the abilities of real ones by their number.

use h4_rules::battle::action::{next_turn, options, perform, Action, ActionReport, Performed};
use h4_rules::battle::berserk;
use h4_rules::battle::state::{BattleState, UnitId, UnitPosition};
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::combat_ai::decide;
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::effects::{effect, flag};
use h4_rules::spells::{SpellRecord, SpellTable};
use h4_state::army::{Army, ArmyId, MapArmy, Stack, SLOTS};
use h4_state::Pos;

fn creatures() -> Vec<CreatureStats> {
    let stats = |name: &&str| CreatureStats {
        keyword: name.to_string(),
        name: String::new(),
        level: 1,
        hit_points: 10,
        damage_low: 2,
        damage_high: 4,
        attack: 10,
        defense: 10,
        speed: 5,
        movement: 10,
        shots: 8,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 10,
        alignment: 5,
        experience: 7,
    };
    KEYWORDS.iter().map(stats).collect()
}

fn spells() -> SpellTable {
    const ANYBODY: u32 = flag::AFFECTS_UNDEAD | flag::AFFECTS_MECHANICAL | flag::AFFECTS_ELEMENTALS;
    let curse = SpellRecord { flags: ANYBODY | flag::ENEMIES | flag::CURSE, school: Some(3), ..SpellRecord::default() };
    let bless = SpellRecord { flags: ANYBODY | flag::FRIENDS | flag::BLESSING, school: Some(0), ..SpellRecord::default() };
    SpellTable::from_records(&[
        (effect::BERSERK, curse),
        (effect::HYPNOTIZE, curse),
        (effect::SHORT_HYPNOTISM, curse),
        (effect::WEAKNESS, curse),
        (effect::COWARDICE, curse),
        (effect::BLESS, bless),
        (effect::SANCTUARY, bless),
    ])
}

type Placed = (&'static str, i32, (i32, i32));

/// Two armies, each stack at its own place, on the turn of the first of ours.
fn battle(ours: &[Placed], theirs: &[Placed], seed: u32) -> (BattleState, Vec<UnitId>) {
    let number = |name: &str| KEYWORDS.iter().position(|k| *k == name).unwrap();
    let army = |id, stacks: &[Placed]| MapArmy {
        id: ArmyId(id),
        owner: Some(id as u8),
        at: Pos { level: 0, row: 3, col: 4 },
        army: Army::of(&stacks.iter().map(|s| Stack { creature: number(s.0), count: s.1 }).collect::<Vec<_>>()),
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS],
        garrison_of: None, goal: None, ship: None,
    };
    let field = BattlefieldGrid::standard(CellSurface::default());
    let mut state = BattleState::from_armies(&army(1, ours), &army(2, theirs), &creatures(), field, seed).unwrap();
    state.set_spells(spells());
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    for (&id, placed) in ids.iter().zip(ours.iter().chain(theirs)) {
        state.deploy(id, UnitPosition { at: placed.2, size: 3 }).unwrap();
    }
    turn_of(&mut state, ids[0]);
    (state, ids)
}

fn turn_of(state: &mut BattleState, unit: UnitId) {
    while state.turns().active != Some(unit) {
        if state.turns().active.is_some() {
            state.finish_turn().unwrap();
        }
        next_turn(state).unwrap().expect("somebody to act");
    }
}

/// Let the berserk active unit act, and check that the battle can still be saved.
fn rage(state: &mut BattleState) -> Performed {
    let options = options(state).unwrap();
    let done = berserk::take_turn(state, &options).unwrap().expect("the unit is berserk");
    assert_eq!(BattleState::from_json(&state.to_json().unwrap()).unwrap(), *state);
    done
}

fn is_hurt(state: &BattleState, unit: UnitId) -> bool {
    let unit = state.unit(unit).unwrap();
    unit.total_hits() < Some(unit.body.initial_count * unit.hit_points())
}

fn friend(state: &BattleState, who: UnitId, other: UnitId) -> bool {
    state.unit(who).unwrap().has_friend(state.unit(other).unwrap())
}

fn enemy(state: &BattleState, who: UnitId, other: UnitId) -> bool {
    state.unit(who).unwrap().has_enemy(state.unit(other).unwrap())
}

#[test]
fn the_berserk_and_the_hypnotized_are_neither_friends_nor_enemies() {
    let ours = [("squire", 10, (60, 40)), ("squire", 10, (60, 50))];
    let (mut state, ids) = battle(&ours, &[("squire", 10, (45, 45)), ("squire", 10, (45, 55))], 1);
    let [a, b, t, u] = ids[..] else { panic!("four units") };
    assert!(friend(&state, a, b) && !enemy(&state, a, b));
    assert!(enemy(&state, a, t) && !friend(&state, a, t));

    state.add_effect(b, effect::BERSERK, 0).unwrap();
    assert!(!friend(&state, a, b) && !friend(&state, b, a) && friend(&state, b, b));
    assert!(!enemy(&state, a, b), "a berserk unit of ours is still not the enemy");
    assert!(enemy(&state, t, b));

    state.add_effect(t, effect::HYPNOTIZE, 0).unwrap();
    // Neither for its old side nor for the new one; itself, it is with the new one.
    for other in [a, u] {
        assert!(!friend(&state, other, t) && !enemy(&state, other, t));
    }
    assert!(friend(&state, t, a) && enemy(&state, t, u));
}

#[test]
fn whoever_is_no_friend_can_be_attacked_blessed_and_cursed() {
    let ours = [("squire", 10, (60, 40)), ("squire", 10, (60, 50))];
    let (mut state, ids) = battle(&ours, &[("squire", 10, (45, 45))], 1);
    let [a, b, t] = ids[..] else { panic!("three units") };
    let targets = |state: &BattleState| {
        let mut targets: Vec<_> = options(state).unwrap().strikes.iter().map(|s| s.target).collect();
        targets.dedup();
        targets
    };
    let works = |state: &BattleState, id| state.can_be_affected(Some(a), id, b);
    assert_eq!(targets(&state), [t]);
    assert!(works(&state, effect::BLESS) && !works(&state, effect::WEAKNESS));

    state.add_effect(b, effect::BERSERK, 0).unwrap();
    assert_eq!(targets(&state), [b, t]);
    assert!(works(&state, effect::BLESS) && works(&state, effect::WEAKNESS));
    // Our computer player doesn't turn on its own for that.
    let decision = decide(&state).unwrap();
    assert!(decision.considered.iter().all(|c| !matches!(c.action, Action::Strike { target, .. } if target == b)));

    let options = options(&state).unwrap();
    let place = options.strikes.iter().find(|s| s.target == b && s.now).unwrap();
    perform(&mut state, &options, Action::Strike { target: b, stand_at: place.stand_at }).unwrap();
    assert!(is_hurt(&state, b));
}

#[test]
fn a_berserk_unit_strikes_the_nearest_even_a_friend() {
    let ours = [("squire", 10, (60, 40)), ("squire", 10, (60, 46))];
    let (mut state, ids) = battle(&ours, &[("squire", 10, (45, 40))], 1);
    state.add_effect(ids[0], effect::BERSERK, 0).unwrap();
    assert!(state.unit(ids[0]).unwrap().acts_by_itself());
    rage(&mut state);
    assert!(is_hurt(&state, ids[1]) && !is_hurt(&state, ids[2]));
    assert_ne!(state.turns().active, Some(ids[0]), "the turn is over");
}

#[test]
fn dice_choose_between_equally_near() {
    let mut struck = [0, 0];
    for seed in 0..40 {
        let ours = [("squire", 10, (50, 50)), ("squire", 10, (50, 53))];
        let (mut state, ids) = battle(&ours, &[("squire", 10, (50, 47))], seed);
        state.add_effect(ids[0], effect::BERSERK, 0).unwrap();
        rage(&mut state);
        let hurt = [is_hurt(&state, ids[1]), is_hurt(&state, ids[2])];
        assert!(hurt[0] != hurt[1], "one of them");
        struck[usize::from(hurt[1])] += 1;
    }
    assert!(struck.iter().all(|&n| n > 8), "{struck:?}");
}

#[test]
fn a_berserk_shooter_shoots_the_nearest_it_sees() {
    // The friend stands nearer than the enemy; the nearest of all is in a sanctuary.
    let theirs = [("crossbowman", 10, (40, 40)), ("squire", 10, (40, 52)), ("squire", 10, (40, 30))];
    let (mut state, ids) = battle(&[("squire", 10, (65, 40))], &theirs, 1);
    turn_of(&mut state, ids[1]);
    state.add_effect(ids[1], effect::BERSERK, 0).unwrap();
    state.add_effect(ids[3], effect::SANCTUARY, 0).unwrap();
    let shots = state.unit(ids[1]).unwrap().body.shots;
    assert!(matches!(rage(&mut state).report, ActionReport::Shot(_)));
    assert!(is_hurt(&state, ids[2]) && !is_hurt(&state, ids[3]) && !is_hurt(&state, ids[0]));
    assert!(state.unit(ids[1]).unwrap().body.shots < shots);
}

#[test]
fn a_berserk_shooter_that_looks_ahead_threatens_itself() {
    // A quirk of the game (`decomp/threats.md`): so the attacker's shooters, who look that way
    // when the battle begins, run and strike.
    let ours = [("crossbowman", 10, (60, 40)), ("squire", 10, (60, 52))];
    let (mut state, ids) = battle(&ours, &[("squire", 10, (35, 40))], 1);
    assert!(!options(&state).unwrap().shots.is_empty());
    state.add_effect(ids[0], effect::BERSERK, 0).unwrap();
    assert!(!matches!(rage(&mut state).report, ActionReport::Shot(_)));
}

#[test]
fn a_berserk_cyclops_does_not_shoot_at_an_area() {
    let theirs = [("cyclops", 10, (40, 40)), ("squire", 10, (40, 52)), ("squire", 10, (40, 55))];
    let (mut state, ids) = battle(&[("squire", 10, (65, 40))], &theirs, 1);
    turn_of(&mut state, ids[1]);
    assert!(options(&state).unwrap().shoots_areas);
    state.add_effect(ids[1], effect::BERSERK, 0).unwrap();
    assert!(matches!(rage(&mut state).report, ActionReport::Shot(_)));
    // An area shot would have caught the one next to it, too.
    assert!(is_hurt(&state, ids[2]) && !is_hurt(&state, ids[3]));
}

#[test]
fn with_nobody_to_go_for_it_waits_and_then_defends() {
    let (mut state, ids) = battle(&[("squire", 5, (60, 40))], &[("squire", 10, (45, 40))], 1);
    state.add_effect(ids[0], effect::BERSERK, 0).unwrap();
    // A coward doesn't dare to touch anybody with more hit points.
    state.add_effect(ids[0], effect::COWARDICE, 0).unwrap();
    assert!(matches!(rage(&mut state).report, ActionReport::Waited));
    turn_of(&mut state, ids[0]);
    assert!(matches!(rage(&mut state).report, ActionReport::Defended));
}

#[test]
fn others_are_not_played_by_the_spell() {
    let theirs = [("squire", 10, (45, 40))];
    let (mut state, ids) = battle(&[("berserker", 10, (60, 40))], &theirs, 1);
    // Berserk by nature: takes no orders, but thinks like the others and has friends.
    assert!(state.unit(ids[0]).unwrap().acts_by_itself());
    assert!(!state.unit(ids[1]).unwrap().acts_by_itself());
    let before = state.clone();
    let options = options(&state).unwrap();
    assert!(berserk::take_turn(&mut state, &options).unwrap().is_none());
    assert_eq!(state, before);
}
