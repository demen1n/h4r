//! Spells cast on the map (`decomp/map_magic.md`), on hand-made games; the last test takes the
//! numbers of the installed game.

use h4_formats::archive::{data_dir, Resources};
use h4_formats::table::Table;
use h4_rules::artifacts;
use h4_rules::bonuses;
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::hero_stats::skill;
use h4_rules::magic::SpellInfo;
use h4_rules::map_magic::{self, Asks, Done, Refusal, Target};
use h4_rules::movement::{self, army_move_cost};
use h4_rules::neutral_turn::NeutralTurn;
use h4_rules::random::GlobalRandom;
use h4_rules::spells::{SpellRecord, KEYWORDS as SPELLS};
use h4_rules::tables::Tables;
use h4_rules::turns::{begin_game, end_turn};
use h4_rules::vision;
use h4_state::army::{Army, ArmyId, Hero, Slot, Stack};
use h4_state::map::{AdventureMap, Content, Door, MapObject, ObjectId};
use h4_state::town::{BuildingSet, Town};
use h4_state::{GameState, Player, Pos};

const SWAMP: u8 = 3;
/// The skill of life magic, and the other four after it.
const LIFE: u8 = 4;
const ORDER: u8 = 5;
const DEATH: u8 = 6;
const NATURE: u8 = 8;
const HEALING: u8 = 22;

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

fn creature(keyword: &str) -> usize {
    KEYWORDS.iter().position(|k| *k == keyword).unwrap()
}

/// The ten spells with the numbers of the game's table, as far as they matter.
fn tables() -> Tables {
    let fixture = CreatureStats {
        keyword: "fixture".into(),
        name: String::new(),
        level: 1,
        hit_points: 10,
        damage_low: 1,
        damage_high: 2,
        attack: 10,
        defense: 10,
        speed: 5,
        movement: 5,
        shots: 0,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 0,
        alignment: 0,
        experience: 8,
    };
    let mut spells = vec![SpellInfo::default(); SPELLS.len()];
    // spell, school, level, cost, base, more per level
    for (spell, school, level, cost, base, increase) in [
        (map_magic::BIND_WOUND, 0, 1, 2, 30, 3),
        (map_magic::SUMMON_BOAT, 0, 1, 2, 0, 0),
        (map_magic::HEAL, 0, 2, 3, 50, 5),
        (map_magic::MASS_HEALING, 0, 3, 5, 25, 2),
        (map_magic::REGENERATION, 0, 3, 5, 20, 2),
        (map_magic::DIVINE_INTERVENTION, 0, 5, 12, 50, 5),
        (map_magic::TOWN_GATE, 1, 3, 5, 0, 0),
        (map_magic::VISIONS, 1, 1, 2, 0, 0),
        (map_magic::MIRE, 2, 2, 3, 0, 0),
        (map_magic::PATHFINDING, 4, 1, 2, 0, 0),
    ] {
        let record = SpellRecord { school: Some(school), level, cost, base, increase, per_level: 1, ..SpellRecord::default() };
        spells[usize::from(spell)] = SpellInfo { on_map: true, cost, school: Some(school.into()), level: level.into(), record, ..SpellInfo::default() };
    }
    Tables { creatures: vec![fixture; 74], creature_costs: vec![[10, 0, 0, 0, 0, 0, 0]; 74], spells, ..Tables::default() }
}

/// A hero of level 1 who knows all of them and is a grandmaster of four schools.
fn mage() -> Hero {
    let mut hero = Hero::new(0, true);
    hero.skills = [LIFE, ORDER, DEATH, NATURE].into_iter().map(|school| (school, 4)).collect();
    hero.spells = (0..=u8::MAX).filter(|&s| tables().spells.get(usize::from(s)).is_some_and(|i| i.on_map)).collect();
    hero.spell_points = 100;
    hero
}

fn soldiers(keyword: &str, count: i32) -> Slot {
    Slot::Creatures(Stack { creature: creature(keyword), count })
}

fn add(g: &mut GameState, owner: Option<u8>, at: Pos, members: Vec<Slot>) -> ArmyId {
    let mut army = Army::default();
    for (slot, member) in army.slots.iter_mut().zip(members) {
        *slot = Some(member);
    }
    let id = g.add_army(owner, at, army);
    movement::refresh_movement(g.army_mut(id).unwrap(), &tables().creatures);
    id
}

/// Two players, and an army of the first with these members at (10, 10).
fn game(members: Vec<Slot>) -> (GameState, ArmyId) {
    let player = |color| Player { color, team: color, human: true, resources: [1000; 7], gold_fraction: 0, alive: true };
    let mut g = GameState::new(AdventureMap::new(60, 1), vec![player(0), player(1)]);
    let id = add(&mut g, Some(0), at(10, 10), members);
    add(&mut g, Some(1), at(50, 50), vec![soldiers("squire", 5)]);
    begin_game(&mut g, &tables().creatures);
    (g, id)
}

fn can(g: &GameState, army: ArmyId, spell: u8) -> Result<Asks, Refusal> {
    map_magic::can_cast(g, army, 0, spell, &tables())
}

fn cast(g: &mut GameState, army: ArmyId, spell: u8, target: Target) -> Result<Done, Refusal> {
    map_magic::cast(g, (army, 0), spell, target, &tables(), &mut GlobalRandom::new(1))
}

fn hero(g: &mut GameState, army: ArmyId, slot: usize) -> &mut Hero {
    match g.army_mut(army).unwrap().army.slots[slot].as_mut() {
        Some(Slot::Hero(hero)) => hero,
        other => panic!("{other:?} in slot {slot}"),
    }
}

/// A town on one tile, entered from the tile below it.
fn town(g: &mut GameState, owner: u8, pos: Pos) -> ObjectId {
    let town = Town {
        town_type: 0,
        name: "Fixture".into(),
        built: BuildingSet(0),
        built_today: false,
        forbidden: BuildingSet(0),
        population: [0; 8],
        guild: Default::default(),
        days_to_hero: 0,
        days_to_vortex: 0,
    };
    let door = Door { outside: at(pos.row + 1, pos.col), inside: pos };
    g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: pos,
        size: (1, 1),
        owner: Some(owner),
        map_index: None,
        blocks: vec![pos],
        doors: vec![door],
        sworn: false,
        content: Content::Town(town),
    })
}

#[test]
fn who_can_cast_at_all() {
    let (mut g, army) = game(vec![Slot::Hero(mage()), soldiers("squire", 5)]);
    assert_eq!(can(&g, army, map_magic::VISIONS), Ok(Asks::Nothing));
    assert_eq!(map_magic::can_cast(&g, army, 1, map_magic::VISIONS, &tables()), Err(Refusal::NoHero));
    assert_eq!(can(&g, army, h4_rules::effects::effect::BLESS), Err(Refusal::NotOnTheMap));
    assert_eq!(can(&g, army, map_magic::SUMMON_BOAT), Err(Refusal::NoShips));
    hero(&mut g, army, 0).spell_points = 1;
    assert_eq!(can(&g, army, map_magic::VISIONS), Err(Refusal::NoPoints));
    hero(&mut g, army, 0).spell_points = 2;
    assert_eq!(can(&g, army, map_magic::VISIONS), Ok(Asks::Nothing));
    // visions is of level 1, the town gate of level 3
    hero(&mut g, army, 0).spell_points = 100;
    hero(&mut g, army, 0).skills.insert(ORDER, 1);
    assert_eq!(can(&g, army, map_magic::VISIONS), Ok(Asks::Nothing));
    assert_eq!(can(&g, army, map_magic::TOWN_GATE), Err(Refusal::Unknown));
    hero(&mut g, army, 0).spells.clear();
    assert_eq!(can(&g, army, map_magic::VISIONS), Err(Refusal::Unknown));
    hero(&mut g, army, 0).dead = true;
    assert_eq!(can(&g, army, map_magic::VISIONS), Err(Refusal::Dead));
}

#[test]
fn healing_takes_wounds_off_a_living_hero() {
    let wounded = |wounds, dead| Slot::Hero(Hero { wounds, dead, ..Hero::new(0, true) });
    let (mut g, army) = game(vec![Slot::Hero(mage()), wounded(40, false), wounded(80, true), wounded(70, false)]);
    assert_eq!(can(&g, army, map_magic::BIND_WOUND), Ok(Asks::Hero(vec![1, 3])));
    assert_eq!(cast(&mut g, army, map_magic::BIND_WOUND, Target::Hero(2)), Err(Refusal::BadTarget));
    assert_eq!(cast(&mut g, army, map_magic::BIND_WOUND, Target::Nothing), Err(Refusal::BadTarget));
    assert_eq!(hero(&mut g, army, 0).spell_points, 100, "nothing is paid for that");

    // (30 + 3 a level) without the skill of healing
    assert_eq!(cast(&mut g, army, map_magic::BIND_WOUND, Target::Hero(1)), Ok(Done::Healed(vec![(1, 33)])));
    // a fifth more for each step of the skill: 33 * 140 / 100
    hero(&mut g, army, 0).skills.insert(HEALING, 1);
    assert_eq!(cast(&mut g, army, map_magic::BIND_WOUND, Target::Hero(3)), Ok(Done::Healed(vec![(3, 46)])));
    assert_eq!(hero(&mut g, army, 0).spell_points, 96);
    // no more than there are
    assert_eq!(cast(&mut g, army, map_magic::HEAL, Target::Hero(1)), Ok(Done::Healed(vec![(1, 7)])));
    assert_eq!(cast(&mut g, army, map_magic::REGENERATION, Target::Hero(3)), Ok(Done::Healed(vec![(3, 24)])));
    assert_eq!(can(&g, army, map_magic::HEAL), Err(Refusal::NobodyWounded));
}

#[test]
fn mass_healing_is_for_all_living_heroes() {
    let wounded = |wounds, dead| Slot::Hero(Hero { wounds, dead, ..Hero::new(0, true) });
    let (mut g, army) = game(vec![Slot::Hero(mage()), wounded(20, false), wounded(80, true), wounded(70, false)]);
    assert_eq!(cast(&mut g, army, map_magic::MASS_HEALING, Target::Nothing), Ok(Done::Healed(vec![(1, 20), (3, 27)])));
    // on the map this one is no more than a strong healing: nobody comes back
    assert_eq!(cast(&mut g, army, map_magic::DIVINE_INTERVENTION, Target::Nothing), Ok(Done::Healed(vec![(3, 43)])));
    assert_eq!((hero(&mut g, army, 2).dead, hero(&mut g, army, 2).wounds), (true, 80));
    // the wounds of the dead still let it be cast, for nothing
    assert_eq!(cast(&mut g, army, map_magic::MASS_HEALING, Target::Nothing), Ok(Done::Healed(vec![])));
    assert_eq!(hero(&mut g, army, 0).spell_points, 100 - 5 - 12 - 5);
}

#[test]
fn artifacts_make_spells_cheaper_and_stronger() {
    let (mut g, army) = game(vec![Slot::Hero(mage()), Slot::Hero(Hero { wounds: 200, ..Hero::new(0, true) })]);
    let artifact = |name: &str| artifacts::KEYWORDS.iter().position(|k| *k == name).unwrap();
    // healing spells twice as strong: the flag comes from the table
    let mut tables = tables();
    tables.spells[usize::from(map_magic::HEAL)].record.flags |= h4_rules::effects::flag::HEALING;
    hero(&mut g, army, 0).equipped[0] = Some(artifact("caduceus"));
    // 1 point less for everything
    hero(&mut g, army, 0).equipped[1] = Some(artifact("mages_robe"));
    let done = map_magic::cast(&mut g, (army, 0), map_magic::HEAL, Target::Hero(1), &tables, &mut GlobalRandom::new(1));
    assert_eq!(done, Ok(Done::Healed(vec![(1, 110)])));
    assert_eq!(hero(&mut g, army, 0).spell_points, 98);
    // no spell is free
    hero(&mut g, army, 0).equipped[2] = Some(artifact("mages_staff"));
    assert_eq!(map_magic::cost(hero(&mut g, army, 0), map_magic::VISIONS, &tables), 1);
}

#[test]
fn pathfinding_lasts_until_the_turn_ends() {
    let (mut g, army) = game(vec![Slot::Hero(mage()), soldiers("squire", 5)]);
    let cost = |g: &GameState| army_move_cost(&g.army(army).unwrap().army, &tables().creatures, SWAMP);
    assert!(cost(&g) > 100);
    assert_eq!(cast(&mut g, army, map_magic::PATHFINDING, Target::Nothing), Ok(Done::LiesOn { army, slots: vec![0, 1] }));
    assert_eq!(cost(&g), 100);
    assert_eq!(can(&g, army, map_magic::PATHFINDING), Err(Refusal::EverybodyHasIt));
    // somebody who joins doesn't have it
    g.army_mut(army).unwrap().army.slots[2] = Some(soldiers("orc", 5));
    assert_eq!(can(&g, army, map_magic::PATHFINDING), Ok(Asks::Nothing));
    // a battle doesn't take it off
    bonuses::after_battle(&mut g.army_mut(army).unwrap().army);
    assert_eq!(cost(&g), 100);
    end_turn(&mut g, &tables(), &mut GlobalRandom::new(1));
    assert!(cost(&g) > 100);
}

#[test]
fn visions_shows_who_hides() {
    let (mut g, army) = game(vec![Slot::Hero(mage())]);
    let scouting = |g: &GameState| vision::army_scouting(&g.army(army).unwrap().army, &tables().creatures);
    let radius = |g: &GameState| vision::army_radius(&g.army(army).unwrap().army);
    let (before, sees) = (scouting(&g), radius(&g));
    assert!(before < 3);
    assert_eq!(cast(&mut g, army, map_magic::VISIONS, Target::Nothing), Ok(Done::LiesOn { army, slots: vec![0] }));
    assert_eq!((scouting(&g), radius(&g)), (3, sees));
    assert_eq!(g.sight[&0].scouting(at(10, 15)), Some(3), "the whole team sees by it at once");
    // a grandmaster of scouting sees better without it
    hero(&mut g, army, 0).skills.insert(skill::SCOUTING, 4);
    assert_eq!(scouting(&g), 4);
    hero(&mut g, army, 0).skills.remove(&skill::SCOUTING);
    end_turn(&mut g, &tables(), &mut GlobalRandom::new(1));
    assert_eq!(scouting(&g), before);
}

#[test]
fn mire_halves_the_next_day_of_an_enemy() {
    let (mut g, army) = game(vec![Slot::Hero(mage())]);
    let enemy = add(&mut g, Some(1), at(19, 22), vec![soldiers("squire", 5), soldiers("black dragon", 1)]);
    let far = add(&mut g, Some(1), at(19, 23), vec![soldiers("squire", 5)]);
    add(&mut g, Some(0), at(12, 12), vec![soldiers("squire", 5)]);
    // 9 and 12 tiles away are 15 together
    assert_eq!(can(&g, army, map_magic::MIRE), Ok(Asks::Army(vec![enemy])));
    assert_eq!(cast(&mut g, army, map_magic::MIRE, Target::Army(far)), Err(Refusal::BadTarget));
    let day = g.army(enemy).unwrap().movement_left;
    // the dragon resists all magic
    assert_eq!(cast(&mut g, army, map_magic::MIRE, Target::Army(enemy)), Ok(Done::LiesOn { army: enemy, slots: vec![0] }));
    assert_eq!(can(&g, army, map_magic::MIRE), Err(Refusal::NobodyNear));
    assert_eq!(g.army(enemy).unwrap().movement_left, day, "nothing happens before their turn");

    end_turn(&mut g, &tables(), &mut GlobalRandom::new(1));
    let now = g.army(enemy).unwrap();
    assert_eq!((now.movement_left[0], now.movement_left[1]), (day[0] / 2., day[1]));
    assert!(now.army.bonuses[0].spells.is_empty());
    // the day after that they are free again
    end_turn(&mut g, &tables(), &mut GlobalRandom::new(1));
    end_turn(&mut g, &tables(), &mut GlobalRandom::new(1));
    assert_eq!(g.army(enemy).unwrap().movement_left[0], day[0]);
}

#[test]
fn neutral_armies_sink_in_their_own_turn() {
    let (mut g, army) = game(vec![Slot::Hero(mage())]);
    let monsters = add(&mut g, None, at(10, 20), vec![soldiers("squire", 5)]);
    let day = g.army(monsters).unwrap().movement_left[0];
    cast(&mut g, army, map_magic::MIRE, Target::Army(monsters)).unwrap();
    g.guards_stay = true;
    let mut turn = NeutralTurn::begin(&g);
    let mut rng = GlobalRandom::new(1);
    while turn.next(&mut g, &tables(), &mut rng).is_some() {}
    let now = g.army(monsters).unwrap();
    assert!(now.army.bonuses[0].spells.is_empty() && now.movement_left[0] <= day / 2.);
}

#[test]
fn who_resists_mire_by_chance() {
    // dwarves resist half of all magic
    let mut sunk = 0;
    for seed in 0..200 {
        let (mut g, army) = game(vec![Slot::Hero(mage())]);
        let enemy = add(&mut g, None, at(10, 14), vec![soldiers("dwarf", 5)]);
        let done = map_magic::cast(&mut g, (army, 0), map_magic::MIRE, Target::Army(enemy), &tables(), &mut GlobalRandom::new(seed * 7919));
        let Ok(Done::LiesOn { slots, .. }) = done else { panic!("{done:?}") };
        sunk += slots.len();
        assert_eq!(hero(&mut g, army, 0).spell_points, 97, "paid in any case");
    }
    assert!((70..130).contains(&sunk), "{sunk} of 200");
}

#[test]
fn a_town_gate_leads_to_the_nearest_town_with_room() {
    let dead = Slot::Hero(Hero { dead: true, wounds: 5, ..Hero::new(0, true) });
    let (mut g, army) = game(vec![Slot::Hero(mage()), dead]);
    assert_eq!(can(&g, army, map_magic::TOWN_GATE), Err(Refusal::NoTown));
    town(&mut g, 1, at(12, 12));
    assert_eq!(can(&g, army, map_magic::TOWN_GATE), Err(Refusal::NoTown), "that one is the enemy's");
    let far = town(&mut g, 0, at(40, 40));
    let near = town(&mut g, 0, at(20, 10));
    let left = g.army(army).unwrap().movement_left;
    g.army_mut(army).unwrap().goal = Some(at(11, 11));

    // somebody stands before the nearest one
    let guest = add(&mut g, Some(0), at(21, 10), vec![soldiers("squire", 5)]);
    let gone = cast(&mut g.clone(), army, map_magic::TOWN_GATE, Target::Nothing);
    assert_eq!(gone, Ok(Done::Arrived { at: at(41, 40), town: far, gifts: vec![] }));
    g.remove_army(guest);
    // an enemy near by makes it dangerous, and the other town better
    let enemy = add(&mut g, None, at(23, 10), vec![soldiers("squire", 5)]);
    let gone = cast(&mut g.clone(), army, map_magic::TOWN_GATE, Target::Nothing);
    assert!(matches!(gone, Ok(Done::Arrived { town, .. }) if town == far), "{gone:?}");
    // but if there is no other town the army goes there all the same
    let mut only = g.clone();
    only.remove_object(far);
    let gone = cast(&mut only, army, map_magic::TOWN_GATE, Target::Nothing);
    assert!(matches!(gone, Ok(Done::Arrived { town, .. }) if town == near), "{gone:?}");
    g.remove_army(enemy);

    cast(&mut g, army, map_magic::TOWN_GATE, Target::Nothing).unwrap();
    assert_eq!(hero(&mut g, army, 0).spell_points, 95);
    let hero = hero(&mut g, army, 1);
    assert_eq!((hero.dead, hero.wounds), (false, 0), "the town heals");
    let here = g.army(army).unwrap();
    assert_eq!((here.at, here.goal, here.movement_left[0]), (at(21, 10), None, left[0]));
}

#[test]
fn a_garrison_leaves_through_the_gate() {
    let (mut g, army) = game(vec![Slot::Hero(mage())]);
    let home = town(&mut g, 0, at(30, 30));
    let here = g.army_mut(army).unwrap();
    (here.garrison_of, here.at) = (Some(home), at(30, 30));
    for i in 0..8 {
        add(&mut g, Some(0), at(5, 20 + 2 * i), vec![soldiers("squire", 5)]);
    }
    assert_eq!(can(&g, army, map_magic::TOWN_GATE), Err(Refusal::TooManyArmies));
    let last = g.armies.last().unwrap().id;
    g.remove_army(last);
    cast(&mut g, army, map_magic::TOWN_GATE, Target::Nothing).unwrap();
    assert_eq!((g.army(army).unwrap().garrison_of, g.army(army).unwrap().at), (None, at(31, 30)));
}

/// What the game's table calls adventure spells that heroes can learn is what we can cast.
#[test]
fn the_spells_of_the_installed_game() {
    let dir = data_dir(None);
    if !dir.is_dir() {
        println!("skipped: no game data at {}", dir.display());
        return;
    }
    let res = Resources::open(&dir).expect("open the game's archives");
    let read = |name: &str| {
        let name = format!("table.{name}");
        Table::read(&res.read(&format!("{name}.h4d")).map_err(|e| e.to_string())?, &name).map_err(|e| e.to_string())
    };
    let tables = Tables::load(read).expect("tables");
    let learnable = |s: &usize| tables.spells[*s].on_map && tables.spells[*s].teachable;
    let spells: Vec<u8> = (0..SPELLS.len()).filter(learnable).map(|s| s as u8).collect();
    use map_magic::*;
    let ours = [BIND_WOUND, DIVINE_INTERVENTION, HEAL, MASS_HEALING, MIRE, PATHFINDING, REGENERATION, SUMMON_BOAT, TOWN_GATE, VISIONS];
    assert_eq!(spells, ours);
    let (g, army) = game(vec![Slot::Hero(mage()), Slot::Hero(Hero { wounds: 10, ..Hero::new(0, true) })]);
    for spell in ours {
        let can = can_cast(&g, army, 0, spell, &tables);
        assert!(!matches!(can, Err(Refusal::NotOnTheMap | Refusal::Unknown | Refusal::NoPoints)), "{spell:#x}: {can:?}");
    }
    let healer = mage();
    let power = |spell| map_magic::power(&g, Some(0), &healer, spell, &tables);
    assert_eq!([power(BIND_WOUND), power(HEAL), power(MASS_HEALING), power(DIVINE_INTERVENTION)], [33, 55, 27, 55]);
}
