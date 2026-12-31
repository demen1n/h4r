//! Gateways, teleporters, tunnels and ferries, on small maps and on those of the game.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use h4_formats::adv_object::ObjectModel;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::map::MapFile;
use h4_formats::table::Table;
use h4_rules::armies::{self, Place, TransferError};
use h4_rules::creatures::CreatureStats;
use h4_rules::map_ai::{MapAi, Order};
use h4_rules::movement::{self, Distances, MoveEvent, Way};
use h4_rules::new_game::{self, Footprint, GameSetup};
use h4_rules::objects::{self, VisitEvent};
use h4_rules::passages::{exits, travel, tunnel_partners};
use h4_rules::placement::{place_random_objects, Setup};
use h4_rules::random::GlobalRandom;
use h4_rules::save::SavedGame;
use h4_rules::tables::Tables;
use h4_rules::vision;
use h4_rules::zone_attack;
use h4_state::army::{Army, ArmyId, Stack};
use h4_state::map::{AdventureMap, Content, Door, MapObject, ObjectId, Passage};
use h4_state::{Color, GameState, Player, Pos};

fn at(level: u8, row: i32, col: i32) -> Pos {
    Pos { level, row, col }
}

/// All creatures alike, worth 10 experience.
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
    Tables { creatures: vec![creature; 74], creature_costs: vec![[10, 0, 0, 0, 0, 0, 0]; 74], ..Tables::default() }
}

/// Red (0) and blue (1) are people, orange (3) is the computer and red's ally.
fn game() -> GameState {
    let player = |(color, team, human)| Player { color, team, human, resources: [0; 7], gold_fraction: 0, alive: true };
    GameState::new(AdventureMap::new(40, 2), [(0, 0, true), (1, 1, true), (3, 0, false)].map(player).to_vec())
}

fn army(g: &mut GameState, owner: Option<Color>, pos: Pos, count: i32) -> ArmyId {
    let id = g.add_army(owner, pos, Army::of(&[Stack { creature: 0, count }]));
    movement::refresh_movement(g.army_mut(id).unwrap(), &tables().creatures);
    id
}

/// A one-tile object with doors at these steps from it.
fn object(g: &mut GameState, pos: Pos, content: Content, doors: &[(i32, i32)]) -> ObjectId {
    let doors = doors.iter().map(|&(row, col)| Door { outside: at(pos.level, pos.row + row, pos.col + col), inside: pos });
    g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: pos,
        size: (1, 1),
        owner: None,
        map_index: None,
        blocks: vec![pos],
        doors: doors.collect(),
        sworn: false,
        content,
    })
}

/// Its doors are below it, the straight one last.
fn passage(g: &mut GameState, pos: Pos, passage: Passage) -> ObjectId {
    object(g, pos, Content::Passage { passage, name: String::new() }, &[(1, 1), (1, -1), (1, 0)])
}

fn visit(g: &mut GameState, id: ArmyId, object: ObjectId) -> Vec<VisitEvent> {
    objects::visit(g, id, object, &tables(), &mut GlobalRandom::new(1))
}

fn go(g: &mut GameState, id: ArmyId, from: ObjectId, to: ObjectId) -> VisitEvent {
    travel(g, id, from, to, &tables().creatures)
}

const GATE: Passage = Passage::Gateway { group: 2 };

/// 300 maps of tunnels compared with the executed code.
#[test]
fn tunnels_are_joined_as_in_the_original() {
    let mut cases = 0;
    for line in include_str!("tunnel_pairs_vectors.tsv").lines().filter(|l| !l.starts_with('#')) {
        let (gates, partners) = line.split_once(" -> ").unwrap();
        let place = |gate: &str| {
            let numbers: Vec<i32> = gate.split(':').map(|n| n.parse().unwrap()).collect();
            at(numbers[0] as u8, numbers[1], numbers[2])
        };
        let places: Vec<Pos> = gates.split(' ').map(place).collect();
        let partners: Vec<Option<usize>> = partners.split(' ').map(|p| p.parse().ok()).collect();
        assert_eq!(tunnel_partners(&places), partners, "{line}");
        cases += 1;
    }
    assert_eq!(cases, 300);
}

#[test]
fn who_leads_where() {
    let mut g = game();
    let a = passage(&mut g, at(0, 5, 5), GATE);
    let b = passage(&mut g, at(0, 5, 15), GATE);
    let c = passage(&mut g, at(1, 5, 25), GATE);
    let other = passage(&mut g, at(0, 5, 30), Passage::Gateway { group: 3 });
    let entrance = passage(&mut g, at(0, 15, 5), Passage::Entrance { group: 2 });
    let second = passage(&mut g, at(0, 15, 10), Passage::Entrance { group: 2 });
    let out = passage(&mut g, at(0, 15, 15), Passage::Exit { group: 2 });
    let ferry = passage(&mut g, at(0, 25, 5), Passage::Ferry);
    let shore = passage(&mut g, at(0, 25, 15), Passage::Ferry);
    assert_eq!([a, b, c].map(|id| exits(&g, id)), [vec![b, c], vec![a, c], vec![a, b]]);
    assert_eq!([entrance, second, out].map(|id| exits(&g, id)), [vec![out], vec![out], vec![]]);
    assert_eq!((exits(&g, ferry), exits(&g, shore)), (vec![shore], vec![ferry]));
    assert_eq!(exits(&g, other), []);

    let id = army(&mut g, Some(0), at(0, 6, 30), 10);
    assert_eq!(visit(&mut g, id, other), [VisitEvent::LeadsNowhere]);
    // one can't go where the passage doesn't lead, nor from afar
    assert_eq!(go(&mut g, id, other, a), VisitEvent::LeadsNowhere);
    assert_eq!(go(&mut g, id, a, b), VisitEvent::LeadsNowhere);
    let id = army(&mut g, Some(0), at(0, 16, 15), 10);
    assert_eq!(visit(&mut g, id, out), [VisitEvent::LeadsNowhere], "an exit is no entrance");
}

#[test]
fn a_gateway_asks_and_carries() {
    let mut g = game();
    let a = passage(&mut g, at(0, 5, 5), GATE);
    let b = passage(&mut g, at(1, 20, 20), GATE);
    let id = army(&mut g, Some(0), at(0, 6, 5), 10);
    vision::refresh(&mut g, &tables().creatures);
    let full = movement::movement_left(g.army(id).unwrap(), &tables().creatures);
    let events = movement::move_army(&mut g, id, &[at(0, 5, 5)], &tables().creatures).unwrap();
    assert_eq!(events, [MoveEvent::Entered { object: a }]);
    // it asks even though there is only one way
    assert_eq!(visit(&mut g, id, a), [VisitEvent::ExitChoice { object: a }]);
    assert_eq!(g.army(id).unwrap().at, at(0, 6, 5));
    g.army_mut(id).unwrap().goal = Some(at(0, 5, 5));
    let left = movement::movement_left(g.army(id).unwrap(), &tables().creatures);
    assert_eq!(left, full - 100, "the step into the door is paid, the journey isn't");
    // the doors are tried around the cell from the north-east on: (1, 1) comes first
    assert_eq!(go(&mut g, id, a, b), VisitEvent::Carried { to: at(1, 21, 21) });
    let there = g.army(id).unwrap();
    assert_eq!((there.at, there.goal), (at(1, 21, 21), None));
    assert_eq!(movement::movement_left(there, &tables().creatures), left);
    assert!(g.sight[&0].visible(at(1, 21, 21)), "it looks around at the other end");
    // the next one comes out beside it, and the first one can go back
    let next = army(&mut g, Some(0), at(0, 6, 5), 10);
    assert_eq!(go(&mut g, next, a, b), VisitEvent::Carried { to: at(1, 21, 20) });
    assert_eq!(go(&mut g, id, b, a), VisitEvent::Carried { to: at(0, 6, 6) });
}

#[test]
fn a_tunnel_leads_to_its_partner_at_once() {
    let mut g = game();
    let up = passage(&mut g, at(0, 5, 5), Passage::Tunnel { to: None });
    let down = passage(&mut g, at(1, 5, 5), Passage::Tunnel { to: Some(up) });
    let id = army(&mut g, Some(0), at(1, 6, 5), 10);
    assert_eq!(visit(&mut g, id, down), [VisitEvent::Carried { to: at(0, 6, 6) }]);
    assert_eq!(visit(&mut g, id, up), [VisitEvent::LeadsNowhere]);
    // the partner is gone
    let id = army(&mut g, Some(0), at(1, 6, 5), 10);
    g.remove_object(up);
    assert_eq!(visit(&mut g, id, down), [VisitEvent::LeadsNowhere]);
}

/// Block the exit `b` with armies at (6, 14), (6, 15) and (6, 16) and come from `a`.
fn come_out_at(from: Passage, exit: Passage, traveller: Color, there: [Option<Color>; 3]) -> (GameState, ArmyId, [ArmyId; 3], VisitEvent) {
    let mut g = game();
    let a = passage(&mut g, at(0, 5, 5), from);
    let b = passage(&mut g, at(0, 5, 15), exit);
    let id = army(&mut g, Some(traveller), at(0, 6, 5), 10);
    let mut col = 13;
    let ids = there.map(|owner| {
        col += 1;
        army(&mut g, owner, at(0, 6, col), 10)
    });
    let event = go(&mut g, id, a, b);
    assert_eq!(g.army(id).unwrap().at, at(0, 6, 5), "it stays where it was");
    (g, id, ids, event)
}

#[test]
fn an_exit_can_be_full() {
    const ONE_WAY: (Passage, Passage) = (Passage::Entrance { group: 0 }, Passage::Exit { group: 0 });
    let (red, blue, ally) = (Some(0), Some(1), Some(3));
    // own armies meet through a gateway, whoever else is there
    let (_, _, [_, own, _], event) = come_out_at(GATE, GATE, 0, [blue, red, None]);
    assert_eq!(event, VisitEvent::ExitShared { with: own });
    // then enemies are fought: the first one in the order of the doors
    let (_, _, [_, neutral, _], event) = come_out_at(GATE, GATE, 0, [ally, None, ally]);
    assert_eq!(event, VisitEvent::ExitHeld { defender: neutral });
    let (_, _, [_, _, first], event) = come_out_at(GATE, GATE, 0, [blue, blue, blue]);
    assert_eq!(event, VisitEvent::ExitHeld { defender: first });
    let (_, _, [_, _, first], event) = come_out_at(GATE, GATE, 0, [ally; 3]);
    assert_eq!(event, VisitEvent::ExitBlocked { by: first });
    // people don't meet their own through a one-way teleporter, and fight if they can
    let (_, _, [enemy, _, _], event) = come_out_at(ONE_WAY.0, ONE_WAY.1, 0, [blue, red, red]);
    assert_eq!(event, VisitEvent::ExitHeld { defender: enemy });
    let (_, _, [_, _, first], event) = come_out_at(ONE_WAY.0, ONE_WAY.1, 0, [red; 3]);
    assert_eq!(event, VisitEvent::ExitBlocked { by: first });
    // the computer does meet them
    let (_, _, [_, _, first], event) = come_out_at(ONE_WAY.0, ONE_WAY.1, 3, [ally; 3]);
    assert_eq!(event, VisitEvent::ExitShared { with: first });
}

#[test]
fn an_exit_in_the_woods() {
    let mut g = game();
    let a = passage(&mut g, at(0, 5, 5), GATE);
    let b = passage(&mut g, at(0, 5, 15), GATE);
    let id = army(&mut g, Some(0), at(0, 6, 5), 10);
    for col in 14..=16 {
        g.map.tile_mut(at(0, 6, col)).unwrap().blocked = true;
    }
    assert_eq!(go(&mut g, id, a, b), VisitEvent::NoRoomAtExit);
}

#[test]
fn troops_pass_through_a_full_gateway() {
    let (mut g, id, [_, _, other], event) = come_out_at(GATE, GATE, 0, [Some(0); 3]);
    assert_eq!(event, VisitEvent::ExitShared { with: other });
    armies::transfer(&mut g, id, 0, Some(4), Place::Army(other)).unwrap();
    assert_eq!(g.army(other).unwrap().army.stacks().next().unwrap().count, 14);
    // not from farther away
    g.army_mut(id).unwrap().at = at(0, 8, 5);
    assert_eq!(armies::transfer(&mut g, id, 0, Some(4), Place::Army(other)), Err(TransferError::TooFar));
}

#[test]
fn whoever_waits_at_the_exit_attacks() {
    let mut g = game();
    let a = passage(&mut g, at(0, 5, 5), GATE);
    let b = passage(&mut g, at(0, 5, 15), GATE);
    let enemy = army(&mut g, None, at(0, 8, 16), 10);
    let id = army(&mut g, Some(0), at(0, 6, 5), 10);
    let stats = tables().creatures;
    vision::refresh(&mut g, &stats);
    assert_eq!(zone_attack::come(&mut g, id, &stats), None);
    assert_eq!(go(&mut g, id, a, b), VisitEvent::Carried { to: at(0, 6, 16) });
    let assault = zone_attack::come(&mut g, id, &stats).unwrap();
    assert_eq!((assault.enemy, assault.way.as_slice()), (enemy, &[at(0, 7, 16)][..]));
    assert_eq!(zone_attack::go_home(&mut g, &assault, &stats), [at(0, 8, 16)]);
}

/// A wall between the left and the right side of both levels.
fn divided() -> GameState {
    let mut g = game();
    for level in 0..2 {
        for row in 0..40 {
            g.map.tile_mut(at(level, row, 20)).unwrap().blocked = true;
        }
    }
    g
}

/// The strong guard at the near exit must not hide the weak one on the long way round.
#[test]
fn the_computer_knows_the_guards_of_both_ways() {
    let mut g = divided();
    for row in 35..=36 {
        g.map.tile_mut(at(0, row, 20)).unwrap().blocked = false;
    }
    passage(&mut g, at(0, 5, 10), GATE);
    passage(&mut g, at(0, 5, 30), GATE);
    let mine = object(&mut g, at(0, 10, 30), Content::Mine { material: 0 }, &[(-1, 0)]);
    let strong = army(&mut g, None, at(0, 7, 30), 500);
    let weak = army(&mut g, None, at(0, 35, 20), 5);
    let id = army(&mut g, Some(3), at(0, 8, 10), 100);
    let distances = Distances::from_army(&g, id, &tables().creatures).unwrap();
    let guards = distances.guards_before(&g, g.object(mine).unwrap());
    assert_eq!(guards.iter().map(|&(guard, _)| guard).collect::<Vec<_>>(), [strong, weak]);
    assert!(guards[0].1 < guards[1].1);
    g.current_player = 2;
    let order = MapAi::new().next(&g, &tables());
    assert!(matches!(order, Some(Order::Walk { path, .. }) if path.last() == Some(&at(0, 35, 20))));
}

#[test]
fn the_computers_ways_lead_through_passages() {
    let mut g = divided();
    let stats = tables().creatures;
    let a = passage(&mut g, at(0, 5, 10), GATE);
    let b = passage(&mut g, at(1, 5, 10), GATE);
    let entrance = passage(&mut g, at(1, 15, 10), Passage::Entrance { group: 0 });
    let exit = passage(&mut g, at(0, 15, 30), Passage::Exit { group: 0 });
    let mine = object(&mut g, at(0, 19, 30), Content::Mine { material: 0 }, &[(-1, 0)]);
    let id = army(&mut g, Some(3), at(0, 8, 10), 10);
    vision::refresh(&mut g, &stats);

    // people have to go to the gateway themselves
    assert_eq!(movement::find_path(&g, id, at(0, 19, 30), &stats), None);
    assert_eq!(movement::find_path(&g, id, at(0, 5, 10), &stats).unwrap().last(), Some(&at(0, 5, 10)));

    let far = Distances::from_army(&g, id, &stats).unwrap().to_object(&g, g.object(mine).unwrap());
    // 3 steps into the gateway; it comes out at (6, 11) and goes down to (16, 11), then a diagonal
    // step into the entrance; out at (16, 31), a diagonal step, a straight one and the door
    assert_eq!(far, Some(300 + (1000 + 150) + (150 + 100 + 100)));

    let mut walked = 0;
    for (door, out, to) in [(a, b, at(1, 6, 11)), (entrance, exit, at(0, 16, 31))] {
        let way = movement::find_way(&g, id, at(0, 19, 30), &stats).unwrap();
        assert_eq!(way.exit, Some(out));
        assert_eq!(way.path.last(), Some(&g.object(door).unwrap().at));
        let events = movement::move_army(&mut g, id, &way.path, &stats).unwrap();
        assert_eq!(events.last(), Some(&MoveEvent::Entered { object: door }));
        walked += events.len();
        assert_eq!(go(&mut g, id, door, out), VisitEvent::Carried { to });
    }
    assert_eq!(walked, 3 + 11);
    let Way { path, exit } = movement::find_way(&g, id, at(0, 19, 30), &stats).unwrap();
    assert_eq!((path.len(), path.last(), exit), (3, Some(&at(0, 19, 30)), None));

    // a full exit is no way
    let id = army(&mut g, Some(3), at(0, 8, 10), 10);
    for col in 9..=11 {
        army(&mut g, Some(1), at(1, 6, col), 1);
    }
    assert_eq!(movement::find_way(&g, id, at(0, 19, 30), &stats), None);
}

#[test]
fn the_computer_player_travels() {
    let mut g = divided();
    let tables = tables();
    passage(&mut g, at(0, 5, 10), GATE);
    let b = passage(&mut g, at(0, 5, 30), GATE);
    passage(&mut g, at(1, 5, 30), GATE);
    let mine = object(&mut g, at(0, 10, 30), Content::Mine { material: 0 }, &[(-1, 0)]);
    let id = army(&mut g, Some(3), at(0, 8, 10), 10);
    g.current_player = 2;
    let mut rng = GlobalRandom::new(1);
    let mut ai = MapAi::new();
    let mut seen = Vec::new();
    while let Some(order) = ai.next(&g, &tables) {
        let Order::Walk { exit, .. } = &order else { panic!("{order:?}") };
        seen.push(*exit);
        let events = ai.carry_out(&order, &mut g, &tables, &mut rng);
        if let Some(&MoveEvent::Entered { object }) = events.last() {
            ai.visit(&mut g, id, object, &tables, &mut rng);
        }
    }
    assert_eq!(seen, [Some(b), None]);
    assert_eq!(g.object(mine).unwrap().owner, Some(3));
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

/// Every passage of the installed maps can be entered, and the tunnels are joined both ways.
#[test]
fn passages_of_the_games_maps() {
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
    // gateways, tunnels, entrances, exits, ferries
    for (name, expected) in [
        ("The Great Wumpus Hunt", [4, 10, 0, 0, 0]),
        ("Valleys of the Damned", [7, 2, 0, 0, 2]),
        ("Seven Steps To Glory", [2, 0, 3, 3, 6]),
        ("The Dragon's Wrath", [2, 0, 4, 7, 0]),
    ] {
        let path = files.iter().find(|f| f.file_stem().is_some_and(|stem| stem == name)).unwrap();
        let map = MapFile::read(&std::fs::read(path).unwrap(), name).unwrap();
        let mut rng = GlobalRandom::new(1);
        let placements = place_random_objects(&map, &tables, &Setup::from_header(&map.header, 1), &mut rng);
        let mut models: HashMap<String, Option<Footprint>> = HashMap::new();
        let footprint = |model: &str| {
            let read = || ObjectModel::read(&res.read(&format!("adv_object.{model}.h4d")).ok()?).ok().map(|m| Footprint::of(&m));
            models.entry(model.to_string()).or_insert_with(read).clone()
        };
        let g = new_game::from_map(&map, &placements, &GameSetup::default(), &tables, &mut rng, footprint).unwrap();
        let (mut counts, mut joined) = ([0; 5], 0);
        for object in &g.objects {
            let Content::Passage { passage, .. } = object.content else { continue };
            counts[match passage {
                Passage::Gateway { .. } => 0,
                Passage::Tunnel { .. } => 1,
                Passage::Entrance { .. } => 2,
                Passage::Exit { .. } => 3,
                Passage::Ferry => 4,
            }] += 1;
            assert!(!object.doors.is_empty(), "{name}: no door at {:?}", object.at);
            if let Passage::Tunnel { to: Some(to) } = passage {
                joined += 1;
                assert_eq!(exits(&g, to), [object.id]);
                assert_ne!(g.object(to).unwrap().at.level, object.at.level);
            }
        }
        println!("{name}: {counts:?}, {joined} tunnels joined");
        assert_eq!(counts, expected, "{name}");
        let json = SavedGame::new(name.into(), g.clone(), &rng).to_json().unwrap();
        assert!(SavedGame::from_json(&json).unwrap().state == g);
    }
}
