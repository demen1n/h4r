//! Places of the map that teach new skills (huts, schools, universities): the window, and the
//! words of the game for them and for other places of the same sort.
//!
//! The game has a picture window for the universities (`43da30`) and dialogs for the others;
//! this is a plain one for all of them, with the game's texts.

use h4_rules::academies::{self, Lesson, LessonError};
use h4_rules::bonuses::{PATHFINDERS, TEMPLES};
use h4_rules::mana;
use h4_state::army::{ArmyId, BonusSource, Hero, Skill, Slot};
use h4_state::map::{Academy, AcademyKind, Content, MapObject, ObjectId};
use h4_ui::{Align, Ink, Ui};
use macroquad::prelude::{vec2, Rect, GRAY, LIGHTGRAY, WHITE, YELLOW};

use crate::portraits::{PortraitSize, Portraits};
use crate::texts::{with_capital, Texts};
use crate::windows::{hero_name, text_button, Scene, WindowOrder, BUTTON, HOVERED, PANEL};

/// The kind and the variety of a place in the game's table of texts (`Texts::object`).
fn words_of(content: &Content) -> Option<(&'static str, &'static str)> {
    let found = |list: &[(&'static str, u8)], terrain| list.iter().find(|(_, t)| *t == terrain).map(|(name, _)| *name);
    Some(match content {
        Content::Academy(a) => {
            let varieties = match a.kind {
                AcademyKind::Hut => ["beastmasters_hut", "witchs_hut"],
                AcademyKind::School => ["school_of_war", "school_of_magic"],
                AcademyKind::University => ["war_college", "magic_university"],
            };
            ("school", varieties[usize::from(a.magic)])
        }
        Content::KnowledgeTree { .. } => ("tree_of_knowledge", ""),
        Content::ManaVortex { .. } => ("mana_recharger", "mana_vortex"),
        Content::ManaWell { percent } => ("mana_recharger", mana::well_name(*percent)?),
        Content::Bonus(BonusSource::Temple { alignment }) => ("temple", TEMPLES.get(usize::from(*alignment))?),
        Content::Bonus(BonusSource::Pathfinders { terrain }) => ("pathfinder", found(&PATHFINDERS, *terrain)?),
        _ => return None,
    })
}

/// Whether the game has words for such a place, so that what happens there can be told.
pub fn can_speak(content: &Content) -> bool {
    words_of(content).is_some()
}

/// The name of the place, and what it says: `key` is `initial`, `empty` and so on. What the
/// variety doesn't say, all of its kind say together.
pub fn speech(object: &MapObject, key: &str, scene: &Scene, texts: &Texts) -> Option<(String, String)> {
    let (kind, variety) = words_of(&object.content)?;
    let of = |key: &str| texts.find_object(kind, variety, key).or_else(|| texts.find_object(kind, "", key));
    let name = of("name").unwrap_or("?").to_string();
    let mut text = of(key).unwrap_or(key).replace("%object_name", &name);
    match &object.content {
        Content::ManaWell { percent } => text = text.replace("%percentage", &format!("{percent}%")),
        Content::Academy(academy) => {
            if let Some(&skill) = academy.skills.first() {
                text = text.replace("%skill_name", scene.tables.skills.name(Skill { skill, mastery: 0 }));
            }
        }
        _ => {}
    }
    Some((name, text))
}

/// The name of a tree of knowledge, and how it asks for its price.
pub fn tree_question(object: &MapObject, wants_gems: bool, scene: &Scene, texts: &Texts) -> (String, String) {
    let price = academies::tree_price(wants_gems);
    let wanted = if wants_gems { format!("{} {}", price[6], texts.get("gems")) } else { format!("{} {}", price[0], texts.get("gold")) };
    let (name, text) = speech(object, "initial", scene, texts).unwrap_or_default();
    (name, text.replace("%material", &wanted))
}

/// What the game says about a lesson for a hero in a university (`43fc80`); a few words of ours
/// for the other places.
fn about(lesson: &Lesson, hero: &Hero, kind: AcademyKind, gold: i32, scene: &Scene, texts: &Texts) -> String {
    let skills = &scene.tables.skills;
    let mut open = lesson.open;
    if open.is_ok() && gold < academies::fee(kind) {
        open = Err(LessonError::TooExpensive);
    }
    if kind != AcademyKind::University {
        return match open {
            Ok(()) => skills.description(lesson.skill).into(),
            Err(e) => e.to_string(),
        };
    }
    let needed = if let Err(LessonError::Needs(skill)) = open { skills.name(skill) } else { "" };
    let taught = Skill { skill: lesson.taught, mastery: 0 };
    let text = texts.object("school", "", match open {
        Ok(()) if lesson.skill == taught => "university_legal_skill",
        Ok(()) => "university_alternate_skill",
        Err(LessonError::Known) => "university_skill_known",
        Err(LessonError::TakenHere) => "university_learned_here",
        Err(LessonError::NoRoom) => "university_brain_full",
        Err(LessonError::Needs(_)) => "university_not_qualified",
        Err(LessonError::TooExpensive) => "university_no_money",
        Err(LessonError::NoHero) => "university_no_heroes",
    });
    let he = texts.get(if hero.male { "he.hero" } else { "she.hero" });
    let text = text.replace("%advanced_skill_name", skills.name(taught)).replace("%required_skill_name", needed);
    let text = text.replace("%skill_name", skills.name(lesson.skill));
    // the longer names first: each begins with the shorter ones
    let text = text.replace("%hero_name", hero_name(hero)).replace("%Hero_name", hero_name(hero));
    text.replace("%he", he).replace("%He", &with_capital(he))
}

/// All living heroes of the army, the lessons for the one in `chosen`, and what is to be said
/// about the lesson under the mouse.
#[allow(clippy::too_many_arguments)] // everything a window needs to draw itself
pub fn show_academy(
    (army, chosen): (ArmyId, usize),
    object: ObjectId,
    academy: &Academy,
    scene: &Scene,
    portraits: &mut Portraits,
    texts: &Texts,
    ui: &mut Ui,
) -> Option<WindowOrder> {
    const WIDTH: f32 = 560.;
    const LINE: f32 = 32.;
    const FACE: f32 = 72.;
    let here = scene.state.object(object)?;
    let army = scene.state.army(army)?;
    let gold = army.owner.and_then(|color| scene.state.player(color)).map_or(0, |p| p.resources[0]);
    let (name, words) = speech(here, "initial", scene, texts)?;
    let text = &scene.fonts.text;
    let (heroes_at, lessons_at) = (56. + text.lines(&words, WIDTH - 40.) as f32 * text.line_height(), 92.);
    let notes_at = lessons_at + academy.skills.len() as f32 * LINE;
    let height = (heroes_at + notes_at + 110.).min(ui.screen.size.y);
    let corner = ((ui.screen.size - vec2(WIDTH, height)) / 2.).floor();
    let area = Rect::new(corner.x, corner.y, WIDTH, height);
    ui.screen.fill(area, PANEL);
    scene.fonts.title.draw_centered(&ui.screen, &name, Rect::new(area.x, area.y + 10., WIDTH, 34.), Ink::light(YELLOW));
    text.draw_in(&ui.screen, &words, Rect::new(area.x + 20., area.y + 48., WIDTH - 40., heroes_at - 48.), Align::Center, Ink::light(LIGHTGRAY));

    let mut order = None;
    let heroes: Vec<(usize, &Hero)> = army.army.slots.iter().enumerate().filter_map(|(slot, member)| match member {
        Some(Slot::Hero(hero)) if !hero.dead => Some((slot, hero)),
        _ => None,
    }).collect();
    let left = area.x + (WIDTH - heroes.len() as f32 * FACE) / 2.;
    for (i, &(slot, hero)) in heroes.iter().enumerate() {
        let place = Rect::new(left + i as f32 * FACE, area.y + heroes_at, FACE, FACE);
        let response = ui.clickable(("academy_hero", slot), place);
        if response.hovered || slot == chosen {
            ui.screen.fill(place, if slot == chosen { HOVERED } else { BUTTON });
        }
        portraits.draw_hero(scene.res, &ui.screen, hero, PortraitSize::Small, place.center());
        if response.clicked {
            order = Some(WindowOrder::Choose(slot));
        }
    }
    let &(_, hero) = heroes.iter().find(|(slot, _)| *slot == chosen)?;
    let line = Rect::new(area.x, area.y + heroes_at + FACE, WIDTH, 20.);
    text.draw_centered(&ui.screen, &format!("{}, {}", hero_name(hero), hero.level), line, Ink::light(WHITE));

    let fee = academies::fee(academy.kind);
    let lessons = academies::lessons(hero, object, academy);
    let mut note = None;
    for (i, lesson) in lessons.iter().enumerate() {
        let button = Rect::new(area.x + 90., area.y + heroes_at + lessons_at + i as f32 * LINE, WIDTH - 180., LINE - 4.);
        let can = lesson.open.is_ok() && gold >= fee;
        let response = ui.clickable(("lesson", i), button);
        ui.screen.fill(button, if can && (response.hovered || response.focused) { HOVERED } else { BUTTON });
        let price = if fee > 0 { format!(", {fee}") } else { String::new() };
        let label = format!("{}{price}", scene.tables.skills.name(lesson.skill));
        text.draw_centered(&ui.screen, &label, button, Ink::light(if can { WHITE } else { GRAY }));
        if response.hovered {
            note = Some(lesson);
        }
        if response.clicked && can {
            order = Some(WindowOrder::TakeLesson(i));
        }
    }
    // without a mouse over one: the first that can be taken
    let note = note.or_else(|| lessons.iter().find(|lesson| lesson.open.is_ok())).or(lessons.first());
    if let Some(lesson) = note {
        let words = about(lesson, hero, academy.kind, gold, scene, texts);
        let place = Rect::new(area.x + 20., area.y + heroes_at + notes_at + 6., WIDTH - 40., 64.);
        text.draw_in(&ui.screen, &words, place, Align::Center, Ink::light(WHITE));
    }
    let leave = Rect::new(area.x + WIDTH / 2. - 60., area.bottom() - 32., 120., 24.);
    if text_button(ui, scene, "leave", leave, "Leave (Esc)") {
        order = Some(WindowOrder::Close);
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_formats::archive::{data_dir, Resources};

    /// The game has words for everything we tell. Skipped without the game.
    #[test]
    fn the_game_has_these_words() {
        let dir = data_dir(None);
        if !dir.is_dir() {
            println!("skipped: no game data at {}", dir.display());
            return;
        }
        let texts = Texts::load(&Resources::open(dir).unwrap()).unwrap();
        let academies = [AcademyKind::Hut, AcademyKind::School, AcademyKind::University];
        let academies = academies.into_iter().flat_map(|kind| [true, false].map(|magic| (kind, magic)));
        let mut places: Vec<(Content, Vec<&str>)> = academies
            .map(|(kind, magic)| {
                let says = if kind == AcademyKind::Hut { vec!["accept"] } else { vec!["empty"] };
                (Content::Academy(Academy { kind, magic, skills: vec![0] }), says)
            })
            .collect();
        places.push((Content::KnowledgeTree { wants_gems: true }, vec!["paid", "empty"]));
        places.push((Content::ManaVortex { days_left: 0 }, vec!["accepted", "empty", "no_heroes"]));
        places.extend([35, 50, 65, 80, 100].map(|percent| (Content::ManaWell { percent }, vec!["full", "no_heroes"])));
        places.extend((0..5).map(|alignment| (Content::Bonus(BonusSource::Temple { alignment }), vec!["pray.positive", "pray.negative", "pray.empty"])));
        places.extend((2..=6).map(|terrain| (Content::Bonus(BonusSource::Pathfinders { terrain }), vec!["empty"])));
        for (content, says) in places {
            let (kind, variety) = words_of(&content).unwrap_or_else(|| panic!("{content:?}"));
            let first = if kind == "temple" { "name" } else { "initial" };
            for key in says.into_iter().chain(["name", first]) {
                let found = texts.find_object(kind, variety, key).or_else(|| texts.find_object(kind, "", key));
                assert!(found.is_some(), "{kind} {variety} {key}");
            }
        }
    }
}
