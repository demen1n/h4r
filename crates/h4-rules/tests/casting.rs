//! Spells cast in battle, on fixture creatures and a small spell table of our own that keeps
//! the numbers and flags of the game's.

use h4_rules::battle::action::{next_turn, options, perform, Action, ActionReport};
use h4_rules::battle::after_hit::AfterHit;
use h4_rules::battle::casting::{Aim, CastReport};
use h4_rules::battle::outcome::Left;
use h4_rules::battle::state::{BattleState, CombatEvent, UnitId, UnitPosition};
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::combat_ai::decide;
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::effects::{effect, flag};
use h4_rules::spells::{self, SpellRecord, SpellTable};
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::Pos;

const EVERY_KIND: u32 = flag::AFFECTS_UNDEAD | flag::AFFECTS_MECHANICAL | flag::AFFECTS_ELEMENTALS;
const CURSE: u32 = EVERY_KIND | flag::ENEMIES | flag::CURSE;
const BLESSING: u32 = EVERY_KIND | flag::FRIENDS | flag::BLESSING;
const DAMAGE: u32 = EVERY_KIND | flag::ENEMIES | flag::FRIENDS | flag::DAMAGE;

const LIFE: u8 = 0;
const ORDER: u8 = 1;
const DEATH: u8 = 2;
const CHAOS: u8 = 3;

fn spell(name: &str) -> u8 {
    spells::KEYWORDS.iter().position(|k| *k == name).unwrap() as u8
}

fn table() -> SpellTable {
    let row = |name: &str, level, cost, school, flags, (base, increase, per_level)| {
        (spell(name), SpellRecord { flags, school: Some(school), base, increase, per_level, level, cost, in_battle: true })
    };
    let none = (0, 0, 0);
    SpellTable::from_records(&[
        row("magic arrow", 1, 2, CHAOS, DAMAGE | flag::LINE_OF_SIGHT, (30, 3, 1)),
        row("implosion", 4, 8, CHAOS, DAMAGE, (90, 9, 1)),
        row("holy word", 1, 2, LIFE, DAMAGE, (45, 4, 1)),
        row("curse", 1, 2, DEATH, CURSE | flag::RESISTIBLE, none),
        row("mass curse", 3, 5, DEATH, CURSE | flag::RESISTIBLE, none),
        row("poison", 1, 2, DEATH, CURSE | flag::DAMAGE | flag::RESISTIBLE, (10, 1, 1)),
        row("hand of death", 5, 12, DEATH, CURSE | flag::FRIENDS | flag::RESISTIBLE, (1, 1, 10)),
        row("life drain", 2, 3, DEATH, DAMAGE | flag::RESISTIBLE, (10, 1, 1)),
        row("bless", 1, 2, LIFE, BLESSING, none),
        row("mass bless", 3, 5, LIFE, BLESSING, none),
        row("heal", 2, 3, LIFE, BLESSING, (50, 5, 1)),
        row("exorcism", 1, 2, LIFE, BLESSING, none),
        row("celestial armor", 2, 3, LIFE, BLESSING, (50, 5, 1)),
        row("magic leech", 3, 5, DEATH, CURSE, none),
        row("spell shackle", 2, 3, CHAOS, CURSE, none),
        row("power drain", 2, 3, ORDER, CURSE, none),
        row("mana flare", 2, 3, CHAOS, BLESSING | flag::ENEMIES, none),
        row("cowardice", 2, 3, ORDER, CURSE, none),
        row("magic mirror", 3, 5, CHAOS, BLESSING, none),
        row("pain mirror", 5, 12, ORDER, BLESSING | flag::ENEMIES, none),
        row("fortune", 2, 3, 4, BLESSING, none),
        row("fireball", 3, 5, CHAOS, DAMAGE, (40, 4, 1)),
    ])
}

fn number(name: &str) -> usize {
    KEYWORDS.iter().position(|k| *k == name).unwrap()
}

/// Who fights: creatures of 10 hit points. The skeletons serve death, everybody else might.
fn creatures() -> Vec<CreatureStats> {
    KEYWORDS
        .iter()
        .map(|name| CreatureStats {
            keyword: name.to_string(),
            name: String::new(),
            level: 1,
            hit_points: 10,
            damage_low: 2,
            damage_high: 4,
            attack: 10,
            defense: 10,
            speed: 1,
            movement: 5,
            shots: 0,
            spell_points: if *name == "mage" { 16 } else { 0 },
            spell_power: if *name == "mage" { 24 } else { 0 },
            weekly_growth: 10,
            alignment: match *name {
                "skeleton" => 2,
                "squire" => 0,
                _ => 5,
            },
            experience: 7,
        })
        .collect()
}

fn stack(name: &str, count: i32) -> Slot {
    Slot::Creatures(Stack { creature: number(name), count })
}

/// A hero of level 10 who knows these spells, grandmaster of all magic.
fn mage(known: &[&str], more_skills: &[(u8, u8)]) -> Hero {
    let mut hero = Hero::new(0, true);
    hero.level = 10;
    hero.spells = known.iter().map(|name| spell(name)).collect();
    hero.spell_points = 40;
    hero.skills = (4..9).map(|school| (school, 4)).chain(more_skills.iter().copied()).collect();
    hero
}

/// The two armies in two rows facing each other, on the turn of `first`.
fn battle(ours: Vec<Slot>, theirs: Vec<Slot>, first: usize) -> (BattleState, Vec<UnitId>) {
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
            garrison_of: None,
        }
    };
    let mine = ours.len();
    let field = BattlefieldGrid::standard(CellSurface::default());
    let mut state = BattleState::from_armies(&army(1, ours), &army(2, theirs), &creatures(), field, 5).unwrap();
    state.set_spells(table());
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    for (i, &id) in ids.iter().enumerate() {
        let at = if i < mine { (60, 45 + 5 * i as i32) } else { (45, 45 + 5 * (i - mine) as i32) };
        state.deploy(id, UnitPosition { at, size: 3 }).unwrap();
    }
    while next_turn(&mut state).unwrap() != Some(ids[first]) {
        state.finish_turn().unwrap();
    }
    (state, ids)
}

fn cast(state: &mut BattleState, name: &str, target: Option<UnitId>) -> Result<CastReport, String> {
    let options = options(state)?;
    let ActionReport::Cast(report) = perform(state, &options, Action::Cast { spell: spell(name), target })? else {
        panic!("a spell");
    };
    // Whatever happened, the battle can be saved and loaded.
    assert_eq!(BattleState::from_json(&state.to_json().unwrap()).unwrap(), *state);
    Ok(report)
}

/// Whom the active unit can aim a spell at; nobody if it can't cast it.
fn targets(state: &BattleState, name: &str) -> Vec<UnitId> {
    let list = options(state).unwrap().spells;
    list.into_iter().find(|s| s.spell == spell(name)).map_or(Vec::new(), |s| s.targets)
}

fn hits(state: &BattleState, unit: UnitId) -> i32 {
    state.unit(unit).unwrap().total_hits().unwrap()
}

fn points(state: &BattleState, unit: UnitId) -> i32 {
    state.unit(unit).unwrap().body.spell_points
}

#[test]
fn a_hero_hurts_an_enemy_by_level_and_skills() {
    // Pyromancy (31) of a master and expert sorcery (32): 100 + 80 + 60 percent.
    let hero = mage(&["magic arrow"], &[(31, 3), (32, 2)]);
    let (mut state, u) = battle(vec![Slot::Hero(hero), stack("orc", 5)], vec![stack("orc", 100)], 0);
    // The own stack can't be shot at.
    assert_eq!(targets(&state, "magic arrow"), [u[2]]);
    let report = cast(&mut state, "magic arrow", Some(u[2])).unwrap();
    // 30 and 3 for each level
    assert_eq!(1000 - hits(&state, u[2]), (30 + 3 * 10) * 240 / 100);
    assert!(matches!(report.after[..], [AfterHit::Damage { unit, .. }] if unit == u[2]));
    assert_eq!((report.cost, points(&state, u[0])), (2, 38));
    assert_eq!(state.unit(u[0]).unwrap().facing % 2, 0);
    assert_ne!(state.turns().active, Some(u[0]), "the turn is over");
}

#[test]
fn a_spell_needs_skill_points_and_rules() {
    let known = ["magic arrow", "implosion", "bless", "fireball"];
    let mut hero = mage(&known, &[(7, 0), (4, 4)]);
    hero.spell_points = 2;
    let (state, u) = battle(vec![Slot::Hero(hero)], vec![stack("orc", 9)], 0);
    let can = |state: &BattleState| options(state).unwrap().spells.iter().map(|s| s.spell).collect::<Vec<_>>();
    // Implosion is of the fourth level, and basic chaos opens only the first.
    assert_eq!(state.known_spells(u[0]), [spell("bless"), spell("magic arrow")]);
    assert!(can(&state).contains(&spell("magic arrow")));

    let mut poor = mage(&known, &[]);
    poor.spell_points = 1;
    let (state, _) = battle(vec![Slot::Hero(poor)], vec![stack("orc", 9)], 0);
    assert!(can(&state).is_empty());

    let (state, _) = battle(vec![Slot::Hero(mage(&known, &[]))], vec![stack("orc", 9)], 0);
    assert!(!can(&state).contains(&spell("fireball")), "no rules for areas yet");
}

#[test]
fn blessings_are_for_friends_and_once_is_enough() {
    let hero = Slot::Hero(mage(&["bless", "mass bless"], &[]));
    let (mut state, u) = battle(vec![stack("orc", 5), stack("troll", 5), hero], vec![stack("orc", 9)], 2);
    assert!(!targets(&state, "bless").contains(&u[3]));
    cast(&mut state, "bless", Some(u[0])).unwrap();
    assert!(state.unit(u[0]).unwrap().has_effect(effect::BLESS));
    while next_turn(&mut state).unwrap() != Some(u[2]) {
        state.finish_turn().unwrap();
    }
    assert!(!targets(&state, "bless").contains(&u[0]));
    let mass = options(&state).unwrap().spells.into_iter().find(|s| s.spell == spell("mass bless")).unwrap();
    assert_eq!(mass.aim, Aim::All);
    assert!(mass.targets.contains(&u[1]) && !mass.targets.contains(&u[0]));
    // The effect that stays is that of the single spell.
    let report = cast(&mut state, "mass bless", None).unwrap();
    assert!(report.after.contains(&AfterHit::Effect { unit: u[1], effect: effect::BLESS }));
    assert!(state.unit(u[1]).unwrap().has_effect(effect::BLESS));
}

#[test]
fn an_order_that_makes_no_sense_changes_nothing() {
    let (mut state, u) = battle(vec![Slot::Hero(mage(&["curse"], &[]))], vec![stack("orc", 9)], 0);
    let before = state.clone();
    assert!(cast(&mut state, "curse", Some(u[0])).is_err());
    assert!(cast(&mut state, "curse", None).is_err());
    assert!(cast(&mut state, "bless", Some(u[0])).is_err());
    assert_eq!(state, before);
}

#[test]
fn a_mirror_sends_curses_back() {
    let (mut state, u) = battle(vec![Slot::Hero(mage(&["curse"], &[]))], vec![stack("orc", 9)], 0);
    state.add_effect(u[1], effect::MAGIC_MIRROR, 0).unwrap();
    let report = cast(&mut state, "curse", Some(u[1])).unwrap();
    let cursed = |unit| AfterHit::Effect { unit, effect: effect::CURSE };
    assert_eq!(report.after, [cursed(u[1]), cursed(u[0])]);
}

#[test]
fn holy_word_is_for_the_dead() {
    let theirs = vec![stack("skeleton", 9), stack("orc", 9)];
    let (state, u) = battle(vec![Slot::Hero(mage(&["holy word"], &[]))], theirs, 0);
    assert_eq!(targets(&state, "holy word"), [u[1]]);
}

#[test]
fn healing_closes_wounds_and_takes_poison_off() {
    let hero = Slot::Hero(mage(&["heal", "exorcism"], &[]));
    let (mut state, u) = battle(vec![stack("orc", 5), hero], vec![stack("orc", 9)], 1);
    assert!(targets(&state, "heal").is_empty() && targets(&state, "exorcism").is_empty());
    state.add_damage(u[0], 17, false).unwrap();
    state.apply_damage(u[0]).unwrap();
    state.add_effect(u[0], effect::POISON, 3).unwrap();
    assert_eq!(targets(&state, "exorcism"), [u[0]]);
    cast(&mut state, "heal", Some(u[0])).unwrap();
    // One of five has died and stays dead.
    assert_eq!(hits(&state, u[0]), 40);
    assert!(!state.unit(u[0]).unwrap().has_effect(effect::POISON));
}

#[test]
fn death_takes_creatures_and_drained_life_protects() {
    let known = ["hand of death", "life drain"];
    let theirs = || vec![stack("squire", 9), stack("orc", 9)];
    let (mut state, u) = battle(vec![Slot::Hero(mage(&known, &[]))], theirs(), 0);
    cast(&mut state, "hand of death", Some(u[2])).unwrap();
    assert_eq!(state.unit(u[2]).unwrap().body.count, 7);

    let (mut state, u) = battle(vec![Slot::Hero(mage(&known, &[]))], theirs(), 0);
    assert_eq!(targets(&state, "life drain"), [u[1]], "only servants of life and nature");
    let before = hits(&state, u[0]);
    cast(&mut state, "life drain", None).unwrap();
    assert_eq!((hits(&state, u[1]), hits(&state, u[0]) - before), (70, 10));
}

#[test]
fn curses_on_a_caster_make_magic_dear() {
    let theirs = || vec![Slot::Hero(mage(&["curse"], &[]))];
    let start = || battle(vec![Slot::Hero(mage(&["magic leech", "implosion"], &[]))], theirs(), 0);
    let cost = |state: &BattleState, unit| state.spell_cost(unit, spell("implosion"));

    let (mut state, u) = start();
    assert_eq!(cost(&state, u[0]), 8);
    for (id, expected) in [(effect::MANA_FLARE, 6), (effect::POWER_DRAIN, 14), (effect::MAGIC_LEECH, 22)] {
        state.add_effect(u[0], id, 0).unwrap();
        assert_eq!(cost(&state, u[0]), expected);
    }

    // The leech gets half of what the other spends.
    let (mut state, u) = start();
    cast(&mut state, "magic leech", Some(u[1])).unwrap();
    state.add_effect(u[1], effect::SPELL_SHACKLE, 0).unwrap();
    while next_turn(&mut state).unwrap() != Some(u[1]) {
        state.finish_turn().unwrap();
    }
    let (had, healthy) = (points(&state, u[0]), hits(&state, u[1]));
    let report = cast(&mut state, "curse", Some(u[0])).unwrap();
    assert_eq!((report.cost, points(&state, u[1]), points(&state, u[0])), (4, 36, had + 2));
    // and the shackle hurts for all four points
    assert_eq!(healthy - hits(&state, u[1]), 40);
}

#[test]
fn a_coward_leaves_the_strong_alone() {
    let theirs = vec![stack("orc", 1), stack("orc", 900)];
    let (mut state, u) = battle(vec![Slot::Hero(mage(&["curse"], &[]))], theirs, 0);
    assert_eq!(targets(&state, "curse"), [u[1], u[2]]);
    state.add_effect(u[0], effect::COWARDICE, 0).unwrap();
    assert_eq!(targets(&state, "curse"), [u[1]]);
}

#[test]
fn a_stack_of_mages_casts_as_one() {
    let (mut state, u) = battle(vec![stack("mage", 20)], vec![stack("orc", 900)], 0);
    // Poison grows with the number: 10 * 24% * 20 mages.
    assert_eq!(state.spell_power(u[0], effect::POISON), 48);
    assert_eq!(state.known_spells(u[0]), [spell("curse"), spell("poison")], "only what this table has");
    cast(&mut state, "poison", Some(u[1])).unwrap();
    assert_eq!(state.unit(u[1]).unwrap().effect(effect::POISON).unwrap().strength, 48);
    assert_eq!(points(&state, u[0]), 14);
}

#[test]
fn celestial_armor_is_for_the_caster_and_grows_stale() {
    let ours = vec![stack("orc", 9), Slot::Hero(mage(&["celestial armor"], &[]))];
    let (mut state, u) = battle(ours, vec![stack("orc", 9)], 1);
    assert_eq!(targets(&state, "celestial armor"), [u[1]]);
    let before = hits(&state, u[1]);
    cast(&mut state, "celestial armor", None).unwrap();
    assert_eq!(hits(&state, u[1]) - before, 100);
    assert!(targets_of(&state, u[1], "celestial armor").is_empty(), "no stronger than what is there");
}

fn targets_of(state: &BattleState, unit: UnitId, name: &str) -> Vec<UnitId> {
    let list = state.castable(unit).unwrap();
    list.into_iter().find(|s| s.spell == spell(name)).map_or(Vec::new(), |s| s.targets)
}

#[test]
fn trolls_and_spells_close_wounds_every_round() {
    let (mut state, u) = battle(vec![stack("troll", 5)], vec![stack("orc", 9)], 0);
    state.add_damage(u[0], 7, false).unwrap();
    state.apply_damage(u[0]).unwrap();
    state.finish_turn().unwrap();
    while next_turn(&mut state).unwrap() != Some(u[0]) {
        state.finish_turn().unwrap();
    }
    assert_eq!(hits(&state, u[0]), 50);
    assert!(state.events().iter().any(|e| matches!(e, CombatEvent::Healed { healed: 7, .. })));
}

#[test]
fn spent_points_are_gone_after_the_battle() {
    let hero = mage(&["implosion"], &[]);
    let (mut state, u) = battle(vec![Slot::Hero(hero)], vec![stack("orc", 9)], 0);
    cast(&mut state, "implosion", Some(u[1])).unwrap();
    let result = state.result().expect("nine orcs are no match for 180 damage");
    assert!(matches!(result.left[0][0], Some(Left { count: 1, spell_points: 32, .. })));
}

#[test]
fn the_computer_casts_what_helps() {
    // The enemy is far away: a hero without spells could only walk or wait.
    let hero = mage(&["implosion", "curse"], &[]);
    let (state, u) = battle(vec![Slot::Hero(hero)], vec![stack("orc", 90), stack("orc", 9)], 0);
    let decision = decide(&state).unwrap();
    assert!(matches!(decision.action, Action::Cast { spell: s, target: Some(_) } if s == spell("implosion")));

    // A friend in good health needs no healing, and there is nothing else to cast.
    let (state, _) = battle(vec![Slot::Hero(mage(&["heal"], &[]))], vec![stack("orc", 9)], 0);
    assert!(!matches!(decide(&state).unwrap().action, Action::Cast { .. }));
    assert_eq!(state.unit(u[0]).unwrap().body.spell_points, 40);
}
