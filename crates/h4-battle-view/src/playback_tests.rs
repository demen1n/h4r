//! The playback with made-up animations: no game data, no window.

use h4_rules::battle::area_spells::{Burst, SpellTarget};
use h4_rules::battle::casting::CastReport;
use h4_rules::battle::melee_command::{melee_attack, ranged_attack, MeleeContext, MeleeReport, RangedContext};
use h4_rules::battle::state::UnitPosition;
use h4_rules::battlefield::{BattlefieldGrid, CellOccupant, CellSurface, CombatFootprint, PlacedObstacle};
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
    fn gate_seconds(&self) -> f32 {
        0.4
    }
    fn walk_lengths(&mut self, _: &BattleUnit) -> Option<WalkLengths> {
        Some(LENGTHS)
    }
    fn spell_clip(&mut self, _: u8) -> Option<SpellClip> {
        Some(SpellClip { steps: 5, milliseconds: 150 })
    }
    fn effect_clip(&mut self, _: &str, _: &'static str, _: u8) -> Option<Clip> {
        Some(Clip { frames: 4, fps: 10, key_frame: 0 })
    }
    fn missile_stride(&mut self, _: &str) -> Option<u32> {
        Some(64)
    }
    fn muzzle(&mut self, _: &BattleUnit, _: u8) -> Option<(i32, i32, i32)> {
        Some((8, 8, 50))
    }
    fn height(&mut self, _: &BattleUnit) -> i32 {
        100
    }
}

fn battle(attackers: i32, defenders: i32) -> (BattleState, UnitId, UnitId) {
    // The abilities go by the creature's number: take one that walks.
    let walks = |id: &usize| {
        let own = abilities::of_creature(*id);
        !own.contains(&abilities::FLYING) && !own.contains(&abilities::TELEPORT)
    };
    battle_of((0..74).find(walks).unwrap(), attackers, defenders, (49, 48))
}

/// Two stacks of one creature: the attackers at (48, 48), the defenders at `there`.
fn battle_of(creature: usize, attackers: i32, defenders: i32, there: (i32, i32)) -> (BattleState, UnitId, UnitId) {
    battle_on(BattlefieldGrid::standard(CellSurface::default()), creature, attackers, defenders, there)
}

fn battle_on(
    field: BattlefieldGrid,
    creature: usize,
    attackers: i32,
    defenders: i32,
    there: (i32, i32),
) -> (BattleState, UnitId, UnitId) {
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
        spell_points: 0,
        spell_power: 0,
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
        growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None,
    };
    let mut state = BattleState::from_armies(&army(10, attackers), &army(20, defenders), &stats, field, 4321).unwrap();
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    state.deploy(ids[0], UnitPosition { at: (48, 48), size: 1 }).unwrap();
    state.deploy(ids[1], UnitPosition { at: there, size: 1 }).unwrap();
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
    playback.play(&ActionReport::Moved(MoveReport { unit: a, from: (48, 48), to: end, path, cost: 0, opened_gate: false }));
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

fn flight(name: &str, cells: i32) -> Flight {
    let missile = (0..74).filter_map(missiles::of_creature).find(|m| m.name == name).unwrap();
    let hit = Hit { victim: UnitId(1), number: 1, died: false, blocked: false, damage: 0, killed: 0, luck: TargetLuck::Normal };
    let clip = Clip { frames: 4, fps: 10, key_frame: 0 };
    let length = cells * 16;
    Flight { missile, facing: 0, from: (0, 8, 50), to: (length, 8, 50), length, stride: 64, clip, clock: 0., hits: vec![hit] }
}

#[test]
fn a_lobbed_missile_rises_and_comes_down_on_its_target() {
    // 40 cells are 10 moves of 4 cells.
    let mut arrow = flight("arrow", 40);
    let mut heights = Vec::new();
    for made in 0..=10 {
        arrow.clock = (made as f32 + 0.5) * MISSILE_TICK;
        assert!(!arrow.arrived());
        let effect = arrow.effect();
        assert_eq!(effect.at.0, made as f32 * 4.);
        heights.push(effect.height as i32 - 50);
    }
    // Each move changes the height by 2 · 10 − 2, then 4 less every time.
    let steps: Vec<_> = heights.windows(2).map(|h| h[1] - h[0]).collect();
    assert_eq!(steps, [18, 14, 10, 6, 2, -2, -6, -10, -14, -18]);
    arrow.clock += MISSILE_TICK;
    assert!(arrow.arrived());

    let mut beam = flight("beam", 41);
    beam.clock = 5.5 * MISSILE_TICK;
    assert_eq!(beam.effect().height, 50.);
    assert_eq!(beam.moves(), 11); // the last move is a short one
}

#[test]
fn a_shot_hits_when_its_missile_arrives() {
    let crossbowman = 11;
    let (mut state, a, t) = battle_of(crossbowman, 50, 50, (72, 72));
    let mut playback = Playback::new(&state);
    let report = ranged_attack(&mut state, a, t, &RangedContext { penalty: 1, ..Default::default() }).unwrap();
    playback.play(&ActionReport::Shot(report));
    let mut flew = 0;
    watch(&mut playback, &state, |p| {
        let effects = p.effects();
        if !effects.is_empty() {
            flew += 1;
            assert_eq!(effects[0].model, "missile.arrow");
            assert_eq!(p.shown(t).unwrap().number, 50);
        }
    });
    // 34 cells: 9 moves and the hit, 33 ms each; watched every 10 ms.
    assert!((31..=35).contains(&flew), "{flew}");
    assert!(state.unit(t).unwrap().body.count < 50);
}

/// A blow of the first unit with something made up that it did besides.
#[test]
fn the_explosion_of_a_catapult_has_three_parts() {
    let catapult = h4_rules::creatures::KEYWORDS.iter().position(|k| *k == "catapult").unwrap();
    let (mut state, a, t) = battle_of(catapult, 5, 500, (80, 48));
    let mut playback = Playback::new(&state);
    let report = ranged_attack(&mut state, a, t, &RangedContext { penalty: 1, ..Default::default() }).unwrap();
    playback.play(&ActionReport::Shot(report));
    let mut seen = Vec::new();
    watch(&mut playback, &state, |p| {
        for effect in p.effects() {
            if effect.model == "spells.Fireball" && seen.last() != Some(&(effect.action, effect.frame)) {
                seen.push((effect.action, effect.frame));
            }
        }
    });
    let parts = ["prewalk", "walk", "postwalk"];
    let expected: Vec<_> = parts.iter().flat_map(|&part| (0..4).map(move |frame| (part, frame))).collect();
    assert_eq!(seen, expected);
}

fn blow_with(after: impl Fn(UnitId, UnitId) -> Vec<AfterHit>) -> (BattleState, Playback, UnitId, UnitId) {
    let (mut state, a, t) = battle(50, 50);
    let mut playback = Playback::new(&state);
    let mut report = melee_attack(&mut state, a, t, &MeleeContext::default()).unwrap();
    report.strikes.truncate(1);
    report.strikes[0].after = after(a, t);
    playback.play(&struck(report));
    (state, playback, a, t)
}

#[test]
fn an_effect_is_seen_once_the_blow_has_landed() {
    let (state, mut playback, _, t) =
        blow_with(|_, t| vec![AfterHit::Effect { unit: t, effect: effect::STUN }]);
    let mut seen = Vec::new();
    watch(&mut playback, &state, |p| {
        for shown in p.spells() {
            assert_eq!((shown.unit, shown.spell), (t, effect::STUN));
            assert!(p.shown(t).unwrap().number < 50, "shown before the losses");
            if seen.last() != Some(&shown.step) {
                seen.push(shown.step);
            }
        }
    });
    assert_eq!(seen, [0, 1, 2, 3, 4]);
}

#[test]
fn a_fire_shield_burns_when_the_blows_are_over() {
    let losses = Losses { damage: 20, killed: 2, count: 41, died: false };
    let (state, mut playback, a, _) =
        blow_with(|a, _| vec![AfterHit::Damage { unit: a, effect: effect::FIRE_SHIELD, losses }]);
    let (mut burnt, mut flinched) = (false, false);
    watch(&mut playback, &state, |p| {
        let striker = p.shown(a).unwrap();
        if p.spells().iter().any(|s| s.spell == effect::FIRE_SHIELD) {
            burnt = true;
            assert_eq!((striker.action, striker.number), (None, 50));
        }
        if striker.action.is_some_and(|(action, _)| action == "flinch") {
            flinched = true;
            assert!(burnt);
            assert_eq!(striker.number, 41);
        }
    });
    assert!(burnt && flinched);
}

/// The changes of the colours of `unit`, each once.
fn tints(playback: &mut Playback, state: &BattleState, unit: UnitId) -> Vec<Option<(Tint, f32)>> {
    let mut seen = Vec::new();
    watch(playback, state, |p| {
        let tint = p.shown(unit).unwrap().tint;
        if seen.last() != Some(&tint) {
            seen.push(tint);
        }
    });
    seen
}

#[test]
fn a_frozen_unit_turns_blue_little_by_little_and_stays_so() {
    let (mut state, mut playback, _, t) =
        blow_with(|_, t| vec![AfterHit::Effect { unit: t, effect: effect::FROZEN }]);
    let curse = h4_rules::spells::SpellRecord { flags: u32::MAX, school: None, base: 0, ..Default::default() };
    state.set_spells(h4_rules::spells::SpellTable::from_records(&[(effect::FROZEN, curse)]));
    state.add_effect(t, effect::FROZEN, 0).unwrap();
    let seen = tints(&mut playback, &state, t);
    let expected: Vec<_> =
        std::iter::once(None).chain((0..=16).map(|i| Some((Tint::Ice, i as f32 / 16.)))).collect();
    assert_eq!(seen, expected);
}

#[test]
fn who_is_left_of_the_stoned_gets_its_colours_back() {
    let losses = Losses { damage: 20, killed: 2, count: 41, died: false };
    let (state, mut playback, _, t) =
        blow_with(|_, t| vec![AfterHit::Killed { unit: t, by_stone: true, losses }]);
    let seen = tints(&mut playback, &state, t);
    assert_eq!(seen[seen.len() - 2..], [Some((Tint::Stone, 1.)), None]);
}

#[test]
fn a_blocked_blow_shows_a_shield() {
    let (mut state, a, t) = battle(50, 50);
    let mut playback = Playback::new(&state);
    let mut report = melee_attack(&mut state, a, t, &MeleeContext::default()).unwrap();
    report.strikes.truncate(1);
    report.strikes[0].blocked = true;
    playback.play(&struck(report));
    let (mut shield, mut blocks) = (false, false);
    watch(&mut playback, &state, |p| {
        shield |= p.spells().iter().any(|s| s.spell == effect::BLOCK);
        let action = p.shown(t).unwrap().action.map(|a| a.0);
        blocks |= action == Some("block");
        assert_ne!(action, Some("flinch"));
    });
    assert!(shield && blocks);
}

#[test]
fn poison_and_a_lost_turn_are_played_one_after_the_other() {
    let (state, a, _) = battle(50, 50);
    let mut playback = Playback::new(&state);
    playback.play_turn_start(&[
        CombatEvent::DamageApplied { unit: a, damage: 10, killed: 1, count: 49, wounds: 0 },
        CombatEvent::TurnSkipped { unit: a, effect: effect::STUN },
        CombatEvent::TurnSkipped { unit: a, effect: effect::FROZEN },
    ]);
    let mut spells = Vec::new();
    watch(&mut playback, &state, |p| {
        for shown in p.spells() {
            if spells.last() != Some(&shown.spell) {
                spells.push(shown.spell);
            }
        }
    });
    assert_eq!(spells, [effect::POISON, effect::STUN]);
}

#[test]
fn a_hypnotized_unit_has_a_sign() {
    let (mut state, a, t) = battle(50, 50);
    state.add_effect(t, effect::HYPNOTIZE, 0).unwrap();
    let playback = Playback::new(&state);
    assert_eq!(playback.shown(t).unwrap().sign, Some(effect::HYPNOTIZE_SIGN));
    assert_eq!(playback.shown(a).unwrap().sign, None);
}

/// Everything told over the units until the playback is over.
fn told(playback: &mut Playback, state: &BattleState) -> Vec<Message> {
    let mut all = Vec::new();
    while playback.is_playing() {
        playback.update(state, &mut Fixture, 0.02);
        all.extend(playback.take_messages());
    }
    all
}

#[test]
fn a_blow_tells_the_damage_and_the_deaths() {
    let (mut state, a, t) = battle(50, 50);
    let mut playback = Playback::new(&state);
    let mut report = melee_attack(&mut state, a, t, &MeleeContext::default()).unwrap();
    report.strikes.truncate(1);
    report.strikes[0].losses = Losses { damage: 25, killed: 2, count: 48, died: false };
    report.strikes[0].luck = TargetLuck::Unlucky;
    playback.play(&struck(report));
    let expected = Message { unit: t, lines: vec![(Icon::UnluckyDamage, 25), (Icon::Deaths, 2)] };
    assert_eq!(told(&mut playback, &state), [expected]);
}

#[test]
fn the_stoned_are_told_once() {
    let losses = Losses { damage: 0, killed: 2, count: 41, died: false };
    let (state, mut playback, _, t) =
        blow_with(|_, t| vec![AfterHit::Killed { unit: t, by_stone: true, losses }]);
    let told = told(&mut playback, &state);
    assert_eq!(told.last(), Some(&Message { unit: t, lines: vec![(Icon::Stoned, 2)] }));
    assert_eq!(told.iter().filter(|m| m.lines[0].0 == Icon::Stoned).count(), 1);
}

#[test]
fn a_spell_works_when_it_is_cast() {
    let (mut state, a, t) = battle(50, 50);
    let mut playback = Playback::new(&state);
    state.add_damage(t, 25, false).unwrap();
    let losses = state.apply_damage(t).unwrap();
    let after = vec![AfterHit::Damage { unit: t, effect: effect::LIGHTNING, losses }, AfterHit::Resisted { unit: a }];
    playback.play(&ActionReport::Cast(CastReport { caster: a, spell: effect::LIGHTNING, cost: 2, target: SpellTarget::Unit(t), walked: None, bursts: Vec::new(), after }));
    playback.update(&state, &mut Fixture, 0.15);
    assert_eq!(playback.shown(a).unwrap().action, Some(("cast_spell", 2)));
    assert!(playback.spells().is_empty());
    playback.update(&state, &mut Fixture, 0.06);
    assert_eq!(playback.spells().iter().map(|s| s.unit).collect::<Vec<_>>(), [t]);
    // The losses show when the picture is over.
    assert_eq!(playback.shown(t).unwrap().number, 50);
    let messages = told(&mut playback, &state);
    assert_eq!(messages, [Message { unit: t, lines: vec![(Icon::Damage, 25), (Icon::Deaths, 2)] }]);
    assert_eq!(playback.shown(t).unwrap().number, 48);
}

#[test]
fn bursts_are_seen_where_a_spell_is_cast() {
    let (state, a, _) = battle(50, 50);
    let models = |spell, bursts| {
        let mut playback = Playback::new(&state);
        let target = SpellTarget::Cell((50, 50));
        playback.play(&ActionReport::Cast(CastReport { caster: a, spell, cost: 5, target, walked: None, bursts, after: Vec::new() }));
        playback.update(&state, &mut Fixture, 0.15);
        assert!(playback.effects().is_empty(), "not before the caster has raised his hand");
        playback.update(&state, &mut Fixture, 0.2);
        let shown = playback.effects();
        while playback.is_playing() {
            playback.update(&state, &mut Fixture, 0.1);
        }
        shown
    };
    let at = (50 * 16 + 8, 50 * 16 + 8);
    let explosion = models(0x2b, vec![Burst { at, ring: None }]);
    assert_eq!(explosion.iter().map(|e| (e.model.as_str(), e.at)).collect::<Vec<_>>(), [("spells.Fireball", (50.5, 50.5))]);
    // Flames all around, each as far from the middle.
    let ring = models(0x29, vec![Burst { at, ring: Some(24) }]);
    assert_eq!(ring.len(), 7);
    for flame in ring {
        let (x, y) = (flame.at.0 - 50.5, flame.at.1 - 50.5);
        assert!(((x * x + y * y).sqrt() - 2.5).abs() < 0.1);
    }
}

#[test]
fn an_explosion_hurts_at_once() {
    let (mut state, a, t) = battle(50, 50);
    let mut playback = Playback::new(&state);
    state.add_damage(t, 25, false).unwrap();
    let losses = state.apply_damage(t).unwrap();
    let after = vec![AfterHit::Damage { unit: t, effect: 0x2b, losses }];
    let bursts = vec![Burst { at: (808, 808), ring: None }];
    let target = SpellTarget::Cell((50, 50));
    playback.play(&ActionReport::Cast(CastReport { caster: a, spell: 0x2b, cost: 5, target, walked: None, bursts, after }));
    playback.update(&state, &mut Fixture, 0.15);
    playback.update(&state, &mut Fixture, 0.2);
    assert!(playback.spells().is_empty(), "no picture over the unit");
    assert_eq!(playback.shown(t).unwrap().number, 48);
}

#[test]
fn a_newcomer_is_seen_when_the_spell_is_cast_and_the_dead_stand_up() {
    let (mut state, a, t) = battle(50, 50);
    let cast = |after| {
        let (spell, target) = (effect::RESURRECTION, SpellTarget::Unit(t));
        ActionReport::Cast(CastReport { caster: a, spell, cost: 5, target, walked: None, bursts: Vec::new(), after })
    };
    let before = state.clone();
    state.kill(t, 50).unwrap();
    // The unit that comes is one that the playback hasn't seen yet.
    let mut playback = Playback::new(&state);
    playback.shown.remove(&t);
    playback.play(&cast(vec![AfterHit::Appeared { unit: t, spell: effect::CLONE }]));
    playback.update(&before, &mut Fixture, 0.15);
    assert!(playback.shown(t).is_none());
    playback.update(&before, &mut Fixture, 0.06);
    assert_eq!(playback.shown(t).unwrap().number, 50);

    // The dead go through their fall backwards.
    let mut playback = Playback::new(&state);
    assert!(!playback.shown(t).unwrap().alive);
    playback.play(&cast(vec![AfterHit::Healed { unit: t, revived: 50, healed: 0 }]));
    let mut frames = Vec::new();
    watch(&mut playback, &before, |p| {
        let shown = p.shown(t).unwrap();
        if let (true, Some(("die", frame))) = (shown.alive, shown.action) {
            frames.push(frame);
        }
    });
    frames.dedup();
    assert_eq!(frames.iter().rev().take(6).copied().collect::<Vec<_>>(), [0, 1, 2, 3, 4, 5]);
    assert_eq!(playback.shown(t).unwrap().action, None);

    // Used up, the bodies are gone.
    let mut playback = Playback::new(&state);
    playback.play(&cast(vec![AfterHit::Vanished { unit: t }]));
    playback.update(&state, &mut Fixture, 0.21);
    assert!(playback.shown(t).is_none());
}

#[test]
fn a_pushed_unit_slides_and_a_teleported_one_is_there_at_once() {
    let (state, a, t) = battle(50, 50);
    let corners = |pushed| {
        let mut playback = Playback::new(&state);
        let (from, to) = ((49, 48), (57, 48));
        let (spell, target) = (0x1c, SpellTarget::Push { unit: t, direction: (10, 0) });
        let after = vec![AfterHit::Carried { unit: t, from, to, pushed }];
        playback.play(&ActionReport::Cast(CastReport { caster: a, spell, cost: 2, target, walked: None, bursts: Vec::new(), after }));
        playback.update(&state, &mut Fixture, 0.21); // the spell is cast
        let hand = playback.effects().iter().map(|e| (e.at, e.facing)).collect::<Vec<_>>();
        let at_once = playback.shown(t).unwrap().corner;
        if pushed {
            assert!(at_once.0 < 57.);
            playback.update(&state, &mut Fixture, 0.3);
        }
        (hand, playback.shown(t).unwrap().corner)
    };
    // The hand is at the edge from which it pushes, toward larger x.
    let size = f32::from(state.unit(t).unwrap().position.unwrap().size);
    let (hand, corner) = corners(true);
    assert_eq!(hand, [((49., 48. + size / 2.), 4)]);
    assert!(corner.0 > 49. && corner.0 < 57., "{corner:?}");
    assert_eq!(corners(false), (vec![], (57., 48.)));
}

#[test]
fn quicksand_opens_cell_by_cell_and_then_stays() {
    let (before, a, _) = battle(50, 50);
    let mut playback = Playback::new(&before);
    // The same battle on a field that already has the sand.
    let cells = vec![(40, 40), (40, 41)];
    let mut field = BattlefieldGrid::standard(CellSurface::default());
    for (id, &at) in (1000..).zip(&cells) {
        let occupant = CellOccupant { id, skip_blocking: true, half_movement: true, ..Default::default() };
        field.add_obstacle(PlacedObstacle { at, footprint: CombatFootprint { size: 1 }, occupant }).unwrap();
    }
    let (state, ..) = battle_on(field, 1, 50, 50, (49, 48));
    let target = SpellTarget::Sand(cells.clone());
    let after = vec![AfterHit::Quicksand];
    playback.play(&ActionReport::Cast(CastReport { caster: a, spell: 0x7b, cost: 3, target, walked: None, bursts: Vec::new(), after }));
    playback.update(&state, &mut Fixture, 0.21);
    assert_eq!(playback.effects().iter().map(|e| e.at).collect::<Vec<_>>(), [(40.5, 40.5), (40.5, 41.5)]);
    assert!(playback.sand().is_empty());
    while playback.is_playing() {
        playback.update(&state, &mut Fixture, 0.1);
    }
    assert_eq!(playback.sand(), cells);
}

#[test]
fn whoever_is_reborn_falls_first() {
    let (mut state, a, t) = battle(50, 50);
    let mut playback = Playback::new(&state);
    let report = melee_attack(&mut state, a, t, &MeleeContext::default()).unwrap();
    playback.play(&struck(report));
    let after = vec![AfterHit::Healed { unit: t, revived: 3, healed: 0 }];
    let (spell, target) = (effect::REBIRTH, SpellTarget::Nobody);
    playback.play_rebirths(&[CastReport { caster: t, spell, cost: 5, target, walked: None, bursts: Vec::new(), after }]);
    let mut spells = Vec::new();
    watch(&mut playback, &state, |p| spells.extend(p.spells().iter().map(|s| s.spell)));
    assert!(spells.contains(&effect::REBIRTH));
}

/// Everything heard until the end.
fn heard(playback: &mut Playback, state: &BattleState) -> Vec<Cue> {
    while playback.is_playing() {
        playback.update(state, &mut Fixture, 0.02);
    }
    playback.take_cues()
}

#[test]
fn a_blow_is_heard_as_it_begins() {
    let (mut state, a, t) = battle(100, 1);
    let mut playback = Playback::new(&state);
    let report = melee_attack(&mut state, a, t, &MeleeContext::default()).unwrap();
    playback.play(&struck(report));
    playback.update(&state, &mut Fixture, 0.01);
    assert_eq!(playback.take_cues(), [Cue::Action(a, "melee"), Cue::Action(t, "melee")]);
    // the blows go on without a sound of their own; the attackers may flinch
    let rest = heard(&mut playback, &state);
    assert!(rest.contains(&Cue::Action(t, "die")), "{rest:?}");
    assert!(!rest.contains(&Cue::Action(a, "melee")));
}

#[test]
fn a_walk_is_heard_all_the_way() {
    let (state, a, _) = battle(5, 5);
    let path: Vec<_> = (1..=9).map(|i| (48, 48 - i)).collect();
    let walk = ActionReport::Moved(MoveReport { unit: a, from: (48, 48), to: path[8], path, cost: 0, opened_gate: false });
    let mut playback = Playback::new(&state);
    playback.play(&walk);
    playback.update(&state, &mut Fixture, 0.1);
    assert_eq!(playback.take_cues(), [Cue::WalkBegins(a)]);
    assert_eq!(heard(&mut playback, &state), [Cue::WalkEnds]);
    // also when the player doesn't want to see the rest of it
    playback.play(&walk);
    playback.update(&state, &mut Fixture, 0.1);
    playback.skip(&state);
    assert_eq!(playback.take_cues(), [Cue::WalkBegins(a), Cue::WalkEnds]);
    // what never began isn't heard
    playback.play(&walk);
    playback.skip(&state);
    assert_eq!(playback.take_cues(), []);
}

#[test]
fn nobody_walks_before_the_gate_is_open() {
    let (state, a, _) = battle(5, 5);
    let (from, to) = ((48, 48), (48, 47));
    let walk = MoveReport { unit: a, from, to, path: vec![to], cost: 0, opened_gate: true };
    let mut playback = Playback::new(&state);
    playback.play(&ActionReport::Moved(walk));
    for _ in 0..4 {
        playback.update(&state, &mut Fixture, 0.1);
        assert_eq!(playback.shown(a).unwrap().corner, (48., 48.));
    }
    assert_eq!(playback.take_cues(), [Cue::GateMoves]);
    assert_eq!(heard(&mut playback, &state), [Cue::WalkBegins(a), Cue::WalkEnds]);
}

#[test]
fn spells_are_heard_once() {
    let (mut state, a, t) = battle(50, 50);
    state.add_damage(t, 25, false).unwrap();
    let losses = state.apply_damage(t).unwrap();
    let sounds = |spell, after| {
        let mut playback = Playback::new(&state);
        let (target, bursts) = (SpellTarget::Nobody, Vec::new());
        playback.play(&ActionReport::Cast(CastReport { caster: a, spell, cost: 2, target, walked: None, bursts, after }));
        heard(&mut playback, &state)
    };
    let hand = Cue::Action(a, "cast_spell");
    // over the unit, and then it flinches
    let lightning = sounds(effect::LIGHTNING, vec![AfterHit::Damage { unit: t, effect: effect::LIGHTNING, losses }]);
    assert_eq!(lightning, [hand, Cue::Spell(effect::LIGHTNING), Cue::Action(t, "flinch")]);
    // an explosion has no picture over the unit
    let fireball = sounds(0x2b, vec![AfterHit::Damage { unit: t, effect: 0x2b, losses }]);
    assert_eq!(fireball, [hand, Cue::Spell(0x2b), Cue::Action(t, "flinch")]);
    // two units get the same
    let slowed = |unit| AfterHit::Effect { unit, effect: effect::AGING };
    assert_eq!(sounds(0x02, vec![slowed(a), slowed(t)]), [hand, Cue::Spell(effect::AGING)]);
    assert_eq!(sounds(0x02, vec![AfterHit::Resisted { unit: t }]), [hand]);
}
