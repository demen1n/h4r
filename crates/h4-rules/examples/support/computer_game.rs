//! Whole games without a window: the computer ([`h4_rules::map_ai`]) plays for everybody.
//! Used by the test `whole_game` and by the example `ai_games`, which measures it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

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
use h4_rules::skills;
use h4_rules::spells::SpellTable;
use h4_rules::battle::siege::read_parts;
use h4_rules::standing;
use h4_rules::tables::Tables;
use h4_rules::turns;
use h4_rules::zone_attack;
use h4_state::army::ArmyId;
use h4_state::map::{Content, ObjectId};
use h4_state::{Color, GameState};

fn table(res: &Resources, name: &str) -> Table {
    Table::read(&res.read(&format!("table.{name}.h4d")).unwrap(), name).unwrap()
}

/// What the rules need of the game's files, read once.
pub struct Files {
    res: Resources,
    tables: Tables,
    models: Vec<CombatHeaderEntry>,
    weights: ObstacleWeights,
    spells: SpellTable,
}

/// What happened in a game so far.
#[derive(Default)]
pub struct Counts {
    pub battles: u32,
    pub built: u32,
    pub hired: u32,
    pub visits: u32,
    pub heroes: u32,
    /// How many times an army went through a passage.
    pub journeys: u32,
    /// How many times an enemy fell upon an army that came near.
    pub ambushes: u32,
    /// How many times a neutral army attacked in its own turn.
    pub assaults: u32,
    /// How many times a hero won creatures over before a battle.
    pub persuaded: u32,
    /// How many battles were for a castle.
    pub sieges: u32,
    /// How many battles were between two players.
    pub duels: u32,
    /// How many times a player took a town or a mine from another.
    pub towns_taken: u32,
    pub mines_taken: u32,
    /// For each turn of a player, how long the computer thought of it: without the battles.
    pub thinking: Vec<Duration>,
}

/// A game being played.
pub struct Game<'a> {
    files: &'a Files,
    pub state: GameState,
    pub rng: GlobalRandom,
    pub counts: Counts,
}

impl Files {
    /// The files of the installed game and its map of this name. `None` without the game.
    pub fn with_map(name: &str) -> Option<(Files, MapFile)> {
        let dir = data_dir(None);
        let path = dir.parent().map(|p| p.join(format!("maps/{name}.h4c"))).filter(|p| p.is_file());
        let Some(path) = path else {
            println!("skipped: no game data at {}", dir.display());
            return None;
        };
        let map = MapFile::read(&std::fs::read(path).unwrap(), name).unwrap();
        let res = Resources::open(&dir).unwrap();
        let files = Files {
            tables: Tables::load(|name| Ok(table(&res, name))).unwrap(),
            models: CombatHeaderTable::read(&res.read(CombatHeaderTable::RESOURCE).unwrap()).unwrap().entries,
            weights: ObstacleWeights::from_table(&table(&res, "combat_obstacles")),
            spells: SpellTable::from_table(&table(&res, "Spells")).unwrap(),
            res,
        };
        Some((files, map))
    }

    pub fn new_game(&self, map: &MapFile, seed: u32) -> Game<'_> {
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
        self.go_on(state, rng)
    }

    /// Go on with a game that was begun before.
    pub fn go_on(&self, state: GameState, rng: GlobalRandom) -> Game<'_> {
        Game { files: self, state, rng, counts: Counts::default() }
    }
}

/// Who owns what rivals take from each other: towns, then mines.
fn owners(state: &GameState) -> [Vec<(ObjectId, Color)>; 2] {
    let of = |wanted: fn(&Content) -> bool| {
        state.objects.iter().filter(|o| wanted(&o.content)).filter_map(|o| Some((o.id, o.owner?))).collect()
    };
    [of(|c| matches!(c, Content::Town(_))), of(|c| matches!(c, Content::Mine { .. }))]
}

impl Game<'_> {
    /// Fight it out, both sides played by the computer. Whether the attacker won.
    fn fight(&mut self, attacker: ArmyId, defender: ArmyId) -> bool {
        if let Some((_, joined)) = map_ai::persuade(&mut self.state, attacker, defender, &self.files.tables) {
            self.counts.persuaded += 1;
            if joined.nobody_left {
                return true;
            }
        }
        let owner = |id| self.state.army(id).and_then(|a| a.owner);
        self.counts.duels += u32::from(owner(attacker).is_some() && owner(defender).is_some());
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
        self.counts.sieges += u32::from(battle.battle.siege().is_some());
        self.counts.battles += 1;
        battle.finish(&mut self.state, tables).unwrap().winner == Some(attacker)
    }

    fn trace(&self) {
        let p = &self.state.players[self.state.current_player];
        println!("day {} color {} {:?}", self.state.day, p.color, p.resources);
        for o in self.state.objects.iter().filter(|o| o.owner == Some(p.color)) {
            if let Content::Town(t) = &o.content { let b: Vec<usize> = (0..60).filter(|&b| t.built.contains(b)).collect(); println!("   town {} type {} at {},{} built {:?} garrison {:.0}", o.id.0, t.town_type, o.at.row, o.at.col, b, self.state.garrison(o.id).map_or(0., |g| map_ai::strength(&g.army, &self.files.tables))); }
        }
        for a in self.state.armies.iter().filter(|a| a.owner.is_some() && a.garrison_of.is_none()) {
            println!("   {}army {} at {},{} strength {:.0} heroes {} stacks {}", if a.owner == Some(p.color) { "" } else { "ENEMY " }, a.id.0, a.at.row, a.at.col, map_ai::strength(&a.army, &self.files.tables), a.army.heroes().filter(|h| !h.dead).count(), a.army.stacks().count());
        }
    }

    /// One player's turn, as the computer player wants it.
    fn play_turn(&mut self) {
        let tables = &self.files.tables;
        let mut ai = MapAi::new();
        let mut thought = Duration::ZERO;
        if std::env::var("TRACE").is_ok() { self.trace(); }
        while !self.is_over() {
            let asked = Instant::now();
            let order = ai.next(&self.state, tables);
            thought += asked.elapsed();
            let Some(order) = order else { break };
            if std::env::var("TRACE").is_ok() { match &order { Order::Walk { army, path, .. } => println!("     walk {} -> {:?}", army.0, path.last().map(|p| (p.row, p.col))), Order::Join{..} => {}, o => println!("     {o:?}") } }
            let before = owners(&self.state);
            let sent = order.sends(&self.state);
            let events = ai.carry_out(&order, &mut self.state, tables, &mut self.rng);
            match order {
                Order::Build { .. } => self.counts.built += 1,
                Order::Hire { count, .. } | Order::HireOnMap { count, .. } => self.counts.hired += count as u32,
                Order::HireHero { .. } => self.counts.heroes += 1,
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
                Order::Join { .. } | Order::Enter { .. } | Order::MarchOut { .. } => {}
            }
            if sent.is_some_and(|army| self.is_attacked(army)) {
                self.counts.ambushes += 1;
            }
            // nobody is a person here: the heroes choose alone
            assert_eq!(skills::next_choice(&mut self.state, tables, &mut self.rng), None);
            standing::update(&mut self.state);
            let after = owners(&self.state);
            let taken = |kind: usize| {
                before[kind].iter().filter(|(id, was)| after[kind].iter().any(|(now, owner)| now == id && owner != was)).count()
            };
            self.counts.towns_taken += taken(0) as u32;
            self.counts.mines_taken += taken(1) as u32;
        }
        self.counts.thinking.push(thought);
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
        self.counts.visits += events.len() as u32;
        self.counts.journeys += events.iter().filter(|e| matches!(e, VisitEvent::Carried { .. })).count() as u32;
    }

    /// The visit of a neutral army.
    fn visit(&mut self, army: ArmyId, object: ObjectId) {
        self.counts.visits += map_ai::visit(&mut self.state, army, object, &self.files.tables, &mut self.rng).len() as u32;
    }

    /// The turn of the armies that belong to nobody.
    fn neutrals_move(&mut self) {
        let tables = &self.files.tables;
        let mut turn = NeutralTurn::begin(&self.state);
        while let Some(walk) = turn.next(&mut self.state, tables, &mut self.rng) {
            match walk.events.last() {
                Some(&MoveEvent::Attack { defender }) => {
                    let inside = self.state.army(defender).unwrap().garrison_of;
                    self.counts.assaults += 1;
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

    pub fn play_to(&mut self, day: u32) {
        while !self.is_over() && self.state.day < day {
            self.play_turn();
            if !self.is_over() {
                self.end_turn();
            }
        }
    }
}
