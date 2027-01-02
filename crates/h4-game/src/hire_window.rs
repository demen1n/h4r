//! The windows in which creatures are hired (`decomp/hire_windows.md`): the fort's, with all
//! dwellings of a town (`dialog.Castle_Screen`), and the one of a single dwelling, in a town or
//! on the map, where the number is chosen (`dialog.recruit`). The pictures and their places are
//! the game's own. And the short messages that come up over a town or the map.
//!
//! Each window is done in two steps: first its places get the mouse, which needs no screen and
//! so can be tested, then it is drawn.

use h4_formats::archive::Resources;
use h4_rules::abilities::{self, of_creature};
use h4_rules::creatures::CreatureStats;
use h4_rules::towns::{self, TownError};
use h4_state::army::ArmyId;
use h4_state::map::{Content, ObjectId};
use h4_state::town::DWELLINGS;
use h4_state::{GameState, Resources as Funds};
use h4_ui::{font_for_height, Align, Button, ButtonLook, Ink, Layers, Screen, TextFont, Ui};
use macroquad::prelude::{is_key_pressed, vec2, Color, KeyCode, Rect, Vec2, WHITE};

use crate::army_window::ability_picture;
use crate::creature_picture::CreaturePicture;
use crate::fonts::write_fitting;
use crate::map_panel::with_thousands;
use crate::number_bar::{NumberBar, Range};
use crate::places_window;
use crate::portraits::{PortraitSize, Portraits};
use crate::texts::Texts;
use crate::town_window::for_hire;
use crate::windows::{Scene, WindowOrder, MATERIALS};

const ALL_SIZE: Vec2 = vec2(800., 600.);
const ONE_SIZE: Vec2 = vec2(553., 600.);

/// A town has at most one dwelling of a pair, so five; the sixth cell is for the creature
/// portal, which we don't have yet.
const CELLS: usize = 6;
const ABILITIES: usize = 4;
/// Different materials that a price has room for.
const PRICE: usize = 3;

/// Behind a message or a description.
const NOTE: Color = Color::new(0.09, 0.07, 0.05, 0.95);

/// What the player is told in a few words; a click closes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told {
    /// What this building of the town is for.
    Building(usize),
    /// The fort has nobody to offer without dwellings.
    NoDwellings,
    /// No place in the garrison, or in the army at a dwelling of the map, for this creature.
    NoRoom(usize),
    /// Nobody is left in the dwelling of this creature.
    Empty(usize),
    /// Nobody could be hired from all the dwellings together.
    NobodyHired(TownError),
    /// What a place of the map says: the key of the text ([`crate::places_window`]).
    Place(&'static str),
    /// So many came from each dwelling.
    Hired([i32; DWELLINGS]),
}

/// One dwelling on offer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offer {
    pub object: ObjectId,
    /// In a town; 0 on the map.
    pub dwelling: usize,
    /// The chosen number.
    pub count: i32,
    /// Who takes them in at a dwelling of the map.
    pub army: Option<ArmyId>,
    /// The window of all dwellings is below it.
    pub from_all: bool,
}

/// How many can be hired there: who it is, how many of them live there, and how many the
/// player can pay for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stock {
    pub creature: usize,
    pub available: i32,
    pub most: i32,
    /// For one.
    pub cost: Funds,
}

/// `None`: nobody lives there.
pub fn stock(state: &GameState, tables: &h4_rules::tables::Tables, object: ObjectId, dwelling: usize) -> Option<Stock> {
    let (creature, available) = match &state.object(object)?.content {
        Content::Town(town) => (towns::resident(town.town_type, dwelling)?, towns::available(town, dwelling)),
        other => h4_rules::objects::dwelling_stock(other)?,
    };
    let cost = towns::hire_price(state, object, creature, tables);
    let most = towns::affordable(&purse(state), &cost, available);
    Some(Stock { creature, available, most, cost })
}

/// What the player whose turn it is has.
pub fn purse(state: &GameState) -> Funds {
    state.players.get(state.current_player).map_or(Funds::default(), |p| p.resources)
}

/// The materials of a price with room for them: gold always, the others only if they are needed.
fn price_parts(cost: &Funds, gold_always: bool) -> Vec<(usize, i32)> {
    let needed = |&(material, amount): &(usize, i32)| amount != 0 || material == 0 && gold_always;
    cost.iter().copied().enumerate().filter(needed).take(PRICE).collect()
}

pub struct HireWindow {
    all: Layers,
    one: Layers,
    materials: Layers,
    abilities: Layers,
    most: Button,
    ok: Button,
    buy: Button,
    cancel: Button,
    bar: NumberBar,
    /// The creatures in the cells, and the one in the window of a single dwelling.
    pictures: [CreaturePicture; CELLS],
    picture: CreaturePicture,
    /// The largest first.
    fonts: Vec<TextFont>,
}

/// The two buttons of a window, until they are drawn.
#[derive(Default)]
struct Looks {
    yes: ButtonLook,
    no: ButtonLook,
}

/// What the mouse does in a window.
#[derive(Default)]
struct Answer {
    order: Option<WindowOrder>,
    looks: Looks,
    /// The ability that the mouse is on, and where it is drawn.
    ability: Option<(u8, Rect)>,
}

impl HireWindow {
    pub fn load(res: &Resources) -> Result<HireWindow, String> {
        let fonts = [20, 16, 14, 12, 10].map(font_for_height);
        HireWindow::with_fonts(res, fonts.iter().map(|name| TextFont::load(res, name)).collect::<Result<_, _>>()?)
    }

    /// Fonts need a screen; tests do without them.
    fn with_fonts(res: &Resources, fonts: Vec<TextFont>) -> Result<HireWindow, String> {
        Ok(HireWindow {
            all: Layers::load(res, "dialog.Castle_Screen")?,
            one: Layers::load(res, "dialog.recruit")?,
            materials: Layers::load(res, "icons.materials.32")?,
            abilities: Layers::load(res, "icons.skills.creature.52")?,
            most: Button::load(res, "max")?,
            ok: Button::load(res, "ok")?,
            buy: Button::load(res, "buy")?,
            cancel: Button::load(res, "cancel")?,
            bar: NumberBar::load(res)?,
            pictures: Default::default(),
            picture: CreaturePicture::default(),
            fonts,
        })
    }

    /// The fort: everybody who can be hired in the town.
    pub fn show_all(&mut self, object: ObjectId, told: Option<Told>, scene: &Scene, portraits: &mut Portraits, texts: &Texts, ui: &mut Ui) -> Option<WindowOrder> {
        let Content::Town(town) = &scene.state.object(object)?.content else { return None };
        let cells: Vec<(usize, usize, i32)> = for_hire(town).take(CELLS).collect();
        let corner = corner_of(ui.screen.size, ALL_SIZE);
        let mut closed = told.is_some() && told_closed(ui);
        let answer = self.ask_all(&cells, corner, ui);

        self.all.draw(&ui.screen, "Background", corner);
        for (i, &(dwelling, creature, available)) in cells.iter().enumerate() {
            let at = corner + self.cell(i, cells.len());
            self.draw_cell(i, (object, dwelling), (creature, available), at, scene, texts, &ui.screen);
        }
        // the cells that are left
        for i in cells.len()..5 {
            self.all.draw(&ui.screen, "Blank_Background", corner + self.cell(i, 5));
        }
        self.all.draw(&ui.screen, "Resource_layer", corner);
        for (material, amount) in MATERIALS.iter().zip(purse(scene.state)) {
            if let Some(place) = self.all.place(&format!("text_{material}")) {
                self.write(&ui.screen, &with_thousands(amount), place.offset(corner), 12.);
            }
        }
        let (most, close) = self.buttons_of_all(corner);
        self.most.draw(&ui.screen, most, answer.looks.yes);
        self.ok.draw(&ui.screen, close, answer.looks.no);
        if let Some(told) = told {
            draw_told(told, Some(object), scene, portraits, texts, &ui.screen);
            closed |= ui.keys_are_free() && is_key_pressed(KeyCode::Enter);
            return closed.then_some(WindowOrder::Close);
        }
        self.draw_ability(answer.ability, scene, texts, &ui.screen);
        let enter = ui.keys_are_free() && is_key_pressed(KeyCode::Enter);
        answer.order.or(enter.then_some(WindowOrder::Close))
    }

    /// Where a cell is, as the distance from the first one.
    fn cell(&self, i: usize, count: usize) -> Vec2 {
        let name = match (i, count) {
            (0..3, _) => format!("Monster_{}", i + 1),
            (_, 6) => format!("Monster_{}_of_6", i + 1),
            _ => format!("Monster_{}_of_5", i + 1),
        };
        let place = |name: &str| self.all.place(name).map_or(Vec2::ZERO, |p| p.point());
        place(&name) - place("Monster_1")
    }

    fn buttons_of_all(&self, corner: Vec2) -> (Vec2, Vec2) {
        let place = |name: &str| self.all.place(name).map_or(corner, |p| p.point() + corner);
        (place("purchase_all_button"), place("close_button"))
    }

    /// The mouse in the window of the fort. A click on a creature opens its dwelling.
    fn ask_all(&self, cells: &[(usize, usize, i32)], corner: Vec2, ui: &mut Ui) -> Answer {
        let mut answer = Answer::default();
        for (i, &(dwelling, creature, _)) in cells.iter().enumerate() {
            let at = corner + self.cell(i, cells.len());
            if let Some(area) = self.all.place("Animation") {
                if ui.clickable(("hire_cell", i), area.offset(at)).clicked {
                    answer.order = Some(WindowOrder::OpenDwelling(dwelling));
                }
            }
            answer.ability = answer.ability.or(self.ask_abilities(&self.all, creature, at, i, ui));
        }
        let (most, close) = self.buttons_of_all(corner);
        let (look, clicked) = ui.button("hire_most", self.most.area(most), true);
        answer.looks.yes = look;
        if clicked {
            answer.order = Some(WindowOrder::HireMost);
        }
        let (look, clicked) = ui.button("hire_close", self.ok.area(close), true);
        answer.looks.no = look;
        if clicked {
            answer.order = Some(WindowOrder::Close);
        }
        answer
    }

    #[allow(clippy::too_many_arguments)] // whom, where, and with what
    fn draw_cell(&mut self, i: usize, (object, dwelling): (ObjectId, usize), (creature, available): (usize, i32), at: Vec2, scene: &Scene, texts: &Texts, screen: &Screen) {
        for layer in ["Creature_Background", "Abilities_Frame"] {
            self.all.draw(screen, layer, at);
        }
        let Some(stats) = scene.tables.creatures.get(creature) else { return };
        if let (Some(area), Some(picture)) = (self.all.place("Animation"), self.pictures.get_mut(i)) {
            picture.draw(scene.res, screen, creature, stats, area.offset(at));
        }
        let write = |name: &str, text: &str, height| {
            if let Some(place) = self.all.place(name) {
                self.write(screen, text, place.offset(at), height);
            }
        };
        let many = texts.creature(creature).filter(|_| available != 1).map_or(stats.name.as_str(), |c| c.plural.as_str());
        write("Creature_Name", &format!("{available} {many}"), 14.);
        let growth = towns::recruits_a_week(scene.state, object, dwelling, scene.tables).max(1).to_string();
        write("Creature_Growth", &texts.fill("weekly_growth.castle_window", &[("number", &growth)]), 12.);
        let cost = towns::hire_price(scene.state, object, creature, scene.tables);
        for (i, (material, amount)) in price_parts(&cost, false).into_iter().enumerate() {
            if let Some(place) = self.all.place(&format!("Resource_{}", i + 1)) {
                self.draw_material(screen, material, place.offset(at));
            }
            write(&format!("Resource_{}_Text", i + 1), &amount.to_string(), 12.);
        }
        for (name, text) in numbers_of(creature, stats) {
            self.all.draw(screen, name, at);
            write(&format!("{name}_Text"), &text, 12.);
        }
        self.draw_abilities(&self.all, creature, at, screen);
    }

    /// One dwelling, in a town or on the map.
    pub fn show_one(&mut self, offer: Offer, scene: &Scene, texts: &Texts, ui: &mut Ui) -> Option<WindowOrder> {
        let stock = stock(scene.state, scene.tables, offer.object, offer.dwelling)?;
        let corner = corner_of(ui.screen.size, ONE_SIZE);
        let Answer { order, looks, ability } = self.ask_one(offer.count, &stock, corner, ui);

        let screen = &ui.screen;
        let stats = scene.tables.creatures.get(stock.creature)?;
        self.one.draw(screen, "Background", corner);
        if let Some(area) = self.one.place("Creature_Box") {
            self.picture.draw(scene.res, screen, stock.creature, stats, area.offset(corner));
        }
        self.one.draw(screen, "Animation_Frame", corner);
        self.one.draw(screen, "Abilities_Frame", corner);
        let write = |name: &str, text: &str, height| {
            if let Some(place) = self.one.place(name) {
                self.write(screen, text, place.offset(corner), height);
            }
        };
        let many = texts.creature(stock.creature).map_or(stats.name.as_str(), |c| c.plural.as_str());
        write("Title", &texts.fill("recruit_creatures.recruit", &[("creatures", many)]), 20.);
        for (name, text) in numbers_of(stock.creature, stats) {
            self.one.draw(screen, name, corner);
            write(&format!("{name}_Text"), &text, 16.);
        }
        self.draw_abilities(&self.one, stock.creature, corner, screen);
        write("Total_cost_text", texts.get("total_cost.recruit"), 16.);
        for (i, (material, amount)) in price_parts(&stock.cost, true).into_iter().enumerate() {
            for (icon, number, amount) in [("Individual_Resource", "Individual_Resource_Text", amount), ("Resource", "Resource_Text", amount * offer.count)] {
                if let Some(place) = self.one.place(&format!("{icon}_{}", i + 1)) {
                    self.draw_material(screen, material, place.offset(corner));
                }
                write(&format!("{number}_{}", i + 1), &amount.to_string(), 14.);
            }
        }
        for (material, amount) in MATERIALS.iter().zip(purse(scene.state)) {
            self.one.draw(screen, material, corner);
            write(&format!("{material}_Text"), &with_thousands(amount), 14.);
        }
        // a word above, the number below it
        for (name, word, number) in [("Available_Number", "available.recruit", stock.available), ("Recruit_Number", "recruit.recruit", offer.count)] {
            let Some(place) = self.one.place(name).map(|p| p.offset(corner)) else { continue };
            let half = Rect { h: (place.h / 2.).floor(), ..place };
            self.write(screen, texts.get(word), half, 16.);
            self.write(screen, &number.to_string(), half.offset(vec2(0., half.h)), 16.);
        }
        if let Some(place) = self.one.place("Scrollbar").filter(|_| stock.most > 0) {
            self.bar.draw(screen, place.offset(corner), range_of(offer.count, &stock));
        }
        let (buy, cancel) = self.buttons_of_one(corner);
        self.buy.draw(screen, buy, looks.yes);
        self.cancel.draw(screen, cancel, looks.no);
        self.draw_ability(ability, scene, texts, screen);

        let enter = offer.count > 0 && ui.keys_are_free() && is_key_pressed(KeyCode::Enter);
        let by_key = || range_of(offer.count, &stock).ask_keys().filter(|_| stock.most > 0).map(WindowOrder::Amount);
        order.or(enter.then_some(WindowOrder::Agree)).or_else(by_key)
    }

    fn buttons_of_one(&self, corner: Vec2) -> (Vec2, Vec2) {
        let place = |name: &str| self.one.place(name).map_or(corner, |p| p.point() + corner);
        (place("Buy_Button"), place("Cancel_Button"))
    }

    /// The mouse in the window of one dwelling: the number, yes or no.
    fn ask_one(&self, count: i32, stock: &Stock, corner: Vec2, ui: &mut Ui) -> Answer {
        let mut answer = Answer::default();
        let (buy, cancel) = self.buttons_of_one(corner);
        let (look, clicked) = ui.button("hire_buy", self.buy.area(buy), count > 0);
        answer.looks.yes = look;
        if clicked {
            answer.order = Some(WindowOrder::Agree);
        }
        let (look, clicked) = ui.button("hire_cancel", self.cancel.area(cancel), true);
        answer.looks.no = look;
        if clicked {
            answer.order = Some(WindowOrder::Close);
        }
        if let Some(place) = self.one.place("Scrollbar").filter(|_| stock.most > 0) {
            let chosen = self.bar.ask(place.offset(corner), range_of(count, stock), ui);
            answer.order = answer.order.or(chosen.map(WindowOrder::Amount));
        }
        answer.ability = self.ask_abilities(&self.one, stock.creature, corner, 0, ui);
        answer
    }

    /// The abilities of a creature that have a picture, as many as there are places.
    fn shown_abilities(&self, creature: usize) -> impl Iterator<Item = (usize, u8)> + '_ {
        let drawn = |&ability: &u8| self.abilities.place(ability_picture(ability)).is_some();
        of_creature(creature).iter().copied().filter(drawn).take(ABILITIES).enumerate()
    }

    fn ask_abilities(&self, window: &Layers, creature: usize, at: Vec2, cell: usize, ui: &mut Ui) -> Option<(u8, Rect)> {
        let mut pointed = None;
        for (i, ability) in self.shown_abilities(creature) {
            let Some(area) = window.place(&format!("Ability_{}", i + 1)).map(|p| p.offset(at)) else { continue };
            if ui.clickable(("hire_ability", cell * ABILITIES + i), area).hovered {
                pointed = Some((ability, area));
            }
        }
        pointed
    }

    fn draw_abilities(&self, window: &Layers, creature: usize, at: Vec2, screen: &Screen) {
        for (i, ability) in self.shown_abilities(creature) {
            if let Some(place) = window.place(&format!("Ability_{}", i + 1)) {
                self.abilities.draw(screen, ability_picture(ability), at + place.point());
            }
        }
    }

    /// What the ability under the mouse does, beside it.
    fn draw_ability(&self, pointed: Option<(u8, Rect)>, scene: &Scene, texts: &Texts, screen: &Screen) {
        const WIDTH: f32 = 300.;
        let Some((ability, picture)) = pointed else { return };
        let Some(help) = texts.ability(ability) else { return };
        let text = format!("{}\n\n{}", help.name, help.text);
        let font = &scene.fonts.text;
        let size = vec2(WIDTH, font.lines(&text, WIDTH - 20.) as f32 * font.line_height() + 20.);
        let below = vec2(picture.center().x - WIDTH / 2., picture.bottom() + 6.);
        let above = vec2(below.x, picture.y - size.y - 6.);
        let at = if below.y + size.y <= screen.size.y { below } else { above };
        let at = at.clamp(Vec2::ZERO, (screen.size - size).max(Vec2::ZERO)).floor();
        screen.fill(Rect::new(at.x, at.y, size.x, size.y), NOTE);
        font.draw_in(screen, &text, Rect::new(at.x + 10., at.y + 10., size.x - 20., size.y - 20.), Align::Left, Ink::light(WHITE));
    }

    /// The picture of a material in the middle of its place.
    fn draw_material(&self, screen: &Screen, material: usize, area: Rect) {
        let Some(name) = MATERIALS.get(material) else { return };
        if let Some(picture) = self.materials.place(name) {
            self.materials.draw(screen, name, (area.center() - picture.size() / 2. - picture.point()).floor());
        }
    }

    /// One line in the middle of its place, in a font of this height, or a smaller one if the
    /// place is too narrow for it.
    fn write(&self, screen: &Screen, text: &str, place: Rect, height: f32) {
        write_fitting(&self.fonts, screen, text, place, height, Ink::PLAIN);
    }
}

/// From one to as many as can be paid for.
fn range_of(count: i32, stock: &Stock) -> Range {
    Range { least: 1, most: stock.most, now: count }
}

pub fn corner_of(screen: Vec2, size: Vec2) -> Vec2 {
    ((screen - size) / 2.).max(Vec2::ZERO).floor()
}

/// The numbers of a creature, by the names of their places. The smaller window has no places for
/// some of them: they are left out there.
fn numbers_of(creature: usize, stats: &CreatureStats) -> [(&'static str, String); 9] {
    let shoots = of_creature(creature).contains(&abilities::RANGED);
    let if_shoots = |number: i32| if shoots { number.to_string() } else { "-".into() };
    [
        ("Damage", format!("{}-{}", stats.damage_low, stats.damage_high)),
        ("Hit_Points", stats.hit_points.to_string()),
        ("Movement", stats.movement.to_string()),
        ("Melee_Attack", stats.attack.to_string()),
        ("Melee_Defense", stats.defense.to_string()),
        ("Ranged_Attack", if_shoots(stats.attack)),
        ("Ranged_Defense", stats.defense.to_string()),
        ("Speed", stats.speed.to_string()),
        // those who cast spells have their spell points in the same place
        ("Shots", if stats.spell_points > 0 && !shoots { stats.spell_points.to_string() } else { if_shoots(stats.shots) }),
    ]
}

/// While something is told, the whole screen is one button that closes it.
pub fn told_closed(ui: &mut Ui) -> bool {
    let all = ui.screen.top_band(ui.screen.size.y);
    ui.clickable("told", all).clicked
}

/// The title and the text of what is told.
fn words_of(told: Told, object: Option<ObjectId>, scene: &Scene, texts: &Texts) -> (String, String) {
    let many = |creature| texts.creature(creature).map_or("?", |c| c.plural.as_str());
    let town = object.and_then(|id| scene.state.object(id)).and_then(|o| if let Content::Town(town) = &o.content { Some(town) } else { None });
    let text = match told {
        Told::Building(b) => {
            let info = town.and_then(|t| scene.tables.buildings.info(t.town_type, b));
            return info.map_or(("?".into(), String::new()), |i| (i.name.clone(), i.help.clone()));
        }
        Told::Place(key) => {
            let object = object.and_then(|id| scene.state.object(id));
            return object.and_then(|o| places_window::speech(o, key, scene, texts)).unwrap_or_default();
        }
        Told::NoDwellings => texts.get("town.castle_no_dwellings").into(),
        Told::NoRoom(creature) if town.is_some() => texts.fill("no_room.town", &[("creatures", many(creature))]),
        Told::NoRoom(creature) => texts.fill("no_room.dwelling", &[("creature_name", many(creature))]),
        Told::Empty(creature) => texts.object("creature_dwelling", "", "empty").replace("%creature_name", many(creature)),
        Told::NobodyHired(reason) => texts.get(match reason {
            TownError::NoRoom => "not_enough_slots.castle_window",
            TownError::TooExpensive => "not_enough_resources.castle_window",
            _ => "not_enough_creatures.castle_window",
        }).into(),
        Told::Hired(_) => texts.get("creatures_recruited.castle_window").into(),
    };
    (String::new(), text)
}

/// A message in the middle of the screen.
pub fn draw_told(told: Told, object: Option<ObjectId>, scene: &Scene, portraits: &mut Portraits, texts: &Texts, screen: &Screen) {
    const WIDTH: f32 = 440.;
    const STEP: f32 = 76.;
    let (title, text) = words_of(told, object, scene, texts);
    let town = object.and_then(|id| scene.state.object(id)).and_then(|o| if let Content::Town(town) = &o.content { Some(town) } else { None });
    let hired: Vec<(usize, i32)> = match (told, town) {
        (Told::Hired(counts), Some(town)) => {
            let who = |(dwelling, count)| Some((towns::resident(town.town_type, dwelling)?, count));
            counts.into_iter().enumerate().filter(|&(_, count)| count > 0).filter_map(who).collect()
        }
        _ => Vec::new(),
    };
    let heading = if title.is_empty() { 0. } else { 40. };
    let words = scene.fonts.text.lines(&text, WIDTH - 40.) as f32 * scene.fonts.text.line_height();
    let pictures = if hired.is_empty() { 0. } else { 100. };
    let height = 36. + heading + words + pictures;
    let corner = ((screen.size - vec2(WIDTH, height)) / 2.).floor();
    screen.fill(Rect::new(corner.x, corner.y, WIDTH, height), NOTE);
    let line = Rect::new(corner.x + 20., corner.y + 14., WIDTH - 40., 28.);
    scene.fonts.title.draw_centered(screen, &title, line, Ink::light(WHITE));
    let area = Rect::new(line.x, line.y + heading, line.w, words + 8.);
    scene.fonts.text.draw_in(screen, &text, area, Align::Center, Ink::light(WHITE));
    let left = corner.x + (WIDTH - STEP * hired.len() as f32) / 2.;
    for (i, (creature, count)) in hired.into_iter().enumerate() {
        let middle = vec2(left + (i as f32 + 0.5) * STEP, area.bottom() + 42.);
        portraits.draw_creature(scene.res, screen, creature, PortraitSize::Small, middle);
        let number = Rect::new(middle.x - STEP / 2., middle.y + 34., STEP, 20.);
        scene.fonts.text.draw_centered(screen, &count.to_string(), number, Ink::light(WHITE));
    }
}

#[cfg(test)]
mod tests {
    use h4_ui::Input;

    use super::*;

    const SCREEN: Screen = Screen { size: vec2(1024., 768.), scale: 2. };

    fn window() -> Option<(Resources, HireWindow)> {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return None;
        };
        let window = HireWindow::with_fonts(&res, Vec::new()).unwrap();
        Some((res, window))
    }

    /// The mouse goes down at a point and up at another one, in three frames as in the game.
    fn drag(from: Vec2, to: Vec2, mut frame: impl FnMut(&mut Ui) -> Option<WindowOrder>) -> Option<WindowOrder> {
        let mut ui = Ui::new(SCREEN);
        let at = |units: Vec2| Input { mouse: units * SCREEN.scale, ..Default::default() };
        let inputs = [Input { pressed: true, ..at(from) }, at(to), Input { released: true, ..at(to) }];
        let mut last = None;
        for input in inputs {
            ui.begin(SCREEN, input);
            last = frame(&mut ui).or(last);
        }
        last
    }

    fn click(at: Vec2, frame: impl FnMut(&mut Ui) -> Option<WindowOrder>) -> Option<WindowOrder> {
        drag(at, at, frame)
    }

    #[test]
    fn the_mouse_finds_everybody_in_the_window_of_the_fort() {
        let Some((_, window)) = window() else { return };
        let corner = corner_of(SCREEN.size, ALL_SIZE);
        assert_eq!(corner, vec2(112., 84.));
        for count in 1..=CELLS {
            // dwellings 1, 2, 3...: the number of the dwelling isn't that of the cell
            let cells: Vec<_> = (0..count).map(|i| (i + 1, 54, 10)).collect();
            let ask = |at| click(at, |ui| window.ask_all(&cells, corner, ui).order);
            // the middles of the models, as the game places them
            let lower = if count == 6 { [6., 268., 530.] } else { [151., 409., 0.] };
            for i in 0..CELLS {
                let at = if i < 3 { vec2([6., 268., 530.][i], 4.) } else { vec2(lower[i - 3], 273.) };
                let model = corner + at - vec2(6., 4.) + vec2(68., 66.);
                if i < count {
                    assert_eq!(ask(model), Some(WindowOrder::OpenDwelling(i + 1)), "cell {i} of {count}");
                } else if !(count < 6 && i == 5) {
                    assert_eq!(ask(model), None, "cell {i} of {count}");
                }
            }
            assert_eq!(ask(corner + vec2(637., 565.)), Some(WindowOrder::HireMost));
            assert_eq!(ask(corner + vec2(747., 565.)), Some(WindowOrder::Close));
            assert_eq!(ask(corner + vec2(300., 560.)), None, "the purse");
        }
    }

    #[test]
    fn the_mouse_chooses_how_many_are_hired() {
        let Some((_, window)) = window() else { return };
        let corner = corner_of(SCREEN.size, ONE_SIZE);
        let stock = Stock { creature: 54, available: 30, most: 20, cost: [60, 0, 0, 0, 0, 0, 0] };
        let ask = |count, stock: Stock, from: Vec2, to: Vec2| drag(corner + from, corner + to, |ui| window.ask_one(count, &stock, corner, ui).order);
        let at = |count, stock, to| ask(count, stock, to, to);
        let (less, more) = (vec2(290., 515.), vec2(480., 515.));
        assert_eq!(at(20, stock, less), Some(WindowOrder::Amount(19)));
        assert_eq!(at(19, stock, more), Some(WindowOrder::Amount(20)));
        // at the ends nothing changes
        assert_eq!((at(20, stock, more), at(1, stock, less)), (None, None));
        // the thumb is pulled, even beyond the bar
        assert_eq!(ask(20, stock, vec2(400., 515.), vec2(0., 515.)), Some(WindowOrder::Amount(1)));
        assert_eq!(ask(1, stock, vec2(400., 515.), vec2(700., 300.)), Some(WindowOrder::Amount(20)));
        let (buy, cancel) = (vec2(490., 558.), vec2(48., 558.));
        assert_eq!(at(20, stock, buy), Some(WindowOrder::Agree));
        assert_eq!(at(20, stock, cancel), Some(WindowOrder::Close));
        // nobody can be paid: no bar, and only the way back
        let nobody = Stock { most: 0, ..stock };
        assert_eq!([less, more, buy].map(|place| at(0, nobody, place)), [None; 3]);
        assert_eq!(at(0, nobody, cancel), Some(WindowOrder::Close));
    }

    #[test]
    fn abilities_tell_about_themselves() {
        let Some((_, window)) = window() else { return };
        let can = |creature| window.shown_abilities(creature).map(|(_, a)| a).collect::<Vec<_>>();
        let creature = (0..h4_rules::creatures::KEYWORDS.len()).find(|&c| can(c).len() >= 2).unwrap();
        let pointed = |at: Vec2| {
            let mut ui = Ui::new(SCREEN);
            ui.begin(SCREEN, Input { mouse: at * SCREEN.scale, ..Default::default() });
            window.ask_all(&[(0, creature, 1)], Vec2::ZERO, &mut ui).ability.map(|(a, _)| a)
        };
        assert_eq!(pointed(vec2(110., 237.)), Some(can(creature)[1]));
        assert_eq!(pointed(vec2(110., 300.)), None);
    }

    #[test]
    fn a_message_is_closed_by_a_click_anywhere() {
        for at in [vec2(0., 0.), vec2(512., 384.), vec2(1000., 700.)] {
            assert_eq!(click(at, |ui| told_closed(ui).then_some(WindowOrder::Close)), Some(WindowOrder::Close));
        }
    }

    #[test]
    fn a_price_shows_what_is_needed() {
        assert_eq!(price_parts(&[250, 0, 0, 2, 0, 0, 0], false), [(0, 250), (3, 2)]);
        assert_eq!(price_parts(&[0, 0, 0, 2, 0, 0, 0], true), [(0, 0), (3, 2)]);
        assert_eq!(price_parts(&[0, 0, 0, 2, 0, 0, 0], false), [(3, 2)]);
    }

    /// Needs the game: a missing place would only be left out on screen, and nobody would notice.
    #[test]
    fn the_game_has_what_the_windows_draw() {
        let Some((res, window)) = window() else { return };
        let has = |layers: &Layers, name: &str| assert!(layers.place(name).is_some(), "no {name}");
        let stats = h4_rules::creatures::from_table(&h4_formats::table::Table::read(&res.read("table.creatures.h4d").unwrap(), "creatures").unwrap()).unwrap();
        let numbers = numbers_of(0, &stats[0]);
        for (name, _) in &numbers {
            has(&window.all, name);
            has(&window.all, &format!("{name}_Text"));
        }
        for (name, _) in numbers.iter().filter(|(name, _)| !name.starts_with("Ranged") && *name != "Shots") {
            has(&window.one, name);
            has(&window.one, &format!("{name}_Text"));
        }
        for material in MATERIALS {
            has(&window.all, &format!("text_{material}"));
            has(&window.one, material);
            has(&window.one, &format!("{material}_Text"));
            has(&window.materials, material);
        }
        for i in 1..=ABILITIES {
            [&window.all, &window.one].into_iter().for_each(|layers| has(layers, &format!("Ability_{i}")));
        }
        for i in 1..=PRICE {
            has(&window.all, &format!("Resource_{i}"));
            has(&window.all, &format!("Resource_{i}_Text"));
            ["Resource", "Resource_Text", "Individual_Resource", "Individual_Resource_Text"].iter().for_each(|name| has(&window.one, &format!("{name}_{i}")));
        }
        ["Background", "Blank_Background", "Creature_Background", "Resource_layer", "Creature_Name", "Creature_Growth"].iter().for_each(|name| has(&window.all, name));
        ["Background", "Creature_Box", "Animation_Frame", "Title", "Total_cost_text", "Available_Number", "Recruit_Number"].iter().for_each(|name| has(&window.one, name));
        let texts = Texts::load(&res).unwrap();
        for key in [
            "town.castle_no_dwellings", "no_room.town", "no_room.dwelling", "not_enough_slots.castle_window", "not_enough_resources.castle_window",
            "not_enough_creatures.castle_window", "creatures_recruited.castle_window", "weekly_growth.castle_window", "recruit_creatures.recruit",
            "total_cost.recruit", "available.recruit", "recruit.recruit",
        ] {
            assert_ne!(texts.get(key), key);
        }
        assert_ne!(texts.object("creature_dwelling", "", "empty"), "empty");
    }
}
