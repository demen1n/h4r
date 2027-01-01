//! A whole game on the installed map "Beyond the lake" without a window: the computer
//! ([`h4_rules::map_ai`]) plays for everybody until somebody has won. Skipped without the game.
//!
//! It checks that everything from the first day to the victory works together, and that a
//! game saved and loaded on the way goes on in the same way. It doesn't check that the game
//! is like the original's.

use std::collections::HashMap;

use h4_formats::adv_object::ObjectModel;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::combat_object::{CombatHeaderEntry, CombatHeaderTable, CombatObject};
use h4_formats::map::MapFile;
use h4_formats::table::Table;
use h4_rules::battle::start::{BattleFiles, SceneryFiles};
use h4_rules::battlefield::PlacedObstacle;
use h4_rules::map_ai::{self, MapAi, Order};
use h4_rules::map_battle::MapBattle;
use h4_rules::movement::MoveEvent;
use h4_rules::neutral_turn::NeutralTurn;
use h4_rules::new_game::{self, Footprint, GameSetup};
use h4_rules::objects::VisitEvent;
use h4_rules::obstacle_placement::ObstacleWeights;
use h4_rules::placement::{place_random_objects, Setup};
use h4_rules::random::GlobalRandom;
use h4_rules::save::SavedGame;
use h4_rules::skills;
use h4_rules::spells::SpellTable;
use h4_rules::battle::siege::read_parts;
use h4_rules::standing;
use h4_rules::tables::Tables;
use h4_rules::turns;
use h4_rules::zone_attack;
use h4_state::army::ArmyId;
use h4_state::map::ObjectId;
use h4_state::{GameState, Standing};

fn table(res: &Resources, name: &str) -> Table {
    Table::read(&res.read(&format!("table.{name}.h4d")).unwrap(), name).unwrap()
}

/// What the rules need of the game's files, read once.
struct Files {
    res: Resources,
    tables: Tables,
    models: Vec<CombatHeaderEntry>,
    weights: ObstacleWeights,
    spells: SpellTable,
}

/// A game being played.
struct Game<'a> {
    files: &'a Files,
    state: GameState,
    rng: GlobalRandom,
    /// Battles, buildings, hired creatures, what visits gave, hired heroes.
    done: [u32; 5],
    /// How many times an army went through a passage.
    journeys: u32,
    /// How many times an enemy fell upon an army that came near.
    ambushes: u32,
    /// How many times a neutral army attacked in its own turn.
    assaults: u32,
    /// How many times a hero won creatures over before a battle.
    persuaded: u32,
    /// How many battles were for a castle.
    sieges: u32,
}

impl Files {
    fn new_game(&self, map: &MapFile, seed: u32) -> Game<'_> {
        let mut rng = GlobalRandom::new(seed);
        let random = Setup::from_header(&map.header, 1);
        let placements = place_random_objects(map, &self.tables, &random, &mut rng);
        let mut models: HashMap<String, Option<Footprint>> = HashMap::new();
        let footprint = |model: &str| {
            let read = || ObjectModel::read(&self.res.read(&format!("adv_object.{model}.h4d")).ok()?).ok().map(|m| Footprint::of(&m));
            models.entry(model.to_string()).or_insert_with(read).clone()
        };
        let setup = GameSetup { difficulty: 1, humans: Some(&[]), guards_stay: false };
        let mut state = new_game::from_map(map, &placements, &setup, &self.tables, &mut rng, footprint).unwrap();
        turns::begin_game(&mut state, &self.tables.creatures);
        Game { files: self, state, rng, done: [0; 5], journeys: 0, ambushes: 0, assaults: 0, persuaded: 0, sieges: 0 }
    }
}

impl Game<'_> {
    /// Fight it out, both sides played by the computer. Whether the attacker won.
    fn fight(&mut self, attacker: ArmyId, defender: ArmyId) -> bool {
        if let Some((_, joined)) = map_ai::persuade(&mut self.state, attacker, defender, &self.files.tables) {
            self.persuaded += 1;
            if joined.nobody_left {
                return true;
            }
        }
        let Files { res, models, weights, spells, tables } = self.files;
        let segments = |model: usize| {
            let data = res.read(&format!("combat_object.{}.h4d", models[model].name)).map_err(|e| e.to_string())?;
            PlacedObstacle::all_segments(&CombatObject::read(&data).map_err(|e| e.to_string())?)
        };
        let footprint = |name: &str| {
            let data = res.read(&format!("combat_actor.{name}.h4d")).map_err(|e| e.to_string())?;
            CombatActorModel::read(&data).map(|m| m.footprint_size()).map_err(|e| e.to_string())
        };
        let scenery = Some(SceneryFiles { models, weights, segments: &segments });
        let castle = |name: &str| read_parts(name, &|resource| res.read(resource).map_err(|e| e.to_string()));
        let files = BattleFiles { spells: Some(spells), scenery, footprint: &footprint, castle: Some(&castle) };
        let mut battle = MapBattle::begin(&self.state, attacker, defender, tables, &files, &mut self.rng).unwrap();
        while !battle.is_over() {
            battle.play_turn().unwrap();
        }
        self.sieges += u32::from(battle.battle.siege().is_some());
        self.done[0] += 1;
        battle.finish(&mut self.state, tables).unwrap().winner == Some(attacker)
    }

    /// One player's turn, as the computer player wants it.
    fn play_turn(&mut self) {
        let tables = &self.files.tables;
        let mut ai = MapAi::new();
        while let Some(order) = ai.next(&self.state, tables).filter(|_| !self.is_over()) {
            let sent = order.sends(&self.state);
            let events = ai.carry_out(&order, &mut self.state, tables, &mut self.rng);
            match order {
                Order::Build { .. } => self.done[1] += 1,
                Order::Hire { count, .. } | Order::HireOnMap { count, .. } => self.done[2] += count as u32,
                Order::HireHero { .. } => self.done[4] += 1,
                Order::Walk { army, .. } => match events.last() {
                    Some(&MoveEvent::Attack { defender }) => {
                        let inside = self.state.army(defender).unwrap().garrison_of;
                        let won = self.fight(army, defender);
                        if let Some(object) = inside.filter(|_| won) {
                            self.ai_visits(&mut ai, army, object);
                        }
                    }
                    Some(&MoveEvent::Entered { object }) => self.ai_visits(&mut ai, army, object),
                    _ => {}
                },
                Order::Join { .. } | Order::MarchOut { .. } => {}
            }
            if sent.is_some_and(|army| self.is_attacked(army)) {
                self.ambushes += 1;
            }
            // nobody is a person here: the heroes choose alone
            assert_eq!(skills::next_choice(&mut self.state, tables, &mut self.rng), None);
            standing::update(&mut self.state);
        }
    }

    /// Whoever waits where an army has come to falls upon it, also after its own battle there.
    fn is_attacked(&mut self, army: ArmyId) -> bool {
        standing::update(&mut self.state);
        let creatures = &self.files.tables.creatures;
        if self.is_over() {
            return false;
        }
        let Some(assault) = zone_attack::come(&mut self.state, army, creatures) else { return false };
        self.fight(army, assault.enemy);
        zone_attack::go_home(&mut self.state, &assault, creatures);
        true
    }

    fn ai_visits(&mut self, ai: &mut MapAi, army: ArmyId, object: ObjectId) {
        let events = ai.visit(&mut self.state, army, object, &self.files.tables, &mut self.rng);
        self.done[3] += events.len() as u32;
        self.journeys += events.iter().filter(|e| matches!(e, VisitEvent::Carried { .. })).count() as u32;
    }

    /// The visit of a neutral army.
    fn visit(&mut self, army: ArmyId, object: ObjectId) {
        self.done[3] += map_ai::visit(&mut self.state, army, object, &self.files.tables, &mut self.rng).len() as u32;
    }

    /// The turn of the armies that belong to nobody.
    fn neutrals_move(&mut self) {
        let tables = &self.files.tables;
        let mut turn = NeutralTurn::begin(&self.state);
        while let Some(walk) = turn.next(&mut self.state, tables, &mut self.rng) {
            match walk.events.last() {
                Some(&MoveEvent::Attack { defender }) => {
                    let inside = self.state.army(defender).unwrap().garrison_of;
                    self.assaults += 1;
                    let won = self.fight(walk.army, defender);
                    if let Some(object) = inside.filter(|_| won) {
                        self.visit(walk.army, object);
                    }
                }
                Some(&MoveEvent::Entered { object }) => self.visit(walk.army, object),
                _ => {}
            }
            if !walk.events.is_empty() {
                self.is_attacked(walk.army);
            }
            assert_eq!(skills::next_choice(&mut self.state, tables, &mut self.rng), None);
            standing::update(&mut self.state);
        }
    }

    fn is_over(&self) -> bool {
        self.state.standing.is_over()
    }

    fn end_turn(&mut self) {
        if turns::is_last_of_day(&self.state) {
            self.neutrals_move();
        }
        turns::end_turn(&mut self.state, &self.files.tables, &mut self.rng);
    }

    fn play_to(&mut self, day: u32) {
        while !self.is_over() && self.state.day < day {
            self.play_turn();
            if !self.is_over() {
                self.end_turn();
            }
        }
    }
}

#[test]
fn beyond_the_lake_from_the_first_day_to_the_victory() {
    let dir = data_dir(None);
    let path = dir.parent().map(|p| p.join("maps/Beyond the lake.h4c")).filter(|p| p.is_file());
    let Some(path) = path else {
        println!("skipped: no game data at {}", dir.display());
        return;
    };
    let map = MapFile::read(&std::fs::read(path).unwrap(), "Beyond the lake").unwrap();
    let res = Resources::open(&dir).unwrap();
    let files = Files {
        tables: Tables::load(|name| Ok(table(&res, name))).unwrap(),
        models: CombatHeaderTable::read(&res.read(CombatHeaderTable::RESOURCE).unwrap()).unwrap().entries,
        weights: ObstacleWeights::from_table(&table(&res, "combat_obstacles")),
        spells: SpellTable::from_table(&table(&res, "Spells")).unwrap(),
        res,
    };
    // battles take long in debug builds
    let seeds = if cfg!(debug_assertions) { 1..=1 } else { 1..=3 };
    for seed in seeds {
        let mut game = files.new_game(&map, seed);
        // before anybody has won: the computer can lose its last army early
        game.play_to(3);
        let json = SavedGame::new("map".into(), game.state.clone(), &game.rng).to_json().unwrap();
        let saved = SavedGame::from_json(&json).unwrap();
        assert_eq!(saved.state, game.state);

        game.play_to(200);
        let Standing::Won { team } = game.state.standing else {
            panic!("seed {seed}: nobody has won by day {}: {:?}", game.state.day, game.state.standing);
        };
        let [battles, built, hired, visits, heroes] = game.done;
        println!("seed {seed}: team {team} wins on day {}: {battles} battles, {built} built, {hired} hired, {visits} visits, {heroes} heroes, {} journeys, {} attacked on the way, {} by neutral armies in their turn, creatures won over {} times, {} sieges", game.state.day, game.journeys, game.ambushes, game.assaults, game.persuaded, game.sieges);
        assert!(battles > 0 && hired > 0 && visits > 0);

        // the loaded game comes to the very same end
        let mut again = Game { files: &files, rng: saved.rng(), state: saved.state, done: [0; 5], journeys: 0, ambushes: 0, assaults: 0, persuaded: 0, sieges: 0 };
        again.play_to(200);
        assert!(again.state == game.state, "seed {seed}: the loaded game went another way");
    }
}

/// Files that aren't ours or are damaged are refused with a reason.
#[test]
fn bad_saves_are_refused() {
    let state = GameState::new(h4_state::map::AdventureMap::new(4, 1), Vec::new());
    let json = SavedGame::new("map".into(), state, &GlobalRandom::new(1)).to_json().unwrap();
    assert!(SavedGame::from_json(&json).is_ok());
    let refuse = |json: &str, reason: &str| {
        let error = SavedGame::from_json(json).unwrap_err();
        assert!(error.contains(reason), "{error}");
    };
    refuse("{}", "not a saved game");
    refuse(&json.replacen("h4r saved game", "something", 1), "not a saved game");
    refuse(&json.replacen(&format!("\"version\":{}", h4_state::VERSION), "\"version\":1", 1), "another version");
    refuse(&json[..json.len() - 5], "not a saved game");
    refuse(&json.replacen("\"size\":4", "\"size\":5", 1), "damaged");
    refuse(&json.replacen("\"day\":1", "\"day\":0", 1), "damaged");
}
