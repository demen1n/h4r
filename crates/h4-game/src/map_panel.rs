//! The frame around the adventure map with everything in it: the minimap, the buttons, the
//! purse, the lists of armies and towns, the army that is selected and the date. The pictures
//! are the game's own, at the places the game stores with them (`decomp/map_window.md`).
//!
//! The game has three such frames, for screens of 800x600, 1024x768 and 1280x1024. Ours can
//! have any size, so we take the largest one that fits and make up for the rest: the plain
//! parts of the borders are repeated, the panel stays at the right edge, and a higher one has
//! room for more armies and towns.
//!
//! The panel only tells what was clicked ([`PanelOrder`]); `main` does it.

use std::collections::HashMap;
use std::rc::Rc;

use h4_formats::archive::Resources;
use h4_rules::artifact_effects::{sum, Does};
use h4_rules::battle::rewards::hero_experience_value;
use h4_rules::creatures::CreatureStats;
use h4_rules::hero_stats::{stats_of_hero, SKILLS};
use h4_rules::heroes::CLASSES;
use h4_rules::movement;
use h4_rules::obstacle_placement::terrain_class;
use h4_rules::skills::{primary_of, PRIMARY};
use h4_rules::towns::{self, building};
use h4_state::army::{Army, ArmyId, Hero, MapArmy, Skill, Slot, SLOTS};
use h4_state::map::{Content, MapObject, ObjectId};
use h4_state::town::Town;
use h4_state::{Color, GameState};
use h4_ui::{font_for_height, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::{draw_texture_ex, vec2, DrawTextureParams, Rect, Vec2, BLACK, WHITE};

use crate::hero_window::morale;
use crate::minimap::{place_of, Minimap};
use crate::portraits::{PortraitSize, Portraits};
use crate::skill_icons::SkillIcons;
use crate::texts::Texts;
use crate::windows::Scene;

/// From where to where, along one direction.
type Span = (f32, f32);

/// One of the game's frames.
struct Frame {
    /// The screen it is made for.
    size: Vec2,
    name: &'static str,
    /// A part of the upper and lower border without ornaments, and one of those at the sides.
    plain_x: Span,
    plain_y: Span,
    /// The last row of the lists in the panel, as high as [`RING_STEP`]. It ends where the
    /// panel is cut if it has to be higher.
    row: Span,
    /// Parchment without anything on it, for what is left when no more rows fit.
    parchment: Span,
}

/// The largest first.
static FRAMES: [Frame; 3] = [
    Frame {
        size: vec2(1280., 1024.),
        name: "adventure.1280",
        plain_x: (330., 870.),
        plain_y: (320., 700.),
        row: (489., 566.),
        parchment: (976., 1004.),
    },
    Frame {
        size: vec2(1024., 768.),
        name: "adventure.1024",
        plain_x: (330., 620.),
        plain_y: (320., 455.),
        row: (498., 575.),
        parchment: (722., 752.),
    },
    Frame {
        size: vec2(800., 600.),
        name: "adventure.0800",
        // the left end, so that the purse at the bottom stays by the panel
        plain_x: (24., 84.),
        plain_y: (40., 180.),
        row: (337., 414.),
        parchment: (560., 588.),
    },
];

/// How far the dragons of the borders reach into the picture of the panel.
const EDGE: f32 = 27.;

/// From one army in the list to the next (`140020`) and from one town to the next (`4a3b50`).
const RING_STEP: f32 = 77.;
const TOWN_STEP: f32 = 72.;
/// Rows the lists of all three frames are made for.
const PAINTED_ROWS: usize = 3;

/// The borders around the map, from the lowest to the topmost, without the panel (`acd70`).
const BORDERS: [&str; 7] = ["top", "top_border", "left", "left_border", "right_border", "bottom", "bottom_border"];

/// Materials by their index in the purse.
const MATERIALS: [&str; 7] = ["gold", "wood", "ore", "crystal", "sulfur", "mercury", "gems"];

/// Movement and strength that fill the two bars of an army in the list (`141780`).
const FULL_MOVEMENT: f32 = 1500.;
const LEAST_STRENGTH: f32 = 100.;
const FULL_STRENGTH: f32 = 18000.;

/// Names of the towns' pictures, by town type.
const ALIGNMENTS: [&str; 6] = ["life", "order", "death", "chaos", "nature", "might"];
/// The grounds behind the towns in these pictures, by [`terrain_class`].
const GROUNDS: [&str; 9] = ["water", "grass", "rough", "swamp", "volcanic", "snow", "sand", "dirt", "subterranean"];

/// The bars over the picture of a town: the buildings they count, by their numbers, and how
/// many of them make a full bar at most (`4b9a0`, lists at VA `0x976628`).
const TOWN_BARS: [(&str, &[usize], usize); 3] = [
    ("misc", &[0, 1, 2, 7, 8, 9, 10, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42], 100),
    ("magic", &[20, 21, 22, 23, 24, 25, 26], 100),
    ("creatures", &[12, 13, 14, 15, 16, 17, 18, 19, 37], 6),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PanelOrder {
    /// Show this point of the map, in parts of the minimap's side.
    LookAt(Vec2),
    /// A click on an army or a town of the list, and a second one on the same.
    SelectArmy(ArmyId),
    OpenArmy(ArmyId),
    ShowTown(ObjectId),
    OpenTown(ObjectId),
    OpenHero { army: ArmyId, slot: usize },
    OtherLevel,
    Spells,
    SendOn,
    EndTurn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PanelButton {
    System,
    Game,
    Level,
    Spells,
    MoveArmy,
    Marketplace,
    Overview,
    EndTurn,
}

const BUTTONS: [PanelButton; 8] = [
    PanelButton::System,
    PanelButton::Game,
    PanelButton::Level,
    PanelButton::Spells,
    PanelButton::MoveArmy,
    PanelButton::Marketplace,
    PanelButton::Overview,
    PanelButton::EndTurn,
];

impl PanelButton {
    /// Its place, its pictures and its row in the table of hints.
    fn names(self, underground: bool) -> (&'static str, &'static str, &'static str) {
        match self {
            PanelButton::System => ("system_menu_button", "system_menu", "system_menu"),
            PanelButton::Game => ("game_menu_button", "game_menu", "game_menu"),
            // the button shows where it leads
            PanelButton::Level if underground => ("surface_button", "surface", "surface"),
            PanelButton::Level => ("underground_button", "underground", "underground"),
            PanelButton::Spells => ("spell_button", "spell", "cast_spell"),
            PanelButton::MoveArmy => ("move_army_button", "move_army", "move_army"),
            PanelButton::Marketplace => ("marketplace_button", "marketplace", "marketplace"),
            PanelButton::Overview => ("overview_button", "overview", "kingdom_overview"),
            PanelButton::EndTurn => ("end_turn", "end_turn", "end_turn"),
        }
    }

    /// `None`: what it is for doesn't exist here yet.
    fn order(self) -> Option<PanelOrder> {
        match self {
            PanelButton::Level => Some(PanelOrder::OtherLevel),
            PanelButton::Spells => Some(PanelOrder::Spells),
            PanelButton::MoveArmy => Some(PanelOrder::SendOn),
            PanelButton::EndTurn => Some(PanelOrder::EndTurn),
            PanelButton::System | PanelButton::Game | PanelButton::Marketplace | PanelButton::Overview => None,
        }
    }
}

/// What the panel shows, in this frame.
pub struct PanelView {
    /// Whose armies, towns and purse; `None`: nobody's may be shown now.
    pub person: Option<Color>,
    pub selected: Option<ArmyId>,
    pub level: u8,
    /// The part of the map on screen, in parts of the minimap's side.
    pub on_screen: Rect,
    /// It is the time for a person's orders.
    pub can_order: bool,
}

pub struct MapPanel {
    frames: Vec<Rc<Layers>>,
    /// By the name of the pictures.
    buttons: Vec<(&'static str, Button)>,
    looks: [ButtonLook; BUTTONS.len()],
    /// The row of hints for what the mouse is on.
    pointed: Option<&'static str>,
    army_ring: Layers,
    rings: Layers,
    town: Layers,
    town_bars: Layers,
    /// Pictures of towns by alignment, loaded when first needed. `None`: can't be loaded.
    town_pictures: HashMap<usize, Option<Layers>>,
    scroll: Layers,
    day_scroll: Layers,
    fortune: Layers,
    skills: SkillIcons,
    portraits: Portraits,
    texts: Texts,
    fonts: HashMap<&'static str, TextFont>,
    /// The first army and the first town on screen.
    first: [usize; 2],
    /// The town that was clicked last.
    town_shown: Option<ObjectId>,
    /// The member of an army that was clicked last.
    member: Option<(ArmyId, usize)>,
    /// The army that was selected in the last frame.
    selected: Option<ArmyId>,
    /// The purse of the smallest frame is open.
    purse_open: bool,
}

impl MapPanel {
    pub fn load(res: &Resources) -> Result<MapPanel, String> {
        let mut buttons = Vec::new();
        for (button, underground) in BUTTONS.iter().flat_map(|b| [(b, false), (b, true)]) {
            let (_, picture, _) = button.names(underground);
            if !buttons.iter().any(|(known, _)| *known == picture) {
                buttons.push((picture, Button::load(res, picture)?));
            }
        }
        // all sizes the places of the frames ask for
        let mut fonts = HashMap::new();
        for name in (8..=20).map(font_for_height) {
            if !fonts.contains_key(name) {
                fonts.insert(name, TextFont::load(res, name)?);
            }
        }
        Ok(MapPanel {
            frames: FRAMES.iter().map(|frame| Layers::load(res, frame.name).map(Rc::new)).collect::<Result<_, _>>()?,
            buttons,
            looks: [ButtonLook::default(); BUTTONS.len()],
            pointed: None,
            army_ring: Layers::load(res, "control.army_rings")?,
            rings: Layers::load(res, "creature_rings")?,
            town: Layers::load(res, "town.small_list")?,
            town_bars: Layers::load(res, "town.graph")?,
            town_pictures: HashMap::new(),
            scroll: Layers::load(res, "control.vertical_scroll")?,
            day_scroll: Layers::load(res, "adventure.day_scroll")?,
            fortune: Layers::load(res, "icons.morale.34")?,
            skills: SkillIcons::default(),
            portraits: Portraits::default(),
            texts: Texts::load(res)?,
            fonts,
            first: [0; 2],
            town_shown: None,
            member: None,
            selected: None,
            purse_open: false,
        })
    }

    /// The part of the screen with the map. The ornaments of the borders reach into it a little.
    pub fn map_area(&self, screen: &Screen) -> Rect {
        Fitted::new(&self.frames, screen.size).map_area()
    }

    /// Give the panel its turn with the mouse: what was clicked. `wheel` scrolls the lists.
    pub fn input(&mut self, ui: &mut Ui, state: &GameState, view: &PanelView, wheel: f32) -> Option<PanelOrder> {
        let fitted = Fitted::new(&self.frames, ui.screen.size);
        let mut order = None;
        self.pointed = None;
        for (i, button) in BUTTONS.into_iter().enumerate() {
            let (place, picture, hint) = button.names(view.level > 0);
            let pictures = self.buttons.iter().find(|(known, _)| *known == picture);
            let (Some(place), Some((_, pictures))) = (fitted.place(place), pictures) else { continue };
            let area = pictures.area(place.point());
            let enabled = view.can_order
                && match button {
                    PanelButton::Level => state.map.levels > 1,
                    PanelButton::Spells | PanelButton::MoveArmy => view.selected.is_some(),
                    _ => button.order().is_some(),
                };
            let hovered = ui.pointer_is_free() && area.contains(ui.pointer());
            let (look, clicked) = ui.button(("map_button", i), area, enabled);
            self.looks[i] = look;
            if hovered {
                self.pointed = Some(hint);
            }
            if clicked {
                order = button.order();
            }
        }
        if let Some(area) = fitted.place("mini_map") {
            let response = ui.clickable("mini_map", area);
            if response.hovered {
                self.pointed = Some("mini_map");
            }
            // the map follows the mouse while the button is held (`3a29c0`)
            if response.held && view.person.is_some() {
                let point = (ui.pointer() - area.point()) / area.size();
                order = Some(PanelOrder::LookAt(point.clamp(Vec2::ZERO, Vec2::ONE)));
            }
        }
        // in the smallest frame a click on the gold shows the rest (`af2a0`, `af2d0`)
        if let Some(gold) = fitted.place("gold_background") {
            if ui.clickable("gold", gold).clicked {
                self.purse_open = !self.purse_open;
            }
            if let Some(purse) = fitted.place("resources_background").filter(|_| self.purse_open) {
                if ui.clickable("purse", purse).clicked {
                    self.purse_open = false;
                }
            }
        }
        if self.selected != view.selected {
            // also by a key or a click on the map: the town is no longer what one looks at
            self.selected = view.selected;
            self.member = None;
            self.town_shown = None;
            // also one that was out of sight in the list
            let armies = view.person.map_or(Vec::new(), |person| armies_of(state, person));
            if let Some(index) = armies.iter().position(|&id| Some(id) == view.selected) {
                self.first[0] = scrolled_to(self.first[0], index, fitted.rows(LISTS[0]));
            }
        }
        if let Some(person) = view.person {
            order = self.lists_input(&fitted, ui, state, person, view, wheel).or(order);
        }
        if let (Some(at), Some(army)) = (fitted.place("army"), view.selected.and_then(|id| state.army(id))) {
            let shown = self.member_shown(army);
            for slot in 0..SLOTS {
                let Some(ring) = Ring::of(&self.rings, slot) else { continue };
                let Some(member) = &army.army.slots[slot] else { continue };
                if ui.clickable(("member", slot), ring.portrait.offset(at.point())).clicked {
                    self.member = Some((army.id, slot));
                    if shown == Some(slot) && view.can_order && matches!(member, Slot::Hero(_)) {
                        order = Some(PanelOrder::OpenHero { army: army.id, slot });
                    }
                }
            }
        }
        for area in fitted.covered() {
            ui.cover(area);
        }
        order
    }

    /// Clicks on armies and towns, and on the scroll bars beside them.
    fn lists_input(&mut self, fitted: &Fitted, ui: &mut Ui, state: &GameState, person: Color, view: &PanelView, wheel: f32) -> Option<PanelOrder> {
        let mut order = None;
        let (armies, towns) = (armies_of(state, person), towns_of(state, person));
        let pointer = ui.pointer();
        for (list, (length, bar)) in [(armies.len(), "army_scrollbar"), (towns.len(), "town_scrollbar")].into_iter().enumerate() {
            let rows = fitted.rows(LISTS[list]);
            let first = &mut self.first[list];
            if let Some(bar) = fitted.scrollbar(bar).filter(|_| length > rows) {
                let (up, down) = ends_of_scrollbar(bar);
                if ui.clickable(("list_up", list), up).clicked {
                    *first = first.saturating_sub(1);
                }
                if ui.clickable(("list_down", list), down).clicked {
                    *first += 1;
                }
            }
            if wheel != 0. && fitted.list_area(LISTS[list]).is_some_and(|area| area.contains(pointer)) {
                *first = if wheel > 0. { first.saturating_sub(1) } else { *first + 1 };
            }
            // also when the list has become shorter
            *first = (*first).min(length.saturating_sub(rows));
        }
        for (row, &id) in armies.iter().skip(self.first[0]).take(fitted.rows(LISTS[0])).enumerate() {
            let Some(area) = fitted.row(LISTS[0], row) else { continue };
            let response = ui.clickable(("list_army", row), area);
            if response.hovered {
                self.pointed = Some("army_list");
            }
            if response.clicked && view.can_order {
                order = Some(self.click_army(id));
            }
        }
        for (row, &id) in towns.iter().skip(self.first[1]).take(fitted.rows(LISTS[1])).enumerate() {
            let Some(area) = fitted.row(LISTS[1], row) else { continue };
            let response = ui.clickable(("list_town", row), area);
            if response.hovered {
                self.pointed = Some("town_list");
            }
            if response.clicked && view.can_order {
                order = Some(self.click_town(id));
            }
        }
        order
    }

    /// A click on an army of the list. Scripts click, too.
    pub fn click_army(&mut self, id: ArmyId) -> PanelOrder {
        let again = self.selected == Some(id) && self.town_shown.is_none();
        self.town_shown = None;
        if again { PanelOrder::OpenArmy(id) } else { PanelOrder::SelectArmy(id) }
    }

    pub fn click_town(&mut self, id: ObjectId) -> PanelOrder {
        let again = self.town_shown.replace(id) == Some(id);
        if again { PanelOrder::OpenTown(id) } else { PanelOrder::ShowTown(id) }
    }

    /// Nothing in the panel reacts now: a window is open over it.
    pub fn rest(&mut self) {
        self.looks = [ButtonLook::default(); BUTTONS.len()];
        self.pointed = None;
    }

    /// What the thing under the mouse is for, in the game's words.
    pub fn hint(&self) -> Option<String> {
        let help = self.texts.help("adventure_map", self.pointed?)?;
        Some(format!("{}: {}", help.name, help.text))
    }

    /// The member of the army the player has chosen, otherwise its first hero or the first one.
    fn member_shown(&self, army: &MapArmy) -> Option<usize> {
        let slots = &army.army.slots;
        let chosen = self.member.filter(|&(of, slot)| of == army.id && slots[slot].is_some()).map(|(_, slot)| slot);
        let hero = || slots.iter().position(|s| matches!(s, Some(Slot::Hero(_))));
        chosen.or_else(hero).or_else(|| slots.iter().position(Option::is_some))
    }

    pub fn draw(&mut self, screen: &Screen, scene: &Scene, view: &PanelView, minimap: &mut Minimap) {
        let fitted = Fitted::new(&self.frames, screen.size);
        for name in BORDERS {
            fitted.draw_border(screen, name);
        }
        fitted.draw_panel(screen);
        for (button, look) in BUTTONS.into_iter().zip(self.looks) {
            let (place, picture, _) = button.names(view.level > 0);
            let pictures = self.buttons.iter().find(|(known, _)| *known == picture);
            let (Some(place), Some((_, pictures))) = (fitted.place(place), pictures) else { continue };
            let look = match look {
                _ if button.order().is_none() => ButtonLook::Disabled,
                // the hourglass has no picture of its own for this
                ButtonLook::Pressed if button == PanelButton::EndTurn => ButtonLook::Highlighted,
                look => look,
            };
            pictures.draw(screen, place.point(), look);
        }
        if let Some(area) = fitted.place("mini_map") {
            draw_minimap(screen, area, view, minimap);
        }

        let person = view.person.and_then(|color| scene.state.player(color));
        self.draw_purse(screen, &fitted, person.map(|p| &p.resources));
        for (row, area) in fitted.all_rows(LISTS[0]).enumerate() {
            let army = view.person.and_then(|color| armies_of(scene.state, color).get(self.first[0] + row).copied());
            self.draw_army(screen, scene, area.point(), army.and_then(|id| scene.state.army(id)), view);
        }
        for (row, area) in fitted.all_rows(LISTS[1]).enumerate() {
            let town = view.person.and_then(|color| towns_of(scene.state, color).get(self.first[1] + row).copied());
            self.draw_town(screen, scene, area.point(), town.and_then(|id| scene.state.object(id)), minimap);
        }
        if let Some(person) = view.person {
            let lengths = [armies_of(scene.state, person).len(), towns_of(scene.state, person).len()];
            for (list, (length, bar)) in lengths.into_iter().zip(["army_scrollbar", "town_scrollbar"]).enumerate() {
                let rows = fitted.rows(LISTS[list]);
                if let Some(bar) = fitted.scrollbar(bar).filter(|_| length > rows) {
                    self.draw_scrollbar(screen, bar, self.first[list] as f32 / (length - rows) as f32);
                }
            }
        }
        self.draw_selected(screen, scene, &fitted, view);
        if let Some(at) = fitted.place("day_scroll") {
            self.day_scroll.draw(screen, "background", at.point());
            if let Some(place) = self.day_scroll.place("text").map(|p| p.offset(at.point())) {
                let day = (scene.state.day - 1) % 7 + 1;
                let (day, week, month) = (day.to_string(), scene.state.week().to_string(), scene.state.month().to_string());
                let text = self.texts.fill("date.adventure_frame", &[("day", &day), ("week", &week), ("month", &month)]);
                // two lines go into this place
                self.font(place.h / 2.).draw_centered(screen, &text, place, Ink::PLAIN);
            }
        }
    }

    /// The font for a text as high as its place.
    fn font(&self, height: f32) -> &TextFont {
        self.fonts.get(font_for_height(height.clamp(8., 20.) as u32)).expect("all fonts of these sizes are loaded")
    }

    /// One line in the middle of its place, smaller if it would be too wide.
    fn write(&self, screen: &Screen, fitted: &Fitted, place: &str, text: &str) {
        if let Some(place) = fitted.place(place) {
            self.fitting_font(text, place).draw_centered(screen, text, place, Ink::PLAIN);
        }
    }

    /// The same from the left edge, for the names.
    fn write_left(&self, screen: &Screen, fitted: &Fitted, place: &str, text: &str) {
        if let Some(place) = fitted.place(place) {
            self.fitting_font(text, place).draw(screen, text, place.point(), Ink::PLAIN);
        }
    }

    fn fitting_font(&self, text: &str, place: Rect) -> &TextFont {
        let heights = (8..=place.h as u32).rev();
        let fonts = heights.map(|height| self.font(height as f32));
        fonts.into_iter().find(|font| font.width(text) + 4. <= place.w).unwrap_or_else(|| self.font(0.))
    }

    fn draw_purse(&self, screen: &Screen, fitted: &Fitted, purse: Option<&h4_state::Resources>) {
        let small = fitted.place("gold_background").is_some();
        fitted.draw(screen, "gold_background");
        if self.purse_open {
            fitted.draw(screen, "resources_background");
        }
        for (i, material) in MATERIALS.iter().enumerate() {
            if small && i > 0 && !self.purse_open {
                break;
            }
            fitted.draw(screen, material);
            if let Some(purse) = purse {
                self.write(screen, fitted, &format!("{material}_number"), &with_thousands(purse[i]));
            }
        }
    }

    /// One ring of the list of armies, perhaps empty.
    fn draw_army(&mut self, screen: &Screen, scene: &Scene, at: Vec2, army: Option<&MapArmy>, view: &PanelView) {
        self.army_ring.draw(screen, "empty_background", at);
        let chosen = army.is_some_and(|a| view.selected == Some(a.id)) && self.town_shown.is_none();
        if let (Some(army), Some(place)) = (army, self.army_ring.place("portrait")) {
            let middle = at + place.center();
            let slots = &army.army.slots;
            let leader = slots.iter().flatten().find(|m| matches!(m, Slot::Hero(_))).or(slots.iter().flatten().next());
            self.draw_member(screen, scene, leader, middle);
        }
        self.army_ring.draw(screen, if chosen { "army_frame_highlight" } else { "army_frame" }, at);
        let Some(army) = army else { return };
        let creatures = &scene.tables.creatures;
        let bars = [
            ("move_bar", movement_bar(movement::movement_left(army, creatures))),
            ("mana_bar", strength_bar(army_value(&army.army, creatures))),
        ];
        for (bar, full) in bars {
            let Some(place) = self.army_ring.place(bar) else { continue };
            let height = (place.h * full).floor();
            let part = Rect::new(0., place.h - height, place.w, height);
            if height > 0. {
                self.army_ring.draw_part(screen, bar, part, at + place.point() + vec2(0., place.h - height));
            }
        }
    }

    /// One frame of the list of towns, perhaps empty.
    fn draw_town(&mut self, screen: &Screen, scene: &Scene, at: Vec2, object: Option<&MapObject>, minimap: &mut Minimap) {
        let town = object.and_then(|o| if let Content::Town(town) = &o.content { Some((o, town)) } else { None });
        let Some((object, town)) = town else {
            self.town.draw(screen, "frame", at);
            return;
        };
        if let Some(place) = self.town.place("town").map(|p| p.offset(at)) {
            self.draw_town_picture(screen, scene, place, object, town);
        }
        if let Some(place) = self.town.place("map").map(|p| p.offset(at)) {
            if let Some(texture) = minimap.picture(object.at.level, place.h as u16) {
                let to = screen.to_window(place);
                let params = DrawTextureParams { dest_size: Some(to.size()), ..Default::default() };
                draw_texture_ex(texture, to.x, to.y, WHITE, params);
            }
            // in the middle of the town
            if let Some(marker) = self.town.place("marker") {
                let corner = place_of(object.at, &scene.state.map);
                let far = h4_state::Pos { row: object.at.row + object.size.0 - 1, col: object.at.col + object.size.1 - 1, ..object.at };
                let middle = (corner + place_of(far, &scene.state.map)) / 2. * place.size();
                let to = (middle - marker.size() / 2.).clamp(Vec2::ZERO, place.size() - marker.size());
                let part = Rect::new(0., 0., marker.w, marker.h);
                self.town.draw_part(screen, "marker", part, place.point() + to);
            }
        }
        self.town.draw(screen, if self.town_shown == Some(object.id) { "highlighted" } else { "frame" }, at);
        if town.built_today {
            self.town.draw(screen, "built", at);
        }
    }

    /// The land a town stands on, its walls, and the bars that tell how much of it is built.
    /// The pictures are wider than the place for them: their right end is left out.
    fn draw_town_picture(&mut self, screen: &Screen, scene: &Scene, area: Rect, object: &MapObject, town: &Town) {
        let pictures = self.town_pictures.entry(town.town_type).or_insert_with_key(|&kind| {
            let name = ALIGNMENTS.get(kind)?;
            Layers::load(scene.res, &format!("town.{name}.tiny")).map_err(|e| log::error!("{e}")).ok()
        });
        let Some(pictures) = pictures else { return };
        let door = object.doors.first().map_or(object.at, |d| d.inside);
        let ground = scene.state.map.tile(door).map_or(1, |t| terrain_class(t.terrain));
        draw_within(screen, pictures, GROUNDS[ground], area);
        let walls = [(building::CASTLE, "castle"), (building::CITADEL, "citadel"), (building::FORT, "fort")];
        let walls = walls.iter().find(|&&(b, _)| town.built.contains(b)).map_or("village", |&(_, name)| name);
        draw_within(screen, pictures, walls, area);
        for (bar, buildings, most) in TOWN_BARS {
            let (Some(place), Some(picture)) = (pictures.place(bar), self.town_bars.place(bar)) else { continue };
            let width = town_bar(town, buildings, most, place.w as i32) as f32;
            if width > 0. {
                let part = Rect::new(0., 0., width.min(picture.w).min(area.w - place.x), picture.h);
                let to = area.point() + place.point();
                self.town_bars.draw_part(screen, &format!("{bar} shadow"), part, to + Vec2::ONE);
                self.town_bars.draw_part(screen, bar, part, to);
            }
        }
    }

    /// The arrows and the thumb; `at`: 0 at the top, 1 at the bottom.
    fn draw_scrollbar(&self, screen: &Screen, bar: Rect, at: f32) {
        let (up, down) = ends_of_scrollbar(bar);
        let mut y = up.y + up.h;
        while let Some(middle) = self.scroll.place("background").filter(|_| y < down.y) {
            let height = middle.h.min(down.y - y);
            self.scroll.draw_part(screen, "background", Rect::new(0., 0., middle.w, height), vec2(bar.x, y));
            y += height;
        }
        self.scroll.draw_part(screen, "up_released", Rect::new(0., 0., up.w, up.h), up.point());
        self.scroll.draw_part(screen, "down_released", Rect::new(0., 0., down.w, down.h), down.point());
        if let Some(thumb) = self.scroll.place("thumb") {
            let way = (down.y - up.y - up.h - thumb.h).max(0.);
            let to = vec2(bar.x + thumb.x, up.y + up.h + way * at);
            self.scroll.draw_part(screen, "thumb", Rect::new(0., 0., thumb.w, thumb.h), to);
        }
    }

    fn draw_member(&mut self, screen: &Screen, scene: &Scene, member: Option<&Slot>, middle: Vec2) {
        match member {
            Some(Slot::Hero(hero)) => self.portraits.draw_hero(scene.res, screen, hero, PortraitSize::Small, middle),
            Some(Slot::Creatures(s)) => self.portraits.draw_creature(scene.res, screen, s.creature, PortraitSize::Small, middle),
            None => {}
        }
    }

    /// The selected army in its seven rings, and what the largest frame tells about one member.
    fn draw_selected(&mut self, screen: &Screen, scene: &Scene, fitted: &Fitted, view: &PanelView) {
        let army = view.person.and(view.selected).and_then(|id| scene.state.army(id));
        let shown = army.and_then(|a| self.member_shown(a));
        let Some(at) = fitted.place("army").map(|p| p.point()) else { return };
        for slot in 0..SLOTS {
            let Some(ring) = Ring::of(&self.rings, slot) else { continue };
            let member = army.and_then(|a| a.army.slots[slot].as_ref());
            if member.is_some() {
                let middle = at + ring.portrait.center();
                self.draw_member(screen, scene, member, middle);
            }
            let look = if member.is_some() && shown == Some(slot) { "_highlight" } else { "" };
            self.rings.draw(screen, &format!("{}{look}", ring.name), at + ring.at);
        }
        // the plates lie over the next row of rings
        for (slot, member) in army.into_iter().flat_map(|a| a.army.slots.iter().enumerate()) {
            let (Some(ring), Some(member)) = (Ring::of(&self.rings, slot), member) else { continue };
            self.rings.draw(screen, "inset", at + ring.at);
            match member {
                Slot::Creatures(s) => {
                    if let Some(place) = self.rings.place("inset_text").map(|p| p.offset(at + ring.at)) {
                        self.font(place.h).draw_centered(screen, &s.count.to_string(), place, Ink::PLAIN);
                    }
                }
                Slot::Hero(hero) => {
                    let Ok(stats) = stats_of_hero(hero) else { continue };
                    let health = if hero.dead { 0 } else { stats.hit_points - hero.wounds };
                    for (bar, now, most) in [("health_bar", health, stats.hit_points), ("mana_bar", hero.spell_points, stats.spell_points)] {
                        self.rings.draw(screen, &format!("{bar}_border"), at + ring.at);
                        let Some(place) = self.rings.place(bar) else { continue };
                        let width = (place.w * now as f32 / most.max(1) as f32).clamp(0., place.w).floor();
                        if width > 0. {
                            self.rings.draw_part(screen, bar, Rect::new(0., 0., width, place.h), at + ring.at + place.point());
                        }
                    }
                }
            }
        }
        fitted.draw(screen, "creature icon holders");
        if let Some((army, slot)) = army.zip(shown) {
            self.draw_numbers(screen, scene, fitted, army, slot);
        }
    }

    /// The scroll with the numbers of one member and its skills. Only the largest frame has it.
    fn draw_numbers(&mut self, screen: &Screen, scene: &Scene, fitted: &Fitted, army: &MapArmy, slot: usize) {
        if fitted.place("creature_name").is_none() {
            return;
        }
        for icon in ["health_icon", "damage_icon", "move_icon", "mana_icon"] {
            fitted.draw(screen, icon);
        }
        let creatures = &scene.tables.creatures;
        let (left, most) = movement::member_movement(army, slot, creatures);
        self.write(screen, fitted, "creature_move", &format!("{} / {}", left / 100, most / 100));
        match &army.army.slots[slot] {
            Some(Slot::Hero(hero)) => {
                let class = self.texts.get(CLASSES.get(hero.current_class()).map_or("hero", |c| c.keyword));
                // only our own test hero has no name
                self.write_left(screen, fitted, "creature_name", if hero.name.is_empty() { class } else { &hero.name });
                let level = [("class_name", class), ("level", &hero.level.to_string())];
                self.write_left(screen, fitted, "hero_class", &self.texts.fill("hero_level.dialog", &level));
                if let Ok(stats) = stats_of_hero(hero) {
                    let health = if hero.dead { 0 } else { stats.hit_points - hero.wounds };
                    self.write(screen, fitted, "creature_health", &health.to_string());
                    self.write(screen, fitted, "creature_damage", &format!("{}-{}", stats.damage_low, stats.damage_high));
                    self.write(screen, fitted, "creature_mana", &format!("{} / {}", hero.spell_points, stats.spell_points));
                }
                let luck = sum(hero, |does| if let Does::Luck(n) = does { Some(n) } else { None }).clamp(-10, 10);
                for (place, value, name) in [("luck", luck, "Luck"), ("morale", morale(hero, &army.army, scene.tables), "Morale")] {
                    if let Some(place) = fitted.place(place) {
                        self.fortune.draw(screen, &format!("{value} {name}"), place.point());
                    }
                }
                for (i, skill) in skills_in_order(hero).into_iter().take(8).enumerate() {
                    if let Some(place) = fitted.place(&format!("creature_skill_{}", i + 1)) {
                        self.skills.draw(scene.res, screen, skill, 52, place.point());
                    }
                }
            }
            Some(Slot::Creatures(s)) => {
                let Some(stats) = creatures.get(s.creature) else { return };
                self.write_left(screen, fitted, "creature_name", &stats.name);
                self.write(screen, fitted, "creature_health", &stats.hit_points.to_string());
                self.write(screen, fitted, "creature_damage", &format!("{}-{}", stats.damage_low, stats.damage_high));
                self.write(screen, fitted, "creature_mana", &stats.spell_points.to_string());
            }
            None => {}
        }
    }
}

/// A list of the panel: its place, the size of a row and the distance to the next one.
#[derive(Debug, Clone, Copy)]
struct List {
    place: &'static str,
    row: Vec2,
    step: f32,
}

/// The armies and the towns.
const LISTS: [List; 2] = [
    List { place: "hero_list", row: vec2(89., 81.), step: RING_STEP },
    List { place: "town_list", row: vec2(138., 70.), step: TOWN_STEP },
];

/// One of the frames, made as large as the screen.
struct Fitted {
    frame: &'static Frame,
    /// Shared with the panel, which changes while this is used.
    layers: Rc<Layers>,
    screen: Vec2,
    /// How much wider and higher the screen is.
    gap: Vec2,
}

/// A piece of a picture, along one direction: where it begins in the window the picture was
/// made for, how long it is, and where it goes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    from: f32,
    length: f32,
    to: f32,
}

/// Make a window longer: everything behind `cut` moves by `gap`, and the gap is filled with
/// repeated strips of the picture, each for its part of the gap. These are the pieces of a
/// picture that lies at `span`.
fn pieces(span: Span, cut: f32, gap: f32, fill: &[(Span, f32)]) -> Vec<Piece> {
    let (from, to) = span;
    if to <= cut {
        return vec![Piece { from, length: to - from, to: from }];
    }
    if from >= cut {
        return vec![Piece { from, length: to - from, to: from + gap }];
    }
    let mut pieces = vec![Piece { from, length: cut - from, to: from }];
    let mut at = cut;
    for &((start, end), length) in fill {
        let stop = at + length;
        while at < stop {
            let length = (end - start).min(stop - at);
            pieces.push(Piece { from: start, length, to: at });
            at += length;
        }
    }
    pieces.push(Piece { from: cut, length: to - cut, to: cut + gap });
    pieces
}

impl Fitted {
    fn new(layers: &[Rc<Layers>], screen: Vec2) -> Fitted {
        let fits = FRAMES.iter().position(|f| f.size.x <= screen.x && f.size.y <= screen.y);
        // a tiny screen gets the smallest one, whatever is cut off
        let index = fits.unwrap_or(FRAMES.len() - 1);
        let frame = &FRAMES[index];
        // rather a little under the edge of the screen than a slit there
        let gap = (screen - frame.size).ceil();
        Fitted { frame, layers: layers[index].clone(), screen, gap: vec2(gap.x, gap.y.max(0.)) }
    }

    /// More rows in the lists than the frame was made for.
    fn more_rows(&self) -> f32 {
        (self.gap.y / RING_STEP).floor()
    }

    /// The place of something in the panel.
    fn place(&self, name: &str) -> Option<Rect> {
        let place = self.layers.place(name)?;
        Some(place.offset(self.moved(place)))
    }

    /// How far what lies at `place` moves.
    fn moved(&self, place: Rect) -> Vec2 {
        let right = if place.x >= self.frame.plain_x.1 { self.gap.x } else { 0. };
        let down = if place.y >= self.frame.row.1 { self.gap.y } else { 0. };
        vec2(right, down)
    }

    fn map_area(&self) -> Rect {
        let edge = |name: &str| self.layers.place(name).unwrap_or_default();
        let (left, top) = (edge("left").right(), edge("top").bottom());
        let (right, bottom) = (edge("right").x + self.gap.x, edge("bottom").y + self.gap.y);
        Rect::new(left, top, right - left, bottom - top)
    }

    /// Everything that isn't the map.
    fn covered(&self) -> [Rect; 4] {
        let map = self.map_area();
        let (w, h) = (self.screen.x, self.screen.y);
        [
            Rect::new(map.right(), 0., w - map.right(), h),
            Rect::new(0., 0., map.x, h),
            Rect::new(0., 0., w, map.y),
            Rect::new(0., map.bottom(), w, h - map.bottom()),
        ]
    }

    /// Draw one of the pictures of the panel at its place.
    fn draw(&self, screen: &Screen, name: &str) {
        if let Some(place) = self.layers.place(name) {
            self.layers.draw(screen, name, self.moved(place));
        }
    }

    fn draw_border(&self, screen: &Screen, name: &str) {
        let Some(place) = self.layers.place(name) else { return };
        let (plain_x, plain_y) = (self.frame.plain_x, self.frame.plain_y);
        let columns = pieces((place.x, place.right()), plain_x.1, self.gap.x, &[(plain_x, self.gap.x)]);
        let rows = pieces((place.y, place.bottom()), plain_y.1, self.gap.y, &[(plain_y, self.gap.y)]);
        self.draw_pieces(screen, name, place, &columns, &rows);
    }

    fn draw_panel(&self, screen: &Screen) {
        let Some(place) = self.layers.place("right") else { return };
        let columns = [Piece { from: place.x, length: place.w, to: place.x + self.gap.x }];
        let more = self.more_rows() * RING_STEP;
        let fill = [(self.frame.row, more), (self.frame.parchment, self.gap.y - more)];
        let rows = pieces((place.y, place.bottom()), self.frame.row.1, self.gap.y, &fill);
        self.draw_pieces(screen, "right", place, &columns, &rows);
        // the parchment has the wing of a dragon at its left edge: cover it with a plain edge
        let edge = [Piece { from: place.x, length: EDGE, to: place.x + self.gap.x }];
        let (from, parchment) = (self.frame.row.0, self.frame.parchment);
        let plain = |piece: &Piece| (piece.from == parchment.0).then_some(Piece { from, ..*piece });
        let rows: Vec<Piece> = rows.iter().filter_map(plain).collect();
        self.draw_pieces(screen, "right", place, &edge, &rows);
    }

    fn draw_pieces(&self, screen: &Screen, name: &str, place: Rect, columns: &[Piece], rows: &[Piece]) {
        for (row, column) in rows.iter().flat_map(|row| columns.iter().map(move |column| (row, column))) {
            let part = Rect::new(column.from - place.x, row.from - place.y, column.length, row.length);
            self.layers.draw_part(screen, name, part, vec2(column.to, row.to));
        }
    }

    /// The place of a list with the rows that were added.
    fn list_area(&self, list: List) -> Option<Rect> {
        let place = self.place(list.place)?;
        Some(Rect::new(place.x, place.y, list.row.x, place.h + self.more_rows() * RING_STEP))
    }

    /// How many rows of a list there is room for.
    fn rows(&self, list: List) -> usize {
        self.list_area(list).map_or(0, |area| rows_in(area.h, list))
    }

    fn row(&self, list: List, row: usize) -> Option<Rect> {
        let area = self.list_area(list)?;
        Some(Rect::new(area.x, area.y + row_offset(row, list), list.row.x, list.row.y))
    }

    fn all_rows(&self, list: List) -> impl Iterator<Item = Rect> + '_ {
        (0..self.rows(list)).filter_map(move |row| self.row(list, row))
    }

    fn scrollbar(&self, name: &str) -> Option<Rect> {
        let bar = self.place(name)?;
        Some(Rect { h: bar.h + self.more_rows() * RING_STEP, ..bar })
    }
}

/// How far down a row is. Those we add lie on the added strips of the picture, which are as
/// far from each other as the armies.
fn row_offset(row: usize, list: List) -> f32 {
    let painted = row.min(PAINTED_ROWS - 1);
    painted as f32 * list.step + (row - painted) as f32 * RING_STEP
}

/// Rows that fit wholly into a height (the loops of `140020` and `4a3b50`).
fn rows_in(height: f32, list: List) -> usize {
    (0..).take_while(|&row| row_offset(row, list) + list.row.y <= height).count()
}

/// The first row on screen after scrolling just enough to show the row `index`.
fn scrolled_to(first: usize, index: usize, rows: usize) -> usize {
    first.clamp((index + 1).saturating_sub(rows.max(1)), index)
}

/// The arrows at the ends of a scroll bar.
fn ends_of_scrollbar(bar: Rect) -> (Rect, Rect) {
    // the pictures are a little wider than the places
    let (width, up, down) = (39., 50., 56.);
    (Rect::new(bar.x, bar.y, width, up), Rect::new(bar.x, bar.bottom() - down, width, down))
}

/// A ring of the selected army: four above, three below (`243520`).
struct Ring {
    name: &'static str,
    /// Where the pictures of the ring go, from the place of the army.
    at: Vec2,
    portrait: Rect,
}

impl Ring {
    fn of(rings: &Layers, slot: usize) -> Option<Ring> {
        const NAMES: [&str; SLOTS] = ["top_left", "top", "top", "top_right", "bottom_left", "bottom", "bottom_right"];
        let name = NAMES[slot];
        let first = if slot < 4 { 0 } else { 4 };
        // the rings lie side by side, each in a picture as wide as it needs
        let x: f32 = NAMES[first..slot].iter().filter_map(|n| rings.place(n)).map(|r| r.w).sum();
        let y = if slot < 4 { 0. } else { rings.place(NAMES[0])?.h };
        let at = vec2(x, y) - rings.place(name)?.point();
        Some(Ring { name, at, portrait: rings.place("portrait")?.offset(at) })
    }
}

/// The minimap with the outline of what is on screen: white, with black around it (`3a0960`).
fn draw_minimap(screen: &Screen, area: Rect, view: &PanelView, minimap: &mut Minimap) {
    screen.fill(area, BLACK);
    // between two people nobody's map is shown
    if view.person.is_none() {
        return;
    }
    if let Some(texture) = minimap.picture(view.level, area.w as u16) {
        let to = screen.to_window(area);
        let params = DrawTextureParams { dest_size: Some(to.size()), ..Default::default() };
        draw_texture_ex(texture, to.x, to.y, WHITE, params);
    }
    for (by, color) in [(1., BLACK), (0., WHITE)] {
        for line in outline(view.on_screen, area, by) {
            screen.fill(line, color);
        }
    }
}

/// The four lines around `part` of an area, `by` units outside it, as far as they are within.
fn outline(part: Rect, area: Rect, by: f32) -> Vec<Rect> {
    let corner = (area.point() + part.point() * area.size()).floor() - Vec2::splat(by);
    let far = (area.point() + (part.point() + part.size()) * area.size()).floor() + Vec2::splat(by);
    let (w, h) = (far.x - corner.x, far.y - corner.y);
    let lines = [
        Rect::new(corner.x, corner.y, w, 1.),
        Rect::new(corner.x, far.y - 1., w, 1.),
        Rect::new(corner.x, corner.y, 1., h),
        Rect::new(far.x - 1., corner.y, 1., h),
    ];
    lines.into_iter().filter_map(|line| line.intersect(area)).filter(|line| line.w > 0. && line.h > 0.).collect()
}

/// Draw a picture at its place in an area, without what reaches beyond the right edge.
fn draw_within(screen: &Screen, layers: &Layers, name: &str, area: Rect) {
    if let Some(place) = layers.place(name) {
        let part = Rect::new(0., 0., place.w.min(area.w - place.x), place.h);
        layers.draw_part(screen, name, part, area.point() + place.point());
    }
}

/// The armies on the map of a player, without the garrisons.
fn armies_of(state: &GameState, color: Color) -> Vec<ArmyId> {
    state.armies.iter().filter(|a| a.owner == Some(color) && a.garrison_of.is_none()).map(|a| a.id).collect()
}

fn towns_of(state: &GameState, color: Color) -> Vec<ObjectId> {
    state.objects.iter().filter(|o| o.owner == Some(color) && matches!(o.content, Content::Town(_))).map(|o| o.id).collect()
}

/// How much of the left bar of an army is filled.
fn movement_bar(points: i32) -> f32 {
    (points as f32 / FULL_MOVEMENT).clamp(0., 1.)
}

/// The same for the right one: strength counts by its logarithm.
fn strength_bar(value: i64) -> f32 {
    let value = (value as f32).max(1.);
    ((value / LEAST_STRENGTH).ln() / (FULL_STRENGTH / LEAST_STRENGTH).ln()).clamp(0., 1.)
}

/// The experience an army is worth (`240d00`).
fn army_value(army: &Army, creatures: &[CreatureStats]) -> i64 {
    let member = |slot: &Slot| match slot {
        Slot::Creatures(s) => i64::from(s.count) * creatures.get(s.creature).map_or(0, |c| i64::from(c.experience)),
        Slot::Hero(hero) => hero_experience_value(hero.level),
    };
    army.slots.iter().flatten().map(member).sum()
}

/// How long a bar over the picture of a town is, in a place of `width` (`4b6f0`).
fn town_bar(town: &Town, buildings: &[usize], most: usize, width: i32) -> i32 {
    let known = |&&b: &&usize| towns::building(town.town_type, b).is_some();
    let possible = buildings.iter().filter(known).count().min(most);
    let built = buildings.iter().filter(known).filter(|&&b| town.built.contains(b)).count();
    if possible == 0 {
        return 0;
    }
    ((width - 1) * built as i32 / possible as i32).min(width - 1)
}

/// Every primary skill of a hero, followed by those that belong to it.
fn skills_in_order(hero: &Hero) -> Vec<Skill> {
    let mut skills: Vec<Skill> = hero.skills.iter().map(|(&skill, &mastery)| Skill { skill, mastery }).collect();
    skills.retain(|s| usize::from(s.skill) < SKILLS.len());
    skills.sort_by_key(|s| (primary_of(s.skill), s.skill >= PRIMARY, s.skill));
    skills
}

/// 15000 is written 15,000, as in the game.
fn with_thousands(n: i32) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    if n < 0 { format!("-{text}") } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::army::Stack;
    use h4_state::map::AdventureMap;
    use h4_state::town::BuildingSet;
    use h4_state::Pos;

    #[test]
    fn a_picture_stays_moves_or_grows_in_the_middle() {
        let fill = [((40., 60.), 50.)];
        let whole = |from: f32, length: f32, to: f32| vec![Piece { from, length, to }];
        assert_eq!(pieces((0., 30.), 60., 50., &fill), whole(0., 30., 0.));
        assert_eq!(pieces((70., 90.), 60., 50., &fill), whole(70., 20., 120.));
        let grown = pieces((10., 100.), 60., 50., &fill);
        // without a hole or an overlap, and as long as the picture and the gap together
        assert!(grown.windows(2).all(|p| p[0].to + p[0].length == p[1].to));
        assert_eq!(grown.iter().map(|p| p.length).sum::<f32>(), 90. + 50.);
        assert_eq!(grown[1..4].iter().map(|p| (p.from, p.length)).collect::<Vec<_>>(), [(40., 20.), (40., 20.), (40., 10.)]);
    }

    #[test]
    fn a_window_of_the_right_size_is_left_alone() {
        let fill = [((40., 60.), 0.)];
        let same = pieces((10., 100.), 60., 0., &fill);
        assert!(same.iter().all(|p| p.from == p.to));
    }

    #[test]
    fn three_rows_fit_as_in_the_game_and_more_into_a_higher_panel() {
        assert_eq!([rows_in(241., LISTS[0]), rows_in(231., LISTS[1])], [3, 3]);
        assert_eq!([rows_in(241. + RING_STEP, LISTS[0]), rows_in(200., LISTS[0])], [4, 2]);
    }

    #[test]
    fn a_list_scrolls_no_further_than_it_must() {
        assert_eq!([scrolled_to(0, 2, 3), scrolled_to(0, 5, 3), scrolled_to(4, 1, 3), scrolled_to(0, 0, 0)], [0, 3, 1, 0]);
    }

    #[test]
    fn the_strips_are_as_long_as_a_row() {
        assert!(FRAMES.iter().all(|f| f.row.1 - f.row.0 == RING_STEP));
    }

    #[test]
    fn the_outline_stays_within_the_minimap() {
        let area = Rect::new(100., 20., 148., 148.);
        let inside = outline(Rect::new(0.25, 0.25, 0.5, 0.5), area, 0.);
        assert_eq!(inside[0], Rect::new(137., 57., 74., 1.));
        assert_eq!(inside.len(), 4);
        // what is beyond the edge isn't drawn
        assert_eq!(outline(Rect::new(-0.5, -0.5, 1., 1.), area, 1.).len(), 2);
        assert!(outline(Rect::new(-1., -1., 3., 3.), area, 0.).is_empty());
    }

    #[test]
    fn bars_of_an_army() {
        assert_eq!([movement_bar(0), movement_bar(750), movement_bar(3000)], [0., 0.5, 1.]);
        assert_eq!([strength_bar(0), strength_bar(100), strength_bar(18000), strength_bar(1_000_000)], [0., 0., 1., 1.]);
        assert!((strength_bar(1342) - 0.5).abs() < 0.01);
    }

    #[test]
    fn bars_of_a_town_count_what_it_can_have() {
        let town = |built: &[usize]| Town {
            name: String::new(),
            town_type: 0,
            built: BuildingSet::of(built),
            forbidden: BuildingSet::default(),
            built_today: false,
            days_to_hero: 0,
            days_to_vortex: 0,
            population: Default::default(),
            guild: Vec::new(),
        };
        let guilds = TOWN_BARS[1];
        assert_eq!(town_bar(&town(&[]), guilds.1, guilds.2, 85), 0);
        // haven: five guilds and two libraries
        assert_eq!(town_bar(&town(&[20]), guilds.1, guilds.2, 85), 84 / 7);
        assert_eq!(town_bar(&town(guilds.1), guilds.1, guilds.2, 85), 84);
        // with all eight dwellings the bar is not longer than full
        let dwellings = TOWN_BARS[2];
        assert_eq!(town_bar(&town(&[12, 13, 14, 15, 16, 17, 18, 19]), dwellings.1, dwellings.2, 85), 84);
    }

    #[test]
    fn only_ones_own_armies_on_the_map_are_listed() {
        let mut state = GameState::new(AdventureMap::new(8, 2), Vec::new());
        let troops = || Army::of(&[Stack { creature: 0, count: 5 }]);
        let at = |level: u8, col: i32| Pos { level, row: 4, col };
        let mine = state.add_army(Some(1), at(0, 1), troops());
        state.add_army(Some(2), at(0, 2), troops());
        state.add_army(None, at(0, 3), troops());
        let below = state.add_army(Some(1), at(1, 4), troops());
        let guards = state.add_army(Some(1), at(0, 5), troops());
        if let Some(army) = state.army_mut(guards) {
            army.garrison_of = Some(ObjectId(7));
        }
        assert_eq!(armies_of(&state, 1), [mine, below]);
    }

    #[test]
    fn thousands_are_set_apart() {
        assert_eq!([0, 999, 1000, 15000, 1234567].map(with_thousands), ["0", "999", "1,000", "15,000", "1,234,567"]);
    }

    /// Every picture and place this file names is in the game's files.
    #[test]
    fn the_game_has_what_the_panel_draws() {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        let load = |name: &str| Layers::load(&res, name).unwrap();
        let has = |layers: &Layers, of: &str, name: &str| assert!(layers.place(name).is_some(), "{of} has no {name}");
        for frame in &FRAMES {
            let layers = load(frame.name);
            let common = ["mini_map", "hero_list", "town_list", "army_scrollbar", "town_scrollbar", "army", "day_scroll", "right"];
            BORDERS.iter().chain(&common).for_each(|name| has(&layers, frame.name, name));
            for material in MATERIALS {
                has(&layers, frame.name, material);
                has(&layers, frame.name, &format!("{material}_number"));
            }
            // the smallest has fewer buttons
            let small = frame.size.x < 1000.;
            for (button, underground) in BUTTONS.iter().flat_map(|b| [(b, false), (b, true)]) {
                let (place, picture, _) = button.names(underground);
                let left_out = [PanelButton::MoveArmy, PanelButton::Marketplace, PanelButton::Overview].contains(button);
                assert_eq!(layers.place(place).is_some(), !(small && left_out), "{} {place}", frame.name);
                assert!(Button::load(&res, picture).is_ok(), "{picture}");
            }
            // on a screen of its own size nothing moves, and the map has the room the exe gives it
            let fitted = Fitted::new(&FRAMES.each_ref().map(|f| Rc::new(load(f.name))), frame.size);
            assert_eq!(fitted.gap, Vec2::ZERO);
            assert_eq!([fitted.rows(LISTS[0]), fitted.rows(LISTS[1])], [3, 3]);
            let map = fitted.map_area();
            assert!(map.w > 480. && map.h > 580. && map.right() < frame.size.x && map.bottom() < frame.size.y, "{map:?}");
        }
        for name in ["empty_background", "army_frame", "army_frame_highlight", "portrait", "move_bar", "mana_bar"] {
            has(&load("control.army_rings"), "army_rings", name);
        }
        for name in ["frame", "highlighted", "town", "map", "marker", "built"] {
            has(&load("town.small_list"), "small_list", name);
        }
        let rings = load("creature_rings");
        assert!((0..SLOTS).all(|slot| Ring::of(&rings, slot).is_some()));
        for name in ["inset", "inset_text", "health_bar", "health_bar_border", "mana_bar", "mana_bar_border"] {
            has(&rings, "creature_rings", name);
        }
        for alignment in ALIGNMENTS {
            let name = format!("town.{alignment}.tiny");
            let picture = load(&name);
            GROUNDS.iter().chain(&["village", "fort", "citadel", "castle"]).for_each(|layer| has(&picture, &name, layer));
            TOWN_BARS.iter().for_each(|(bar, _, _)| has(&picture, &name, bar));
        }
        let texts = Texts::load(&res).unwrap();
        for (_, _, hint) in BUTTONS.iter().flat_map(|b| [b.names(false), b.names(true)]) {
            assert!(texts.help("adventure_map", hint).is_some(), "no hint {hint}");
        }
        for hint in ["mini_map", "army_list", "town_list"] {
            assert!(texts.help("adventure_map", hint).is_some(), "no hint {hint}");
        }
    }
}
