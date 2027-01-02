//! Battles for a castle: on a made-up one, to see every rule by itself, and on every castle of
//! the installed game, played to the end by the computer.
use h4_formats::archive::{data_dir, Resources};
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::combat_object::{CombatHeaderTable, CombatObject};
use h4_formats::table::Table;
use h4_rules::battle::action::{options, perform, Action, ActionReport};
use h4_rules::battle::ground::BattleGround;
use h4_rules::battle::siege::{castle_name, read_parts, Castle, CastlePart, GateLook};
use h4_rules::battle::start::{start, BattleFiles, SceneryFiles};
use h4_rules::battle::state::{BattleState, UnitId, UnitPosition};
use h4_rules::battle::Side;
use h4_rules::battlefield::{CellOccupant, CombatFootprint, PlacedObstacle};
use h4_rules::creatures::{self, CreatureStats};
use h4_rules::map_battle::MapBattle;
use h4_rules::obstacle_placement::ObstacleWeights;
use h4_rules::random::GlobalRandom;
use h4_rules::spells::SpellTable;
use h4_rules::tables::Tables;
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::map::{AdventureMap, Content, MapObject, ObjectId};
use h4_state::town::{BuildingSet, Town};
use h4_state::{GameState, Pos};

const WALL: u16 = 0x24;
const GATE: u16 = 0x22;
const TOWER: u16 = 0x23;
const CROSSBOWMAN: &str = "crossbowman";

fn number(keyword: &str) -> usize {
    creatures::KEYWORDS.iter().position(|k| *k == keyword).unwrap()
}

/// A wall two cells thick across the whole field, with a gate at (48, 46) as in the game.
fn castle(level: u8) -> Castle {
    let part = |kind: u16, y: i32, width: u8| CastlePart {
        model: if kind == GATE { "gate.intact" } else { "wall" }.into(),
        position: (48 * 16, y * 16),
        size: [2, width],
        height: 100,
        pieces: (0..i32::from(width) / 2)
            .map(|n| PlacedObstacle {
                at: (0, n * 2),
                footprint: CombatFootprint { size: 2 },
                occupant: CellOccupant {
                    id: 0,
                    skip_blocking: false,
                    blocks: true,
                    rough: false,
                    half_movement: false,
                    obstructs_shots: true,
                    obstacle_type: Some(kind),
                },
            })
            .collect(),
    };
    Castle { level, parts: vec![part(WALL, 0, 46), part(GATE, 46, 10), part(WALL, 56, 46)] }
}

fn creature(keyword: &str, hits: i32, damage: i32, speed: i32, shots: i32) -> CreatureStats {
    CreatureStats {
        keyword: keyword.into(),
        name: String::new(),
        level: 1,
        hit_points: hits,
        damage_low: damage,
        damage_high: damage,
        attack: 10,
        defense: 10,
        speed,
        movement: 24,
        shots,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 10,
        alignment: 0,
        experience: 10,
    }
}

/// Everybody the same, but the crossbowman shoots. Numbers are those of the game's enum, as
/// abilities go by them.
fn stats() -> Vec<CreatureStats> {
    let archer = number(CROSSBOWMAN);
    (0..creatures::KEYWORDS.len()).map(|n| creature("fixture", 10, 1, 5, if n == archer { 12 } else { 0 })).collect()
}

fn army(id: u32, stacks: &[Stack]) -> MapArmy {
    MapArmy {
        id: ArmyId(id),
        owner: Some(id as u8),
        at: Pos { level: 0, row: 0, col: 0 },
        army: Army::of(stacks),
        movement_left: [0.; SLOTS],
        growth_remainder: [0; SLOTS],
        garrison_of: None,
        goal: None, ship: None,
    }
}

fn siege(level: u8, attackers: &[Stack], defenders: &[Stack]) -> BattleState {
    begin(&castle(level), attackers, defenders)
}

fn begin(castle: &Castle, attackers: &[Stack], defenders: &[Stack]) -> BattleState {
    let files = BattleFiles { scenery: None, spells: None, footprint: &|_| Ok(4), castle: None };
    let mut ground = BattleGround::plain(1);
    let (a, d) = (army(0, attackers), army(1, defenders));
    start(&a, &d, &stats(), &mut ground, Some(castle), 1, &files).unwrap().0
}

fn squires(count: i32) -> Stack {
    Stack { creature: number("squire"), count }
}

fn first(battle: &BattleState, side: Side) -> UnitId {
    battle.units().iter().find(|u| u.side == side).unwrap().id
}

/// Everybody of the other side defends until it is this one's turn.
fn turn_of(battle: &mut BattleState, unit: UnitId) {
    while h4_rules::battle::action::next_turn(battle).unwrap() != Some(unit) {
        let now = options(battle).unwrap();
        perform(battle, &now, Action::Defend).unwrap();
    }
}

#[test]
fn shooters_stand_at_the_wall_and_others_behind_them() {
    let archers = Stack { creature: number(CROSSBOWMAN), count: 5 };
    let battle = siege(1, &[squires(5)], &[archers, squires(5), squires(5)]);
    let places: Vec<_> = battle.units().iter().map(|u| u.position.unwrap().at).collect();
    // The attacker stands as in the open field. Of a creature 4 cells wide the corner is one
    // cell before its place (43, 23) or (43, 31); the wall begins at row 48.
    assert_eq!(places[0], (75, 50));
    assert_eq!((places[1], places[2], places[3]), ((44, 22), (40, 30), (40, 39)));
}

#[test]
fn nobody_gets_in_until_the_gate_is_broken() {
    let mut battle = siege(3, &[squires(100)], &[squires(5)]);
    let (us, them) = (first(&battle, Side::Attacker), first(&battle, Side::Defender));
    let mut blows = 0;
    loop {
        turn_of(&mut battle, us);
        let now = options(&battle).unwrap();
        if now.gate.is_empty() {
            break;
        }
        assert!(now.strikes.is_empty(), "the wall is in the way");
        let place = now.gate.iter().min_by_key(|place| place.cost).unwrap().stand_at;
        match perform(&mut battle, &now, Action::StrikeGate { stand_at: place }).unwrap().report {
            ActionReport::Gate(report) => {
                // 100 damage, halved by the gate itself, which is a wall too; no more than 50.
                assert!(report.blows.iter().all(|blow| (1..=50).contains(&blow.damage)));
                blows += report.blows.len();
            }
            other => panic!("{other:?}"),
        }
        assert!(blows < 50, "it never breaks");
    }
    let gate = battle.siege().unwrap().gate.as_ref().unwrap();
    assert!(blows >= 3);
    assert_eq!((gate.look(), gate.lost), (GateLook::Destroyed, 150));
    assert!(options(&battle).unwrap().strikes.iter().any(|s| s.target == them));

    // The snapshot remembers it.
    let copy = BattleState::from_json(&battle.to_json().unwrap()).unwrap();
    assert_eq!(copy, battle);
}

#[test]
fn the_gate_opens_for_defenders_and_closes_behind_them() {
    let mut battle = siege(2, &[squires(5)], &[squires(5)]);
    let them = first(&battle, Side::Defender);
    // As far as it gets, until it is outside.
    let mut opened = 0;
    while battle.unit(them).unwrap().position.unwrap().at.0 < 56 {
        turn_of(&mut battle, them);
        let now = options(&battle).unwrap();
        assert!(now.gate.is_empty(), "it is its own gate");
        let to = now.place_covering((60, 50)).unwrap();
        match perform(&mut battle, &now, Action::MoveTo { at: to }).unwrap().report {
            ActionReport::Moved(walk) => opened += usize::from(walk.opened_gate),
            other => panic!("{other:?}"),
        }
        let inside = battle.unit(them).unwrap().position.unwrap().at.0;
        // Open only while somebody stands in it.
        assert!(battle.closed_gate().is_some() || (40..56).contains(&inside), "left open behind row {inside}");
        assert!(battle.turns().round < 20);
    }
    assert!(opened >= 1);
    assert!(battle.closed_gate().is_some());
    // And it is not let in again: outside it is like everybody else.
    turn_of(&mut battle, them);
    assert!(options(&battle).unwrap().gate.is_empty());
}

#[test]
fn a_tower_is_a_good_place_for_one_shooter() {
    let archers = Stack { creature: number(CROSSBOWMAN), count: 10 };
    let mut with_towers = castle(3);
    let mut tower = with_towers.parts[1].clone();
    (tower.model, tower.position, tower.size) = ("tower_archer".into(), (32 * 16, 34 * 16), [7, 7]);
    tower.pieces.truncate(1);
    tower.pieces[0].footprint.size = 7;
    (tower.pieces[0].occupant.blocks, tower.pieces[0].occupant.obstacle_type) = (false, Some(TOWER));
    with_towers.parts.push(tower);

    // The second defender of a castle starts where the tower is.
    let begin = |castle: &Castle| begin(castle, &[squires(50)], &[squires(5), archers]);
    let mut shots = Vec::new();
    for castle in [castle(3), with_towers] {
        let mut battle = begin(&castle);
        let (us, them) = (first(&battle, Side::Attacker), battle.units()[2].id);
        // in the middle of it: (7 - 4) / 2 cells from its corner
        assert_eq!(battle.tower_of(them).is_some(), castle.parts.len() > 3);
        if battle.tower_of(them).is_some() {
            assert_eq!(battle.unit(them).unwrap().position.unwrap().at, (33, 35));
        }
        turn_of(&mut battle, them);
        let now = options(&battle).unwrap();
        let shot = now.shots.iter().find(|shot| shot.target == us).unwrap();
        // From the tower neither the distance nor the wall matters.
        assert_eq!(shot.penalty, 1);
        match perform(&mut battle, &now, Action::Shoot { target: us }).unwrap().report {
            ActionReport::Shot(report) => shots.push(report.shots[0].strike.losses.damage),
            other => panic!("{other:?}"),
        }
        if battle.tower_of(them).is_none() {
            continue;
        }
        // Only one at a time.
        let other = battle.units()[1].id;
        turn_of(&mut battle, other);
        let now = options(&battle).unwrap();
        assert!(now.place_covering((35, 37)).is_none_or(|at| battle.tower_under(UnitPosition { at, size: 4 }).is_none()));
        perform(&mut battle, &now, Action::Defend).unwrap();
        // And out again, onto the ground.
        turn_of(&mut battle, them);
        let now = options(&battle).unwrap();
        let at = now.place_covering((30, 44)).unwrap();
        perform(&mut battle, &now, Action::MoveTo { at }).unwrap();
        assert!(battle.tower_of(them).is_none());
    }
    // The same dice, twice the attack.
    assert!(shots[1] > shots[0] * 3 / 2, "{shots:?}");
}

/// #457: the battle broke off when somebody died on the edge of a tower with somebody in it.
#[test]
fn a_defender_dies_on_the_edge_of_a_taken_tower() {
    let mut castle = castle(3);
    let mut tower = castle.parts[1].clone();
    (tower.model, tower.position, tower.size) = ("tower_archer".into(), (32 * 16, 57 * 16), [8, 8]);
    tower.pieces.truncate(1);
    tower.pieces[0].footprint.size = 8;
    (tower.pieces[0].occupant.blocks, tower.pieces[0].occupant.obstacle_type) = (false, Some(TOWER));
    castle.parts.push(tower);

    // All are 6 cells wide. The fifth defender steps back from the wall onto the edge of the
    // tower, and the sixth then starts in that tower.
    let files = BattleFiles { scenery: None, spells: None, footprint: &|_| Ok(6), castle: None };
    let (a, mut d) = (army(0, &[squires(5)]), army(1, &[squires(5); 6]));
    d.army.slots[..4].fill(None);
    let mut battle = start(&a, &d, &stats(), &mut BattleGround::plain(1), Some(&castle), 1, &files).unwrap().0;
    let (edge, inside) = (battle.units()[1].id, battle.units()[2].id);
    let place = |battle: &BattleState, id| battle.unit(id).unwrap().position.unwrap();
    let on_the_edge = place(&battle, edge);
    assert!(battle.tower_of(edge).is_none() && battle.tower_under(on_the_edge).is_some());
    assert!(battle.tower_of(inside).is_some());
    let shared = |battle: &BattleState| {
        let cells = CombatFootprint { size: on_the_edge.size }.cells();
        let here = |id: UnitId, x, y| battle.field().cell(x, y).unwrap().occupants.iter().any(|o| o.id == id.0);
        let cells = cells.map(|(x, y)| (x + on_the_edge.at.0, y + on_the_edge.at.1));
        cells.filter(|&(x, y)| here(edge, x, y) && here(inside, x, y)).count()
    };
    let before = shared(&battle);
    assert!(before > 0, "nobody is in anybody's way here");

    battle.kill(edge, 5).unwrap();
    // The body lies where it stood, and the one in the tower is still there.
    assert!(!battle.unit(edge).unwrap().alive());
    assert_eq!((place(&battle, edge), shared(&battle)), (on_the_edge, before));
    assert!(battle.tower_of(inside).is_some());
    assert_eq!(BattleState::from_json(&battle.to_json().unwrap()).unwrap(), battle);
}

fn garrisoned_town(town_type: usize, level: usize, garrison: Army, attackers: Army) -> (GameState, ArmyId, ArmyId) {
    // building numbers of the fort, the citadel and the castle
    let built: Vec<usize> = (3..3 + level).collect();
    let mut game = GameState::new(AdventureMap::new(12, 1), Vec::new());
    let at = |row, col| Pos { level: 0, row, col };
    let town = Town {
        name: String::new(),
        town_type,
        built: BuildingSet::of(&built),
        forbidden: BuildingSet::default(),
        built_today: false,
        days_to_hero: 0,
        days_to_vortex: 0,
        population: Default::default(),
        guild: Vec::new(),
    };
    let object = game.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: "town".into(),
        at: at(5, 5),
        size: (1, 1),
        owner: Some(1),
        map_index: None,
        blocks: vec![at(5, 5)],
        doors: Vec::new(),
        sworn: false,
        content: Content::Town(town),
    });
    let defender = game.add_garrison(object, garrison).unwrap();
    let attacker = game.add_army(Some(0), at(6, 5), attackers);
    (game, attacker, defender)
}

/// A battle that broke off: the champions stand on the edge of a tower with the crusaders in it,
/// and die there. Type and level of the town, attackers, garrison, seed.
fn battle_of_issue_457() -> (usize, usize, Army, Army, u32) {
    let army = |stacks: &[(&str, i32)]| {
        let stacks: Vec<_> = stacks.iter().map(|&(keyword, count)| Stack { creature: number(keyword), count }).collect();
        Army::of(&stacks)
    };
    let mut attackers = army(&[("archdevil", 6), ("venom spawn", 10), ("ogre mage", 2), ("crusader", 15), ("squire", 169)]);
    for (slot, level) in [(5, 17), (6, 12)] {
        attackers.slots[slot] = Some(Slot::Hero(Hero { level, ..Hero::new(1, true) }));
    }
    let garrison = [("venom spawn", 10), ("cerberus", 23), ("imp", 92), ("skeleton", 82), ("champion", 6), ("crusader", 24), ("crossbowman", 70)];
    (3, 3, attackers, army(&garrison), 46)
}

#[test]
fn every_castle_of_the_game_is_taken_or_held() {
    let Ok(res) = Resources::open(data_dir(None)) else {
        println!("no game data, skipped");
        return;
    };
    let read = |name: &str| res.read(name).map_err(|e| e.to_string());
    let table = |name: &str| Table::read(&read(&format!("table.{name}.h4d")).unwrap(), name).unwrap();
    let stats = creatures::in_enum_order(&creatures::from_table(&table("creatures")).unwrap()).unwrap();
    let models = CombatHeaderTable::read(&read(CombatHeaderTable::RESOURCE).unwrap()).unwrap().entries;
    let weights = ObstacleWeights::from_table(&table("combat_obstacles"));
    let spells = SpellTable::from_table(&table("Spells")).unwrap();
    let segments = |model: usize| {
        let data = read(&format!("combat_object.{}.h4d", models[model].name))?;
        PlacedObstacle::all_segments(&CombatObject::read(&data).map_err(|e| e.to_string())?)
    };
    let footprint = |name: &str| {
        let data = read(&format!("combat_actor.{name}.h4d"))?;
        CombatActorModel::read(&data).map(|m| m.footprint_size()).map_err(|e| e.to_string())
    };
    let castle = |name: &str| read_parts(name, &read);
    let files = BattleFiles {
        spells: Some(&spells),
        scenery: Some(SceneryFiles { models: &models, weights: &weights, segments: &segments }),
        footprint: &footprint,
        castle: Some(&castle),
    };
    let tables = Tables { creatures: stats.clone(), ..Tables::default() };
    let side = |from: usize, experience: i32| {
        let ids = (from..from + 4).map(|i| i % stats.len());
        let stacks: Vec<_> = ids.map(|creature| Stack { creature, count: (experience / stats[creature].experience).max(1) }).collect();
        Army::of(&stacks)
    };
    let mut battles: Vec<_> = (0..18)
        .map(|n| (n % 6, n / 6 % 3 + 1, side(n * 4, 1500), side(n * 7 + 30, 1000), n as u32 + 1))
        .collect();
    battles.push(battle_of_issue_457());
    let (mut taken, mut broken, mut longest, total) = (0, 0, 0, battles.len());
    for (n, (town_type, level, attackers, garrison, seed)) in battles.into_iter().enumerate() {
        let (g, attacker, defender) = garrisoned_town(town_type, level, garrison, attackers);
        let mut rng = GlobalRandom::new(seed);
        let mut battle = MapBattle::begin(&g, attacker, defender, &tables, &files, &mut rng).unwrap_or_else(|e| panic!("battle {n}: {e}"));
        assert_eq!(battle.battle.siege().map(|s| (usize::from(s.level), s.gate.is_some())), Some((level, true)));
        while !battle.is_over() {
            battle.play_turn().unwrap_or_else(|e| panic!("battle {n}, town {town_type}, level {level}: {e}"));
        }
        taken += usize::from(battle.result().unwrap().winner == Some(Side::Attacker));
        let gate = battle.battle.siege().unwrap().gate.as_ref().unwrap();
        broken += usize::from(gate.destroyed());
        longest = longest.max(battle.battle.turns().round);
    }
    println!("{taken} of {total} castles taken, {broken} gates broken, longest battle {longest} rounds");
    assert!(taken > 0 && taken < total && broken > 0);
}

#[test]
fn a_town_without_walls_has_no_castle() {
    let (g, ..) = garrisoned_town(0, 0, Army::of(&[squires(1)]), Army::of(&[squires(1)]));
    match &g.objects[0].content {
        Content::Town(town) => assert_eq!(castle_name(town), None),
        other => panic!("{other:?}"),
    }
}
