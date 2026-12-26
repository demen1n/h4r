//! A whole game on the installed map "Beyond the lake" without a window: two players take
//! turns by a simple plan until one of them has won. Skipped without the game.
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
use h4_rules::armies::{self, Place};
use h4_rules::battle::start::{BattleFiles, SceneryFiles};
use h4_rules::battlefield::PlacedObstacle;
use h4_rules::map_battle::MapBattle;
use h4_rules::movement::{self, MoveEvent};
use h4_rules::new_game::{self, Footprint, GameSetup};
use h4_rules::objects::{self, VisitEvent};
use h4_rules::obstacle_placement::ObstacleWeights;
use h4_rules::placement::{place_random_objects, Setup};
use h4_rules::random::GlobalRandom;
use h4_rules::save::SavedGame;
use h4_rules::skills;
use h4_rules::spells::SpellTable;
use h4_rules::standing;
use h4_rules::tables::Tables;
use h4_rules::teachers;
use h4_rules::{towns, turns};
use h4_state::army::{Army, ArmyId, Slot};
use h4_state::map::{Content, ObjectId};
use h4_state::{Color, GameState, Pos, Standing};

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
    /// Battles, buildings, hired creatures, visits that gave something, skills learnt.
    done: [u32; 5],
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
        let setup = GameSetup { difficulty: 1, humans: None };
        let mut state = new_game::from_map(map, &placements, &setup, &self.tables, &mut rng, footprint).unwrap();
        turns::begin_game(&mut state, &self.tables.creatures);
        Game { files: self, state, rng, done: [0; 5] }
    }
}

/// How strong an army is, for choosing whom to attack: the experience it is worth.
fn strength(army: &Army, tables: &Tables) -> i64 {
    let worth = |s: &Slot| match s {
        Slot::Creatures(c) => i64::from(c.count) * i64::from(tables.creatures[c.creature].experience),
        Slot::Hero(h) if h.dead => 0,
        Slot::Hero(h) => 100 * i64::from(h.level),
    };
    army.slots.iter().flatten().map(worth).sum()
}

impl Game<'_> {
    fn color(&self) -> Color {
        self.state.players[self.state.current_player].color
    }

    /// Fight it out, both sides played by the computer. Whether the attacker won.
    fn fight(&mut self, attacker: ArmyId, defender: ArmyId) -> bool {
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
        let files = BattleFiles { spells: Some(spells), scenery, footprint: &footprint };
        let mut battle = MapBattle::begin(&self.state, attacker, defender, &tables.creatures, &files, &mut self.rng).unwrap();
        while !battle.is_over() {
            battle.play_turn().unwrap();
        }
        self.done[0] += 1;
        battle.finish(&mut self.state, tables).unwrap().winner == Some(attacker)
    }

    /// Walk to a tile as far as it goes today, fight and visit on the way. Whether anything
    /// happened besides walking.
    fn go(&mut self, army: ArmyId, to: Pos) -> bool {
        let creatures = &self.files.tables.creatures;
        let Some(path) = movement::find_path(&self.state, army, to, creatures) else { return false };
        let events = movement::move_army(&mut self.state, army, &path, creatures).unwrap();
        match events.last() {
            Some(&MoveEvent::Attack { defender }) => {
                let inside = self.state.army(defender).unwrap().garrison_of;
                let won = self.fight(army, defender);
                if let Some(object) = inside.filter(|_| won) {
                    self.visit(army, object);
                }
            }
            Some(&MoveEvent::Entered { object }) => self.visit(army, object),
            _ => return false,
        }
        // the first skill offered is as good as any
        while let Some((army, slot)) = skills::next_choice(&mut self.state, &self.files.tables, &mut self.rng) {
            skills::choose(&mut self.state, army, slot, 0, &mut self.rng).unwrap();
            self.done[4] += 1;
        }
        standing::update(&mut self.state);
        true
    }

    fn visit(&mut self, army: ArmyId, object: ObjectId) {
        for event in objects::visit(&mut self.state, army, object, &self.files.tables, &mut self.rng) {
            let tables = &self.files.tables;
            match event {
                VisitEvent::ChestChoice { object, .. } => {
                    objects::open_chest(&mut self.state, army, object, false);
                }
                VisitEvent::AltarChoice { object } => {
                    let pupil = teachers::pupils(&self.state, army, object, tables)[0];
                    teachers::use_altar(&mut self.state, army, object, pupil, &mut self.rng).unwrap();
                    self.done[4] += 1;
                }
                VisitEvent::SchoolChoice { object } => {
                    for pupil in teachers::pupils(&self.state, army, object, tables) {
                        // without the gold they go on as they are
                        if teachers::attend_school(&mut self.state, army, object, pupil, tables, &mut self.rng).is_ok() {
                            self.done[4] += 1;
                        }
                    }
                }
                _ => {}
            }
            self.done[3] += 1;
        }
    }

    /// Build the first thing that can be built, and hire everybody.
    fn manage_towns(&mut self) {
        let color = Some(self.color());
        let is_own = |o: &&h4_state::map::MapObject| o.owner == color && matches!(o.content, Content::Town(_));
        for id in self.state.objects.iter().filter(is_own).map(|o| o.id).collect::<Vec<_>>() {
            let Some(Content::Town(town)) = self.state.object(id).map(|o| o.content.clone()) else { continue };
            for number in 0..43 {
                if towns::build(&mut self.state, id, number, &self.files.tables).is_ok() {
                    self.done[1] += 1;
                }
            }
            // the best creatures first
            for dwelling in (0..8).rev() {
                let Some(creature) = towns::resident(town.town_type, dwelling) else { continue };
                let funds = self.state.players[self.state.current_player].resources;
                let count = towns::affordable(&funds, &towns::hire_price(&self.state, id, creature, &self.files.tables), towns::available(&town, dwelling));
                if count > 0 && towns::hire(&mut self.state, id, dwelling, count, &self.files.tables).is_ok() {
                    self.done[2] += count as u32;
                }
            }
        }
    }

    /// Troops from the garrison join an army at the door, or march out if there is none.
    fn call_garrisons(&mut self) {
        let color = Some(self.color());
        for id in self.state.objects.iter().filter(|o| o.owner == color).map(|o| o.id).collect::<Vec<_>>() {
            let Some(garrison) = self.state.garrison(id).map(|g| g.id) else { continue };
            let doors = &self.state.object(id).unwrap().doors;
            let at_door = self.state.armies.iter().find(|a| {
                a.owner == color && a.garrison_of.is_none() && doors.iter().any(|d| d.outside == a.at)
            });
            match at_door.map(|a| a.id) {
                Some(army) => {
                    for slot in 0..7 {
                        // no room is no harm: they stay at home
                        let _ = armies::transfer(&mut self.state, garrison, slot, None, Place::Army(army));
                    }
                }
                None => {
                    let _ = armies::march_out(&mut self.state, id);
                }
            }
        }
    }

    /// Things an army of the current player would go for: (tile, how strong the guards are).
    fn targets(&self, army: ArmyId) -> Vec<(Pos, i64)> {
        let color = Some(self.color());
        let tables = &self.files.tables;
        let has_hero = self.state.army(army).is_some_and(|a| a.army.heroes().any(|h| !h.dead));
        let objects = self.state.objects.iter().filter(|o| !o.doors.is_empty() && o.owner != color);
        // what only heroes can take
        let objects = objects.filter(|o| {
            let for_heroes =
                matches!(o.content, Content::Artifact { .. } | Content::Weekly { .. } | Content::Gem(_) | Content::Wagon { .. });
            has_hero || !for_heroes
        });
        // places that teach stay there: only those that have something for this army
        let gold = self.state.player(self.color()).map_or(0, |p| p.resources[0]);
        let objects = objects.filter(|o| match o.content {
            Content::School { .. } if gold < teachers::SCHOOL_FEE => false,
            Content::Teacher { .. } | Content::Shrine { .. } | Content::School { .. } => {
                !teachers::pupils(&self.state, army, o.id, tables).is_empty()
            }
            // an emptied one has nobody to beat
            Content::Bank(_) => self.state.garrison(o.id).is_some(),
            _ => true,
        });
        let objects = objects.map(|o| (o.doors[0].inside, self.state.garrison(o.id).map_or(0, |g| strength(&g.army, tables))));
        let armies = self.state.armies.iter().filter(|a| a.owner != color && a.garrison_of.is_none());
        objects.chain(armies.map(|a| (a.at, strength(&a.army, tables)))).collect()
    }

    /// One player's turn: towns, then every army goes for the nearest thing it can beat.
    fn play_turn(&mut self) {
        self.manage_towns();
        self.call_garrisons();
        let color = Some(self.color());
        let armies: Vec<ArmyId> =
            self.state.armies.iter().filter(|a| a.owner == color && a.garrison_of.is_none()).map(|a| a.id).collect();
        for id in armies {
            // every visit takes something away or changes its owner, so this ends
            for _ in 0..30 {
                let Some(army) = self.state.army(id).filter(|_| !self.is_over()) else { break };
                let (at, own) = (army.at, strength(&army.army, &self.files.tables));
                let mut targets = self.targets(id);
                targets.retain(|&(to, guards)| to.level == at.level && guards * 3 < own * 2);
                targets.sort_by_key(|&(to, _)| (to.row - at.row).abs().max((to.col - at.col).abs()));
                // the nearest ones only: the paths behind water take long to refuse
                let creatures = &self.files.tables.creatures;
                let reachable = targets.into_iter().take(8).find(|&(to, _)| movement::find_path(&self.state, id, to, creatures).is_some());
                let Some((to, _)) = reachable else { break };
                if !self.go(id, to) {
                    break; // tired
                }
            }
        }
    }

    fn is_over(&self) -> bool {
        matches!(self.state.standing, Standing::Won { .. })
    }

    fn end_turn(&mut self) {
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
        game.play_to(4);
        let json = SavedGame::new("map".into(), game.state.clone(), &game.rng).to_json().unwrap();
        let saved = SavedGame::from_json(&json).unwrap();
        assert_eq!(saved.state, game.state);

        game.play_to(200);
        let Standing::Won { team } = game.state.standing else {
            panic!("seed {seed}: nobody has won by day {}: {:?}", game.state.day, game.state.standing);
        };
        let [battles, built, hired, visits, learnt] = game.done;
        println!("seed {seed}: team {team} wins on day {}: {battles} battles, {built} built, {hired} hired, {visits} visits, {learnt} skills", game.state.day);
        assert!(battles > 0 && built > 0 && hired > 0 && visits > 0);

        // the loaded game comes to the very same end
        let mut again = Game { files: &files, rng: saved.rng(), state: saved.state, done: [0; 5] };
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
