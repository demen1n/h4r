//! The playback with made-up animations: no game data, no window.

use h4_rules::battle::melee_command::{melee_attack, MeleeContext, MeleeReport};
use h4_rules::battle::state::UnitPosition;
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::creatures::CreatureStats;
use h4_state::army::{Army, ArmyId, MapArmy, Stack, SLOTS};
use h4_state::Pos;

use super::*;

const LENGTHS: WalkLengths = WalkLengths { prewalk: 16, walk: 64, postwalk: 16 };

/// Every animation has 6 frames, 10 a second; blows land on the fourth.
struct Fixture;

impl Clips for Fixture {
    fn clip(&mut self, _: &BattleUnit, _: &'static str, _: u8) -> Option<Clip> {
        Some(Clip { frames: 6, fps: 10, key_frame: 3 })
    }
    fn walk_lengths(&mut self, _: &BattleUnit) -> Option<WalkLengths> {
        Some(LENGTHS)
    }
}

fn battle(attackers: i32, defenders: i32) -> (BattleState, UnitId, UnitId) {
    // The abilities go by the creature's number: take one that walks.
    let walks = |id: &usize| {
        let own = abilities::of_creature(*id);
        !own.contains(&abilities::FLYING) && !own.contains(&abilities::TELEPORT)
    };
    let creature = (0..74).find(walks).unwrap();
    let stats = vec![CreatureStats {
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
        weekly_growth: 10,
        alignment: 0,
        experience: 7,
    }; creature + 1];
    let army = |id, count| MapArmy {
        id: ArmyId(id),
        owner: Some(0),
        at: Pos { level: 0, row: 3, col: 4 },
        army: Army::of(&[Stack { creature, count }]),
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS],
    };
    let field = BattlefieldGrid::standard(CellSurface::default());
    let mut state = BattleState::from_armies(&army(10, attackers), &army(20, defenders), &stats, field, 4321).unwrap();
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    state.deploy(ids[0], UnitPosition { at: (48, 48), size: 1 }).unwrap();
    state.deploy(ids[1], UnitPosition { at: (49, 48), size: 1 }).unwrap();
    (state, ids[0], ids[1])
}

fn struck(melee: MeleeReport) -> ActionReport {
    ActionReport::Struck(AttackOrder::Attacked { walked: None, melee })
}

/// Play to the end, looking at both units after every frame of the screen.
fn watch(playback: &mut Playback, state: &BattleState, mut see: impl FnMut(&Playback)) -> f32 {
    let mut seconds = 0.;
    while playback.is_playing() {
        playback.update(state, &mut Fixture, 0.01);
        see(playback);
        seconds += 0.01;
        assert!(seconds < 60., "the playback never ends");
    }
    seconds
}

#[test]
fn losses_show_when_the_blow_lands() {
    let (mut state, a, t) = battle(50, 50);
    let mut playback = Playback::new(&state);
    let report = melee_attack(&mut state, a, t, &MeleeContext::default()).unwrap();
    playback.play(&struck(report));
    // the third frame ends at 3 · 66 ms
    playback.update(&state, &mut Fixture, 0.15);
    assert_eq!(playback.shown(a).unwrap().action, Some(("melee", 2)));
    assert_eq!(playback.shown(t).unwrap().number, 50);
    playback.update(&state, &mut Fixture, 0.06);
    assert_eq!(playback.shown(t).unwrap().number, state.unit(t).unwrap().body.count);
    watch(&mut playback, &state, |_| ());
    assert_eq!(playback.shown(a).unwrap().action, None);
}

#[test]
fn blows_that_fall_together_are_played_together() {
    let (mut state, a, t) = battle(50, 50);
    let mut playback = Playback::new(&state);
    let report = melee_attack(&mut state, a, t, &MeleeContext::default()).unwrap();
    assert!(report.strikes[1].simultaneous);
    playback.play(&struck(report));
    playback.update(&state, &mut Fixture, 0.15);
    for unit in [a, t] {
        assert_eq!(playback.shown(unit).unwrap().action, Some(("melee", 2)));
    }
}

#[test]
fn a_killed_unit_strikes_back_first_and_then_stays_as_a_body() {
    let (mut state, a, t) = battle(100, 1);
    let mut playback = Playback::new(&state);
    let report = melee_attack(&mut state, a, t, &MeleeContext::default()).unwrap();
    assert!(!state.unit(t).unwrap().alive());
    playback.play(&struck(report));
    let mut actions = Vec::new();
    watch(&mut playback, &state, |p| {
        let action = p.shown(t).unwrap().action.map(|a| a.0);
        if actions.last() != Some(&action) {
            actions.push(action);
        }
    });
    assert_eq!(actions, [Some("melee"), None, Some("die")]);
    assert!(!playback.shown(t).unwrap().alive);
}

#[test]
fn a_walk_goes_along_its_path_without_going_back() {
    let (state, a, _) = battle(5, 5);
    let path: Vec<_> = (1..=9).map(|i| (48, 48 - i)).chain((1..=4).map(|i| (48 - i, 39 - i))).collect();
    let end = *path.last().unwrap();
    let mut playback = Playback::new(&state);
    playback.play(&ActionReport::Moved(MoveReport { unit: a, from: (48, 48), to: end, path, cost: 0 }));
    let (mut last, mut nearest_end) = (48., f32::MAX);
    let seconds = watch(&mut playback, &state, |p| {
        let shown = p.shown(a).unwrap();
        // At the end the picture catches up with the battle, which here never moved.
        if shown.action.is_some() {
            assert!(shown.corner.1 <= last);
            last = shown.corner.1;
            nearest_end = nearest_end.min((shown.corner.0 - end.0 as f32).abs());
        }
    });
    assert!(nearest_end < 1.);
    // 9 straight cells and 4 diagonal ones: 240/16 of a cell, 3 strides, 5 clips of 6 frames.
    assert!((seconds - 30. * 0.066).abs() < 0.05, "{seconds}");
}

#[test]
fn strides_are_counted_as_the_game_does() {
    assert_eq!(strides(16, LENGTHS, false), 0);
    assert_eq!(strides(64, LENGTHS, false), 1); // 32 + half a stride
    assert_eq!(strides(63, LENGTHS, false), 0);
    // a flight adds one only when more than twice the ends is left over
    assert_eq!(strides(96, LENGTHS, true), 1);
    assert_eq!(strides(95, LENGTHS, true), 0);
    assert_eq!(strides(10, LENGTHS, true), 0);
}

#[test]
fn skipping_shows_the_battle_as_it_is() {
    let (mut state, a, t) = battle(50, 50);
    let mut playback = Playback::new(&state);
    let report = melee_attack(&mut state, a, t, &MeleeContext::default()).unwrap();
    playback.play(&struck(report));
    playback.update(&state, &mut Fixture, 0.01);
    playback.skip(&state);
    assert!(!playback.is_playing());
    assert_eq!(playback.shown(a).unwrap().number, state.unit(a).unwrap().body.count);
}
