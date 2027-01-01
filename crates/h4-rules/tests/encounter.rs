//! What happens when two armies of the map meet, before they fight (`decomp/monster_join.md`), on
//! small maps made by hand. The numbers of an offer are compared with the exe in
//! `src/encounter.rs`.

use h4_rules::armies::TransferError;
use h4_rules::creatures::CreatureStats;
use h4_rules::encounter::{self, Approach, JoinError, Joined, Offer};
use h4_rules::exchange::{leave_homeless, Exchange};
use h4_rules::hero_stats::skill::{CHARM, DIPLOMACY};
use h4_rules::map_ai;
use h4_rules::movement::raw_movement;
use h4_rules::tables::Tables;
use h4_state::army::{Army, ArmyId, Hero, Slot, Stack, SLOTS};
use h4_state::map::AdventureMap;
use h4_state::{Color, GameState, Player, Pos};

/// Every creature is worth 10 experience and 30 gold. Number n belongs to the town type n % 6,
/// so heroes of class 0 are of the same alignment as creature 0, and 3 is opposed to them.
fn tables() -> Tables {
    let creature = |id: usize| CreatureStats {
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
        weekly_growth: 10,
        alignment: id % 6,
        experience: 10,
    };
    Tables { creatures: (0..100).map(creature).collect(), creature_costs: vec![[30, 0, 0, 0, 0, 0, 0]; 100], ..Tables::default() }
}

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

fn hero(level: u32, skills: &[(u8, u8)]) -> Slot {
    Slot::Hero(Hero { level, skills: skills.iter().copied().collect(), ..Hero::new(0, true) })
}

fn creatures(creature: usize, count: i32) -> Slot {
    Slot::Creatures(Stack { creature, count })
}

fn army(members: Vec<Slot>) -> Army {
    let mut army = Army::default();
    for (slot, member) in army.slots.iter_mut().zip(members) {
        *slot = Some(member);
    }
    army
}

/// Player 0 is a person, player 1 a computer. An army of player `who` has come to one of `whom`.
struct Meeting {
    state: GameState,
    tables: Tables,
    came: ArmyId,
    met: ArmyId,
}

fn meeting(who: Option<Color>, came: Vec<Slot>, whom: Option<Color>, met: Vec<Slot>) -> Meeting {
    let player = |color: Color| Player { color, team: color, human: color == 0, resources: [5000; 7], gold_fraction: 0, alive: true };
    let mut state = GameState::new(AdventureMap::new(20, 1), vec![player(0), player(1)]);
    let came = state.add_army(who, at(10, 10), army(came));
    let met = state.add_army(whom, at(10, 11), army(met));
    Meeting { state, tables: tables(), came, met }
}

impl Meeting {
    fn offer(&self, approach: Approach) -> Option<Offer> {
        encounter::offers(&self.state, self.came, self.met, &self.tables)?.by(approach).cloned()
    }

    /// Who would come, as (creature, number).
    fn would_come(&self, approach: Approach) -> Vec<(usize, i32)> {
        self.offer(approach).map_or(Vec::new(), |offer| offer.stacks.iter().map(|s| (s.creature, s.count)).collect())
    }

    fn accept(&mut self, approach: Approach) -> Result<Joined, JoinError> {
        encounter::accept(&mut self.state, self.came, self.met, approach, &self.tables)
    }

    fn runs(&self) -> bool {
        encounter::wants_to_run(&self.state, self.came, self.met, &self.tables)
    }

    fn count(&self, army: ArmyId, creature: usize) -> i32 {
        let army = self.state.army(army).expect("the army is there");
        army.army.stacks().filter(|s| s.creature == creature).map(|s| s.count).sum()
    }
}

/// A charmer with a strong army and some of creature 0 to charm.
fn charmer(mastery: u8, met: Vec<Slot>) -> Meeting {
    meeting(Some(0), vec![hero(1, &[(CHARM, mastery)]), creatures(0, 500)], None, met)
}

#[test]
fn a_charmer_takes_a_share_as_large_as_the_skill_allows() {
    // basic: 15 percent of 20, and no more than 60 experience
    assert_eq!(charmer(0, vec![creatures(0, 20)]).would_come(Approach::Charm), [(0, 3)]);
    assert_eq!(charmer(0, vec![creatures(0, 100)]).would_come(Approach::Charm), [(0, 6)]);
    // grandmaster: 35 percent, 300 experience
    assert_eq!(charmer(4, vec![creatures(0, 40)]).would_come(Approach::Charm), [(0, 14)]);
    assert_eq!(charmer(4, vec![creatures(0, 100)]).would_come(Approach::Charm), [(0, 30)]);
    // two stacks of a kind count as one; the first kinds use up the worth
    let several = vec![creatures(1, 50), creatures(0, 30), creatures(1, 30)];
    assert_eq!(charmer(4, several).would_come(Approach::Charm), [(1, 28), (0, 2)]);
    // a share smaller than one creature is nobody
    assert_eq!(charmer(0, vec![creatures(0, 6)]).would_come(Approach::Charm), []);
}

#[test]
fn nobody_listens_to_a_weak_army_or_a_silent_hero() {
    let speak = |own: i32| meeting(Some(0), vec![hero(1, &[(CHARM, 4)]), creatures(0, own)], None, vec![creatures(0, 100)]);
    // the hero is worth 200, so 280 creatures make three times as much
    assert_eq!(speak(279).offer(Approach::Charm), None);
    assert!(speak(280).offer(Approach::Charm).is_some());
    let mut game = speak(400);
    if let Some(Slot::Hero(hero)) = &mut game.state.army_mut(game.came).unwrap().army.slots[0] {
        hero.dead = true;
    }
    assert_eq!(game.offer(Approach::Charm), None);
    let without_skill = meeting(Some(0), vec![hero(5, &[]), creatures(0, 400)], None, vec![creatures(0, 20)]);
    assert_eq!(without_skill.offer(Approach::Charm), None);
    // monsters persuade nobody
    let monsters = meeting(None, vec![hero(5, &[(CHARM, 4)]), creatures(0, 400)], Some(0), vec![creatures(0, 20)]);
    assert_eq!(monsters.offer(Approach::Charm), None);
}

#[test]
fn a_necklace_charms_without_the_skill() {
    const NECKLACE_OF_CHARM: usize = 119;
    let mut game = meeting(Some(0), vec![hero(1, &[]), creatures(0, 500)], None, vec![creatures(0, 60)]);
    if let Some(Slot::Hero(hero)) = &mut game.state.army_mut(game.came).unwrap().army.slots[0] {
        hero.equipped[8] = Some(NECKLACE_OF_CHARM);
    }
    assert_eq!(game.would_come(Approach::Charm), [(0, 3)]);
}

#[test]
fn some_creatures_never_change_sides() {
    use h4_rules::abilities::{of_creature, MECHANICAL, UNDEAD};
    let undead = (0..80).find(|&c| of_creature(c).contains(&UNDEAD)).unwrap();
    let machine = (0..80).find(|&c| of_creature(c).contains(&MECHANICAL)).unwrap();
    for creature in [undead, machine, 0x26, 0x34] {
        assert_eq!(charmer(4, vec![creatures(creature, 40)]).would_come(Approach::Charm), [], "{creature}");
    }
    // but the dead take money like anybody else: a hero of might has no enemies among the schools
    let skills = [(DIPLOMACY, 4)];
    let might = h4_rules::heroes::BASE_CLASSES.iter().position(|c| c.alignment == 5).unwrap();
    let diplomat = Slot::Hero(Hero { skills: skills.into_iter().collect(), ..Hero::new(might, true) });
    for (creature, number) in [(undead, 28), (machine, 28), (0x26, 0), (0x34, 0)] {
        let game = meeting(Some(0), vec![diplomat.clone(), creatures(5, 500)], None, vec![creatures(creature, 40)]);
        let come: i32 = game.would_come(Approach::Diplomacy).iter().map(|&(_, n)| n).sum();
        assert_eq!(come, number, "{creature}");
    }
}

#[test]
fn a_diplomat_pays_half_the_price_and_is_not_heard_by_enemies_of_the_army() {
    let diplomat = |own: usize, met: usize| {
        meeting(Some(0), vec![hero(1, &[(DIPLOMACY, 0)]), creatures(own, 500)], None, vec![creatures(met, 30)])
    };
    // 30 percent of 30, 30 gold each
    let offer = diplomat(0, 0).offer(Approach::Diplomacy).unwrap();
    assert_eq!((offer.hero, offer.stacks, offer.price), (0, vec![Stack { creature: 0, count: 9 }], 135));
    // life is opposed to death and chaos, which are numbers 2 and 3
    assert_eq!(diplomat(0, 2).offer(Approach::Diplomacy), None);
    assert_eq!(diplomat(0, 3).offer(Approach::Diplomacy), None);
    // order is opposed to chaos and nature: its creatures in the army count as the hero does
    assert!(diplomat(0, 4).offer(Approach::Diplomacy).is_some());
    assert_eq!(diplomat(1, 4).offer(Approach::Diplomacy), None);
}

#[test]
fn the_enemys_own_heroes_hold_their_creatures_back() {
    let speak = |skills: &[(u8, u8)]| {
        let enemy = vec![creatures(0, 100), hero(1, skills)];
        meeting(Some(0), vec![hero(1, &[(CHARM, 4), (DIPLOMACY, 4)]), creatures(0, 1000)], Some(1), enemy)
    };
    let come = |skills: &[(u8, u8)], approach| speak(skills).would_come(approach).iter().map(|&(_, n)| n).sum::<i32>();
    assert_eq!(come(&[], Approach::Charm), 30);
    // 35 - 15 percent, 70 - 30 percent
    assert_eq!(come(&[(CHARM, 0)], Approach::Charm), 20);
    assert_eq!(come(&[(CHARM, 0)], Approach::Diplomacy), 40);
    assert_eq!(come(&[(DIPLOMACY, 3)], Approach::Charm), 5);
    assert_eq!(come(&[(DIPLOMACY, 4)], Approach::Charm), 0);
    assert_eq!(come(&[(DIPLOMACY, 4)], Approach::Diplomacy), 0);
}

#[test]
fn newcomers_leave_the_enemy_and_the_price_is_paid() {
    let skills = [(CHARM, 2), (DIPLOMACY, 0)];
    let mut game = meeting(Some(0), vec![hero(1, &skills), creatures(0, 500)], None, vec![creatures(0, 15), creatures(1, 20), creatures(0, 15)]);
    // tired soldiers stay tired, and the newcomers join them
    game.state.army_mut(game.came).unwrap().movement_left[1] = 7.;
    let joined = game.accept(Approach::Diplomacy).unwrap();
    assert_eq!(joined.stacks, [Stack { creature: 0, count: 9 }, Stack { creature: 1, count: 3 }]);
    assert_eq!((joined.price, joined.nobody_left, joined.new_army), (180, false, None));
    assert_eq!(game.state.player(0).unwrap().resources[0], 5000 - 180);
    assert_eq!((game.count(game.came, 0), game.count(game.came, 1)), (509, 3));
    assert_eq!((game.count(game.met, 0), game.count(game.met, 1)), (21, 17));
    let came = game.state.army(game.came).unwrap();
    assert_eq!(came.movement_left[1], 7.);
    assert_eq!(came.movement_left[2], raw_movement(&creatures(1, 3), &game.tables.creatures) as f32);

    // without the gold nobody comes, and nothing changes
    game.state.player_mut(0).unwrap().resources[0] = 10;
    let before = game.state.clone();
    assert_eq!(game.accept(Approach::Diplomacy), Err(JoinError::TooExpensive));
    assert_eq!(game.state, before);
}

#[test]
fn an_army_that_has_come_over_whole_is_gone() {
    // only artifacts bring the share to a hundred percent: 70 and three times 10
    const MEDAL: usize = 186;
    let mut diplomat = Hero { skills: [(DIPLOMACY, 4)].into_iter().collect(), ..Hero::new(0, true) };
    diplomat.equipped[10] = Some(MEDAL);
    diplomat.equipped[11] = Some(MEDAL);
    diplomat.equipped[12] = Some(MEDAL);
    let mut game = meeting(Some(0), vec![Slot::Hero(diplomat), creatures(0, 500)], None, vec![creatures(0, 10)]);
    let joined = game.accept(Approach::Diplomacy).unwrap();
    assert!(joined.nobody_left);
    assert_eq!(game.count(game.came, 0), 510);
    assert!(game.state.army(game.met).is_none());
}

#[test]
fn heroes_who_run_drop_what_they_have() {
    let coward = Hero { backpack: vec![3, 4], ..Hero::new(0, true) };
    let mut game = meeting(Some(0), vec![hero(3, &[]), creatures(0, 500)], None, vec![Slot::Hero(coward)]);
    assert_eq!(encounter::let_run(&mut game.state, game.came, game.met, &game.tables), [3, 4]);
    let hero = game.state.army(game.came).unwrap().army.heroes().next().unwrap();
    assert_eq!((hero.backpack.len(), hero.experience), (2, 0));
}

#[test]
fn those_who_find_no_room_stand_beside() {
    let mut full = vec![hero(1, &[(CHARM, 4)])];
    full.extend((10..10 + SLOTS - 1).map(|creature| creatures(creature, 100)));
    let mut game = meeting(Some(0), full.clone(), None, vec![creatures(0, 40)]);
    let joined = game.accept(Approach::Charm).unwrap();
    let new = joined.new_army.unwrap();
    assert_eq!(joined.lost, []);
    assert_eq!(game.count(new, 0), 14);
    let new = game.state.army(new).unwrap();
    // straight up is the first of the eight directions
    assert_eq!((new.owner, new.at), (Some(0), at(9, 10)));
    assert!(new.movement_left[0] > 0. && new.movement_left[1] == 0.);

    // a player can't have more than eight armies: then they are lost
    let mut game = meeting(Some(0), full, None, vec![creatures(0, 40)]);
    for col in 0..7 {
        game.state.add_army(Some(0), at(15, 5 + col), army(vec![creatures(0, 1)]));
    }
    let joined = game.accept(Approach::Charm).unwrap();
    assert_eq!((joined.new_army, joined.lost), (None, vec![Stack { creature: 0, count: 14 }]));
    assert_eq!(game.count(game.met, 0), 26);
}

#[test]
fn a_hopeless_enemy_runs_from_a_person() {
    let meet = |who, whom, own, theirs| meeting(who, vec![creatures(0, own)], whom, vec![creatures(0, theirs)]);
    assert!(meet(Some(0), None, 50, 10).runs());
    assert!(!meet(Some(0), None, 49, 10).runs());
    // nobody runs from the computer, and no army of a player runs
    assert!(!meet(Some(1), None, 500, 10).runs());
    assert!(!meet(Some(0), Some(1), 500, 10).runs());

    let mut game = meet(Some(0), None, 50, 10);
    let before = game.state.army(game.came).cloned();
    assert!(encounter::let_run(&mut game.state, game.came, game.met, &game.tables).is_empty());
    assert!(game.state.army(game.met).is_none());
    assert_eq!(game.state.army(game.came).cloned(), before, "nobody learns anything");
}

#[test]
fn garrisons_and_friends_are_left_alone() {
    let mut game = charmer(4, vec![creatures(0, 10)]);
    assert!(game.runs());
    game.state.army_mut(game.met).unwrap().garrison_of = Some(h4_state::map::ObjectId(0));
    assert!(!game.runs());
    assert_eq!(game.offer(Approach::Charm), None);
    let friends = meeting(Some(0), vec![hero(1, &[(CHARM, 4)]), creatures(0, 500)], Some(0), vec![creatures(0, 40)]);
    assert_eq!(friends.offer(Approach::Charm), None);
}

#[test]
fn the_computer_takes_the_better_offer_it_can_pay() {
    let skills = [(CHARM, 0), (DIPLOMACY, 4)];
    let meet = |gold| {
        let mut game = meeting(Some(1), vec![hero(1, &skills), creatures(0, 500)], Some(0), vec![creatures(0, 20)]);
        game.state.player_mut(1).unwrap().resources[0] = gold;
        let (came, met) = (game.came, game.met);
        let done = map_ai::persuade(&mut game.state, came, met, &game.tables);
        (done.map(|(approach, _)| approach), game.count(met, 0), game.state.player(1).unwrap().resources[0])
    };
    // 14 creatures for 210 gold, or 3 for nothing
    assert_eq!(meet(1000), (Some(Approach::Diplomacy), 6, 790));
    // never for the last coin
    assert_eq!(meet(210), (Some(Approach::Charm), 17, 210));
}

/// A charmer with six kinds of creatures, met by monsters of two other kinds.
fn full_charmer() -> Meeting {
    let mut came = vec![hero(1, &[(CHARM, 4)])];
    came.extend((0..6).map(|n| creatures(n * 6, 100)));
    meeting(Some(0), came, None, vec![creatures(1, 20), creatures(3, 20)])
}

fn stacks(army: Option<&h4_state::army::MapArmy>) -> Vec<(usize, i32)> {
    army.map_or(Vec::new(), |a| a.army.stacks().map(|s| (s.creature, s.count)).collect())
}

#[test]
fn a_full_army_chooses_who_goes_into_the_new_one() {
    let mut game = full_charmer();
    let joined = game.accept(Approach::Charm).unwrap();
    assert!(joined.new_army.is_some() && joined.lost.is_empty());
    let mut e = Exchange::full_army(&mut game.state, game.came, joined.new_army, &joined.lost, &game.tables.creatures).unwrap();
    assert_eq!(stacks(e.army(&game.state, 0)), [(1, 7), (3, 7)]);
    // the newcomers stay instead of two old stacks, for nothing
    e.move_member(&mut game.state, (0, 0), (1, 1), None).unwrap();
    e.move_member(&mut game.state, (0, 1), (1, 2), None).unwrap();
    assert_eq!(stacks(e.army(&game.state, 0)), [(0, 100), (6, 100)]);
    let army = game.state.army(game.came).unwrap();
    assert_eq!(army.movement_left[1], raw_movement(&creatures(1, 7), &game.tables.creatures) as f32);
    // a hero may go too, but somebody has to stay
    e.move_member(&mut game.state, (1, 0), (0, 5), None).unwrap();
    assert_eq!(e.move_all(&mut game.state, 1).map(|moved| moved.stayed), Ok(2), "above is full now");
    let last: Vec<usize> = (0..SLOTS).filter(|&slot| e.member(&game.state, (1, slot)).is_some()).collect();
    e.dismiss(&mut game.state, (1, last[0])).unwrap();
    assert_eq!(e.dismiss(&mut game.state, (1, last[1])), Err(TransferError::LeftEmpty));
    assert!(game.state.army(game.came).is_some());
    assert_eq!(leave_homeless(&mut game.state), []);
}

#[test]
fn without_a_place_for_a_new_army_the_rest_is_lost() {
    let mut game = full_charmer();
    // as many armies as a player can have
    for n in 0..7 {
        game.state.add_army(Some(0), at(1, n), army(vec![creatures(0, 1)]));
    }
    let joined = game.accept(Approach::Charm).unwrap();
    assert_eq!((joined.new_army, joined.lost.len()), (None, 2));
    let mut e = Exchange::full_army(&mut game.state, game.came, joined.new_army, &joined.lost, &game.tables.creatures).unwrap();
    let before = game.state.clone();
    // a hero is not left behind, whoever is dragged
    assert_eq!(e.move_member(&mut game.state, (1, 0), (0, 4), None), Err(TransferError::HeroLost));
    assert_eq!(e.move_member(&mut game.state, (0, 0), (1, 0), None), Err(TransferError::HeroLost));
    assert_eq!(game.state, before);
    // one of the newcomers stays; then everybody above goes back and forth
    e.move_member(&mut game.state, (0, 0), (1, 3), None).unwrap();
    assert_eq!(stacks(e.army(&game.state, 0)), [(12, 100), (3, 7)]);
    e.move_member(&mut game.state, (1, 3), (0, 0), None).unwrap();
    assert_eq!(stacks(e.army(&game.state, 0)), [(1, 7), (3, 7)]);
    e.move_member(&mut game.state, (0, 1), (1, 6), None).unwrap();
    let lost: Vec<_> = leave_homeless(&mut game.state).iter().map(|s| (s.creature, s.count)).collect();
    assert_eq!(lost, [(1, 7), (30, 100)]);
    assert_eq!(stacks(game.state.army(game.came)).last(), Some(&(3, 7)));
    assert_eq!(game.state.homeless, None);
}
