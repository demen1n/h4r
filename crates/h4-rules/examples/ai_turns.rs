//! How long the computer thinks in a battle, and a fingerprint of everything it decided.
//! A change meant only to be faster must leave the fingerprint as it was.
//!
//! usage: cargo run --release -p h4-rules --example ai_turns -- [battles]

use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::{Duration, Instant};

use h4_formats::archive::{data_dir, Resources};
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::combat_object::{CombatHeaderTable, CombatObject};
use h4_formats::table::Table;
use h4_rules::battle::action::{options, perform};
use h4_rules::battle::berserk;
use h4_rules::battle::start::{BattleFiles, SceneryFiles};
use h4_rules::battlefield::PlacedObstacle;
use h4_rules::combat_ai::decide_with;
use h4_rules::creatures;
use h4_rules::map_battle::MapBattle;
use h4_rules::obstacle_placement::ObstacleWeights;
use h4_rules::random::GlobalRandom;
use h4_rules::spells::SpellTable;
use h4_rules::tables::Tables;
use h4_state::army::{Army, Hero, Slot, Stack};
use h4_state::map::AdventureMap;
use h4_state::{GameState, Pos};

fn main() -> Result<(), String> {
    let battles: usize = std::env::args().nth(1).map_or(40, |n| n.parse().expect("a number of battles"));
    let res = Resources::open(data_dir(None)).map_err(|e| e.to_string())?;
    let read = |name: &str| res.read(name).map_err(|e| e.to_string());
    let table = |name: &str| Table::read(&read(&format!("table.{name}.h4d"))?, name).map_err(|e| e.to_string());

    let stats = creatures::in_enum_order(&creatures::from_table(&table("creatures")?)?)?;
    let tables = Tables { creatures: stats.clone(), ..Tables::default() };
    let models = CombatHeaderTable::read(&read(CombatHeaderTable::RESOURCE)?).map_err(|e| e.to_string())?.entries;
    let weights = ObstacleWeights::from_table(&table("combat_obstacles")?);
    let spells = SpellTable::from_table(&table("Spells")?)?;
    let segments = |model: usize| {
        let data = read(&format!("combat_object.{}.h4d", models[model].name))?;
        PlacedObstacle::all_segments(&CombatObject::read(&data).map_err(|e| e.to_string())?)
    };
    let footprint = |name: &str| {
        let data = read(&format!("combat_actor.{name}.h4d"))?;
        CombatActorModel::read(&data).map(|m| m.footprint_size()).map_err(|e| e.to_string())
    };
    let files = BattleFiles {
        spells: Some(&spells),
        scenery: Some(SceneryFiles { models: &models, weights: &weights, segments: &segments }),
        footprint: &footprint,
        castle: None,
    };

    let mut turns: Vec<Duration> = Vec::new();
    let mut fingerprint = DefaultHasher::new();
    for n in 0..battles {
        // Three neighbours of the creature list a side, so that together the battles have
        // them all, and a hero.
        let side = |from: usize| -> Vec<Stack> {
            let ids = (from..from + 3).map(|i| i % stats.len());
            ids.map(|creature| Stack { creature, count: (1000 / stats[creature].experience).max(1) }).collect()
        };
        let mut ours = Army::of(&side(n * 3));
        ours.slots[6] = Some(Slot::Hero(Hero { level: 1, ..Hero::new(0, true) }));
        let mut game = GameState::new(AdventureMap::new(12, 1), Vec::new());
        let (from, to) = (Pos { level: 0, row: 2, col: 2 }, Pos { level: 0, row: 2, col: 7 });
        let attacker = game.add_army(Some(0), from, ours);
        let defender = game.add_army(None, to, Army::of(&side(n * 7 + 30)));
        game.map.tile_mut(to).expect("the tile is on the map").terrain = (n % 8 + 1) as u8;

        let mut rng = GlobalRandom::new(n as u32 + 1);
        let mut battle = MapBattle::begin(&game, attacker, defender, &tables, &files, &mut rng)?;
        while battle.begin_turn()?.is_some() {
            // The same steps as `MapBattle::play_turn`, to see the decision.
            let started = Instant::now();
            let options = options(&battle.battle)?;
            if let Some(report) = berserk::take_turn(&mut battle.battle, &options)? {
                turns.push(started.elapsed());
                format!("{report:?}").hash(&mut fingerprint);
                continue;
            }
            let decision = decide_with(&battle.battle, &options)?;
            let report = perform(&mut battle.battle, &options, decision.action.clone())?;
            turns.push(started.elapsed());
            format!("{decision:?} {report:?}").hash(&mut fingerprint);
        }
        battle.battle.to_json()?.hash(&mut fingerprint);
    }

    turns.sort();
    let at = |percent: usize| turns[(turns.len() - 1) * percent / 100];
    println!("{} turns of {battles} battles", turns.len());
    println!("median {:?}, 90% {:?}, 99% {:?}, longest {:?}", at(50), at(90), at(99), at(100));
    println!("fingerprint {:016x}", fingerprint.finish());
    Ok(())
}
