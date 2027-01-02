//! Places on the map where heroes learn: altars of knowledge, shrines of magic, libraries and
//! veterans' guilds. From the exe, see `decomp/teachers.md`.
//!
//! An altar and a school wait for the player's choice ([`VisitEvent::AltarChoice`],
//! [`VisitEvent::SchoolChoice`]); a shrine teaches everybody at once.

use h4_state::army::{ArmyId, Hero, Skill, Slot};
use h4_state::map::{Content, ObjectId};
use h4_state::GameState;

use crate::hero_stats::SKILLS;
use crate::magic::{self, SpellInfo};
use crate::objects::VisitEvent;
use crate::random::GlobalRandom;
use crate::skills::{learn_from_teacher, next_step, primary_of};
use crate::tables::Tables;
use crate::towns;

/// What a school takes for each hero, in gold (`304540`).
pub const SCHOOL_FEE: i32 = 2000;

/// Primary skills from this one on are schools of magic.
pub(crate) const FIRST_MAGIC: u8 = 4;

/// `Hero::taught_in` counts by building of a town; most places on the map have just one lesson.
pub(crate) const LESSON: usize = 0;

/// Why a hero can't be taught.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LessonError {
    /// No living hero there, or one who has nothing to learn here.
    NotAPupil,
    TooExpensive,
}

impl std::fmt::Display for LessonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LessonError::NotAPupil => "this hero has nothing to learn here",
            LessonError::TooExpensive => "not enough gold",
        })
    }
}

impl std::error::Error for LessonError {}

/// The school with this name in the game's files (`35b8d0`, `4c9b40`), with the skills the map
/// gives it, or its usual ones. The other kinds are in [`crate::academies`].
pub fn school(kind: &str, stored: Option<[u64; 2]>) -> Option<Content> {
    let magic = match kind {
        "library" => true,
        "war_institute" => false,
        _ => return None,
    };
    let usual = (0..SKILLS.len() as u8).filter(|&s| (primary_of(s) >= FIRST_MAGIC) == magic).fold(0, |set, s| set | 1 << s);
    let [otherwise, first] = stored.unwrap_or([usual, 0]);
    Some(Content::School { first, otherwise })
}

/// What an altar of a primary skill teaches a hero (`2d220`): that skill, or if the hero has
/// it, the first step it can take in the skill or in those that belong to it.
pub fn altar_lesson(hero: &Hero, primary: u8) -> Option<Skill> {
    if !hero.skills.contains_key(&primary) {
        return next_step(hero, primary);
    }
    (0..SKILLS.len() as u8).filter(|&s| primary_of(s) == primary).find_map(|s| next_step(hero, s))
}

/// The steps a school may choose from for a hero (`4cb400`): only in skills it has already.
fn school_lessons(hero: &Hero, first: u64, otherwise: u64) -> Vec<Skill> {
    let from = |set: u64| -> Vec<Skill> {
        hero.skills.keys().filter(|&&s| set >> s & 1 == 1).filter_map(|&s| next_step(hero, s)).collect()
    };
    let lessons = from(first);
    if lessons.is_empty() { from(otherwise) } else { lessons }
}

fn can_be_taught(hero: &Hero, object: ObjectId, content: &Content, spells: &[SpellInfo]) -> bool {
    match *content {
        _ if hero.dead => false,
        Content::Teacher { skill } => altar_lesson(hero, skill).is_some(),
        Content::Shrine { spell } => magic::can_learn(hero, spell, spells),
        Content::School { first, otherwise } => {
            !hero.taught_in.contains(&(object, LESSON)) && !school_lessons(hero, first, otherwise).is_empty()
        }
        _ => false,
    }
}

/// The slots of the heroes who would learn something from this object. Empty for everything
/// that doesn't teach.
pub fn pupils(state: &GameState, army: ArmyId, object: ObjectId, tables: &Tables) -> Vec<usize> {
    let (Some(army), Some(object)) = (state.army(army), state.object(object)) else { return Vec::new() };
    let is_pupil = |member: &Option<Slot>| match member {
        Some(Slot::Hero(hero)) => can_be_taught(hero, object.id, &object.content, &tables.spells),
        _ => false,
    };
    (0..army.army.slots.len()).filter(|&slot| is_pupil(&army.army.slots[slot])).collect()
}

/// An army with a living hero has come to a place that teaches.
pub(crate) fn visit(state: &mut GameState, army: ArmyId, object: ObjectId, tables: &Tables) -> Vec<VisitEvent> {
    let pupils = pupils(state, army, object, tables);
    match state.object(object).map(|o| &o.content) {
        Some(&Content::Shrine { spell }) => {
            for &slot in &pupils {
                if let Some(hero) = hero_mut(state, army, slot) {
                    hero.spells.insert(spell);
                }
            }
            if pupils.is_empty() {
                return vec![VisitEvent::NobodyLearns { spell: Some(spell) }];
            }
            pupils.into_iter().map(|hero_slot| VisitEvent::SpellLearned { hero_slot, spell }).collect()
        }
        _ if pupils.is_empty() => vec![VisitEvent::NobodyLearns { spell: None }],
        // the game asks even if there is only one hero
        Some(Content::Teacher { .. }) => vec![VisitEvent::AltarChoice { object }],
        Some(Content::School { .. }) => vec![VisitEvent::SchoolChoice { object }],
        _ => Vec::new(),
    }
}

pub(crate) fn hero_mut(state: &mut GameState, army: ArmyId, slot: usize) -> Option<&mut Hero> {
    match state.army_mut(army)?.army.slots.get_mut(slot)? {
        Some(Slot::Hero(hero)) => Some(hero),
        _ => None,
    }
}

/// The chosen hero learns from an altar, and the altar is gone.
pub fn use_altar(
    state: &mut GameState,
    army: ArmyId,
    object: ObjectId,
    slot: usize,
    rng: &mut GlobalRandom,
) -> Result<Skill, LessonError> {
    let Some(&Content::Teacher { skill }) = state.object(object).map(|o| &o.content) else {
        return Err(LessonError::NotAPupil);
    };
    let hero = hero_mut(state, army, slot).filter(|h| !h.dead).ok_or(LessonError::NotAPupil)?;
    let lesson = altar_lesson(hero, skill).ok_or(LessonError::NotAPupil)?;
    learn_from_teacher(hero, lesson, rng);
    state.remove_object(object);
    Ok(lesson)
}

/// The chosen hero pays and gets better in one of its skills, whichever comes (`4c9ee0`). In
/// the game the player marks several heroes and pays for all of them together; here each
/// comes by itself.
pub fn attend_school(
    state: &mut GameState,
    army: ArmyId,
    object: ObjectId,
    slot: usize,
    tables: &Tables,
    rng: &mut GlobalRandom,
) -> Result<Skill, LessonError> {
    let color = state.army(army).and_then(|a| a.owner).ok_or(LessonError::NotAPupil)?;
    let Some(&Content::School { first, otherwise }) = state.object(object).map(|o| &o.content) else {
        return Err(LessonError::NotAPupil);
    };
    if !pupils(state, army, object, tables).contains(&slot) {
        return Err(LessonError::NotAPupil);
    }
    towns::pay(state, color, &[SCHOOL_FEE, 0, 0, 0, 0, 0, 0]).map_err(|_| LessonError::TooExpensive)?;
    let hero = hero_mut(state, army, slot).ok_or(LessonError::NotAPupil)?;
    let lessons = school_lessons(hero, first, otherwise);
    // not empty: the hero is one of the pupils
    let lesson = lessons[rng.next() as usize % lessons.len()];
    learn_from_teacher(hero, lesson, rng);
    hero.taught_in.insert((object, LESSON));
    Ok(lesson)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hero(skills: &[(u8, u8)]) -> Hero {
        Hero { skills: skills.iter().copied().collect(), ..Hero::new(0, true) }
    }

    #[test]
    fn an_altar_teaches_its_skill_and_then_what_belongs_to_it() {
        let lesson = |skills: &[(u8, u8)], primary| altar_lesson(&hero(skills), primary).map(|s| (s.skill, s.mastery));
        // combat is 1; the three that belong to it are 12..=14
        assert_eq!(lesson(&[], 1), Some((1, 0)));
        assert_eq!(lesson(&[(1, 0)], 1), Some((1, 1)));
        // tactics can't grow without offense and defense: offense comes first
        assert_eq!(lesson(&[(0, 1)], 0), Some((9, 0)));
        // a hero with five primary skills has no room for a sixth one
        let five = [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0)];
        assert_eq!(lesson(&five, 5), None);
        let all: Vec<(u8, u8)> = [1, 12, 13, 14].iter().map(|&s| (s, 4)).collect();
        assert_eq!(lesson(&all, 1), None);
    }

    #[test]
    fn schools_teach_what_a_hero_has() {
        let Some(Content::School { first, otherwise }) = school("library", None) else { panic!("a library is a school") };
        let pupil = hero(&[(1, 0), (4, 0), (21, 0)]);
        // combat is not for a library, and life magic needs its healing first
        let skills: Vec<u8> = school_lessons(&pupil, first, otherwise).iter().map(|s| s.skill).collect();
        assert!(!skills.is_empty() && skills.iter().all(|s| [4, 21].contains(s)), "{skills:?}");
        // the set that is tried first wins
        let combat = school_lessons(&pupil, 1 << 1, otherwise);
        assert_eq!(combat, [Skill { skill: 1, mastery: 1 }]);
        assert!(school("magic_university", None).is_none(), "that one teaches new skills");
    }
}
