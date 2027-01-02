//! What artifacts do: the table against the exe, then heroes wearing them in a battle and on
//! the map.

use h4_rules::artifact_effects::{effects_of, element, Attacks, Does, Whom};
use h4_rules::battle::action::{next_turn, options, perform, Action, ActionReport};
use h4_rules::battle::after_hit::AfterHit;
use h4_rules::battle::move_command::AttackOrder;
use h4_rules::battle::state::{BattleState, UnitId, UnitKind, UnitPosition};
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::effects::{effect, flag};
use h4_rules::hero_stats::{skill, stats_of_hero};
use h4_rules::movement::{army_move_cost, max_movement};
use h4_rules::spells::{SpellRecord, SpellTable};
use h4_rules::{abilities, artifacts};
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::map::AdventureMap;
use h4_state::ship::Aboard;
use h4_state::{GameState, Pos};

const SWAMP: u8 = 3;

/// One effect as the bench writes it: kind, whom, value, the rest.
fn as_in_the_exe(whom: Whom, does: Does) -> (u8, i32, i32, Vec<i32>) {
    let who = match whom {
        Whom::Wearer => 0,
        Whom::EnemyCreatures => 1,
        Whom::EnemyHeroes => 2,
        Whom::Creatures => 3,
        Whom::Heroes => 4,
        Whom::Everybody => 5,
    };
    let flags = |a: Attacks| vec![i32::from(a.melee), i32::from(a.ranged)];
    let (kind, value, rest) = match does {
        Does::Travel { percent, at_sea } => (0x00, percent, vec![i32::from(!at_sea), i32::from(at_sea)]),
        Does::CombatMovement(n) => (0x05, n, vec![]),
        Does::Discount(n) => (0x06, n, vec![]),
        Does::Growth(n) => (0x07, 0, n.to_vec()),
        Does::CreatureAttack(n) => (0x08, n, vec![]),
        Does::ExtraDamage { base, a_level, element, attacks } => {
            (0x09, base, [flags(attacks), vec![a_level, 1, element.into()]].concat())
        }
        Does::Defense(n, a) => (0x0a, n, flags(a)),
        Does::Attack(n, a) => (0x37, n, flags(a)),
        Does::AbsorbHits(n) => (0x0f, n, vec![]),
        Does::HitPoints(n) => (0x10, n, vec![]),
        Does::Immunity(spells) => (0x11, 0, spells.iter().map(|&s| s.into()).collect()),
        Does::Income(n) => (0x12, 0, n.to_vec()),
        Does::Luck(n) => (0x16, n, vec![]),
        Does::MagicResistance(n) => (0x17, n, vec![]),
        Does::SpellPoints(n) => (0x19, n, vec![]),
        Does::SpellPointsADay(n) => (0x1a, n, vec![]),
        Does::Morale(n) => (0x1b, n, vec![]),
        Does::Scouting(n) => (0x26, n, vec![]),
        Does::CreaturesAtSea(n) => (0x27, n, vec![]),
        Does::Speed(n) => (0x2a, n, vec![]),
        Does::Effect(spell) => (0x2b, 0, vec![spell.into()]),
        // the value of these is never used
        Does::CastOnHit(spell, a) => (0x31, 100, [vec![spell.into()], flags(a)].concat()),
        Does::SkillPower(skill, n) => (0x32, n, vec![skill.into()]),
        // which spells is for the table to say, see `artifacts_know_the_spells_of_the_exe`
        Does::SpellPower(n, _) => (0x2d, n, vec![]),
        Does::SpellCost { percent, points, .. } => (0x2f, points, vec![percent]),
        Does::EasyTerrain(terrain) => (0x36, terrain.into(), vec![]),
        Does::Ability(ability) => (0x38, 0, vec![ability.into()]),
        Does::WholeSet(parts, _) => (0x3b, 0, parts.iter().map(|&p| p as i32).collect()),
        Does::Other(kind) => (kind, 0, vec![]),
    };
    (kind, who, value, rest)
}

#[test]
fn the_table_is_the_exes() {
    let mut expected = include_str!("artifact_effects.tsv").lines().filter(|l| !l.starts_with('#'));
    let mut seen = 0;
    for artifact in 0..artifacts::KEYWORDS.len() {
        for &(whom, does) in effects_of(artifact) {
            let gives: &[_] = if let Does::WholeSet(_, gives) = does { gives } else { &[] };
            let all = std::iter::once((0, whom, does)).chain(gives.iter().map(|&(whom, does)| (1, whom, does)));
            for (in_set, whom, does) in all {
                let line = expected.next().expect("the exe has as many");
                let f: Vec<&str> = line.split('\t').collect();
                let (kind, who, value, rest) = as_in_the_exe(whom, does);
                assert_eq!((f[0], f[1], f[2]), (&*artifact.to_string(), &*in_set.to_string(), &*format!("{kind:x}")), "{line}");
                assert_eq!(f[3], who.to_string(), "{line}");
                if !matches!(does, Does::Other(_)) {
                    assert_eq!(f[4], value.to_string(), "{line}");
                    let numbers: Vec<i32> = f[5].split(' ').filter(|n| *n != "-").map(|n| n.parse().unwrap()).collect();
                    let compared = if matches!(does, Does::SpellPower(..) | Does::SpellCost { .. }) { rest.len() } else { numbers.len() };
                    assert_eq!(numbers[..compared], rest, "{line}");
                }
                seen += 1;
            }
        }
    }
    assert_eq!((expected.next(), seen), (None, 424));
}

fn number(keyword: &str) -> usize {
    artifacts::KEYWORDS.iter().position(|k| *k == keyword).unwrap_or_else(|| panic!("no artifact {keyword}"))
}

/// Which place it is doesn't matter for what a thing does.
fn wearing(things: &[&str]) -> Hero {
    let mut hero = Hero::new(0, true);
    for (place, thing) in hero.equipped.iter_mut().zip(things) {
        *place = Some(number(thing));
    }
    hero
}

fn creature() -> CreatureStats {
    CreatureStats {
        keyword: "fixture".into(),
        name: String::new(),
        level: 1,
        hit_points: 1000,
        damage_low: 2,
        damage_high: 4,
        attack: 10,
        defense: 10,
        speed: 6,
        movement: 5,
        shots: 0,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 10,
        alignment: 5,
        experience: 7,
    }
}

fn stack() -> Slot {
    Slot::Creatures(Stack { creature: 0, count: 10 })
}

fn army(slots: Vec<Slot>) -> Army {
    let mut army = Army::default();
    for (place, slot) in army.slots.iter_mut().zip(slots) {
        *place = Some(slot);
    }
    army
}

/// Both sides next to each other in a row; the units in the order of the slots.
fn battle(ours: Vec<Slot>, theirs: Vec<Slot>) -> (BattleState, Vec<UnitId>) {
    let on_map = |id, slots| MapArmy {
        id: ArmyId(id),
        owner: Some(id as u8),
        at: Pos { level: 0, row: 3, col: 4 },
        army: army(slots),
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS],
        garrison_of: None, goal: None, ship: None,
    };
    let field = BattlefieldGrid::standard(CellSurface::default());
    let stats = vec![creature(); KEYWORDS.len()];
    let mut state = BattleState::from_armies(&on_map(1, ours), &on_map(2, theirs), &stats, field, 1).unwrap();
    // spells that work on anybody and can't be resisted
    let record = SpellRecord { flags: flag::ENEMIES | flag::FRIENDS | flag::AFFECTS_ELEMENTALS, ..SpellRecord::default() };
    state.set_spells(SpellTable::from_records(&(0..218).map(|spell| (spell, record)).collect::<Vec<_>>()));
    let ids: Vec<_> = state.units().iter().map(|u| u.id).collect();
    for (i, &id) in ids.iter().enumerate() {
        state.deploy(id, UnitPosition { at: (48, 40 + 3 * i as i32), size: 3 }).unwrap();
    }
    (state, ids)
}

#[test]
fn a_hero_is_what_it_wears() {
    let plain = stats_of_hero(&wearing(&[])).unwrap();
    // axe: attack in melee 80, speed -1; adamantine armor: defense 500
    let armed = stats_of_hero(&wearing(&["axe", "adamantine_armor"])).unwrap();
    assert_eq!((armed.attack.melee, armed.attack.ranged), (plain.attack.melee + 0.8, plain.attack.ranged));
    assert_eq!((armed.defense.ranged, armed.speed), (plain.defense.ranged + 5., plain.speed - 1));
    let archer = stats_of_hero(&wearing(&["bow_of_the_white_stag"])).unwrap();
    assert!(archer.shots == 12 && archer.abilities.contains(&abilities::RANGED));
}

#[test]
fn artifacts_help_the_side_and_hurt_the_enemy() {
    let ours = vec![Slot::Hero(wearing(&["crest_of_valor", "badge_of_courage"])), stack(), Slot::Hero(wearing(&["crest_of_valor"]))];
    let (state, ids) = battle(ours, vec![stack()]);
    let morale = |i: usize| state.aura(ids[i]).morale;
    // One of a kind counts, whoever wears it; the enemy gets nothing.
    assert_eq!([morale(0), morale(1), morale(2), morale(3)], [1, 1, 1, 0]);
    // The badge keeps fear from the creatures only.
    let fears = |i: usize| state.can_be_affected(None, effect::TERROR, ids[i]);
    assert_eq!([fears(0), fears(1), fears(2), fears(3)], [true, false, true, true]);
    assert_eq!(BattleState::from_json(&state.to_json().unwrap()).unwrap(), state);
}

#[test]
fn spells_of_artifacts_last_until_the_hero_falls() {
    let misfortune = (0..artifacts::KEYWORDS.len())
        .find(|&a| effects_of(a).contains(&(Whom::EnemyCreatures, Does::Effect(effect::MISFORTUNE))))
        .unwrap();
    let mut unlucky_for_others = Hero::new(0, true);
    unlucky_for_others.equipped[4] = Some(misfortune);
    let (mut state, ids) = battle(vec![Slot::Hero(unlucky_for_others), stack()], vec![stack()]);
    assert_eq!((state.luck(ids[1]), state.luck(ids[2])), (0, -10));
    state.remove_effect(ids[2], effect::MISFORTUNE).unwrap();
    assert_eq!(state.luck(ids[2]), -10, "nothing takes it off");
    state.kill(ids[0], 1).unwrap();
    assert_eq!(state.luck(ids[2]), 0);
    assert!(state.unit(ids[2]).unwrap().body.effects.is_empty());
}

#[test]
fn a_lasting_effect_gives_its_ability_and_hit_points() {
    let set = ["tiger_armor", "tiger_helm", "frost_hammer"];
    let (state, ids) = battle(vec![Slot::Hero(wearing(&set)), stack()], vec![stack()]);
    let hero = state.unit(ids[0]).unwrap();
    // dragon strength doubles, the ability regeneration comes with it
    assert_eq!(hero.hit_points(), 2 * stats_of_hero(&wearing(&set)).unwrap().hit_points);
    assert!(hero.abilities().contains(&abilities::REGENERATION));
    let (state, ids) = battle(vec![Slot::Hero(wearing(&set[..2]))], vec![stack()]);
    assert!(!state.unit(ids[0]).unwrap().has_effect(effect::DRAGON_STRENGTH));

    let (state, ids) = battle(vec![Slot::Hero(wearing(&["armor_of_order"]))], vec![stack()]);
    assert!(state.unit(ids[0]).unwrap().abilities().contains(&abilities::CHAOS_PROTECTION));
}

#[test]
fn the_first_hits_do_nothing() {
    let absorbing = (0..artifacts::KEYWORDS.len())
        .find_map(|a| effects_of(a).iter().find_map(|e| if let Does::AbsorbHits(n) = e.1 { Some((a, n)) } else { None }));
    let (artifact, hits) = absorbing.unwrap();
    let mut hero = Hero::new(0, true);
    hero.equipped[4] = Some(artifact);
    let (mut state, ids) = battle(vec![Slot::Hero(hero)], vec![stack()]);
    for _ in 0..hits {
        assert_eq!(state.add_damage(ids[0], 10, false).unwrap(), 0);
        assert_eq!(state.add_damage(ids[0], 0, false).unwrap(), 0, "no hit at all");
    }
    assert_eq!(state.add_damage(ids[0], 10, false).unwrap(), 10);
}

#[test]
fn a_burning_sword_burns() {
    let sword = (0..artifacts::KEYWORDS.len())
        .find(|&a| effects_of(a).iter().any(|e| matches!(e.1, Does::ExtraDamage { element: element::FIRE, .. })))
        .unwrap();
    let mut hero = Hero::new(0, true);
    hero.level = 5;
    hero.equipped[13] = Some(sword);
    let (mut state, ids) = battle(vec![Slot::Hero(hero)], vec![stack()]);
    while next_turn(&mut state).unwrap() != Some(ids[0]) {
        state.defend().unwrap();
    }
    let choice = options(&state).unwrap();
    let strike = choice.strikes.first().expect("they stand side by side");
    let action = Action::Strike { target: strike.target, stand_at: strike.stand_at };
    let report = perform(&mut state, &choice, action).unwrap().report;
    let ActionReport::Struck(AttackOrder::Attacked { melee, .. }) = report else { panic!("a strike") };
    let burnt = melee.strikes.iter().flat_map(|s| &s.after).find_map(|a| match a {
        AfterHit::Damage { unit, effect: effect::FIREBREATHING, losses } => Some((*unit, losses.damage)),
        _ => None,
    });
    assert_eq!(burnt, Some((ids[1], 40 + 4 * 5)));
}

#[test]
fn boots_and_pathfinding_on_the_map() {
    let creatures = vec![creature(); KEYWORDS.len()];
    let day_on = |hero: Hero, ship| {
        let mut g = GameState::new(AdventureMap::new(4, 1), Vec::new());
        let id = g.add_army(None, Pos { level: 0, row: 0, col: 0 }, army(vec![Slot::Hero(hero), stack()]));
        g.army_mut(id).unwrap().ship = ship;
        max_movement(g.army(id).unwrap(), &creatures)
    };
    let day = |hero| day_on(hero, None);
    let plain = day(wearing(&[]));
    assert_eq!(day(wearing(&["boots_of_speed"])), plain + plain / 2);
    assert_eq!(day(wearing(&["compass"])), plain, "at sea only");
    let mut guide = wearing(&["boots_of_speed"]);
    guide.skills.insert(skill::PATHFINDING, 4);
    assert_eq!(day(guide), plain * 2);
    // a ship goes as far with everybody, unless somebody knows the sea
    let ship = Some(Aboard { hull: 0, lighthouse: false });
    let sails = |hero| day_on(hero, ship);
    assert_eq!(sails(wearing(&[])), 1500);
    assert_eq!(sails(wearing(&["boots_of_speed"])), 1500, "on land only");
    assert_eq!(sails(wearing(&["compass"])), 2250);
    let mut captain = wearing(&["compass"]);
    captain.skills.insert(skill::SEAMANSHIP, 1);
    assert_eq!(sails(captain), 3000);
    assert_eq!(day_on(wearing(&[]), Some(Aboard { hull: 0, lighthouse: true })), 2500);

    let cost = |hero: Hero| army_move_cost(&army(vec![Slot::Hero(hero), stack()]), &creatures, SWAMP);
    let mut guide = Hero::new(0, true);
    assert_eq!(cost(guide.clone()), 200);
    assert_eq!(cost(wearing(&["wayfaring_boots"])), 100);
    guide.skills.insert(skill::PATHFINDING, 1);
    assert_eq!(cost(guide.clone()), 150);
    guide.dead = true;
    assert_eq!(cost(guide), 200);
}

#[test]
fn a_catapult_shoots_without_penalties() {
    let catapult = KEYWORDS.iter().position(|k| *k == "catapult").unwrap();
    let (state, ids) = battle(vec![Slot::Creatures(Stack { creature: catapult, count: 1 })], vec![stack()]);
    let has = |ability| state.unit(ids[0]).unwrap().abilities().contains(&ability);
    assert!(has(abilities::LONG_RANGE) && has(abilities::SIEGE_MACHINE));
}

#[test]
fn a_hero_in_a_battle_is_a_hero() {
    // The snapshot keeps what the hero wears.
    let (state, ids) = battle(vec![Slot::Hero(wearing(&["axe"]))], vec![stack()]);
    let UnitKind::Hero { hero, .. } = &state.unit(ids[0]).unwrap().kind else { panic!("a hero") };
    assert_eq!(hero.equipped[0], Some(number("axe")));
}
