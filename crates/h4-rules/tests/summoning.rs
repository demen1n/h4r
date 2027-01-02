//! Spells that bring new units and raise the dead, on fixture creatures and a small spell table
//! that keeps the numbers and flags of the game's.

use h4_rules::battle::action::{next_turn, options, perform, Action, ActionReport, Performed};
use h4_rules::battle::after_hit::AfterHit;
use h4_rules::battle::area_spells::SpellTarget;
use h4_rules::battle::casting::CastReport;
use h4_rules::battle::state::{BattleState, CombatEvent, UnitId, UnitPosition};
use h4_rules::battle::summoning::Summon;
use h4_rules::battle::Side;
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::effects::{effect, flag};
use h4_rules::spells::{self, SpellRecord, SpellTable};
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::Pos;

const EVERY_KIND: u32 = flag::AFFECTS_UNDEAD | flag::AFFECTS_MECHANICAL | flag::AFFECTS_ELEMENTALS;
const ANYBODY: u32 = flag::ENEMIES | flag::FRIENDS;
const RAISES: u32 = flag::SUMMONING | flag::BODIES | flag::AFFECTS_UNDEAD | ANYBODY;
const REVIVES: u32 = flag::BLESSING | flag::BODIES | flag::FRIENDS;

fn spell(name: &str) -> u8 {
    spells::KEYWORDS.iter().position(|k| *k == name).unwrap() as u8
}

fn number(name: &str) -> usize {
    KEYWORDS.iter().position(|k| *k == name).unwrap()
}

fn table() -> SpellTable {
    let row = |name: &str, level, cost, school, flags, (base, increase, per_level), creature: Option<&str>| {
        let creature = creature.map(number);
        let school = Some(school);
        (spell(name), SpellRecord { flags, school, base, increase, per_level, level, cost, in_battle: true, creature })
    };
    let forever = flag::CANNOT_BE_DISPELLED;
    SpellTable::from_records(&[
        row("summon wolf", 1, 2, 4, flag::SUMMONING | forever, (40, 3, 1), Some("wolf")),
        row("animate dead", 2, 3, 2, RAISES, (50, 5, 1), None),
        row("death call", 4, 8, 2, RAISES, (90, 9, 1), None),
        row("raise skeletons", 1, 2, 2, RAISES | forever, (40, 4, 1), Some("skeleton")),
        row("illusionary ally", 2, 3, 1, flag::SUMMONING | EVERY_KIND | ANYBODY, (40, 4, 1), None),
        row("clone", 4, 8, 1, flag::SUMMONING | EVERY_KIND | ANYBODY, (80, 8, 1), None),
        row("resurrection", 5, 20, 0, REVIVES, (92, 0, 0), None),
        row("rebirth", 5, 12, 0, REVIVES, (55, 0, 0), None),
        row("sacrifice", 5, 12, 2, flag::BLESSING | flag::FRIENDS | flag::AFFECTS_UNDEAD, (0, 0, 0), None),
        row("sacrifice_client", 5, 12, 2, REVIVES | flag::AFFECTS_UNDEAD, (0, 0, 0), None),
        row("guardian angel", 5, 12, 0, flag::BLESSING | flag::FRIENDS, (2, 0, 0), None),
        row("banish", 3, 5, 1, flag::CURSE | EVERY_KIND | flag::ENEMIES, (110, 11, 1), None),
        row("dispel", 1, 2, 1, flag::BLESSING | flag::CURSE | EVERY_KIND | ANYBODY, (0, 0, 0), None),
        row("implosion", 4, 8, 3, flag::DAMAGE | EVERY_KIND | ANYBODY, (90, 9, 1), None),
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
    let stats = creatures();
    let known = state.summonable();
    state.set_summons(known.into_iter().map(|c| Summon { creature: c, stats: stats[c].clone(), size: 3 }).collect());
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

fn cast(state: &mut BattleState, name: &str, target: Option<UnitId>) -> Result<CastReport, String> {
    let target = target.map_or(SpellTarget::Nobody, SpellTarget::Unit);
    match act(state, Action::Cast { spell: spell(name), target })?.report {
        ActionReport::Cast(report) => Ok(report),
        other => panic!("a spell, not {other:?}"),
    }
}

/// The only unit a spell has brought.
fn newcomer(state: &BattleState) -> UnitId {
    let mut new = state.units().iter().filter(|u| u.summoned() && u.alive());
    let id = new.next().expect("somebody was brought").id;
    assert!(new.next().is_none(), "only one");
    id
}

fn count(state: &BattleState, unit: UnitId) -> i32 {
    state.unit(unit).unwrap().body.count
}

fn targets(state: &BattleState, name: &str) -> Vec<UnitId> {
    let list = options(state).unwrap().spells;
    list.into_iter().find(|s| s.spell == spell(name)).map_or(Vec::new(), |s| s.targets)
}

#[test]
fn summoned_wolves_stand_near_the_caster_and_act_in_this_round() {
    let (mut state, u) = battle(vec![mage(&["summon wolf"]), stack("orc", 5)], vec![stack("orc", 5)]);
    let report = cast(&mut state, "summon wolf", None).unwrap();
    let wolves = newcomer(&state);
    assert_eq!(report.after, [AfterHit::Appeared { unit: wolves, spell: spell("summon wolf") }]);
    // 40 + 3 · 10 = 70 of experience, 7 for each wolf
    assert_eq!(count(&state, wolves), 10);
    let unit = state.unit(wolves).unwrap();
    assert_eq!((unit.side, unit.slot, unit.creature()), (Side::Attacker, None, Some(number("wolf"))));
    assert!(unit.has_effect(spell("summon wolf")));
    assert_eq!(unit.facing % 2, 0);
    let (at, hero) = (unit.position.unwrap().at, state.unit(u[0]).unwrap().position.unwrap().at);
    assert!((at.0 - hero.0).abs() <= 8 && (at.1 - hero.1).abs() <= 8, "{at:?} is far from {hero:?}");

    // The round isn't over for them.
    let round = state.turns().round;
    turn_of(&mut state, wolves);
    assert_eq!(state.turns().round, round);
    act(&mut state, Action::Defend).unwrap();
    // The second time the pack grows, and so it does with half of it dead.
    turn_of(&mut state, u[0]);
    state.kill(wolves, 5).unwrap();
    cast(&mut state, "summon wolf", None).unwrap();
    assert_eq!(newcomer(&state), wolves);
    assert_eq!(count(&state, wolves), 15);
}

#[test]
fn the_summoned_leave_no_body_and_nobody_waits_for_them_in_the_next_round() {
    let (mut state, u) = battle(vec![mage(&["summon wolf"])], vec![stack("orc", 5)]);
    cast(&mut state, "summon wolf", None).unwrap();
    let wolves = newcomer(&state);
    state.kill(wolves, 10).unwrap();
    assert_eq!(state.unit(wolves).unwrap().position, None);
    assert!(state.events().contains(&CombatEvent::Vanished { unit: wolves }));
    turn_of(&mut state, u[1]);
    act(&mut state, Action::Defend).unwrap();
    turn_of(&mut state, u[0]);
    act(&mut state, Action::Defend).unwrap();
    assert!(state.turns().initiative.as_ref().unwrap().entries.iter().all(|e| e.unit != wolves));
    // A new pack is somebody else.
    turn_of(&mut state, u[0]);
    cast(&mut state, "summon wolf", None).unwrap();
    assert_ne!(newcomer(&state), wolves);
}

#[test]
fn the_summoned_fight_on_alone_but_cannot_win() {
    let (mut state, u) = battle(vec![mage(&["summon wolf"]), stack("orc", 5)], vec![stack("orc", 5)]);
    cast(&mut state, "summon wolf", None).unwrap();
    let wolves = newcomer(&state);
    state.kill(u[0], 1).unwrap();
    state.kill(u[1], 5).unwrap();
    assert_eq!(state.result(), None);
    let mut lost = state.clone();
    // Nobody of either army is left: nobody has won.
    state.kill(u[2], 5).unwrap();
    assert_eq!(state.result().unwrap().winner, None);
    lost.kill(wolves, 10).unwrap();
    assert_eq!(lost.result().unwrap().winner, Some(Side::Defender));

    // And the victor takes home only its own.
    let (mut state, u) = battle(vec![mage(&["summon wolf"])], vec![stack("orc", 5)]);
    cast(&mut state, "summon wolf", None).unwrap();
    state.kill(u[1], 5).unwrap();
    let result = state.result().unwrap();
    assert_eq!(result.winner, Some(Side::Attacker));
    assert_eq!(result.left[0].iter().flatten().count(), 1);
}

#[test]
fn the_dead_serve_whoever_animates_them() {
    let (mut state, u) = battle(vec![mage(&["animate dead", "death call"])], vec![stack("orc", 25), stack("orc", 5)]);
    // Nobody has died yet.
    assert_eq!(targets(&state, "animate dead"), []);
    state.kill(u[1], 25).unwrap();
    assert_eq!(targets(&state, "animate dead"), [u[1]]);
    cast(&mut state, "animate dead", Some(u[1])).unwrap();
    let undead = newcomer(&state);
    // 50 + 5 · 10 = 100 hit points
    assert_eq!(count(&state, undead), 10);
    let unit = state.unit(undead).unwrap();
    assert_eq!((unit.side, unit.creature()), (Side::Attacker, Some(number("orc"))));
    assert!(unit.abilities().contains(&h4_rules::abilities::UNDEAD));
    // Fifteen bodies are left where they fell; another spell makes another stack of them.
    let corpse = state.unit(u[1]).unwrap();
    assert_eq!((corpse.fallen(), corpse.position.is_some()), (15, true));
    turn_of(&mut state, u[0]);
    let report = cast(&mut state, "death call", Some(u[1])).unwrap();
    assert!(report.after.contains(&AfterHit::Vanished { unit: u[1] }));
    assert_eq!(state.unit(u[1]).unwrap().position, None);
    let made: Vec<_> = state.units().iter().filter(|u| u.summoned()).map(|u| u.body.count).collect();
    assert_eq!(made, [10, 15]);
    turn_of(&mut state, u[0]);
    assert_eq!(targets(&state, "animate dead"), []);
}

#[test]
fn skeletons_are_made_of_bodies() {
    let (mut state, u) = battle(vec![mage(&["raise skeletons"])], vec![stack("orc", 100), stack("orc", 100)]);
    state.kill(u[1], 5).unwrap();
    state.kill(u[2], 60).unwrap();
    // 40 + 4 · 10 = 80 of experience: 11 skeletons, but there are only 5 bodies.
    cast(&mut state, "raise skeletons", Some(u[1])).unwrap();
    let skeletons = newcomer(&state);
    assert_eq!((count(&state, skeletons), state.unit(u[1]).unwrap().fallen()), (5, 0));
    assert_eq!(state.unit(skeletons).unwrap().creature(), Some(number("skeleton")));
    turn_of(&mut state, u[0]);
    assert_eq!(targets(&state, "raise skeletons"), [u[2]]);
    cast(&mut state, "raise skeletons", Some(u[2])).unwrap();
    assert_eq!((count(&state, skeletons), state.unit(u[2]).unwrap().fallen()), (16, 49));
}

#[test]
fn a_phantom_is_a_weaker_copy_that_dispelling_destroys() {
    let (mut state, u) = battle(vec![mage(&["illusionary ally", "clone", "dispel"])], vec![stack("archangel", 50)]);
    cast(&mut state, "illusionary ally", Some(u[1])).unwrap();
    let phantom = newcomer(&state);
    // 40 + 4 · 10 = 80 hit points
    let unit = state.unit(phantom).unwrap();
    assert_eq!((unit.body.count, unit.body.spell_points, unit.side), (8, 0, Side::Attacker));
    assert!(unit.abilities().contains(&h4_rules::abilities::MECHANICAL));
    // The other phantom spell strengthens the same one: 80 + 80 = 160.
    turn_of(&mut state, u[0]);
    cast(&mut state, "clone", Some(u[1])).unwrap();
    assert_eq!((newcomer(&state), count(&state, phantom)), (phantom, 24));
    // Heroes have no phantoms.
    turn_of(&mut state, u[0]);
    assert_eq!(targets(&state, "clone"), [u[1], phantom]);
    assert!(targets(&state, "dispel").contains(&phantom));
    cast(&mut state, "dispel", Some(phantom)).unwrap();
    assert!(!state.unit(phantom).unwrap().alive());
    assert_eq!(state.unit(phantom).unwrap().position, None);
}

#[test]
fn archangels_bring_back_friends_who_then_act() {
    let (mut state, u) = battle(vec![stack("archangel", 1), stack("orc", 12), mage(&[])], vec![stack("orc", 5)]);
    // A dead enemy isn't its business.
    state.kill(u[3], 4).unwrap();
    assert_eq!(targets(&state, "resurrection"), []);
    state.kill(u[1], 12).unwrap();
    let cell = state.unit(u[1]).unwrap().position.unwrap().at;
    assert!(!state.field().is_blocked(cell.0 + 1, cell.1 + 1, None));
    assert_eq!(targets(&state, "resurrection"), [u[1]]);
    let acted = state.turns().completed.contains(&u[1]);
    let report = cast(&mut state, "resurrection", Some(u[1])).unwrap();
    // 92 hit points: nine whole creatures and one with 2 of 10
    assert_eq!(report.after[1], AfterHit::Healed { unit: u[1], revived: 10, healed: -8 });
    let orcs = state.unit(u[1]).unwrap();
    assert_eq!((orcs.body.count, orcs.body.wounds, orcs.fallen()), (10, 8, 2));
    assert!(state.field().is_blocked(cell.0 + 1, cell.1 + 1, None));
    assert_eq!(state.turns().pending.contains(&u[1]), !acted);

    // A hero comes back too.
    let (mut state, u) = battle(vec![stack("archangel", 1), mage(&[])], vec![stack("orc", 5)]);
    state.kill(u[1], 1).unwrap();
    cast(&mut state, "resurrection", Some(u[1])).unwrap();
    assert!(state.unit(u[1]).unwrap().alive());
}

#[test]
fn the_dead_do_not_rise_under_others() {
    let (mut state, u) = battle(vec![stack("archangel", 1), stack("orc", 12), stack("orc", 1)], vec![stack("orc", 5)]);
    state.kill(u[1], 12).unwrap();
    assert_eq!(targets(&state, "resurrection"), [u[1]]);
    // The last orc of the other stack walks onto the bodies.
    turn_of(&mut state, u[2]);
    let at = state.unit(u[1]).unwrap().position.unwrap().at;
    act(&mut state, Action::MoveTo { at }).unwrap();
    assert_eq!(state.unit(u[2]).unwrap().position.unwrap().at, at);
    turn_of(&mut state, u[0]);
    assert_eq!(targets(&state, "resurrection"), []);
}

#[test]
fn phoenixes_are_reborn_once_the_blow_is_over() {
    let (mut state, u) = battle(vec![mage(&["implosion"])], vec![stack("phoenix", 4), stack("orc", 5)]);
    // 90 + 90 kills all four; 55 · 4 hit points come back.
    let action = Action::Cast { spell: spell("implosion"), target: SpellTarget::Unit(u[1]) };
    let done = act(&mut state, action.clone()).unwrap();
    assert_eq!(done.reborn.len(), 1);
    assert_eq!((done.reborn[0].caster, done.reborn[0].cost), (u[1], 12));
    let phoenix = state.unit(u[1]).unwrap();
    assert_eq!((phoenix.body.count, phoenix.body.spell_points), (4, 8));
    // The points aren't enough for a second time.
    turn_of(&mut state, u[0]);
    assert!(act(&mut state, action).unwrap().reborn.is_empty());
    assert!(!state.unit(u[1]).unwrap().alive());
}

#[test]
fn banishment_works_only_on_the_summoned() {
    let (mut state, u) = battle(vec![mage(&["summon wolf"])], vec![mage(&["banish"]), stack("orc", 5)]);
    cast(&mut state, "summon wolf", None).unwrap();
    let wolves = newcomer(&state);
    turn_of(&mut state, u[1]);
    assert_eq!(targets(&state, "banish"), [wolves]);
    // 110 + 11 · 10 is more than they have
    cast(&mut state, "banish", Some(wolves)).unwrap();
    assert!(!state.unit(wolves).unwrap().alive());
}

#[test]
fn a_spell_whose_creature_the_battle_does_not_know_cannot_be_cast() {
    let (mut state, _) = battle(vec![mage(&["summon wolf"])], vec![stack("orc", 5)]);
    assert_eq!(state.summonable(), [number("wolf")]);
    state.set_summons(Vec::new());
    assert!(options(&state).unwrap().spells.is_empty());
}

#[test]
fn a_damaged_log_of_newcomers_is_refused() {
    let (mut state, _) = battle(vec![mage(&["summon wolf"])], vec![stack("orc", 5)]);
    cast(&mut state, "summon wolf", None).unwrap();
    let json = state.to_json().unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let events = value["events"].as_array_mut().unwrap();
    events.retain(|e| e.get("Appeared").is_none());
    assert!(BattleState::from_json(&value.to_string()).is_err());
    assert_eq!(effect::RAISE_SKELETONS, spell("raise skeletons"));
}

#[test]
fn a_sacrifice_gives_twice_the_life_of_one_stack_to_another() {
    let ours = vec![mage(&["sacrifice"]), stack("peasant", 8), stack("troll", 30), stack("squire", 5)];
    let (mut state, u) = battle(ours, vec![stack("orc", 50)]);
    // Nobody has fallen yet, so there is nobody to die for.
    assert!(targets(&state, "sacrifice").is_empty());
    state.kill(u[2], 30).unwrap();
    state.kill(u[1], 3).unwrap();
    // Not a hero, not the dead, not an enemy.
    assert_eq!(targets(&state, "sacrifice"), [u[1], u[3]]);
    // Peasants have losses of their own, but not to die for themselves.
    assert_eq!(state.heirs(u[0], u[1]), [u[2]]);
    assert_eq!(state.heirs(u[0], u[3]), [u[1], u[2]]);
    let sacrifice = |victim, heir| Action::Cast { spell: spell("sacrifice"), target: SpellTarget::Sacrifice { victim, heir } };
    for (victim, heir) in [(u[1], u[1]), (u[0], u[2]), (u[2], u[1]), (u[1], u[3]), (u[4], u[2])] {
        assert!(act(&mut state.clone(), sacrifice(victim, heir)).is_err());
    }

    state.add_effect(u[1], effect::GUARDIAN_ANGEL, 5).unwrap();
    act(&mut state, sacrifice(u[1], u[2])).unwrap();
    // 5 peasants of 10 hit points: 100 for the trolls.
    assert_eq!((count(&state, u[1]), count(&state, u[2])), (0, 10));
    assert!(state.unit(u[2]).unwrap().alive());
    assert!(state.events().contains(&CombatEvent::Rose { unit: u[2] }));
    // The angel didn't save them, and only those who fell before can still be raised.
    let victim = &state.unit(u[1]).unwrap();
    assert_eq!((victim.fallen(), victim.body.permanent_deaths), (3, 5));
}

#[test]
fn whoever_is_sacrificed_whole_leaves_no_body_and_not_more_come_back_than_fell() {
    let (mut state, u) = battle(
        vec![mage(&["sacrifice", "summon wolf"]), stack("peasant", 20), stack("troll", 30)],
        vec![stack("orc", 50)],
    );
    state.kill(u[2], 7).unwrap();
    cast(&mut state, "summon wolf", None).unwrap();
    let wolves = newcomer(&state);
    turn_of(&mut state, u[0]);
    // The summoned have no life of their own to give.
    assert!(!targets(&state, "sacrifice").contains(&wolves));
    let target = SpellTarget::Sacrifice { victim: u[1], heir: u[2] };
    act(&mut state, Action::Cast { spell: spell("sacrifice"), target }).unwrap();
    assert_eq!(count(&state, u[2]), 30);
    assert_eq!(state.unit(u[1]).unwrap().position, None);
}
