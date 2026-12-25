//! The window where a hero learns a skill at a new level: the game's own picture
//! (`dialog.choose_skill`) and texts. Click a skill, then OK.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_rules::hero_stats::{hero_stats, ArtifactBonuses, SKILLS};
use h4_rules::heroes::CLASSES;
use h4_rules::skills::{class_after, primary_of, PRIMARY};
use h4_state::army::{ArmyId, Hero, Skill, Slot};
use h4_ui::{font_for_height, Align, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::{vec2, Color, Rect, Vec2, WHITE};

use crate::portraits::{PortraitSize, Portraits};
use crate::texts::Texts;
use crate::windows::Scene;

const SIZE: Vec2 = vec2(740., 570.);
/// Behind the description of a skill.
const NOTE: Color = Color::new(0.09, 0.07, 0.05, 0.95);
/// Where the descriptions go: over the skills the hero has, or over those it is offered.
const OVER_KNOWN: Rect = Rect::new(60., 206., 252., 302.);
const OVER_OFFERED: Rect = Rect::new(325., 225., 362., 200.);

pub struct SkillWindow {
    window: Layers,
    /// The frame around an offered skill; pressed while it is chosen.
    frame: Button,
    frame_icon: Vec2,
    ok: Button,
    texts: Texts,
    /// For the narrow scrolls under the skills: long names take two lines there.
    small: TextFont,
    /// Groups of skill pictures by resource name; `None`: can't be loaded.
    icons: HashMap<String, Option<Layers>>,
    /// The offer on screen and which of its skills was clicked.
    chosen: Option<(Vec<Skill>, usize)>,
}

impl SkillWindow {
    pub fn load(res: &Resources) -> Result<SkillWindow, String> {
        let icon = Layers::load(res, "button.skill_frame")?.place("icon").ok_or("the frame of a skill has no place for it")?;
        Ok(SkillWindow {
            window: Layers::load(res, "dialog.choose_skill")?,
            frame: Button::load(res, "skill_frame")?,
            frame_icon: icon.point(),
            ok: Button::load(res, "ok")?,
            texts: Texts::load(res)?,
            small: TextFont::load(res, font_for_height(14))?,
            icons: HashMap::new(),
            chosen: None,
        })
    }

    /// Show the offer of a hero; the number of the skill once it is decided.
    pub fn show(&mut self, army: ArmyId, slot: usize, scene: &Scene, portraits: &mut Portraits, ui: &mut Ui) -> Option<usize> {
        let Some(Slot::Hero(hero)) = scene.state.army(army)?.army.slots.get(slot)? else { return None };
        let corner = ((ui.screen.size - SIZE) / 2.).max(Vec2::ZERO).floor();
        for part in ["Background", "Top", "Bottom", "Left", "Right", "Current_Skills_Frame", "Damage_Icon", "Hit_Point_Icon"] {
            self.window.draw(&ui.screen, part, corner);
        }
        // the choice belongs to this very offer; a single skill needs no choosing
        if self.chosen.as_ref().is_none_or(|(offer, _)| *offer != hero.offered) {
            self.chosen = (hero.offered.len() == 1).then(|| (hero.offered.clone(), 0));
        }
        let mut described = None;
        for (i, &skill) in hero.offered.iter().enumerate() {
            let place = self.window.place(&format!("frame_{}_of_{}", i + 1, hero.offered.len()));
            let Some(at) = place.map(|p| p.point() + corner) else { continue };
            let response = ui.clickable(("skill", i), self.frame.area(at));
            if response.clicked {
                self.chosen = Some((hero.offered.clone(), i));
            }
            if response.hovered {
                described = Some((skill, OVER_KNOWN));
            }
            let is_chosen = self.chosen.as_ref().is_some_and(|&(_, c)| c == i);
            self.draw_icon(scene.res, &ui.screen, skill, 82, at + self.frame_icon);
            self.frame.draw(&ui.screen, at, if is_chosen { ButtonLook::Pressed } else { ButtonLook::of(response) });
            // the scroll with the name is drawn for the first of three places
            let first = self.window.place("frame_1_of_3").map_or(Vec2::ZERO, |p| p.point());
            self.window.draw(&ui.screen, "Text_Scroll", at - first);
            if let Some(place) = self.window.place("skill_text") {
                self.small.draw_centered(&ui.screen, scene.tables.skills.name(skill), place.offset(at - first), Ink::PLAIN);
            }
        }
        let chosen = self.chosen.as_ref().map(|&(_, i)| i);
        let learnt = chosen.and_then(|i| hero.offered.get(i)).copied();
        if let Some(known) = self.draw_known(hero, learnt, scene, ui, corner) {
            described = Some((known, OVER_OFFERED));
        }
        self.draw_hero(hero, learnt, scene, portraits, &ui.screen, corner);
        if let Some((skill, area)) = described {
            let area = area.offset(corner);
            ui.screen.fill(area, NOTE);
            let text = scene.tables.skills.description(skill);
            let inner = Rect::new(area.x + 10., area.y + 8., area.w - 20., area.h - 16.);
            scene.fonts.text.draw_in(&ui.screen, text, inner, Align::Left, Ink::light(WHITE));
        }
        let at = self.window.place("ok_button")?.point() + corner;
        let (look, clicked) = ui.button("skill_ok", self.ok.area(at), chosen.is_some());
        self.ok.draw(&ui.screen, at, look);
        chosen.filter(|_| clicked)
    }

    /// Portrait, name, numbers, and what the hero becomes.
    fn draw_hero(&self, hero: &Hero, learnt: Option<Skill>, scene: &Scene, portraits: &mut Portraits, screen: &Screen, corner: Vec2) {
        if let Some(place) = self.window.place("hero_portrait") {
            portraits.draw_hero(scene.res, screen, hero, PortraitSize::Large, place.offset(corner).center());
        }
        self.window.draw(screen, "Portrait_Frame", corner);
        let write = |place: &str, font: &TextFont, text: &str| {
            if let Some(place) = self.window.place(place) {
                font.draw_centered(screen, text, place.offset(corner), Ink::PLAIN);
            }
        };
        let class = |class: usize| self.texts.get(CLASSES.get(class).map_or("hero", |c| c.keyword)).to_string();
        let now = class(hero.current_class());
        // heroes without a name of their own get one later (#254)
        let name = if hero.name.is_empty() { &now } else { &hero.name };
        write("hero_name", &scene.fonts.title, name);
        write("dialog_text", &scene.fonts.title, self.texts.get("skill_choice_choose_skill.misc"));
        let level = match learnt.and_then(|s| class_after(hero, s)) {
            Some(new) => self.texts.get("skill_choice_new_class.misc").replace("%hero_class", &class(new)),
            None => self.texts.get("hero_level.dialog").replace("%class_name", &now),
        };
        // after a big battle there may be several levels to go through
        let number = (hero.level + 1).saturating_sub(hero.skill_choices);
        write("New_Level_Text", &scene.fonts.text, &level.replace("%hero_name", name).replace("%level", &number.to_string()));
        if let Ok(stats) = hero_stats(hero, &ArtifactBonuses::default()) {
            write("Damage_Text", &scene.fonts.text, &format!("{}-{}", stats.damage_low, stats.damage_high));
            write("Hit_Point_Text", &scene.fonts.text, &stats.hit_points.to_string());
        }
    }

    /// The skills the hero has, a row for each primary one, and where the chosen one goes.
    /// Tells which skill the mouse is on.
    fn draw_known(&mut self, hero: &Hero, learnt: Option<Skill>, scene: &Scene, ui: &mut Ui, corner: Vec2) -> Option<Skill> {
        let mut rows: Vec<u8> = hero.skills.keys().copied().filter(|&s| s < PRIMARY).collect();
        if let Some(new) = learnt.map(|s| s.skill).filter(|s| *s < PRIMARY && !rows.contains(s)) {
            rows.push(new);
        }
        let mut hovered = None;
        for (row, primary) in rows.into_iter().enumerate() {
            let skills = (0..SKILLS.len() as u8).filter(|&s| primary_of(s) == primary);
            for (column, skill) in skills.enumerate() {
                let Some(at) = self.cell(row, column) else { continue };
                let at = at + corner;
                let is_learnt = learnt.filter(|s| s.skill == skill);
                let known = hero.skills.get(&skill).map(|&mastery| Skill { skill, mastery });
                if let Some(shown) = is_learnt.or(known) {
                    self.draw_icon(scene.res, &ui.screen, shown, 52, at);
                    if ui.clickable(("known", usize::from(skill)), Rect::new(at.x, at.y, 52., 52.)).hovered {
                        hovered = Some(shown);
                    }
                }
                if is_learnt.is_some() {
                    // the picture is for the first cell
                    let first = self.cell(0, 0).unwrap_or_default();
                    self.window.draw(&ui.screen, "Skill_Location_Highlight", at - first);
                }
            }
        }
        hovered
    }

    fn cell(&self, row: usize, column: usize) -> Option<Vec2> {
        let x = self.window.place(&format!("Skill_{}", column + 1))?.x;
        let y = if row == 0 { self.window.place("Skill_1")?.y } else { self.window.place(&format!("Row_{}", row + 1))?.y };
        Some(vec2(x, y))
    }

    /// The picture of a skill with the sign of its mastery over it, 27, 52 or 82 units wide.
    fn draw_icon(&mut self, res: &Resources, screen: &Screen, skill: Skill, size: u32, at: Vec2) {
        let name = |s: u8| SKILLS.get(usize::from(s)).copied().unwrap_or("");
        // the group of "toughness" is called by what the interface calls the skill
        let group = match name(primary_of(skill.skill)) {
            "toughness" => "combat",
            other => other,
        };
        let icons = self.icons.entry(format!("icons.skills.{group}.{size}")).or_insert_with_key(|resource| {
            Layers::load(res, resource).map_err(|e| log::error!("{e}")).ok()
        });
        if let Some(icons) = icons {
            icons.draw(screen, name(skill.skill), at);
            // basic has no sign
            let signs = ["", "Advanced", "Expert", "Master", "Grandmaster"];
            icons.draw(screen, signs.get(usize::from(skill.mastery)).copied().unwrap_or(""), at);
        }
    }
}
