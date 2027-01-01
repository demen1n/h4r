//! Luck, morale, movement and spells that members of an army get on the map for a while
//! (`decomp/bonuses.md`), on hand-made games.

use h4_rules::armies::{self, Place};
use h4_rules::battle::action::next_turn;
use h4_rules::battle::deployment::Formation;
use h4_rules::battle::outcome::{settle, BattleResult, Left};
use h4_rules::battle::state::BattleState;
use h4_rules::battle::Side;
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::bonuses;
use h4_rules::creatures::CreatureStats;
use h4_rules::effects::effect;
use h4_rules::hero_stats::skill;
use h4_rules::movement;
use h4_rules::objects::{self, VisitEvent};
use h4_rules::random::GlobalRandom;
use h4_rules::save::SavedGame;
use h4_rules::special_buildings::{self, Gift};
use h4_rules::tables::Tables;
use h4_rules::towns::{self, building};
use h4_rules::turns::{begin_game, end_turn};
use h4_state::army::{Army, ArmyId, BonusSource, Boost, Hero, Slot, Stack, SLOTS};
use h4_state::map::{AdventureMap, Content, Door, MapObject, ObjectId};
use h4_state::town::{BuildingSet, Town};
use h4_state::{GameState, Player, Pos};

/// Raw movement of the fixture's creature (Move 5) and of a hero.
const CREATURE_DAY: f32 = 1420.;
const HERO_DAY: f32 = 2256.;

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

fn tables() -> Tables {
    let creature = CreatureStats {
        keyword: "fixture".into(),
        name: String::new(),
        level: 1,
        hit_points: 10,
        damage_low: 1,
        damage_high: 2,
        attack: 10,
        defense: 10,
        speed: 5,
        movement: 5,
        shots: 0,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 14,
        alignment: 0,
        experience: 8,
    };
    Tables { creatures: vec![creature; 74], creature_costs: vec![[10, 0, 0, 0, 0, 0, 0]; 74], ..Tables::default() }
}

fn soldiers(creature: usize, count: i32) -> Slot {
    Slot::Creatures(Stack { creature, count })
}

fn hero() -> Slot {
    Slot::Hero(Hero::new(0, true))
}

fn dead_hero() -> Slot {
    Slot::Hero(Hero { dead: true, ..Hero::new(0, true) })
}

/// A game of one person with an army at (6, 5).
fn game(members: Vec<Slot>) -> (GameState, ArmyId) {
    let player = |color| Player { color, team: color, human: true, resources: [1000; 7], gold_fraction: 0, alive: true };
    let mut g = GameState::new(AdventureMap::new(12, 1), vec![player(0)]);
    let id = add(&mut g, at(6, 5), members);
    begin_game(&mut g, &tables().creatures);
    (g, id)
}

fn add(g: &mut GameState, at: Pos, members: Vec<Slot>) -> ArmyId {
    let mut army = Army::default();
    for (slot, member) in army.slots.iter_mut().zip(members) {
        *slot = Some(member);
    }
    let id = g.add_army(Some(0), at, army);
    movement::refresh_movement(g.army_mut(id).unwrap(), &tables().creatures);
    id
}

/// A one-tile object on (5, 5), entered from (6, 5).
fn put(g: &mut GameState, content: Content) -> ObjectId {
    g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: at(5, 5),
        size: (1, 1),
        owner: Some(0),
        map_index: None,
        blocks: vec![at(5, 5)],
        doors: vec![Door { outside: at(6, 5), inside: at(5, 5) }],
        sworn: false,
        content,
    })
}

fn town(built: &[usize]) -> Content {
    Content::Town(Town {
        town_type: 0,
        name: "Fixture".into(),
        built: built.iter().fold(BuildingSet(0), |set, &b| BuildingSet(set.0 | 1 << b)),
        built_today: false,
        forbidden: BuildingSet(0),
        population: [14 * towns::POPULATION_UNIT; 8],
        guild: Default::default(),
        days_to_hero: 0,
        days_to_vortex: 0,
    })
}

fn visit(g: &mut GameState, army: ArmyId, object: ObjectId) -> Vec<VisitEvent> {
    objects::visit(g, army, object, &tables(), &mut GlobalRandom::new(1))
}

fn has(g: &GameState, army: ArmyId, slot: usize, boost: Boost) -> i32 {
    g.army(army).unwrap().army.bonuses[slot].sum(boost)
}

fn left(g: &GameState, army: ArmyId, slot: usize) -> f32 {
    g.army(army).unwrap().movement_left[slot]
}

fn days(g: &mut GameState, count: usize) {
    for _ in 0..count {
        end_turn(g, &tables(), &mut GlobalRandom::new(1));
    }
}

#[test]
fn a_fountain_works_once_until_the_next_battle() {
    let (mut g, army) = game(vec![soldiers(1, 10), hero(), dead_hero()]);
    let fortune = put(&mut g, Content::Bonus(BonusSource::FountainOfFortune));
    let youth = put(&mut g, Content::Bonus(BonusSource::FountainOfYouth));
    let same_kind = put(&mut g, Content::Bonus(BonusSource::FountainOfFortune));
    assert_eq!(visit(&mut g, army, fortune), [VisitEvent::Bonus { gifts: vec![(Boost::Luck, 1)], days: None }]);
    // dead heroes count as members in the game
    assert_eq!([0, 1, 2, 3].map(|slot| has(&g, army, slot, Boost::Luck)), [1, 1, 1, 0]);
    assert_eq!(visit(&mut g, army, fortune), [VisitEvent::NothingMore]);
    assert_eq!(visit(&mut g, army, same_kind), [VisitEvent::NothingMore], "another of the same kind is the same");
    assert_eq!(visit(&mut g, army, youth), [VisitEvent::Bonus { gifts: vec![(Boost::Morale, 1)], days: None }]);
    // time doesn't matter to it
    days(&mut g, 40);
    assert_eq!((has(&g, army, 0, Boost::Luck), has(&g, army, 0, Boost::Morale)), (1, 1));
    // a newcomer is the only one who still gains
    g.army_mut(army).unwrap().army.slots[3] = Some(soldiers(2, 5));
    assert!(matches!(visit(&mut g, army, fortune)[..], [VisitEvent::Bonus { .. }]));
    assert_eq!((has(&g, army, 0, Boost::Luck), has(&g, army, 3, Boost::Luck)), (1, 1));
}

#[test]
fn an_idol_gives_luck_or_morale() {
    let mut seen = [0; 2];
    let mut rng = GlobalRandom::new(5);
    for _ in 0..40 {
        let (mut g, army) = game(vec![soldiers(1, 10)]);
        let idol = put(&mut g, Content::Bonus(BonusSource::IdolOfFortune));
        let mut same = rng.clone();
        objects::visit(&mut g, army, idol, &tables(), &mut rng);
        let lucky = same.next() % 2 == 1;
        assert_eq!((has(&g, army, 0, Boost::Luck), has(&g, army, 0, Boost::Morale)), if lucky { (1, 0) } else { (0, 1) });
        seen[usize::from(lucky)] += 1;
        // it rolls the second time too, for nothing
        assert_eq!(objects::visit(&mut g, army, idol, &tables(), &mut rng), [VisitEvent::NothingMore]);
        same.next();
        assert_eq!(rng.next(), same.next());
    }
    assert!(seen[0] > 5 && seen[1] > 5, "{seen:?}");
}

#[test]
fn stables_help_for_seven_days() {
    let (mut g, army) = game(vec![soldiers(1, 10), hero()]);
    let stables = put(&mut g, Content::Bonus(BonusSource::Stables));
    let creatures = tables().creatures;
    movement::spend_movement(g.army_mut(army).unwrap(), &creatures, 1000);
    let gift = [VisitEvent::Bonus { gifts: vec![(Boost::Movement, 500)], days: Some(7) }];
    assert_eq!(visit(&mut g, army, stables), gift);
    assert_eq!((left(&g, army, 0), left(&g, army, 1)), (CREATURE_DAY - 500., HERO_DAY - 500.));
    assert_eq!(visit(&mut g, army, stables), [VisitEvent::NothingMore]);
    // the day after: more for the whole day, and a visit only makes it last longer
    days(&mut g, 1);
    assert_eq!((left(&g, army, 0), left(&g, army, 1)), (CREATURE_DAY + 500., HERO_DAY + 500.));
    assert_eq!(movement::max_movement(&g.army(army).unwrap().army, &creatures), 1920);
    assert_eq!(visit(&mut g, army, stables), gift);
    assert_eq!(left(&g, army, 0), CREATURE_DAY + 500.);
    days(&mut g, 6);
    assert_eq!(left(&g, army, 0), CREATURE_DAY + 500.);
    days(&mut g, 1);
    assert_eq!(left(&g, army, 0), CREATURE_DAY);
}

#[test]
fn a_watering_hole_helps_today_only() {
    let (mut g, army) = game(vec![soldiers(1, 10)]);
    let water = put(&mut g, Content::Bonus(BonusSource::WateringHole));
    visit(&mut g, army, water);
    assert_eq!(left(&g, army, 0), CREATURE_DAY + 750.);
    assert_eq!(visit(&mut g, army, water), [VisitEvent::NothingMore]);
    days(&mut g, 1);
    assert_eq!(left(&g, army, 0), CREATURE_DAY);
    assert!(g.army(army).unwrap().army.bonuses[0].list.is_empty());
}

#[test]
fn towns_help_the_garrison_and_the_guest() {
    let (mut g, army) = game(vec![soldiers(1, 10)]);
    let town = put(&mut g, town(&[building::STABLES, building::ABBEY, building::RAINBOW]));
    let garrison = g.add_garrison(town, Army::of(&[Stack { creature: 2, count: 3 }])).unwrap();
    let gifts: Vec<_> = visit(&mut g, army, town)
        .into_iter()
        .filter_map(|e| match e {
            VisitEvent::TownGave { army, slot, gift: Gift::Bonus(source) } => Some((army, slot, source)),
            _ => None,
        })
        .collect();
    let of = |source| [(garrison, 0, source), (army, 0, source)];
    assert_eq!(gifts, [of(BonusSource::Stables), of(BonusSource::Abbey), of(BonusSource::Rainbow)].concat());
    for id in [garrison, army] {
        assert_eq!([Boost::Luck, Boost::Morale, Boost::Movement].map(|b| has(&g, id, 0, b)), [2, 2, 500]);
    }
    assert_eq!(special_buildings::welcome(&mut g, town, &[garrison, army], &tables()), []);
    // the rainbow of the map is no other rainbow
    let rainbow = put(&mut g, Content::Bonus(BonusSource::Rainbow));
    assert_eq!(visit(&mut g, army, rainbow), [VisitEvent::NothingMore]);
}

#[test]
fn parts_of_a_stack_keep_it_and_newcomers_take_it_away() {
    let (mut g, army) = game(vec![soldiers(1, 10), soldiers(2, 10)]);
    let stables = put(&mut g, Content::Bonus(BonusSource::Stables));
    let clover = put(&mut g, Content::Bonus(BonusSource::CloverField));
    visit(&mut g, army, stables);
    visit(&mut g, army, clover);
    days(&mut g, 1);
    let other = add(&mut g, at(7, 5), vec![soldiers(3, 1)]);
    let all = |g: &GameState, id, slot| (has(g, id, slot, Boost::Luck), has(g, id, slot, Boost::Movement));

    // half of a stack goes with all it had, and so does a whole one
    armies::transfer(&mut g, army, 0, Some(5), Place::Army(other)).unwrap();
    assert_eq!((all(&g, army, 0), all(&g, other, 1), all(&g, other, 0)), ((1, 500), (1, 500), (0, 0)));
    // going over to another army is a step on grass
    const STEP: f32 = 100.;
    assert_eq!(left(&g, other, 1), CREATURE_DAY + 500. - STEP);
    armies::transfer(&mut g, army, 1, None, Place::Army(other)).unwrap();
    assert_eq!((all(&g, army, 1), all(&g, other, 2)), ((0, 0), (1, 500)));
    // the first half back again: both have the same, nothing is lost, the shorter time holds
    visit(&mut g, other, stables);
    armies::transfer(&mut g, other, 1, None, Place::Army(army)).unwrap();
    assert_eq!(all(&g, army, 0), (1, 500));
    assert_eq!(g.army(army).unwrap().army.bonuses[0].list[0].days_left, Some(6));

    // recruits without luck join: it is lost for all of them
    let id = add(&mut g, at(7, 4), vec![soldiers(1, 1)]);
    armies::transfer(&mut g, id, 0, None, Place::Army(army)).unwrap();
    assert_eq!(all(&g, army, 0), (0, 0));
    // (these came across a corner)
    assert_eq!(left(&g, army, 0), CREATURE_DAY - 1.5 * STEP);
}

#[test]
fn hired_creatures_begin_without() {
    let (mut g, army) = game(vec![hero()]);
    let id = put(&mut g, town(&[0, building::DWELLING, building::RAINBOW]));
    let garrison = g.add_garrison(id, Army::of(&[Stack { creature: 54, count: 3 }])).unwrap();
    visit(&mut g, army, id);
    assert_eq!(has(&g, garrison, 0, Boost::Luck), 2);
    assert_eq!(towns::resident(0, 0), Some(54), "the garrison is of the same kind");
    towns::hire(&mut g, id, 0, 5, &tables()).unwrap();
    assert_eq!(has(&g, garrison, 0, Boost::Luck), 0);
    assert_eq!(has(&g, army, 0, Boost::Luck), 2);
}

#[test]
fn only_living_heroes_drink_from_the_other_fountains() {
    let (mut g, army) = game(vec![soldiers(1, 10), hero(), dead_hero()]);
    let pool = put(&mut g, bonuses::content_of("fountain", "pool_of_power").unwrap());
    let spells = vec![effect::HEALTH_BOOST, effect::STRENGTH];
    assert_eq!(visit(&mut g, army, pool), [VisitEvent::Enchanted { spells: spells.clone() }]);
    let on = |slot: usize| g.army(army).unwrap().army.bonuses[slot].spells.iter().copied().collect::<Vec<_>>();
    assert_eq!([on(0), on(1), on(2)], [vec![], spells, vec![]]);
    let vigor = put(&mut g, bonuses::content_of("fountain", "fountain_of_vigor").unwrap());
    assert_eq!(visit(&mut g, army, vigor), [VisitEvent::NothingMore]);
    let creatures = add(&mut g, at(7, 5), vec![soldiers(1, 10), dead_hero()]);
    assert_eq!(visit(&mut g, creatures, vigor), [VisitEvent::NeedsHero]);
}

fn battle(g: &GameState, a: ArmyId, d: ArmyId) -> BattleState {
    let (a, d) = (g.army(a).unwrap(), g.army(d).unwrap());
    let field = BattlefieldGrid::standard(CellSurface::default());
    let mut battle = BattleState::from_armies(a, d, &tables().creatures, field, 7).unwrap();
    battle.bring_spells(a, d).unwrap();
    battle
}

fn deploy(battle: &mut BattleState) {
    let sizes: Vec<_> = battle.units().iter().map(|u| (u.id, 3)).collect();
    battle.deploy_initial([Formation::Loose; 2], &sizes).unwrap();
}

#[test]
fn the_next_battle_uses_them_up() {
    let (mut g, army) = game(vec![soldiers(1, 10), hero()]);
    let enemy = g.add_army(None, at(7, 6), Army::of(&[Stack { creature: 1, count: 10 }]));
    let plain = battle(&g, army, enemy);
    for source in [BonusSource::Rainbow, BonusSource::Oyster, BonusSource::FountainOfYouth, BonusSource::Stables] {
        let object = put(&mut g, Content::Bonus(source));
        visit(&mut g, army, object);
    }
    let pool = put(&mut g, bonuses::content_of("fountain", "pool_of_power").unwrap());
    visit(&mut g, army, pool);

    let mut b = battle(&g, army, enemy);
    let ids: Vec<_> = b.units().iter().map(|u| u.id).collect();
    assert_eq!([0, 1, 2].map(|i| b.luck(ids[i])), [3, 3, 0]);
    assert_eq!([0, 1, 2].map(|i| b.units()[i].body.morale), [1, 1, 0]);
    // the pool of power
    assert!(b.units()[1].has_effect(effect::STRENGTH) && b.units()[1].hit_points() > plain.units()[1].hit_points());
    assert!(!b.units()[0].has_effect(effect::STRENGTH));
    // a snapshot of the battle keeps it all
    assert_eq!(BattleState::from_json(&b.to_json().unwrap()).unwrap(), b);
    // luck has its limit
    let more = g.army_mut(army).unwrap();
    bonuses::add_until_battle(&mut more.army.bonuses[0], BonusSource::DolphinSchool, &[(Boost::Luck, 20)]);
    assert_eq!(battle(&g, army, enemy).luck(ids[0]), 10);

    // a battle that nobody has finished changes nothing
    deploy(&mut b);
    next_turn(&mut b).unwrap();
    assert_eq!((has(&g, army, 1, Boost::Luck), has(&g, army, 1, Boost::Morale)), (3, 1));

    let left = |count| Some(Left { count, wounds: 0, spell_points: 0 });
    let mut sides = [[None; SLOTS]; 2];
    (sides[0][0], sides[0][1], sides[1][0]) = (left(4), left(1), left(0));
    settle(&mut g, army, enemy, &BattleResult { winner: Some(Side::Attacker), left: sides, escape: None }, &tables()).unwrap();
    for slot in 0..2 {
        assert_eq!([Boost::Luck, Boost::Morale, Boost::Movement].map(|b| has(&g, army, slot, b)), [0, 0, 500]);
        assert!(g.army(army).unwrap().army.bonuses[slot].spells.is_empty());
    }
    // the fountain has something for them again
    let fountain = put(&mut g, Content::Bonus(BonusSource::Rainbow));
    assert!(matches!(visit(&mut g, army, fountain)[..], [VisitEvent::Bonus { .. }]));
}

/// Of two equally fast stacks the one in better spirits begins. Morale is the chance in ten
/// to be earlier, so with 10 it is sure.
#[test]
fn morale_from_the_map_decides_who_is_first() {
    let (mut g, army) = game(vec![soldiers(1, 10)]);
    let rival = add(&mut g, at(7, 6), vec![soldiers(1, 10)]);
    let mut first = |cheerful: Option<ArmyId>| {
        for id in [army, rival] {
            g.army_mut(id).unwrap().army.bonuses[0].list.clear();
        }
        if let Some(id) = cheerful {
            let member = &mut g.army_mut(id).unwrap().army.bonuses[0];
            assert!(bonuses::add_until_battle(member, BonusSource::Abbey, &[(Boost::Morale, 10)]));
        }
        let mut b = battle(&g, army, rival);
        deploy(&mut b);
        let id = next_turn(&mut b).unwrap().unwrap();
        b.unit(id).unwrap().side
    };
    assert_eq!(first(Some(army)), Side::Attacker);
    assert_eq!(first(Some(rival)), Side::Defender);
}

#[test]
fn a_saved_game_keeps_them() {
    let (mut g, army) = game(vec![soldiers(1, 10), hero()]);
    for content in [
        Content::Bonus(BonusSource::Stables),
        Content::Bonus(BonusSource::BlattnerStone),
        bonuses::content_of("fountain", "spring_of_speed").unwrap(),
    ] {
        let object = put(&mut g, content);
        visit(&mut g, army, object);
    }
    days(&mut g, 3);
    let json = SavedGame::new("map".into(), g.clone(), &GlobalRandom::new(1)).to_json().unwrap();
    let mut loaded = SavedGame::from_json(&json).unwrap().state;
    assert_eq!(loaded, g);
    assert_eq!(loaded.army(army).unwrap().army.bonuses[1].spells.len(), 1);
    // and they end on the same day
    days(&mut g, 4);
    days(&mut loaded, 4);
    assert_eq!(loaded, g);
    assert_eq!((has(&g, army, 0, Boost::Movement), has(&g, army, 0, Boost::Luck)), (0, 1));
    let old = json.replacen(&format!("\"version\":{}", h4_state::VERSION), "\"version\":11", 1);
    assert!(SavedGame::from_json(&old).is_err());
}

/// Estates and mining pay with every new day, wherever the living hero is.
#[test]
fn heroes_with_estates_and_mining_bring_income() {
    let rich = |dead| {
        let mut hero = Hero { level: 11, dead, ..Hero::new(0, true) };
        hero.skills.extend([(skill::ESTATES, 0), (skill::MINING, 4)]);
        Slot::Hero(hero)
    };
    let (mut g, army) = game(vec![rich(false), rich(true)]);
    // away from the town, which would bring the dead one back
    g.army_mut(army).unwrap().at = at(9, 9);
    let town = put(&mut g, town(&[]));
    let garrison = g.add_garrison(town, Army::default()).unwrap();
    // a basic master of estates of level 11 brings 100 · 20 / 10
    let base = objects::income(&g, 0)[0];
    g.army_mut(garrison).unwrap().army.slots[0] = Some(rich(false));
    assert_eq!(objects::income(&g, 0)[0], base + 200);
    let before = g.player(0).unwrap().resources;
    days(&mut g, 1);
    let first = g.player(0).unwrap().resources;
    assert_eq!(first[0] - before[0], base + 200);
    // 16 · 20 / 200 = 1.6 wood a day from each of the two, 0.6 crystals
    days(&mut g, 9);
    let after = g.player(0).unwrap().resources;
    let got = [1, 2, 3, 4, 5, 6].map(|m| after[m] - before[m]);
    assert_eq!(got, [32, 32, 12, 12, 12, 12]);
}
