//! Spells cast in battle, on fixture creatures and a small spell table of our own that keeps
//! the numbers and flags of the game's.

use h4_rules::battle::action::{next_turn, options, perform, Action, ActionReport};
use h4_rules::battle::after_hit::AfterHit;
use h4_rules::battle::area_spells::SpellTarget;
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
const NATURE: u8 = 4;

fn spell(name: &str) -> u8 {
    spells::KEYWORDS.iter().position(|k| *k == name).unwrap() as u8
}

fn table() -> SpellTable {
    let row = |name: &str, level, cost, school, flags, (base, increase, per_level)| {
        (spell(name), SpellRecord { flags, school: Some(school), base, increase, per_level, level, cost, in_battle: true, creature: None })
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
        row("fireball", 3, 5, CHAOS, DAMAGE | flag::LINE_OF_SIGHT, (40, 4, 1)),
        row("inferno", 4, 8, CHAOS, DAMAGE | flag::LINE_OF_SIGHT, (40, 4, 1)),
        row("fire ring", 3, 5, CHAOS, DAMAGE | flag::LINE_OF_SIGHT, (40, 4, 1)),
        row("armageddon", 5, 12, CHAOS, DAMAGE, (40, 4, 1)),
        row("burning hands", 1, 2, CHAOS, DAMAGE, (20, 2, 1)),
        row("chain lightning", 5, 12, CHAOS, DAMAGE | flag::LINE_OF_SIGHT, (80, 8, 1)),
        row("lightning", 3, 5, CHAOS, DAMAGE | flag::LINE_OF_SIGHT, (70, 7, 1)),
        row("cloud of confusion", 4, 8, CHAOS, CURSE | flag::RESISTIBLE, none),
        row("confusion", 2, 3, CHAOS, CURSE | flag::RESISTIBLE, none),
        row("choking gas", 1, 2, DEATH, CURSE | flag::FRIENDS | flag::RESISTIBLE, none),
        row("quicksand", 3, 5, CHAOS, DAMAGE, none),
        row("town gate", 3, 5, ORDER, BLESSING, none),
        row("summon stinkbug", 2, 3, NATURE, flag::AFFECTS_ELEMENTALS | flag::ENEMIES | flag::CURSE | flag::RESISTIBLE, none),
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
    let mine = ours.len();
    let rows = (0..mine).map(|i| (60, 45 + 5 * i as i32)).chain((0..theirs.len()).map(|i| (45, 45 + 5 * i as i32)));
    let places: Vec<_> = rows.collect();
    battle_at(ours, theirs, first, &places)
}

/// The same with everybody where we want: ours, then theirs.
fn battle_at(ours: Vec<Slot>, theirs: Vec<Slot>, first: usize, places: &[(i32, i32)]) -> (BattleState, Vec<UnitId>) {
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
    while next_turn(&mut state).unwrap() != Some(ids[first]) {
        state.finish_turn().unwrap();
    }
    (state, ids)
}

fn cast(state: &mut BattleState, name: &str, target: Option<UnitId>) -> Result<CastReport, String> {
    cast_at(state, name, target.map_or(SpellTarget::Nobody, SpellTarget::Unit))
}

fn cast_at(state: &mut BattleState, name: &str, target: SpellTarget) -> Result<CastReport, String> {
    let options = options(state)?;
    let ActionReport::Cast(report) = perform(state, &options, Action::Cast { spell: spell(name), target })?.report else {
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
    let known = ["magic arrow", "implosion", "bless", "quicksand"];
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

    let (state, u) = battle(vec![Slot::Hero(mage(&["town gate"], &[]))], vec![stack("orc", 9)], 0);
    assert_eq!(state.known_spells(u[0]), [spell("town gate")]);
    assert!(can(&state).is_empty(), "no rules for it yet");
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
    assert!(matches!(decision.action, Action::Cast { spell: s, target: SpellTarget::Unit(_) } if s == spell("implosion")));

    // A friend in good health needs no healing, and there is nothing else to cast.
    let (state, _) = battle(vec![Slot::Hero(mage(&["heal"], &[]))], vec![stack("orc", 9)], 0);
    assert!(!matches!(decide(&state).unwrap().action, Action::Cast { .. }));
    assert_eq!(state.unit(u[0]).unwrap().body.spell_points, 40);
}

/// The middle cell of a unit.
fn cell_of(state: &BattleState, unit: UnitId) -> (i32, i32) {
    let at = state.unit(unit).unwrap().position.unwrap().at;
    (at.0 + 1, at.1 + 1)
}

/// What every unit has lost since `before`.
fn lost(before: &BattleState, after: &BattleState) -> Vec<i32> {
    before.units().iter().map(|u| hits(before, u.id) - hits(after, u.id)).collect()
}

fn orcs(stacks: usize) -> Vec<Slot> {
    vec![stack("orc", 90); stacks]
}

/// 40 and 4 for each of ten levels; the hero of [`mage`] has no other skills.
const FIRE: i32 = 80;

#[test]
fn a_fireball_hits_everybody_near_the_cell() {
    let hero = Slot::Hero(mage(&["fireball", "inferno"], &[]));
    let (start, u) = battle(vec![hero], orcs(5), 0);
    let middle = cell_of(&start, u[3]);

    // The neighbours stand 5 cells away and are 3 wide: their edges are 3 and a half away.
    let mut state = start.clone();
    let report = cast_at(&mut state, "fireball", SpellTarget::Cell(middle)).unwrap();
    assert_eq!(lost(&start, &state), [0, 0, FIRE, FIRE, FIRE, 0]);
    assert_eq!(report.bursts.len(), 1);
    assert_eq!(points(&state, u[0]), 35);

    // An inferno reaches 7 cells. The place is just before the row, so that nobody hides it.
    let mut state = start.clone();
    let between = (middle.0 + 2, middle.1 + 2);
    cast_at(&mut state, "inferno", SpellTarget::Cell(between)).unwrap();
    assert_eq!(lost(&start, &state), [0, 0, FIRE, FIRE, FIRE, FIRE]);
}

#[test]
fn a_fireball_needs_an_enemy_there_but_spares_no_friend() {
    let ours = || vec![Slot::Hero(mage(&["fireball"], &[])), stack("orc", 90)];
    let (mut state, u) = battle(ours(), orcs(1), 0);
    let near_ours = cell_of(&state, u[1]);
    assert_eq!(state.aim_spell(u[0], spell("fireball"), near_ours), None);
    assert!(cast_at(&mut state, "fireball", SpellTarget::Cell(near_ours)).is_err());
    assert!(cast(&mut state, "fireball", Some(u[2])).is_err(), "it is aimed at cells");

    let (mut state, _) = battle_at(ours(), orcs(1), 0, &[(60, 45), (60, 50), (55, 50)]);
    let before = state.clone();
    cast_at(&mut state, "fireball", SpellTarget::Cell(near_ours)).unwrap();
    // The hero stands in it as well.
    assert_eq!(lost(&before, &state), [FIRE, FIRE, FIRE]);
}

#[test]
fn a_mirror_bursts_a_fireball_around_the_caster() {
    let ours = vec![Slot::Hero(mage(&["fireball"], &[])), stack("orc", 90)];
    let (mut state, u) = battle(ours, orcs(1), 0);
    state.add_effect(u[2], effect::MAGIC_MIRROR, 0).unwrap();
    let before = state.clone();
    let target = SpellTarget::Cell(cell_of(&state, u[2]));
    let report = cast_at(&mut state, "fireball", target).unwrap();
    // Half as strong, and whoever stands near the caster gets it too.
    assert_eq!(lost(&before, &state), [FIRE / 2, FIRE / 2, FIRE]);
    assert_eq!(report.bursts.len(), 2);

    // The dead send nothing back.
    let (mut state, u) = battle(vec![Slot::Hero(mage(&["fireball"], &[]))], vec![stack("orc", 1), stack("orc", 90)], 0);
    state.add_effect(u[1], effect::MAGIC_MIRROR, 0).unwrap();
    let target = SpellTarget::Cell(cell_of(&state, u[1]));
    let before = hits(&state, u[0]);
    cast_at(&mut state, "fireball", target).unwrap();
    assert_eq!(hits(&state, u[0]), before);
}

#[test]
fn a_mirror_sends_half_of_the_damage_back() {
    let (mut state, u) = battle(vec![Slot::Hero(mage(&["magic arrow"], &[]))], orcs(1), 0);
    state.add_effect(u[1], effect::MAGIC_MIRROR, 0).unwrap();
    let before = state.clone();
    cast(&mut state, "magic arrow", Some(u[1])).unwrap();
    assert_eq!(lost(&before, &state), [30, 60]);
}

#[test]
fn a_fire_ring_spares_who_stands_in_it() {
    let (start, u) = battle(vec![Slot::Hero(mage(&["fire ring"], &[]))], orcs(4), 0);
    let mut state = start.clone();
    cast(&mut state, "fire ring", Some(u[2])).unwrap();
    assert_eq!(lost(&start, &state), [0, FIRE, 0, FIRE, 0]);
    // The mouse on a unit means the unit, on an empty cell the cell.
    let aimed = |cell| start.aim_spell(u[0], spell("fire ring"), cell);
    assert_eq!(aimed(cell_of(&start, u[2])), Some(SpellTarget::Unit(u[2])));
    let (x, y) = cell_of(&start, u[2]);
    assert_eq!(aimed((x + 3, y)), Some(SpellTarget::Cell((x + 3, y))));
    // Nobody is near the hero.
    assert!(cast(&mut start.clone(), "fire ring", Some(u[0])).is_err());
}

#[test]
fn chain_lightning_grows_weaker() {
    let (start, u) = battle(vec![Slot::Hero(mage(&["chain lightning"], &[]))], orcs(6), 0);
    let mut state = start.clone();
    let report = cast(&mut state, "chain lightning", Some(u[1])).unwrap();
    // From the end of the row to the next one each time, five in all.
    assert_eq!(lost(&start, &state), [0, 160, 80, 40, 20, 10, 0]);
    assert_eq!(report.after.len(), 5);

    // The nearest one can be a friend, and the caster too; two equally near ones are left to
    // chance, but nobody is hit twice.
    let ours = vec![Slot::Hero(mage(&["chain lightning"], &[])), stack("orc", 90)];
    let (start, u) = battle(ours, orcs(1), 0);
    let mut state = start.clone();
    cast(&mut state, "chain lightning", Some(u[2])).unwrap();
    let mut all = lost(&start, &state);
    all.sort();
    assert_eq!(all, [40, 80, 160]);
}

#[test]
fn chain_lightning_in_a_mirror_starts_from_the_caster() {
    let (mut state, u) = battle(vec![Slot::Hero(mage(&["chain lightning"], &[]))], orcs(1), 0);
    state.add_effect(u[1], effect::MAGIC_MIRROR, 0).unwrap();
    let before = state.clone();
    cast(&mut state, "chain lightning", Some(u[1])).unwrap();
    // There: 160 and 80. Back: 80 to the hero, then 40.
    let expected = [hits(&before, u[0]).min(80 + 80), 160 + 40];
    assert_eq!(lost(&before, &state), expected);
}

#[test]
fn sparks_need_an_enemy_within_reach() {
    let hero = || Slot::Hero(mage(&["burning hands"], &[]));
    let (state, _) = battle(vec![hero()], orcs(1), 0);
    let far = options(&state).unwrap().strikes.iter().all(|s| !s.now);
    assert_eq!(targets(&state, "burning hands").is_empty(), far);

    // Two enemies side by side before the hero, one far behind him.
    let places = [(60, 45), (60, 50), (50, 45), (50, 49), (70, 45)];
    let (mut state, u) = battle_at(vec![hero(), stack("orc", 90)], orcs(3), 0, &places);
    let choice = options(&state).unwrap();
    // Straight before the first of them.
    let place = choice.strikes.iter().filter(|s| s.target == u[2] && s.now).max_by_key(|s| s.stand_at.0).unwrap();
    let before = state.clone();
    let report = cast_at(&mut state, "burning hands", SpellTarget::Near { target: u[2], stand_at: place.stand_at }).unwrap();
    assert_eq!(report.walked.unwrap().to, place.stand_at);
    assert_eq!(state.unit(u[0]).unwrap().position.unwrap().at, place.stand_at);
    // 20 and 2 for each level
    assert_eq!(lost(&before, &state), [0, 0, 40, 40, 0]);
}

#[test]
fn armageddon_spares_nobody() {
    let ours = vec![Slot::Hero(mage(&["armageddon"], &[])), stack("orc", 90)];
    let (start, u) = battle(ours, orcs(2), 0);
    let mut state = start.clone();
    cast(&mut state, "armageddon", None).unwrap();
    let all = hits(&start, u[0]).min(FIRE);
    assert_eq!(lost(&start, &state), [all, FIRE, FIRE, FIRE]);
}

#[test]
fn clouds_leave_effects() {
    let ours = vec![Slot::Hero(mage(&["cloud of confusion", "choking gas"], &[]))];
    let (start, u) = battle(ours, orcs(3), 0);
    let target = SpellTarget::Cell(cell_of(&start, u[2]));
    for (name, id) in [("cloud of confusion", effect::CONFUSION), ("choking gas", effect::CHOKING_GAS)] {
        let mut state = start.clone();
        cast_at(&mut state, name, target.clone()).unwrap();
        assert!(u[1..].iter().all(|&unit| state.unit(unit).unwrap().has_effect(id)), "{name}");
    }
}

#[test]
fn the_computer_throws_a_fireball_where_there_are_more() {
    let (state, u) = battle(vec![Slot::Hero(mage(&["fireball"], &[]))], orcs(3), 0);
    let Action::Cast { target, .. } = decide(&state).unwrap().action else { panic!("a spell") };
    assert_eq!(state.spell_catches(u[0], spell("fireball"), &target).len(), 3);
}

/// Its name says that it summons somebody, but the wasps are only a curse.
#[test]
fn a_swarm_of_wasps_costs_the_enemy_a_turn() {
    let hero = Slot::Hero(mage(&["summon stinkbug"], &[]));
    let (mut state, u) = battle(vec![hero], vec![stack("orc", 9), stack("skeleton", 9)], 0);
    assert_eq!(targets(&state, "summon stinkbug"), [u[1]], "the undead don't mind wasps");
    cast(&mut state, "summon stinkbug", Some(u[1])).unwrap();
    assert!(state.unit(u[1]).unwrap().has_effect(effect::SUMMON_STINKBUG));
    let round = state.turns().round;
    let mut acted = Vec::new();
    while let Some(unit) = next_turn(&mut state).unwrap() {
        if state.turns().round > round {
            break;
        }
        acted.push(unit);
        state.finish_turn().unwrap();
    }
    assert_eq!(acted, [u[2]]);
    assert!(!state.unit(u[1]).unwrap().has_effect(effect::SUMMON_STINKBUG), "for one turn only");
}
