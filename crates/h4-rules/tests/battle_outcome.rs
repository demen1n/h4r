//! What a battle leaves behind on the map (`h4_rules::battle::outcome`). Runs without the
//! game: the creatures have made-up numbers under real ids, as abilities go by id.
use std::collections::BTreeMap;

use h4_rules::artifacts::ArtifactInfo;
use h4_rules::battle::outcome::{settle, Aftermath, BattleResult, Left};
use h4_rules::battle::rewards::{SKILL_NECROMANCY, SKILL_RESURRECTION};
use h4_rules::battle::{BattleState, Side};
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::exchange::Exchange;
use h4_rules::hero_stats::{hero_stats, ArtifactBonuses};
use h4_rules::random::GlobalRandom;
use h4_rules::tables::Tables;
use h4_rules::turns;
use h4_state::army::{Army, ArmyId, Hero, Slot, Stack, SLOTS};
use h4_state::map::{AdventureMap, Content, Door, MapObject, ObjectId};
use h4_state::{GameState, Player, Pos};

fn id(keyword: &str) -> usize {
    KEYWORDS.iter().position(|k| *k == keyword).unwrap()
}

/// Every creature is worth 20 experience, a ghost and a vampire more.
fn creatures() -> Vec<CreatureStats> {
    let worth = |keyword: &str| match keyword {
        "ghost" => 80,
        "vampire" => 200,
        _ => 20,
    };
    KEYWORDS
        .iter()
        .map(|k| CreatureStats {
            keyword: k.to_string(),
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
            weekly_growth: 10,
            alignment: 0,
            experience: worth(k),
        })
        .collect()
}

fn hero(level: u32, skills: &[(u8, u8)]) -> Slot {
    Slot::Hero(Hero { level, skills: BTreeMap::from_iter(skills.iter().copied()), ..Hero::new(0, true) })
}

fn stack(keyword: &str, count: i32) -> Slot {
    Slot::Creatures(Stack { creature: id(keyword), count })
}

fn army(slots: Vec<Slot>) -> Army {
    let mut army = Army::default();
    for (to, from) in army.slots.iter_mut().zip(slots) {
        *to = Some(from);
    }
    army
}

/// A game with a person's army and one of nobody.
fn game(ours: Vec<Slot>, theirs: Vec<Slot>) -> (GameState, ArmyId, ArmyId) {
    let player = Player { color: 0, team: 0, human: true, resources: [0; 7], gold_fraction: 0, alive: true };
    let mut state = GameState::new(AdventureMap::new(8, 1), vec![player]);
    let a = state.add_army(Some(0), Pos { level: 0, row: 1, col: 1 }, army(ours));
    let d = state.add_army(None, Pos { level: 0, row: 1, col: 2 }, army(theirs));
    (state, a, d)
}

/// Who is left, by slot: (count, wounds).
fn left(members: &[(i32, i32)]) -> [Option<Left>; SLOTS] {
    std::array::from_fn(|i| members.get(i).map(|&(count, wounds)| Left { count, wounds, spell_points: 0 }))
}

fn win(state: &mut GameState, a: ArmyId, d: ArmyId, ours: &[(i32, i32)], theirs: usize) -> Aftermath {
    let result = BattleResult { winner: Some(Side::Attacker), left: [left(ours), left(&vec![(0, 0); theirs])], escape: None };
    settle(state, a, d, &result, &tables()).unwrap()
}

fn hero_at(state: &GameState, id: ArmyId, slot: usize) -> &Hero {
    match &state.army(id).unwrap().army.slots[slot] {
        Some(Slot::Hero(h)) => h,
        other => panic!("no hero in slot {slot}: {other:?}"),
    }
}

#[test]
fn losses_are_written_back_and_the_dead_hero_stays() {
    let (mut state, a, d) = game(
        vec![stack("squire", 10), stack("pikeman", 5), hero(1, &[]), hero(3, &[])],
        vec![stack("orc", 40), hero(4, &[])],
    );
    let after = win(&mut state, a, d, &[(7, 4), (0, 0), (0, 0), (1, 30)], 2);
    assert_eq!(after.losses, [[3, 5, 1, 0, 0, 0, 0], [40, 1, 0, 0, 0, 0, 0]]);
    assert_eq!((after.winner, after.removed), (Some(a), vec![d]));
    assert!(state.army(d).is_none());
    assert_eq!(after.fallen_heroes.len(), 1);

    let slots = &state.army(a).unwrap().army.slots;
    assert_eq!(slots[0], Some(stack("squire", 7)));
    assert_eq!(slots[1], None);
    let dead = hero_at(&state, a, 2);
    assert!(dead.dead);
    assert_eq!((dead.wounds, dead.experience), (100, 0), "all its health, no experience");
    // 40 orcs of 20 and a hero of level 4; the living hero gets it all
    assert_eq!(after.experience, 40 * 20 + 500);
    let living = hero_at(&state, a, 3);
    assert_eq!((living.dead, living.wounds, living.experience), (false, 30, 1300));

    // The next day the living hero is well, the dead one isn't.
    let tables = tables();
    turns::end_turn(&mut state, &tables, &mut GlobalRandom::new(1));
    assert_eq!(hero_at(&state, a, 3).wounds, 0);
    assert_eq!((hero_at(&state, a, 2).dead, hero_at(&state, a, 2).wounds), (true, 100));
}

fn tables() -> Tables {
    // An artifact for every place, by number.
    let artifacts = (0..20).map(|slot| ArtifactInfo { level: 0, slot, allowed_by_default: true }).collect();
    Tables { creatures: creatures(), artifacts, ..Tables::default() }
}

/// The numbers are the exe's (`d010`): the points left are written back, dead or alive.
#[test]
fn spent_magic_is_spent_for_the_dead_too() {
    for (count, points) in [(1, 3), (0, 0), (0, 3), (0, 10)] {
        let mut mage = Hero::new(0, true);
        mage.spell_points = 10;
        let (mut state, a, d) = game(vec![Slot::Hero(mage), stack("squire", 10)], vec![stack("orc", 1)]);
        let mut left = [left(&[(count, 0), (10, 0)]), left(&[(0, 0)])];
        left[0][0] = Some(Left { count, wounds: 0, spell_points: points });
        settle(&mut state, a, d, &BattleResult { winner: Some(Side::Attacker), left, escape: None }, &tables()).unwrap();
        let mage = hero_at(&state, a, 0);
        assert_eq!((mage.dead, mage.spell_points), (count == 0, points));
    }
}

#[test]
fn the_first_living_hero_takes_the_things_of_the_beaten() {
    let mut rich = Hero::new(0, true);
    rich.equipped[1] = Some(1);
    rich.backpack = vec![17, 2];
    let theirs = vec![Slot::Hero(rich)];
    let mut dead = Hero::new(0, true);
    dead.dead = true;
    let (mut state, a, d) = game(vec![Slot::Hero(dead), hero(1, &[])], theirs);
    let left = Some(Left { count: 1, wounds: 0, spell_points: 0 });
    let mut result = BattleResult { winner: Some(Side::Attacker), left: [[None; SLOTS]; 2], escape: None };
    result.left[0][1] = left;
    result.left[1][0] = Some(Left { count: 0, wounds: 0, spell_points: 0 });
    let after = settle(&mut state, a, d, &result, &tables()).unwrap();
    assert_eq!(after.loot, [17, 2, 1]);
    let winner = hero_at(&state, a, 1);
    assert_eq!((winner.equipped[1], winner.equipped[2], winner.backpack.clone()), (Some(1), Some(2), vec![17]));
    let beaten = &after.fallen_heroes[0];
    assert!(beaten.backpack.is_empty() && beaten.equipped.iter().all(Option::is_none));
}

#[test]
fn experience_depends_on_difficulty_for_people_only() {
    for (difficulty, human, expected) in [(0, true, 3000), (1, true, 2000), (3, true, 1000), (4, true, 667), (4, false, 2000)] {
        let (mut state, a, d) = game(vec![hero(1, &[])], vec![stack("orc", 100)]);
        state.difficulty = difficulty;
        state.players[0].human = human;
        assert_eq!(win(&mut state, a, d, &[(1, 0)], 1).experience, expected, "{difficulty} {human}");
    }
}

#[test]
fn levels_go_up_and_the_health_share_stays() {
    let (mut state, a, d) = game(vec![hero(1, &[])], vec![stack("orc", 100)]);
    let after = win(&mut state, a, d, &[(1, 50)], 1);
    assert_eq!((after.heroes[0].level, after.heroes[0].levels_gained), (3, 2));
    let hero = hero_at(&state, a, 0);
    assert_eq!((hero.level, hero.experience, hero.skill_choices), (3, 2000, 2));
    // half its health before, half after
    let full = hero_stats(hero, &ArtifactBonuses::default()).unwrap().hit_points;
    assert_eq!((full, hero.wounds), (120, 60));
}

#[test]
fn resurrection_brings_back_the_living_only() {
    let (mut state, a, d) = game(
        vec![hero(1, &[(SKILL_RESURRECTION, 4)]), stack("squire", 10), stack("skeleton", 10), stack("pikeman", 10)],
        vec![stack("orc", 1)],
    );
    let after = win(&mut state, a, d, &[(1, 0), (4, 0), (4, 0), (0, 0)], 1);
    // half of the lost squires join the others, the pikemen find an empty slot
    assert_eq!(after.resurrected, [Stack { creature: id("squire"), count: 3 }, Stack { creature: id("pikeman"), count: 5 }]);
    let army = state.army(a).unwrap();
    assert_eq!(army.army.slots[1..4], [Some(stack("squire", 7)), Some(stack("skeleton", 4)), Some(stack("pikeman", 5))]);
    assert!(army.movement_left[3] > 0.);
    // the losses are still what the battle took
    assert_eq!(after.losses[0][..4], [0, 6, 6, 10]);
}

#[test]
fn necromancy_raises_the_killed() {
    let necromancer = || hero(1, &[(SKILL_NECROMANCY, 0)]);
    let (mut state, a, d) = game(vec![necromancer()], vec![stack("orc", 20)]);
    // a tenth of 400 experience: 40, which is two skeletons
    let after = win(&mut state, a, d, &[(1, 0)], 1);
    let two = Stack { creature: id("skeleton"), count: 2 };
    assert_eq!(after.raised, Some(two));
    assert_eq!(state.army(a).unwrap().army.slots[1], Some(Slot::Creatures(two)));

    // the undead don't rise again
    let (mut state, a, d) = game(vec![necromancer()], vec![stack("skeleton", 20)]);
    assert_eq!(win(&mut state, a, d, &[(1, 0)], 1).raised, None);

    // a dead necromancer raises nobody
    let (mut state, a, d) = game(vec![necromancer(), stack("squire", 1)], vec![stack("orc", 20)]);
    assert_eq!(win(&mut state, a, d, &[(0, 0), (1, 0)], 1).raised, None);
}

/// A necromancer with no room for a skeleton has killed 20 orcs.
fn full_necromancer() -> (GameState, ArmyId, ArmyId) {
    let mut full = vec![hero(1, &[(SKILL_NECROMANCY, 0)])];
    full.extend(["squire", "pikeman", "crossbowman", "monk", "crusader", "orc"].map(|k| stack(k, 1)));
    game(full, vec![stack("orc", 20)])
}

#[test]
fn the_raised_without_room_stand_beside_or_are_lost() {
    let two = Stack { creature: id("skeleton"), count: 2 };
    let everyone = [(1, 0); 7];

    let (mut state, a, d) = full_necromancer();
    let after = win(&mut state, a, d, &everyone, 1);
    assert_eq!((after.raised, after.homeless), (Some(two), None));
    let new = state.army(after.new_army.unwrap()).unwrap();
    assert_eq!((new.owner, new.army.slots[0].clone()), (Some(0), Some(Slot::Creatures(two))));
    assert!(new.movement_left[0] > 0.);

    // eight armies are as many as a player can have
    let (mut state, a, d) = full_necromancer();
    for col in 0..7 {
        state.add_army(Some(0), Pos { level: 0, row: 5, col }, army(vec![stack("orc", 1)]));
    }
    let after = win(&mut state, a, d, &everyone, 1);
    assert_eq!((after.raised, after.new_army, after.homeless), (Some(two), None, Some(two)));

    // the computer doesn't look for a place
    let (mut state, a, d) = full_necromancer();
    state.players[0].human = false;
    let after = win(&mut state, a, d, &everyone, 1);
    assert_eq!((after.new_army, after.homeless, state.armies.len()), (None, Some(two), 1));
}

#[test]
fn who_stays_with_a_necromancer_is_chosen_in_anybodys_turn() {
    let (mut state, a, d) = full_necromancer();
    // the army guards a mine whose door is at (3, 3), and it is the turn of somebody else
    let mine = state.add_object(MapObject {
        id: ObjectId(0),
        at: Pos { level: 0, row: 2, col: 3 },
        owner: Some(0),
        model: String::new(),
        type_name: String::new(),
        size: (1, 1),
        map_index: None,
        doors: vec![Door { outside: Pos { level: 0, row: 3, col: 3 }, inside: Pos { level: 0, row: 2, col: 3 } }],
        blocks: vec![Pos { level: 0, row: 2, col: 3 }],
        sworn: false,
        content: Content::Mine { material: 0 },
    });
    state.army_mut(a).unwrap().garrison_of = Some(mine);
    state.players.push(Player { color: 1, team: 1, ..state.players[0].clone() });
    state.current_player = 1;

    let after = win(&mut state, a, d, &[(1, 0); 7], 1);
    let new = after.new_army.unwrap();
    assert_eq!(state.army(new).unwrap().at, Pos { level: 0, row: 3, col: 3 });
    let mut exchange = Exchange::full_army(&mut state, a, Some(new), &[], &creatures()).unwrap();
    // the orc goes out instead of the skeletons, then everybody comes in who finds room
    exchange.move_member(&mut state, (0, 0), (1, 6), None).unwrap();
    assert_eq!(state.garrison(mine).unwrap().army.slots[6], Some(stack("skeleton", 2)));
    exchange.dismiss(&mut state, (1, 1)).unwrap();
    exchange.move_member(&mut state, (0, 0), (1, 1), None).unwrap();
    assert!(state.army(new).is_none());
    // whoever goes out again is still the army of the same player
    exchange.move_member(&mut state, (1, 1), (0, 0), None).unwrap();
    assert_eq!(exchange.army(&state, 0).unwrap().owner, Some(0));
}

#[test]
fn a_draw_removes_both_armies() {
    let (mut state, a, d) = game(vec![hero(1, &[])], vec![stack("orc", 20)]);
    let result = BattleResult { winner: None, left: [left(&[(0, 0)]), left(&[(0, 0)])], escape: None };
    let after = settle(&mut state, a, d, &result, &tables()).unwrap();
    assert_eq!((after.winner, after.experience, after.removed), (None, 0, vec![a, d]));
    assert!(state.armies.is_empty());
}

#[test]
fn a_result_that_does_not_fit_changes_nothing() {
    let (mut state, a, d) = game(vec![stack("squire", 3)], vec![stack("orc", 20)]);
    let before = state.clone();
    for ours in [&[(4, 0)][..], &[(3, 0), (1, 0)]] {
        let result = BattleResult { winner: Some(Side::Attacker), left: [left(ours), left(&[(0, 0)])], escape: None };
        assert!(settle(&mut state, a, d, &result, &tables()).is_err());
    }
    let result = BattleResult { winner: None, left: Default::default(), escape: None };
    assert!(settle(&mut state, a, a, &result, &tables()).is_err());
    assert_eq!(state, before);
}

/// From the map into the real battle state and back.
#[test]
fn a_battle_state_ends_with_a_result() {
    let mut wounded = Hero { wounds: 25, ..Hero::new(0, true) };
    wounded.name = "wounded".into();
    let dead = Hero { dead: true, wounds: 100, ..Hero::new(0, true) };
    let (mut state, a, d) = game(vec![Slot::Hero(wounded), Slot::Hero(dead)], vec![stack("orc", 2)]);
    let mut battle =
        BattleState::from_armies(state.army(a).unwrap(), state.army(d).unwrap(), &creatures(), BattlefieldGrid::standard(CellSurface::default()), 1)
            .unwrap();
    assert_eq!(battle.units().len(), 2, "the dead hero doesn't fight");
    assert_eq!(battle.units()[0].body.wounds, 25);
    assert_eq!(battle.result(), None);

    let orcs = battle.units()[1].id;
    battle.add_damage(orcs, 1000, false).unwrap();
    battle.apply_damage(orcs).unwrap();
    let result = battle.result().unwrap();
    assert_eq!(result.winner, Some(Side::Attacker));
    assert_eq!(result.left, [left(&[(1, 25)]), left(&[(0, 0)])]);
    let after = settle(&mut state, a, d, &result, &tables()).unwrap();
    assert_eq!(after.experience, 40);
    assert_eq!((hero_at(&state, a, 0).experience, hero_at(&state, a, 1).experience), (40, 0));
}
