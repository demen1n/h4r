//! What a hit does besides damage, on battles of fixture creatures that borrow the
//! abilities of real ones by their number. The spell table is a small one of our own.

use h4_rules::battle::action::{next_turn, options};
use h4_rules::battle::after_hit::AfterHit;
use h4_rules::battle::melee_command::{melee_attack, shoot, MeleeContext, MeleeReport, ShotContext, StackRules};
use h4_rules::battle::state::{BattleState, CombatEvent, UnitId, UnitPosition};
use h4_rules::battle::Side;
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::effects::{effect, flag};
use h4_rules::spells::{SpellRecord, SpellTable};
use h4_state::army::{Army, ArmyId, MapArmy, Stack, SLOTS};
use h4_state::Pos;

fn creature(name: &str) -> usize {
    KEYWORDS.iter().position(|k| *k == name).unwrap()
}

fn stats() -> Vec<CreatureStats> {
    let fixture = CreatureStats {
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
        shots: 8,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 10,
        alignment: 5,
        experience: 7,
    };
    vec![fixture; KEYWORDS.len()]
}

fn spells() -> SpellTable {
    const ALL: u32 = flag::ENEMIES | flag::AFFECTS_UNDEAD | flag::AFFECTS_MECHANICAL | flag::AFFECTS_ELEMENTALS;
    let curse = SpellRecord { flags: ALL | flag::CURSE, school: Some(2), base: 0, ..SpellRecord::default() };
    let poison = SpellRecord { flags: flag::ENEMIES | flag::CURSE | flag::DAMAGE, school: Some(2), base: 10, ..SpellRecord::default() };
    let bless = SpellRecord { flags: ALL | flag::FRIENDS | flag::BLESSING, school: Some(0), base: 0, ..SpellRecord::default() };
    let curses = [
        effect::CURSE, effect::WEAKNESS, effect::SLOW, effect::BLIND, effect::STUN, effect::BINDING,
        effect::FIRE_SHIELD, effect::STONE_GAZE, effect::AGING, effect::SHORT_HYPNOTISM,
    ];
    let mut list: Vec<_> = curses.into_iter().map(|id| (id, curse)).collect();
    list.extend([(effect::POISON, poison), (effect::BLESS, bless), (effect::HASTE, bless)]);
    SpellTable::from_records(&list)
}

fn battle(attacker: (&str, i32), defender: (&str, i32), seed: u32) -> (BattleState, UnitId, UnitId) {
    let army = |id, (name, count)| MapArmy {
        id: ArmyId(id),
        owner: Some(0),
        at: Pos { level: 0, row: 3, col: 4 },
        army: Army::of(&[Stack { creature: creature(name), count }]),
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS], garrison_of: None, goal: None, ship: None,
    };
    let field = BattlefieldGrid::standard(CellSurface::default());
    let mut state = BattleState::from_armies(&army(10, attacker), &army(20, defender), &stats(), field, seed).unwrap();
    state.set_spells(spells());
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    state.deploy(ids[0], UnitPosition { at: (48, 48), size: 1 }).unwrap();
    state.deploy(ids[1], UnitPosition { at: (49, 48), size: 1 }).unwrap();
    (state, ids[0], ids[1])
}

fn strike(state: &mut BattleState, from: UnitId, to: UnitId) -> MeleeReport {
    let context =
        MeleeContext { attacker: StackRules::of_unit(state, from), target: StackRules::of_unit(state, to), moved: 0 };
    let report = melee_attack(state, from, to, &context).unwrap();
    // Whatever happened, the battle can be saved and loaded.
    assert_eq!(BattleState::from_json(&state.to_json().unwrap()).unwrap(), *state);
    report
}

fn has(state: &BattleState, unit: UnitId, id: u8) -> bool {
    state.unit(unit).unwrap().has_effect(id)
}

#[test]
fn a_poisoned_shot_hurts_every_round_for_a_quarter_of_its_damage() {
    let (mut state, a, t) = battle(("venom spawn", 20), ("peasant", 200), 1);
    let context = ShotContext { attacker: StackRules::of_unit(&state, a), penalty: 1, ..Default::default() };
    let shot = shoot(&mut state, a, t, &context).unwrap().strike;
    let poison = state.unit(t).unwrap().effect(effect::POISON).unwrap().strength;
    assert_eq!(poison, shot.damage / 4);
    assert_eq!(shot.after, [AfterHit::Effect { unit: t, effect: effect::POISON }]);

    let mut left = state.unit(t).unwrap().total_hits().unwrap();
    for _ in 0..4 {
        let unit = next_turn(&mut state).unwrap().unwrap();
        if unit == t {
            let now = state.unit(t).unwrap().total_hits().unwrap();
            assert_eq!(left - now, poison);
            left = now;
        }
        state.finish_turn().unwrap();
    }
}

#[test]
fn poison_can_end_the_battle() {
    let (mut state, _, t) = battle(("peasant", 1), ("peasant", 1), 1);
    state.add_effect(t, effect::POISON, 100).unwrap();
    while let Some(unit) = next_turn(&mut state).unwrap() {
        assert_ne!(unit, t);
        state.finish_turn().unwrap();
    }
    assert!(state.result().is_some());
    assert!(state.unit(t).unwrap().body.effects.is_empty());
}

#[test]
fn a_stunned_unit_loses_one_turn() {
    let (mut state, a, t) = battle(("peasant", 5), ("peasant", 5), 1);
    state.add_effect(t, effect::STUN, 0).unwrap();
    let mut acted = Vec::new();
    for _ in 0..3 {
        acted.push(next_turn(&mut state).unwrap().unwrap());
        state.finish_turn().unwrap();
    }
    assert!(acted.contains(&t), "the stun wears off");
    assert_eq!(acted.iter().filter(|u| **u == a).count(), 2);
    assert_eq!(state.events().iter().filter(|e| matches!(e, CombatEvent::TurnSkipped { .. })).count(), 1);
}

#[test]
fn effects_against_each_other_cancel_and_change_the_numbers() {
    let (mut state, a, _) = battle(("peasant", 5), ("peasant", 5), 1);
    state.add_effect(a, effect::HASTE, 0).unwrap();
    assert_eq!(state.speed(a), 9);
    state.add_effect(a, effect::SLOW, 0).unwrap();
    assert!(!has(&state, a, effect::HASTE));
    assert_eq!(state.speed(a), 3);
}

#[test]
fn a_mummys_curse_and_a_waspworts_weakness_stay_on_the_target() {
    let (mut state, a, t) = battle(("mummy", 10), ("peasant", 100), 1);
    strike(&mut state, a, t);
    assert!(has(&state, t, effect::CURSE));
    let (mut state, a, t) = battle(("waspwort", 10), ("peasant", 100), 1);
    strike(&mut state, a, t);
    assert!(has(&state, t, effect::WEAKNESS));
    // The dead have no blood and no strength to lose.
    let (mut state, a, t) = battle(("waspwort", 10), ("skeleton", 100), 1);
    strike(&mut state, a, t);
    assert!(!has(&state, t, effect::WEAKNESS));
}

#[test]
fn a_magic_mirror_sends_the_curse_back_too() {
    let (mut state, a, t) = battle(("mummy", 100), ("evil sorceress", 100), 1);
    strike(&mut state, a, t);
    assert!(has(&state, t, effect::CURSE) && has(&state, a, effect::CURSE));
}

#[test]
fn a_fire_shield_burns_who_strikes() {
    let (mut state, a, t) = battle(("peasant", 100), ("efreet", 100), 1);
    let report = strike(&mut state, a, t);
    let first = &report.strikes[0];
    let burnt = report.strikes.iter().flat_map(|s| &s.after).find_map(|after| match after {
        AfterHit::Damage { unit, effect: effect::FIRE_SHIELD, losses } if *unit == a => Some(losses.damage),
        _ => None,
    });
    // A quarter, rounded up.
    assert_eq!(burnt, Some((first.damage + 3) / 4));
}

#[test]
fn a_vampire_brings_its_own_back() {
    let (mut state, a, t) = battle(("vampire", 100), ("peasant", 500), 1);
    state.kill(a, 90).unwrap();
    let report = strike(&mut state, a, t);
    let blood = (report.strikes[0].damage + 1) / 2;
    let unit = state.unit(a).unwrap();
    assert_eq!(unit.total_hits().unwrap(), 10 * 10 + blood);
    // Nothing to drink from the undead.
    let (mut state, a, t) = battle(("vampire", 100), ("zombie", 500), 1);
    state.kill(a, 90).unwrap();
    strike(&mut state, a, t);
    assert_eq!(state.unit(a).unwrap().total_hits(), Some(100));
}

#[test]
fn a_medusa_turns_creatures_to_stone() {
    // Level 1 suffers two and a half times over: 250 of 100 per mille, a quarter of the dice.
    let (mut state, a, t) = battle(("medusa", 40), ("peasant", 1000), 1);
    let context = ShotContext { attacker: StackRules::of_unit(&state, a), penalty: 1, ..Default::default() };
    let shot = shoot(&mut state, a, t, &context).unwrap().strike;
    let stoned = shot.after.iter().find_map(|after| match after {
        AfterHit::Killed { by_stone: true, losses, .. } => Some(losses.killed),
        _ => None,
    });
    assert!((1..=40).contains(&stoned.unwrap()), "{shot:?}");
}

#[test]
fn without_a_spell_table_a_hit_is_only_a_hit() {
    let (mut state, a, t) = battle(("mummy", 10), ("efreet", 100), 1);
    state.set_spells(SpellTable::default());
    let report = strike(&mut state, a, t);
    assert!(report.strikes.iter().all(|s| s.after.is_empty()));
    assert!(state.unit(t).unwrap().body.effects.is_empty());
}

#[test]
fn a_mantis_holds_its_prey_until_it_walks_away() {
    let (mut state, a, t) = battle(("mantis", 200), ("peasant", 200), 1);
    strike(&mut state, a, t);
    assert!(has(&state, t, effect::BINDING));
    assert_eq!(state.unit(a).unwrap().body.holds, Some(t));
    state.kill(a, 200).unwrap();
    assert!(!has(&state, t, effect::BINDING), "a dead mantis holds nobody");
}

/// The dice of a purpose thrown so far, `(first, second)`.
fn dice_of(state: &BattleState, wanted: u32) -> Vec<(u32, u32)> {
    let of = |event: &CombatEvent| match event {
        CombatEvent::Rolled { first, second, purpose, .. } if *purpose == wanted => Some((*first, *second)),
        _ => None,
    };
    state.events().iter().filter_map(of).collect()
}

#[test]
fn a_minotaur_blocks_a_third_of_the_hits_whole() {
    let mut blocked = 0;
    for seed in 0..300 {
        let (mut state, peasant, minotaur) = battle(("peasant", 50), ("minotaur", 50), seed);
        let report = strike(&mut state, peasant, minotaur);
        let first = &report.strikes[0];
        assert_eq!(first.victim, minotaur);
        assert_eq!(dice_of(&state, 0x11), [(minotaur.0, 0)], "one die, the peasants can't block");
        if first.blocked {
            blocked += 1;
            assert_eq!((first.damage, first.losses.killed), (0, 0));
            // No luck die for it, and the answer comes after it, not together.
            assert_eq!(dice_of(&state, 0x1b), [(peasant.0, minotaur.0)]);
            assert!(!report.strikes[1].simultaneous);
        } else {
            assert!(first.damage > 0 && report.strikes[1].simultaneous);
        }
    }
    assert!((70..=110).contains(&blocked), "about 30% of 300: {blocked}");
}

#[test]
fn a_stunned_minotaur_blocks_nothing() {
    let (mut state, peasant, minotaur) = battle(("peasant", 50), ("minotaur", 50), 1);
    state.add_effect(minotaur, effect::STUN, 0).unwrap();
    strike(&mut state, peasant, minotaur);
    assert!(dice_of(&state, 0x11).is_empty());
}

#[test]
fn fortune_makes_every_blow_weaker_and_misfortune_stronger() {
    let damage = |luck: Option<u8>| {
        let (mut state, peasant, squire) = battle(("peasant", 50), ("orc", 50), 5);
        state.set_spells(SpellTable::from_records(&[]));
        if let Some(id) = luck {
            state.add_effect(squire, id, 0).unwrap();
        }
        strike(&mut state, peasant, squire).strikes[0].damage
    };
    let plain = damage(None);
    assert_eq!(damage(Some(effect::FORTUNE)), plain * 2 / 3);
    assert_eq!(damage(Some(effect::MISFORTUNE)), plain + plain / 2);
}

#[test]
fn a_hypnotized_unit_fights_for_the_other_side_for_one_turn() {
    let (mut state, a, t) = battle(("peasant", 20), ("peasant", 20), 1);
    let controller = |state: &BattleState| state.unit(t).unwrap().controller();
    while next_turn(&mut state).unwrap() != Some(a) {
        state.finish_turn().unwrap();
    }
    assert!(options(&state).unwrap().strikes.iter().any(|s| s.target == t));
    state.add_effect(t, effect::SHORT_HYPNOTISM, 0).unwrap();
    assert_eq!(controller(&state), Side::Attacker);
    // No enemy is left, and still nobody has won. Its new side doesn't trust it and may strike.
    assert!(state.result().is_none());
    assert_eq!(options(&state).unwrap().strikes.first().map(|s| s.target), Some(t));
    let context = MeleeContext {
        attacker: StackRules::of_unit(&state, a),
        target: StackRules::of_unit(&state, t),
        moved: 0,
    };
    assert!(melee_attack(&mut state.clone(), a, t, &context).is_ok());

    state.finish_turn().unwrap();
    while next_turn(&mut state).unwrap() != Some(t) {
        state.finish_turn().unwrap();
        // The order of turns knows it, and a saved battle too.
        assert_eq!(BattleState::from_json(&state.to_json().unwrap()).unwrap(), state);
    }
    assert_eq!(controller(&state), Side::Attacker);
    state.finish_turn().unwrap();
    assert_eq!(controller(&state), Side::Defender);
    assert_eq!(BattleState::from_json(&state.to_json().unwrap()).unwrap(), state);
}

#[test]
fn a_second_hypnotist_brings_a_unit_back() {
    let (mut state, _, t) = battle(("peasant", 20), ("peasant", 20), 1);
    state.add_effect(t, effect::HYPNOTIZE, 0).unwrap();
    state.add_effect(t, effect::SHORT_HYPNOTISM, 0).unwrap();
    assert_eq!(state.unit(t).unwrap().controller(), Side::Defender);
    assert!(!has(&state, t, effect::HYPNOTIZE) && !has(&state, t, effect::SHORT_HYPNOTISM));
}

#[test]
fn a_dead_unit_is_its_own_again() {
    let (mut state, _, t) = battle(("peasant", 20), ("peasant", 1), 1);
    next_turn(&mut state).unwrap();
    state.add_effect(t, effect::HYPNOTIZE, 0).unwrap();
    state.kill(t, 1).unwrap();
    assert_eq!(state.unit(t).unwrap().controller(), Side::Defender);
    assert_eq!(state.result().unwrap().winner, Some(Side::Attacker));
    assert_eq!(BattleState::from_json(&state.to_json().unwrap()).unwrap(), state);
}

#[test]
fn a_mermaid_hypnotizes_three_times_out_of_ten() {
    let mut hypnotized = 0;
    for seed in 0..200 {
        let (mut state, a, t) = battle(("mermaid", 5), ("peasant", 200), seed);
        let report = strike(&mut state, a, t);
        let effect = AfterHit::Effect { unit: t, effect: effect::SHORT_HYPNOTISM };
        assert_eq!(report.strikes.iter().any(|s| s.after.contains(&effect)), has(&state, t, effect::SHORT_HYPNOTISM));
        hypnotized += usize::from(has(&state, t, effect::SHORT_HYPNOTISM));
    }
    assert!((40..80).contains(&hypnotized), "{hypnotized} of 200");
}

fn reloaded(state: &BattleState) {
    assert_eq!(&BattleState::from_json(&state.to_json().unwrap()).unwrap(), state);
}

#[test]
fn shields_take_damage_before_the_unit_does() {
    let (mut state, _, t) = battle(("peasant", 20), ("peasant", 5), 1);
    state.add_effect(t, effect::CELESTIAL_ARMOR, 15).unwrap();
    state.add_effect(t, effect::LIFE_DRAIN, 10).unwrap();
    assert_eq!(state.unit(t).unwrap().total_hits(), Some(75));
    state.add_damage(t, 12, false).unwrap();
    assert_eq!(state.apply_damage(t).unwrap().damage, 0);
    assert_eq!(state.unit(t).unwrap().effect(effect::CELESTIAL_ARMOR).unwrap().strength, 3);
    // 3 for the armor, 10 for the other one, 12 for the unit.
    state.add_damage(t, 25, false).unwrap();
    let losses = state.apply_damage(t).unwrap();
    assert_eq!((losses.damage, losses.killed, losses.count), (12, 1, 4));
    assert!(!has(&state, t, effect::CELESTIAL_ARMOR) && !has(&state, t, effect::LIFE_DRAIN));
    reloaded(&state);
}

#[test]
fn wounds_shrink_with_the_hit_points_when_an_effect_ends() {
    let (mut state, _, t) = battle(("peasant", 20), ("peasant", 5), 1);
    state.add_effect(t, effect::DRAGON_STRENGTH, 0).unwrap();
    assert_eq!(state.unit(t).unwrap().hit_points(), 20);
    state.add_damage(t, 15, false).unwrap();
    assert_eq!(state.apply_damage(t).unwrap().killed, 0);
    assert_eq!(state.unit(t).unwrap().wounds_without_effects(), 7);
    reloaded(&state);
    state.remove_effect(t, effect::DRAGON_STRENGTH).unwrap();
    // 15 of 20 become 7 of 10: nobody dies of it.
    let unit = state.unit(t).unwrap();
    assert_eq!((unit.hit_points(), unit.body.wounds, unit.body.count), (10, 7, 5));
    reloaded(&state);
}

#[test]
fn raised_creatures_fall_when_their_spell_is_dispelled() {
    for dispels in [effect::DISPEL, effect::ANTI_MAGIC] {
        let (mut state, _, t) = battle(("peasant", 20), ("peasant", 5), 1);
        state.add_effect(t, effect::RAISE_SKELETONS, 0).unwrap();
        state.add_effect(t, dispels, 0).unwrap();
        assert!(!state.unit(t).unwrap().alive());
        reloaded(&state);
    }
}

/// Damage of the lightning of 10 thunderbirds: to the victim and back to the birds.
fn lightning(victim_effect: Option<u8>) -> (i32, i32) {
    let (mut state, a, t) = battle(("thunderbird", 10), ("peasant", 200), 1);
    let record = SpellRecord { flags: flag::ENEMIES | flag::DAMAGE, school: Some(2), base: 0, ..SpellRecord::default() };
    state.set_spells(SpellTable::from_records(&[(effect::LIGHTNING, record)]));
    if let Some(id) = victim_effect {
        state.add_effect(t, id, 0).unwrap();
    }
    // Two hundred would kill the birds before the lightning is back.
    state.add_effect(t, effect::STUN, 0).unwrap();
    let report = strike(&mut state, a, t);
    let to = |whom| {
        report.strikes.iter().flat_map(|s| &s.after).find_map(|after| match after {
            AfterHit::Damage { unit, effect: effect::LIGHTNING, losses } if *unit == whom => Some(losses.damage),
            _ => None,
        })
    };
    (to(t).unwrap_or(0), to(a).unwrap_or(0))
}

#[test]
fn lightning_is_resisted_and_comes_back_from_a_mirror() {
    assert_eq!(lightning(None), (300, 0));
    assert_eq!(lightning(Some(effect::MAGIC_RESISTANCE)), (150, 0));
    // The birds have a hundred hit points in all.
    assert_eq!(lightning(Some(effect::MAGIC_MIRROR)), (300, 100));
}
