//! Rearranging two armies, an army and a garrison, and one army alone
//! (`decomp/army_exchange.md`), on hand-made games.

use h4_rules::armies::{self, TransferError};
use h4_rules::artifacts::ArtifactInfo;
use h4_rules::exchange::{Division, Exchange, Moved, Row, Thing};
use h4_rules::map_magic;
use h4_rules::random::GlobalRandom;
use h4_state::army::{Army, ArmyId, Bonus, BonusSource, Boost, Hero, MapArmy, Slot, Stack, SLOTS};
use h4_state::map::{AdventureMap, Content, Door, MapObject, ObjectId};
use h4_state::{GameState, Player, Pos};

/// A step on grass, straight and across a corner (VA `0x985378`).
const STEP: f32 = 100.;
const CORNER: f32 = 150.;
const DAY: f32 = 1420.;

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

fn soldiers(creature: usize, count: i32) -> Option<Slot> {
    Some(Slot::Creatures(Stack { creature, count }))
}

fn hero(name: &str) -> Option<Slot> {
    Some(Slot::Hero(Hero { name: name.into(), ..Hero::new(0, true) }))
}

fn dead_hero(name: &str) -> Option<Slot> {
    Some(Slot::Hero(Hero { name: name.into(), dead: true, ..Hero::new(0, true) }))
}

/// Two players on a field of grass.
fn game() -> GameState {
    let player = |color| Player { color, team: color, human: true, resources: [1000; 7], gold_fraction: 0, alive: true };
    GameState::new(AdventureMap::new(12, 1), vec![player(0), player(1)])
}

/// An army of player 0 whose members have all their movement.
fn add(g: &mut GameState, at: Pos, members: Vec<Option<Slot>>) -> ArmyId {
    let mut army = Army::default();
    for (slot, member) in army.slots.iter_mut().zip(members) {
        *slot = member;
    }
    let filled: [bool; SLOTS] = std::array::from_fn(|slot| army.slots[slot].is_some());
    let id = g.add_army(Some(0), at, army);
    g.army_mut(id).unwrap().movement_left = filled.map(|f| if f { DAY } else { 0. });
    id
}

/// A mine of player 0 with its door at (6, 6) and this garrison.
fn mine(g: &mut GameState, sworn: bool, garrison: &[Stack]) -> ObjectId {
    let id = g.add_object(MapObject {
        id: ObjectId(0),
        at: at(5, 6),
        owner: Some(0),
        model: String::new(),
        type_name: String::new(),
        size: (1, 1),
        map_index: None,
        doors: vec![Door { outside: at(6, 6), inside: at(5, 6) }],
        blocks: vec![at(5, 6)],
        sworn,
        content: Content::Mine { material: 0 },
    });
    if !garrison.is_empty() {
        g.add_garrison(id, Army::of(garrison)).unwrap();
    }
    id
}

/// What is in a row: a creature's count or a hero's name.
fn row(g: &GameState, exchange: &Exchange, row: usize) -> String {
    let Some(army) = exchange.army(g, row) else { return "nobody".into() };
    let text = |member: &Option<Slot>| match member {
        None => ".".to_string(),
        Some(Slot::Creatures(s)) => format!("{}x{}", s.count, s.creature),
        Some(Slot::Hero(h)) => h.name.clone(),
    };
    army.army.slots.iter().map(text).collect::<Vec<_>>().join(" ")
}

fn left(g: &GameState, exchange: &Exchange, (row, slot): (usize, usize)) -> f32 {
    exchange.army(g, row).unwrap().movement_left[slot]
}

fn pair(g: &GameState, a: ArmyId, b: ArmyId) -> Exchange {
    let place = |id| Row::Tile(g.army(id).unwrap().at);
    Exchange::between(g, place(a), place(b)).unwrap()
}

#[test]
fn members_go_to_the_slot_they_are_sent_to() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), hero("Ann")]);
    let b = add(&mut g, at(5, 6), vec![soldiers(2, 7), soldiers(1, 3)]);
    let mut e = pair(&g, a, b);

    // within an army it costs nothing
    e.move_member(&mut g, (0, 1), (0, 6), None).unwrap();
    e.move_member(&mut g, (0, 0), (0, 6), None).unwrap();
    assert_eq!(row(&g, &e, 0), "Ann . . . . . 10x1", "they changed places");
    assert_eq!(left(&g, &e, (0, 0)), DAY);

    // to an empty slot of the other army
    e.move_member(&mut g, (0, 0), (1, 4), None).unwrap();
    assert_eq!((row(&g, &e, 0), row(&g, &e, 1)), (". . . . . . 10x1".into(), "7x2 3x1 . . Ann . .".into()));
    assert_eq!(left(&g, &e, (1, 4)), DAY - STEP);
    assert_eq!(g.army(a).unwrap().movement_left[0], 0., "nothing is left in an empty slot");

    // the same kind joins, and the last one takes the army with it
    e.move_member(&mut g, (0, 6), (1, 1), None).unwrap();
    assert_eq!((row(&g, &e, 0), row(&g, &e, 1)), ("nobody".into(), "7x2 13x1 . . Ann . .".into()));
    assert!(g.army(a).is_none());

    // the empty tile takes somebody again: a new army
    e.move_member(&mut g, (1, 0), (0, 3), None).unwrap();
    assert_eq!(row(&g, &e, 0), ". . . 7x2 . . .");
    assert_eq!(g.army_at(at(5, 5)).unwrap().owner, Some(0));
}

#[test]
fn strangers_change_places_and_both_pay() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), hero("Ann")]);
    let b = add(&mut g, at(6, 6), vec![soldiers(2, 7), hero("Bob")]);
    let mut e = pair(&g, a, b);
    e.move_member(&mut g, (0, 0), (1, 1), None).unwrap();
    assert_eq!((row(&g, &e, 0), row(&g, &e, 1)), ("Bob Ann . . . . .".into(), "7x2 10x1 . . . . .".into()));
    assert_eq!([left(&g, &e, (0, 0)), left(&g, &e, (1, 1))], [DAY - CORNER; 2]);

    // too tired is the one who is pushed out: nobody goes
    g.army_mut(b).unwrap().movement_left[0] = CORNER - 1.;
    assert_eq!(e.move_member(&mut g, (0, 1), (1, 0), None), Err(TransferError::Tired));
    assert_eq!((row(&g, &e, 0), row(&g, &e, 1)), ("Bob Ann . . . . .".into(), "7x2 10x1 . . . . .".into()));
}

/// As in the game: as long as the window is open, going back gives the cost back.
#[test]
fn going_back_is_free() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), hero("Ann")]);
    let b = add(&mut g, at(5, 6), vec![soldiers(1, 4), hero("Bob")]);
    g.army_mut(a).unwrap().movement_left[1] = STEP;
    let mut e = pair(&g, a, b);
    for _ in 0..3 {
        e.move_member(&mut g, (0, 1), (1, 5), None).unwrap();
        assert_eq!(left(&g, &e, (1, 5)), 0.);
        e.move_member(&mut g, (1, 5), (0, 1), None).unwrap();
        assert_eq!(left(&g, &e, (0, 1)), STEP);
    }
    // a window opened anew remembers nothing
    e.move_member(&mut g, (0, 1), (1, 5), None).unwrap();
    let mut e = pair(&g, a, b);
    assert_eq!(e.move_member(&mut g, (1, 5), (0, 1), None), Err(TransferError::Tired));

    // joined with a stack that had less, nobody comes back fresher than that one was
    g.army_mut(b).unwrap().movement_left[0] = 300.;
    let mut e = pair(&g, a, b);
    e.move_member(&mut g, (0, 0), (1, 0), None).unwrap();
    assert_eq!(left(&g, &e, (1, 0)), 300.);
    e.move_member(&mut g, (1, 0), (0, 0), None).unwrap();
    assert!(left(&g, &e, (0, 0)) <= 300.);
}

#[test]
fn a_stack_is_divided_as_one_wishes() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), hero("Ann"), soldiers(2, 1)]);
    let b = add(&mut g, at(5, 6), vec![soldiers(1, 4), hero("Bob")]);
    let mut e = pair(&g, a, b);
    assert_eq!(e.division(&g, (0, 0), (1, 3)), Some(Division { least: 1, most: 9, there: 0, total: 10 }));
    let joined = e.division(&g, (0, 0), (1, 0)).unwrap();
    assert_eq!(joined, Division { least: 1, most: 13, there: 4, total: 14 });
    // a hero, a single creature, a place of others, the stack itself
    for (from, to) in [((0, 1), (0, 4)), ((0, 2), (0, 4)), ((0, 0), (1, 1)), ((0, 0), (0, 0)), ((0, 5), (0, 6))] {
        assert_eq!(e.division(&g, from, to), None, "{from:?} to {to:?}");
    }
    // the slider can take creatures away from the other stack too
    assert_eq!(joined.first(), 4);
    assert_eq!(joined.order((0, 0), (1, 0), 4), None);
    assert_eq!(joined.order((0, 0), (1, 0), 99), Some(((0, 0), (1, 0), 9)));
    let (from, to, count) = joined.order((0, 0), (1, 0), 1).unwrap();
    assert_eq!((from, to, count), ((1, 0), (0, 0), 3));
    e.move_member(&mut g, from, to, Some(count)).unwrap();
    assert_eq!((row(&g, &e, 0), row(&g, &e, 1)), ("13x1 Ann 1x2 . . . .".into(), "1x1 Bob . . . . .".into()));

    // within the army, beside a stack of the same kind
    e.move_member(&mut g, (0, 0), (0, 5), Some(5)).unwrap();
    assert_eq!(row(&g, &e, 0), "8x1 Ann 1x2 . . 5x1 .");
    // a part can't push anybody out, and nobody divides what isn't there
    for (to, count, error) in [((0, 1), 3, TransferError::NoRoom), ((0, 6), 0, TransferError::NoSuchMember), ((0, 6), 9, TransferError::NoSuchMember)] {
        assert_eq!(e.move_member(&mut g, (0, 0), to, Some(count)), Err(error));
    }
}

#[test]
fn a_part_of_an_army_goes_its_own_way() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), hero("Ann")]);
    let mut e = Exchange::of_army(&g, a).unwrap();
    // the first of the game's eight directions
    assert_eq!(e.row(1), Some(Row::Tile(at(4, 5))));
    assert!(e.army(&g, 1).is_none() && g.armies.len() == 1);
    e.move_member(&mut g, (0, 0), (1, 2), Some(4)).unwrap();
    let new = g.army_at(at(4, 5)).unwrap();
    assert_eq!((new.owner, new.movement_left[2], new.army.stacks().next().unwrap().count), (Some(0), DAY - STEP, 4));
    // and comes back
    e.move_member(&mut g, (1, 2), (0, 0), None).unwrap();
    assert_eq!((row(&g, &e, 0), g.armies.len()), ("10x1 Ann . . . . .".into(), 1));
    assert_eq!(left(&g, &e, (0, 0)), DAY);

    // no free tile around
    for (dr, dc) in [(-1, -1), (-1, 0), (-1, 1), (0, -1), (0, 1), (1, -1), (1, 0), (1, 1)] {
        g.map.tile_mut(at(5 + dr, 5 + dc)).unwrap().blocked = true;
    }
    let mut e = Exchange::of_army(&g, a).unwrap();
    assert!(!e.has_two_rows());
    assert_eq!(e.move_member(&mut g, (0, 0), (1, 0), None), Err(TransferError::NoSuchMember));
    e.move_member(&mut g, (0, 0), (0, 4), None).unwrap();
    // eight armies are the most a player can have
    g.map.tile_mut(at(5, 6)).unwrap().blocked = false;
    for col in 0..7 {
        add(&mut g, at(10, col), vec![soldiers(1, 1)]);
    }
    assert!(!Exchange::of_army(&g, a).unwrap().has_two_rows());
}

#[test]
fn only_what_is_ones_own_and_near_is_rearranged() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10)]);
    add(&mut g, at(8, 5), vec![soldiers(1, 10)]);
    g.add_army(Some(1), at(5, 6), Army::of(&[Stack { creature: 1, count: 5 }]));
    let try_with = |other| Exchange::between(&g, Row::Tile(at(5, 5)), other).map(|_| ());
    assert_eq!(try_with(Row::Tile(at(8, 5))), Err(TransferError::TooFar));
    assert_eq!(try_with(Row::Tile(at(5, 6))), Err(TransferError::NotYours));
    assert_eq!(try_with(Row::Tile(at(5, 5))), Err(TransferError::TooFar));
    assert_eq!(try_with(Row::Garrison(ObjectId(9))), Err(TransferError::NotYours));
    assert!(Exchange::of_army(&g, a).is_ok());
}

#[test]
fn a_garrison_costs_no_steps_and_may_have_sworn_to_stay() {
    let troops = [Stack { creature: 1, count: 5 }, Stack { creature: 2, count: 2 }];
    for sworn in [false, true] {
        let mut g = game();
        let id = mine(&mut g, sworn, &troops);
        let army = add(&mut g, at(6, 6), vec![soldiers(1, 10), hero("Ann"), soldiers(3, 1)]);
        let mut e = Exchange::of_object(&g, id, Some(army)).unwrap();
        e.move_member(&mut g, (1, 0), (0, 0), Some(3)).unwrap();
        assert_eq!(left(&g, &e, (1, 0)), DAY);
        assert_eq!(row(&g, &e, 0), "8x1 2x2 . . . . .");
        // among themselves they may do as they like
        e.move_member(&mut g, (0, 1), (0, 2), None).unwrap();
        let division = e.division(&g, (1, 0), (0, 0)).unwrap();
        // out, a hero in, one of them pushed out
        let answers = [((0, 2), (1, 5)), ((1, 1), (0, 4)), ((1, 2), (0, 0))].map(|(from, to)| e.move_member(&mut g, from, to, None));
        let dismissed = e.dismiss(&mut g, (0, 0));
        if sworn {
            assert_eq!(answers, [Err(TransferError::Sworn); 3]);
            assert_eq!(dismissed, Err(TransferError::Sworn));
            assert_eq!((division.least, division.most), (8, 14));
            assert_eq!(e.division(&g, (0, 0), (1, 0)).map(|d| (d.there, d.most)), Some((7, 7)), "nobody can be taken out");
            assert_eq!(e.move_all(&mut g, 1), Ok(Moved { members: 2, stayed: 1 }), "the hero stays");
        } else {
            assert_eq!(answers, [Ok(()); 3]);
            assert_eq!(dismissed, Ok(()));
        }
    }
    // without an army at the door the garrison can send somebody out
    let mut g = game();
    let id = mine(&mut g, false, &troops);
    let mut e = Exchange::of_object(&g, id, None).unwrap();
    e.move_member(&mut g, (0, 1), (1, 0), None).unwrap();
    assert!(g.army_at(at(6, 6)).is_some());
}

#[test]
fn whole_rows_go_over() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), hero("Ann"), soldiers(2, 5), hero("Cid")]);
    let b = add(&mut g, at(5, 6), vec![soldiers(3, 4), soldiers(1, 1), None, hero("Bob")]);
    g.army_mut(a).unwrap().movement_left[2] = STEP - 1.;
    let mut e = pair(&g, a, b);
    assert_eq!(e.move_all(&mut g, 0), Ok(Moved { members: 3, stayed: 1 }));
    assert_eq!((row(&g, &e, 0), row(&g, &e, 1)), (". . 5x2 . . . .".into(), "4x3 11x1 Ann Bob Cid . .".into()));
    assert_eq!(e.move_all(&mut g, 0), Err(TransferError::NobodyCan));
    e.swap_rows(&mut g).unwrap();
    assert_eq!((row(&g, &e, 0), row(&g, &e, 1)), ("4x3 11x1 5x2 Bob Cid . .".into(), ". . Ann . . . .".into()));
}

#[test]
fn the_dead_are_carried_but_not_left_alone() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), dead_hero("Ann")]);
    let b = add(&mut g, at(5, 6), vec![soldiers(2, 10)]);
    g.army_mut(a).unwrap().movement_left = [0.; SLOTS];
    let mut e = pair(&g, a, b);
    assert_eq!(e.move_member(&mut g, (0, 0), (1, 1), None), Err(TransferError::Tired));
    e.move_member(&mut g, (0, 1), (1, 1), None).unwrap();
    assert_eq!(row(&g, &e, 1), "10x2 Ann . . . . .");
    assert_eq!(e.move_member(&mut g, (1, 0), (0, 3), None), Err(TransferError::DeadLeftAlone));
    assert_eq!(e.dismiss(&mut g, (1, 0)), Err(TransferError::DeadLeftAlone));
    // all together is no one left alone
    assert_eq!(e.move_all(&mut g, 1), Ok(Moved { members: 2, stayed: 0 }));
    assert!(g.army(b).is_none());
}

#[test]
fn members_are_sent_away_for_good() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), hero("Ann")]);
    let mut e = Exchange::of_army(&g, a).unwrap();
    if let Some(Slot::Hero(hero)) = &mut g.army_mut(a).unwrap().army.slots[1] {
        hero.backpack.push(5);
    }
    assert_eq!(e.dismiss(&mut g, (0, 1)), Err(TransferError::CarriesThings));
    assert_eq!(e.dismiss(&mut g, (0, 3)), Err(TransferError::NoSuchMember));
    e.dismiss(&mut g, (0, 0)).unwrap();
    assert_eq!(row(&g, &e, 0), ". Ann . . . . .");
    if let Some(Slot::Hero(hero)) = &mut g.army_mut(a).unwrap().army.slots[1] {
        hero.backpack.clear();
    }
    e.dismiss(&mut g, (0, 1)).unwrap();
    assert!(g.armies.is_empty());
}

#[test]
fn heroes_hand_things_over() {
    let artifacts = [(); 4].map(|()| ArtifactInfo { level: 0, slot: 0, allowed_by_default: true });
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), hero("Ann")]);
    let b = add(&mut g, at(5, 6), vec![hero("Bob")]);
    let things = |g: &GameState, id: ArmyId| {
        let hero = g.army(id).unwrap().army.heroes().next().unwrap();
        (hero.equipped[0], hero.backpack.clone())
    };
    if let Some(Slot::Hero(hero)) = &mut g.army_mut(a).unwrap().army.slots[1] {
        hero.equipped[0] = Some(1);
        hero.backpack = vec![2, 3];
    }
    let e = pair(&g, a, b);
    let mut hand = |from, thing, to| e.hand_over(&mut g, from, thing, to, &artifacts);
    hand((0, 1), Thing::Carried(1), (1, 0)).unwrap();
    hand((0, 1), Thing::Worn(0), (1, 0)).unwrap();
    for (from, thing, to) in [
        ((0, 1), Thing::Worn(0), (1, 0)),
        ((0, 1), Thing::Carried(5), (1, 0)),
        ((0, 1), Thing::Carried(0), (0, 0)),
        ((0, 1), Thing::Carried(0), (0, 1)),
    ] {
        assert_eq!(hand(from, thing, to), Err(TransferError::NoSuchMember));
    }
    // the first one is worn, the next one finds its place taken
    assert_eq!((things(&g, a), things(&g, b)), ((None, vec![2]), (Some(3), vec![1])));
}

/// All creatures by kind, and all heroes.
fn everybody(g: &GameState) -> ([i32; 4], Vec<String>) {
    let mut creatures = [0; 4];
    let mut heroes = Vec::new();
    for member in g.armies.iter().flat_map(|a| a.army.slots.iter().flatten()) {
        match member {
            Slot::Creatures(s) => {
                assert!(s.count > 0);
                creatures[s.creature] += s.count;
            }
            Slot::Hero(h) => heroes.push(h.name.clone()),
        }
    }
    heroes.sort();
    (creatures, heroes)
}

/// Whatever one does in the window, nobody is lost or doubled, nobody gets movement or bonuses
/// that were not there, and no army is empty.
#[test]
fn nothing_is_lost_in_thousands_of_exchanges() {
    let mut rng = GlobalRandom::new(87);
    let mut below = |n: usize| rng.next() as usize % n;
    let (mut done, mut refused) = (0, 0);
    for round in 0..300 {
        let mut g = game();
        let mut army = |names: [&str; 2], row, col| {
            let mut members: Vec<Option<Slot>> = vec![hero(names[0]), None, if below(4) == 0 { dead_hero(names[1]) } else { hero(names[1]) }];
            for _ in 0..4 {
                members.push(if below(3) == 0 { None } else { soldiers(below(4), 1 + below(20) as i32) });
            }
            let id = add(&mut g, at(row, col), members);
            let a = g.army_mut(id).unwrap();
            for slot in 0..SLOTS {
                if a.army.slots[slot].is_some() {
                    a.movement_left[slot] = [0., 90., 250., DAY][below(4)];
                    let source = [BonusSource::Oasis, BonusSource::Abbey][below(2)];
                    a.army.bonuses[slot].list.push(Bonus { source, boost: Boost::Luck, amount: 1, days_left: None });
                }
            }
            id
        };
        let a = army(["Ann", "Bob"], 5, 5);
        // two armies, or one that divides itself
        let mut e = if round % 2 == 0 {
            let b = army(["Cid", "Dan"], 6, 6);
            pair(&g, a, b)
        } else {
            Exchange::of_army(&g, a).unwrap()
        };
        let (before, crowd) = (g.clone(), everybody(&g));
        let find = |g: &GameState, name: &str| {
            let is_it = |m: &Option<Slot>| matches!(m, Some(Slot::Hero(h)) if h.name == name);
            g.armies.iter().find_map(|a| a.army.slots.iter().position(is_it).map(|slot| (a.at, a.movement_left[slot], a.army.bonuses[slot].clone())))
        };
        let freshest = |g: &GameState, creature: usize| {
            let of_kind = |a: &MapArmy| {
                let is_it = |slot: &usize| matches!(&a.army.slots[*slot], Some(Slot::Creatures(s)) if s.creature == creature);
                (0..SLOTS).filter(is_it).map(|slot| a.movement_left[slot]).fold(0., f32::max)
            };
            g.armies.iter().map(of_kind).fold(0., f32::max)
        };
        let cost = if round % 2 == 0 { CORNER } else { STEP };
        for _ in 0..60 {
            let (from, to) = ((below(2), below(SLOTS)), (below(2), below(SLOTS)));
            let unchanged = g.clone();
            let answer = match below(8) {
                0 => e.move_all(&mut g, from.0).map(|_| ()),
                1 => e.swap_rows(&mut g),
                2 | 3 => e.move_member(&mut g, from, to, Some(1 + below(12) as i32)),
                _ => e.move_member(&mut g, from, to, None),
            };
            if answer.is_err() {
                refused += 1;
                assert_eq!(g, unchanged, "a refusal changes nothing");
                continue;
            }
            done += 1;
            assert_eq!(everybody(&g), crowd);
            for army in &g.armies {
                assert!(!army.army.is_empty());
                assert!(army.army.slots.iter().flatten().any(|m| !matches!(m, Slot::Hero(h) if h.dead)));
                for slot in 0..SLOTS {
                    let empty = army.army.slots[slot].is_none();
                    assert!(army.movement_left[slot] >= 0. && (!empty || army.movement_left[slot] == 0.));
                    assert!(!empty || army.army.bonuses[slot].list.is_empty());
                    assert!(army.army.bonuses[slot].list.len() <= 1);
                }
            }
            // a hero at home has what it had; in the other army it has paid for one step
            for name in &crowd.1 {
                let ((home, had, bonuses), (now, has, kept)) = (find(&before, name).unwrap(), find(&g, name).unwrap());
                let dead = before.armies.iter().flat_map(|a| a.army.heroes()).any(|h| h.name == *name && h.dead);
                assert_eq!(has, if now == home || dead { had } else { had - cost });
                assert_eq!(kept, bonuses);
            }
            for creature in 0..4 {
                assert!(freshest(&g, creature) <= freshest(&before, creature));
            }
        }
    }
    assert!(done > 3000 && refused > 1000, "{done} done, {refused} refused");
}

/// The old way in, without a slot of one's choice, follows the same rules.
#[test]
fn a_transfer_finds_the_slot_itself() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), hero("Ann")]);
    let b = add(&mut g, at(5, 6), vec![hero("Bob"), None, soldiers(1, 1)]);
    armies::transfer(&mut g, a, 0, Some(4), armies::Place::Army(b)).unwrap();
    armies::transfer(&mut g, a, 1, None, armies::Place::Army(b)).unwrap();
    let e = pair(&g, a, b);
    assert_eq!(row(&g, &e, 1), "Bob Ann 5x1 . . . .");
    assert_eq!(left(&g, &e, (1, 1)), DAY - STEP);
}

/// Spells of the map lie on members, not on armies (`decomp/map_magic.md`).
#[test]
fn spells_of_the_map_go_with_the_members_they_lie_on() {
    let mut g = game();
    let a = add(&mut g, at(5, 5), vec![soldiers(1, 10), hero("Ann")]);
    let b = add(&mut g, at(5, 6), vec![soldiers(2, 7), soldiers(1, 3)]);
    for slot in [0, 1] {
        g.army_mut(a).unwrap().army.bonuses[slot].spells.extend([map_magic::PATHFINDING, map_magic::MIRE]);
    }
    let mut e = pair(&g, a, b);
    let spells = |g: &GameState, e: &Exchange, (row, slot): (usize, usize)| e.army(g, row).unwrap().army.bonuses[slot].spells.len();

    // a hero takes them along, and nothing stays in the empty slot
    e.move_member(&mut g, (0, 1), (1, 5), None).unwrap();
    assert_eq!((spells(&g, &e, (1, 5)), spells(&g, &e, (0, 1))), (2, 0));
    // both parts of a divided stack have them
    e.move_member(&mut g, (0, 0), (1, 6), Some(4)).unwrap();
    assert_eq!((spells(&g, &e, (0, 0)), spells(&g, &e, (1, 6))), (2, 2));
    // those who join others without them lose them, as all bonuses (`23ce30`)
    e.move_member(&mut g, (1, 6), (1, 1), None).unwrap();
    assert_eq!(spells(&g, &e, (1, 1)), 0);
}
