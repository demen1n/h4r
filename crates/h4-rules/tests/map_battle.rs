//! Battles between armies of the adventure map, played by the computer on both sides.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use h4_formats::archive::{data_dir, Resources};
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::combat_object::{CombatHeaderTable, CombatObject};
use h4_formats::table::Table;
use h4_rules::battle::action::{options, perform, Action, ActionReport};
use h4_rules::battle::start::{BattleFiles, SceneryFiles};
use h4_rules::battle::Side;
use h4_rules::battlefield::PlacedObstacle;
use h4_rules::creatures::{self, CreatureStats};
use h4_rules::map_battle::MapBattle;
use h4_rules::movement::{self, MoveEvent};
use h4_rules::obstacle_placement::ObstacleWeights;
use h4_rules::random::GlobalRandom;
use h4_rules::spells::SpellTable;
use h4_rules::tables::Tables;
use h4_state::army::{Army, ArmyId, Hero, Slot, Stack};
use h4_state::map::AdventureMap;
use h4_state::{GameState, Pos};

fn creature(hp: i32, low: i32, high: i32, skill: i32, speed: i32, experience: i32) -> CreatureStats {
    CreatureStats {
        keyword: "fixture".into(),
        name: String::new(),
        level: 1,
        hit_points: hp,
        damage_low: low,
        damage_high: high,
        attack: skill,
        defense: skill,
        speed,
        movement: 20,
        shots: 0,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 10,
        alignment: 0,
        experience,
    }
}

/// 0: a sturdy fighter, 1: a weak one worth 7 experience.
fn stats() -> Vec<CreatureStats> {
    vec![creature(30, 5, 8, 12, 6, 40), creature(5, 1, 2, 3, 4, 7)]
}

fn tables(creatures: &[CreatureStats]) -> Tables {
    Tables { creatures: creatures.to_vec(), ..Tables::default() }
}

const BARE: BattleFiles = BattleFiles { scenery: None, spells: None, footprint: &|_| Ok(4), castle: None };

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

fn with_hero(stacks: &[Stack]) -> Army {
    let mut army = Army::of(stacks);
    army.slots[6] = Some(Slot::Hero(Hero { level: 1, ..Hero::new(0, true) }));
    army
}

fn game(ours: Army, theirs: Army) -> (GameState, ArmyId, ArmyId) {
    let mut g = GameState::new(AdventureMap::new(12, 1), Vec::new());
    let hero = g.add_army(Some(0), at(2, 2), ours);
    let monsters = g.add_army(None, at(2, 7), theirs);
    (g, hero, monsters)
}

fn play(battle: &mut MapBattle) {
    while !battle.is_over() {
        battle.play_turn().unwrap();
    }
}

/// The vertical slice in one go: a hero's army walks to monsters, attacks, wins, and the
/// map shows it.
#[test]
fn walk_attack_and_write_back() {
    let stats = stats();
    let (mut g, hero, monsters) =
        game(with_hero(&[Stack { creature: 0, count: 20 }]), Army::of(&[Stack { creature: 1, count: 30 }]));
    movement::refresh_movement(g.army_mut(hero).unwrap(), &stats);
    let path = movement::find_path(&g, hero, at(2, 7), &stats).unwrap();
    let full = movement::movement_left(g.army(hero).unwrap(), &stats);
    let events = movement::move_army(&mut g, hero, &path, &stats).unwrap();
    assert_eq!(events.last(), Some(&MoveEvent::Attack { defender: monsters }));
    // four steps, and the attack costs as much as a fifth
    assert_eq!(movement::movement_left(g.army(hero).unwrap(), &stats), full - 500);

    let before = g.clone();
    let mut battle = MapBattle::begin(&g, hero, monsters, &tables(&stats), &BARE, &mut GlobalRandom::new(5)).unwrap();
    assert!(battle.finish(&mut g, &tables(&stats)).is_err(), "there is no result yet");
    play(&mut battle);
    assert_eq!(g, before, "the game changes only when the result is written");
    let after = battle.finish(&mut g, &tables(&stats)).unwrap();

    assert_eq!(after.winner, Some(hero));
    assert_eq!(after.removed, [monsters]);
    assert_eq!(after.experience, 30 * 7);
    assert!(g.army(monsters).is_none());
    assert_eq!(g.army(hero).unwrap().army.heroes().next().unwrap().experience, 30 * 7);
    // the winner stays where it fought; now the way is free, and it can step onto the lair
    assert_eq!(g.army(hero).unwrap().at, at(2, 6));
    let events = movement::move_army(&mut g, hero, &[at(2, 7)], &stats).unwrap();
    assert_eq!(events, [MoveEvent::Stepped { to: at(2, 7), cost: 100 }]);
}

/// A person orders one side and the computer plays the other, as on the battle screen.
#[test]
fn a_person_and_the_computer_take_turns() {
    let stats = stats();
    let (mut g, hero, monsters) =
        game(Army::of(&[Stack { creature: 1, count: 3 }]), Army::of(&[Stack { creature: 0, count: 20 }]));
    let mut battle = MapBattle::begin(&g, hero, monsters, &tables(&stats), &BARE, &mut GlobalRandom::new(5)).unwrap();
    let mut defended = 0;
    while let Some(unit) = battle.begin_turn().unwrap() {
        assert_eq!(battle.begin_turn().unwrap(), Some(unit), "asking again doesn't skip a turn");
        if battle.battle.unit(unit).unwrap().side == Side::Attacker {
            let options = options(&battle.battle).unwrap();
            let report = perform(&mut battle.battle, &options, Action::Defend).unwrap().report;
            assert_eq!(report, ActionReport::Defended);
            defended += 1;
        } else {
            assert!(battle.play_turn().unwrap().is_some());
        }
    }
    assert!(defended > 0);
    assert_eq!(battle.play_turn().unwrap(), None, "nothing happens after the end");
    assert_eq!(battle.finish(&mut g, &tables(&stats)).unwrap().winner, Some(monsters));
}

/// What the game does when a turn of the computer fails: that unit defends, the battle goes on.
#[test]
fn a_mistake_in_a_turn_does_not_end_the_battle() {
    let stats = stats();
    let (g, hero, monsters) = game(Army::of(&[Stack { creature: 0, count: 20 }]), Army::of(&[Stack { creature: 1, count: 30 }]));
    let mut battle = MapBattle::begin(&g, hero, monsters, &tables(&stats), &BARE, &mut GlobalRandom::new(5)).unwrap();
    // Before anybody's turn there is nobody to defend.
    assert_eq!(battle.defend_after("a mistake".into()).unwrap_err(), "a mistake");
    let unit = battle.begin_turn().unwrap().unwrap();
    let done = battle.defend_after("a mistake".into()).unwrap().unwrap();
    assert_eq!(done.report, ActionReport::Defended);
    assert_ne!(battle.begin_turn().unwrap(), Some(unit));
    play(&mut battle);
}

#[test]
fn a_hero_fights_alone() {
    let stats = stats();
    let (mut g, hero, monsters) = game(with_hero(&[]), Army::of(&[Stack { creature: 1, count: 1 }]));
    let mut battle = MapBattle::begin(&g, hero, monsters, &tables(&stats), &BARE, &mut GlobalRandom::new(5)).unwrap();
    play(&mut battle);
    assert_eq!(battle.battle.result().unwrap().winner, Some(Side::Attacker));
    battle.finish(&mut g, &tables(&stats)).unwrap();
    assert!(g.army(monsters).is_none());
}

#[test]
fn the_ground_comes_from_the_map() {
    let stats = stats();
    // (attacker's tile, defender's tile, the grounds of the field); the rest of the map is
    // grass. The details are in `battle_ground_vectors.rs`.
    for (a, d, grounds) in [(1, 5, vec![1, 5]), (6, 0, vec![1]), (3, 9, vec![1]), (0, 10, vec![1, 4])] {
        let one = || Army::of(&[Stack { creature: 0, count: 1 }]);
        let (mut g, hero, monsters) = game(one(), one());
        g.map.tile_mut(at(2, 2)).unwrap().terrain = a;
        g.map.tile_mut(at(2, 7)).unwrap().terrain = d;
        let battle = MapBattle::begin(&g, hero, monsters, &tables(&stats), &BARE, &mut GlobalRandom::new(5)).unwrap();
        let field = battle.battle.field();
        let mut found: Vec<u8> = (0..field.row_count() as i32)
            .flat_map(|x| {
                let (start, end) = field.row_bounds(x).unwrap();
                (start..end).map(move |y| (x, y))
            })
            .map(|(x, y)| field.cell(x, y).unwrap().surface.terrain & 0x1f)
            .collect();
        found.sort_unstable();
        found.dedup();
        assert_eq!(found, grounds, "{a} {d}");
    }
}

/// The numbers of one or more battles, the largest of each.
#[derive(Default)]
struct Longest {
    rounds: u32,
    battle: Duration,
    turn: Duration,
}

/// Every creature of the game in battles on fields with the game's scenery: the armies
/// find room, and every battle comes to an end. Skipped without the game.
#[test]
fn battles_with_the_games_creatures_and_scenery_end() {
    let dir = data_dir(None);
    if !dir.is_dir() {
        println!("skipped: no game data at {}", dir.display());
        return;
    }
    // Debug builds are many times slower: fewer battles there.
    let battles = if cfg!(debug_assertions) { 2 } else { 40 };
    // Each battle has its own seed, so it doesn't matter which thread plays it. Half of
    // the processors, to leave room for the other tests.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2));
    let next = AtomicUsize::new(0);
    let work = || {
        let res = Resources::open(&dir).unwrap();
        let mut longest = Longest::default();
        loop {
            let n = next.fetch_add(1, Ordering::Relaxed);
            if n >= battles {
                return longest;
            }
            play_game_battle(&res, n, &mut longest);
        }
    };
    let results: Vec<Longest> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        threads.into_iter().map(|t| t.join().expect("a battle failed, see above")).collect()
    });
    let rounds = results.iter().map(|l| l.rounds).max().unwrap();
    let battle = results.iter().map(|l| l.battle).max().unwrap();
    let turn = results.iter().map(|l| l.turn).max().unwrap();
    println!("{battles} battles: at most {rounds} rounds, {battle:?} a battle, {turn:?} a turn");
}

/// Battle number `n` of the test above.
fn play_game_battle(res: &Resources, n: usize, longest: &mut Longest) {
    let table = |name: &str| Table::read(&res.read(&format!("table.{name}.h4d")).unwrap(), name).unwrap();
    let stats = creatures::in_enum_order(&creatures::from_table(&table("creatures")).unwrap()).unwrap();
    let models = CombatHeaderTable::read(&res.read(CombatHeaderTable::RESOURCE).unwrap()).unwrap().entries;
    let weights = ObstacleWeights::from_table(&table("combat_obstacles"));
    let segments = |model: usize| {
        let data = res.read(&format!("combat_object.{}.h4d", models[model].name)).map_err(|e| e.to_string())?;
        PlacedObstacle::all_segments(&CombatObject::read(&data).map_err(|e| e.to_string())?)
    };
    let footprint = |name: &str| {
        let data = res.read(&format!("combat_actor.{name}.h4d")).map_err(|e| e.to_string())?;
        CombatActorModel::read(&data).map(|m| m.footprint_size()).map_err(|e| e.to_string())
    };
    let spells = SpellTable::from_table(&table("Spells")).unwrap();
    let files = BattleFiles {
        spells: Some(&spells),
        scenery: Some(SceneryFiles { models: &models, weights: &weights, segments: &segments }),
        footprint: &footprint,
        castle: None,
    };

    // Three neighbours of the list a side, so that together the battles have them all.
    let side = |from: usize| -> Vec<Stack> {
        let ids = (from..from + 3).map(|i| i % stats.len());
        ids.map(|creature| Stack { creature, count: (1000 / stats[creature].experience).max(1) }).collect()
    };
    let (mut g, a, d) = game(with_hero(&side(n * 3)), Army::of(&side(n * 7 + 30)));
    g.map.tile_mut(at(2, 7)).unwrap().terrain = (n % 8 + 1) as u8;
    let mut rng = GlobalRandom::new(n as u32 + 1);
    let started = Instant::now();
    let mut battle = MapBattle::begin(&g, a, d, &tables(&stats), &files, &mut rng).unwrap_or_else(|e| panic!("battle {n}: {e}"));
    while !battle.is_over() {
        let turn = Instant::now();
        battle.play_turn().unwrap_or_else(|e| panic!("battle {n}: {e}"));
        longest.turn = longest.turn.max(turn.elapsed());
    }
    longest.battle = longest.battle.max(started.elapsed());
    longest.rounds = longest.rounds.max(battle.battle.turns().round);
    battle.finish(&mut g, &tables(&stats)).unwrap();
}
