//! Places on the map that give heroes what they don't have yet: huts, schools and universities
//! teach new skills, a tree of knowledge gives a whole level. From the exe, see
//! `decomp/academies.md`. Places that make the skills a hero has better are in
//! [`crate::teachers`].
//!
//! All of them wait for the player's choice ([`VisitEvent::AcademyChoice`],
//! [`VisitEvent::TreeChoice`]).

use h4_state::army::{ArmyId, Hero, Skill, Slot};
use h4_state::map::{Academy, AcademyKind, Content, ObjectId};
use h4_state::{GameState, Resources};

use crate::battle::outcome::raise_level;
use crate::battle::rewards::{experience_for_level, LAST_LEVEL};
use crate::hero_stats::SKILLS;
use crate::objects::VisitEvent;
use crate::random::GlobalRandom;
use crate::skills::{learn_from_teacher, meets, primary_count, primary_of, requirements, MAX_PRIMARY, PRIMARY};
use crate::teachers::{hero_mut, FIRST_MAGIC, LESSON, SCHOOL_FEE};
use crate::towns;

/// What a tree of knowledge wants for a level, from each hero (`75eb0`).
const TREE_GOLD: Resources = [2500, 0, 0, 0, 0, 0, 0];
const TREE_GEMS: Resources = [0, 0, 0, 0, 0, 0, 5];

/// The names of the game's files: what they are, and whether they teach magic.
const ACADEMIES: [(&str, AcademyKind, bool); 6] = [
    ("magic_university", AcademyKind::University, true),
    ("war_college", AcademyKind::University, false),
    ("school_of_magic", AcademyKind::School, true),
    ("school_of_war", AcademyKind::School, false),
    ("witchs_hut", AcademyKind::Hut, true),
    ("beastmasters_hut", AcademyKind::Hut, false),
];

/// Why a hero can't take a lesson.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LessonError {
    /// Nobody there who can learn.
    NoHero,
    /// The hero knows it already.
    Known,
    /// The hero has had this lesson, or its only one in this school.
    TakenHere,
    /// Five primary skills are as many as a hero can have.
    NoRoom,
    /// This skill is needed first, and it isn't taught here instead.
    Needs(Skill),
    TooExpensive,
}

impl std::fmt::Display for LessonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LessonError::NoHero => "nobody here can learn that",
            LessonError::Known => "the hero knows this already",
            LessonError::TakenHere => "the hero has already learnt here",
            LessonError::NoRoom => "the hero has no room for another primary skill",
            LessonError::Needs(_) => "the hero has to learn something else first",
            LessonError::TooExpensive => "the player can't pay for it",
        })
    }
}

impl std::error::Error for LessonError {}

/// One lesson as it is for one hero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lesson {
    /// What the hero would learn. In a university it may be something simpler than `taught`.
    pub skill: Skill,
    /// What the place teaches here.
    pub taught: u8,
    /// Whether the hero can learn it. Money is not looked at.
    pub open: Result<(), LessonError>,
}

/// The skills of a place when the game begins (`18be40`, `41a250`, `366660`).
///
/// `stored` are the two sets of the map, if it has any: what may be taught, and what is to be
/// taken first. `allowed` are the skills of the whole map. Each choice rolls once. `None`: this
/// object teaches nothing new.
pub fn draw(type_name: &str, major: &str, stored: Option<[u64; 2]>, allowed: u64, rng: &mut GlobalRandom) -> Option<Content> {
    if type_name == "tree_of_knowledge" {
        // `76950`
        return Some(Content::KnowledgeTree { wants_gems: rng.next() & 1 == 1 });
    }
    if type_name != "school" {
        return None;
    }
    let &(_, kind, magic) = ACADEMIES.iter().find(|(name, ..)| *name == major)?;
    let all = (1 << SKILLS.len()) - 1;
    let allowed = allowed & all;
    // a university is about secondary skills, the others about primary ones
    let primary = kind != AcademyKind::University;
    let usual = (0..SKILLS.len() as u8)
        .filter(|&s| (s < PRIMARY) == primary && (primary_of(s) >= FIRST_MAGIC) == magic)
        .fold(0u64, |set, s| set | 1 << s);
    let [own, first] = stored.unwrap_or([usual, 0]).map(|set| set & all);
    let mut skills = Vec::new();
    for _ in 0..lessons_in(kind) {
        let taken = skills.iter().fold(0u64, |set, &s: &u8| set | 1 << s);
        // the first of these that has something left
        let choice = [own & allowed, own, allowed, usual].map(|set| set & !taken);
        let choice = choice.into_iter().find(|&set| set != 0).unwrap_or(0);
        let first = first & !taken;
        skills.push(pick(if first != 0 { first } else { choice }, rng)?);
    }
    Some(Content::Academy(Academy { kind, magic, skills }))
}

fn lessons_in(kind: AcademyKind) -> usize {
    match kind {
        AcademyKind::Hut => 1,
        AcademyKind::School => 2,
        AcademyKind::University => 4,
    }
}

/// Any of a set of skills (`43d080`).
fn pick(set: u64, rng: &mut GlobalRandom) -> Option<u8> {
    let skills: Vec<u8> = (0..SKILLS.len() as u8).filter(|&s| set >> s & 1 == 1).collect();
    if skills.is_empty() { None } else { Some(skills[rng.below(skills.len())]) }
}

/// What a lesson costs, in gold: huts take nothing.
pub fn fee(kind: AcademyKind) -> i32 {
    if kind == AcademyKind::Hut { 0 } else { SCHOOL_FEE }
}

/// What a tree of knowledge wants from each hero.
pub fn tree_price(wants_gems: bool) -> Resources {
    if wants_gems { TREE_GEMS } else { TREE_GOLD }
}

/// All the lessons of a place, as they are for a living hero.
pub fn lessons(hero: &Hero, object: ObjectId, academy: &Academy) -> Vec<Lesson> {
    if academy.kind == AcademyKind::University {
        return university_lessons(hero, object, &academy.skills);
    }
    let been = academy.kind == AcademyKind::School && hero.taught_in.contains(&(object, LESSON));
    let lesson = |&taught: &u8| {
        let open = if been {
            Err(LessonError::TakenHere)
        } else if hero.skills.contains_key(&taught) {
            Err(LessonError::Known)
        } else if primary_count(&hero.skills) >= MAX_PRIMARY {
            Err(LessonError::NoRoom)
        } else {
            Ok(())
        };
        Lesson { skill: Skill { skill: taught, mastery: 0 }, taught, open }
    };
    academy.skills.iter().map(lesson).collect()
}

/// A university has something simpler for a hero who isn't ready for a skill (`43e6b0`,
/// `43fc80`). Each of its four lessons can be taken once.
fn university_lessons(hero: &Hero, object: ObjectId, skills: &[u8]) -> Vec<Lesson> {
    let taken = |lesson: usize| hero.taught_in.contains(&(object, lesson));
    let basic = |skill| Skill { skill, mastery: 0 };
    // `None` for the lessons that are over
    let mut offered: Vec<Option<Skill>> = skills.iter().enumerate().map(|(i, &s)| (!taken(i)).then_some(basic(s))).collect();
    // One after the other: what the first lessons have become counts for the later ones.
    for lesson in 0..offered.len() {
        if let Some(skill) = offered[lesson] {
            offered[lesson] = Some(simpler(hero, skill, &mut offered));
        }
    }
    let known = |s: Skill| hero.skills.get(&s.skill).is_some_and(|&m| m >= s.mastery);
    let lesson = |(offered, &taught): (Option<Skill>, &u8)| {
        let skill = offered.unwrap_or(basic(taught));
        let open = if offered.is_none() {
            Err(LessonError::TakenHere)
        } else if known(skill) {
            Err(LessonError::Known)
        } else if has_no_room(hero, skill.skill) {
            Err(LessonError::NoRoom)
        } else if let Some(&needed) = requirements(skill.skill, skill.mastery).first().filter(|_| !meets(&hero.skills, skill)) {
            Err(LessonError::Needs(needed))
        } else {
            Ok(())
        };
        Lesson { skill, taught, open }
    };
    offered.into_iter().zip(skills).map(lesson).collect()
}

/// The skill belongs to a primary one the hero hasn't got, and can't get any more.
fn has_no_room(hero: &Hero, skill: u8) -> bool {
    !hero.skills.contains_key(&primary_of(skill)) && primary_count(&hero.skills) >= MAX_PRIMARY
}

/// What a university teaches the hero instead of `wanted` (`43e530`): the first thing that is
/// missing for it, and for that again, unless another lesson teaches it already.
fn simpler(hero: &Hero, mut wanted: Skill, offered: &mut [Option<Skill>]) -> Skill {
    if has_no_room(hero, wanted.skill) {
        return wanted;
    }
    while !meets(&hero.skills, wanted) && hero.skills.get(&wanted.skill).is_none_or(|&m| m < wanted.mastery) {
        let free = requirements(wanted.skill, wanted.mastery).into_iter().find(|&needed| !is_taught(hero, needed, offered));
        let Some(needed) = free else { break };
        wanted = needed;
    }
    wanted
}

/// Whether one of the lessons is about `needed`, and stays so for this hero.
fn is_taught(hero: &Hero, needed: Skill, offered: &mut [Option<Skill>]) -> bool {
    for lesson in (0..offered.len()).rev() {
        if offered[lesson] == Some(needed) {
            offered[lesson] = Some(simpler(hero, needed, offered));
            if offered[lesson] == Some(needed) {
                return true;
            }
        }
    }
    false
}

/// What a tree of knowledge can do for a hero. It helps each one once (`75730`).
fn can_grow(hero: &Hero, tree: ObjectId) -> Result<(), LessonError> {
    if hero.taught_in.contains(&(tree, LESSON)) {
        return Err(LessonError::TakenHere);
    }
    if hero.level >= LAST_LEVEL { Err(LessonError::NoRoom) } else { Ok(()) }
}

/// The slots of the living heroes who can take a lesson in this place, or a level from this
/// tree. Empty for every other object.
pub fn pupils(state: &GameState, army: ArmyId, object: ObjectId) -> Vec<usize> {
    let (Some(army), Some(object)) = (state.army(army), state.object(object)) else { return Vec::new() };
    let gains = |hero: &Hero| match &object.content {
        Content::Academy(academy) => lessons(hero, object.id, academy).iter().any(|lesson| lesson.open.is_ok()),
        Content::KnowledgeTree { .. } => can_grow(hero, object.id).is_ok(),
        _ => false,
    };
    let is_pupil = |slot: &usize| matches!(&army.army.slots[*slot], Some(Slot::Hero(h)) if !h.dead && gains(h));
    (0..army.army.slots.len()).filter(is_pupil).collect()
}

/// An army with a living hero has come.
pub(crate) fn visit(state: &GameState, army: ArmyId, object: ObjectId) -> VisitEvent {
    if pupils(state, army, object).is_empty() {
        return VisitEvent::NobodyLearns { spell: None };
    }
    match state.object(object).map(|o| &o.content) {
        Some(Content::KnowledgeTree { .. }) => VisitEvent::TreeChoice { object },
        _ => VisitEvent::AcademyChoice { object },
    }
}

/// The hero in a slot takes one of the lessons, and pays for it.
///
/// In the game the player marks several heroes in a hut, and they drink together; here each
/// comes by itself.
pub fn take_lesson(
    state: &mut GameState,
    army: ArmyId,
    object: ObjectId,
    slot: usize,
    lesson: usize,
    rng: &mut GlobalRandom,
) -> Result<Skill, LessonError> {
    let Some(Content::Academy(academy)) = state.object(object).map(|o| &o.content) else { return Err(LessonError::NoHero) };
    let kind = academy.kind;
    let hero = living_hero(state, army, slot)?;
    let chosen = lessons(hero, object, academy).get(lesson).copied().ok_or(LessonError::NoHero)?;
    chosen.open?;
    pay(state, army, [fee(kind), 0, 0, 0, 0, 0, 0])?;
    let hero = hero_mut(state, army, slot).ok_or(LessonError::NoHero)?;
    learn_from_teacher(hero, chosen.skill, rng);
    match kind {
        AcademyKind::Hut => {}
        AcademyKind::School => _ = hero.taught_in.insert((object, LESSON)),
        AcademyKind::University => _ = hero.taught_in.insert((object, lesson)),
    }
    Ok(chosen.skill)
}

/// The hero in a slot buries what the tree wants, and has the next level at once. What it had
/// learnt towards that level is kept (`32c3b0`). Returns the new level.
pub fn use_tree(state: &mut GameState, army: ArmyId, object: ObjectId, slot: usize) -> Result<u32, LessonError> {
    let Some(&Content::KnowledgeTree { wants_gems }) = state.object(object).map(|o| &o.content) else {
        return Err(LessonError::NoHero);
    };
    can_grow(living_hero(state, army, slot)?, object)?;
    pay(state, army, tree_price(wants_gems))?;
    let hero = hero_mut(state, army, slot).ok_or(LessonError::NoHero)?;
    let (begun, next) = (experience_for_level(hero.level), experience_for_level(hero.level + 1));
    // a hero whose experience doesn't make up its level yet only gets what is missing
    hero.experience = hero.experience.max(begun).saturating_add(next - begun);
    raise_level(hero);
    hero.taught_in.insert((object, LESSON));
    Ok(hero.level)
}

fn living_hero(state: &GameState, army: ArmyId, slot: usize) -> Result<&Hero, LessonError> {
    match state.army(army).and_then(|a| a.army.slots.get(slot)) {
        Some(Some(Slot::Hero(hero))) if !hero.dead => Ok(hero),
        _ => Err(LessonError::NoHero),
    }
}

fn pay(state: &mut GameState, army: ArmyId, price: Resources) -> Result<(), LessonError> {
    let color = state.army(army).and_then(|a| a.owner).ok_or(LessonError::NoHero)?;
    towns::pay(state, color, &price).map_err(|_| LessonError::TooExpensive)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIFE: u8 = 4;
    const HERE: ObjectId = ObjectId(7);
    const ALL: u64 = u64::MAX;

    fn hero(skills: &[(u8, u8)]) -> Hero {
        Hero { skills: skills.iter().copied().collect(), ..Hero::new(0, true) }
    }

    fn skills_of(major: &str, stored: Option<[u64; 2]>, allowed: u64, seed: u32) -> Vec<u8> {
        match draw("school", major, stored, allowed, &mut GlobalRandom::new(seed)) {
            Some(Content::Academy(academy)) => academy.skills,
            other => panic!("{major} became {other:?}"),
        }
    }

    #[test]
    fn every_place_draws_skills_of_its_kind() {
        for seed in 0..200 {
            for (major, kind, magic) in ACADEMIES {
                let skills = skills_of(major, None, ALL, seed);
                assert_eq!(skills.len(), lessons_in(kind));
                for (i, &s) in skills.iter().enumerate() {
                    assert!(!skills[..i].contains(&s), "{major} teaches {skills:?}");
                    assert_eq!((s < PRIMARY, primary_of(s) >= FIRST_MAGIC), (kind != AcademyKind::University, magic));
                }
            }
        }
        assert_eq!(draw("school", "library", None, ALL, &mut GlobalRandom::new(1)), None);
    }

    #[test]
    fn the_map_has_its_say() {
        for seed in 0..50 {
            // what is to be taken first is taken, whether the map allows it or not
            let skills = skills_of("school_of_magic", Some([0b1_1111_0000, 1 << 6]), 0b11_0000, seed);
            assert_eq!(skills[0], 6);
            assert!([4, 5].contains(&skills[1]), "the second one is allowed: {skills:?}");
            // nothing of its own is allowed: its own all the same
            assert!((4..9).contains(&skills_of("witchs_hut", None, 0b1111, seed)[0]));
            // the map has left it nothing: anything that is allowed
            assert_eq!(skills_of("witchs_hut", Some([0, 0]), 1 << 20, seed), [20]);
            // one of its own, and then three of the others
            let skills = skills_of("war_college", Some([1 << 9, 0]), 0b1111 << 9, seed);
            let mut sorted = skills.clone();
            sorted.sort_unstable();
            assert_eq!((skills[0], sorted), (9, vec![9, 10, 11, 12]));
        }
    }

    #[test]
    fn a_school_has_one_lesson_for_each_hero() {
        let school = Academy { kind: AcademyKind::School, magic: true, skills: vec![LIFE, 5] };
        let open = |hero: &Hero| lessons(hero, HERE, &school).iter().map(|l| l.open).collect::<Vec<_>>();
        let mut pupil = hero(&[(LIFE, 0)]);
        assert_eq!(open(&pupil), [Err(LessonError::Known), Ok(())]);
        pupil.taught_in.insert((HERE, LESSON));
        assert_eq!(open(&pupil), [Err(LessonError::TakenHere); 2]);
        let full = hero(&[(0, 0), (1, 0), (2, 0), (3, 0), (8, 0)]);
        assert_eq!(open(&full), [Err(LessonError::NoRoom); 2]);
    }

    #[test]
    fn a_university_begins_with_what_is_missing() {
        // healing (21), the first skill of life magic, and three that don't matter
        let of = |hero: &Hero, skills: &[u8]| {
            let academy = Academy { kind: AcademyKind::University, magic: true, skills: skills.to_vec() };
            let lessons = lessons(hero, HERE, &academy);
            lessons.iter().map(|l| ((l.skill.skill, l.skill.mastery), l.open)).collect::<Vec<_>>()
        };
        let needs = |skill, mastery| Err(LessonError::Needs(Skill { skill, mastery }));
        let novice = hero(&[(1, 0)]);
        assert_eq!(of(&novice, &[21]), [((LIFE, 0), Ok(()))], "life magic comes before healing");
        // one lesson is enough for the same need; the other one has to wait
        assert_eq!(of(&novice, &[21, 23]), [((LIFE, 0), Ok(())), ((23, 0), needs(LIFE, 0))]);
        let priest = hero(&[(LIFE, 0)]);
        // Spirituality (22) needs advanced life magic, and that needs healing.
        assert_eq!(of(&priest, &[22]), [((21, 0), Ok(()))]);
        assert_eq!(of(&priest, &[22, 21])[1], ((21, 0), Ok(())));
        let full = hero(&[(0, 0), (1, 0), (2, 0), (3, 0), (8, 0)]);
        assert_eq!(of(&full, &[21]), [((21, 0), Err(LessonError::NoRoom))]);
        let mut pupil = hero(&[(LIFE, 0)]);
        pupil.taught_in.insert((HERE, 0));
        // what it learnt first was life magic: the lesson is over, though healing is still unknown
        assert_eq!(of(&pupil, &[21, 23]), [((21, 0), Err(LessonError::TakenHere)), ((23, 0), Ok(()))]);
    }
}
