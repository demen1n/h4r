//! Huts, schools, universities and trees of knowledge, temples, pathfinders, wells and vortices
//! on hand-made games (`decomp/academies.md`, `decomp/mana.md`, `decomp/bonuses.md`).

use h4_rules::academies::{self, LessonError};
use h4_rules::battle::state::BattleState;
use h4_rules::battle::Side;
use h4_rules::battlefield::{BattlefieldGrid, CellSurface};
use h4_rules::bonuses::{self, Prayer};
use h4_rules::creatures::{CreatureStats, KEYWORDS};
use h4_rules::magic::most_points;
use h4_rules::mana;
use h4_rules::map_ai::{self, MapAi, Order};
use h4_rules::movement;
use h4_rules::objects::{self, VisitEvent};
use h4_rules::random::GlobalRandom;
use h4_rules::save::SavedGame;
use h4_rules::skills::{self, SkillTable};
use h4_rules::tables::Tables;
use h4_rules::turns::{begin_game, end_turn};
use h4_state::army::{Army, ArmyId, BonusSource, Boost, Hero, HeroBonuses, Skill, Slot, Stack};
use h4_state::map::{Academy, AcademyKind, AdventureMap, Content, Door, MapObject, ObjectId};
use h4_state::{GameState, Player, Pos};

const LIFE: usize = 0;
const ORDER: usize = 1;
const CHAOS: usize = 3;
const LIFE_MAGIC: u8 = 4;
const SWAMP: u8 = 3;
const SNOW: u8 = 5;

fn at(row: i32, col: i32) -> Pos {
    Pos { level: 0, row, col }
}

/// Creature 0 is of life, 1 of order, 2 of chaos, all the others of life.
fn tables() -> Tables {
    let creature = CreatureStats {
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
        weekly_growth: 14,
        alignment: LIFE,
        experience: 8,
    };
    let mut creatures = vec![creature; 74];
    creatures[1].alignment = ORDER;
    creatures[2].alignment = CHAOS;
    Tables { creatures, creature_costs: vec![[10, 0, 0, 0, 0, 0, 0]; 74], skills: SkillTable::from_weights(|_, _| 1), ..Tables::default() }
}

fn soldiers(creature: usize, count: i32) -> Slot {
    Slot::Creatures(Stack { creature, count })
}

fn hero(skills: &[(u8, u8)]) -> Slot {
    Slot::Hero(Hero { skills: skills.iter().copied().collect(), ..Hero::new(0, true) })
}

/// Somebody with forty spell points more than a hero has without magic, all spent.
fn mage() -> Slot {
    Slot::Hero(Hero { bonuses: HeroBonuses { spell_points: 40, ..Default::default() }, ..Hero::new(0, true) })
}

/// A game with an army at (6, 5), at the door of an object on (5, 5).
fn game(members: Vec<Slot>, content: Content) -> (GameState, ArmyId, ObjectId) {
    let player = |color| Player { color, team: color, human: true, resources: [10_000; 7], gold_fraction: 0, alive: true };
    let mut g = GameState::new(AdventureMap::new(12, 1), vec![player(0)]);
    let mut army = Army::default();
    for (slot, member) in army.slots.iter_mut().zip(members) {
        *slot = Some(member);
    }
    let army = g.add_army(Some(0), at(6, 5), army);
    let object = g.add_object(MapObject {
        id: ObjectId(0),
        model: String::new(),
        type_name: String::new(),
        at: at(5, 5),
        size: (1, 1),
        owner: None,
        map_index: None,
        blocks: vec![at(5, 5)],
        doors: vec![Door { outside: at(6, 5), inside: at(5, 5) }],
        sworn: false,
        content,
    });
    begin_game(&mut g, &tables().creatures);
    (g, army, object)
}

fn visit(g: &mut GameState, army: ArmyId, object: ObjectId) -> Vec<VisitEvent> {
    objects::visit(g, army, object, &tables(), &mut GlobalRandom::new(1))
}

fn hero_in(g: &mut GameState, army: ArmyId, slot: usize) -> &mut Hero {
    match &mut g.army_mut(army).unwrap().army.slots[slot] {
        Some(Slot::Hero(hero)) => hero,
        other => panic!("{other:?} is no hero"),
    }
}

fn academy(kind: AcademyKind, skills: &[u8]) -> Content {
    Content::Academy(Academy { kind, magic: true, skills: skills.to_vec() })
}

fn learn(g: &mut GameState, army: ArmyId, object: ObjectId, slot: usize, lesson: usize) -> Result<Skill, LessonError> {
    academies::take_lesson(g, army, object, slot, lesson, &mut GlobalRandom::new(1))
}

fn gold(g: &GameState) -> i32 {
    g.players[0].resources[0]
}

const BASIC_LIFE: Skill = Skill { skill: LIFE_MAGIC, mastery: 0 };

#[test]
fn a_hut_teaches_everybody_for_nothing() {
    let (mut g, army, hut) = game(vec![hero(&[(1, 0)]), soldiers(0, 5), hero(&[]), hero(&[(LIFE_MAGIC, 0)])], academy(AcademyKind::Hut, &[LIFE_MAGIC]));
    assert_eq!(visit(&mut g, army, hut), [VisitEvent::AcademyChoice { object: hut }]);
    assert_eq!(academies::pupils(&g, army, hut), [0, 2]);
    assert_eq!(learn(&mut g, army, hut, 0, 0), Ok(BASIC_LIFE));
    assert_eq!(learn(&mut g, army, hut, 0, 0), Err(LessonError::Known));
    assert_eq!(learn(&mut g, army, hut, 1, 0), Err(LessonError::NoHero));
    assert_eq!(learn(&mut g, army, hut, 2, 0), Ok(BASIC_LIFE));
    assert_eq!(gold(&g), 10_000);
    assert_eq!(visit(&mut g, army, hut), [VisitEvent::NobodyLearns { spell: None }]);
    // the dead can't
    hero_in(&mut g, army, 0).dead = true;
    hero_in(&mut g, army, 0).skills.clear();
    assert_eq!(learn(&mut g, army, hut, 0, 0), Err(LessonError::NoHero));
}

#[test]
fn a_school_has_one_lesson_and_remembers_it() {
    let (mut g, army, school) = game(vec![hero(&[])], academy(AcademyKind::School, &[LIFE_MAGIC, 5]));
    g.players[0].resources[0] = 1999;
    assert_eq!(learn(&mut g, army, school, 0, 1), Err(LessonError::TooExpensive));
    assert!(hero_in(&mut g, army, 0).skills.is_empty());
    g.players[0].resources[0] = 5000;
    assert_eq!(learn(&mut g, army, school, 0, 1).map(|s| s.skill), Ok(5));
    assert_eq!(gold(&g), 3000);
    // a saved game knows it too
    let saved = SavedGame::new(String::new(), g, &GlobalRandom::new(1)).to_json().unwrap();
    let mut g = SavedGame::from_json(&saved).unwrap().state;
    assert_eq!(learn(&mut g, army, school, 0, 0), Err(LessonError::TakenHere));
    assert_eq!(gold(&g), 3000);
}

#[test]
fn a_university_teaches_all_that_can_be_paid() {
    // healing and two others of life magic, and one of order magic (24 is its first)
    let (mut g, army, university) = game(vec![hero(&[])], academy(AcademyKind::University, &[21, 23, 24, 26]));
    assert_eq!(learn(&mut g, army, university, 0, 0), Ok(BASIC_LIFE), "healing is too hard yet");
    assert_eq!(learn(&mut g, army, university, 0, 0), Err(LessonError::TakenHere));
    assert_eq!(learn(&mut g, army, university, 0, 1).map(|s| s.skill), Ok(23), "now the hero is ready for it");
    assert_eq!(learn(&mut g, army, university, 0, 2).map(|s| s.skill), Ok(5));
    assert_eq!(learn(&mut g, army, university, 0, 3).map(|s| s.skill), Ok(26));
    assert_eq!(gold(&g), 2000);
    assert!(academies::pupils(&g, army, university).is_empty());
}

#[test]
fn a_tree_gives_every_hero_one_level() {
    let (mut g, army, tree) = game(vec![hero(&[]), hero(&[])], Content::KnowledgeTree { wants_gems: true });
    g.players[0].resources[6] = 9;
    hero_in(&mut g, army, 0).experience = 300;
    assert_eq!(visit(&mut g, army, tree), [VisitEvent::TreeChoice { object: tree }]);
    assert_eq!(academies::use_tree(&mut g, army, tree, 0), Ok(2));
    let pupil = hero_in(&mut g, army, 0);
    assert_eq!((pupil.experience, pupil.level, pupil.skill_choices), (1300, 2, 1));
    assert_eq!(academies::use_tree(&mut g, army, tree, 0), Err(LessonError::TakenHere));
    assert_eq!(academies::use_tree(&mut g, army, tree, 1), Err(LessonError::TooExpensive));
    assert_eq!((g.players[0].resources[6], gold(&g)), (4, 10_000));
    assert_eq!(academies::pupils(&g, army, tree), [1]);
}

#[test]
fn a_temple_helps_its_own_and_their_neighbours() {
    let skeletons = KEYWORDS.iter().position(|k| *k == "skeleton").unwrap();
    let temple = |alignment| Content::Bonus(BonusSource::Temple { alignment });
    // the hero is a knight: of life
    let members = vec![hero(&[]), soldiers(0, 5), soldiers(1, 5), soldiers(2, 5), soldiers(skeletons, 5)];
    let (mut g, army, life) = game(members, temple(0));
    let morale = |g: &GameState| -> Vec<i32> { g.army(army).unwrap().army.bonuses[..5].iter().map(|b| b.sum(Boost::Morale)).collect() };
    assert_eq!(visit(&mut g, army, life), [VisitEvent::Prayed(Prayer::Heard)]);
    assert_eq!(morale(&g), [2, 2, 1, 0, 0]);
    assert_eq!(visit(&mut g, army, life), [VisitEvent::Prayed(Prayer::Enough)]);
    // a temple of order is another source
    g.object_mut(life).unwrap().content = temple(1);
    visit(&mut g, army, life);
    assert_eq!(morale(&g), [3, 3, 3, 0, 0]);

    let (mut g, army, chaos) = game(vec![soldiers(0, 5)], temple(CHAOS as u8));
    assert_eq!(visit(&mut g, army, chaos), [VisitEvent::Prayed(Prayer::Strange)]);
    // those without morale don't mind: the game only says it is enough
    let (mut g, army, temple) = game(vec![soldiers(skeletons, 5)], temple(0));
    assert_eq!(visit(&mut g, army, temple), [VisitEvent::Prayed(Prayer::Enough)]);
}

#[test]
fn pathfinders_lend_horses_for_a_week() {
    let hut = Content::Bonus(BonusSource::Pathfinders { terrain: SWAMP });
    let (mut g, army, hut) = game(vec![soldiers(0, 5), soldiers(1, 5)], hut);
    let cost = |g: &GameState, terrain| movement::army_move_cost(&g.army(army).unwrap().army, &tables().creatures, terrain);
    let usual = [cost(&g, SWAMP), cost(&g, SNOW)];
    let gave = [VisitEvent::Bonus { gifts: vec![(Boost::NativeLand(SWAMP), 1)], days: Some(7) }];
    assert_eq!(visit(&mut g, army, hut), gave);
    assert_eq!([cost(&g, SWAMP), cost(&g, SNOW)], [usual[0] - 50, usual[1]]);
    assert_eq!(visit(&mut g, army, hut), [VisitEvent::NothingMore]);
    // in a battle they are at home there too
    let enemy = g.add_army(None, at(1, 5), Army::of(&[Stack { creature: 0, count: 5 }]));
    let field = BattlefieldGrid::standard(CellSurface::default());
    let battle = BattleState::from_armies(g.army(army).unwrap(), g.army(enemy).unwrap(), &tables().creatures, field, 1).unwrap();
    g.remove_army(enemy);
    let swamp = battle.units().iter().filter(|u| u.is_native(SWAMP)).map(|u| (u.side, u.slot));
    assert_eq!(swamp.collect::<Vec<_>>(), [(Side::Attacker, Some(0)), (Side::Attacker, Some(1))]);

    // those who have joined since walk as they always did, and the army with them
    g.army_mut(army).unwrap().army.slots[2] = Some(soldiers(0, 1));
    assert_eq!(cost(&g, SWAMP), usual[0]);
    g.army_mut(army).unwrap().army.slots[2] = None;
    for day in 0..7 {
        assert_eq!(cost(&g, SWAMP), usual[0] - 50, "after {day} days");
        end_turn(&mut g, &tables(), &mut GlobalRandom::new(1));
    }
    assert_eq!(cost(&g, SWAMP), usual[0]);
}

#[test]
fn a_hero_walks_as_on_grass_with_horses() {
    let (mut g, army, hut) = game(vec![hero(&[])], Content::Bonus(BonusSource::Pathfinders { terrain: SWAMP }));
    visit(&mut g, army, hut);
    assert_eq!(movement::army_move_cost(&g.army(army).unwrap().army, &tables().creatures, SWAMP), 100);
}

#[test]
fn a_well_gives_once_a_day() {
    let (mut g, army, well) = game(vec![mage(), soldiers(0, 5)], Content::ManaWell { percent: 50 });
    let most = most_points(hero_in(&mut g, army, 0));
    hero_in(&mut g, army, 0).spell_points = 0;
    assert_eq!(visit(&mut g, army, well), [VisitEvent::Recharged { heroes: vec![0] }]);
    assert_eq!(hero_in(&mut g, army, 0).spell_points, most / 2);
    assert_eq!(visit(&mut g, army, well), [VisitEvent::NothingMore]);
    end_turn(&mut g, &tables(), &mut GlobalRandom::new(1));
    hero_in(&mut g, army, 0).spell_points = 0;
    assert_eq!(visit(&mut g, army, well), [VisitEvent::Recharged { heroes: vec![0] }]);

    let (mut g, army, well) = game(vec![soldiers(0, 5)], Content::ManaWell { percent: 50 });
    assert_eq!(visit(&mut g, army, well), [VisitEvent::NeedsHero]);
}

#[test]
fn a_vortex_rests_for_a_week() {
    let (mut g, army, vortex) = game(vec![mage(), mage()], Content::ManaVortex { days_left: 0 });
    let most = most_points(hero_in(&mut g, army, 0));
    assert_eq!(visit(&mut g, army, vortex), [VisitEvent::VortexChoice { object: vortex }]);
    assert!(mana::use_vortex(&mut g, army, vortex, 1));
    assert_eq!(hero_in(&mut g, army, 1).spell_points, most * 2);
    for _ in 0..7 {
        assert_eq!(visit(&mut g, army, vortex), [VisitEvent::NothingMore]);
        assert!(!mana::use_vortex(&mut g, army, vortex, 0));
        end_turn(&mut g, &tables(), &mut GlobalRandom::new(1));
    }
    assert!(mana::use_vortex(&mut g, army, vortex, 0));
}

/// Whatever the computer finds in these places, it takes it once and then has no reason to
/// come again the same day.
#[test]
fn the_computer_takes_what_it_wants_and_leaves() {
    let places = [
        academy(AcademyKind::Hut, &[LIFE_MAGIC]),
        academy(AcademyKind::School, &[LIFE_MAGIC, 5]),
        academy(AcademyKind::University, &[21, 23, 24, 26]),
        Content::KnowledgeTree { wants_gems: false },
        Content::KnowledgeTree { wants_gems: true },
        Content::ManaWell { percent: 80 },
        Content::ManaVortex { days_left: 0 },
        Content::Bonus(BonusSource::Temple { alignment: 0 }),
        Content::Bonus(BonusSource::Pathfinders { terrain: SWAMP }),
    ];
    for place in places {
        let (mut g, army, object) = game(vec![mage(), soldiers(0, 50)], place.clone());
        hero_in(&mut g, army, 0).spell_points = 0;
        let order = MapAi::new().next(&g, &tables());
        assert!(matches!(order, Some(Order::Walk { .. })), "it wants to go to {place:?}, not {order:?}");
        let before = g.clone();
        map_ai::visit(&mut g, army, object, &tables(), &mut GlobalRandom::new(1));
        assert_ne!(g, before, "{place:?}");
        assert!(g.players[0].resources.iter().all(|&r| r >= 0));
        assert_eq!(MapAi::new().next(&g, &tables()), None, "{place:?} again");
    }
}

#[test]
fn the_computer_learns_nothing_that_its_class_never_does() {
    let (mut g, army, hut) = game(vec![hero(&[])], academy(AcademyKind::Hut, &[LIFE_MAGIC]));
    let tables = Tables { skills: SkillTable::from_weights(|_, skill| i32::from(skill != usize::from(LIFE_MAGIC))), ..tables() };
    assert_eq!(MapAi::new().next(&g, &tables), None);
    assert_eq!(map_ai::visit(&mut g, army, hut, &tables, &mut GlobalRandom::new(1)), []);
}

#[test]
fn a_level_from_a_tree_has_its_skill_to_choose() {
    let (mut g, army, tree) = game(vec![hero(&[(1, 0)])], Content::KnowledgeTree { wants_gems: false });
    academies::use_tree(&mut g, army, tree, 0).unwrap();
    assert!(skills::next_choice(&mut g, &tables(), &mut GlobalRandom::new(1)).is_some());
    assert!(!bonuses::takers(&g.army(army).unwrap().army, BonusSource::Stables, &[]).is_empty());
}
