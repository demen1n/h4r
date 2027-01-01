//! Towns, mines, dwellings and finds of the adventure map, on hand-made games.

use h4_formats::archive::{data_dir, Resources};
use h4_formats::map_body::TownBuildings;
use h4_formats::table::Table;
use h4_rules::artifact_effects::{effects_of, Does};
use h4_rules::armies::{self, Place, TransferError};
use h4_rules::artifacts;
use h4_rules::creatures::CreatureStats;
use h4_rules::movement::{self, MoveEvent};
use h4_rules::objects::{self, VisitEvent};
use h4_rules::random::GlobalRandom;
use h4_rules::special_buildings::{self, Gift};
use h4_rules::standard_heroes::StandardHeroes;
use h4_rules::tables::Tables;
use h4_rules::tavern;
use h4_rules::teachers::{self, LessonError};
use h4_rules::turns::{end_turn, TurnEvent};
use h4_rules::towns::{self, building, TownError, POPULATION_UNIT};
use h4_state::army::{Army, ArmyId, Hero, Slot, Stack};
use h4_state::map::{AdventureMap, Content, Door, Gem, MapObject, ObjectId};
use h4_state::town::{BuildingSet, Town};
use h4_state::{GameState, Player, Pos};

const HAVEN: usize = 0;
const SQUIRE: usize = 54;

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

/// Every creature alike: 14 grow in a week, one costs 10 gold.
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
        movement: 20,
        shots: 0,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 14,
        alignment: 0,
        experience: 8,
    };
    Tables { creatures: vec![creature; 74], creature_costs: vec![[10, 0, 0, 0, 0, 0, 0]; 74], ..Tables::default() }
}

fn game() -> GameState {
    let player = |color| Player { color, team: color, human: true, resources: [1000, 0, 0, 0, 0, 0, 0], gold_fraction: 0, alive: true };
    GameState::new(AdventureMap::new(12, 1), vec![player(0), player(1)])
}

/// A one-tile building on (5, 5), entered from (6, 5).
fn put(g: &mut GameState, owner: Option<u8>, content: Content) -> ObjectId {
    g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: at(5, 5),
        size: (1, 1),
        owner,
        map_index: None,
        blocks: vec![at(5, 5)],
        doors: vec![Door { outside: at(6, 5), inside: at(5, 5) }],
        sworn: false,
        content,
    })
}

fn town(built: &[usize]) -> Town {
    Town {
        name: String::new(),
        town_type: HAVEN,
        built: BuildingSet::of(built),
        forbidden: BuildingSet::default(),
        built_today: false,
        days_to_hero: 0,
        days_to_vortex: 0,
        population: [0; 8],
        guild: Vec::new(),
    }
}

fn town_of(g: &GameState, id: ObjectId) -> &Town {
    match &g.object(id).unwrap().content {
        Content::Town(t) => t,
        other => panic!("not a town: {other:?}"),
    }
}

fn soldiers(count: i32) -> Army {
    Army::of(&[Stack { creature: SQUIRE, count }])
}

fn with_hero() -> Army {
    let mut army = soldiers(10);
    army.slots[6] = Some(Slot::Hero(Hero { level: 1, ..Hero::new(0, true) }));
    army
}

fn gold(g: &GameState, color: u8) -> i32 {
    g.player(color).unwrap().resources[0]
}

fn come(g: &mut GameState, army: Army) -> ArmyId {
    let id = g.add_army(Some(0), at(6, 5), army);
    movement::refresh_movement(g.army_mut(id).unwrap(), &tables().creatures);
    id
}

#[test]
fn requirements_are_those_of_the_exe() {
    let names = ["life", "order", "death", "chaos", "nature", "might"];
    let mut checked = 0;
    for line in include_str!("town_buildings.tsv").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let town_type = names.iter().position(|n| *n == f[0]).unwrap();
        let number: usize = f[1].parse().unwrap();
        let b = towns::building(town_type, number).unwrap_or_else(|| panic!("no {line}"));
        assert_eq!(b.keyword, f[2]);
        // everything the text allows or forbids, tried on random towns
        let mut rng = GlobalRandom::new(number as u32 + 1);
        for _ in 0..300 {
            let bits = (0..43).filter(|_| rng.next() & 1 == 0).fold(0u64, |set, n| set | 1 << n);
            let t = Town { town_type, built: BuildingSet(bits), ..town(&[]) };
            assert_eq!(towns::requirements_met(&t, number), holds(f[3], t.built), "{line}: {bits:b}");
        }
        checked += 1;
    }
    let ours: usize = (0..6).map(|t| towns::buildings(t).count()).sum();
    assert_eq!((checked, ours), (160, 160));
}

/// Work out a requirement as the test bench writes it: numbers, `&`, `|`, `!` and brackets.
fn holds(text: &str, built: BuildingSet) -> bool {
    if text == "-" {
        return true;
    }
    for operator in ['&', '|'] {
        // split only outside of brackets
        let (mut depth, mut start, mut parts) = (0, 0, Vec::new());
        for (i, c) in text.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                c if c == operator && depth == 0 => {
                    parts.push(&text[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        if !parts.is_empty() {
            parts.push(&text[start..]);
            let mut results = parts.into_iter().map(|p| holds(p, built));
            return if operator == '&' { results.all(|r| r) } else { results.any(|r| r) };
        }
    }
    if let Some(rest) = text.strip_prefix('!') {
        return !holds(rest, built);
    }
    match text.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
        Some(inner) => holds(inner, built),
        None => built.contains(text.parse().unwrap()),
    }
}

/// One building a day, paid for, in the right order. With the game's prices; skipped
/// without the game.
#[test]
fn building_a_town() {
    let dir = data_dir(None);
    if !dir.is_dir() {
        println!("skipped: no game data at {}", dir.display());
        return;
    }
    let res = Resources::open(&dir).unwrap();
    let table = |name: &str| Table::read(&res.read(&format!("table.{name}.h4d")).unwrap(), name).unwrap();
    let tables = Tables::load(|name| Ok(table(name))).unwrap();
    assert_eq!(tables.buildings.info(HAVEN, building::TOWN_HALL).unwrap().cost, [2500, 10, 10, 0, 0, 0, 0]);
    assert!(tables.creature_costs.iter().all(|c| c[0] > 0), "every creature costs gold");

    let mut g = game();
    let id = put(&mut g, Some(0), Content::Town(town(&[building::VILLAGE_HALL])));
    let build = |g: &mut GameState, n| towns::build(g, id, n, &tables);
    assert_eq!(build(&mut g, building::TOWN_HALL), Err(TownError::TooExpensive));
    g.players[0].resources = [100_000, 100, 100, 100, 100, 100, 100];
    assert_eq!(build(&mut g, building::CITY_HALL), Err(TownError::Requirements));
    assert_eq!(build(&mut g, building::TOWN_HALL), Ok(()));
    assert_eq!(g.players[0].resources, [97_500, 90, 90, 100, 100, 100, 100]);
    assert_eq!(build(&mut g, building::TOWN_HALL), Err(TownError::AlreadyBuilt));
    assert_eq!(build(&mut g, building::FORT), Err(TownError::BuiltToday));
    objects::new_day(&mut g, &tables, &mut GlobalRandom::new(1));
    assert_eq!(gold(&g, 0), 97_500 + 750);
    assert_eq!(build(&mut g, building::DWELLING), Err(TownError::Requirements));
    assert_eq!(build(&mut g, building::FORT), Ok(()));
    objects::new_day(&mut g, &tables, &mut GlobalRandom::new(1));
    assert_eq!(build(&mut g, building::DWELLING), Ok(()));
    let growth = tables.creatures[SQUIRE].weekly_growth;
    assert_eq!(town_of(&g, id).population[0], (growth + 1) * 350);

    g.current_player = 1;
    assert_eq!(build(&mut g, building::FORT), Err(TownError::NotYourTown));
}

#[test]
fn a_town_grows_and_hires() {
    let tables = tables();
    let mut g = game();
    let mut t = town(&[0, building::DWELLING]);
    t.population[0] = 14 * POPULATION_UNIT;
    let id = put(&mut g, Some(0), Content::Town(t));
    assert_eq!(towns::hire(&mut g, id, 0, 15, &tables), Err(TownError::NotEnoughCreatures));
    assert_eq!(towns::hire(&mut g, id, 1, 1, &tables), Err(TownError::NotEnoughCreatures), "not built");
    assert_eq!(towns::hire(&mut g, id, 0, 10, &tables), Ok(()));
    assert_eq!(gold(&g, 0), 900);
    assert_eq!(g.garrison(id).unwrap().army, soldiers(10));
    assert_eq!(towns::available(town_of(&g, id), 0), 4);
    for _ in 0..7 {
        objects::new_day(&mut g, &tables, &mut GlobalRandom::new(1));
    }
    assert_eq!(towns::available(town_of(&g, id), 0), 18);
    assert_eq!(gold(&g, 0), 900 + 7 * 500);
    assert_eq!(gold(&g, 1), 1000);
}

/// The best creatures come first, and the money that is left goes to the simpler ones.
#[test]
fn all_dwellings_are_emptied_from_the_best_one() {
    let tables = tables();
    let last = building::DWELLING + 2;
    let mut g = game();
    let mut t = town(&[0, building::DWELLING, last]);
    (t.population[0], t.population[2]) = (14 * POPULATION_UNIT, 3 * POPULATION_UNIT);
    let id = put(&mut g, Some(0), Content::Town(t));
    let best = towns::hire_price(&g, id, towns::resident(HAVEN, 2).unwrap(), &tables);
    let squire = towns::hire_price(&g, id, SQUIRE, &tables);

    // nothing can be paid for
    g.player_mut(0).unwrap().resources = [0; 7];
    assert_eq!(towns::hire_most(&mut g, id, &tables), Err(TownError::TooExpensive));
    // enough for all of the best and for 4 squires
    g.player_mut(0).unwrap().resources = [1000; 7];
    g.player_mut(0).unwrap().resources[0] = 3 * best[0] + 4 * squire[0];
    assert_eq!(towns::hire_most(&mut g, id, &tables), Ok([4, 0, 3, 0, 0, 0, 0, 0]));
    assert_eq!(gold(&g, 0), 0);

    // no slot for squires, but for the best there is: they stand there already
    let mut full = g.garrison(id).unwrap().army.clone();
    for slot in full.slots.iter_mut() {
        if !matches!(slot, Some(Slot::Creatures(s)) if s.creature != SQUIRE) {
            *slot = Some(Slot::Hero(Hero::new(0, true)));
        }
    }
    towns::set_garrison(&mut g, id, full);
    g.player_mut(0).unwrap().resources[0] = 9000;
    assert_eq!(towns::hire_most(&mut g, id, &tables), Err(TownError::NoRoom));
    towns::set_garrison(&mut g, id, Army::default());
    assert_eq!(towns::hire_most(&mut g, id, &tables), Ok([10, 0, 0, 0, 0, 0, 0, 0]));
    assert_eq!(towns::hire_most(&mut g, id, &tables), Err(TownError::NotEnoughCreatures));
}

/// Hired creatures join the garrison, walk out the same day and meet a tired army.
#[test]
fn troops_pass_between_garrison_and_army() {
    let tables = tables();
    let mut g = game();
    let mut t = town(&[0, building::DWELLING, building::DWELLING + 1]);
    t.population = [14 * POPULATION_UNIT; 8];
    let id = put(&mut g, Some(0), Content::Town(t));
    towns::hire(&mut g, id, 0, 10, &tables).unwrap();
    towns::hire(&mut g, id, 1, 5, &tables).unwrap();
    let garrison = g.garrison(id).unwrap().id;
    let army = come(&mut g, with_hero());
    movement::spend_movement(g.army_mut(army).unwrap(), &tables.creatures, 1000);
    let tired = g.army(army).unwrap().movement_left[0];

    // a part of the squires joins the army's, and the whole stack is as tired as they were
    assert_eq!(armies::transfer(&mut g, garrison, 0, Some(4), Place::Army(army)), Ok(()));
    let a = g.army(army).unwrap();
    assert_eq!((a.army.stacks().next().unwrap().count, a.movement_left[0]), (14, tired));
    assert_eq!(armies::transfer(&mut g, garrison, 0, Some(7), Place::Army(army)), Err(TransferError::NoSuchMember));
    // the hero takes command of the garrison, and the whole of it marches out
    assert_eq!(armies::transfer(&mut g, army, 6, None, Place::Garrison(id)), Ok(()));
    assert_eq!(armies::march_out(&mut g, id), Err(TransferError::NoRoom), "somebody stands at the door");
    assert_eq!(armies::transfer(&mut g, army, 0, None, Place::Garrison(id)), Ok(()));
    assert!(g.army(army).is_none(), "nobody is left in it");
    assert_eq!(armies::march_out(&mut g, id), Ok(garrison));
    assert_eq!(g.army_at(at(6, 5)).unwrap().army.stacks().map(|s| s.count).collect::<Vec<_>>(), [20, 5]);
    assert!(g.garrison(id).is_none());

    // and back into the empty town, which begins a garrison again
    assert_eq!(armies::transfer(&mut g, garrison, 0, None, Place::Garrison(id)), Ok(()));
    assert_eq!(g.garrison(id).unwrap().army.stacks().count(), 1);
    let far = g.add_army(Some(0), at(1, 1), soldiers(1));
    assert_eq!(armies::transfer(&mut g, far, 0, None, Place::Garrison(id)), Err(TransferError::TooFar));
    let enemy = g.add_army(Some(1), at(7, 5), soldiers(1));
    assert_eq!(armies::transfer(&mut g, garrison, 1, None, Place::Army(enemy)), Err(TransferError::NotYours));
}

/// In a town of nobody the creatures join the garrison bit by bit.
#[test]
fn a_neutral_town_arms_itself() {
    let mut g = game();
    let id = put(&mut g, None, Content::Town(town(&[0, building::DWELLING])));
    for _ in 0..7 {
        objects::new_day(&mut g, &tables(), &mut GlobalRandom::new(1));
    }
    let there: i32 = g.garrison(id).unwrap().army.stacks().map(|s| s.count).sum();
    let left = towns::available(town_of(&g, id), 0);
    assert_eq!(there + left, 14);
    assert!(there > 0 && left > 0, "{there} {left}");
}

#[test]
fn towns_the_map_leaves_to_the_game() {
    let tables = tables();
    let mut rng = GlobalRandom::new(3);
    let mut new = |stored, owned| towns::new_town(String::new(), HAVEN, stored, owned, &tables, &mut rng);
    let count = |army: &Army| army.stacks().map(|s| s.count).collect::<Vec<_>>();

    let (t, garrison) = new(Some(TownBuildings::Default { fort: true }), true);
    let expected = [0, building::FORT, building::TAVERN, building::DWELLING, building::DWELLING + 1, building::MAGE_GUILD_1];
    assert_eq!(t.built, BuildingSet::of(&expected));
    assert_eq!(t.population, [9800, 9800, 0, 0, 0, 0, 0, 0]);
    assert_eq!(count(&garrison), [14, 14]);

    let (t, garrison) = new(Some(TownBuildings::Default { fort: false }), false);
    assert_eq!(t.built.iter().count(), 2, "the hall and one dwelling");
    assert_eq!(count(&garrison), [14, 14]);

    // the lists never mention the village hall
    let (t, garrison) = new(Some(TownBuildings::Listed { built: 1 << 3, allowed: 1 << 3 | 1 << 12 }), true);
    assert_eq!(t.built, BuildingSet::of(&[0, 3]));
    assert_eq!(towns::can_build(&t, 12), Ok(()));
    assert_eq!(towns::can_build(&t, 13), Err(TownError::NotAllowed));
    assert!(garrison.is_empty());
}

/// Walking to a building ends outside its door; nobody walks through it to elsewhere.
#[test]
fn armies_enter_through_doors() {
    let tables = tables();
    let mut g = game();
    let mine = put(&mut g, None, Content::Mine { material: 0 });
    let id = g.add_army(Some(0), at(2, 5), soldiers(5));
    movement::refresh_movement(g.army_mut(id).unwrap(), &tables.creatures);
    let path = movement::find_path(&g, id, at(5, 5), &tables.creatures).unwrap();
    assert_eq!(path[path.len() - 2..], [at(6, 5), at(5, 5)]);
    let events = movement::move_army(&mut g, id, &path, &tables.creatures).unwrap();
    assert_eq!(events.last(), Some(&MoveEvent::Entered { object: mine }));
    assert_eq!(g.army(id).unwrap().at, at(6, 5));
}

#[test]
fn a_mine_changes_hands() {
    let tables = tables();
    let mut rng = GlobalRandom::new(1);
    let mut g = game();
    let mine = put(&mut g, Some(1), Content::Mine { material: 1 });
    let guard = g.add_garrison(mine, soldiers(3)).unwrap();
    let id = come(&mut g, soldiers(5));
    let step = |g: &mut GameState| movement::move_army(g, id, &[at(5, 5)], &tables.creatures).unwrap();
    assert_eq!(step(&mut g), [MoveEvent::Attack { defender: guard }]);
    g.remove_army(guard);
    assert_eq!(step(&mut g), [MoveEvent::Entered { object: mine }]);
    let captured = VisitEvent::Captured { object: mine, from: Some(1) };
    assert_eq!(objects::visit(&mut g, id, mine, &tables, &mut rng), [captured]);
    assert_eq!(objects::visit(&mut g, id, mine, &tables, &mut rng), [VisitEvent::Opened { object: mine }], "its garrison can be changed");
    objects::new_day(&mut g, &tables, &mut rng);
    assert_eq!((g.players[0].resources[1], g.players[1].resources[1]), (2, 0));
}

#[test]
fn finds_disappear_and_pay() {
    let mut rng = GlobalRandom::new(1);
    let mut g = game();
    let id = come(&mut g, with_hero());
    let fire = put(&mut g, None, Content::Campfire { gold: 400, material: 1, amount: 8 });
    let events = objects::visit(&mut g, id, fire, &tables(), &mut rng);
    assert_eq!(events, [VisitEvent::Received { material: 0, amount: 400 }, VisitEvent::Received { material: 1, amount: 8 }]);
    assert!(g.object(fire).is_none() && !g.map.tile(at(5, 5)).unwrap().blocked);

    let ring = put(&mut g, None, Content::Artifact { artifact: 7 });
    objects::visit(&mut g, id, ring, &tables(), &mut rng);
    assert_eq!(g.army(id).unwrap().army.heroes().next().unwrap().backpack, [7]);

    let chest = put(&mut g, None, Content::Chest { gold: 1500 });
    let choice = VisitEvent::ChestChoice { object: chest, gold: 1500, experience: 1000 };
    assert_eq!(objects::visit(&mut g, id, chest, &tables(), &mut rng), [choice]);
    let learned = objects::open_chest(&mut g, id, chest, true);
    assert!(matches!(&learned[..], [VisitEvent::Learned { heroes }] if heroes[0].experience == 1000));
    assert_eq!(gold(&g, 0), 1400);

    // creatures alone have no use for experience and can't carry artifacts
    g.army_mut(id).unwrap().army = soldiers(5);
    let chest = put(&mut g, None, Content::Chest { gold: 1500 });
    objects::visit(&mut g, id, chest, &tables(), &mut rng);
    assert_eq!(gold(&g, 0), 2900);
    let ring = put(&mut g, None, Content::Artifact { artifact: 7 });
    assert_eq!(objects::visit(&mut g, id, ring, &tables(), &mut rng), [VisitEvent::NeedsHero]);
    assert!(g.object(ring).is_some());
}

#[test]
fn a_wagon_and_gems_are_for_heroes() {
    let mut rng = GlobalRandom::new(1);
    let mut g = game();
    let id = come(&mut g, soldiers(5));
    let wagon = put(&mut g, None, Content::Wagon { potions: vec![132, 133] });
    let ruby = put(&mut g, None, Content::Gem(Gem::Ruby));
    assert_eq!(objects::visit(&mut g, id, wagon, &tables(), &mut rng), [VisitEvent::NeedsHero]);
    assert_eq!(objects::visit(&mut g, id, ruby, &tables(), &mut rng), [VisitEvent::NeedsHero]);

    // the only living hero doesn't have to be chosen
    g.army_mut(id).unwrap().army = with_hero();
    g.army_mut(id).unwrap().army.slots[5] = Some(Slot::Hero(Hero { dead: true, ..Hero::new(1, true) }));
    assert_eq!(objects::visit(&mut g, id, wagon, &tables(), &mut rng).len(), 2);
    assert_eq!(objects::visit(&mut g, id, ruby, &tables(), &mut rng), [VisitEvent::Improved { gem: Gem::Ruby, hero_slot: 6 }]);
    let hero = |g: &GameState, slot: usize| match &g.army(id).unwrap().army.slots[slot] {
        Some(Slot::Hero(h)) => h.clone(),
        other => panic!("no hero: {other:?}"),
    };
    assert_eq!((hero(&g, 6).backpack, hero(&g, 6).bonuses.attack), (vec![132, 133], 6));
    assert!(g.object(wagon).is_none() && g.object(ruby).is_none());

    // two of them: somebody has to say who
    let Some(Slot::Hero(other)) = &mut g.army_mut(id).unwrap().army.slots[5] else { unreachable!() };
    other.dead = false;
    let emerald = put(&mut g, None, Content::Gem(Gem::Emerald));
    let choice = VisitEvent::GemChoice { object: emerald, gem: Gem::Emerald };
    assert_eq!(objects::visit(&mut g, id, emerald, &tables(), &mut rng), [choice]);
    assert!(objects::use_gem(&mut g, id, emerald, 0).is_empty(), "creatures can't");
    objects::use_gem(&mut g, id, emerald, 5);
    assert_eq!((hero(&g, 5).bonuses.speed, hero(&g, 6).bonuses.speed), (2, 0));
}

#[test]
fn a_new_day_in_a_town_brings_dead_heroes_back() {
    let tables = tables();
    let mut rng = GlobalRandom::new(1);
    let dead = || {
        let mut army = with_hero();
        army.slots[6] = Some(Slot::Hero(Hero { dead: true, wounds: 9, ..Hero::new(0, true) }));
        army
    };
    // (owner of the town, where the army stands, does the hero come back)
    for (owner, place, back) in [
        (Some(0), at(6, 5), true),
        (Some(0), at(4, 4), true),
        (Some(0), at(7, 5), false),
        (Some(1), at(6, 5), false),
        (None, at(6, 5), false),
    ] {
        let mut g = game();
        // only so that nobody is out of the game
        g.add_army(Some(1), at(0, 0), soldiers(1));
        put(&mut g, owner, Content::Town(town(&[])));
        let id = g.add_army(Some(0), place, dead());
        end_turn(&mut g, &tables, &mut rng);
        let events = end_turn(&mut g, &tables, &mut rng);
        let Some(Slot::Hero(hero)) = &g.army(id).unwrap().army.slots[6] else { panic!("the hero is gone") };
        assert_eq!((!hero.dead, hero.wounds == 0), (back, back), "{owner:?} {place:?}");
        assert_eq!(events.contains(&TurnEvent::Revived { army: id, slot: 6 }), back);
    }
    // in the garrison too
    let mut g = game();
    let id = put(&mut g, Some(0), Content::Town(town(&[])));
    towns::set_garrison(&mut g, id, dead());
    assert_eq!(towns::heal_heroes(&mut g, id).len(), 1);
}

#[test]
fn a_dead_hero_is_not_left_alone() {
    let mut g = game();
    let castle = put(&mut g, Some(0), Content::Town(town(&[])));
    let mut army = soldiers(10);
    army.slots[6] = Some(Slot::Hero(Hero { dead: true, ..Hero::new(0, true) }));
    let id = come(&mut g, army);
    // the last living may not go, but a part of them or the dead hero first
    let to = Place::Garrison(castle);
    assert_eq!(armies::transfer(&mut g, id, 0, None, to), Err(TransferError::DeadLeftAlone));
    assert_eq!(armies::transfer(&mut g, id, 0, Some(4), to), Ok(()));
    assert_eq!(armies::transfer(&mut g, id, 6, None, to), Ok(()));
    assert_eq!(armies::transfer(&mut g, id, 0, None, to), Ok(()));
    assert!(g.army(id).is_none());
    // a town may keep one, but it doesn't march out alone
    let garrison = g.garrison(castle).unwrap().id;
    g.army_mut(garrison).unwrap().army.slots[0] = None;
    assert_eq!(armies::march_out(&mut g, castle), Err(TransferError::DeadLeftAlone));
}

#[test]
fn a_mill_pays_at_once_and_every_week() {
    let tables = tables();
    let mut rng = GlobalRandom::new(1);
    let mut g = game();
    let mill = put(&mut g, None, Content::Weekly { source: Some(0), material: 0, amount: 1000, days_left: 0 });
    let id = come(&mut g, with_hero());
    let events = objects::visit(&mut g, id, mill, &tables, &mut rng);
    assert_eq!(events[1], VisitEvent::Received { material: 0, amount: 1000 });
    for day in 1..=7 {
        assert_eq!(gold(&g, 0), 2000, "{day}");
        objects::new_day(&mut g, &tables, &mut rng);
    }
    assert_eq!(gold(&g, 0), 3000);
}

#[test]
fn hiring_from_a_dwelling() {
    let tables = tables();
    let mut g = game();
    let hut = put(&mut g, Some(0), Content::Dwelling { creature: SQUIRE, stock: 14 * 14 });
    let id = come(&mut g, soldiers(5));
    assert_eq!(objects::hire_from_dwelling(&mut g, id, hut, 15, &tables), Err(TownError::NotEnoughCreatures));
    assert_eq!(objects::hire_from_dwelling(&mut g, id, hut, 14, &tables), Ok(()));
    assert_eq!(g.army(id).unwrap().army, soldiers(19));
    assert_eq!(gold(&g, 0), 860);
    objects::new_day(&mut g, &tables, &mut GlobalRandom::new(1));
    assert_eq!(objects::dwelling_stock(&g.object(hut).unwrap().content), Some((SQUIRE, 1)));
}

/// The harder the game, the more a computer earns; parts of a unit are spread over a week.
#[test]
fn the_computer_has_its_own_income() {
    let week = |difficulty| {
        let mut g = game();
        g.difficulty = difficulty;
        g.players[0].human = false;
        put(&mut g, Some(0), Content::Mine { material: 3 });
        for _ in 0..7 {
            g.day += 1;
            objects::new_day(&mut g, &tables(), &mut GlobalRandom::new(1));
        }
        g.players[0].resources[3]
    };
    // One crystal a day, 7 a week, times the difficulty's factor and rounded. An easy game
    // takes nothing here: the exe cuts the quarter of a crystal off towards zero (`d8e65`).
    assert_eq!([0, 1, 2, 3, 4].map(week), [7, 7, 9, 11, 14]);
}

#[test]
fn artifacts_bring_gold_and_cheaper_creatures() {
    let number = |keyword: &str| artifacts::KEYWORDS.iter().position(|k| *k == keyword).unwrap();
    let discount = (0..artifacts::KEYWORDS.len())
        .find(|&a| effects_of(a).iter().any(|e| matches!(e.1, Does::Discount(_))))
        .unwrap();
    let mut rich = Hero::new(0, true);
    rich.equipped[4] = Some(number("bag_of_gold"));
    rich.equipped[5] = Some(discount);
    rich.backpack = vec![number("cart_of_ore")]; // only carried
    let mut army = Army::default();
    army.slots[0] = Some(Slot::Hero(rich));
    let mut g = GameState::new(AdventureMap::new(8, 1), Vec::new());
    let at = Pos { level: 0, row: 4, col: 4 };
    let id = g.add_army(Some(0), at, army);
    assert_eq!(objects::income(&g, 0), [500, 0, 0, 0, 0, 0, 0]);
    let inside = Pos { col: 5, ..at };
    let content = Content::Dwelling { creature: 0, stock: 100 };
    let dwelling = g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: inside,
        size: (1, 1),
        owner: Some(0),
        map_index: None,
        blocks: vec![inside],
        doors: vec![Door { outside: at, inside }],
        sworn: false,
        content,
    });
    let mut tables = tables();
    tables.creature_costs[0] = [99, 1, 0, 0, 0, 0, 0];
    let &(_, Does::Discount(percent)) = effects_of(discount).iter().find(|e| matches!(e.1, Does::Discount(_))).unwrap() else {
        panic!("found above")
    };
    let gold = ((100 - percent) * 99 + 50) / 100;
    assert_eq!(towns::hire_price(&g, dwelling, 0, &tables), [gold, 1, 0, 0, 0, 0, 0]);
    // away from the door nobody haggles, and the dead earn nothing
    g.army_mut(id).unwrap().at = Pos { row: 1, ..at };
    assert_eq!(towns::hire_price(&g, dwelling, 0, &tables)[0], 99);
    if let Some(Slot::Hero(hero)) = &mut g.army_mut(id).unwrap().army.slots[0] {
        hero.dead = true;
    }
    assert_eq!(objects::income(&g, 0), [0; 7]);
}

#[test]
fn a_tavern_has_a_hero_a_week() {
    let row = |cells: [&str; 6]| cells.map(String::from).to_vec();
    let mut rows = vec![row(["Keyword", "Name", "Sex", "Class", "Biography", "Allowed By Default"])];
    for (keyword, class) in ["aidan", "ajit", "ajwar", "althea"].into_iter().zip(["knight", "knight", "knight", "druid"]) {
        let sex = if class == "druid" { "female" } else { "male" };
        rows.push(row([keyword, &format!("the {keyword}"), sex, class, "", "x"]));
    }
    let heroes = StandardHeroes::from_table(&Table { rows }).unwrap();
    let tables = Tables { heroes, ..tables() };
    let mut g = game();
    let id = put(&mut g, Some(0), Content::Town(town(&[building::TAVERN])));
    g.players[0].resources[0] = 4000;
    let mut rng = GlobalRandom::new(1);
    let (knight, druid) = (0, 9);
    assert_eq!(tavern::hire(&mut g, id, (4, true, 0), &tables, &mut rng), Err(TownError::NoSuchHero), "death in a haven");
    let offered = tavern::candidates(&g, knight, true, &tables);
    assert_eq!(offered.len(), 3);
    assert_eq!(tavern::hire(&mut g, id, (knight, true, 1), &tables, &mut rng), Ok(0));
    assert_eq!(g.players[0].resources[0], 2500);
    let garrison = g.garrison(id).unwrap();
    let Some(Slot::Hero(hero)) = &garrison.army.slots[0] else { panic!("no hero") };
    assert_eq!((&hero.name, hero.level, hero.class), (&offered[1].name, 1, knight));
    assert!(garrison.movement_left[0] > 0. && !hero.skills.is_empty() && hero.spell_points > 0);
    assert!(!tavern::candidates(&g, knight, true, &tables).contains(&offered[1]), "the same hero again");

    for day in 0..7 {
        let again = tavern::hire(&mut g, id, (druid, false, 0), &tables, &mut rng);
        assert_eq!(again, Err(TownError::HeroNotYet), "day {day}");
        towns::new_day(&mut g, id, &tables);
    }
    assert_eq!(tavern::hire(&mut g, id, (druid, false, 0), &tables, &mut rng), Ok(1));
    assert_eq!(g.players[0].resources[0], 500);
}

/// A knight in the garrison of a town of player 0.
fn knight_in(g: &mut GameState, id: ObjectId) -> ArmyId {
    let mut army = Army::default();
    army.slots[0] = Some(Slot::Hero(Hero::new(0, true)));
    towns::set_garrison(g, id, army);
    g.garrison(id).unwrap().id
}

fn hero_of(g: &GameState, army: ArmyId) -> &Hero {
    g.army(army).unwrap().army.heroes().next().unwrap()
}

#[test]
fn special_buildings_make_a_hero_better_once() {
    use building::{ACADEMY, ARENA, GROVE, TRAINING_GROUNDS};
    let mut g = game();
    let first = put(&mut g, Some(0), Content::Town(town(&[ACADEMY, TRAINING_GROUNDS])));
    let knight = knight_in(&mut g, first);
    let gifts = special_buildings::welcome(&mut g, first, &[knight], &tables());
    assert_eq!(gifts, [(knight, 0, Gift::Building(ACADEMY)), (knight, 0, Gift::Building(TRAINING_GROUNDS))]);
    let hero = hero_of(&g, knight);
    assert_eq!((hero.experience, hero.bonuses.attack), (1000, 3));
    assert!(hero.level > 1 && hero.skill_choices == hero.level - 1);
    assert_eq!(special_buildings::welcome(&mut g, first, &[knight], &tables()), [], "twice in one town");

    // the same building of another town works again
    let second = put(&mut g, Some(0), Content::Town(town(&[ARENA, GROVE, TRAINING_GROUNDS])));
    assert_eq!(special_buildings::welcome(&mut g, second, &[knight], &tables()).len(), 3);
    let bonuses = hero_of(&g, knight).bonuses;
    assert_eq!((bonuses.attack, bonuses.defense, bonuses.spell_points), (6, 3, 3));

    // and nothing for the dead
    let third = put(&mut g, Some(0), Content::Town(town(&[ARENA])));
    if let Some(Slot::Hero(hero)) = &mut g.army_mut(knight).unwrap().army.slots[0] {
        hero.dead = true;
    }
    assert_eq!(special_buildings::welcome(&mut g, third, &[knight], &tables()), []);
}

#[test]
fn a_mana_vortex_works_once_a_week() {
    let mut g = game();
    let id = put(&mut g, Some(0), Content::Town(town(&[building::MANA_VORTEX])));
    let knight = knight_in(&mut g, id);
    let most = h4_rules::magic::most_points(hero_of(&g, knight));
    assert!(most > 0);
    assert_eq!(special_buildings::use_vortex(&mut g, id, knight, 1), Err(TownError::NoSuchHero));
    assert_eq!(special_buildings::use_vortex(&mut g, id, knight, 0), Ok(()));
    assert_eq!(hero_of(&g, knight).spell_points, 2 * most);
    for _ in 0..7 {
        assert_eq!(special_buildings::use_vortex(&mut g, id, knight, 0), Err(TownError::VortexRests));
        towns::new_day(&mut g, id, &tables());
    }
    assert_eq!(special_buildings::use_vortex(&mut g, id, knight, 0), Err(TownError::NoSuchHero), "it is still full");
}

#[test]
fn a_treasury_brings_a_tenth_in_a_week() {
    let mut g = game();
    put(&mut g, Some(0), Content::Town(town(&[building::TREASURY])));
    g.players[0].resources[0] = 10000;
    (0..7).for_each(|_| special_buildings::pay_interest(&mut g));
    assert_eq!(g.players[0].resources[0], 11000);
    assert_eq!(g.players[1].resources[0], 1000, "no treasury");
}

#[test]
fn some_buildings_work_from_afar() {
    use building::{GRAIL, MAGIC_DAMPENER, NECROMANCY_AMPLIFIER};
    let mut g = game();
    let first = put(&mut g, Some(0), Content::Town(town(&[MAGIC_DAMPENER, NECROMANCY_AMPLIFIER])));
    let knight = knight_in(&mut g, first);
    let resistance = |g: &GameState| special_buildings::dampening(g, g.army(knight).unwrap());
    assert_eq!((resistance(&g), special_buildings::necromancy_bonus(&g, 0)), (10, 10));
    put(&mut g, Some(0), Content::Town(town(&[MAGIC_DAMPENER, NECROMANCY_AMPLIFIER, GRAIL])));
    assert_eq!((resistance(&g), special_buildings::necromancy_bonus(&g, 0)), (19, 20));
    assert_eq!(special_buildings::necromancy_bonus(&g, 1), 0);
    assert!(special_buildings::has_grail(&g, 0, HAVEN) && !special_buildings::has_grail(&g, 1, HAVEN));
}

#[test]
fn an_altar_teaches_one_hero_and_is_gone() {
    let (mut g, mut rng) = (game(), GlobalRandom::new(1));
    let id = put(&mut g, None, Content::Teacher { skill: 1 });
    let army = come(&mut g, with_hero());
    assert_eq!(objects::visit(&mut g, army, id, &tables(), &mut rng), [VisitEvent::AltarChoice { object: id }]);
    let slot = teachers::pupils(&g, army, id, &tables())[0];
    let before = hero_of(&g, army).skills.clone();
    let learned = teachers::use_altar(&mut g, army, id, slot, &mut rng).unwrap();
    assert_ne!(hero_of(&g, army).skills, before);
    assert_eq!(hero_of(&g, army).skills.get(&learned.skill), Some(&learned.mastery));
    assert!(g.object(id).is_none());

    // creatures alone learn nothing, and neither do the dead
    let id = put(&mut g, None, Content::Teacher { skill: 1 });
    if let Some(Slot::Hero(hero)) = &mut g.army_mut(army).unwrap().army.slots[slot] {
        hero.dead = true;
    }
    assert_eq!(objects::visit(&mut g, army, id, &tables(), &mut rng), [VisitEvent::NeedsHero]);
    assert_eq!(teachers::use_altar(&mut g, army, id, slot, &mut rng), Err(LessonError::NotAPupil));
}

#[test]
fn a_shrine_teaches_those_who_have_the_skill() {
    let (mut g, mut rng) = (game(), GlobalRandom::new(1));
    let spell = h4_rules::magic::SpellInfo { level: 2, school: Some(0), teachable: true, ..Default::default() };
    let tables = Tables { spells: vec![spell], ..tables() };
    let id = put(&mut g, None, Content::Shrine { spell: 0 });
    let army = come(&mut g, with_hero());
    let nobody = [VisitEvent::NobodyLearns { spell: Some(0) }];
    let slot = g.army(army).unwrap().army.slots.iter().position(|s| matches!(s, Some(Slot::Hero(_)))).unwrap();
    // the second level needs advanced life magic
    for (mastery, expected) in [(0, &nobody[..]), (1, &[VisitEvent::SpellLearned { hero_slot: slot, spell: 0 }]), (1, &nobody)] {
        if let Some(Slot::Hero(hero)) = &mut g.army_mut(army).unwrap().army.slots[slot] {
            hero.skills.insert(4, mastery);
        }
        assert_eq!(objects::visit(&mut g, army, id, &tables, &mut rng), expected);
    }
    assert!(g.object(id).is_some());
}

#[test]
fn a_school_takes_gold_and_teaches_a_hero_once() {
    let (mut g, mut rng) = (game(), GlobalRandom::new(1));
    let id = put(&mut g, None, teachers::school("war_institute", None).unwrap());
    let army = come(&mut g, with_hero());
    let slot = g.army(army).unwrap().army.slots.iter().position(|s| matches!(s, Some(Slot::Hero(_)))).unwrap();
    if let Some(Slot::Hero(hero)) = &mut g.army_mut(army).unwrap().army.slots[slot] {
        hero.skills = [(1, 0)].into();
    }
    assert_eq!(objects::visit(&mut g, army, id, &tables(), &mut rng), [VisitEvent::SchoolChoice { object: id }]);
    // 1000 gold isn't enough
    assert_eq!(teachers::attend_school(&mut g, army, id, slot, &tables(), &mut rng), Err(LessonError::TooExpensive));
    g.player_mut(0).unwrap().resources[0] = 5000;
    let learned = teachers::attend_school(&mut g, army, id, slot, &tables(), &mut rng).unwrap();
    assert_eq!((learned.skill, learned.mastery), (1, 1));
    assert_eq!(gold(&g, 0), 5000 - teachers::SCHOOL_FEE);
    assert_eq!(teachers::attend_school(&mut g, army, id, slot, &tables(), &mut rng), Err(LessonError::NotAPupil));
    assert_eq!(objects::visit(&mut g, army, id, &tables(), &mut rng), [VisitEvent::NobodyLearns { spell: None }]);
}
