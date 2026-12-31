//! The fog of war: circles compared with the exe, and what a game does with them.

use std::collections::BTreeMap;

use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::hero_stats::skill;
use h4_rules::movement::{self, MoveEvent};
use h4_rules::objects::{self, VisitEvent};
use h4_rules::random::GlobalRandom;
use h4_rules::tables::Tables;
use h4_rules::vision::{self, Looker};
use h4_state::army::{Army, ArmyId, Hero, Slot, Stack, SLOTS};
use h4_state::fog::{Sight, NO_SCOUTING};
use h4_state::map::{AdventureMap, Content, Door, Lookout, MapObject, ObjectId};
use h4_state::{Color, GameState, Player, Pos};

const SIZE: i32 = 60;

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

/// `fabb0` of the original executed by `tools/testbench/map_vision.py`.
#[test]
fn sees_the_same_tiles_as_the_exe() {
    const MAP: i32 = 40;
    let rows = h4_formats::map::row_ranges(MAP as usize);
    let text = include_str!("vision_vectors.tsv");
    let columns = text.lines().find_map(|l| l.strip_prefix("# columns of the rows: ")).unwrap();
    let ours: Vec<String> = rows.iter().map(|(a, b)| format!("{a}-{b}")).collect();
    assert_eq!(columns, ours.join(" "), "the same diamond");
    let mut checked = 0;
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let (lookers, expected) = line.split_once(" -> ").unwrap();
        let mut sight = Sight::new(&AdventureMap::new(MAP, 1));
        for looker in lookers.split("; ") {
            let n: Vec<i32> = looker.split(' ').map(|n| n.parse().unwrap()).collect();
            Looker { at: at(n[0], n[1]), size: (n[2], n[3]), radius: n[4], scouting: n[5], near: n[6] }.look(&mut sight);
        }
        let mut letters = Vec::new();
        for (row, &(start, end)) in rows.iter().enumerate() {
            for col in 0..MAP {
                // we also mark the corners off the diamond, which nobody ever looks at
                let there = (start..end).contains(&(col as usize));
                let level = sight.scouting(at(row as i32, col)).filter(|_| there);
                letters.push(level.map_or(b'a', |l| (l - NO_SCOUTING) as u8 + b'b'));
            }
        }
        let runs: String = letters.chunk_by(|a, b| a == b).map(|r| format!("{}{}", r.len(), r[0] as char)).collect();
        assert_eq!(runs, expected, "{lookers}");
        checked += 1;
    }
    assert_eq!(checked, 300);
}

/// Creatures of level 1 that walk; enough for the rules asked here.
fn creatures() -> Vec<CreatureStats> {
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
    vec![creature; KEYWORDS.len()]
}

fn tables() -> Tables {
    Tables { creatures: creatures(), ..Tables::default() }
}

fn number(keyword: &str) -> usize {
    KEYWORDS.iter().position(|k| *k == keyword).unwrap()
}

fn stacks(keyword: &str) -> Army {
    Army::of(&[Stack { creature: number(keyword), count: 10 }])
}

fn hero_with(skills: &[(u8, u8)]) -> Army {
    let mut hero = Hero::new(0, true);
    hero.skills = skills.iter().copied().collect::<BTreeMap<u8, u8>>();
    let mut army = Army::default();
    army.slots[0] = Some(Slot::Hero(hero));
    army
}

/// Players 0 and 1 are allies, 2 is alone.
fn game() -> GameState {
    let player = |color: Color, team| Player {
        color,
        team,
        human: true,
        resources: [0; 7],
        gold_fraction: 0,
        alive: true,
    };
    GameState::new(AdventureMap::new(SIZE, 1), vec![player(0, 0), player(1, 0), player(2, 1)])
}

fn put(g: &mut GameState, content: Content, pos: Pos, size: (i32, i32), owner: Option<Color>) -> ObjectId {
    g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: pos,
        size,
        owner,
        map_index: None,
        blocks: vec![pos],
        doors: vec![Door { outside: Pos { row: pos.row + 1, ..pos }, inside: pos }],
        sworn: false,
        content,
    })
}

fn known(g: &GameState, team: u8) -> usize {
    let sight = &g.sight[&team];
    (0..SIZE).flat_map(|r| (0..SIZE).map(move |c| at(r, c))).filter(|&p| sight.explored(p)).count()
}

#[test]
fn allies_share_what_they_see() {
    let mut g = game();
    let enemy = g.add_army(Some(2), at(30, 38), stacks("orc"));
    g.add_army(Some(1), at(30, 30), stacks("orc"));
    vision::refresh(&mut g, &creatures());
    let g = &g;
    assert!(vision::sees_army(g, 0, g.army(enemy).unwrap()));
    // nine tiles, corners excluded
    assert!(g.sight[&0].visible(at(30, 39)) && !g.sight[&0].explored(at(30, 40)) && !g.sight[&0].explored(at(37, 37)));
    // both see equally far here
    assert!(vision::sees_army(g, 1, g.armies.iter().find(|a| a.owner == Some(1)).unwrap()));
}

#[test]
fn a_walk_explores_and_leaves_fog_behind() {
    let mut g = game();
    let walker = g.add_army(Some(0), at(30, 5), hero_with(&[(skill::SCOUTING, 1)]));
    let monster = g.add_army(None, at(30, 5 + 14), stacks("orc"));
    movement_for_all(&mut g);
    vision::refresh(&mut g, &creatures());
    let radius = 10 + 1;
    assert!(g.sight[&0].visible(at(30, 5 + radius)) && !g.sight[&0].explored(at(30, 6 + radius)));
    assert!(!vision::sees_army(&g, 0, g.army(monster).unwrap()));

    // nothing is known of the way beyond the circle, so there is none
    let far = at(30, 30);
    let path = |g: &GameState, to| movement::find_known_path(g, walker, to, &creatures(), &g.sight[&0]);
    assert!(path(&g, far).is_none());
    assert!(movement::find_path(&g, walker, far, &creatures()).is_some());

    let way = path(&g, at(30, 13)).unwrap();
    let events = movement::move_army(&mut g, walker, &way, &creatures()).unwrap();
    assert!(events.iter().all(|e| matches!(e, MoveEvent::Stepped { .. })));
    assert!(vision::sees_army(&g, 0, g.army(monster).unwrap()));
    // where it came from is known but not seen
    assert!(g.sight[&0].explored(at(30, 0)) && !g.sight[&0].visible(at(30, 0)));
    // the other team learned nothing
    assert_eq!(known(&g, 1), 0);
}

fn movement_for_all(g: &mut GameState) {
    let creatures = creatures();
    for army in &mut g.armies {
        army.movement_left = [2000.0; SLOTS];
        assert!(movement::movement_left(army, &creatures) > 0);
    }
}

#[test]
fn hidden_armies_need_a_scout() {
    let bandits = stacks("bandit");
    let sees = |watcher: Army, distance: i32, hidden: &Army| {
        let mut g = game();
        g.add_army(Some(0), at(30, 30), watcher);
        let thief = g.add_army(None, at(30, 30 + distance), hidden.clone());
        vision::refresh(&mut g, &creatures());
        vision::sees_army(&g, 0, g.army(thief).unwrap())
    };
    // bandits hide as an advanced thief does (1)
    assert!(!sees(hero_with(&[]), 5, &bandits));
    assert!(sees(hero_with(&[(skill::SCOUTING, 1)]), 5, &bandits));
    // a basic scout notices them near by only
    assert!(!sees(hero_with(&[(skill::SCOUTING, 0)]), 5, &bandits));
    assert!(sees(hero_with(&[(skill::SCOUTING, 0)]), 2, &bandits));
    // one who can't hide gives the others away
    let mut mixed = bandits.clone();
    mixed.slots[1] = stacks("orc").slots[0].clone();
    assert!(sees(hero_with(&[]), 5, &mixed));
    assert!(!sees(hero_with(&[(skill::SCOUTING, 3)]), 5, &hero_with(&[(skill::STEALTH, 4)])));
}

#[test]
fn a_hidden_army_is_run_into() {
    let mut g = game();
    let walker = g.add_army(Some(0), at(30, 30), stacks("orc"));
    let thief = g.add_army(None, at(30, 33), stacks("bandit"));
    movement_for_all(&mut g);
    vision::refresh(&mut g, &creatures());
    let way = movement::find_known_path(&g, walker, at(30, 36), &creatures(), &g.sight[&0]).unwrap();
    assert_eq!(way.len(), 6, "straight through: nothing is seen there");
    let events = movement::move_army(&mut g, walker, &way, &creatures()).unwrap();
    // on the first tile near them the bandits fall upon it
    assert_eq!(events, [MoveEvent::Stepped { to: at(30, 31), cost: 100 }]);
    assert_eq!(movement::who_attacks(&g, walker, &creatures()), Some(thief));
}

#[test]
fn buildings_look_out_for_their_owner() {
    let mut g = game();
    let mine = put(&mut g, Content::Mine { material: 1 }, at(30, 30), (4, 3), None);
    let visitor = g.add_army(Some(2), at(34, 30), stacks("orc"));
    vision::refresh(&mut g, &creatures());
    assert_eq!(known(&g, 0), 0, "nobody's mine shows nothing to anybody");
    objects::visit(&mut g, visitor, mine, &tables(), &mut GlobalRandom::new(1));
    g.remove_army(visitor);
    vision::refresh(&mut g, &creatures());
    // 4 / 2 + 3 tiles from its middle, which is row 32
    let sight = &g.sight[&1];
    assert!(sight.visible(at(32 - 5, 31)) && !sight.visible(at(32 - 6, 31)));
    // guards see farther than the building
    g.add_garrison(mine, stacks("orc"));
    vision::refresh(&mut g, &creatures());
    assert!(g.sight[&1].visible(at(32 - 9, 31)));
}

#[test]
fn places_that_show_the_map() {
    let come = |content: Content, prepare: &dyn Fn(&mut GameState)| {
        let mut g = game();
        prepare(&mut g);
        let place = put(&mut g, content, at(5, 5), (1, 1), None);
        let visitor: ArmyId = g.add_army(Some(0), at(6, 5), stacks("orc"));
        vision::refresh(&mut g, &creatures());
        let events = objects::visit(&mut g, visitor, place, &tables(), &mut GlobalRandom::new(1));
        assert_eq!(events, [VisitEvent::Revealed]);
        let again = objects::visit(&mut g, visitor, place, &tables(), &mut GlobalRandom::new(1));
        assert_eq!(again, [VisitEvent::NothingMore]);
        g
    };
    let g = come(Content::Lookout(Lookout::Tower), &|_| {});
    assert!(g.sight[&0].explored(at(5, 29)) && !g.sight[&0].explored(at(5, 30)));
    assert!(!g.sight[&0].visible(at(5, 29)), "armies there stay hidden");

    // the cartographer knows the sea better
    let g = come(Content::Lookout(Lookout::Cartographer), &|g| {
        for col in 0..SIZE {
            g.map.tile_mut(at(5, col)).unwrap().terrain = 0;
        }
    });
    assert!(g.sight[&0].explored(at(5, 41)) && !g.sight[&0].explored(at(5, 42)));
    assert!(!g.sight[&0].explored(at(6, 41)) && g.sight[&0].explored(at(6, 28)));

    let g = come(Content::Lookout(Lookout::Hut { color: 2 }), &|g| {
        put(g, Content::Eye { color: 2 }, at(40, 40), (1, 1), None);
        put(g, Content::Eye { color: 3 }, at(40, 10), (1, 1), None);
    });
    assert!(g.sight[&0].explored(at(40, 49)) && !g.sight[&0].explored(at(40, 10)));
}
