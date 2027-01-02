//! Spells that move units, quicksand and sacred ground, on fixture creatures and a small spell
//! table that keeps the numbers and flags of the game's.

use h4_rules::battle::action::{next_turn, options, perform, place_covering, teleport_paths, Action, ActionReport, Performed};
use h4_rules::battle::after_hit::AfterHit;
use h4_rules::battle::area_spells::SpellTarget;
use h4_rules::battle::casting::CastReport;
use h4_rules::battle::state::{BattleState, CombatEvent, UnitId, UnitPosition};
use h4_rules::battle::moving_spells::push_direction;
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::combat_ai::decide;
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::effects::{effect, flag};
use h4_rules::spells::{self, SpellRecord, SpellTable};
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::Pos;

const ANYBODY: u32 = flag::ENEMIES | flag::FRIENDS;
const MOVES: u32 = ANYBODY | flag::BLESSING | flag::CURSE | flag::RESISTIBLE_BETWEEN_SIDES | flag::AFFECTS_UNDEAD;

fn spell(name: &str) -> u8 {
    spells::KEYWORDS.iter().position(|k| *k == name).unwrap() as u8
}

fn number(name: &str) -> usize {
    KEYWORDS.iter().position(|k| *k == name).unwrap()
}

fn table() -> SpellTable {
    let row = |name: &str, level, cost, school, flags, base, per_level| {
        let school = Some(school);
        let record = SpellRecord { flags, school, base, increase: 0, per_level, level, cost, in_battle: true, creature: None };
        (spell(name), record)
    };
    SpellTable::from_records(&[
        row("displacement", 1, 2, 1, MOVES, 0, 0),
        row("teleport", 3, 5, 1, MOVES, 0, 0),
        row("quicksand", 2, 3, 4, 0, 20, 0),
        row("sacred ground", 3, 5, 4, flag::BLESSING | flag::BODIES | flag::AFFECTS_UNDEAD | ANYBODY, 0, 0),
        row("animate dead", 2, 3, 2, flag::SUMMONING | flag::BODIES | ANYBODY, 90, 0),
        row("resurrection", 5, 20, 0, flag::BLESSING | flag::BODIES | flag::FRIENDS, 92, 0),
        row("magic mirror", 2, 3, 1, flag::BLESSING | flag::FRIENDS, 0, 0),
        row("binding", 1, 1, 4, flag::CURSE | ANYBODY, 0, 0),
    ])
}

/// Creatures of 10 hit points, worth 7 of experience.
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
        movement: 5,
        shots: 0,
        spell_points: match *name {
            "archangel" | "phoenix" => 20,
            _ => 0,
        },
        spell_power: 100,
        weekly_growth: 10,
        alignment: 5,
        experience: 7,
    };
    KEYWORDS.iter().map(stats).collect()
}

fn stack(name: &str, count: i32) -> Slot {
    Slot::Creatures(Stack { creature: number(name), count })
}

/// A hero of level 10 who can cast any spell, at its plain strength.
fn mage(known: &[&str]) -> Slot {
    let mut hero = Hero::new(0, true);
    hero.level = 10;
    hero.spells = known.iter().map(|name| spell(name)).collect();
    hero.spell_points = 40;
    hero.skills = (4..9).map(|school| (school, 4)).collect();
    Slot::Hero(hero)
}

/// Two armies in two rows facing each other, on the turn of the first of ours.
fn battle(ours: Vec<Slot>, theirs: Vec<Slot>) -> (BattleState, Vec<UnitId>) {
    let row = |x, count: usize| (0..count as i32).map(move |i| (x, 45 + 5 * i));
    let places: Vec<_> = row(60, ours.len()).chain(row(45, theirs.len())).collect();
    battle_at(ours, theirs, &places)
}

/// The same, everybody at these places.
fn battle_at(ours: Vec<Slot>, theirs: Vec<Slot>, places: &[(i32, i32)]) -> (BattleState, Vec<UnitId>) {
    let army = |id, slots: Vec<Slot>| {
        let mut army = Army::default();
        army.slots.iter_mut().zip(slots).for_each(|(place, slot)| *place = Some(slot));
        MapArmy {
            id: ArmyId(id),
            owner: Some(id as u8),
            at: Pos { level: 0, row: 3, col: 4 },
            army,
            movement_left: [0.; SLOTS],
            growth_remainder: [0; SLOTS],
            garrison_of: None, goal: None, ship: None,
        }
    };
    let field = BattlefieldGrid::standard(CellSurface::default());
    let mut state = BattleState::from_armies(&army(1, ours), &army(2, theirs), &creatures(), field, 5).unwrap();
    state.set_spells(table());
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    for (&id, &at) in ids.iter().zip(places) {
        state.deploy(id, UnitPosition { at, size: 3 }).unwrap();
    }
    turn_of(&mut state, ids[0]);
    (state, ids)
}

/// Pass the turns of the others.
fn turn_of(state: &mut BattleState, unit: UnitId) {
    while state.turns().active != Some(unit) {
        if state.turns().active.is_some() {
            state.finish_turn().unwrap();
        }
        next_turn(state).unwrap().expect("somebody to act");
    }
}

fn act(state: &mut BattleState, action: Action) -> Result<Performed, String> {
    let options = options(state)?;
    let done = perform(state, &options, action)?;
    // Whatever happened, the battle can be saved and loaded.
    assert_eq!(BattleState::from_json(&state.to_json().unwrap()).unwrap(), *state);
    Ok(done)
}

fn cast(state: &mut BattleState, name: &str, target: SpellTarget) -> Result<CastReport, String> {
    match act(state, Action::Cast { spell: spell(name), target })?.report {
        ActionReport::Cast(report) => Ok(report),
        other => panic!("a spell, not {other:?}"),
    }
}

fn at(state: &BattleState, unit: UnitId) -> (i32, i32) {
    state.unit(unit).unwrap().position.unwrap().at
}

fn can_cast(state: &BattleState, name: &str, on: UnitId) -> bool {
    options(state).unwrap().spells.iter().any(|s| s.spell == spell(name) && s.targets.contains(&on))
}

#[test]
fn a_push_goes_away_from_the_mouse() {
    // On the screen x grows down and to the left, y down and to the right. The mouse is left
    // of the unit, above it, right of it, below it.
    assert_eq!([45, 135, 225, 315].map(push_direction), [(-7, 7), (7, 7), (7, -7), (-7, -7)]);
    assert_eq!([0, 90, 180, 270].map(push_direction), [(-10, 0), (0, 10), (10, 0), (0, -10)]);
}

#[test]
fn displacement_pushes_a_unit_two_metres_or_until_something_is_in_the_way() {
    let (state, u) = battle(vec![mage(&["displacement"]), stack("orc", 5)], vec![stack("orc", 5)]);
    // (60, 50) to (52, 50); a slanting way counts by its length: 5² + 5² < 8² < 6² + 6²
    assert_eq!(state.push_place(u[1], (-10, 0)), Some((52, 50)));
    assert_eq!(state.push_place(u[1], (-7, 7)), Some((55, 55)));
    // The hero stands at (60, 45), three cells wide.
    assert_eq!(state.push_place(u[1], (0, -10)), Some((60, 48)));
    assert_eq!(state.push_place(u[1], (0, 0)), None);

    let mut pushed = state.clone();
    let facing = pushed.unit(u[2]).unwrap().facing;
    let direction = (-10, 0);
    let report = cast(&mut pushed, "displacement", SpellTarget::Push { unit: u[2], direction }).unwrap();
    assert_eq!(report.after, [AfterHit::Carried { unit: u[2], from: (45, 45), to: (37, 45), pushed: true }]);
    assert_eq!((at(&pushed, u[2]), pushed.unit(u[2]).unwrap().facing), ((37, 45), facing));
    assert!(pushed.events().contains(&CombatEvent::Carried { unit: u[2], from: (45, 45), to: (37, 45) }));

    // No angle has this direction, and a bound unit stays where it is.
    let mut state = state;
    assert!(cast(&mut state, "displacement", SpellTarget::Push { unit: u[2], direction: (-3, 0) }).is_err());
    assert!(can_cast(&state, "displacement", u[2]));
    state.add_effect(u[2], effect::BINDING, 0).unwrap();
    assert!(!can_cast(&state, "displacement", u[2]));
}

#[test]
fn teleport_takes_a_unit_to_any_place_it_fits_in() {
    let (state, u) = battle(vec![mage(&["teleport"]), stack("orc", 5)], vec![stack("orc", 5)]);
    let paths = teleport_paths(&state, u[1]).unwrap();
    let to = place_covering(&paths, (20, 51)).expect("far away, but free");
    let mut moved = state.clone();
    let report = cast(&mut moved, "teleport", SpellTarget::Teleport { unit: u[1], to }).unwrap();
    assert_eq!(report.after, [AfterHit::Carried { unit: u[1], from: (60, 50), to, pushed: false }]);
    assert_eq!(at(&moved, u[1]), to);
    // Not onto somebody else.
    let mut state = state;
    assert!(cast(&mut state, "teleport", SpellTarget::Teleport { unit: u[1], to: (45, 45) }).is_err());
    assert_eq!(at(&state, u[1]), (60, 50));
}

#[test]
fn a_mirror_sends_a_push_back_in_the_same_direction() {
    let (mut state, u) = battle(vec![mage(&["displacement", "teleport"])], vec![stack("orc", 5)]);
    state.add_effect(u[1], effect::MAGIC_MIRROR, 0).unwrap();
    let mut teleported = state.clone();
    cast(&mut state, "displacement", SpellTarget::Push { unit: u[1], direction: (0, 10) }).unwrap();
    assert_eq!((at(&state, u[1]), at(&state, u[0])), ((45, 53), (60, 53)));
    // Both can't be taken to one place.
    cast(&mut teleported, "teleport", SpellTarget::Teleport { unit: u[1], to: (30, 50) }).unwrap();
    assert_eq!((at(&teleported, u[1]), at(&teleported, u[0])), ((30, 50), (60, 45)));
}

#[test]
fn quicksand_is_drawn_cell_by_cell_and_slows_down() {
    let (mut state, u) = battle(vec![mage(&["quicksand"]), stack("orc", 5)], vec![stack("orc", 5)]);
    let power = state.spell_power(u[0], spell("quicksand"));
    assert_eq!(power, 20);
    let mut stroke = Vec::new();
    // Under a unit there is no place for it, and the stroke goes on behind.
    assert!(!state.draw_sand(&mut stroke, (61, 46), power));
    assert!(stroke.is_empty());
    assert!(!state.draw_sand(&mut stroke, (55, 40), power));
    assert_eq!(stroke, [(55, 40)]);
    assert!(!state.draw_sand(&mut stroke, (55, 50), power));
    assert_eq!(stroke.len(), 11);
    assert!(state.draw_sand(&mut stroke, (40, 50), power));
    assert_eq!((stroke.len(), stroke.last()), (20, Some(&(46, 50))));

    let cost = |state: &BattleState| {
        let mut state = state.clone();
        turn_of(&mut state, u[1]);
        options(&state).unwrap().paths.map.cell((50, 50)).unwrap().cost
    };
    let before = cost(&state);
    let mut short = state.clone();
    assert!(cast(&mut short, "quicksand", SpellTarget::Sand(stroke[1..].to_vec())).is_err());
    let report = cast(&mut state, "quicksand", SpellTarget::Sand(stroke.clone())).unwrap();
    assert_eq!(report.after, [AfterHit::Quicksand]);
    stroke.sort();
    assert_eq!(state.quicksand(), stroke);
    assert!(!state.takes_sand(stroke[0]));
    assert!(cost(&state) > before, "{} was {before}", cost(&state));
}

#[test]
fn sacred_ground_keeps_the_dead_from_being_raised_but_not_from_coming_back_to_life() {
    let ours = vec![mage(&["sacred ground", "animate dead", "resurrection"]), stack("orc", 5)];
    let (mut state, u) = battle(ours, vec![stack("orc", 5), stack("orc", 5)]);
    state.kill(u[1], 5).unwrap();
    assert!(can_cast(&state, "animate dead", u[1]));
    // On everybody, the dead too.
    let report = cast(&mut state, "sacred ground", SpellTarget::Nobody).unwrap();
    assert_eq!(report.after.len(), 4);
    assert!(u.iter().all(|&id| state.unit(id).unwrap().has_effect(effect::SACRED_GROUND)));
    // Whoever dies later keeps it.
    state.kill(u[2], 5).unwrap();
    turn_of(&mut state, u[0]);
    for dead in [u[1], u[2]] {
        assert!(state.unit(dead).unwrap().has_effect(effect::SACRED_GROUND));
        assert!(!can_cast(&state, "animate dead", dead));
    }
    assert!(can_cast(&state, "resurrection", u[1]));
}

/// What the computer does on the turn of the first of ours.
fn decision(state: &BattleState) -> Action {
    decide(state).unwrap().action
}

#[test]
fn the_computer_teleports_its_own_to_the_enemy_if_that_saves_turns() {
    // Many squires far from the only enemy, who hardly matters.
    let (mut state, ids) = battle_at(vec![mage(&["teleport"]), stack("squire", 200)], vec![stack("squire", 10)], &[(60, 45), (85, 50), (20, 50)]);
    let action = decision(&state);
    let Action::Cast { target: SpellTarget::Teleport { unit, to }, .. } = action else { panic!("{action:?}") };
    assert_eq!(unit, ids[1]);
    assert!((to.0 - 20).abs() <= 10 && (to.1 - 50).abs() <= 10, "{to:?}");
    act(&mut state, action).unwrap();
}

#[test]
fn the_computer_sends_a_strong_enemy_away() {
    let (state, ids) = battle_at(vec![mage(&["teleport"]), stack("squire", 10)], vec![stack("squire", 200)], &[(60, 45), (62, 60), (55, 50)]);
    let action = decision(&state);
    let Action::Cast { target: SpellTarget::Teleport { unit, to }, .. } = action else { panic!("{action:?}") };
    assert_eq!(unit, ids[2]);
    assert!((to.0 - 60).abs() + (to.1 - 50).abs() > 20, "{to:?}");
}

#[test]
fn the_computer_pushes_a_strong_enemy_back() {
    let (mut state, ids) = battle_at(vec![mage(&["displacement"]), stack("squire", 10)], vec![stack("squire", 200)], &[(60, 45), (62, 60), (50, 50)]);
    let action = decision(&state);
    assert!(matches!(action, Action::Cast { target: SpellTarget::Push { unit, .. }, .. } if unit == ids[2]), "{action:?}");
    act(&mut state, action).unwrap();
    assert!(at(&state, ids[2]).0 < 50);
}

#[test]
fn the_computer_surrounds_a_strong_enemy_with_quicksand() {
    let (mut state, _) = battle_at(vec![mage(&["quicksand"]), stack("squire", 10)], vec![stack("squire", 200)], &[(60, 45), (70, 60), (50, 50)]);
    let action = decision(&state);
    let Action::Cast { target: SpellTarget::Sand(cells), .. } = &action else { panic!("{action:?}") };
    assert!(cells.iter().all(|c| (46..=55).contains(&c.0) && (46..=55).contains(&c.1)), "{cells:?}");
    act(&mut state, action).unwrap();
}

#[test]
fn the_computer_guards_the_dead_from_those_who_raise_them() {
    let sacred = |theirs: &[&str], ours: &[&str]| {
        let known = [&["sacred ground"], ours].concat();
        let (mut state, ids) = battle_at(vec![mage(&known), stack("squire", 50)], vec![mage(theirs)], &[(60, 45), (60, 50), (20, 50)]);
        state.add_damage(ids[1], 300, false).unwrap();
        state.apply_damage(ids[1]).unwrap();
        matches!(decision(&state), Action::Cast { target: SpellTarget::Nobody, .. })
    };
    assert!(sacred(&["animate dead"], &[]));
    assert!(!sacred(&["teleport"], &[]));
    // We would lose as much by it.
    assert!(!sacred(&["animate dead"], &["animate dead"]));
}
