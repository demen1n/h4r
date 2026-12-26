//! The skills a hero is offered and learns, compared with the original code
//! (`tools/testbench/hero_skills.py`).
use std::collections::BTreeMap;

use h4_rules::heroes::BASE_CLASSES;
use h4_rules::random::GlobalRandom;
use h4_rules::skills::{best_class, choose_alone, class_score, lowest_level, offer, SkillTable};
use h4_state::army::{Hero, Skill};

const VECTORS: &str = include_str!("hero_skills_vectors.tsv");

/// The made-up weights of the bench.
fn table() -> SkillTable {
    SkillTable::from_weights(|class, skill| ((class * 7 + skill * 5 + class * skill) % 6) as i32)
}

fn pairs(text: &str) -> Vec<(u8, u8)> {
    if text == "-" {
        return Vec::new();
    }
    let pair = |s: &str| s.split_once(':').map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap()));
    text.split(',').map(|s| pair(s).unwrap()).collect()
}

fn skills(text: &str) -> BTreeMap<u8, u8> {
    pairs(text).into_iter().collect()
}

/// The hero of `<class> <level> <last offered> <skills>`.
fn hero(f: &[&str]) -> Hero {
    let class = f[0].parse().unwrap();
    let mut hero = Hero::new(0, true);
    if class < BASE_CLASSES.len() {
        hero.class = class;
    } else {
        hero.advanced_class = Some(class);
    }
    hero.level = f[1].parse().unwrap();
    hero.combat_offered_at = f[2].parse().unwrap();
    hero.skills = skills(f[3]);
    hero
}

/// The lines of one kind: what goes in and what the game answers.
fn lines(kind: &str) -> Vec<(Vec<&'static str>, Vec<&'static str>)> {
    let of_kind = VECTORS.lines().filter_map(|l| l.strip_prefix(kind)?.split_once(" -> "));
    let lines: Vec<_> = of_kind.map(|(a, b)| (a.split_whitespace().collect(), b.split_whitespace().collect())).collect();
    assert!(!lines.is_empty(), "no lines of {kind:?}");
    lines
}

#[test]
fn offered_skills() {
    let table = table();
    for (input, expected) in lines("offer ") {
        let mut rng = GlobalRandom::new(input[0].parse().unwrap());
        let mut hero = hero(&input[1..]);
        let allowed = u64::from_str_radix(input[5], 16).unwrap();
        let level = hero.level;
        let offered = offer(&mut hero, level, allowed, &table, &mut rng);
        let expected_skills: Vec<Skill> = pairs(expected[0]).into_iter().map(|(skill, mastery)| Skill { skill, mastery }).collect();
        assert_eq!(offered, expected_skills, "{input:?}");
        assert_eq!(hero.combat_offered_at.to_string(), expected[1], "{input:?}");
        assert_eq!(rng.state.to_string(), expected[2], "the rolls of {input:?}");
    }
}

/// Levels gained without a player: the level by the experience, a skill for each.
#[test]
fn raised_levels() {
    use h4_rules::battle::rewards::level_for_experience;
    let table = table();
    for (input, expected) in lines("raise ") {
        let mut rng = GlobalRandom::new(input[0].parse().unwrap());
        let mut hero = hero(&input[1..]);
        let allowed = u64::from_str_radix(input[5], 16).unwrap();
        let level = level_for_experience(input[6].parse().unwrap()).max(hero.level);
        hero.skill_choices = level - hero.level;
        hero.level = level;
        // The bench ran the exe without the spells that skills bring; a hero who knows all
        // spells gets none and rolls nothing for them.
        hero.spells = (0..=u8::MAX).collect();
        choose_alone(&mut hero, allowed, &table, &mut rng);
        assert_eq!(hero.skill_choices, 0);
        assert_eq!(hero.level.to_string(), expected[0], "{input:?}");
        assert_eq!(hero.skills, skills(expected[2]), "{input:?}");
        assert_eq!(hero.combat_offered_at.to_string(), expected[3], "{input:?}");
        assert_eq!(rng.state.to_string(), expected[4], "the rolls of {input:?}");
    }
}

#[test]
fn classes_of_skills() {
    for (input, expected) in lines("class ") {
        let skills = skills(input[0]);
        let best = best_class(&skills).map_or("-1".into(), |c| c.to_string());
        assert_eq!(best, expected[0], "{input:?}");
        for (class, score) in expected[1].split(',').enumerate() {
            assert_eq!(class_score(class, &skills).to_string(), score, "class {class} of {input:?}");
        }
    }
}

#[test]
fn lowest_levels() {
    for (input, expected) in lines("lowest ") {
        let level: i32 = (expected[0].parse::<u32>().unwrap() as i32).max(0);
        assert_eq!(lowest_level(input[0].parse().unwrap(), &skills(input[1])), level as u32, "{input:?}");
    }
}

/// A person's hero waits with an offer that a saved game keeps; a neutral one has chosen.
#[test]
fn choices_of_people_and_others() {
    use h4_rules::skills::{choose, next_choice};
    use h4_rules::tables::Tables;
    use h4_state::army::{Army, Slot};
    use h4_state::{map::AdventureMap, GameState, Player, Pos};

    let player = Player { color: 0, team: 0, human: true, resources: [0; 7], gold_fraction: 0, alive: true };
    let mut state = GameState::new(AdventureMap::new(4, 1), vec![player]);
    // one step away from a crusader: tactics and life magic
    let hero = Hero { level: 12, skill_choices: 1, skills: skills("0:3,4:2,9:1,21:2"), ..Hero::new(0, true) };
    let army = |hero: &Hero| {
        let mut army = Army::default();
        army.slots[2] = Some(Slot::Hero(hero.clone()));
        army
    };
    let own = state.add_army(Some(0), Pos { level: 0, row: 0, col: 1 }, army(&hero));
    let neutral = state.add_army(None, Pos { level: 0, row: 2, col: 1 }, army(&hero));
    let hero_of = |state: &GameState, id| state.army(id).unwrap().army.heroes().next().unwrap().clone();
    let tables = Tables { skills: table(), ..Tables::default() };
    let mut rng = GlobalRandom::new(5);

    assert_eq!(next_choice(&mut state, &tables, &mut rng), Some((own, 2)));
    assert_eq!(hero_of(&state, neutral).skill_choices, 0);
    let offered = hero_of(&state, own).offered;
    assert_eq!(offered.len(), 3);
    // looking again rolls nothing
    let before = rng.state;
    assert_eq!(next_choice(&mut state, &tables, &mut rng), Some((own, 2)));
    assert_eq!((hero_of(&state, own).offered, rng.state), (offered.clone(), before));

    assert!(choose(&mut state, own, 2, 3, &mut rng).is_err());
    let learned = choose(&mut state, own, 2, 0, &mut rng).unwrap();
    let hero = hero_of(&state, own);
    assert_eq!(hero.skills.get(&offered[0].skill), Some(&offered[0].mastery));
    assert_eq!((learned.new_class, hero.advanced_class, hero.class), (Some(11), Some(11), 0));
    assert_eq!(next_choice(&mut state, &tables, &mut rng), None);
}
