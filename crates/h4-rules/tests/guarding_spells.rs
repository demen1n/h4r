//! Spells that guard or forbid, on fixture creatures and a small spell table that keeps the
//! numbers and flags of the game's.

use h4_rules::battle::action::{next_turn, options, perform, Action, ActionReport, Performed};
use h4_rules::battle::after_hit::AfterHit;
use h4_rules::battle::area_spells::SpellTarget;
use h4_rules::battle::casting::CastReport;
use h4_rules::battle::state::{BattleState, CombatEvent, UnitId, UnitPosition};
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::effects::{effect, flag};
use h4_rules::spells::{self, SpellRecord, SpellTable};
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::Pos;

const ANYBODY: u32 = flag::AFFECTS_UNDEAD | flag::AFFECTS_MECHANICAL | flag::AFFECTS_ELEMENTALS;
const HELPS: u32 = ANYBODY | flag::FRIENDS | flag::BLESSING;
const HARMS: u32 = ANYBODY | flag::ENEMIES | flag::CURSE;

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
        row("cowardice", 2, 3, 1, HARMS, 0, 0),
        row("divine intervention", 5, 12, 0, HELPS | flag::BODIES, 50, 0),
        row("guardian angel", 5, 12, 0, HELPS, 2, 0),
        row("martyr", 2, 3, 0, HELPS, 0, 0),
        row("sanctuary", 5, 12, 0, HELPS, 0, 0),
        row("steal all enchantments", 5, 12, 1, HARMS, 0, 0),
        row("steal enchantment", 2, 3, 1, HARMS, 0, 0),
        row("magic arrow", 1, 2, 3, ANYBODY | flag::ENEMIES | flag::DAMAGE, 25, 0),
        row("bless", 1, 1, 0, HELPS, 0, 0),
        row("bloodlust", 1, 1, 3, HELPS, 0, 0),
        row("weakness", 1, 1, 2, HARMS, 0, 0),
        row("poison", 1, 1, 2, HARMS, 0, 0),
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
    let count = ours.len();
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
    for (i, &id) in ids.iter().enumerate() {
        let at = if i < count { (60, 45 + 5 * i as i32) } else { (45, 45 + 5 * (i - count) as i32) };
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

/// Finish the active turn and go on to the unit's next one.
fn next_turn_of(state: &mut BattleState, unit: UnitId) {
    if state.turns().active == Some(unit) {
        state.finish_turn().unwrap();
    }
    turn_of(state, unit);
}

fn count(state: &BattleState, unit: UnitId) -> i32 {
    state.unit(unit).unwrap().body.count
}

fn has(state: &BattleState, unit: UnitId, name: &str) -> bool {
    state.unit(unit).unwrap().has_effect(spell(name))
}

fn arrow(state: &mut BattleState, target: UnitId) -> Performed {
    act(state, Action::Cast { spell: spell("magic arrow"), target: SpellTarget::Unit(target) }).unwrap()
}

#[test]
fn a_coward_only_touches_those_who_have_fewer_hit_points() {
    let ours = vec![stack("squire", 10), stack("crossbowman", 10)];
    let (mut state, u) = battle(ours, vec![stack("orc", 10), stack("orc", 9)]);
    let targets = |state: &BattleState| {
        let mut all: Vec<_> = options(state).unwrap().strikes.iter().map(|s| s.target).collect();
        all.dedup();
        all
    };
    assert_eq!(targets(&state), [u[2], u[3]]);
    let place = options(&state).unwrap().strikes[0].stand_at;
    state.add_effect(u[0], effect::COWARDICE, 0).unwrap();
    // as many hit points are already too many
    assert!(state.is_cowed_by(u[0], u[2]));
    assert_eq!(targets(&state), [u[3]]);
    assert!(act(&mut state, Action::Strike { target: u[2], stand_at: place }).is_err());
}

#[test]
fn nothing_gets_to_a_unit_in_a_sanctuary_until_it_acts() {
    let (mut state, u) = battle(
        vec![stack("squire", 10), mage(&["sanctuary", "bless"])],
        vec![stack("orc", 10), mage(&["magic arrow", "weakness"])],
    );
    turn_of(&mut state, u[1]);
    cast(&mut state, "sanctuary", SpellTarget::Nobody).unwrap();
    assert!(has(&state, u[0], "sanctuary") && has(&state, u[1], "sanctuary"));
    turn_of(&mut state, u[2]);
    assert!(options(&state).unwrap().strikes.is_empty());
    turn_of(&mut state, u[3]);
    assert!(options(&state).unwrap().spells.is_empty());

    // The squires walk and stay safe, then strike and aren't any more.
    turn_of(&mut state, u[0]);
    act(&mut state, Action::MoveTo { at: (58, 45) }).unwrap();
    assert!(has(&state, u[0], "sanctuary"));
    turn_of(&mut state, u[0]);
    let options = options(&state).unwrap();
    let strike = options.strikes.iter().find(|s| s.target == u[2]).unwrap();
    act(&mut state, Action::Strike { target: u[2], stand_at: strike.stand_at }).unwrap();
    assert!(!has(&state, u[0], "sanctuary") && has(&state, u[1], "sanctuary"));
}

#[test]
fn a_side_has_to_wait_for_its_next_sanctuary() {
    let (mut state, u) = battle(vec![mage(&["sanctuary", "bless"])], vec![stack("orc", 10)]);
    let can_cast = |state: &BattleState| options(state).unwrap().spells.iter().any(|s| s.spell == effect::SANCTUARY);
    cast(&mut state, "sanctuary", SpellTarget::Nobody).unwrap();
    let round = state.turns().round;
    state.remove_effect(u[0], effect::SANCTUARY).unwrap();
    // It ended early: three rounds from now instead of nine from the spell.
    let mut waited = 0;
    loop {
        next_turn_of(&mut state, u[0]);
        if can_cast(&state) {
            break;
        }
        waited += 1;
        assert!(waited < 10);
    }
    assert_eq!(state.turns().round, round + 3);
}

#[test]
fn a_martyr_takes_the_damage_and_what_it_cannot_take_stays() {
    let (mut state, u) = battle(
        vec![stack("squire", 10), stack("pikeman", 2), mage(&["martyr"])],
        vec![mage(&["magic arrow"])],
    );
    turn_of(&mut state, u[2]);
    // Nobody suffers for itself.
    let alone = SpellTarget::Martyr { martyr: u[1], ward: u[1] };
    assert!(cast(&mut state, "martyr", alone).is_err());
    cast(&mut state, "martyr", SpellTarget::Martyr { martyr: u[1], ward: u[0] }).unwrap();
    assert!(has(&state, u[0], "martyr") && !has(&state, u[1], "martyr"));

    turn_of(&mut state, u[3]);
    let power = state.spell_power(u[3], spell("magic arrow"));
    assert!(power > 20);
    let ActionReport::Cast(report) = arrow(&mut state, u[0]).report else { panic!("not a spell") };
    // The two pikemen have only 20 hit points.
    assert_eq!(count(&state, u[1]), 0);
    let lost = 100 - state.unit(u[0]).unwrap().total_hits().unwrap();
    assert_eq!(lost, power - 20);
    let by_martyr = |a: &&AfterHit| matches!(a, AfterHit::Damage { unit, effect: effect::MARTYR, .. } if *unit == u[1]);
    assert_eq!(report.after.iter().filter(by_martyr).count(), 1);
    // Without a martyr the spell is over.
    assert!(!has(&state, u[0], "martyr"));
}

#[test]
fn a_martyr_who_changes_sides_suffers_for_nobody() {
    let ours = vec![mage(&["martyr"]), stack("squire", 10), stack("squire", 10)];
    let (mut state, ids) = battle(ours, vec![stack("squire", 10)]);
    cast(&mut state, "martyr", SpellTarget::Martyr { martyr: ids[1], ward: ids[2] }).unwrap();
    assert!(has(&state, ids[2], "martyr"));
    // It is the martyr that counts: the ward keeps it even under the enemy's orders.
    let mut other = state.clone();
    other.add_effect(ids[2], effect::HYPNOTIZE, 0).unwrap();
    assert!(has(&other, ids[2], "martyr"));

    state.add_effect(ids[1], effect::HYPNOTIZE, 0).unwrap();
    assert!(!has(&state, ids[2], "martyr"));
    assert_eq!(state.unit(ids[2]).unwrap().body.martyr, None);
    assert_eq!(BattleState::from_json(&state.to_json().unwrap()).unwrap(), state);
}

#[test]
fn a_stolen_martyr_suffers_for_the_enemy() {
    let (mut state, u) = battle(
        vec![stack("squire", 10), stack("pikeman", 10), mage(&["martyr"])],
        vec![mage(&["magic arrow", "steal enchantment"])],
    );
    turn_of(&mut state, u[2]);
    cast(&mut state, "martyr", SpellTarget::Martyr { martyr: u[1], ward: u[0] }).unwrap();
    // Whoever has a martyr can't be one: the spell is already on it.
    turn_of(&mut state, u[2]);
    assert!(cast(&mut state, "martyr", SpellTarget::Martyr { martyr: u[0], ward: u[1] }).is_err());
    // A thief gets the martyr, too, and it goes on suffering, now for an enemy.
    turn_of(&mut state, u[3]);
    cast(&mut state, "steal enchantment", SpellTarget::Unit(u[0])).unwrap();
    assert!(!has(&state, u[0], "martyr") && has(&state, u[3], "martyr"));
    state.add_damage(u[3], 15, false).unwrap();
    assert_eq!(state.apply_damage(u[3]).unwrap().damage, 0);
}

#[test]
fn damage_does_not_go_round_in_circles() {
    // Stolen back, the martyr can end up with itself. It takes some dice to get there.
    let circle = (0..20).find_map(|skipped| {
        let ours = vec![mage(&["martyr", "steal enchantment"]), stack("pikeman", 10)];
        let (mut state, u) = battle(ours, vec![mage(&["steal enchantment"])]);
        cast(&mut state, "martyr", SpellTarget::Martyr { martyr: u[1], ward: u[0] }).unwrap();
        turn_of(&mut state, u[2]);
        cast(&mut state, "steal enchantment", SpellTarget::Unit(u[0])).unwrap();
        turn_of(&mut state, u[0]);
        for _ in 0..skipped {
            state.roll(u[2].0, u[0].0, 0x0e);
        }
        cast(&mut state, "steal enchantment", SpellTarget::Unit(u[2])).unwrap();
        has(&state, u[1], "martyr").then_some((state, u))
    });
    let (mut state, u) = circle.expect("the dice give it to the martyr sooner or later");
    assert_eq!(state.unit(u[1]).unwrap().body.martyr, Some(u[1]));
    assert_eq!(state.add_damage(u[1], 15, false).unwrap(), 15);
    assert_eq!(state.apply_damage(u[1]).unwrap().damage, 15);
}

#[test]
fn an_angel_gives_back_as_many_as_it_has_lives() {
    let (mut state, u) = battle(
        vec![stack("squire", 10), mage(&["guardian angel"])],
        vec![mage(&["magic arrow"])],
    );
    turn_of(&mut state, u[1]);
    cast(&mut state, "guardian angel", SpellTarget::Unit(u[0])).unwrap();
    let lives = state.unit(u[0]).unwrap().effect(effect::GUARDIAN_ANGEL).unwrap().strength;
    assert!(lives > 0 && lives < 10, "{lives}");

    let lost = state.kill(u[0], lives - 1).unwrap();
    assert_eq!((lost.killed, count(&state, u[0])), (lives - 1, 10));
    assert_eq!(state.unit(u[0]).unwrap().effect(effect::GUARDIAN_ANGEL).unwrap().strength, 1);
    // One life is left, and with it the angel goes.
    state.kill(u[0], 5).unwrap();
    assert_eq!(count(&state, u[0]), 6);
    assert!(!has(&state, u[0], "guardian angel"));
}

#[test]
fn an_angel_raises_whoever_died_when_the_action_is_over() {
    let (mut state, u) = battle(
        vec![stack("squire", 2), mage(&["guardian angel"])],
        vec![mage(&["magic arrow"])],
    );
    turn_of(&mut state, u[1]);
    cast(&mut state, "guardian angel", SpellTarget::Unit(u[0])).unwrap();
    turn_of(&mut state, u[2]);
    let done = arrow(&mut state, u[0]);
    assert!(state.events().contains(&CombatEvent::Died { unit: u[0] }));
    assert_eq!(done.reborn[0].after, [AfterHit::Saved { unit: u[0], revived: 2 }]);
    assert_eq!(count(&state, u[0]), 2);
    // Next time nobody helps.
    turn_of(&mut state, u[2]);
    assert!(arrow(&mut state, u[0]).reborn.is_empty());
    assert_eq!(count(&state, u[0]), 0);
}

#[test]
fn divine_intervention_heals_lifts_curses_and_raises_heroes_only() {
    let ours = vec![mage(&["divine intervention"]), mage(&[]), stack("squire", 10), stack("pikeman", 10), stack("orc", 10)];
    let (mut state, u) = battle(ours, vec![stack("troll", 10)]);
    state.kill(u[1], 1).unwrap();
    state.kill(u[3], 10).unwrap();
    state.add_effect(u[2], effect::WEAKNESS, 0).unwrap();
    state.add_damage(u[2], 14, false).unwrap();
    state.apply_damage(u[2]).unwrap();
    let option = options(&state).unwrap().spells.remove(0);
    // Neither the dead pikemen nor the orcs, who lack nothing.
    assert_eq!(option.targets, [u[1], u[2]]);
    cast(&mut state, "divine intervention", SpellTarget::Nobody).unwrap();
    assert!(state.unit(u[1]).unwrap().alive());
    let squires = state.unit(u[2]).unwrap();
    assert_eq!((squires.body.count, squires.body.wounds), (9, 0));
    assert!(!has(&state, u[2], "weakness"));
    assert_eq!(count(&state, u[3]), 0);
}

#[test]
fn a_thief_takes_blessings_one_by_one_or_all_at_once() {
    let ours = vec![mage(&["steal enchantment", "steal all enchantments"]), stack("squire", 10)];
    let (mut state, u) = battle(ours, vec![stack("orc", 10), stack("troll", 10)]);
    let can_steal = |state: &BattleState| !options(state).unwrap().spells.is_empty();
    state.add_effect(u[2], effect::WEAKNESS, 0).unwrap();
    assert!(!can_steal(&state), "a curse is no loot");
    for name in ["bless", "bloodlust"] {
        state.add_effect(u[2], spell(name), 0).unwrap();
        state.add_effect(u[3], spell(name), 0).unwrap();
    }
    let blessings = |state: &BattleState, unit: UnitId| {
        ["bless", "bloodlust"].iter().filter(|name| has(state, unit, name)).count()
    };
    cast(&mut state, "steal enchantment", SpellTarget::Unit(u[2])).unwrap();
    assert_eq!(blessings(&state, u[2]), 1);
    assert_eq!(blessings(&state, u[0]) + blessings(&state, u[1]), 1);

    turn_of(&mut state, u[0]);
    cast(&mut state, "steal all enchantments", SpellTarget::Nobody).unwrap();
    // Both of ours have both now, so nobody could take what is left.
    assert_eq!([blessings(&state, u[0]), blessings(&state, u[1])], [2, 2]);
    assert_eq!(blessings(&state, u[2]) + blessings(&state, u[3]), 0);
    assert!(has(&state, u[2], "weakness"));
}
