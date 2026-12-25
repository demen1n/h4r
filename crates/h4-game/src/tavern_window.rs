//! The tavern: who can be hired in a town today, with the game's own picture
//! (`dialog.hire_hero`).

use std::cell::RefCell;

use h4_formats::archive::Resources;
use h4_rules::hero_stats::starting_skills;
use h4_rules::heroes::{BASE_CLASSES, CLASSES};
use h4_rules::standard_heroes::ChosenHero;
use h4_rules::tavern;
use h4_rules::tables::Tables;
use h4_state::army::{Hero, Skill};
use h4_state::map::{Content, ObjectId};
use h4_state::town::Town;
use h4_state::GameState;
use h4_ui::{Align, Button, Ink, Layers, Ui};
use macroquad::prelude::{vec2, Color, Rect, Vec2, WHITE};

use crate::portraits::{PortraitSize, Portraits};
use crate::skill_icons::SkillIcons;
use crate::texts::Texts;
use crate::windows::{Scene, WindowOrder};

const SIZE: Vec2 = vec2(707., 600.);
/// Over a class that doesn't come to this town.
const SHADE: Color = Color::new(0., 0., 0., 0.55);
/// Behind the description of a skill.
const NOTE: Color = Color::new(0.09, 0.07, 0.05, 0.95);

/// The hero shown: one of the [`tavern::candidates`] of a class and gender.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Guest {
    pub class: usize,
    pub male: bool,
    pub index: usize,
}

impl Guest {
    /// The first one of a class. Like the game, of the gender with more heroes to choose from.
    pub fn first(state: &GameState, class: usize, tables: &Tables) -> Guest {
        let count = |male| tavern::candidates(state, class, male, tables).len();
        Guest { class, male: count(true) >= count(false), index: 0 }
    }

    /// Whom the window shows as it opens: one of the town's own alignment.
    pub fn of_town(state: &GameState, town: &Town, tables: &Tables) -> Guest {
        let own = BASE_CLASSES.iter().position(|c| c.alignment == town.town_type).unwrap_or(0);
        Guest::first(state, own, tables)
    }
}

pub struct TavernWindow {
    window: Layers,
    checkbox: Layers,
    buy: Button,
    ok: Button,
    /// Loads pictures as it draws, so it needs a cell to be changed from a shared window.
    skills: RefCell<SkillIcons>,
    texts: Texts,
}

impl TavernWindow {
    pub fn load(res: &Resources) -> Result<TavernWindow, String> {
        Ok(TavernWindow {
            window: Layers::load(res, "dialog.hire_hero")?,
            checkbox: Layers::load(res, "button.checkbox")?,
            buy: Button::load(res, "buy")?,
            ok: Button::load(res, "ok")?,
            skills: RefCell::default(),
            texts: Texts::load(res)?,
        })
    }

    pub fn show(
        &self,
        town: ObjectId,
        guest: Guest,
        scene: &Scene,
        portraits: &mut Portraits,
        ui: &mut Ui,
    ) -> Option<WindowOrder> {
        let object = scene.state.object(town)?;
        let Content::Town(t) = &object.content else { return None };
        let corner = ((ui.screen.size - SIZE) / 2.).max(Vec2::ZERO).floor();
        self.window.draw(&ui.screen, "Background", corner);
        let mut order = self.show_classes(t, guest, scene, portraits, ui, corner);

        let place = |name: &str| self.window.place(name).map(|r| r.offset(corner));
        let write = |ui: &Ui, name: &str, text: &str| {
            if let Some(area) = place(name) {
                scene.fonts.text.draw_centered(&ui.screen, text, area, Ink::RAISED);
            }
        };
        write(ui, "Title", self.texts.help("tavern", "purchase").map_or("Tavern", |h| &h.name));
        for (name, male) in [("male", true), ("female", false)] {
            let Some(at) = place(&format!("{name}_checkbox")) else { continue };
            let label = place(&format!("{name}_text")).unwrap_or(at);
            let clicked = ui.clickable(("gender", usize::from(male)), at.combine_with(label)).clicked;
            let look = if guest.male == male { "Pressed" } else { "Released" };
            self.checkbox.draw(&ui.screen, look, at.point());
            write(ui, &format!("{name}_text"), self.texts.get(if male { "tavern_male.text" } else { "tavern_female.text" }));
            if clicked && guest.male != male {
                order = Some(WindowOrder::OtherGender);
            }
        }

        let who = tavern::candidates(scene.state, guest.class, guest.male, scene.tables);
        let chosen = who.get(guest.index);
        if let Some(chosen) = chosen {
            self.draw_hero(chosen, scene, portraits, ui, corner);
        }
        // the window has a scroll bar for the candidates; two halves of it are enough
        if let Some(bar) = place("scrollbar") {
            let half = Rect::new(bar.x, bar.y, bar.w, bar.h / 2.);
            for (id, label, area, to) in [
                (0, "<", half, guest.index.checked_sub(1)),
                (1, ">", half.offset(vec2(0., half.h)), Some(guest.index + 1).filter(|&i| i < who.len())),
            ] {
                let Some(to) = to else { continue };
                if ui.clickable(("next_guest", id), area).clicked {
                    order = Some(WindowOrder::TurnTo(to));
                }
                scene.fonts.title.draw_centered(&ui.screen, label, area, Ink::RAISED);
            }
        }

        let price = tavern::price(t.town_type, guest.class);
        self.window.draw(&ui.screen, "Gold", corner);
        write(ui, "gold_number", &price.map_or("-".into(), |p| p.to_string()));
        let gold = object.owner.and_then(|c| scene.state.player(c)).map_or(0, |p| p.resources[0]);
        let affordable = chosen.is_some() && price.is_some_and(|p| p <= gold);
        if let Err(why) = tavern::is_open(t) {
            // in place of the button: nobody can be hired today
            if let Some(area) = place("buy_button") {
                let area = Rect::new(area.x, area.y - 6., 110., 50.);
                scene.fonts.text.draw_in(&ui.screen, &format!("{why} ({} d.)", t.days_to_hero), area, Align::Left, Ink::RAISED);
            }
        } else {
            let at = place("buy_button")?.point();
            let (look, clicked) = ui.button("buy_hero", self.buy.area(at), affordable);
            self.buy.draw(&ui.screen, at, look);
            order = order.or(clicked.then_some(WindowOrder::HireHero));
        }
        let at = place("ok_button")?.point();
        let (look, clicked) = ui.button("tavern_ok", self.ok.area(at), true);
        self.ok.draw(&ui.screen, at, look);
        order.or(clicked.then_some(WindowOrder::OtherPage))
    }

    /// The wheel of classes: a face for each; a click shows that class.
    fn show_classes(
        &self,
        town: &Town,
        guest: Guest,
        scene: &Scene,
        portraits: &mut Portraits,
        ui: &mut Ui,
        corner: Vec2,
    ) -> Option<WindowOrder> {
        let mut order = None;
        for (class, base) in BASE_CLASSES.iter().enumerate() {
            let Some(area) = self.window.place(&format!("{}_portrait", base.keyword)) else { continue };
            let area = area.offset(corner);
            let comes = tavern::price(town.town_type, class).is_some();
            let shown = if class == guest.class { guest } else { Guest::first(scene.state, class, scene.tables) };
            if let Some(face) = tavern::candidates(scene.state, class, shown.male, scene.tables).get(shown.index) {
                portraits.draw_hero(scene.res, &ui.screen, &hero_of(face), PortraitSize::Small, area.center());
            }
            if !comes {
                ui.screen.fill(area, SHADE);
            } else if ui.clickable(("class", class), area).clicked {
                order = Some(WindowOrder::Choose(class));
            }
        }
        self.window.draw(&ui.screen, "Foreground", corner);
        // The window has one glowing ring for warriors, around the knight, and one for mages,
        // around the priest. It moves to the chosen face.
        let light = if BASE_CLASSES[guest.class].spellcaster { ("Magic_Highlight", "priest_portrait") } else { ("Might_Highlight", "knight_portrait") };
        let face = self.window.place(&format!("{}_portrait", BASE_CLASSES[guest.class].keyword));
        if let (Some(face), Some(home)) = (face, self.window.place(light.1)) {
            self.window.draw(&ui.screen, light.0, corner + face.point() - home.point());
        }
        order
    }

    /// The hero on the scroll to the right, and its story below.
    fn draw_hero(&self, chosen: &ChosenHero, scene: &Scene, portraits: &mut Portraits, ui: &mut Ui, corner: Vec2) {
        let place = |name: &str| self.window.place(name).map(|r| r.offset(corner));
        let hero = hero_of(chosen);
        if let Some(area) = place("selected_portrait") {
            portraits.draw_hero(scene.res, &ui.screen, &hero, PortraitSize::Large, area.center());
        }
        self.window.draw(&ui.screen, "selected_ring", corner);
        let class = CLASSES.get(hero.class).map_or("hero", |c| c.keyword);
        for (name, text) in [("hero_name", hero.name.as_str()), ("hero_class", self.texts.get(class))] {
            if let Some(area) = place(name) {
                scene.fonts.text.draw_centered(&ui.screen, text, area, Ink::RAISED);
            }
        }
        if let (Some(area), Some(portrait)) = (place("biography"), chosen.portrait) {
            scene.fonts.text.draw_in(&ui.screen, scene.tables.heroes.biography(portrait), area, Align::Left, Ink::RAISED);
        }
        let mut note = None;
        for (i, (&skill, &mastery)) in hero.skills.iter().enumerate() {
            let Some(area) = place(&format!("Skill_{}", i + 1)) else { continue };
            let skill = Skill { skill, mastery };
            self.skills.borrow_mut().draw(scene.res, &ui.screen, skill, 52, area.point());
            if ui.clickable(("guest_skill", i), area).hovered {
                note = Some(skill);
            }
        }
        if let Some(skill) = note {
            let area = Rect::new(corner.x + 60., corner.y + 100., 290., 280.);
            ui.screen.fill(area, NOTE);
            let text = format!("{}\n\n{}", scene.tables.skills.name(skill), scene.tables.skills.description(skill));
            let inner = Rect::new(area.x + 10., area.y + 8., area.w - 20., area.h - 16.);
            scene.fonts.text.draw_in(&ui.screen, &text, inner, Align::Left, Ink::light(WHITE));
        }
    }
}

/// The hero as it would come to the garrison, enough of it to show.
fn hero_of(chosen: &ChosenHero) -> Hero {
    Hero {
        name: chosen.name.clone(),
        portrait: chosen.portrait.and_then(|p| p.try_into().ok()).unwrap_or(-1),
        skills: starting_skills(chosen.class),
        ..Hero::new(chosen.class, chosen.male)
    }
}
