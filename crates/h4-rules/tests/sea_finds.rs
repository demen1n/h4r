//! Flotsam, sea chests, survivors and bottles: what is in them, who takes them, and whether a
//! ship can come to those on the game's own maps (`decomp/sea_finds.md`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use h4_formats::adv_object::ObjectModel;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::map::MapFile;
use h4_formats::table::Table;
use h4_rules::artifacts::{ArtifactInfo, ArtifactPool};
use h4_rules::creatures::CreatureStats;
use h4_rules::map_ai::{self, MapAi, Order};
use h4_rules::movement::{self, MoveEvent};
use h4_rules::new_game::{self, Footprint, GameSetup};
use h4_rules::objects::VisitEvent;
use h4_rules::placement::{place_random_objects, Setup};
use h4_rules::random::GlobalRandom;
use h4_rules::save::SavedGame;
use h4_rules::sea_finds;
use h4_rules::tables::Tables;
use h4_state::army::{Army, ArmyId, Hero, Slot, Stack};
use h4_state::map::{terrain, AdventureMap, Content, Door, MapObject, ObjectId, SeaFind, Tile};
use h4_state::ship::Aboard;
use h4_state::{GameState, Player, Pos};

const TREASURE: usize = 1;

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

/// Ten treasures, and things of other levels that nobody may find at sea.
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
    let artifact = |id| ArtifactInfo { level: if id < 10 { TREASURE } else { 2 }, slot: 0, allowed_by_default: true };
    Tables {
        creatures: vec![creature; 74],
        creature_costs: vec![[10, 0, 0, 0, 0, 0, 0]; 74],
        artifacts: (0..20).map(artifact).collect(),
        ..Tables::default()
    }
}

/// The open sea, and a ship of the first player in the middle of it.
fn at_sea(human: bool, army: Army) -> (GameState, ArmyId) {
    let player = Player { color: 0, team: 0, human, resources: [1000, 5, 0, 0, 0, 0, 0], gold_fraction: 0, alive: true };
    let mut g = GameState::new(AdventureMap::new(12, 1), vec![player]);
    for (row, col) in (0..12).flat_map(|row| (0..12).map(move |col| (row, col))) {
        *g.map.tile_mut(at(row, col)).unwrap() = Tile { terrain: terrain::WATER, ..Tile::EMPTY };
    }
    let id = g.add_army(Some(0), at(6, 6), army);
    g.army_mut(id).unwrap().ship = Some(Aboard { hull: 0, lighthouse: false });
    movement::refresh_movement(g.army_mut(id).unwrap(), &tables().creatures);
    (g, id)
}

fn soldiers() -> Army {
    Army::of(&[Stack { creature: 0, count: 10 }])
}

fn with_hero() -> Army {
    let mut army = soldiers();
    army.slots[1] = Some(Slot::Hero(Hero::new(0, true)));
    army
}

/// As the models in the game: it blocks its tile, and has doors on all sides.
fn float(g: &mut GameState, pos: Pos, find: SeaFind) -> ObjectId {
    let sides = [(-1, 0), (0, 1), (1, 0), (0, -1)];
    let doors = sides.map(|(row, col)| Door { outside: at(pos.row + row, pos.col + col), inside: pos });
    g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: pos,
        size: (1, 1),
        owner: None,
        map_index: None,
        blocks: vec![pos],
        doors: doors.to_vec(),
        sworn: false,
        content: Content::SeaFind(find),
    })
}

/// Sail into the object, and take what is there as a person or a computer does.
fn sail_into(g: &mut GameState, army: ArmyId, object: ObjectId) -> Vec<VisitEvent> {
    let (tables, to) = (tables(), g.object(object).unwrap().at);
    let path = movement::find_path(g, army, to, &tables.creatures).expect("a way");
    let events = movement::move_army(g, army, &path, &tables.creatures).unwrap();
    assert_eq!(events.last(), Some(&MoveEvent::Entered { object }));
    map_ai::visit(g, army, object, &tables, &mut GlobalRandom::new(1))
}

fn hero_of(g: &GameState, army: ArmyId) -> &Hero {
    g.army(army).unwrap().army.heroes().next().unwrap()
}

#[test]
fn a_ship_takes_what_floats() {
    for human in [true, false] {
        let (mut g, id) = at_sea(human, soldiers());
        let flotsam = SeaFind::Flotsam { gold: 300, wood: 7 };
        let object = float(&mut g, at(6, 8), flotsam.clone());
        assert_eq!(sail_into(&mut g, id, object), [VisitEvent::FromTheSea(flotsam)]);
        assert_eq!(g.players[0].resources[..3], [1300, 12, 0]);
        assert!(g.object(object).is_none() && g.map.tile(at(6, 8)).unwrap().is_navigable(), "the water is free again");

        // creatures take gold as well as a hero, and nobody is asked about it
        let chest = SeaFind::GoldChest { gold: 1500 };
        let object = float(&mut g, at(6, 10), chest.clone());
        assert_eq!(sail_into(&mut g, id, object), [VisitEvent::FromTheSea(chest)]);
        assert_eq!(g.players[0].resources[0], 2800);

        let bottle = SeaFind::Bottle { text: "Sail north".into() };
        let object = float(&mut g, at(8, 10), bottle.clone());
        assert_eq!(sail_into(&mut g, id, object), [VisitEvent::FromTheSea(bottle)]);
        assert!(g.object(object).is_none());
    }
}

#[test]
fn artifacts_wait_for_a_hero() {
    for (artifact, find) in [(3, SeaFind::ArtifactChest { artifact: 3 }), (4, SeaFind::Survivor { artifact: 4 })] {
        let (mut g, id) = at_sea(true, soldiers());
        let object = float(&mut g, at(6, 8), find.clone());
        assert_eq!(sail_into(&mut g, id, object), [VisitEvent::NeedsHero]);
        assert!(g.object(object).is_some());

        let (mut g, id) = at_sea(true, with_hero());
        // both would be worn in the same place
        let object = float(&mut g, at(6, 8), find.clone());
        assert_eq!(sail_into(&mut g, id, object), [VisitEvent::FromTheSea(find.clone())]);
        assert_eq!(hero_of(&g, id).equipped[0], Some(artifact));
        let object = float(&mut g, at(6, 10), find.clone());
        sail_into(&mut g, id, object);
        assert_eq!(hero_of(&g, id).backpack, [artifact], "without room on the body it goes into the backpack");
    }
}

/// The computer wants what is worth something to it and doesn't wait at what it can't take.
#[test]
fn the_computer_knows_what_it_wants() {
    let tables = tables();
    let wants = |army: Army, find: SeaFind| {
        let (mut g, id) = at_sea(false, army);
        float(&mut g, at(6, 9), find);
        let order = MapAi::new().next(&g, &tables);
        matches!(order, Some(Order::Walk { army, .. }) if army == id)
    };
    assert!(wants(soldiers(), SeaFind::Flotsam { gold: 0, wood: 10 }));
    assert!(wants(soldiers(), SeaFind::GoldChest { gold: 1000 }));
    assert!(!wants(soldiers(), SeaFind::Survivor { artifact: 3 }));
    assert!(wants(with_hero(), SeaFind::Survivor { artifact: 3 }));
    assert!(!wants(with_hero(), SeaFind::Bottle { text: "hello".into() }));
}

#[test]
fn they_survive_saving() {
    let (mut g, _) = at_sea(true, with_hero());
    for (col, find) in (1..).zip([
        SeaFind::Flotsam { gold: 100, wood: 9 },
        SeaFind::GoldChest { gold: 2000 },
        SeaFind::ArtifactChest { artifact: 2 },
        SeaFind::Survivor { artifact: 1 },
        SeaFind::Bottle { text: "Привет".into() },
    ]) {
        float(&mut g, at(1, col), find);
    }
    let saved = SavedGame::new(String::new(), g.clone(), &GlobalRandom::new(7)).to_json().unwrap();
    assert_eq!(SavedGame::from_json(&saved).unwrap().state, g);
}

/// What is put into an object of this type and subtype, with this generator.
fn contents(type_name: &str, major: &str, text: Option<&str>, seed: u32) -> SeaFind {
    let tables = tables();
    let mut pool = ArtifactPool::new(&tables.artifacts, None, 0);
    sea_finds::draw(type_name, major, text, &mut pool, &mut GlobalRandom::new(seed)).unwrap()
}

/// `tools/testbench/sea_finds.py`: the exe's own constructor of flotsam and filler of chests.
#[test]
fn rolls_as_in_the_exe() {
    let mut compared = 0;
    for line in include_str!("sea_finds_vectors.tsv").lines().filter(|l| !l.starts_with('#')) {
        let (given, expected) = line.split_once(" -> ").unwrap();
        let (kind, seed) = given.split_once(' ').unwrap();
        let (type_name, major) = if kind == "flotsam" { ("flotsam", "") } else { ("treasure", "sea_chest") };
        let ours = match contents(type_name, major, None, seed.parse().unwrap()) {
            SeaFind::Flotsam { gold, wood } => format!("{gold} {wood}"),
            SeaFind::GoldChest { gold } => format!("gold {gold}"),
            SeaFind::ArtifactChest { artifact } => format!("artifact {}", tables().artifacts[artifact].level),
            other => panic!("{line}: {other:?}"),
        };
        assert_eq!(ours, expected, "{line}");
        compared += 1;
    }
    assert_eq!(compared, 400);
}

#[test]
fn survivors_and_bottles_of_a_map() {
    let SeaFind::Survivor { artifact } = contents("shipwreck_survivor", "", None, 3) else { panic!() };
    assert_eq!(tables().artifacts[artifact].level, TREASURE);
    assert_eq!(contents("ocean_bottle", "", Some("Turn back"), 1), SeaFind::Bottle { text: "Turn back".into() });
    assert_eq!(contents("ocean_bottle", "", None, 1), SeaFind::Bottle { text: String::new() });
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.path() {
            path if path.is_dir() => collect(&path, out),
            path if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("h4c")) => out.push(path),
            _ => {}
        }
    }
}

/// Whether an army on a ship at one of the doors gets in.
fn ship_can_enter(g: &GameState, object: ObjectId, tables: &Tables) -> bool {
    let doors = &g.object(object).unwrap().doors;
    doors.iter().filter(|d| g.map.tile(d.outside).is_some_and(Tile::is_navigable)).any(|door| {
        let mut g = g.clone();
        let id = g.add_army(Some(g.players[0].color), door.outside, with_hero());
        g.army_mut(id).unwrap().ship = Some(Aboard { hull: 0, lighthouse: false });
        movement::refresh_movement(g.army_mut(id).unwrap(), &tables.creatures);
        movement::move_army(&mut g, id, &[door.inside], &tables.creatures).is_ok_and(|events| events == [MoveEvent::Entered { object }])
    })
}

/// On every map of the game: each of these objects has something in it, and a ship that stands beside it can enter it. Those that no ship can
/// come to are shut in by other objects.
#[test]
fn those_of_the_games_maps_can_be_taken() {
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
    let mut models: HashMap<String, Option<Footprint>> = HashMap::new();
    // by kind: all, on land, entered at once, entered once what was beside them is taken
    let mut counts: BTreeMap<&str, [usize; 4]> = BTreeMap::new();
    for path in files {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let map = MapFile::read(&std::fs::read(&path).unwrap(), &name).unwrap();
        let mut rng = GlobalRandom::new(1);
        let placements = place_random_objects(&map, &tables, &Setup::from_header(&map.header, 1), &mut rng);
        let footprint = |model: &str| {
            let read = || ObjectModel::read(&res.read(&format!("adv_object.{model}.h4d")).ok()?).ok().map(|m| Footprint::of(&m));
            models.entry(model.to_string()).or_insert_with(read).clone()
        };
        let mut g = new_game::from_map(&map, &placements, &GameSetup::default(), &tables, &mut rng, footprint).unwrap();
        g.armies.clear();
        g.ships.clear();
        let mut waiting = Vec::new();
        for object in &g.objects {
            let kind = match (object.type_name.as_str(), object.model.ends_with("Sea Chest")) {
                ("flotsam", _) => "flotsam",
                ("shipwreck_survivor", _) => "survivor",
                ("ocean_bottle", _) => "bottle",
                ("treasure", true) => "chest",
                _ => continue,
            };
            assert!(matches!(object.content, Content::SeaFind(_)), "{name}: {object:?}");
            let count = counts.entry(kind).or_default();
            count[0] += 1;
            if !g.map.tile(object.at).unwrap().is_water() {
                count[1] += 1;
                continue;
            }
            waiting.push((object.id, kind));
        }
        for round in 0.. {
            let (taken, left): (Vec<_>, Vec<_>) = waiting.iter().partition(|(id, _)| ship_can_enter(&g, *id, &tables));
            for (id, kind) in &taken {
                g.remove_object(*id);
                counts.entry(kind).or_default()[if round == 0 { 2 } else { 3 }] += 1;
            }
            if taken.is_empty() {
                let shut: Vec<Pos> = left.iter().map(|(id, _)| g.object(*id).unwrap().at).collect();
                if !shut.is_empty() {
                    println!("{name}: no ship comes to {shut:?}");
                }
                break;
            }
            waiting = left;
        }
    }
    for (kind, [all, on_land, at_once, later]) in &counts {
        // two chests on one tile are all that is lost
        assert!(all - on_land - at_once - later <= 1, "{kind}: {counts:?}");
    }
    println!("all, on land, entered at once, later: {counts:?}");
}
