//! The town: its picture with everything that is built there (`town_view`), and below it the
//! creatures for hire, the garrison with the army at the door, the player's other towns and the
//! purse. The pictures and their places are the game's own (`decomp/town_window.md`).
//!
//! A click on a building leads to the window for it. Those the game has but we don't (market,
//! shipyard, caravan, prison and some buildings of single towns) tell only what they are. Not
//! here yet: the governor and the numbers of a member in the largest of the three windows.
//!
//! On a screen of another size the frame is made longer and the picture fills the rest
//! ([`Fitted`]).

use h4_formats::archive::Resources;
use h4_rules::exchange::Exchange;
use h4_rules::magic::LEVELS;
use h4_rules::ships;
use h4_rules::towns::{self, building};
use h4_state::map::{Content, ObjectId};
use h4_state::town::{Town, DWELLINGS};
use h4_ui::{font_for_height, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::{get_time, is_key_pressed, is_mouse_button_pressed, vec2, KeyCode, MouseButton, Rect, Vec2, BLACK, WHITE};

use crate::army_rows::{RowButtons, Rows, RowsView};
use crate::fonts::BAND;
use crate::hire_window::{draw_told, told_closed, Told};
use crate::map_panel::{scrolled_to, with_thousands};
use crate::minimap::Minimap;
use crate::portraits::{PortraitSize, Portraits};
use crate::stretch::{draw_pieces, moved, pieces, Cut, Piece, Span};
use crate::texts::Texts;
use crate::town_list::{ends_of_scrollbar, towns_of, Scrollbar, TownRows};
use crate::town_view::{ground_of, Place, TownView, PICTURE, SKY};
use crate::windows::{town_name, Scene, WindowOrder};

/// One of the game's windows.
struct Design {
    name: &'static str,
    /// The screen it is made for.
    size: Vec2,
    /// A part of the panel with the armies without anything on it, at its right end. A longer
    /// window has more of it, as the game's largest one has. (Farther left the edge of the
    /// panel has a hole, which the layer for a single row closes.)
    plain: Span,
}

/// The largest first.
const WINDOWS: [Design; 3] = [
    Design { name: "town.1280", size: vec2(1280., 1024.), plain: (935., 1003.) },
    Design { name: "town.1024", size: vec2(1024., 768.), plain: (920., 992.) },
    Design { name: "town.0800", size: vec2(800., 600.), plain: (712., 770.) },
];

/// The smallest window has no creatures for hire. Where it is longer, they go between the
/// towns and the armies, with the rings of the next window; this is the cut for them, how much
/// room they need, and parchment to fill it with.
const HIRE_CUT: f32 = 207.;
const HIRE_ROOM: f32 = 158.;
const PARCHMENT: Span = (9., 57.);

/// So many columns at the sides of some pictures of the land have another color.
const SPOILED: f32 = 3.;

/// The list of towns: how many are seen, and how far it is from one to the next.
const LISTED: usize = 3;
const LIST_STEP: f32 = 63.;

/// A single row of rings stands so much lower than the upper one of two.
const SINGLE_BELOW: f32 = 30.;

const MATERIALS: [&str; 7] = ["Gold", "Wood", "Ore", "Crystal", "Sulfur", "Mercury", "Gems"];

/// Places for creatures for hire.
const ICONS: usize = 6;

/// What a click on a building of the town leads to (`4aeed0`).
pub fn on_click(town: usize, number: usize) -> WindowOrder {
    const DWELLING_END: usize = building::DWELLING + DWELLINGS;
    const GUILD_END: usize = building::MAGE_GUILD_1 + LEVELS;
    match number {
        building::VILLAGE_HALL..=building::CITY_HALL => WindowOrder::Buildings,
        building::FORT..=building::CASTLE => WindowOrder::HireAll,
        building::DWELLING..DWELLING_END => WindowOrder::OpenDwelling(number - building::DWELLING),
        building::MAGE_GUILD_1..GUILD_END => WindowOrder::Spells,
        b if building::LIBRARIES.contains(&b) => WindowOrder::Spells,
        building::TAVERN => WindowOrder::Tavern,
        ships::SHIPYARD => WindowOrder::Shipyard,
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
    /// By [`WINDOWS`].
    windows: [Layers; 3],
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
        // the largest first
        let fonts = [20, 16, 14, 12, 10, 8].map(font_for_height);
        Ok(TownWindow {
            windows: load_windows(res)?,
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

    /// The town behind another of its windows: only to look at. Without what that window has
    /// too: the button to close it, and perhaps the purse.
    #[allow(clippy::too_many_arguments)] // what is shown, and with what
    pub fn draw_behind(&mut self, id: ObjectId, purse: bool, view: &mut RowsView, scene: &Scene, portraits: &mut Portraits, minimap: &mut Minimap, screen: Screen) {
        let rows = self.rows.filter(|&(town, _)| town == id).map(|(_, rows)| rows);
        let rows = rows.or_else(|| Some(Rows::new(Exchange::of_object(scene.state, id, None).ok()?, (0, 0))));
        let Some(mut rows) = rows else { return };
        (rows.picked, rows.dividing, rows.question) = (None, false, None);
        // an interface of its own, in which the mouse can't be on anything
        let mut nobody = Ui::new(screen);
        nobody.cover(screen.top_band(screen.size.y));
        self.show_parts(id, &rows, None, Parts { buttons: false, purse }, view, scene, portraits, minimap, &mut nobody);
    }

    #[allow(clippy::too_many_arguments)] // what is shown, and with what
    pub fn show(
        &mut self,
        id: ObjectId,
        rows: &Rows,
        told: Option<Told>,
        view: &mut RowsView,
        scene: &Scene,
        portraits: &mut Portraits,
        minimap: &mut Minimap,
        ui: &mut Ui,
    ) -> Option<WindowOrder> {
        self.show_parts(id, rows, told, Parts { buttons: true, purse: true }, view, scene, portraits, minimap, ui)
    }

    #[allow(clippy::too_many_arguments)]
    fn show_parts(
        &mut self,
        id: ObjectId,
        rows: &Rows,
        told: Option<Told>,
        parts: Parts,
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
        if told.is_some() {
            // a click anywhere closes the message, and gets to nothing below it
            order = order.or(told_closed(ui).then_some(WindowOrder::Close));
        }

        let window = Fitted::new(&self.windows, ui.screen.size)?;
        let picture = window.picture;
        let place = |name: &str| window.place(name);

        // the elements below the picture, before the picture gets the mouse
        let button_at = |name: &str| place(name).map_or(Vec2::ZERO, |p| p.point());
        let (menu_look, menu) = ui.button("town_menu", place("Menu_Button_Released").unwrap_or_default(), true);
        let ok_at = button_at("OK_Button");
        let (ok_look, ok) = ui.button("town_ok", self.ok.area(ok_at), true);
        let (panel, bar) = (window.band("Background"), window.band("Border"));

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

        window.draw_long(&ui.screen, "Background");
        window.draw_long(&ui.screen, "Border");
        let menu_picture = match menu_look {
            ButtonLook::Highlighted => "Menu_Button_Highlighted",
            ButtonLook::Pressed => "Menu_Button_Pressed",
            _ => "Menu_Button_Released",
        };
        if parts.buttons {
            window.draw(&ui.screen, menu_picture);
            self.ok.draw(&ui.screen, ok_at, ok_look);
        }
        if let Some(place) = place("Town_Name") {
            self.write(&ui.screen, &name_on_ribbon(town, &self.texts), place);
        }
        let funds = object.owner.and_then(|c| scene.state.player(c)).map(|p| p.resources).unwrap_or_default();
        for (material, amount) in MATERIALS.iter().zip(funds).filter(|_| parts.purse) {
            window.draw(&ui.screen, material);
            if let Some(place) = place(&format!("{material}_Number")) {
                self.write(&ui.screen, &with_thousands(amount), place);
            }
        }

        // creatures for hire
        let mut hint = pointed.map(|b| building_name(scene, town, b).to_string());
        for (i, (dwelling, creature, _)) in for_hire(town).take(ICONS).enumerate() {
            // (the smallest window has no room for them, if it isn't longer)
            let Some(area) = window.dwelling(i) else { break };
            portraits.draw_creature(scene.res, &ui.screen, creature, PortraitSize::Small, area.center());
            let response = ui.clickable(("town_dwelling", dwelling), area);
            if response.clicked {
                order = order.or(Some(WindowOrder::OpenDwelling(dwelling)));
            }
            if response.hovered {
                let growth = towns::recruits_a_week(scene.state, id, dwelling, scene.tables).to_string();
                let many = self.texts.creature(creature).map_or("?", |c| c.plural.as_str());
                hint = Some(self.texts.fill("town_icon_label.misc", &[("growth", &growth), ("creatures", many)]));
            }
        }
        // the rings lie over the portraits
        if let Some((layers, moved)) = window.hire {
            layers.draw(&ui.screen, "Creature_Portrait_Rings", moved);
        }
        for (i, (_, _, count)) in for_hire(town).take(ICONS).enumerate() {
            let Some(area) = window.dwelling(i) else { break };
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
            window.draw(&ui.screen, "Single_Border");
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
        let clicked = view.show(rows, scene, portraits, ui, rings);
        // a double click shows all about a member (`4b1010`)
        order = order.or(view.double_clicked().map(WindowOrder::ShowMember)).or(clicked);

        order = order.or(self.show_towns(id, scene, minimap, ui));
        if let Some(text) = hint.filter(|_| told.is_none() && rows.question.is_none()) {
            draw_hint(&text, scene, ui);
        }
        ui.cover(panel);
        ui.cover(bar);
        view.draw_over(rows, scene, portraits, &self.texts, ui);
        if let Some(told) = told {
            draw_told(told, Some(id), scene, portraits, &self.texts, &ui.screen);
        }

        let enter = ui.keys_are_free() && is_key_pressed(KeyCode::Enter);
        order.or(menu.then_some(WindowOrder::Buildings)).or((ok || enter).then_some(WindowOrder::Close))
    }

    /// The player's towns; a click on another one shows that.
    fn show_towns(&mut self, shown: ObjectId, scene: &Scene, minimap: &mut Minimap, ui: &mut Ui) -> Option<WindowOrder> {
        let owner = scene.state.object(shown)?.owner?;
        let towns = towns_of(scene.state, owner);
        let window = Fitted::new(&self.windows, ui.screen.size)?;
        if self.scrolled_for != Some(shown) {
            self.scrolled_for = Some(shown);
            let at = towns.iter().position(|&id| id == shown).unwrap_or(0);
            self.first = scrolled_to(self.first, at, LISTED);
        }
        let last = towns.len().saturating_sub(LISTED);
        if let Some(bar) = window.place("Scrollbar").filter(|_| last > 0) {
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
        let at = window.place("Town_list")?.point();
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

fn building_name<'a>(scene: &Scene<'a>, town: &Town, number: usize) -> &'a str {
    scene.tables.buildings.info(town.town_type, number).map_or("?", |i| i.name.as_str())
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

/// The name of a town as on the ribbon of its window. One that the map gives no name is called
/// by its kind, in the language of the game.
pub fn name_on_ribbon(town: &Town, texts: &Texts) -> String {
    if town.name.is_empty() { texts.get(&format!("{}.town", town_name(town))).to_string() } else { town.name.clone() }
}

/// What of the window is drawn, besides what always is.
#[derive(Clone, Copy)]
struct Parts {
    buttons: bool,
    purse: bool,
}

fn load_windows(res: &Resources) -> Result<[Layers; 3], String> {
    let [a, b, c] = WINDOWS.map(|design| Layers::load(res, design.name));
    Ok([a?, b?, c?])
}

/// The largest window that fits; a tiny screen gets the smallest, whatever is cut off.
fn chosen_window(screen: Vec2) -> usize {
    WINDOWS.iter().position(|design| design.size.cmple(screen).all()).unwrap_or(WINDOWS.len() - 1)
}

/// One of the windows made as long as the screen, at its lower edge, and the picture of the
/// town above it. The game has only screens of the three sizes; on those nothing is changed.
struct Fitted<'a> {
    layers: &'a Layers,
    screen: Vec2,
    cuts: Vec<Cut>,
    /// How much lower everything is.
    down: f32,
    /// The window with the rings of the creatures for hire, and how far they move.
    hire: Option<(&'a Layers, Vec2)>,
    picture: Place,
}

impl<'a> Fitted<'a> {
    /// `None` if the game's files lack a layer.
    fn new(windows: &'a [Layers; 3], screen: Vec2) -> Option<Fitted<'a>> {
        let index = chosen_window(screen);
        let (layers, design) = (&windows[index], &WINDOWS[index]);
        // rather a little under the edge of the screen than a slit there
        let gap = (screen.x - design.size.x).ceil().max(0.);
        let down = (screen.y - design.size.y).max(0.).floor();
        let (mut cuts, mut hire) = (Vec::new(), None);
        let mut room = 0.;
        if layers.place("dwelling_1").is_some() {
            hire = Some((layers, vec2(0., down)));
        } else if gap >= HIRE_ROOM {
            room = HIRE_ROOM;
            cuts.push(Cut::new(HIRE_CUT, &[(PARCHMENT, room)]));
            let larger = &windows[index.checked_sub(1)?];
            let rings = larger.place("Creature_Portrait_Rings")?;
            // as far below the upper edge of the frame as there
            let lower = layers.place("Background")?.y - larger.place("Background")?.y;
            hire = Some((larger, vec2((HIRE_CUT + (room - rings.w) / 2.).floor() - rings.x, lower + down)));
        }
        cuts.push(Cut::new(design.plain.1, &[(design.plain, gap - room)]));
        let bottom = layers.place("town_image")?.bottom() + down;
        Some(Fitted { layers, screen, cuts, down, hire, picture: picture_above(bottom, screen) })
    }

    /// Where something of the window is on screen.
    fn place(&self, name: &str) -> Option<Rect> {
        let place = self.layers.place(name)?;
        // this button hangs at the end of the frame, over the strip that is repeated
        let at = if name == "OK_Button" { f32::MAX } else { place.x };
        Some(place.offset(vec2(moved(at, &self.cuts), self.down)))
    }

    fn draw(&self, screen: &Screen, name: &str) {
        if let Some((place, drawn)) = self.layers.place(name).zip(self.place(name)) {
            self.layers.draw(screen, name, drawn.point() - place.point());
        }
    }

    /// Draw a picture that goes from one edge of the screen to the other.
    fn draw_long(&self, screen: &Screen, name: &str) {
        let Some(place) = self.layers.place(name) else { return };
        let rows = [Piece { from: place.y, length: place.h, to: place.y + self.down }];
        draw_pieces(self.layers, screen, name, place, &pieces((place.x, place.right()), &self.cuts), &rows);
    }

    /// What such a picture covers.
    fn band(&self, name: &str) -> Rect {
        let place = self.layers.place(name).unwrap_or_default();
        Rect::new(0., place.y + self.down, self.screen.x, place.h)
    }

    /// The place of a creature for hire.
    fn dwelling(&self, i: usize) -> Option<Rect> {
        let (layers, moved) = self.hire?;
        Some(layers.place(&format!("dwelling_{}", i + 1))?.offset(moved))
    }
}

/// The picture of a town on the part of the screen above `bottom`: as wide as the screen, and
/// what is too high is cut off at the top, as in the game. But only the sky: on a wide screen
/// the picture is smaller than that and stands in the middle.
fn picture_above(bottom: f32, screen: Vec2) -> Place {
    let scale = (screen.x / PICTURE.x).min(bottom / (PICTURE.y - SKY));
    let size = PICTURE * scale;
    let corner = vec2((screen.x - size.x) / 2., bottom - size.y);
    let filled = Rect::new(0., 0., screen.x, bottom);
    let top = corner.y.max(0.);
    // where the land goes on, without the spoiled columns at the edges of some pictures
    let edge = if corner.x > 0. { SPOILED * scale } else { 0. };
    let seen = Rect::new(corner.x + edge, top, size.x - 2. * edge, bottom - top);
    Place { corner, scale, seen, filled }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use h4_state::town::BuildingSet;

    use super::*;
    use crate::town_view::seen_buildings;

    #[test]
    fn buildings_lead_to_their_windows() {
        let leads = |town, buildings: &[usize], to| assert!(buildings.iter().all(|&b| on_click(town, b) == to), "{to:?}");
        leads(0, &[0, 1, 2], WindowOrder::Buildings);
        leads(0, &[3, 4, 5], WindowOrder::HireAll);
        leads(0, &[12], WindowOrder::OpenDwelling(0));
        leads(0, &[19], WindowOrder::OpenDwelling(7));
        leads(0, &[20, 24, 25, 26], WindowOrder::Spells);
        leads(0, &[9], WindowOrder::Tavern);
        leads(0, &[6], WindowOrder::Shipyard);
        leads(3, &[36], WindowOrder::Vortex);
        for b in [7, 8, 10, 11, 27, 30, 42] {
            assert_eq!(on_click(0, b), WindowOrder::Describe(b));
        }
    }

    #[test]
    fn the_largest_window_that_fits_is_taken() {
        let size = |w, h| WINDOWS[chosen_window(vec2(w, h))].size.x;
        assert_eq!([size(1280., 1024.), size(1280., 800.), size(1000., 2000.), size(640., 480.)], [1280., 1024., 800., 800.]);
    }

    #[test]
    fn only_the_sky_of_the_picture_is_cut_off() {
        // as wide as the screen of the game's sizes
        let game = picture_above(401., vec2(800., 600.));
        assert_eq!((game.corner.x, game.scale, game.seen.y), (0., 0.625, 0.));
        // on a wide one the highest building still is on screen, and the sides are filled
        let wide = picture_above(499., vec2(1200., 698.));
        assert!((wide.corner.y + SKY * wide.scale).abs() < 0.01 && wide.corner.x > 0.);
        assert_eq!(wide.filled.w, 1200.);
    }

    /// The screens that are tried: the game's own, those of common windows, and 21:9.
    const SCREENS: [Vec2; 8] = [
        vec2(800., 600.),
        vec2(1024., 768.),
        vec2(1280., 1024.),
        vec2(1280., 800.),
        vec2(1200., 698.),
        vec2(853.3, 682.7),
        vec2(1720., 720.),
        vec2(2560., 1080.),
    ];

    /// Needs the game: the windows have all that is drawn and named here. On a screen of its own
    /// size nothing moves; on any other the window goes from one edge to the other.
    #[test]
    fn the_window_fills_the_screen() {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        let windows = load_windows(&res).unwrap();
        for (window, design) in windows.iter().zip(&WINDOWS) {
            let name = design.name;
            let common = [
                "Background", "Border", "town_image", "Town_Name", "Town_list", "Scrollbar", "Menu_Button_Released",
                "Menu_Button_Highlighted", "Menu_Button_Pressed", "Move_Up_Released", "Move_Down_Released", "OK_Button",
                "Army_Display", "Single_Border", "Split_Button", "Single_Split_Button",
            ];
            let fitted = Fitted::new(&windows, design.size).unwrap();
            for layer in common {
                assert_eq!(fitted.place(layer), Some(window.place(layer).unwrap_or_else(|| panic!("{name} has no {layer}"))));
            }
            for material in MATERIALS {
                assert!(window.place(material).is_some() && window.place(&format!("{material}_Number")).is_some(), "{name}: {material}");
            }
            assert_eq!(fitted.picture.corner.x, 0.);
        }
        for screen in SCREENS {
            let fitted = Fitted::new(&windows, screen).unwrap();
            for layer in ["Background", "Border"] {
                let place = fitted.layers.place(layer).unwrap();
                let columns = pieces((place.x, place.right()), &fitted.cuts);
                let joined = columns.windows(2).all(|p| p[0].to + p[0].length == p[1].to);
                let end = columns.last().map_or(0., |p| p.to + p.length);
                assert!(joined && columns[0].to == 0. && (screen.x..screen.x + 1.).contains(&end), "{screen}: {layer}");
            }
            let panel = fitted.band("Background");
            assert!((panel.bottom() - screen.y).abs() < 1., "{screen}");
            let ok = fitted.place("OK_Button").unwrap();
            assert!(ok.right() < screen.x && ok.right() > screen.x - 40., "{screen}");
            // the picture and its reflections reach both edges, without a slit above the frame
            let picture = fitted.picture;
            let width = picture.seen.w + picture.sides().map(|(side, _)| side.w).sum::<f32>();
            assert!((width - screen.x).abs() < 0.01 && picture.seen.y == 0., "{screen}");
            assert!(picture.seen.bottom() > fitted.band("Border").y, "{screen}");
            // creatures for hire lie in the frame, between the towns and the armies
            assert_eq!(fitted.hire.is_some(), screen.x >= 800. + HIRE_ROOM, "{screen}");
            for area in (0..ICONS).filter_map(|i| fitted.dwelling(i)) {
                assert!(area.y > panel.y && area.bottom() < panel.bottom(), "{screen}");
                assert!(area.x > fitted.place("Town_list").unwrap().right() - 1., "{screen}");
                assert!(area.right() < fitted.place("Army_Display").unwrap().x, "{screen}");
            }
        }
        let texts = Texts::load(&res).unwrap();
        assert!(texts.fill("town_icon_label.misc", &[("growth", "7"), ("creatures", "x")]).contains('7'));
    }

    /// Needs the game: whatever the screen, the mouse can be put on every building that stands.
    #[test]
    fn every_building_can_be_pointed_at() {
        const STEP: usize = 4;
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        let windows = load_windows(&res).unwrap();
        for town_type in 0..6 {
            let all: Vec<usize> = towns::buildings(town_type).map(|b| b.number).chain([building::PRISON, building::GRAIL]).collect();
            // what is replaced by better buildings is never seen together with them
            let first: Vec<usize> = all.iter().copied().filter(|b| ![1, 2, 4, 5, 21, 22, 23, 24].contains(b)).collect();
            for built in [&first, &all] {
                let town = Town { built: BuildingSet::of(built), ..empty_town(town_type) };
                let mut view = TownView::default();
                view.look_at(&res, ObjectId(1), &town, 1, 0.);
                for screen in SCREENS {
                    let fitted = Fitted::new(&windows, screen).unwrap();
                    let (panel, mut found) = (fitted.band("Background"), HashSet::new());
                    for y in (0..panel.y as usize).step_by(STEP) {
                        for x in (0..screen.x as usize).step_by(STEP) {
                            found.extend(view.building_at(vec2(x as f32, y as f32), &fitted.picture));
                        }
                    }
                    let missing: Vec<usize> = seen_buildings(&town).into_iter().filter(|b| !found.contains(b)).collect();
                    assert!(missing.is_empty(), "town {town_type} at {screen}: {missing:?}");
                }
            }
        }
    }

    fn empty_town(town_type: usize) -> Town {
        Town {
            name: String::new(),
            town_type,
            built: BuildingSet::default(),
            forbidden: BuildingSet::default(),
            built_today: false,
            days_to_hero: 0,
            days_to_vortex: 0,
            population: Default::default(),
            guild: Vec::new(),
        }
    }
}
