//! What heroes and the ground give the units of a battle. The numbers these end up in are
//! checked against the exe in `unit_effects_vectors.rs`.

use std::collections::BTreeMap;

use h4_rules::battle::action::next_turn;
use h4_rules::battle::influence::{Aura, Footing};
use h4_rules::battle::state::{BattleState, UnitId, UnitPosition};
use h4_rules::battlefield::{BattlefieldGrid, CellOccupant, CellSurface, CombatFootprint, PlacedObstacle};
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::hero_stats::skill;
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::Pos;

const RIVER: u8 = 9;
const ROUGH_LAND: u8 = 2; // native to the stronghold
const STRONGHOLD: usize = 5;

fn hero(skills: &[(u8, u8)]) -> Slot {
    Slot::Hero(Hero { skills: BTreeMap::from_iter(skills.iter().copied()), ..Hero::new(0, true) })
}

fn stack() -> Slot {
    Slot::Creatures(Stack { creature: 0, count: 10 })
}

/// One army against a single stack, units side by side.
fn battle(slots: Vec<Slot>, field: BattlefieldGrid) -> (BattleState, Vec<UnitId>) {
    let creature = CreatureStats {
        keyword: "fixture".into(),
        name: String::new(),
        level: 1,
        hit_points: 10,
        damage_low: 2,
        damage_high: 4,
        attack: 10,
        defense: 10,
        speed: 6,
        movement: 20,
        shots: 0,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 10,
        alignment: STRONGHOLD,
        experience: 7,
    };
    let army = |id, slots: Vec<Slot>| {
        let mut army = Army::default();
        for (place, slot) in army.slots.iter_mut().zip(slots) {
            *place = Some(slot);
        }
        MapArmy {
            id: ArmyId(id),
            owner: Some(id as u8),
            at: Pos { level: 0, row: 3, col: 4 },
            army,
            movement_left: [0.; SLOTS],
            growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None,
        }
    };
    let stats = vec![creature; KEYWORDS.len()];
    let mut state =
        BattleState::from_armies(&army(1, slots), &army(2, vec![stack()]), &stats, field, 1).unwrap();
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    for (i, &id) in ids.iter().enumerate() {
        state.deploy(id, UnitPosition { at: (48, 40 + 2 * i as i32), size: 1 }).unwrap();
    }
    (state, ids)
}

#[test]
fn the_best_hero_of_the_side_helps_every_creature() {
    let tactician = hero(&[(skill::TACTICS, 0), (skill::LEADERSHIP, 2)]);
    let warlord = hero(&[(skill::TACTICS, 4), (skill::OFFENSE, 1), (skill::DEFENSE, 0)]);
    let (state, ids) = battle(vec![tactician, warlord, stack()], BattlefieldGrid::standard(CellSurface::default()));
    let expected = Aura { attack: 20, defense: 10, speed: 5, movement: 900, luck: 3, morale: 3, resistance: 0 };
    assert_eq!(state.aura(ids[2]), expected);
    assert_eq!((state.speed(ids[2]), state.luck(ids[2])), (11, 3));
    // Not the heroes themselves, and not the enemy.
    assert_eq!(state.aura(ids[0]), Aura::default());
    assert_eq!(state.aura(ids[3]), Aura::default());
}

#[test]
fn a_fallen_hero_helps_nobody() {
    let (mut state, ids) = battle(vec![hero(&[(skill::TACTICS, 4)]), stack()], BattlefieldGrid::standard(CellSurface::default()));
    next_turn(&mut state).unwrap();
    let speed = |state: &BattleState| {
        let round = state.turns().initiative.as_ref().unwrap();
        round.entries.iter().find(|e| e.unit == ids[1]).unwrap().stats.speed
    };
    assert_eq!(speed(&state), 11);
    state.kill(ids[0], 1).unwrap();
    assert_eq!((speed(&state), state.aura(ids[1])), (6, Aura::default()));
    assert_eq!(BattleState::from_json(&state.to_json().unwrap()).unwrap(), state);
}

#[test]
fn bushes_at_home_cover_and_rivers_hinder() {
    // Bushes or quicksand under everybody.
    let on = |terrain, (rough, half_movement)| {
        let mut field = BattlefieldGrid::standard(CellSurface { terrain, flags: 0 });
        let occupant = CellOccupant { id: 1, rough, half_movement, ..Default::default() };
        field.add_obstacle(PlacedObstacle { at: (44, 38), footprint: CombatFootprint { size: 9 }, occupant }).unwrap();
        let (state, ids) = battle(vec![hero(&[]), stack()], field);
        [state.footing(ids[0]), state.footing(ids[1])]
    };
    let (nothing, bushes, quicksand) = ((false, false), (true, false), (false, true));
    let (plain, mired) = (Footing::default(), Footing { mired: true, cover: false });
    let cover = Footing { mired: false, cover: true };
    assert_eq!(on(ROUGH_LAND, nothing), [plain, plain]);
    assert_eq!(on(ROUGH_LAND, bushes), [plain, cover], "a hero is at home nowhere");
    assert_eq!(on(1, bushes), [plain, plain], "grass isn't home for the stronghold");
    assert_eq!(on(RIVER, nothing), [mired, mired]);
    assert_eq!(on(1, quicksand), [mired, mired]);
}
