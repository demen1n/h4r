//! Automatic scenery placed by the battle itself (`BattleState::place_scenery`), checked
//! against the original's answers for the placer and the obstruction pass
//! (`obstruction_vectors.tsv`, synthetic inputs; no game data needed).
#[path = "../examples/support/obstacle_case.rs"]
mod obstacle_case;

use h4_rules::battle::state::{BattleState, CombatEvent, UnitId, UnitPosition};
use h4_rules::battlefield::{CellOccupant, CombatFootprint, PlacedObstacle};
use h4_rules::creatures::CreatureStats;
use h4_rules::obstacle_placement::{place_obstacles, ObstacleWeights};
use h4_rules::random::CombatRandom;
use h4_state::army::{Army, ArmyId, MapArmy, Stack, SLOTS};
use h4_state::Pos;

fn stats() -> Vec<CreatureStats> {
    vec![CreatureStats {
        keyword: "fixture".into(),
        name: "Fixture creature".into(),
        level: 1,
        hit_points: 10,
        damage_low: 1,
        damage_high: 3,
        attack: 4,
        defense: 5,
        speed: 6,
        movement: 20,
        shots: 0,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 10,
        alignment: 0,
        experience: 7,
    }]
}

fn army(id: u32) -> MapArmy {
    MapArmy {
        id: ArmyId(id),
        owner: Some(0),
        at: Pos { level: 0, row: 0, col: 0 },
        army: Army::of(&[Stack { creature: 0, count: 5 }]),
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None,
    }
}

/// The segments of a synthetic model the way the bench builds them
/// (`obstacle_case::put_on_grid`): a blocking model is cut into squares of side
/// gcd(w, h), a non-blocking one adds nothing.
fn segments(models: &[h4_formats::combat_object::CombatHeaderEntry], model: usize) -> Vec<PlacedObstacle> {
    let header = &models[model].header;
    let [w, h] = header.properties.map(i32::from);
    if !header.blocks() || w == 0 || h == 0 {
        return Vec::new();
    }
    let g = gcd(w, h);
    let mut pieces = Vec::new();
    for i in 0..w / g {
        for j in 0..h / g {
            pieces.push(PlacedObstacle {
                at: (i * g, j * g),
                footprint: CombatFootprint { size: g as u8 },
                occupant: CellOccupant {
                    id: 0,
                    skip_blocking: header.skips_blocking(),
                    blocks: true,
                    rough: header.attributes[3] != 0,
                    half_movement: false,
                    obstructs_shots: header.attributes[4] != 0,
                    obstacle_type: Some(header.resolved_type()),
                },
            });
        }
    }
    pieces
}

/// Whether any cell of the field holds the object `id`.
fn on_field(battle: &BattleState, id: u32) -> bool {
    let field = battle.field();
    (0..field.row_count() as i32).any(|x| {
        let (start, end) = field.row_bounds(x).unwrap();
        (start..end).any(|y| field.cell(x, y).unwrap().occupants.iter().any(|o| o.id == id))
    })
}

fn gcd(a: i32, b: i32) -> i32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

#[test]
fn the_battle_places_and_clears_scenery_like_the_original() {
    let expected: Vec<&str> = include_str!("obstruction_vectors.tsv")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .collect();
    let models = obstacle_case::synthetic_models();
    let weights = ObstacleWeights::from_table(&obstacle_case::synthetic_table());
    let scenarios = obstacle_case::scenarios(expected.len() as u32);
    for (scenario, line) in scenarios.iter().zip(&expected) {
        let mut battle =
            BattleState::from_armies(&army(1), &army(2), &stats(), obstacle_case::field(scenario), scenario.seed)
                .unwrap();
        let pieces = |model: usize| Ok(segments(&models, model));
        let scenery = battle.place_scenery(&models, &weights, &scenario.context, &pieces).unwrap();

        // The same choice as the placer with a generator of its own.
        let mut random = CombatRandom::new(scenario.seed, 1);
        let alone = place_obstacles(&obstacle_case::field(scenario), &models, &weights, &scenario.context, &mut random);
        assert_eq!(scenery.placed, alone, "scenario {}", scenario.index);

        // The same removed segments as the original, written as "placement.segment".
        let mut removed: Vec<(usize, usize)> = scenery
            .removed
            .iter()
            .map(|&id| {
                scenery
                    .segments
                    .iter()
                    .enumerate()
                    .find_map(|(p, ids)| ids.iter().position(|&s| s == id).map(|s| (p, s)))
                    .expect("a removed ID is one of the placed segments")
            })
            .collect();
        removed.sort_unstable();
        let ours: Vec<String> = removed.iter().map(|(p, s)| format!("{p}.{s}")).collect();
        let theirs: Vec<&str> = line.split_once("removed").unwrap().1.split_whitespace().collect();
        assert_eq!(ours, theirs, "scenario {}", scenario.index);
        for id in &scenery.removed {
            assert!(!on_field(&battle, *id), "scenario {}: segment {id} is still on the field", scenario.index);
        }

        // The rolls are the battle's: logged, and replayed when a snapshot is loaded
        // (a few scenarios are enough for that, and it's slow in a debug build).
        let rolls = battle.events().iter().filter(|e| matches!(e, CombatEvent::Rolled { .. })).count();
        assert!(rolls > 0);
        if scenario.index % 8 == 0 {
            let reloaded = BattleState::from_json(&battle.to_json().unwrap()).unwrap();
            assert_eq!(reloaded, battle);
        }
    }
}

#[test]
fn scenery_comes_before_deployment_and_failures_change_nothing() {
    let models = obstacle_case::synthetic_models();
    let weights = ObstacleWeights::from_table(&obstacle_case::synthetic_table());
    let scenario = &obstacle_case::scenarios(1)[0];
    let fresh = BattleState::from_armies(&army(1), &army(2), &stats(), obstacle_case::field(scenario), scenario.seed)
        .unwrap();

    // A model that can't give its segments: nothing changes, not even the dice.
    let mut battle = fresh.clone();
    let broken = |_| Err("no image".to_string());
    assert!(battle.place_scenery(&models, &weights, &scenario.context, &broken).is_err());
    assert_eq!(battle, fresh);

    // Once a unit stands on the field it's too late.
    let mut battle = fresh.clone();
    // (A failed `deploy` changes nothing, so trying cell after cell is fine.)
    let deployed = (0..102)
        .flat_map(|x| (0..102).map(move |y| (x, y)))
        .any(|at| battle.deploy(UnitId(1), UnitPosition { at, size: 3 }).is_ok());
    assert!(deployed, "the scenario's field has room for one stack");
    let pieces = |model: usize| Ok(segments(&models, model));
    assert!(battle.place_scenery(&models, &weights, &scenario.context, &pieces).is_err());

    // Segment IDs don't collide with the units'.
    let mut battle = fresh.clone();
    let scenery = battle.place_scenery(&models, &weights, &scenario.context, &pieces).unwrap();
    let units: Vec<u32> = battle.units().iter().map(|u| u.id.0).collect();
    assert!(scenery.segments.iter().flatten().all(|id| !units.contains(id)));
}
