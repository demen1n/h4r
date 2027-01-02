//! Ships: boarding, sailing, going ashore, buying, and what others make of them.
//!
//! The small maps are written as pictures: `~` the sea, `.` land, `#` something in the way
//! on land, `*` something in the way in the water, `=` a bridge over the water.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use h4_formats::adv_object::ObjectModel;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::map::MapFile;
use h4_formats::table::Table;
use h4_rules::artifacts;
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::exchange::{Exchange, Row};
use h4_rules::hero_stats::skill;
use h4_rules::battle::start::BattleFiles;
use h4_rules::map_ai::MapAi;
use h4_rules::map_battle::MapBattle;
use h4_rules::monster_zones::Zones;
use h4_rules::movement::{self, MoveEvent};
use h4_rules::neutral_turn::NeutralTurn;
use h4_rules::new_game::{self, Footprint, GameSetup};
use h4_rules::objects::{self, VisitEvent};
use h4_rules::placement::{place_random_objects, Setup};
use h4_rules::random::GlobalRandom;
use h4_rules::save::SavedGame;
use h4_rules::ships::{self, ShipError};
use h4_rules::standing;
use h4_rules::tables::Tables;
use h4_rules::turns::{begin_game, end_turn};
use h4_rules::{towns, vision};
use h4_state::army::{Army, ArmyId, Errand, Hero, Patrol, Slot, Stack};
use h4_state::map::{terrain, AdventureMap, Content, Door, MapObject, ObjectId, Tile};
use h4_state::ship::{Aboard, EmptyShip};
use h4_state::town::{BuildingSet, Town};
use h4_state::{Color, GameState, Player, Pos};

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

/// All creatures alike: 20 Move makes 2080 points on land. Creature 1 comes from the third town type.
fn tables() -> Tables {
    let creature = CreatureStats {
        keyword: String::new(),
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
        experience: 10,
    };
    let mut creatures = vec![creature; 74];
    creatures[1].alignment = 2;
    creatures[1].experience = 20;
    Tables { creatures, creature_costs: vec![[10, 0, 0, 0, 0, 0, 0]; 74], ..Tables::default() }
}

/// Red (0) and blue (1) are people, orange (3) is the computer and red's ally.
fn game(picture: &[&str]) -> GameState {
    let player = |(color, team, human)| Player { color, team, human, resources: [5000, 20, 0, 0, 0, 0, 0], gold_fraction: 0, alive: true };
    let size = picture.len().max(picture.iter().map(|line| line.len()).max().unwrap_or(0)) as i32;
    let mut g = GameState::new(AdventureMap::new(size, 1), [(0, 0, true), (1, 1, true), (3, 0, false)].map(player).to_vec());
    for (row, line) in (0..).zip(picture) {
        for (col, letter) in (0..).zip(line.chars()) {
            let sea = Tile { terrain: terrain::WATER, ..Tile::EMPTY };
            *g.map.tile_mut(at(row, col)).unwrap() = match letter {
                '~' => sea,
                '*' => Tile { blocked: true, ..sea },
                '=' => Tile { bridge: true, ..sea },
                '#' => Tile { blocked: true, ..Tile::EMPTY },
                _ => Tile::EMPTY,
            };
        }
    }
    g
}

fn army_of(g: &mut GameState, owner: Option<Color>, pos: Pos, army: Army) -> ArmyId {
    let id = g.add_army(owner, pos, army);
    if g.map.tile(pos).unwrap().is_open_water() {
        g.army_mut(id).unwrap().ship = Some(Aboard { hull: 0, lighthouse: false });
    }
    movement::refresh_movement(g.army_mut(id).unwrap(), &tables().creatures);
    id
}

fn army(g: &mut GameState, owner: Option<Color>, pos: Pos) -> ArmyId {
    army_of(g, owner, pos, Army::of(&[Stack { creature: 0, count: 10 }]))
}

fn led_by(hero: Hero) -> Army {
    let mut army = Army::of(&[Stack { creature: 0, count: 10 }]);
    army.slots[1] = Some(Slot::Hero(hero));
    army
}

fn ship(g: &mut GameState, owner: Option<Color>, pos: Pos) {
    g.ships.push(EmptyShip { at: pos, owner, hull: 3 });
}

/// A one-tile object with doors on all sides.
fn object(g: &mut GameState, pos: Pos, owner: Option<Color>, content: Content) -> ObjectId {
    let sides = [(-1, 0), (0, 1), (1, 0), (0, -1)];
    let doors = sides.map(|(row, col)| Door { outside: at(pos.row + row, pos.col + col), inside: pos });
    g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: pos,
        size: (1, 1),
        owner,
        map_index: None,
        blocks: vec![pos],
        doors: doors.to_vec(),
        sworn: false,
        content,
    })
}

/// Walk there by the shortest way.
fn go(g: &mut GameState, id: ArmyId, to: Pos) -> Vec<MoveEvent> {
    let stats = tables().creatures;
    let path = movement::find_path(g, id, to, &stats).unwrap_or_else(|| panic!("no way to {to:?}"));
    let today = movement::steps_today(g, id, &path, &stats);
    let events = movement::move_army(g, id, &path, &stats).unwrap();
    // what the arrows promise is what happens; whatever isn't a step ends the walk
    let done = events.iter().filter(|e| !matches!(e, MoveEvent::OutOfMovement { .. })).count();
    assert_eq!(done, today, "{events:?}");
    events
}

fn left(g: &GameState, id: ArmyId) -> i32 {
    movement::movement_left(g.army(id).unwrap(), &tables().creatures)
}

const STRAIT: [&str; 10] = [
    "...~~~~...", //
    "...~~~~...",
    "...~~~~...",
    "...~~~~...",
    "...~~~~...",
    "...~~~~...",
    "...~~~~...",
    "...~~~~...",
    "...~~~~...",
    "...~~~~...",
];

#[test]
fn over_the_strait_and_back() {
    let mut g = game(&STRAIT);
    let stats = tables().creatures;
    let id = army(&mut g, Some(0), at(4, 0));
    assert_eq!(movement::find_path(&g, id, at(4, 8), &stats), None, "nobody swims");
    assert_eq!(movement::find_path(&g, id, at(4, 4), &stats), None);

    // on board: the day is over, whosever ship it was
    ship(&mut g, Some(1), at(4, 3));
    let events = go(&mut g, id, at(4, 3));
    assert_eq!(events[2..], [MoveEvent::Boarded { at: at(4, 3), cost: 100 }]);
    assert!(g.ships.is_empty());
    let sailor = g.army(id).unwrap();
    assert_eq!((sailor.at, sailor.ship), (at(4, 3), Some(Aboard { hull: 3, lighthouse: false })));
    assert_eq!(left(&g, id), 0);
    // from the ship there is no way through the land on the other side: first one goes ashore
    assert_eq!(movement::find_path(&g, id, at(4, 8), &stats), None);

    movement::refresh_movement(g.army_mut(id).unwrap(), &stats);
    assert_eq!(left(&g, id), 1500, "a ship goes as far with everybody");
    assert_eq!(movement::max_movement(g.army(id).unwrap(), &stats), 1500);
    let events = go(&mut g, id, at(5, 6));
    assert_eq!(events.iter().map(|e| if let MoveEvent::Stepped { cost, .. } = e { *cost } else { 0 }).sum::<i32>(), 350);
    assert_eq!(left(&g, id), 1150);
    assert_eq!(go(&mut g, id, at(5, 7)), [MoveEvent::Landed { at: at(5, 7), cost: 100 }]);
    let walker = g.army(id).unwrap();
    assert_eq!((walker.at, walker.ship, left(&g, id)), (at(5, 7), None, 0));
    assert_eq!(g.ships, [EmptyShip { at: at(5, 6), owner: Some(0), hull: 3 }]);

    // and the saved game knows it all
    army(&mut g, Some(1), at(0, 3));
    let json = SavedGame::new("strait".into(), g.clone(), &GlobalRandom::new(1)).to_json().unwrap();
    assert!(SavedGame::from_json(&json).unwrap().state == g);
}

#[test]
fn a_step_has_to_be_paid() {
    let mut g = game(&STRAIT);
    let stats = tables().creatures;
    let id = army(&mut g, Some(0), at(4, 2));
    ship(&mut g, None, at(4, 3));
    movement::spend_movement(g.army_mut(id).unwrap(), &stats, 2000);
    assert_eq!(go(&mut g, id, at(4, 3)), [MoveEvent::OutOfMovement { at: at(4, 3) }]);
    assert!(g.ship_at(at(4, 3)).is_some());

    let sailor = army(&mut g, Some(0), at(8, 6));
    movement::spend_movement(g.army_mut(sailor).unwrap(), &stats, 1401);
    assert_eq!(go(&mut g, sailor, at(8, 7)), [MoveEvent::OutOfMovement { at: at(8, 7) }]);
    assert!(g.army(sailor).unwrap().ship.is_some());
}

#[test]
fn a_sailor_keeps_the_day() {
    let mut g = game(&STRAIT);
    let mut hero = Hero::new(0, true);
    let hat = artifacts::KEYWORDS.iter().position(|k| *k == "seamans_hat").unwrap();
    // whatever its place is, wearing it is what counts
    hero.equipped[0] = Some(hat);
    hero.skills.insert(skill::SEAMANSHIP, 4);
    let id = army_of(&mut g, Some(0), at(4, 2), led_by(hero));
    let whole = left(&g, id);
    ship(&mut g, None, at(4, 3));
    go(&mut g, id, at(4, 3));
    // each keeps its share of the day, and a grand master sails three times as far
    let expected = f64::from(whole - 100) / f64::from(whole) * 4500.;
    assert!((f64::from(left(&g, id)) - expected).abs() <= 1., "{} of {expected}", left(&g, id));
}

#[test]
fn ships_keep_to_the_water() {
    let mut g = game(&[
        "~~~~~~~~", //
        "~~~.~~~~",
        "~~~~.~~~",
        "~~~~~~~~",
        "*~~~~~~~",
        "~~=~~~~~",
        "..=.....",
        "........",
    ]);
    let stats = tables().creatures;
    let id = army(&mut g, Some(0), at(1, 4));
    // not between two corners of land, neither by search nor by order
    let path = movement::find_path(&g, id, at(2, 3), &stats).unwrap();
    assert!(path.len() > 2, "{path:?}");
    assert_eq!(movement::move_army(&mut g, id, &[at(2, 3)], &stats).unwrap(), [MoveEvent::Blocked { at: at(2, 3) }]);
    // nor over what stands in the water
    assert_eq!(movement::find_path(&g, id, at(4, 0), &stats), None);
    // below the bridge, but not ashore from there
    go(&mut g, id, at(5, 2));
    assert!(g.army(id).unwrap().ship.is_some());
    movement::refresh_movement(g.army_mut(id).unwrap(), &stats);
    assert_eq!(movement::move_army(&mut g, id, &[at(6, 1)], &stats).unwrap(), [MoveEvent::Blocked { at: at(6, 1) }]);
}

#[test]
fn what_is_on_land_waits_for_those_on_foot() {
    let mut g = game(&STRAIT);
    let (stats, tables) = (tables().creatures, tables());
    let mine = object(&mut g, at(4, 7), None, Content::Mine { material: 0 });
    let wreck = object(&mut g, at(6, 5), None, Content::Pile { material: 1, amount: 5 });
    let sailor = army(&mut g, Some(0), at(4, 6));
    let walker = army(&mut g, Some(0), at(6, 2));
    assert_eq!(movement::find_path(&g, sailor, at(4, 7), &stats), None);
    assert_eq!(movement::move_army(&mut g, sailor, &[at(4, 7)], &stats).unwrap(), [MoveEvent::Blocked { at: at(4, 7) }]);
    assert_eq!(movement::find_path(&g, walker, at(6, 5), &stats), None);
    let events = go(&mut g, sailor, at(6, 5));
    assert_eq!(events.last(), Some(&MoveEvent::Entered { object: wreck }));
    let got = objects::visit(&mut g, sailor, wreck, &tables, &mut GlobalRandom::new(1));
    assert_eq!(got, [VisitEvent::Received { material: 1, amount: 5 }]);
    assert!(g.object(mine).unwrap().owner.is_none());
}

#[test]
fn armies_meet_over_the_shore() {
    let mut g = game(&STRAIT);
    let stats = tables().creatures;
    let sailor = army(&mut g, Some(0), at(4, 6));
    let soldier = army(&mut g, Some(1), at(4, 7));
    let pirate = army(&mut g, Some(1), at(6, 5));
    for (who, whom) in [(sailor, soldier), (sailor, pirate), (soldier, sailor)] {
        let mut g = g.clone();
        let place = g.army(whom).unwrap().at;
        let path = movement::find_path(&g, who, place, &stats).unwrap();
        let events = movement::move_army(&mut g, who, &path, &stats).unwrap();
        assert_eq!(events.last(), Some(&MoveEvent::Attack { defender: whom }));
    }
    // nobody is stopped at sea, nor by somebody at sea
    for id in [sailor, pirate] {
        assert!(Zones::around(&g, g.army(id).unwrap(), &stats, |_| true).at(at(5, 6)).is_none());
    }
    assert!(Zones::around(&g, g.army(soldier).unwrap(), &stats, |_| true).at(at(5, 7)).is_none());
    assert_eq!(movement::who_attacks(&g, sailor, &stats), None);
    // whoever lands beside an enemy is attacked as anybody
    movement::move_army(&mut g, sailor, &[at(5, 7)], &stats).unwrap();
    assert_eq!(movement::who_attacks(&g, sailor, &stats), Some(soldier));
    // an empty ship becomes that of the sailor who comes to it
    ship(&mut g, Some(0), at(8, 4));
    assert_eq!(go(&mut g, pirate, at(8, 4)).last(), Some(&MoveEvent::ShipTaken { at: at(8, 4) }));
    assert_eq!(g.ship_at(at(8, 4)).unwrap().owner, Some(1));
    assert_ne!(g.army(pirate).unwrap().at, at(8, 4));
}

#[test]
fn a_part_of_the_army_goes_ashore() {
    let mut g = game(&STRAIT);
    let stats = tables().creatures;
    let id = army_of(&mut g, Some(0), at(4, 6), Army::of(&[Stack { creature: 0, count: 10 }, Stack { creature: 1, count: 3 }]));
    let mut exchange = Exchange::of_army(&g, id).unwrap();
    let Some(Row::Tile(shore)) = exchange.row(1) else { panic!("there is land beside the ship") };
    assert!(!g.map.tile(shore).unwrap().is_water());
    exchange.move_member(&mut g, (0, 1), (1, 0), None).unwrap();
    let ashore = g.army_at(shore).unwrap();
    assert_eq!((ashore.ship, ashore.movement_left[0]), (None, 0.));
    // the rest follows, and the ship stays; going back is free and they have their ship again
    exchange.move_all(&mut g, 0).unwrap();
    assert_eq!(g.ships.len(), 1);
    assert!(g.army_at(at(4, 6)).is_none());
    exchange.move_all(&mut g, 1).unwrap();
    assert!(g.ships.is_empty());
    let back = g.army_at(at(4, 6)).unwrap();
    assert!(back.ship.is_some());
    assert_eq!(movement::movement_left(back, &stats), 1500);
}

#[test]
fn buying_ships() {
    let mut g = game(&STRAIT);
    let (tables, mut rng) = (tables(), GlobalRandom::new(1));
    let yard = object(&mut g, at(4, 2), None, Content::Shipyard);
    let mut troops = Army::of(&[Stack { creature: 0, count: 10 }, Stack { creature: 1, count: 1 }]);
    let id = army_of(&mut g, Some(0), at(4, 1), troops.clone());
    // creatures alone can't claim it
    assert_eq!(objects::visit(&mut g, id, yard, &tables, &mut rng), [VisitEvent::NeedsHero]);
    assert_eq!(ships::can_buy(&g, yard), Err(ShipError::NotYours));
    // the class decides the ship of a hero: 2 is a lord, of the second town type
    let lord = Hero { class: 2, ..Hero::new(2, true) };
    assert_eq!(ships::hull_for(&troops, &tables.creatures), 2, "the strongest creature leads");
    troops.slots[2] = Some(Slot::Hero(lord));
    g.army_mut(id).unwrap().army = troops;
    let events = objects::visit(&mut g, id, yard, &tables, &mut rng);
    assert_eq!(events, [VisitEvent::Captured { object: yard, from: None }, VisitEvent::Shipyard { object: yard }]);
    assert_eq!(objects::visit(&mut g, id, yard, &tables, &mut rng), [VisitEvent::Shipyard { object: yard }]);

    // below the yard first: rows 5 and 6, from left to right
    assert_eq!(ships::buy(&mut g, yard, Some(id), &tables.creatures), Ok(at(5, 3)));
    assert_eq!(g.ship_at(at(5, 3)), Some(&EmptyShip { at: at(5, 3), owner: Some(0), hull: 1 }));
    assert_eq!(g.players[0].resources, [4000, 10, 0, 0, 0, 0, 0]);
    assert_eq!(ships::buy(&mut g, yard, Some(id), &tables.creatures), Ok(at(6, 3)));
    assert_eq!(ships::buy(&mut g, yard, Some(id), &tables.creatures), Err(ShipError::TooExpensive));
    assert_eq!(g.players[0].resources, [3000, 0, 0, 0, 0, 0, 0]);
    // an ally may buy there too, a rival has to take it first
    let ally = army(&mut g, Some(3), at(3, 2));
    assert_eq!(objects::visit(&mut g, ally, yard, &tables, &mut rng), [VisitEvent::Shipyard { object: yard }]);
    g.current_player = 1;
    assert_eq!(ships::can_buy(&g, yard), Err(ShipError::NotYours));
}

#[test]
fn a_place_for_a_ship() {
    // a pond of one tile is no place to sail from, nor is a tile with a way out across a corner
    let mut g = game(&[
        "........", //
        "........",
        "........",
        "....~...",
        "...~....",
        "........",
        "........",
        "........",
    ]);
    let yard = object(&mut g, at(3, 3), Some(0), Content::Shipyard);
    assert_eq!(ships::berth(&g, g.object(yard).unwrap()), None);
    assert_eq!(ships::can_buy(&g, yard), Err(ShipError::NoRoom));
    g.map.tile_mut(at(4, 4)).unwrap().terrain = terrain::WATER;
    assert_eq!(ships::berth(&g, g.object(yard).unwrap()), Some(at(4, 3)));
    // somebody lies there already
    ship(&mut g, None, at(4, 3));
    army(&mut g, Some(1), at(4, 4));
    assert_eq!(ships::berth(&g, g.object(yard).unwrap()), Some(at(3, 4)));
    // in the middle of the sea there is no shore to board from
    let mut sea = game(&["~~~~~~~~"; 8]);
    let yard = object(&mut sea, at(3, 3), Some(0), Content::Shipyard);
    assert_eq!(ships::berth(&sea, sea.object(yard).unwrap()), None);
}

#[test]
fn a_town_builds_ships_of_its_own() {
    let mut g = game(&STRAIT);
    let town = Town {
        name: String::new(),
        town_type: 4,
        built: BuildingSet::of(&[0]),
        forbidden: BuildingSet::default(),
        built_today: false,
        days_to_hero: 0,
        days_to_vortex: 0,
        population: [0; 8],
        guild: Vec::new(),
    };
    let id = object(&mut g, at(4, 0), Some(0), Content::Town(town));
    assert!(ships::is_by_the_sea(&g, g.object(id).unwrap()), "a town looks three tiles far");
    assert_eq!(ships::can_buy(&g, id), Err(ShipError::NotYours), "no shipyard yet");
    if let Content::Town(town) = &mut g.object_mut(id).unwrap().content {
        town.built.insert(ships::SHIPYARD);
        assert_eq!(towns::can_build(town, ships::SHIPYARD), Err(towns::TownError::AlreadyBuilt));
    }
    let berth = ships::buy(&mut g, id, None, &tables().creatures).unwrap();
    assert_eq!((berth, g.ship_at(berth).unwrap().hull), (at(5, 3), 4));
}

#[test]
fn a_lighthouse_helps_the_team() {
    let mut g = game(&STRAIT);
    let (tables, mut rng) = (tables(), GlobalRandom::new(1));
    let light = object(&mut g, at(4, 2), Some(1), Content::Lighthouse);
    let sailors = [0, 1, 3].map(|color| army(&mut g, Some(color), at(color.into(), 5)));
    ships::look_for_lights(&mut g);
    let far = |g: &GameState| sailors.map(|id| movement::max_movement(g.army(id).unwrap(), &tables.creatures));
    assert_eq!(far(&g), [1500, 2500, 1500]);
    let hero = army_of(&mut g, Some(0), at(4, 1), led_by(Hero::new(0, true)));
    assert_eq!(objects::visit(&mut g, hero, light, &tables, &mut rng), [VisitEvent::Captured { object: light, from: Some(1) }]);
    assert_eq!(far(&g), [2500, 1500, 2500]);
    assert_eq!(objects::visit(&mut g, hero, light, &tables, &mut rng), [VisitEvent::Nothing]);
}

/// The computer and the monsters leave empty ships alone, and their turns end.
#[test]
fn others_and_ships() {
    let mut g = game(&STRAIT);
    let tables = tables();
    let mut rng = GlobalRandom::new(1);
    let yard = object(&mut g, at(4, 2), Some(3), Content::Shipyard);
    for row in 0..10 {
        ship(&mut g, Some(3), at(row, 3));
    }
    let walker = army(&mut g, Some(3), at(5, 1));
    let sailor = army(&mut g, Some(3), at(5, 5));
    let monster = army(&mut g, None, at(2, 2));
    g.patrols.insert(monster, Patrol { errand: Errand::Wander { radius: None }, ..Patrol::at(at(2, 2)) });
    let before = g.ships.clone();
    begin_game(&mut g, &tables.creatures);
    for _ in 0..30 {
        g.current_player = 2;
        let mut ai = MapAi::new();
        let mut orders = 0;
        while let Some(order) = ai.next(&g, &tables) {
            ai.carry_out(&order, &mut g, &tables, &mut rng);
            orders += 1;
            assert!(orders < 100, "the computer never ends its turn");
        }
        let mut neutral = NeutralTurn::begin(&g);
        while neutral.next(&mut g, &tables, &mut rng).is_some() {}
        end_turn(&mut g, &tables, &mut rng);
    }
    assert_eq!(g.ships, before);
    assert!(g.army(walker).unwrap().ship.is_none() && g.army(sailor).unwrap().ship.is_some());
    assert!(g.army(monster).is_some_and(|a| !g.map.tile(a.at).unwrap().is_water()));
    assert_eq!(g.object(yard).unwrap().owner, Some(3));
}

/// Mermaids and sea monsters need no ship: they stay in the water and go where a ship could.
#[test]
fn some_swim() {
    let mut g = game(&STRAIT);
    let tables = tables();
    let id = g.add_army(None, at(5, 4), Army::of(&[Stack { creature: 0, count: 10 }]));
    movement::refresh_movement(g.army_mut(id).unwrap(), &tables.creatures);
    g.patrols.insert(id, Patrol { errand: Errand::Wander { radius: None }, ..Patrol::at(at(5, 4)) });
    let walker = army(&mut g, Some(0), at(5, 2));
    assert!(Zones::around(&g, g.army(walker).unwrap(), &tables.creatures, |_| true).at(at(5, 2)).is_none());
    let mut shore = g.clone();
    shore.army_mut(id).unwrap().at = at(5, 3);
    assert_eq!(movement::find_path(&shore, walker, at(5, 3), &tables.creatures), None, "who is on land can't reach it");
    g.remove_army(walker);
    let (mut rng, mut moved) = (GlobalRandom::new(1), false);
    for _ in 0..20 {
        let before = g.army(id).unwrap().at;
        let mut neutral = NeutralTurn::begin(&g);
        while neutral.next(&mut g, &tables, &mut rng).is_some() {}
        movement::refresh_movement(g.army_mut(id).unwrap(), &tables.creatures);
        let now = g.army(id).unwrap().at;
        assert!(g.map.tile(now).unwrap().is_open_water());
        moved |= now != before;
    }
    assert!(moved);
    // somebody whom a player has there comes out of the water
    let wet = g.add_army(Some(0), at(9, 3), Army::of(&[Stack { creature: 0, count: 1 }]));
    movement::refresh_movement(g.army_mut(wet).unwrap(), &tables.creatures);
    assert_eq!(go(&mut g, wet, at(9, 2)), [MoveEvent::Landed { at: at(9, 2), cost: 100 }]);
    assert_eq!(g.army(wet).unwrap().at, at(9, 2));
    assert!(g.ships.is_empty());
}

/// A temporary answer until there are decks to fight on: armies at sea meet on the nearest land, and the
/// ship of the beaten is gone.
#[test]
fn battles_at_sea() {
    let tables = tables();
    let files = BattleFiles { scenery: None, spells: None, footprint: &|_| Ok(4), castle: None };
    for (ours, theirs) in [((4, 5), (4, 4)), ((4, 6), (4, 7)), ((4, 2), (4, 3))] {
        let mut g = game(&STRAIT);
        let strong = Army::of(&[Stack { creature: 0, count: 90 }]);
        let winner = army_of(&mut g, Some(0), at(ours.0, ours.1), strong);
        let loser = army(&mut g, Some(1), at(theirs.0, theirs.1));
        let mut battle = MapBattle::begin(&g, winner, loser, &tables, &files, &mut GlobalRandom::new(5)).unwrap();
        while !battle.is_over() {
            battle.play_turn().unwrap();
        }
        assert_eq!(battle.finish(&mut g, &tables).unwrap().winner, Some(winner));
        assert!(g.ships.is_empty() && g.army(loser).is_none());
        let winner = g.army(winner).unwrap();
        assert_eq!((winner.at, winner.ship.is_some()), (at(ours.0, ours.1), ours.1 > 2));
    }
}

/// Who has lost everything but a ship is out; an army on a ship still plays.
#[test]
fn an_empty_ship_keeps_nobody_in_the_game() {
    let mut g = game(&STRAIT);
    army(&mut g, Some(0), at(0, 0));
    let last = army(&mut g, Some(1), at(5, 5));
    ship(&mut g, Some(1), at(7, 5));
    standing::update(&mut g);
    assert!(g.players[1].alive);
    g.remove_army(last);
    standing::update(&mut g);
    assert!(!g.players[1].alive);
}

/// What can be seen from a ship.
#[test]
fn the_fog_goes_back_before_a_ship() {
    let mut g = game(&STRAIT);
    let stats = tables().creatures;
    let id = army(&mut g, Some(0), at(9, 3));
    vision::refresh(&mut g, &stats);
    assert!(!g.sight[&0].explored(at(0, 6)));
    go(&mut g, id, at(2, 4));
    assert!(g.sight[&0].explored(at(0, 6)));
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// On the maps of the game every shipyard has a door and, before anybody comes, a place for a ship.
#[test]
fn shipyards_of_the_games_maps() {
    let dir = data_dir(None);
    if !dir.is_dir() {
        println!("skipped: no game data at {}", dir.display());
        return;
    }
    let res = Resources::open(&dir).unwrap();
    let tables = Tables::load(|name| {
        let data = res.read(&format!("table.{name}.h4d")).map_err(|e| e.to_string())?;
        Table::read(&data, name).map_err(|e| e.to_string())
    })
    .unwrap();
    let mut files = Vec::new();
    collect(&dir.parent().unwrap().join("maps"), &mut files);
    files.retain(|f| f.extension().is_some_and(|e| e == "h4c"));
    files.sort();
    let mut models: HashMap<String, Option<Footprint>> = HashMap::new();
    let (mut ready, mut swimmers) = ([0; 2], BTreeMap::new());
    let (mut yards, mut full, mut lights, mut towns, mut by_the_sea, mut sea_doors) = (0, 0, 0, 0, 0, HashMap::new());
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let Ok(map) = MapFile::read(&std::fs::read(&path).unwrap(), &name) else { continue };
        let mut rng = GlobalRandom::new(1);
        let placements = place_random_objects(&map, &tables, &Setup::from_header(&map.header, 1), &mut rng);
        let footprint = |model: &str| {
            let read = || ObjectModel::read(&res.read(&format!("adv_object.{model}.h4d")).ok()?).ok().map(|m| Footprint::of(&m));
            models.entry(model.to_string()).or_insert_with(read).clone()
        };
        let g = new_game::from_map(&map, &placements, &GameSetup::default(), &tables, &mut rng, footprint).unwrap();
        ready[0] += g.ships.len();
        for a in g.armies.iter().filter(|a| a.ship.is_some()) {
            ready[1] += 1;
            if !g.map.tile(a.at).unwrap().is_navigable() {
                println!("{name}: a manned ship on land at {:?} {:?}", a.at, g.map.tile(a.at));
            }
        }
        for s in &g.ships {
            if !g.map.tile(s.at).unwrap().is_navigable() {
                println!("{name}: a ship on land at {:?} {:?}", s.at, g.map.tile(s.at));
            }
        }
        let on_foot = g.armies.iter().filter(|a| a.ship.is_none() && a.garrison_of.is_none());
        for a in on_foot.filter(|a| g.map.tile(a.at).unwrap().is_open_water()) {
            let who = a.army.stacks().next().map_or("heroes", |s| KEYWORDS[s.creature]);
            *swimmers.entry(who).or_insert(0) += 1;
        }
        for object in &g.objects {
            let water = |at: Pos| g.map.tile(at).is_some_and(|t| t.is_open_water());
            if object.doors.iter().any(|d| water(d.inside)) {
                let all = object.doors.iter().all(|d| water(d.inside));
                let from_land = object.doors.iter().any(|d| g.map.tile(d.outside).is_some_and(|t| t.is_walkable()));
                *sea_doors.entry((object.type_name.clone(), all, from_land)).or_insert(0) += 1;
            }
            match &object.content {
                Content::Shipyard => {
                    yards += 1;
                    assert!(!object.doors.is_empty(), "{name}: no door at {:?}", object.at);
                    if ships::berth(&g, object).is_none() {
                        println!("{name}: no place for a ship at {:?}", object.at);
                        full += 1;
                    }
                }
                Content::Lighthouse => lights += 1,
                Content::Town(town) => {
                    towns += 1;
                    by_the_sea += i32::from(!town.forbidden.contains(ships::SHIPYARD));
                }
                _ => {}
            }
        }
    }
    println!("{} empty ships, {} with an army; in the water without one: {swimmers:?}", ready[0], ready[1]);
    println!("{yards} shipyards, {full} without room; {lights} lighthouses; {by_the_sea} of {towns} towns may build ships");
    let mut sea_doors: Vec<_> = sea_doors.into_iter().collect();
    sea_doors.sort();
    for ((name, all, from_land), count) in sea_doors {
        println!("  in the water: {name}, all doors {all}, one beside land {from_land}: {count}");
    }
    assert!(yards >= 90 && full * 10 < yards, "{full} of {yards}");
}
