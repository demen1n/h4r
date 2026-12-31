//! What the zones of armies do to those who walk by (`decomp/monster_zones.md`), on small maps
//! made by hand. The shape of a zone is compared with the exe in `src/monster_zones.rs`.

use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::hero_stats::skill;
use h4_rules::movement::{self, target_meant, who_attacks, Distances, MoveEvent};
use h4_rules::vision;
use h4_rules::zone_attack;
use h4_state::army::{Army, ArmyId, Hero, Slot, Stack, SLOTS};
use h4_state::map::{terrain, AdventureMap, Content, Door, MapObject, ObjectId};
use h4_state::{Color, GameState, Player, Pos};

/// Every creature is of level 1: no scout at all.
fn creatures() -> Vec<CreatureStats> {
    let creature = CreatureStats {
        keyword: String::new(),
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
        experience: 10,
    };
    vec![creature; KEYWORDS.len()]
}

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

/// Players 0 and 1 are allies, 2 is alone. The map is 40 by 40 tiles of grass.
fn game() -> GameState {
    let player = |color, team| Player { color, team, human: true, resources: [0; 7], gold_fraction: 0, alive: true };
    GameState::new(AdventureMap::new(40, 1), vec![player(0, 0), player(1, 0), player(2, 1)])
}

fn stack(keyword: &str) -> Army {
    let creature = KEYWORDS.iter().position(|k| *k == keyword).unwrap();
    Army::of(&[Stack { creature, count: 10 }])
}

fn hero(skills: &[(u8, u8)]) -> Army {
    let mut army = Army::default();
    army.slots[0] = Some(Slot::Hero(Hero { skills: skills.iter().copied().collect(), ..Hero::new(0, true) }));
    army
}

fn put(g: &mut GameState, owner: Option<Color>, pos: Pos, army: Army) -> ArmyId {
    let id = g.add_army(owner, pos, army);
    g.army_mut(id).unwrap().movement_left = [2000.; SLOTS];
    id
}

/// A chest entered from the tile below it.
fn chest(g: &mut GameState, pos: Pos) -> ObjectId {
    g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: pos,
        size: (1, 1),
        owner: None,
        map_index: None,
        blocks: vec![pos],
        doors: vec![Door { outside: at(pos.row + 1, pos.col), inside: pos }],
        sworn: false,
        content: Content::Chest { gold: 1000 },
    })
}

fn row(row: i32, cols: impl Iterator<Item = i32>) -> Vec<Pos> {
    cols.map(|col| at(row, col)).collect()
}

fn walk(g: &mut GameState, id: ArmyId, path: &[Pos]) -> Vec<MoveEvent> {
    movement::move_army(g, id, path, &creatures()).unwrap()
}

/// Where the army stands now, and who attacks it there.
fn end(g: &GameState, id: ArmyId) -> (Pos, Option<ArmyId>) {
    (g.army(id).unwrap().at, who_attacks(g, id, &creatures()))
}

fn within(path: &[Pos], enemy: Pos) -> usize {
    path.iter().filter(|p| (p.row - enemy.row).abs() <= 2 && (p.col - enemy.col).abs() <= 2).count()
}

#[test]
fn ways_go_around_zones() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(20, 10), stack("orc"));
    put(&mut g, None, at(20, 20), stack("orc"));
    vision::refresh(&mut g, &creatures());
    let stats = creatures();
    let known = movement::find_known_path(&g, id, at(20, 28), &stats, &g.sight[&0]);
    assert!(known.is_none(), "too far away to be known");
    for path in [
        movement::find_path(&g, id, at(20, 28), &stats).unwrap(),
        movement::find_known_path(&g, id, at(17, 18), &stats, &g.sight[&0]).unwrap(),
    ] {
        assert_eq!(within(&path, at(20, 20)), 0, "{path:?}");
    }
    // distances are those of the paths
    let distances = Distances::from_army(&g, id, &stats).unwrap();
    let there = chest(&mut g, at(20, 28));
    let path = movement::find_path(&g, id, at(20, 28), &stats).unwrap();
    let mut from = at(20, 10);
    let mut cost = 0;
    for to in path {
        cost += if from.row != to.row && from.col != to.col { 150 } else { 100 };
        from = to;
    }
    assert_eq!(distances.to_object(&g, g.object(there).unwrap()), Some(cost));
}

#[test]
fn a_way_into_a_zone_ends_or_leads_to_the_enemy() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(20, 14), stack("orc"));
    let enemy = put(&mut g, None, at(20, 20), stack("orc"));
    let stats = creatures();
    // to the enemy itself: straight on, and the walker is the attacker
    let path = movement::find_path(&g, id, at(20, 20), &stats).unwrap();
    assert_eq!(path, row(20, 15..=20));
    let mut attack = g.clone();
    assert_eq!(walk(&mut attack, id, &path).last(), Some(&MoveEvent::Attack { defender: enemy }));
    // to a tile at the edge of the zone, where the enemy attacks
    let path = movement::find_path(&g, id, at(20, 18), &stats).unwrap();
    assert_eq!(walk(&mut g, id, &path).len(), 4);
    assert_eq!(end(&g, id), (at(20, 18), Some(enemy)));
}

#[test]
fn a_zone_stops_who_would_only_walk_through() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(18, 14), stack("orc"));
    let enemy = put(&mut g, None, at(20, 20), stack("orc"));
    // along the edge of the zone: one tile of it, not the next
    let events = walk(&mut g, id, &row(18, 15..=26));
    assert_eq!(events.last(), Some(&MoveEvent::Held { enemy, at: at(18, 19) }));
    assert_eq!(end(&g, id), (at(18, 18), Some(enemy)));
    // from there it may leave
    assert_eq!(walk(&mut g, id, &[at(18, 17)]).len(), 1);
    assert_eq!(end(&g, id), (at(18, 17), None));
}

/// A person's click finds no other way out of a zone than to the enemy; the computer, and a
/// walk ordered otherwise, may step back.
#[test]
fn a_persons_way_out_of_a_zone_is_the_enemy() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(20, 18), stack("orc"));
    let enemy = put(&mut g, None, at(20, 20), stack("orc"));
    vision::refresh(&mut g, &creatures());
    let stats = creatures();
    let known = |g: &GameState, to| movement::find_known_path(g, id, to, &stats, &g.sight[&0]);
    assert_eq!(known(&g, at(20, 15)), None);
    assert_eq!(known(&g, at(20, 20)), Some(row(20, 19..=20)));
    assert_eq!(movement::find_path(&g, id, at(20, 15), &stats), Some(row(20, (15..=17).rev())));
    g.remove_army(enemy);
    assert_eq!(known(&g, at(20, 15)), Some(row(20, (15..=17).rev())));
}

#[test]
fn what_an_enemy_guards_is_out_of_reach() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(20, 14), stack("orc"));
    let enemy = put(&mut g, None, at(20, 20), stack("orc"));
    let guarded = chest(&mut g, at(20, 22));
    let free = chest(&mut g, at(17, 20));
    let stats = creatures();
    assert_eq!(movement::find_path(&g, id, at(20, 22), &stats), None);
    let distances = Distances::from_army(&g, id, &stats).unwrap();
    assert_eq!(distances.to_object(&g, g.object(guarded).unwrap()), None);
    let (guard, _) = distances.guard_before(&g, g.object(guarded).unwrap()).unwrap();
    assert_eq!(guard, enemy);
    // this one stands outside the zone, but whoever opens it stands inside
    assert_eq!(distances.to_object(&g, g.object(free).unwrap()), None);
    assert_eq!(distances.to_army(&g, at(20, 20)), Some(600));
    g.remove_army(enemy);
    let path = movement::find_path(&g, id, at(20, 22), &stats).unwrap();
    assert_eq!(walk(&mut g, id, &path).last(), Some(&MoveEvent::Entered { object: guarded }));
}

/// The visit comes first, then the enemy.
#[test]
fn a_visit_at_the_edge_of_a_zone_is_made() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(21, 16), stack("orc"));
    let enemy = put(&mut g, None, at(19, 20), stack("orc"));
    // the chest is in the zone, the tile below it isn't
    let object = chest(&mut g, at(21, 18));
    let path = movement::find_path(&g, id, at(21, 18), &creatures()).unwrap();
    let before = movement::movement_left(g.army(id).unwrap(), &creatures());
    let events = walk(&mut g, id, &path);
    assert_eq!(events.last(), Some(&MoveEvent::Entered { object }));
    assert_eq!(end(&g, id), (at(22, 18), None));
    // the army stays outside, but pays for the step through the door
    let steps: i32 = events.iter().map(|e| if let MoveEvent::Stepped { cost, .. } = e { *cost } else { 0 }).sum();
    assert_eq!(movement::movement_left(g.army(id).unwrap(), &creatures()), before - steps - 100);
    // with the enemy a row nearer the tile below is in its zone, too
    g.army_mut(enemy).unwrap().at = at(20, 20);
    let events = walk(&mut g, id, &[at(21, 18)]);
    assert_eq!(events, [MoveEvent::Entered { object }]);
    assert_eq!(end(&g, id), (at(22, 18), Some(enemy)));
}

/// Whoever has beaten one enemy still stands in the zone of the next.
#[test]
fn a_winner_is_attacked_by_the_next_enemy() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(20, 16), stack("orc"));
    let first = put(&mut g, None, at(20, 18), stack("orc"));
    let second = put(&mut g, None, at(18, 17), stack("orc"));
    let events = walk(&mut g, id, &[at(20, 17), at(20, 18)]);
    assert_eq!(events.last(), Some(&MoveEvent::Attack { defender: first }));
    // the battle is won
    g.remove_army(first);
    assert_eq!(end(&g, id), (at(20, 17), Some(second)));
}

/// The enemy walks up to who has come near, for nothing, and after the battle back again.
#[test]
fn the_enemy_comes_and_goes_home() {
    let stats = creatures();
    let mut g = game();
    let id = put(&mut g, Some(0), at(20, 17), stack("orc"));
    let enemy = put(&mut g, Some(2), at(20, 20), stack("orc"));
    vision::refresh(&mut g, &stats);
    assert_eq!(zone_attack::come(&mut g, id, &stats), None, "too far away");
    walk(&mut g, id, &[at(20, 18)]);
    g.army_mut(enemy).unwrap().goal = Some(at(30, 30));
    let left = g.army(enemy).unwrap().movement_left;
    let assault = zone_attack::come(&mut g, id, &stats).unwrap();
    assert_eq!((assault.enemy, assault.home, &assault.way[..]), (enemy, at(20, 20), &[at(20, 19)][..]));
    let army = g.army(enemy).unwrap();
    assert_eq!((army.at, army.goal, army.movement_left), (at(20, 19), None, left));

    // it has fled to a town: nobody goes anywhere
    let mut fled = g.clone();
    fled.army_mut(enemy).unwrap().at = at(5, 5);
    assert!(zone_attack::go_home(&mut fled, &assault, &stats).is_empty());
    assert_eq!(fled.army(enemy).unwrap().at, at(5, 5));
    // it has lost
    let mut fallen = g.clone();
    fallen.remove_army(enemy);
    assert!(zone_attack::go_home(&mut fallen, &assault, &stats).is_empty());
    assert_eq!(fallen.army(id).unwrap().at, at(20, 18), "the winner stays, too");

    assert_eq!(zone_attack::go_home(&mut g, &assault, &stats), [at(20, 20)]);
    let army = g.army(enemy).unwrap();
    assert_eq!((army.at, army.movement_left), (at(20, 20), left));
}

#[test]
fn an_enemy_beside_its_prey_needs_not_walk() {
    let stats = creatures();
    let mut g = game();
    let id = put(&mut g, Some(0), at(20, 19), stack("orc"));
    let enemy = put(&mut g, None, at(20, 20), stack("orc"));
    let before = g.clone();
    let assault = zone_attack::come(&mut g, id, &stats).unwrap();
    assert_eq!((assault.enemy, assault.way.len()), (enemy, 0));
    assert!(zone_attack::go_home(&mut g, &assault, &stats).is_empty());
    assert_eq!(g, before);
}

#[test]
fn only_enemies_have_zones() {
    let attacked = |owner, walker_owner| {
        let mut g = game();
        let id = put(&mut g, walker_owner, at(20, 18), stack("orc"));
        let other = put(&mut g, owner, at(20, 20), stack("orc"));
        let attacker = who_attacks(&g, id, &creatures());
        assert!(attacker.is_none_or(|a| a == other));
        attacker.is_some()
    };
    assert!(attacked(None, Some(0)));
    assert!(attacked(Some(2), Some(0)));
    assert!(attacked(Some(0), None), "players' armies fall upon monsters, too");
    assert!(!attacked(Some(1), Some(0)), "an ally");
    assert!(!attacked(Some(0), Some(0)));
    assert!(!attacked(None, None));
}

#[test]
fn the_dead_and_garrisons_have_none() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(20, 18), stack("orc"));
    let mut dead = hero(&[]);
    if let Some(Slot::Hero(hero)) = &mut dead.slots[0] {
        hero.dead = true;
    }
    put(&mut g, Some(2), at(20, 20), dead);
    let mine = chest(&mut g, at(18, 18));
    g.object_mut(mine).unwrap().content = Content::Mine { material: 0 };
    g.add_garrison(mine, stack("orc"));
    assert_eq!(end(&g, id).1, None);
}

#[test]
fn trees_and_water_cut_a_zone_off() {
    for wall in ["trees", "water", "river"] {
        let mut g = game();
        let id = put(&mut g, Some(0), at(20, 18), stack("orc"));
        let enemy = put(&mut g, None, at(20, 20), stack("orc"));
        for row in 0..40 {
            let tile = g.map.tile_mut(at(row, 19)).unwrap();
            match wall {
                "trees" => tile.blocked = true,
                "water" => tile.terrain = terrain::WATER,
                _ => tile.terrain = terrain::RIVER,
            }
        }
        assert_eq!(end(&g, id).1, None, "{wall}");
        // with a gap the zone comes through
        let gap = g.map.tile_mut(at(20, 19)).unwrap();
        (gap.blocked, gap.terrain) = (false, 1);
        assert_eq!(end(&g, id).1, Some(enemy), "{wall}");
    }
}

/// An army in the fog that the walker would notice from near stops it before the zone.
#[test]
fn a_stranger_is_noticed_in_time() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(20, 5), stack("orc"));
    let enemy = put(&mut g, None, at(20, 20), stack("orc"));
    vision::refresh(&mut g, &creatures());
    for col in 0..40 {
        g.sight.get_mut(&0).unwrap().explore(at(20, col));
    }
    let path = movement::find_known_path(&g, id, at(20, 25), &creatures(), &g.sight[&0]).unwrap();
    assert_eq!(path, row(20, 6..=25), "it shows nothing of the one in the fog");
    let events = walk(&mut g, id, &path);
    assert_eq!(events.last(), Some(&MoveEvent::Noticed { enemy, at: at(20, 18) }));
    assert_eq!(end(&g, id), (at(20, 17), None));
}

/// Who hides better than the walker scouts: monsters always attack, a player's army lets one
/// pass who doesn't see it.
#[test]
fn those_who_hide() {
    let pass = |owner, hidden: Army, walker: Army| {
        let mut g = game();
        let id = put(&mut g, Some(0), at(18, 14), walker);
        let hidden = put(&mut g, owner, at(20, 20), hidden);
        vision::refresh(&mut g, &creatures());
        assert!(!vision::sees_army(&g, 0, g.army(hidden).unwrap()));
        walk(&mut g, id, &row(18, 15..=24));
        let (place, attacker) = end(&g, id);
        assert!(attacker.is_none_or(|a| a == hidden));
        (place, attacker.is_some())
    };
    // bandits hide at level 1, orcs here scout at -1
    assert_eq!(pass(None, stack("bandit"), stack("orc")), (at(18, 18), true));
    assert_eq!(pass(Some(2), hero(&[(skill::STEALTH, 2)]), stack("orc")), (at(18, 24), false));
    // Just a level better: the army stops where it notices the other one. By then it sees it.
    let nearly = pass(Some(2), hero(&[(skill::STEALTH, 1)]), hero(&[(skill::SCOUTING, 0)]));
    assert_eq!(nearly, (at(18, 18), true));
}

/// A walker who hides from the enemy isn't stopped.
#[test]
fn a_thief_walks_by() {
    let passes = |stealth| {
        let mut g = game();
        let id = put(&mut g, Some(0), at(18, 14), hero(&[(skill::STEALTH, stealth)]));
        put(&mut g, None, at(20, 20), stack("orc"));
        walk(&mut g, id, &row(18, 15..=24));
        g.army(id).unwrap().at == at(18, 24)
    };
    // the orcs scout at -1, and near by a level better
    assert!(!passes(0));
    assert!(passes(1));
}

#[test]
fn where_zones_meet_the_nearer_enemy_has_the_tile() {
    let mut g = game();
    let far = put(&mut g, None, at(20, 17), stack("orc"));
    let near = put(&mut g, None, at(20, 20), stack("orc"));
    let id = put(&mut g, Some(0), at(20, 19), stack("orc"));
    assert_eq!(end(&g, id).1, Some(near));
    g.army_mut(id).unwrap().at = at(20, 18);
    assert_eq!(end(&g, id).1, Some(far));
}

#[test]
fn a_click_beside_an_enemy_means_the_enemy() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(20, 14), stack("orc"));
    put(&mut g, None, at(20, 20), stack("orc"));
    put(&mut g, None, at(30, 20), stack("bandit"));
    vision::refresh(&mut g, &creatures());
    let meant = |to, sight| target_meant(&g, id, to, &creatures(), sight);
    assert_eq!(meant(at(19, 21), Some(&g.sight[&0])), at(20, 20));
    assert_eq!(meant(at(18, 20), Some(&g.sight[&0])), at(18, 20), "two tiles away is a place to go");
    assert_eq!(meant(at(29, 20), Some(&g.sight[&0])), at(29, 20), "nobody knows about the bandits");
    assert_eq!(meant(at(29, 20), None), at(30, 20));
}

/// The steps promised for today take the zones one knows about into account, and don't give
/// away the others.
#[test]
fn steps_today_know_what_the_team_knows() {
    let mut g = game();
    let id = put(&mut g, Some(0), at(18, 14), stack("orc"));
    let enemy = put(&mut g, None, at(20, 20), stack("orc"));
    vision::refresh(&mut g, &creatures());
    let path = row(18, 15..=24);
    let promised = |g: &GameState| movement::steps_today(g, id, &path, &creatures());
    let made = |mut g: GameState| {
        let events = walk(&mut g, id, &path);
        events.iter().filter(|e| matches!(e, MoveEvent::Stepped { .. })).count()
    };
    assert_eq!((promised(&g), made(g.clone())), (4, 4));
    // a way the search finds is never cut short by a zone
    let to_enemy = movement::find_known_path(&g, id, at(20, 20), &creatures(), &g.sight[&0]).unwrap();
    assert_eq!(movement::steps_today(&g, id, &to_enemy, &creatures()), to_enemy.len());
    // the same place held by bandits, who can't be seen from here
    g.army_mut(enemy).unwrap().army = stack("bandit");
    assert_eq!((promised(&g), made(g.clone())), (path.len(), 4));
}
