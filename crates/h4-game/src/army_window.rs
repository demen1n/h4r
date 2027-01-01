//! The army window (`dialog.army.layout`, `decomp/army_exchange.md`): above, all about one
//! member, a hero ([`crate::hero_window`]) or creatures; below, the rings of the army and of
//! the one beside it, or the free place for a new one. And the smaller window of a mine with
//! its garrison and the army at the door (`dialog.Garrison`), which also asks who stays in an
//! army that is full.
//!
//! The pictures and their places are the game's own. Not here yet: the three buttons for the
//! order of battle and the one that sorts potions.

use h4_formats::archive::Resources;
use h4_rules::abilities::{self, of_creature};
use h4_rules::exchange::Row;
use h4_state::army::{Army, Boost, MapArmy, Slot, Stack};
use h4_state::map::{Content, ObjectId};
use h4_ui::{Align, Button, ButtonLook, Ink, Layers, TextFont, Ui};
use macroquad::prelude::{is_key_pressed, vec2, Color, KeyCode, Rect, Vec2, WHITE};

use crate::army_rows::{RowButtons, Rows, RowsView};
use crate::creature_picture::CreaturePicture;
use crate::hero_window::{company_morale, HeroWindow, Note, OVER_SKILLS};
use crate::map_panel::{armies_of, scrolled_to};
use crate::portraits::{PortraitSize, Portraits};
use crate::rings::draw_member;
use crate::texts::Texts;
use crate::windows::{Scene, WindowOrder};

const SIZE: Vec2 = vec2(800., 600.);
const GARRISON_SIZE: Vec2 = vec2(600., 436.);
/// Behind a description.
const NOTE: Color = Color::new(0.09, 0.07, 0.05, 0.95);

/// The list of armies: how many of them, and the distance from one to the next.
const LISTED: usize = 4;
const LIST_STEP: f32 = 77.;

pub struct ArmyWindow {
    hero: HeroWindow,
    garrison: Layers,
    /// Frames of the list of armies.
    listed: Layers,
    abilities: Layers,
    picture: CreaturePicture,
    ok: Button,
    dismiss: Button,
    /// The first army of the list on screen.
    first: usize,
}

impl ArmyWindow {
    pub fn load(res: &Resources) -> Result<ArmyWindow, String> {
        Ok(ArmyWindow {
            hero: HeroWindow::load(res)?,
            garrison: Layers::load(res, "dialog.Garrison")?,
            listed: Layers::load(res, "control.army_rings")?,
            abilities: Layers::load(res, "icons.skills.creature.52")?,
            picture: CreaturePicture::default(),
            ok: Button::load(res, "ok")?,
            dismiss: Button::load(res, "dismiss")?,
            first: 0,
        })
    }

    pub fn texts(&self) -> &Texts {
        &self.hero.texts
    }

    /// The window of an army, alone or with another one, or of the garrison of a town with the army
    /// at its door (`138aa0`): the same without the list of armies.
    pub fn show(&mut self, rows: &Rows, view: &mut RowsView, scene: &Scene, portraits: &mut Portraits, ui: &mut Ui) -> Option<WindowOrder> {
        let corner = ((ui.screen.size - SIZE) / 2.).max(Vec2::ZERO).floor();
        let mut order = view.ask(rows, ui);
        self.hero.window.draw(&ui.screen, "Background", corner);
        let mut note = None;
        let army = rows.exchange.army(scene.state, rows.shown.0);
        let member = army.and_then(|a| Some((a, a.army.slots.get(rows.shown.1)?.as_ref()?)));
        match member {
            Some((army, Slot::Hero(hero))) => {
                let (clicked, text) = self.hero.show(hero, &army.army, scene, portraits, ui, corner);
                order = order.or(clicked);
                note = text;
            }
            Some((army, Slot::Creatures(stack))) => note = self.show_creatures(army, rows.shown.1, stack, scene, portraits, ui, corner),
            None => self.hero.window.draw(&ui.screen, "Creature_Background", corner),
        }
        let two = rows.exchange.has_two_rows();
        self.hero.window.draw(&ui.screen, if two { "Double_Ring_Background" } else { "Single_Ring_Background" }, corner);
        let place = |name: &str| self.hero.window.place(name).map_or(corner, |p| p.point() + corner);
        let circles = place("creature_circles") + if two { Vec2::ZERO } else { vec2(0., SINGLE_BELOW) };
        let buttons = RowButtons {
            garrison: false,
            down: place("Move_Army_Down"),
            up: place("Move_Army_Up"),
            split: place("split_button"),
            split_single: place("Single_Split_Button"),
        };
        // The game's place for it is over the boots of a hero. What the game does about that isn't
        // read yet; ours stands under the spell book then.
        let is_hero = matches!(member, Some((_, Slot::Hero(_))));
        let dismiss = if is_hero { place("Hide_Potions_Button") + vec2(1., 2.) } else { place("dismiss") };
        let ok = place("ok_button");
        order = order.or(view.show_buttons(rows, &buttons, scene, ui));
        order = order.or(view.show(rows, scene, portraits, ui, circles));
        if !matches!(rows.exchange.row(0), Some(Row::Garrison(_))) {
            order = order.or(self.show_list(rows, scene, portraits, ui, corner));
        }
        let (look, clicked) = ui.button("dismiss", self.dismiss.area(dismiss), member.is_some());
        self.dismiss.draw(&ui.screen, dismiss, look);
        if clicked {
            order = Some(WindowOrder::Dismiss(rows.shown));
        }
        let (look, clicked) = ui.button("army_ok", self.ok.area(ok), true);
        self.ok.draw(&ui.screen, ok, look);
        if clicked {
            order = Some(WindowOrder::Close);
        }
        if let Some((_, Slot::Hero(hero))) = member {
            self.hero.draw_dragged(hero, ui);
        }
        if let Some((text, area)) = note {
            let area = area.offset(corner);
            ui.screen.fill(area, NOTE);
            let inner = Rect::new(area.x + 10., area.y + 8., area.w - 20., area.h - 16.);
            scene.fonts.text.draw_in(&ui.screen, &text, inner, Align::Left, Ink::light(WHITE));
        }
        view.draw_over(rows, scene, portraits, &self.hero.texts, ui);
        order
    }

    /// The window of a mine.
    pub fn show_garrison(&mut self, object: ObjectId, rows: &Rows, view: &mut RowsView, scene: &Scene, portraits: &mut Portraits, ui: &mut Ui) -> Option<WindowOrder> {
        let corner = ((ui.screen.size - GARRISON_SIZE) / 2.).max(Vec2::ZERO).floor();
        let mut order = view.ask(rows, ui);
        self.garrison.draw(&ui.screen, "Background", corner);
        if !rows.exchange.has_two_rows() {
            self.garrison.draw(&ui.screen, "Single_Row_Background", corner);
        }
        let texts = &self.hero.texts;
        let object = scene.state.object(object)?;
        let (name, kind, variety) = match &object.content {
            Content::Mine { material } => (texts.mine(*material), "mine", ""),
            _ => (object.type_name.as_str(), "garrison", ""),
        };
        if let Some(title) = self.garrison.place("Title") {
            scene.fonts.title.draw_centered(&ui.screen, name, title.offset(corner), Ink::PLAIN);
        }
        // with somebody at the door the game invites to leave troops (`3d6500`)
        let visited = rows.exchange.army(scene.state, 1).is_some();
        let key = match (visited, object.sworn) {
            (true, false) => "visit_garrison",
            (true, true) => "visit_garrison_no_remove",
            (false, false) => "view_garrison",
            (false, true) => "view_garrison_no_remove",
        };
        if let Some(place) = self.garrison.place("Text") {
            let text = texts.object(kind, variety, key).replace("%object_name", name);
            self.fitting(scene, &text, place).draw_in(&ui.screen, &text, place.offset(corner), Align::Center, Ink::PLAIN);
        }
        let place = |name: &str| self.garrison.place(name).map_or(corner, |p| p.point() + corner);
        let buttons = RowButtons {
            garrison: true,
            down: place("Move_Down"),
            up: place("Move_Up"),
            split: place("Split_Button"),
            split_single: place("Single_split_Button"),
        };
        // the picture of the rings is a little larger than the rings themselves
        let rings = place("Garrison_Rings") + vec2(0., 2.);
        order = order.or(view.show_buttons(rows, &buttons, scene, ui));
        order = order.or(view.show(rows, scene, portraits, ui, rings));
        let ok = place("OK_Button");
        let (look, clicked) = ui.button("garrison_ok", self.ok.area(ok), true);
        self.ok.draw(&ui.screen, ok, look);
        if clicked {
            order = Some(WindowOrder::Close);
        }
        view.draw_over(rows, scene, portraits, texts, ui);
        order
    }

    /// Creatures have come over, and the army below has no room for all: who stays? In the game's
    /// picture of a garrison, with no buttons but one (`2b4a40`).
    pub fn show_full_army(&mut self, rows: &Rows, view: &mut RowsView, scene: &Scene, portraits: &mut Portraits, ui: &mut Ui) -> Option<WindowOrder> {
        let corner = ((ui.screen.size - GARRISON_SIZE) / 2.).max(Vec2::ZERO).floor();
        let mut order = view.ask(rows, ui);
        self.garrison.draw(&ui.screen, "Background", corner);
        let texts = &self.hero.texts;
        if let Some(title) = self.garrison.place("Title") {
            scene.fonts.title.draw_centered(&ui.screen, texts.get("title.full_army"), title.offset(corner), Ink::PLAIN);
        }
        let lost = rows.exchange.row(0) == Some(Row::Homeless);
        let text = texts.get(if lost { "description.full_army" } else { "new_army_allowed.full_army" });
        if let Some(place) = self.garrison.place("Text") {
            self.fitting(scene, text, place).draw_in(&ui.screen, text, place.offset(corner), Align::Center, Ink::PLAIN);
        }
        let place = |name: &str| self.garrison.place(name).map_or(corner, |p| p.point() + corner);
        order = order.or(view.show(rows, scene, portraits, ui, place("Garrison_Rings") + vec2(0., 2.)));
        let ok = place("OK_Button");
        let (look, clicked) = ui.button("full_army_ok", self.ok.area(ok), true);
        self.ok.draw(&ui.screen, ok, look);
        if clicked || rows.question.is_none() && ui.keys_are_free() && is_key_pressed(KeyCode::Enter) {
            order = Some(WindowOrder::Close);
        }
        view.draw_over(rows, scene, portraits, texts, ui);
        order
    }

    /// The font in which a text has room in a place.
    fn fitting<'a>(&'a self, scene: &'a Scene, text: &str, place: Rect) -> &'a TextFont {
        let lines = scene.fonts.text.width(text) / place.w;
        if lines * scene.fonts.text.line_height() > place.h * 0.8 { &self.hero.small } else { &scene.fonts.text }
    }

    /// The player's armies at the right edge, with arrows to the previous and the next one.
    fn show_list(&mut self, rows: &Rows, scene: &Scene, portraits: &mut Portraits, ui: &mut Ui, corner: Vec2) -> Option<WindowOrder> {
        let shown = rows.exchange.army(scene.state, rows.shown.0)?;
        let armies = armies_of(scene.state, shown.owner?);
        let index = armies.iter().position(|&id| id == shown.id)?;
        self.first = scrolled_to(self.first, index, LISTED).min(armies.len().saturating_sub(LISTED));
        let mut order = None;
        let place = self.hero.window.place("Army_list")?.offset(corner);
        for (row, &id) in armies.iter().skip(self.first).take(LISTED).enumerate() {
            let at = place.point() + vec2(0., row as f32 * LIST_STEP);
            self.listed.draw(&ui.screen, "empty_background", at);
            let portrait = self.listed.place("portrait")?.offset(at);
            if let Some(leader) = scene.state.army(id).and_then(|a| leader(&a.army)) {
                draw_member(&ui.screen, scene.res, portraits, leader, portrait.center());
            }
            let response = ui.clickable(("other_army", row), portrait);
            let frame = if id == shown.id || response.hovered { "army_frame_highlight" } else { "army_frame" };
            self.listed.draw(&ui.screen, frame, at);
            if response.clicked && id != shown.id {
                order = Some(WindowOrder::ShowArmy(id));
            }
        }
        // the game goes round at the ends
        let count = armies.len();
        for (name, next) in [("Army_Up", (index + count - 1) % count), ("Army_Down", (index + 1) % count)] {
            let Some(area) = self.hero.window.place(&format!("{name}_Released")).map(|p| p.offset(corner)) else { continue };
            let (look, clicked) = ui.button(name, area, count > 1);
            let look = match look {
                ButtonLook::Pressed => "Pressed",
                ButtonLook::Highlighted => "Highlighted",
                _ => "Released",
            };
            self.hero.window.draw(&ui.screen, &format!("{name}_{look}"), corner);
            if clicked {
                order = Some(WindowOrder::ShowArmy(armies[next]));
            }
        }
        order
    }

    /// The upper part for creatures: numbers of one of them, what it can do, and its picture.
    #[allow(clippy::too_many_arguments)] // whom, with what, and where
    fn show_creatures(&mut self, army: &MapArmy, slot: usize, stack: &Stack, scene: &Scene, portraits: &mut Portraits, ui: &mut Ui, corner: Vec2) -> Option<Note> {
        let window = &self.hero.window;
        window.draw(&ui.screen, "Creature_Background", corner);
        let stats = scene.tables.creatures.get(stack.creature)?;
        if let Some(place) = window.place("creature_portrait") {
            portraits.draw_creature(scene.res, &ui.screen, stack.creature, PortraitSize::Large, place.offset(corner).center());
        }
        window.draw(&ui.screen, "Portrait_Border", corner);
        let write = |place: &str, font: &TextFont, text: &str| {
            if let Some(place) = window.place(place) {
                font.draw_centered(&ui.screen, text, place.offset(corner), Ink::PLAIN);
            }
        };
        let help = self.hero.texts.creature(stack.creature);
        write("name_text", &scene.fonts.text, &stats.name);
        write("class_text", &scene.fonts.text, &stack.count.to_string());
        let number = |icon: &str, text: String| {
            window.draw(&ui.screen, icon, corner);
            write(&format!("{}_Text", icon.replace(' ', "_")), &self.hero.small, &text);
        };
        let can = of_creature(stack.creature);
        // what it doesn't have or do
        let or_nothing = |number: i32, has: bool| if has { number.to_string() } else { "-".into() };
        let shoots = can.contains(&abilities::RANGED);
        number("Damage", format!("{}-{}", stats.damage_low, stats.damage_high));
        number("Hit Points", stats.hit_points.to_string());
        number("Melee_Attack", stats.attack.to_string());
        number("Melee_Defense", stats.defense.to_string());
        number("Ranged_Attack", or_nothing(stats.attack, shoots));
        number("Ranged_Defense", stats.defense.to_string());
        number("Speed", stats.speed.to_string());
        number("Move", stats.movement.to_string());
        number("Shots", or_nothing(stats.shots, shoots));
        number("Spell_Points", or_nothing(stats.spell_points, stats.spell_points > 0));
        number("Experience", stats.experience.to_string());
        let feelings = !can.iter().any(|a| [abilities::UNDEAD, abilities::MECHANICAL, abilities::ELEMENTAL].contains(a));
        let bonuses = &army.army.bonuses[slot];
        let morale = if feelings { company_morale(stats.alignment, &army.army, scene.tables) + bonuses.sum(Boost::Morale) } else { 0 };
        for (name, value) in [("Luck", bonuses.sum(Boost::Luck)), ("Morale", morale)] {
            let value = value.clamp(-10, 10);
            if let Some(place) = window.place(name) {
                self.hero.fortune.draw(&ui.screen, &format!("{value} {name}"), corner + place.center() - Vec2::splat(17.));
            }
            write(&format!("{name}_Text"), &self.hero.small, &value.to_string());
        }

        if let Some(place) = window.place("creature_box") {
            self.picture.draw(scene.res, &ui.screen, stack.creature, stats, place.offset(corner));
        }
        if let (Some(place), Some(help)) = (window.place("creature_text"), help) {
            self.hero.small.draw_in(&ui.screen, &help.text, place.offset(corner), Align::Left, Ink::PLAIN);
        }
        let mut note = None;
        let frame = window.place("Abilities_Frame")?.offset(corner);
        let shown: Vec<u8> = can.iter().copied().filter(|&a| self.abilities.place(ability_picture(a)).is_some()).take(4).collect();
        let left = frame.x + (frame.w - shown.len() as f32 * 59. + 7.) / 2.;
        for (i, ability) in shown.into_iter().enumerate() {
            let at = vec2(left + i as f32 * 59., frame.y + 14.).floor();
            self.abilities.draw(&ui.screen, ability_picture(ability), at);
            if ui.clickable(("ability", i), Rect::new(at.x, at.y, 52., 52.)).hovered {
                let text = self.hero.texts.ability(ability).map(|h| format!("{}\n\n{}", h.name, h.text));
                note = text.map(|text| (text, Rect { y: 232., h: 210., ..OVER_SKILLS }));
            }
        }
        note
    }
}

/// A single row stands lower than the upper one of two: in the middle of its picture.
const SINGLE_BELOW: f32 = 16.;

/// The name of its picture in `icons.skills.creature.52`; some have none.
pub fn ability_picture(ability: u8) -> &'static str {
    abilities::KEYWORDS.get(usize::from(ability)).copied().unwrap_or("")
}

/// Whose portrait stands for the army: its first hero, or else the first stack.
fn leader(army: &Army) -> Option<&Slot> {
    let mut members = army.slots.iter().flatten();
    let hero = members.clone().find(|m| matches!(m, Slot::Hero(hero) if !hero.dead));
    hero.or_else(|| members.clone().find(|m| matches!(m, Slot::Creatures(_)))).or_else(|| members.next())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the game: the pictures and places that the windows name are there. A missing one
    /// would only be left out on screen, and nobody would notice.
    #[test]
    fn the_game_has_what_the_windows_draw() {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        let has = |window: &str, names: &[&str]| {
            let layers = Layers::load(&res, window).unwrap();
            for name in names {
                assert!(layers.place(name).is_some(), "{window} has no {name}");
            }
        };
        let army = [
            "Background", "Creature_Background", "Hero_Background", "Single_Ring_Background", "Double_Ring_Background",
            "creature_circles", "Move_Army_Down", "Move_Army_Up", "split_button", "Single_Split_Button", "dismiss",
            "Hide_Potions_Button", "ok_button", "Army_list", "Army_Up_Released", "Army_Down_Pressed", "creature_portrait",
            "Portrait_Border", "name_text", "class_text", "creature_box", "creature_text", "Abilities_Frame", "Damage_Text",
            "Hit_Points_Text", "Spell_Points_Text", "Luck_Text",
        ];
        has("dialog.army.layout", &army);
        has("dialog.Garrison", &["Background", "Single_Row_Background", "Title", "Text", "Garrison_Rings", "Move_Down", "Move_Up", "Split_Button", "Single_split_Button", "OK_Button"]);
        has("dialog.split_creatures", &["Background", "title", "left_box", "right_box", "source_number", "dest_number", "scrollbar", "ok_button", "cancel_button"]);
        has("control.horizontal_scroll", &["background", "thumb", "up_released", "down_released"]);
        let texts = Texts::load(&res).unwrap();
        for creature in 0..h4_rules::creatures::KEYWORDS.len() {
            assert!(texts.creature(creature).is_some(), "no text about creature {creature}");
        }
        for key in ["visit_garrison", "visit_garrison_no_remove", "view_garrison", "view_garrison_no_remove"] {
            assert!(!texts.object("mine", "", key).is_empty(), "no text {key}");
        }
    }
}
