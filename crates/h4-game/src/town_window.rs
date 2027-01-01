//! The town: its picture with everything that is built there (`town_view`), and below it the
//! creatures for hire, the garrison with the army at the door, the player's other towns and the
//! purse. The pictures and their places are the game's own (`decomp/town_window.md`).
//!
//! A click on a building leads to the window for it. Those the game has but we don't (market,
//! shipyard, caravan, prison and some buildings of single towns) tell only what they are. Not
//! here yet: the governor and the numbers of a member in the largest of the three windows.

use h4_formats::archive::Resources;
use h4_rules::exchange::Exchange;
use h4_rules::magic::LEVELS;
use h4_rules::towns::{self, building};
use h4_state::map::{Content, ObjectId};
use h4_state::town::{Town, DWELLINGS};
use h4_ui::{font_for_height, Align, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::{get_time, is_key_pressed, is_mouse_button_pressed, vec2, Color, KeyCode, MouseButton, Rect, Vec2, BLACK, WHITE};

use crate::army_rows::{RowButtons, Rows, RowsView};
use crate::fonts::BAND;
use crate::map_panel::{scrolled_to, with_thousands};
use crate::minimap::Minimap;
use crate::portraits::{PortraitSize, Portraits};
use crate::texts::Texts;
use crate::town_list::{ends_of_scrollbar, towns_of, Scrollbar, TownRows};
use crate::town_view::{ground_of, Place, TownView, PICTURE};
use crate::windows::{town_name, Scene, WindowOrder};

/// The game's windows, for screens of these sizes, the largest first.
const WINDOWS: [(&str, Vec2); 3] =
    [("town.1280", vec2(1280., 1024.)), ("town.1024", vec2(1024., 768.)), ("town.0800", vec2(800., 600.))];

/// The list of towns: how many are seen, and how far it is from one to the next.
const LISTED: usize = 3;
const LIST_STEP: f32 = 63.;

/// A single row of rings stands so much lower than the upper one of two.
const SINGLE_BELOW: f32 = 30.;

const MATERIALS: [&str; 7] = ["Gold", "Wood", "Ore", "Crystal", "Sulfur", "Mercury", "Gems"];

/// Places for creatures for hire.
const ICONS: usize = 6;

const NOTE: Color = Color::new(0.09, 0.07, 0.05, 0.95);

/// What a click on a building of the town leads to (`4aeed0`).
pub fn on_click(town: usize, number: usize) -> WindowOrder {
    const DWELLING_END: usize = building::DWELLING + DWELLINGS;
    const GUILD_END: usize = building::MAGE_GUILD_1 + LEVELS;
    match number {
        building::VILLAGE_HALL..=building::CITY_HALL => WindowOrder::Buildings,
        building::FORT..=building::CASTLE | building::DWELLING..DWELLING_END => WindowOrder::Troops,
        building::MAGE_GUILD_1..GUILD_END => WindowOrder::Spells,
        b if building::LIBRARIES.contains(&b) => WindowOrder::Spells,
        building::TAVERN => WindowOrder::Tavern,
        building::MANA_VORTEX if towns::building(town, number).is_some() => WindowOrder::Vortex,
        other => WindowOrder::Describe(other),
    }
}

/// The dwellings that stand, with who lives there and how many can be hired.
pub fn for_hire(town: &Town) -> impl Iterator<Item = (usize, usize, i32)> + '_ {
    (0..DWELLINGS)
        .filter(|&d| town.built.contains(building::DWELLING + d))
        .filter_map(|d| Some((d, towns::resident(town.town_type, d)?, towns::available(town, d))))
}

pub struct TownWindow {
    windows: Vec<(Layers, Vec2)>,
    view: TownView,
    /// Places in a portrait for the number of creatures.
    plate: Layers,
    ok: Button,
    towns: TownRows,
    scroll: Scrollbar,
    fonts: Vec<TextFont>,
    texts: Texts,
    /// The first town of the list on screen, and the town for which it was scrolled.
    first: usize,
    scrolled_for: Option<ObjectId>,
    /// The armies seen last, for the time another window lies over this one.
    rows: Option<(ObjectId, Rows)>,
}

impl TownWindow {
    pub fn load(res: &Resources) -> Result<TownWindow, String> {
        let windows = WINDOWS.iter().map(|&(name, size)| Ok((Layers::load(res, name)?, size)));
        // the largest first
        let fonts = [20, 16, 14, 12, 10, 8].map(font_for_height);
        Ok(TownWindow {
            windows: windows.collect::<Result<_, String>>()?,
            view: TownView::default(),
            plate: Layers::load(res, "creature_rings")?,
            ok: Button::load(res, "ok")?,
            towns: TownRows::load(res, "town.list")?,
            scroll: Scrollbar::load(res)?,
            fonts: fonts.iter().map(|name| TextFont::load(res, name)).collect::<Result<_, _>>()?,
            texts: Texts::load(res)?,
            first: 0,
            scrolled_for: None,
            rows: None,
        })
    }

    /// The town behind another of its windows: only to look at.
    pub fn draw_behind(&mut self, id: ObjectId, view: &mut RowsView, scene: &Scene, portraits: &mut Portraits, minimap: &mut Minimap, screen: Screen) {
        let rows = self.rows.filter(|&(town, _)| town == id).map(|(_, rows)| rows);
        let rows = rows.or_else(|| Some(Rows::new(Exchange::of_object(scene.state, id, None).ok()?, (0, 0))));
        let Some(mut rows) = rows else { return };
        (rows.picked, rows.dividing, rows.question) = (None, false, None);
        // an interface of its own, in which the mouse can't be on anything
        let mut nobody = Ui::new(screen);
        nobody.cover(screen.top_band(screen.size.y));
        self.show(id, &rows, None, view, scene, portraits, minimap, &mut nobody);
    }

    #[allow(clippy::too_many_arguments)] // what is shown, and with what
    pub fn show(
        &mut self,
        id: ObjectId,
        rows: &Rows,
        described: Option<usize>,
        view: &mut RowsView,
        scene: &Scene,
        portraits: &mut Portraits,
        minimap: &mut Minimap,
        ui: &mut Ui,
    ) -> Option<WindowOrder> {
        let object = scene.state.object(id)?;
        let Content::Town(town) = &object.content else { return None };
        self.rows = Some((id, *rows));
        let now = get_time();
        self.view.look_at(scene.res, id, town, ground_of(object, &scene.state.map), now);
        ui.screen.fill(ui.screen.top_band(ui.screen.size.y), BLACK);
        let mut order = view.ask(rows, ui);
        if described.is_some() {
            // a click anywhere closes the description, and gets to nothing below it
            let all = ui.screen.top_band(ui.screen.size.y);
            order = order.or(ui.clickable("town_description", all).clicked.then_some(WindowOrder::Close));
        }

        let index = chosen_window(ui.screen.size);
        let (window, size) = (&self.windows[index].0, self.windows[index].1);
        let Layout { corner, picture } = layout(window, size, ui.screen.size)?;
        let place = |name: &str| window.place(name).map(|p| p.offset(corner));

        // the elements below the picture, before the picture gets the mouse
        let button_at = |name: &str| place(name).map_or(corner, |p| p.point());
        let (menu_look, menu) = ui.button("town_menu", place("Menu_Button_Released").unwrap_or_default(), true);
        let ok_at = button_at("OK_Button");
        let (ok_look, ok) = ui.button("town_ok", self.ok.area(ok_at), true);
        let panel = place("Background").unwrap_or_default();
        let bar = place("Border").unwrap_or_default();

        // the picture, and the building the mouse is on
        let free = ui.pointer_is_free() && !panel.contains(ui.pointer()) && ui.dragged().is_none();
        let pointed = self.view.building_at(ui.pointer(), &picture).filter(|_| free);
        self.view.draw(&ui.screen, &picture, pointed, now);
        if let Some(b) = pointed {
            if ui.clickable(("town_building", b), picture.seen).clicked {
                order = order.or(Some(on_click(town.town_type, b)));
            }
            if is_mouse_button_pressed(MouseButton::Right) {
                order = order.or(Some(WindowOrder::Describe(b)));
            }
        }

        window.draw(&ui.screen, "Background", corner);
        window.draw(&ui.screen, "Border", corner);
        let menu_picture = match menu_look {
            ButtonLook::Highlighted => "Menu_Button_Highlighted",
            ButtonLook::Pressed => "Menu_Button_Pressed",
            _ => "Menu_Button_Released",
        };
        window.draw(&ui.screen, menu_picture, corner);
        self.ok.draw(&ui.screen, ok_at, ok_look);
        if let Some(place) = place("Town_Name") {
            // one that the map gives no name is called by its kind, in the language of the game
            let kind = format!("{}.town", town_name(town));
            let name = if town.name.is_empty() { self.texts.get(&kind) } else { &town.name };
            self.write(&ui.screen, name, place);
        }
        let funds = object.owner.and_then(|c| scene.state.player(c)).map(|p| p.resources).unwrap_or_default();
        for (material, amount) in MATERIALS.iter().zip(funds) {
            window.draw(&ui.screen, material, corner);
            if let Some(place) = place(&format!("{material}_Number")) {
                self.write(&ui.screen, &with_thousands(amount), place);
            }
        }

        // creatures for hire
        let mut hint = pointed.map(|b| building_text(scene, town, b).0.to_string());
        for (i, (dwelling, creature, _)) in for_hire(town).take(ICONS).enumerate() {
            // (the smallest window has no room for them)
            let Some(area) = place(&format!("dwelling_{}", i + 1)) else { break };
            portraits.draw_creature(scene.res, &ui.screen, creature, PortraitSize::Small, area.center());
            let response = ui.clickable(("town_dwelling", dwelling), area);
            if response.clicked {
                order = order.or(Some(WindowOrder::Troops));
            }
            if response.hovered {
                let growth = towns::recruits_a_week(scene.state, id, dwelling, scene.tables).to_string();
                let many = self.texts.creature(creature).map_or("?", |c| c.plural.as_str());
                hint = Some(self.texts.fill("town_icon_label.misc", &[("growth", &growth), ("creatures", many)]));
            }
        }
        // the rings lie over the portraits
        window.draw(&ui.screen, "Creature_Portrait_Rings", corner);
        for (i, (_, _, count)) in for_hire(town).take(ICONS).enumerate() {
            let Some(area) = place(&format!("dwelling_{}", i + 1)) else { break };
            let Some(portrait) = self.plate.place("portrait") else { break };
            let at = area.point() - portrait.point();
            self.plate.draw(&ui.screen, "inset", at);
            if let Some(place) = self.plate.place("inset_text") {
                self.write(&ui.screen, &count.to_string(), place.offset(at));
            }
        }

        // garrison and army
        let two = rows.exchange.has_two_rows();
        if !two {
            window.draw(&ui.screen, "Single_Border", corner);
        }
        let buttons = RowButtons {
            garrison: false,
            down: button_at("Move_Down_Released"),
            up: button_at("Move_Up_Released"),
            split: button_at("Split_Button"),
            split_single: button_at("Single_Split_Button"),
        };
        order = order.or(view.show_buttons(rows, &buttons, scene, ui));
        let rings = button_at("Army_Display") + vec2(0., if two { 0. } else { SINGLE_BELOW });
        order = order.or(view.show(rows, scene, portraits, ui, rings));

        order = order.or(self.show_towns(id, index, corner, scene, minimap, ui));
        if let Some(text) = hint.filter(|_| described.is_none() && rows.question.is_none()) {
            draw_hint(&text, scene, ui);
        }
        if let Some(b) = described {
            let (name, help) = building_text(scene, town, b);
            draw_description(name, help, picture.seen, scene, ui);
        }
        ui.cover(panel);
        ui.cover(bar);
        view.draw_over(rows, scene, portraits, &self.texts, ui);

        let enter = ui.keys_are_free() && is_key_pressed(KeyCode::Enter);
        order.or(menu.then_some(WindowOrder::Buildings)).or((ok || enter).then_some(WindowOrder::Close))
    }

    /// The player's towns; a click on another one shows that.
    #[allow(clippy::too_many_arguments)] // what is listed, where, and with what
    fn show_towns(&mut self, shown: ObjectId, index: usize, corner: Vec2, scene: &Scene, minimap: &mut Minimap, ui: &mut Ui) -> Option<WindowOrder> {
        let owner = scene.state.object(shown)?.owner?;
        let towns = towns_of(scene.state, owner);
        let window = &self.windows[index].0;
        if self.scrolled_for != Some(shown) {
            self.scrolled_for = Some(shown);
            let at = towns.iter().position(|&id| id == shown).unwrap_or(0);
            self.first = scrolled_to(self.first, at, LISTED);
        }
        let last = towns.len().saturating_sub(LISTED);
        if let Some(bar) = window.place("Scrollbar").map(|p| p.offset(corner)).filter(|_| last > 0) {
            let (up, down) = ends_of_scrollbar(bar);
            if ui.clickable("towns_up", up).clicked {
                self.first = self.first.saturating_sub(1);
            }
            if ui.clickable("towns_down", down).clicked {
                self.first += 1;
            }
            self.first = self.first.min(last);
            self.scroll.draw(&ui.screen, bar, self.first as f32 / last as f32);
        }
        self.first = self.first.min(last);
        let at = window.place("Town_list")?.point() + corner;
        let size = self.towns.frame.place("frame")?.size();
        let mut order = None;
        for row in 0..LISTED {
            let id = towns.get(self.first + row).copied();
            let at = at + vec2(0., row as f32 * LIST_STEP);
            let object = id.and_then(|id| scene.state.object(id));
            self.towns.draw(&ui.screen, scene, at, object, id == Some(shown), minimap);
            let Some(id) = id else { continue };
            if ui.clickable(("other_town", row), Rect::new(at.x, at.y, size.x, size.y)).clicked && id != shown {
                order = Some(WindowOrder::ShowTown(id));
            }
        }
        order
    }

    /// One line in the middle of its place, in the largest font that fits.
    fn write(&self, screen: &Screen, text: &str, place: Rect) {
        let fits = |font: &&TextFont| font.line_height() <= place.h + 4. && font.width(text) <= place.w;
        if let Some(font) = self.fonts.iter().find(fits).or(self.fonts.last()) {
            font.draw_centered(screen, text, place, Ink::PLAIN);
        }
    }
}

/// The name of a building and what it is for.
fn building_text<'a>(scene: &Scene<'a>, town: &Town, number: usize) -> (&'a str, &'a str) {
    scene.tables.buildings.info(town.town_type, number).map_or(("?", ""), |i| (i.name.as_str(), i.help.as_str()))
}

/// Beside the mouse: what it is on.
fn draw_hint(text: &str, scene: &Scene, ui: &Ui) {
    let size = vec2(scene.fonts.text.width(text) + 16., 24.);
    let at = ui.pointer() + vec2(14., -28.);
    let at = at.clamp(Vec2::ZERO, (ui.screen.size - size).max(Vec2::ZERO)).floor();
    let area = Rect::new(at.x, at.y, size.x, size.y);
    ui.screen.fill(area, BAND);
    scene.fonts.text.draw_centered(&ui.screen, text, area, Ink::light(WHITE));
}

/// In the middle of the picture: a building without a window of its own.
fn draw_description(name: &str, help: &str, picture: Rect, scene: &Scene, ui: &Ui) {
    const WIDTH: f32 = 440.;
    let lines = scene.fonts.text.lines(help, WIDTH - 40.);
    let height = 76. + lines as f32 * scene.fonts.text.line_height();
    let corner = (picture.center() - vec2(WIDTH, height) / 2.).floor();
    ui.screen.fill(Rect::new(corner.x, corner.y, WIDTH, height), NOTE);
    let title = Rect::new(corner.x + 20., corner.y + 14., WIDTH - 40., 28.);
    scene.fonts.title.draw_centered(&ui.screen, name, title, Ink::light(WHITE));
    let text = Rect::new(title.x, title.y + 40., title.w, height - 60.);
    scene.fonts.text.draw_in(&ui.screen, help, text, Align::Center, Ink::light(WHITE));
}

/// The largest window that fits; a tiny screen gets the smallest, whatever is cut off.
fn chosen_window(screen: Vec2) -> usize {
    WINDOWS.iter().position(|(_, size)| size.cmple(screen).all()).unwrap_or(WINDOWS.len() - 1)
}

/// Where the window and the picture in it are on screen.
struct Layout {
    corner: Vec2,
    picture: Place,
}

/// The picture is as wide as the window and ends where the frame begins; what is too high for
/// the window is cut off at the top. A higher screen shows more of it there, which the game
/// doesn't do: it has only screens of the three sizes.
fn layout(window: &Layers, size: Vec2, screen: Vec2) -> Option<Layout> {
    let image = window.place("town_image")?;
    let scale = size.x / PICTURE.x;
    let hidden = (PICTURE.y * scale - image.bottom()).max(0.).floor();
    let free = (screen - size).max(Vec2::ZERO);
    let more = free.y.min(hidden);
    let corner = vec2(free.x / 2., more + (free.y - more) / 2.).floor();
    let bottom = corner.y + image.bottom();
    let at = vec2(corner.x + image.x, bottom - PICTURE.y * scale);
    let top = at.y.max(0.);
    let right = corner.x + size.x;
    let seen = Rect::new(at.x, top, right - at.x, bottom - top);
    Some(Layout { corner, picture: Place { corner: at, scale, seen } })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buildings_lead_to_their_windows() {
        let leads = |town, buildings: &[usize], to| assert!(buildings.iter().all(|&b| on_click(town, b) == to), "{to:?}");
        leads(0, &[0, 1, 2], WindowOrder::Buildings);
        leads(0, &[3, 4, 5, 12, 19], WindowOrder::Troops);
        leads(0, &[20, 24, 25, 26], WindowOrder::Spells);
        leads(0, &[9], WindowOrder::Tavern);
        leads(3, &[36], WindowOrder::Vortex);
        for b in [6, 7, 8, 10, 11, 27, 30, 42] {
            assert_eq!(on_click(0, b), WindowOrder::Describe(b));
        }
    }

    #[test]
    fn the_largest_window_that_fits_is_taken() {
        let size = |w, h| WINDOWS[chosen_window(vec2(w, h))].1.x;
        assert_eq!([size(1280., 1024.), size(1280., 800.), size(1000., 2000.), size(640., 480.)], [1280., 1024., 800., 800.]);
    }

    /// Needs the game: the windows have all that is drawn and named here, and the picture
    /// fills the screen above the frame.
    #[test]
    fn the_game_has_what_the_window_draws() {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        for (name, size) in WINDOWS {
            let window = Layers::load(&res, name).unwrap();
            let common = [
                "Background", "Border", "town_image", "Town_Name", "Town_list", "Scrollbar", "Menu_Button_Released",
                "Menu_Button_Highlighted", "Menu_Button_Pressed", "Move_Up_Released", "Move_Down_Released", "OK_Button",
                "Army_Display", "Single_Border", "Split_Button", "Single_Split_Button",
            ];
            common.iter().for_each(|layer| assert!(window.place(layer).is_some(), "{name} has no {layer}"));
            for material in MATERIALS {
                assert!(window.place(material).is_some() && window.place(&format!("{material}_Number")).is_some(), "{name}: {material}");
            }
            let icons = (1..=ICONS).filter(|i| window.place(&format!("dwelling_{i}")).is_some()).count();
            assert_eq!(icons, if size.x < 1000. { 0 } else { ICONS }, "{name}");
            let exact = layout(&window, size, size).unwrap();
            assert_eq!((exact.corner, exact.picture.seen.y), (Vec2::ZERO, 0.));
            assert!(exact.picture.seen.w >= size.x - 1. && exact.picture.seen.bottom() > window.place("Border").unwrap().y);
            // a higher screen shows more of the picture, a still higher one is black at the top
            let higher = layout(&window, size, size + vec2(200., 400.)).unwrap();
            assert!(higher.picture.corner.y > 0. && higher.corner.x == 100.);
        }
        let texts = Texts::load(&res).unwrap();
        assert!(texts.fill("town_icon_label.misc", &[("growth", "7"), ("creatures", "x")]).contains('7'));
    }
}
