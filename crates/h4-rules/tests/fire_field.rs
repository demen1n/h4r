//! The shot penalty read from the battle state itself (`battle::fire_field`).
use h4_rules::battle::fire_field::ShotRules;
use h4_rules::battle::shooting::abilities::RANGED;
use h4_rules::battle::state::{BattleState, UnitId, UnitPosition};
use h4_rules::battlefield::{
    BattlefieldGrid, CellOccupant, CellSurface, CombatFootprint, PlacedObstacle,
};
use h4_rules::creatures::CreatureStats;
use h4_state::army::{Army, ArmyId, MapArmy, Stack, SLOTS};
use h4_state::Pos;

fn stats() -> Vec<CreatureStats> {
    vec![CreatureStats {
        keyword: "archer".into(),
        name: "Fixture archer".into(),
        level: 1,
        hit_points: 10,
        damage_low: 1,
        damage_high: 3,
        attack: 4,
        defense: 5,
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

fn army(id: u32, stacks: usize) -> MapArmy {
    MapArmy {
        id: ArmyId(id),
        owner: Some(0),
        at: Pos { level: 0, row: 3, col: 4 },
        army: Army::of(&vec![Stack { creature: 0, count: 12 }; stacks]),
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None,
    }
}

/// Scenery of one cell: a tree obstructs shots, a rock does not.
fn scenery(id: u32, at: (i32, i32), obstructs_shots: bool) -> PlacedObstacle {
    PlacedObstacle {
        at,
        footprint: CombatFootprint { size: 1 },
        occupant: CellOccupant {
            id,
            blocks: true,
            obstructs_shots,
            obstacle_type: Some(if obstructs_shots { 11 } else { 13 }), // evergreen_tree, gray_rock
            ..Default::default()
        },
    }
}

/// One attacker shooter and `defenders` stacks; positions of size 1, in cells.
fn battle(field: BattlefieldGrid, attackers: usize, defenders: usize) -> (BattleState, Vec<UnitId>) {
    let state = BattleState::from_armies(&army(10, attackers), &army(20, defenders), &stats(), field, 1).unwrap();
    let ids = state.units().iter().map(|u| u.id).collect();
    (state, ids)
}

fn put(state: &mut BattleState, id: UnitId, at: (i32, i32)) {
    state.deploy(id, UnitPosition { at, size: 1 }).unwrap();
}

fn penalty(state: &BattleState, shooter: UnitId, target: UnitId) -> i32 {
    let rules = ShotRules { abilities: &|_| vec![RANGED], effects: &|_| Vec::new() };
    state.shot_penalty(shooter, target, &rules).unwrap()
}

fn open_field() -> BattlefieldGrid {
    BattlefieldGrid::standard(CellSurface::default())
}

#[test]
fn a_tree_on_the_line_doubles_the_penalty_and_a_rock_does_not() {
    for (obstructs, expected) in [(false, 1), (true, 2)] {
        let mut field = open_field();
        field.add_obstacle(scenery(1, (50, 45), obstructs)).unwrap();
        let (mut state, ids) = battle(field, 1, 1);
        put(&mut state, ids[0], (50, 30));
        put(&mut state, ids[1], (50, 60));
        assert_eq!(penalty(&state, ids[0], ids[1]), expected, "obstructs: {obstructs}");
    }
}

#[test]
fn far_targets_cost_half_and_a_tree_makes_it_a_quarter() {
    let mut field = open_field();
    field.add_obstacle(scenery(1, (50, 50), true)).unwrap();
    let (mut state, ids) = battle(field, 1, 1);
    put(&mut state, ids[0], (50, 25));
    // Centers 50 cells apart, 49 between the edges.
    put(&mut state, ids[1], (50, 75));
    assert_eq!(penalty(&state, ids[0], ids[1]), 4);
}

#[test]
fn a_removed_tree_still_obstructs_as_in_the_exe() {
    let mut field = open_field();
    field.add_obstacle(scenery(1, (50, 45), true)).unwrap();
    field.remove_object(1);
    let (mut state, ids) = battle(field, 1, 1);
    put(&mut state, ids[0], (50, 30));
    put(&mut state, ids[1], (50, 60));
    // The cell keeps the flag with nothing in it: "obstructed".
    assert_eq!(penalty(&state, ids[0], ids[1]), 2);
}

#[test]
fn another_enemy_on_the_line_takes_the_shot_and_a_friend_is_looked_through() {
    let (mut state, ids) = battle(open_field(), 2, 2);
    let (shooter, friend, target, other) = (ids[0], ids[1], ids[2], ids[3]);
    put(&mut state, shooter, (50, 30));
    put(&mut state, friend, (50, 40));
    put(&mut state, target, (50, 60));
    put(&mut state, other, (50, 50));
    // The enemy in front is hit first: the far one can't be shot at.
    assert_eq!(penalty(&state, shooter, target), 0);
    assert_eq!(penalty(&state, shooter, other), 1);
    // Out of the way, the friend in front doesn't matter.
    put(&mut state, other, (60, 50));
    assert_eq!(penalty(&state, shooter, target), 1);
}

#[test]
fn no_ranged_ability_or_an_enemy_alongside_means_no_shot() {
    let (mut state, ids) = battle(open_field(), 1, 2);
    let (shooter, target, near) = (ids[0], ids[1], ids[2]);
    put(&mut state, shooter, (50, 30));
    put(&mut state, target, (50, 60));
    put(&mut state, near, (60, 60));
    let none = |_| Vec::new();
    let ranged = |_| vec![RANGED];
    let none_abilities = |_| Vec::new();
    let with_ranged = ShotRules { abilities: &ranged, effects: &none };
    let without = ShotRules { abilities: &none_abilities, effects: &none };
    assert_eq!(state.shot_penalty(shooter, target, &without).unwrap(), 0);
    assert_eq!(state.shot_penalty(shooter, target, &with_ranged).unwrap(), 1);
    // An enemy right in front of the shooter (defenders face 4, toward it): no shot.
    put(&mut state, near, (50, 32));
    assert_eq!(state.threats_against(shooter, &ranged, &none).unwrap(), vec![near]);
    assert_eq!(state.shot_penalty(shooter, target, &with_ranged).unwrap(), 0);
    // Two cells further it no longer reaches (reach 2: at most 3 cells between edges)...
    put(&mut state, near, (50, 35));
    assert_eq!(state.threats_against(shooter, &ranged, &none).unwrap(), vec![]);
    // ...unless it has a long weapon.
    let long = move |id| if id == near { vec![0x25] } else { vec![RANGED] };
    assert_eq!(state.threats_against(shooter, &long, &none).unwrap(), vec![near]);
}

/// On the installed game's scenery (skipped without the game): what stops a shot is
/// tall — every castle wall does, no plain rock does (`attributes[4]`).
#[test]
fn installed_walls_obstruct_shots_and_rocks_do_not() {
    use h4_formats::archive::{data_dir, Resources};
    use h4_formats::combat_object::{CombatObject, OBSTACLE_TYPE_NAMES};
    let dir = data_dir(None);
    if !dir.is_dir() {
        println!("skipped: no game data at {}", dir.display());
        return;
    }
    let res = Resources::open(&dir).expect("open resources");
    let names: Vec<String> = res.names().filter(|n| n.starts_with("combat_object.")).map(str::to_owned).collect();
    let (mut walls, mut rocks) = (0, 0);
    for name in names {
        let model = CombatObject::read(&res.read(&name).unwrap()).unwrap();
        let ty = model.header.resolved_type();
        let ty_name = OBSTACLE_TYPE_NAMES[usize::from(ty)];
        for (i, segment) in model.segments().unwrap().iter().enumerate() {
            let occupant = PlacedObstacle::from_segment(&model, segment, (0, 0), i as u32).unwrap().occupant;
            assert_eq!(occupant.obstacle_type, Some(ty));
            match ty_name {
                "castle_wall" => {
                    assert!(occupant.obstructs_shots, "{name}");
                    walls += 1;
                }
                "gray_rock" | "black_rock" | "sandy_rock" | "tan_rock" | "green_rock" => {
                    assert!(!occupant.obstructs_shots, "{name}");
                    rocks += 1;
                }
                _ => {}
            }
        }
    }
    assert!(walls > 0 && rocks > 0);
}
