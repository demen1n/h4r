//! What armies that belong to nobody do in their turn (`decomp/neutral_turn.md`), on small maps
//! made by hand. Directions are compared with the exe in `src/neutral_turn.rs`.

use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::movement::{refresh_movement, MoveEvent};
use h4_rules::neutral_turn::{value, NeutralTurn, NeutralWalk};
use h4_rules::objects::{self, VisitEvent};
use h4_rules::random::GlobalRandom;
use h4_rules::tables::Tables;
use h4_rules::turns;
use h4_state::army::{Army, ArmyId, Errand, Hero, Patrol, Slot, Stack, SLOTS};
use h4_state::map::{AdventureMap, Content, Door, MapObject, ObjectId};
use h4_state::{Color, GameState, Player, Pos};

/// Every creature is worth 10 and walks 20 steps over grass a day, so it looks 10 steps far.
fn tables() -> Tables {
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
    Tables { creatures: vec![creature; KEYWORDS.len()], ..Tables::default() }
}

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

/// Two players on 40 by 40 tiles of grass.
fn game() -> GameState {
    let player = |color| Player { color, team: color, human: true, resources: [0; 7], gold_fraction: 0, alive: true };
    GameState::new(AdventureMap::new(40, 1), vec![player(0), player(1)])
}

fn many(keyword: &str, count: i32) -> Army {
    let creature = KEYWORDS.iter().position(|k| *k == keyword).unwrap();
    Army::of(&[Stack { creature, count }])
}

fn put(g: &mut GameState, owner: Option<Color>, pos: Pos, army: Army) -> ArmyId {
    let id = g.add_army(owner, pos, army);
    refresh_movement(g.army_mut(id).unwrap(), &tables().creatures);
    id
}

/// Ten neutral squires at (20, 20) that do this.
fn neutral(g: &mut GameState, errand: Errand) -> ArmyId {
    let id = put(g, None, at(20, 20), many("squire", 10));
    g.patrols.insert(id, Patrol { errand, ..Patrol::at(at(20, 20)) });
    id
}

/// All walks of the turn. Battles aren't fought: everybody survives.
fn play(g: &mut GameState, rng: &mut GlobalRandom) -> Vec<NeutralWalk> {
    let mut turn = NeutralTurn::begin(g);
    let tables = tables();
    std::iter::from_fn(|| turn.next(g, &tables, rng)).collect()
}

/// Whom the neutral armies attack, in order.
fn attacked(walks: &[NeutralWalk]) -> Vec<ArmyId> {
    let last = walks.iter().filter_map(|w| w.events.last());
    last.filter_map(|e| if let MoveEvent::Attack { defender } = e { Some(*defender) } else { None }).collect()
}

/// Whom a guard attacks if a player's army stands there.
fn guard_attacks(pos: Pos, army: Army, change: impl Fn(&mut GameState, ArmyId)) -> bool {
    let mut g = game();
    let guard = neutral(&mut g, Errand::Guard);
    let other = put(&mut g, Some(0), pos, army);
    change(&mut g, guard);
    let mut rng = GlobalRandom::new(1);
    let walks = play(&mut g, &mut rng);
    assert_eq!(rng.state, 1, "guards roll no dice");
    assert_eq!(g.army(guard).unwrap().at, at(20, 20), "it goes back");
    let attacked = attacked(&walks);
    assert!(attacked.is_empty() || attacked == [other]);
    !attacked.is_empty()
}

#[test]
fn a_guard_attacks_who_is_near_and_goes_back() {
    let few = || many("squire", 5);
    let nothing = |_: &mut GameState, _| {};
    assert!(guard_attacks(at(20, 21), few(), nothing));
    assert!(guard_attacks(at(24, 24), few(), nothing));
    // a fifth step is too far
    assert!(!guard_attacks(at(20, 25), few(), nothing));
    // it goes on only from where half of its movement brings it: 100 of 200 is one step,
    // and the attack is the next
    let tired = |movement| move |g: &mut GameState, id| g.army_mut(id).unwrap().movement_left = [movement; SLOTS];
    assert!(guard_attacks(at(20, 22), few(), tired(200.)));
    assert!(!guard_attacks(at(20, 23), few(), tired(200.)));
    // chosen when the game starts
    assert!(!guard_attacks(at(20, 21), few(), |g, _| g.guards_stay = true));
}

#[test]
fn only_those_less_than_twice_as_strong() {
    let nothing = |_: &mut GameState, _| {};
    assert!(guard_attacks(at(20, 22), many("squire", 19), nothing));
    assert!(!guard_attacks(at(20, 22), many("squire", 20), nothing));
}

#[test]
fn who_hides_is_left_alone() {
    let nothing = |_: &mut GameState, _| {};
    assert!(!guard_attacks(at(20, 21), many("bandit", 5), nothing));
}

#[test]
fn of_several_the_farthest_is_attacked() {
    let mut g = game();
    neutral(&mut g, Errand::Guard);
    let far = put(&mut g, Some(0), at(20, 23), many("squire", 5));
    put(&mut g, Some(1), at(20, 18), many("squire", 5));
    put(&mut g, None, at(18, 20), many("squire", 5));
    assert_eq!(attacked(&play(&mut g, &mut GlobalRandom::new(1)))[0], far);
}

#[test]
fn the_way_home_is_told_too() {
    let mut g = game();
    let guard = neutral(&mut g, Errand::Guard);
    put(&mut g, Some(0), at(20, 23), many("squire", 5));
    let walks = play(&mut g, &mut GlobalRandom::new(1));
    let steps = |walk: &NeutralWalk| walk.events.iter().filter(|e| matches!(e, MoveEvent::Stepped { .. })).count();
    assert_eq!(walks.iter().map(|w| (w.army, steps(w))).collect::<Vec<_>>(), [(guard, 2), (guard, 2)]);
}

/// A mine of player 0 entered from the tile below it.
fn mine(g: &mut GameState, pos: Pos) -> ObjectId {
    g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: pos,
        size: (1, 1),
        owner: Some(0),
        map_index: None,
        blocks: vec![pos],
        doors: vec![Door { outside: at(pos.row + 1, pos.col), inside: pos }],
        sworn: false,
        content: Content::Mine { material: 0 },
    })
}

#[test]
fn only_a_hero_leads_them_into_buildings() {
    let mut g = game();
    let guard = neutral(&mut g, Errand::Guard);
    let mine = mine(&mut g, at(18, 20));
    let mut rng = GlobalRandom::new(1);
    assert_eq!(play(&mut g, &mut rng), []);

    g.army_mut(guard).unwrap().army.slots[1] = Some(Slot::Hero(Hero::new(0, true)));
    refresh_movement(g.army_mut(guard).unwrap(), &tables().creatures);
    let walks = play(&mut g, &mut rng);
    assert_eq!(walks[0].events.last(), Some(&MoveEvent::Entered { object: mine }));
    // the mine belongs to nobody then
    let events = objects::visit(&mut g, guard, mine, &tables(), &mut rng);
    assert_eq!(events, [VisitEvent::Captured { object: mine, from: Some(0) }]);
    assert_eq!(g.object(mine).unwrap().owner, None);
    // and nobody's things are left in peace
    assert_eq!(play(&mut g, &mut rng), []);

    // a garrison too strong for them
    g.object_mut(mine).unwrap().owner = Some(0);
    g.add_garrison(mine, many("squire", 1000));
    assert_eq!(play(&mut g, &mut rng), []);
}

#[test]
fn a_wanderer_attacks_the_nearest() {
    let mut g = game();
    let radius = Some(5);
    neutral(&mut g, Errand::Wander { radius });
    put(&mut g, Some(0), at(20, 24), many("squire", 5));
    let near = put(&mut g, Some(1), at(20, 17), many("squire", 5));
    // guards stay, wanderers don't
    g.guards_stay = true;
    for seed in 0..20 {
        let mut now = g.clone();
        assert_eq!(attacked(&play(&mut now, &mut GlobalRandom::new(seed))), [near]);
    }
    // outside of its circle nobody is attacked
    g.remove_army(near);
    g.armies.iter_mut().for_each(|a| if a.owner == Some(0) { a.at = at(24, 24) });
    for seed in 0..20 {
        assert_eq!(attacked(&play(&mut g.clone(), &mut GlobalRandom::new(seed))), []);
    }
}

#[test]
fn wanderers_stroll_but_not_too_far() {
    let mut g = game();
    let id = neutral(&mut g, Errand::Wander { radius: Some(3) });
    let mut rng = GlobalRandom::new(7);
    let (mut walked, mut stayed) = (0, 0);
    for _ in 0..200 {
        let before = g.army(id).unwrap().at;
        play(&mut g, &mut rng);
        refresh_movement(g.army_mut(id).unwrap(), &tables().creatures);
        let now = g.army(id).unwrap().at;
        assert!((now.row - 20).pow(2) + (now.col - 20).pow(2) <= 9, "{now:?}");
        if now == before { stayed += 1 } else { walked += 1 }
    }
    assert!(walked > 100 && stayed > 30, "{walked} walks, {stayed} days of rest");
}

#[test]
fn without_a_limit_a_wanderer_goes_on_in_its_direction() {
    let mut g = game();
    let id = neutral(&mut g, Errand::Wander { radius: None });
    let mut kept = 0;
    let mut walked = 0;
    for seed in 0..200 {
        let mut now = g.clone();
        now.patrols.get_mut(&id).unwrap().heading = Some(2); // to greater columns
        play(&mut now, &mut GlobalRandom::new(seed));
        let to = now.army(id).unwrap().at;
        if to != at(20, 20) {
            walked += 1;
            kept += usize::from(to.col > 20);
        }
        assert!((to.row - 20).pow(2) + (to.col - 20).pow(2) <= 36);
    }
    // three in four times it keeps to its half of the land, else any tile will do
    assert!(walked > 120 && kept * 100 / walked >= 75, "{kept} of {walked}");
    assert!(kept < walked);
    // an army that no map has told anything wanders as well
    g.patrols.clear();
    assert!((0..20).any(|seed| !play(&mut g.clone(), &mut GlobalRandom::new(seed)).is_empty()));
}

#[test]
fn a_wanderer_does_not_stroll_into_the_zone_of_an_army() {
    let mut g = game();
    let id = neutral(&mut g, Errand::Wander { radius: None });
    // too strong to be attacked
    put(&mut g, Some(0), at(20, 23), many("squire", 100));
    for seed in 0..100 {
        let mut now = g.clone();
        assert_eq!(attacked(&play(&mut now, &mut GlobalRandom::new(seed))), []);
        let to = now.army(id).unwrap().at;
        assert!(to == at(20, 20) || (to.row - 20).abs() > 2 || (to.col - 23).abs() > 2, "{to:?}");
    }
}

#[test]
fn the_day_ends_with_the_last_player() {
    let mut g = game();
    assert!(!turns::is_last_of_day(&g));
    g.players[1].alive = false;
    assert!(turns::is_last_of_day(&g));
    // nobody moves once the game is over
    neutral(&mut g, Errand::Guard);
    put(&mut g, Some(0), at(20, 21), many("squire", 5));
    g.standing = h4_state::Standing::Won { team: 0 };
    assert_eq!(play(&mut g, &mut GlobalRandom::new(1)), []);
}

#[test]
fn what_an_army_is_worth() {
    let tables = tables();
    assert_eq!(value(&many("squire", 10), &tables), 100.);
    // damage 16-24, attack and defense 1 with bare hands; 0.7 with a bow: √(40 · 100), and a
    // little for the morale of an army of one kind
    let mut army = Army::default();
    army.slots[0] = Some(Slot::Hero(Hero::new(0, true)));
    assert!((value(&army, &tables) - 4000_f32.sqrt() * 1.007).abs() < 0.01, "{}", value(&army, &tables));
    let mut fallen = Hero::new(0, true);
    fallen.dead = true;
    army.slots[0] = Some(Slot::Hero(fallen));
    assert_eq!(value(&army, &tables), 0.);
    // expert tactics: (2 + 1) · 0.01 · 0.8 more
    let mut led = many("squire", 100);
    led.slots[6] = Some(Slot::Hero(Hero { skills: [(0, 2)].into(), ..Hero::new(0, true) }));
    let creatures = value(&led, &tables) - 4000_f32.sqrt() * 1.007;
    assert!((creatures - 1024.).abs() < 0.1, "{creatures}");
}
