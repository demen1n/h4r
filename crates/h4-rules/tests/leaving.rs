//! Retreat and surrender: when an army may leave a battle, what it pays and where it goes
//! (`decomp/leaving.md`). The rules were read in the game's code; the numbers here are worked
//! out by hand from it.

use h4_rules::battle::outcome::{settle, BattleResult, Left};
use h4_rules::battle::start::BattleFiles;
use h4_rules::battle::Side;
use h4_rules::creatures::CreatureStats;
use h4_rules::hero_stats::skill::{CHARM, DIPLOMACY};
use h4_rules::leaving::{persuades, Escape, Leaving, Refuge, Refusal};
use h4_rules::map_battle::MapBattle;
use h4_rules::random::GlobalRandom;
use h4_rules::tables::Tables;
use h4_state::army::{Army, ArmyId, Hero, Slot, Stack, SLOTS};
use h4_state::map::{AdventureMap, Content, Door, MapObject, ObjectId};
use h4_state::town::{BuildingSet, Town, DWELLINGS};
use h4_state::{Color, GameState, Player, Pos};

const BARE: BattleFiles = BattleFiles { scenery: None, spells: None, footprint: &|_| Ok(4), castle: None };
const SHACKLES: usize = 169;

/// 0: a sturdy fighter for 100 gold, 1: a weak one for 10.
fn tables() -> Tables {
    let creature = |hp, skill| CreatureStats {
        keyword: "fixture".into(),
        name: String::new(),
        level: 1,
        hit_points: hp,
        damage_low: 5,
        damage_high: 8,
        attack: skill,
        defense: skill,
        speed: 5,
        movement: 20,
        shots: 0,
        spell_points: 0,
        spell_power: 0,
        weekly_growth: 10,
        alignment: 0,
        experience: hp,
    };
    let price = |gold| [gold, 0, 0, 0, 0, 0, 0];
    Tables { creatures: vec![creature(30, 12), creature(5, 3)], creature_costs: vec![price(100), price(10)], ..Tables::default() }
}

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

fn hero(level: u32, skills: &[(u8, u8)]) -> Slot {
    Slot::Hero(Hero { level, skills: skills.iter().copied().collect(), ..Hero::new(0, true) })
}

fn soldiers(creature: usize, count: i32) -> Slot {
    Slot::Creatures(Stack { creature, count })
}

fn army(members: Vec<Slot>) -> Army {
    let mut army = Army::default();
    for (slot, member) in army.slots.iter_mut().zip(members) {
        *slot = Some(member);
    }
    army
}

/// A map of 60 by 60 with two people, 0 and 1.
fn players() -> GameState {
    let player = |color| Player { color, team: color, human: true, resources: [5000; 7], gold_fraction: 0, alive: true };
    GameState::new(AdventureMap::new(60, 1), vec![player(0), player(1)])
}

fn put(g: &mut GameState, owner: Option<Color>, pos: Pos, content: Content) -> ObjectId {
    g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: pos,
        size: (1, 1),
        owner,
        map_index: None,
        blocks: vec![pos],
        doors: vec![Door { outside: at(pos.row + 1, pos.col), inside: pos }],
        sworn: false,
        content,
    })
}

fn town(name: &str) -> Content {
    Content::Town(Town {
        town_type: 0,
        name: name.into(),
        built: BuildingSet(0),
        built_today: false,
        forbidden: BuildingSet(0),
        population: [0; DWELLINGS],
        guild: Default::default(),
        days_to_hero: 0,
        days_to_vortex: 0,
    })
}

fn begin(g: &GameState, a: ArmyId, d: ArmyId) -> MapBattle {
    MapBattle::begin(g, a, d, &tables(), &BARE, &mut GlobalRandom::new(5)).unwrap()
}

/// Player 0 with these members attacks 30 strong ones of player 1, at (30, 30).
fn against_player(g: &mut GameState, members: Vec<Slot>) -> (ArmyId, ArmyId) {
    let a = g.add_army(Some(0), at(30, 29), army(members));
    let d = g.add_army(Some(1), at(30, 30), army(vec![soldiers(0, 30)]));
    (a, d)
}

#[test]
fn a_retreat_saves_only_the_heroes() {
    let mut g = players();
    let home = put(&mut g, Some(0), at(5, 5), town("Home"));
    let (a, d) = against_player(&mut g, vec![soldiers(1, 100), hero(3, &[]), hero(1, &[])]);
    let mut battle = begin(&g, a, d);
    // some blood first, then one hero is killed
    for _ in 0..4 {
        battle.play_turn().unwrap();
    }
    let fallen = battle.battle.units().iter().find(|u| u.side == Side::Attacker && u.slot == Some(2)).unwrap().id;
    battle.battle.kill(fallen, 1).unwrap();
    let left = battle.battle.left();
    let dead: i32 = 100 - left[0][0].unwrap().count;

    battle.leave(Side::Attacker, Leaving::Retreat).unwrap();
    assert!(battle.is_over());
    let after = battle.finish(&mut g, &tables()).unwrap();
    assert_eq!(after.winner, Some(d));
    assert!(after.removed.is_empty() && after.fallen_heroes.is_empty());
    // only for those it killed, not for the hero nor for those left behind; the winner has no
    // hero to learn from it
    assert_eq!(after.losses[0][0], dead);
    assert_eq!(after.losses[0][2], 0);
    let (id, escape) = after.escaped.unwrap();
    assert_eq!((id, escape.refuge.town, escape.price), (a, home, 0));

    let saved = g.army(a).unwrap();
    assert_eq!(saved.at, at(6, 5), "at the door of the town");
    assert!(g.sight[&0].visible(at(6, 5)), "and it looks around there");
    assert!(saved.army.slots[0].is_none(), "the creatures are lost");
    let heroes: Vec<&Hero> = saved.army.heroes().collect();
    assert_eq!(heroes.len(), 2);
    assert!(heroes.iter().all(|h| !h.dead && h.wounds == 0), "alive and well in the town");
    assert_eq!(g.player(0).unwrap().resources[0], 5000);
}

#[test]
fn a_surrender_saves_everybody_for_gold() {
    let mut g = players();
    put(&mut g, Some(0), at(5, 5), town("Home"));
    let (a, d) = against_player(&mut g, vec![soldiers(1, 100), hero(3, &[])]);
    let mut battle = begin(&g, a, d);
    // 100 * 10 for the creatures and (3 + 1) * 500 for the hero
    assert_eq!(battle.price(Side::Attacker), 3000);
    battle.leave(Side::Attacker, Leaving::Surrender).unwrap();
    battle.finish(&mut g, &tables()).unwrap();
    let saved = g.army(a).unwrap();
    assert_eq!(saved.army.slots[0], Some(soldiers(1, 100)));
    assert_eq!(saved.at, at(6, 5));
    assert_eq!([0, 1].map(|c| g.player(c).unwrap().resources[0]), [2000, 8000]);
}

#[test]
fn talkers_surrender_cheaper() {
    let price = |skills: &[(u8, u8)]| {
        let mut g = players();
        let (a, d) = against_player(&mut g, vec![soldiers(1, 100), hero(3, skills)]);
        begin(&g, a, d).price(Side::Attacker)
    };
    assert_eq!(price(&[(CHARM, 0)]), 2700);
    assert_eq!(price(&[(CHARM, 4)]), 1950);
    assert_eq!(price(&[(DIPLOMACY, 0)]), 2400);
    assert_eq!(price(&[(DIPLOMACY, 4)]), 1500);
    // the better of the two, not both
    assert_eq!(price(&[(CHARM, 4), (DIPLOMACY, 0)]), 1950);
}

#[test]
fn a_person_may_refuse_the_gold() {
    let offered = |skills: &[(u8, u8)]| {
        let mut g = players();
        put(&mut g, Some(0), at(5, 5), town("Home"));
        let (a, d) = against_player(&mut g, vec![soldiers(1, 10), hero(1, skills)]);
        let mut battle = begin(&g, a, d);
        battle.answers = [false, true];
        battle.leave(Side::Attacker, Leaving::Surrender).unwrap();
        battle
    };
    let mut battle = offered(&[]);
    assert_eq!(battle.offer(), Some(Side::Attacker));
    assert!(!battle.is_over());
    battle.answer(false);
    assert!(!battle.is_over() && battle.offer().is_none(), "a person refused fights on");
    battle.leave(Side::Attacker, Leaving::Surrender).unwrap();
    battle.answer(true);
    assert!(battle.is_over());
    // nobody of the enemy is a match for a diplomat
    let battle = offered(&[(DIPLOMACY, 0)]);
    assert!(persuades(&battle.battle, Side::Attacker));
    assert!(battle.is_over() && battle.offer().is_none());
}

#[test]
fn the_nearest_town_with_room() {
    let mut g = players();
    let refuge = |g: &GameState, a, d| begin(g, a, d).ways_out[0].retreat;
    let (a, d) = against_player(&mut g, vec![hero(1, &[])]);
    assert_eq!(refuge(&g, a, d), Err(Refusal::NoTown));
    put(&mut g, Some(1), at(30, 45), town("Foreign"));
    assert_eq!(refuge(&g, a, d), Err(Refusal::NoTown));
    // nine tiles away; ten would do
    put(&mut g, Some(0), at(30, 21), town("Near"));
    assert_eq!(refuge(&g, a, d), Err(Refusal::TownTooNear));
    let far = put(&mut g, Some(0), at(5, 5), town("Far"));
    assert_eq!(refuge(&g, a, d).unwrap().town, far);
    let better = put(&mut g, Some(0), at(30, 40), town("Better"));
    assert_eq!(refuge(&g, a, d).unwrap().town, better);
    // somebody stands at its only door
    g.add_army(Some(0), at(31, 40), army(vec![soldiers(1, 1)]));
    assert_eq!(refuge(&g, a, d).unwrap().town, far);
    g.add_army(Some(0), at(6, 5), army(vec![soldiers(1, 1)]));
    assert_eq!(refuge(&g, a, d), Err(Refusal::TownsBlocked));
}

/// The game's own reason for it, and it is told before the towns that are full (`3e4700`).
#[test]
fn no_refuge_beside_an_enemy() {
    let mut g = players();
    let refuge = |g: &GameState, a, d| begin(g, a, d).ways_out[0].retreat;
    let (a, d) = against_player(&mut g, vec![hero(1, &[])]);
    let home = put(&mut g, Some(0), at(5, 5), town("Home"));
    // two tiles from the only door
    let monster = g.add_army(None, at(8, 5), army(vec![soldiers(1, 1)]));
    assert_eq!(refuge(&g, a, d), Err(Refusal::TownsThreatened));
    let other = put(&mut g, Some(0), at(50, 50), town("Other"));
    assert_eq!(refuge(&g, a, d).unwrap().town, other);
    g.add_army(Some(0), at(51, 50), army(vec![soldiers(1, 1)]));
    assert_eq!(refuge(&g, a, d), Err(Refusal::TownsThreatened));
    g.army_mut(monster).unwrap().at = at(9, 5);
    assert_eq!(refuge(&g, a, d).unwrap().town, home);
}

#[test]
fn who_may_not_leave() {
    let ways = |g: &GameState, a, d, side: Side| {
        let battle = begin(g, a, d);
        [Leaving::Retreat, Leaving::Surrender].map(|how| battle.way_out(side, how).err())
    };
    let mut g = players();
    put(&mut g, Some(0), at(5, 5), town("Home"));
    let besieged = put(&mut g, Some(1), at(30, 31), town("Besieged"));
    put(&mut g, Some(1), at(50, 50), town("Other"));
    let a = g.add_army(Some(0), at(31, 31), army(vec![soldiers(1, 10)]));

    let monsters = g.add_army(None, at(31, 32), army(vec![soldiers(1, 10)]));
    assert_eq!(ways(&g, a, monsters, Side::Attacker), [Some(Refusal::NoHeroes), Some(Refusal::ToNeutral)]);
    assert_eq!(ways(&g, a, monsters, Side::Defender), [Some(Refusal::NoOwner); 2]);

    let defenders = g.add_garrison(besieged, army(vec![soldiers(1, 10), hero(1, &[])])).unwrap();
    assert_eq!(ways(&g, a, defenders, Side::Defender), [Some(Refusal::InTown), None]);

    let mine = put(&mut g, Some(1), at(20, 20), Content::Mine { material: 0 });
    let guards = g.add_garrison(mine, army(vec![soldiers(1, 10), hero(1, &[])])).unwrap();
    assert_eq!(ways(&g, a, guards, Side::Defender), [None, None]);
    g.object_mut(mine).unwrap().sworn = true;
    assert_eq!(ways(&g, a, guards, Side::Defender), [Some(Refusal::Sworn(mine)); 2]);
    assert_eq!(ways(&g, a, guards, Side::Attacker), [Some(Refusal::NoHeroes), None]);

    // the price is one of the start: 10 * 10
    g.player_mut(0).unwrap().resources[0] = 99;
    assert_eq!(ways(&g, a, guards, Side::Attacker)[1], Some(Refusal::TooExpensive { price: 100 }));
}

#[test]
fn shackles_hold_both_sides() {
    let mut g = players();
    put(&mut g, Some(0), at(5, 5), town("Home"));
    put(&mut g, Some(1), at(50, 50), town("Other"));
    let mut wearer = Hero { level: 1, ..Hero::new(0, true) };
    wearer.equipped[0] = Some(SHACKLES);
    let a = g.add_army(Some(0), at(30, 29), army(vec![soldiers(1, 5), Slot::Hero(wearer)]));
    let d = g.add_army(Some(1), at(30, 30), army(vec![soldiers(1, 5), hero(1, &[])]));
    let mut battle = begin(&g, a, d);
    let held = Refusal::Shackled { side: Side::Attacker, slot: 1, artifact: SHACKLES };
    for side in [Side::Attacker, Side::Defender] {
        assert_eq!(battle.leave(side, Leaving::Retreat), Err(held));
        assert_eq!(battle.leave(side, Leaving::Surrender), Err(held));
    }
    let wearer = battle.battle.units().iter().find(|u| u.side == Side::Attacker && u.slot == Some(1)).unwrap().id;
    battle.battle.kill(wearer, 1).unwrap();
    assert_eq!(battle.leave(Side::Defender, Leaving::Retreat), Ok(()));
}

/// The guards of a mine get away: it is empty, and its next garrison swears nothing.
#[test]
fn a_garrison_surrenders_its_mine() {
    let mut g = players();
    put(&mut g, Some(1), at(5, 5), town("Other"));
    let mine = put(&mut g, Some(1), at(30, 30), Content::Mine { material: 0 });
    let a = g.add_army(Some(0), at(31, 30), army(vec![soldiers(0, 10)]));
    let guards = g.add_garrison(mine, army(vec![soldiers(1, 10)])).unwrap();
    let mut battle = begin(&g, a, guards);
    battle.leave(Side::Defender, Leaving::Surrender).unwrap();
    battle.finish(&mut g, &tables()).unwrap();
    assert!(g.garrison(mine).is_none());
    let saved = g.army(guards).unwrap();
    assert_eq!((saved.garrison_of, saved.at), (None, at(6, 5)));
}

/// The computer's hero before a certain end leaves, if the difficulty lets it.
#[test]
fn the_computer_leaves_a_hopeless_battle() {
    let play = |difficulty, gold| {
        let mut g = players();
        g.difficulty = difficulty;
        let computer = g.player_mut(0).unwrap();
        (computer.human, computer.resources[0]) = (false, gold);
        put(&mut g, Some(0), at(5, 5), town("Home"));
        let (a, d) = against_player(&mut g, vec![soldiers(1, 5), hero(1, &[])]);
        let mut battle = begin(&g, a, d);
        while !battle.is_over() {
            battle.play_turn().unwrap();
        }
        battle.finish(&mut g, &tables()).unwrap().escaped.map(|(_, escape)| escape.how)
    };
    assert_eq!(play(0, 5000), None);
    assert_eq!(play(2, 5000), Some(Leaving::Surrender));
    assert_eq!(play(2, 0), Some(Leaving::Retreat));
}

/// Its creatures have fallen and only summoned ones still fight for it: when it surrenders then,
/// nobody comes to the town, and no empty army stands at its door.
#[test]
fn nobody_left_to_leave() {
    let mut g = players();
    let home = put(&mut g, Some(0), at(5, 5), town("Home"));
    let (a, d) = against_player(&mut g, vec![soldiers(1, 3)]);
    let left = |count| {
        let mut left = [None; SLOTS];
        left[0] = Some(Left { count, wounds: 0, spell_points: 0 });
        left
    };
    let escape = Escape { how: Leaving::Surrender, refuge: Refuge { town: home, at: at(6, 5) }, price: 100 };
    let result = BattleResult { winner: Some(Side::Defender), left: [left(0), left(30)], escape: Some(escape) };
    let after = settle(&mut g, a, d, &result, &tables()).unwrap();
    assert_eq!((after.removed, after.escaped), (vec![a], None));
    assert!(g.army(a).is_none());
    assert_eq!(g.players[0].resources, [5000; 7], "and nothing is paid for it");
}
