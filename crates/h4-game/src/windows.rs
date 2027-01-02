//! The windows over the adventure map: a town ([`crate::town_window`]), its buildings, creatures
//! for hire ([`crate::hire_window`]), one or two armies, the troops of a town and the garrison of
//! a mine ([`crate::army_window`]), a treasure chest, a hero's
//! new skill ([`crate::skill_window`]), the
//! enemies who would change sides or run ([`crate::encounter_window`]), and the end of the game.
//!
//! They only show and ask: every click becomes a [`WindowOrder`], which [`crate::play::Play`]
//! carries out, the same as one from a script. The building window is the game's own picture
//! (`dialog.buy_building`); the others are plain panels until the originals are done (#116).

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_rules::academies;
use h4_rules::creatures::{KEYWORDS, TOWN_TYPES};
use h4_rules::encounter::Approach;
use h4_rules::exchange::{Place, Thing};
use h4_rules::heroes::CLASSES;
use h4_rules::magic::LEVELS;
use h4_rules::mana;
use h4_rules::passages;
use h4_rules::ships;
use h4_rules::special_buildings;
use h4_rules::teachers::{self, SCHOOL_FEE};
use h4_rules::tables::Tables;
use h4_rules::towns::{self, building, TownError};
use h4_state::army::{Army, ArmyId, Hero, Skill, Slot};
use h4_state::map::{Content, Gem, MapObject, ObjectId, SeaFind};
use h4_state::town::Town;
use h4_state::{Color, GameState, Resources as Funds, Standing};
use h4_ui::{Align, Button, Ink, Layers, Ui};
use macroquad::prelude::{is_key_pressed, vec2, Color as Paint, KeyCode, Rect, Vec2, GREEN, LIGHTGRAY, WHITE, YELLOW};

use crate::army_rows::{Rows, RowsView};
use crate::army_window::ArmyWindow;
use crate::encounter_window::EncounterWindow;
use crate::eyes::Eyes;
use crate::fonts::Fonts;
use crate::hire_window::{draw_told, told_closed, HireWindow, Offer, Told};
use crate::magic_window::MagicWindow;
use crate::market_window::{Counter, MarketWindow};
use crate::minimap::Minimap;
use crate::places_window::{show_academy, speech, tree_question};
use crate::portraits::{PortraitSize, Portraits};
use crate::sea_find_window::SeaFindWindow;
use crate::ship_window::ShipWindow;
use crate::skill_window::SkillWindow;
use crate::tavern_window::{Guest, TavernWindow};
use crate::town_window::{name_on_ribbon, TownWindow};

/// Names of the player colors in the game's order; the flags are called so too.
pub const COLORS: [&str; 6] = ["Red", "Blue", "Green", "Orange", "Purple", "Teal"];

pub fn color_name(color: Color) -> &'static str {
    COLORS.get(usize::from(color)).copied().unwrap_or("Gray")
}

/// Pictures of materials by their index in [`Funds`].
pub const MATERIALS: [&str; 7] = ["Gold", "Wood", "Ore", "Crystal", "Sulfur", "Mercury", "Gems"];

/// What is open.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Window {
    /// A town, its garrison and the army at the door, and perhaps a message over them.
    Town { town: ObjectId, rows: Rows, told: Option<Told> },
    Buildings { town: ObjectId },
    /// The garrison of a town and the army at its door, and all about one of the members.
    Troops { town: ObjectId, rows: Rows },
    /// The fort: creatures for hire from all dwellings of the town.
    HireAll { town: ObjectId, told: Option<Told> },
    /// How many to hire from one dwelling, in a town or on the map.
    Hire(Offer),
    /// Something is told about an object of the map to this army.
    Notice { object: ObjectId, army: Option<ArmyId>, told: Told },
    /// An army, alone or with another one beside it, and all about one of the members.
    Army(Rows),
    /// The garrison of a mine, and the army at its door.
    Garrison { object: ObjectId, rows: Rows },
    /// Creatures have come over to an army without room for them: who stays?
    FullArmy(Rows),
    /// Which hero of the army takes the power of a gem.
    Gem { army: ArmyId, object: ObjectId, gem: Gem },
    /// Which hero learns from an altar of this primary skill.
    Altar { army: ArmyId, object: ObjectId, skill: u8 },
    /// Which heroes pay for a lesson in a library or a veterans' guild.
    School { army: ArmyId, object: ObjectId },
    /// What the hero in `slot` can learn in a hut, a school or a university.
    Academy { army: ArmyId, object: ObjectId, slot: usize },
    /// Which hero gets what a tree of knowledge or a mana vortex of the map gives.
    Place { army: ArmyId, object: ObjectId },
    /// Where to go through a passage: one of [`h4_rules::passages::exits`].
    Passage { army: ArmyId, object: ObjectId },
    /// The guards of a creature bank (the army `guards`): attack them?
    Bank { army: ArmyId, guards: ArmyId },
    /// Creatures of the army `other` would change sides: let them? ([`h4_rules::encounter`])
    Offers { army: ArmyId, other: ArmyId },
    /// The army `other` runs away: let it?
    EnemyRuns { army: ArmyId, other: ArmyId },
    /// Which hero in the town drinks from its mana vortex.
    Vortex { town: ObjectId },
    Chest { army: ArmyId, object: ObjectId, gold: i32, experience: i32 },
    /// The hero in this slot has gained a level and learns a skill.
    Skill { army: ArmyId, slot: usize },
    /// The spell book of the hero in this slot, open at a bookmark
    /// ([`crate::magic_window::BOOKMARKS`]) and a pair of pages.
    Book { army: ArmyId, slot: usize, bookmark: usize, page: usize },
    /// Which wounded hero of the army the spell of the hero in `slot` heals.
    Heal { army: ArmyId, slot: usize, spell: u8 },
    /// What the mage guild of a town teaches.
    Guild { town: ObjectId, page: usize },
    /// The marketplace, or a trading post of the map.
    Market(Counter),
    /// A ship is for sale in the shipyard of a town, or in one of the map where this army is.
    Shipyard { object: ObjectId, army: Option<ArmyId> },
    /// What was taken out of the sea ([`Scene::find`]). `is_letter`: a message in a bottle.
    SeaFind { is_letter: bool },
    /// Who can be hired in the tavern of a town.
    Tavern { town: ObjectId, guest: Guest },
    /// The game is over; without a team nobody has won.
    End { winner: Option<u8> },
}

impl Window {
    /// The town that this window belongs to, unless it is the one of the town itself.
    pub fn within_town(&self, state: &GameState) -> Option<ObjectId> {
        match *self {
            Window::Buildings { town } | Window::Guild { town, .. } | Window::Tavern { town, .. } | Window::Vortex { town } => Some(town),
            Window::Troops { town, .. } | Window::HireAll { town, .. } => Some(town),
            Window::Market(Counter { town, .. }) => town,
            Window::Hire(Offer { object, .. }) | Window::Shipyard { object, .. } => matches!(state.object(object)?.content, Content::Town(_)).then_some(object),
            _ => None,
        }
    }
}

/// What the player wants from the open window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowOrder {
    /// From the end of the game to the main menu: nothing for the rules.
    MainMenu,
    /// A building by its number in the game's enum.
    Build(usize),
    /// From a dwelling (always 0 on the map), so many or all that can be paid for.
    Hire { dwelling: usize, count: Option<i32> },
    /// The window with all dwellings of the town, or the one of this dwelling.
    HireAll,
    OpenDwelling(usize),
    /// Everybody from all dwellings that there is room and money for; in the market, as much as
    /// can be paid for.
    HireMost,
    /// A member of the player's army goes to the other one or into the garrison, to its own kind
    /// or else into the first empty slot; or one of them comes to the army.
    Give { slot: usize },
    Take { slot: usize },
    /// A member goes to a chosen place; with a count, only so many of the stack.
    Move { from: Place, to: Place, count: Option<i32> },
    /// Take somebody up with the mouse, or put them back.
    PickUp(Place),
    /// The next stack that is moved will be divided, or not after all.
    DivideNext,
    /// Ask how many creatures go.
    Divide { from: Place, to: Place },
    /// So many are to be at the new place, or to be hired, or so many steps of the market's rate.
    Amount(i32),
    /// Yes to the open question, or no (from a question over a town back to the town).
    Agree,
    Refuse,
    /// All of a row go to the other one, or the rows change places.
    MoveAll { from: usize },
    SwapRows,
    /// Ask whether to send somebody away.
    Dismiss(Place),
    /// The hero shown gives an artifact to another one.
    HandOver { thing: Thing, to: Place },
    /// Another army in the same window.
    ShowArmy(ArmyId),
    /// The garrison leaves the town.
    MarchOut,
    /// Between a town's buildings and its troops, or from a book back to what it was opened from.
    OtherPage,
    /// From a town to its buildings or its troops, or to another town. From a dwelling of the
    /// map, `Troops` leads to the army at the door.
    Buildings,
    Troops,
    /// To the troops of a town, at this member.
    ShowMember(Place),
    ShowTown(ObjectId),
    /// Tell what this building is for.
    Describe(usize),
    TakeGold,
    /// Put on the thing at this place of the backpack, or take off the one worn at this place
    /// ([`h4_rules::artifacts::SLOTS`]).
    PutOn(usize),
    TakeOff(usize),
    /// The spells: the book of the hero shown, or the guild of the town shown.
    Spells,
    Tavern,
    Vortex,
    /// The shipyard of the town shown.
    Shipyard,
    /// In the market: this material is given, or wanted.
    Sell(usize),
    Buy(usize),
    /// In the tavern: the hero shown is hired, or one of the other gender is shown.
    HireHero,
    OtherGender,
    /// Another pair of pages of a book, or this hero of the tavern.
    TurnTo(usize),
    /// The hero in this slot of the army is to take the gem or to learn, or the member there is to
    /// be shown (the slots of the second row follow those of the first), or a hero learns this one of the
    /// offered skills, or this bookmark of a spell book, or a class in the tavern, or an exit
    /// of a passage.
    Choose(usize),
    /// One of the lessons of a school, by number.
    TakeLesson(usize),
    Learn,
    /// The hero whose book is open casts this spell on the map.
    Cast(u8),
    Attack,
    /// The creatures that a hero has persuaded so may come.
    Persuade(Approach),
    /// The enemy may run, or has to fight. `quick`: the computer plays the battle.
    LetRun,
    Fight { quick: bool },
    Close,
}

/// Size of all windows, in units; the smallest screen has just that.
const SIZE: Vec2 = vec2(800., 600.);
pub const PANEL: Paint = Paint::new(0.09, 0.07, 0.05, 0.97);
pub const BUTTON: Paint = Paint::new(0.3, 0.2, 0.08, 1.);
pub const HOVERED: Paint = Paint::new(0.48, 0.36, 0.17, 1.);

/// Buildings stand in rows of four on the game's picture.
const COLUMNS: usize = 4;
const STEP: Vec2 = vec2(183., 101.);

/// The pictures of the windows. Town pictures are loaded when first needed.
pub struct WindowArt {
    buildings: Layers,
    ok: Button,
    thumbnails: HashMap<usize, Option<Layers>>,
    portraits: Portraits,
    skills: SkillWindow,
    army: ArmyWindow,
    rows: RowsView,
    magic: MagicWindow,
    tavern: TavernWindow,
    encounter: EncounterWindow,
    town: TownWindow,
    hire: HireWindow,
    market: MarketWindow,
    ships: ShipWindow,
    sea_finds: SeaFindWindow,
}

/// What windows are drawn with and from.
pub struct Scene<'a> {
    pub res: &'a Resources,
    pub fonts: &'a Fonts,
    pub state: &'a GameState,
    pub tables: &'a Tables,
    /// What the person at the screen sees.
    pub eyes: &'a Eyes,
    /// What [`Window::SeaFind`] is about.
    pub find: Option<&'a SeaFind>,
}

/// A hero to be chosen: its number for [`WindowOrder::Choose`], and a word about it.
struct HeroChoice<'a> {
    slot: usize,
    hero: &'a Hero,
    note: String,
}

/// The living heroes of these armies. The slots of the second army follow those of the first.
fn living_heroes<'a>(scene: &Scene<'a>, armies: &[ArmyId]) -> Vec<HeroChoice<'a>> {
    let members = armies.iter().filter_map(|&id| scene.state.army(id)).flat_map(|a| &a.army.slots);
    let choice = |(slot, member): (usize, &'a Option<Slot>)| match member {
        Some(Slot::Hero(hero)) if !hero.dead => Some(HeroChoice { slot, hero, note: String::new() }),
        _ => None,
    };
    members.enumerate().filter_map(choice).collect()
}

/// The heroes of the army whom an altar or a school can teach.
fn pupils<'a>(scene: &Scene<'a>, army: ArmyId, object: ObjectId) -> Vec<HeroChoice<'a>> {
    let slots = teachers::pupils(scene.state, army, object, scene.tables);
    living_heroes(scene, &[army]).into_iter().filter(|c| slots.contains(&c.slot)).collect()
}

impl WindowArt {
    pub fn load(res: &Resources) -> Result<WindowArt, String> {
        Ok(WindowArt {
            buildings: Layers::load(res, "dialog.buy_building")?,
            ok: Button::load(res, "ok")?,
            thumbnails: HashMap::new(),
            portraits: Portraits::default(),
            skills: SkillWindow::load(res)?,
            army: ArmyWindow::load(res)?,
            rows: RowsView::load(res)?,
            magic: MagicWindow::load(res)?,
            tavern: TavernWindow::load(res)?,
            encounter: EncounterWindow::load(res)?,
            town: TownWindow::load(res)?,
            hire: HireWindow::load(res)?,
            market: MarketWindow::load(res)?,
            ships: ShipWindow::load(res)?,
            sea_finds: SeaFindWindow::load(res)?,
        })
    }

    /// Name what can be clicked in the window, draw it, and tell what was clicked. Hiding
    /// everything below it is part of it.
    pub fn show(&mut self, window: Window, scene: &Scene, minimap: &mut Minimap, ui: &mut Ui) -> Option<WindowOrder> {
        // the windows of a town lie over it
        if let Some(town) = window.within_town(scene.state) {
            let purse_twice = matches!(window, Window::Buildings { .. } | Window::HireAll { .. } | Window::Hire(_) | Window::Market(_));
            self.town.draw_behind(town, !purse_twice, &mut self.rows, scene, &mut self.portraits, minimap, ui.screen);
        }
        let corner = ((ui.screen.size - SIZE) / 2.).max(Vec2::ZERO).floor();
        let order = match window {
            Window::Town { town, rows, told } => {
                self.town.show(town, &rows, told, &mut self.rows, scene, &mut self.portraits, minimap, ui)
            }
            Window::Buildings { town } => self.show_buildings(town, scene, ui, corner),
            Window::HireAll { town, told } => self.hire.show_all(town, told, scene, &mut self.portraits, self.army.texts(), ui),
            Window::Hire(offer) => self.hire.show_one(offer, scene, self.army.texts(), ui),
            Window::Notice { object, told, .. } => {
                let closed = told_closed(ui) || ui.keys_are_free() && is_key_pressed(KeyCode::Enter);
                draw_told(told, Some(object), scene, &mut self.portraits, self.army.texts(), &ui.screen);
                closed.then_some(WindowOrder::Close)
            }
            Window::Army(rows) | Window::Troops { rows, .. } => self.army.show(&rows, &mut self.rows, scene, &mut self.portraits, ui),
            Window::Garrison { object, rows } => {
                self.army.show_garrison(object, &rows, &mut self.rows, scene, &mut self.portraits, ui)
            }
            Window::FullArmy(rows) => self.army.show_full_army(&rows, &mut self.rows, scene, &mut self.portraits, ui),
            Window::Chest { gold, experience, .. } => show_chest(gold, experience, scene, ui, corner),
            Window::Skill { army, slot } => {
                self.skills.show(army, slot, scene, &mut self.portraits, ui).map(WindowOrder::Choose)
            }
            Window::Book { army, slot, bookmark, page } => {
                self.magic.show_book((army, slot), (bookmark, page), scene, ui)
            }
            Window::Tavern { town, guest } => self.tavern.show(town, guest, scene, &mut self.portraits, ui),
            Window::Market(counter) => self.market.show(counter, scene, self.army.texts(), ui),
            Window::Shipyard { object, .. } => self.ships.show(object, scene, self.army.texts(), ui),
            Window::SeaFind { .. } => match scene.find {
                Some(find) => self.sea_finds.show(find, scene, self.army.texts(), ui),
                None => Some(WindowOrder::Close),
            },
            Window::Guild { town, page } => self.magic.show_guild(town, page, scene, ui),
            Window::Gem { army, gem, .. } => {
                let title = format!("{}: which hero?", gem_effect(gem));
                self.show_heroes(living_heroes(scene, &[army]), &title, scene, ui, corner)
            }
            Window::Heal { army, spell, .. } => {
                let name = scene.tables.spells.get(usize::from(spell)).map_or("?", |s| s.name.as_str());
                let mut heroes = living_heroes(scene, &[army]);
                heroes.retain(|choice| choice.hero.wounds > 0);
                for choice in &mut heroes {
                    choice.note = format!("-{} hit points", choice.hero.wounds);
                }
                self.show_heroes(heroes, &format!("{name}: whom to heal?"), scene, ui, corner)
            }
            Window::Altar { army, object, skill } => {
                let name = scene.tables.skills.name(Skill { skill, mastery: 0 });
                let mut heroes = pupils(scene, army, object);
                for choice in &mut heroes {
                    let lesson = teachers::altar_lesson(choice.hero, skill);
                    choice.note = lesson.map_or(String::new(), |s| scene.tables.skills.name(s).to_string());
                }
                self.show_heroes(heroes, &format!("An altar ({name}): which hero learns?"), scene, ui, corner)
            }
            Window::School { army, object } => {
                let title = format!("A lesson costs {SCHOOL_FEE} gold: who learns?");
                self.show_heroes(pupils(scene, army, object), &title, scene, ui, corner)
            }
            Window::Academy { army, object, slot } => match scene.state.object(object).map(|o| &o.content) {
                Some(Content::Academy(academy)) => {
                    show_academy((army, slot), object, academy, scene, &mut self.portraits, self.army.texts(), ui)
                }
                _ => None,
            },
            Window::Place { army, object } => {
                let here = scene.state.object(object)?;
                let members = &scene.state.army(army)?.army;
                let texts = self.army.texts();
                let ((name, words), slots) = match here.content {
                    Content::KnowledgeTree { wants_gems } => {
                        (tree_question(here, wants_gems, scene, texts), academies::pupils(scene.state, army, object))
                    }
                    _ => (speech(here, "initial", scene, texts).unwrap_or_default(), mana::drinkers(members, &here.content)),
                };
                let words_at = Rect::new(corner.x, corner.y + 90., 800., 100.);
                ui.screen.fill(words_at, PANEL);
                scene.fonts.title.draw_centered(&ui.screen, &name, Rect::new(words_at.x, words_at.y + 10., 800., 30.), Ink::light(YELLOW));
                let below = Rect::new(words_at.x + 20., words_at.y + 48., 760., 52.);
                scene.fonts.text.draw_in(&ui.screen, &words, below, Align::Center, Ink::light(LIGHTGRAY));
                let heroes = living_heroes(scene, &[army]).into_iter().filter(|c| slots.contains(&c.slot)).collect();
                self.show_heroes(heroes, "", scene, ui, corner)
            }
            Window::Passage { object, .. } => show_exits(object, scene, ui, corner),
            Window::Bank { guards, .. } => self.show_guards(guards, scene, ui, corner),
            Window::Offers { army, other } => self.encounter.show_offers(army, other, scene, &mut self.portraits, ui),
            Window::EnemyRuns { .. } => self.encounter.show_runs(scene, ui),
            Window::Vortex { town } => {
                let title = "Twice the spell points: which hero?";
                let armies = scene.state.object(town).and_then(|o| o.owner);
                let armies = armies.map_or(Vec::new(), |color| special_buildings::guests(scene.state, town, color));
                self.show_heroes(living_heroes(scene, &armies), title, scene, ui, corner)
            }
            Window::End { winner } => show_end(winner, scene, ui, corner),
        };
        ui.cover(ui.screen.top_band(ui.screen.size.y));
        order
    }

    /// Who guards a creature bank, and whether to attack them.
    fn show_guards(&mut self, guards: ArmyId, scene: &Scene, ui: &mut Ui, corner: Vec2) -> Option<WindowOrder> {
        let area = Rect::new(corner.x, corner.y + 190., 800., 210.);
        ui.screen.fill(area, PANEL);
        let line = Rect::new(area.x, area.y + 12., area.w, 40.);
        scene.fonts.title.draw_centered(&ui.screen, "They guard their treasure. Attack?", line, Ink::light(YELLOW));
        let army = scene.state.army(guards)?;
        let stacks: Vec<_> = army.army.slots.iter().flatten().filter_map(|s| match s {
            Slot::Creatures(s) => Some(s),
            Slot::Hero(_) => None,
        }).collect();
        let left = area.x + (area.w - stacks.len() as f32 * 170.) / 2.;
        for (i, stack) in stacks.into_iter().enumerate() {
            let at = vec2(left + i as f32 * 170., area.y + 62.);
            self.portraits.draw_creature(scene.res, &ui.screen, stack.creature, PortraitSize::Small, at + vec2(85., 34.));
            let name = scene.tables.creatures.get(stack.creature).map_or("?", |c| c.name.as_str());
            let line = Rect::new(at.x, at.y + 70., 170., 22.);
            scene.fonts.text.draw_centered(&ui.screen, &format!("{name}: {}", stack.count), line, Ink::light(WHITE));
        }
        let button = |x: f32| Rect::new(area.x + x, area.y + area.h - 36., 140., 26.);
        if text_button(ui, scene, "attack", button(250.), "Attack (A)") {
            return Some(WindowOrder::Attack);
        }
        text_button(ui, scene, "leave", button(410.), "Leave (Esc)").then_some(WindowOrder::Close)
    }

    /// These heroes; a click chooses one.
    fn show_heroes(&mut self, heroes: Vec<HeroChoice>, title: &str, scene: &Scene, ui: &mut Ui, corner: Vec2) -> Option<WindowOrder> {
        let area = Rect::new(corner.x, corner.y + 190., 800., 200.);
        ui.screen.fill(area, PANEL);
        let line = Rect::new(area.x, area.y + 12., area.w, 40.);
        scene.fonts.title.draw_centered(&ui.screen, title, line, Ink::light(YELLOW));
        // room for one hero; many of them stand closer
        let width = (area.w / heroes.len().max(1) as f32).min(138.);
        let left = area.x + (area.w - heroes.len() as f32 * width) / 2.;
        let mut order = None;
        for (i, HeroChoice { slot, hero, note }) in heroes.into_iter().enumerate() {
            let at = vec2(left + i as f32 * width, area.y + 62.);
            self.portraits.draw_hero(scene.res, &ui.screen, hero, PortraitSize::Small, at + vec2(width / 2., 34.));
            let button = Rect::new(at.x + 2., at.y + 74., width - 4., 26.);
            if text_button(ui, scene, ("choose_hero", slot), button, &format!("{}, {}", hero_name(hero), hero.level)) {
                order = Some(WindowOrder::Choose(slot));
            }
            let line = Rect::new(button.x, button.y + 30., button.w, 34.);
            scene.fonts.text.draw_centered(&ui.screen, &note, line, Ink::light(LIGHTGRAY));
        }
        let leave = Rect::new(area.x + area.w - 110., area.y + area.h - 32., 100., 24.);
        if text_button(ui, scene, "leave", leave, "Leave (Esc)") {
            order = Some(WindowOrder::Close);
        }
        order
    }

    fn ok_button(&mut self, ui: &mut Ui, at: Vec2) -> bool {
        let (look, clicked) = ui.button("window_ok", self.ok.area(at), true);
        self.ok.draw(&ui.screen, at, look);
        clicked
    }

    fn show_buildings(&mut self, id: ObjectId, scene: &Scene, ui: &mut Ui, corner: Vec2) -> Option<WindowOrder> {
        let object = scene.state.object(id)?;
        let Content::Town(town) = &object.content else { return None };
        let mut order = None;
        self.buildings.draw(&ui.screen, "Background", corner);
        let pictures = self.thumbnails.entry(town.town_type).or_insert_with(|| {
            let name = SECTIONS.get(town.town_type)?;
            Layers::load(scene.res, &format!("town.{name}.thumbnails")).map_err(|e| log::error!("{e}")).ok()
        });
        let mut hovered = None;
        for (i, b) in shown_buildings(town).into_iter().take(COLUMNS * 5).enumerate() {
            let at = corner + vec2((i % COLUMNS) as f32, (i / COLUMNS) as f32) * STEP;
            let frame = Rect::new(at.x + 33., at.y + 31., 183., 101.);
            let state = building_state(scene, object.owner, town, b);
            let response = ui.clickable(("build", b), frame);
            if response.hovered {
                hovered = Some(b);
            }
            if response.clicked && state == Ok(()) {
                order = Some(WindowOrder::Build(b));
            }
            // the guild is built: look what it teaches
            if response.clicked && state == Err(TownError::AlreadyBuilt) && is_library(b) {
                order = Some(WindowOrder::Spells);
            }
            if response.clicked && state == Err(TownError::AlreadyBuilt) && b == building::TAVERN {
                order = Some(WindowOrder::Tavern);
            }
            if response.clicked && state == Err(TownError::AlreadyBuilt) && b == building::MANA_VORTEX {
                order = Some(WindowOrder::Vortex);
            }
            if response.clicked && state == Err(TownError::AlreadyBuilt) && b == ships::SHIPYARD {
                order = Some(WindowOrder::Shipyard);
            }
            let keyword = towns::building(town.town_type, b).map_or("", |b| b.keyword);
            if let (Some(pictures), Some(place)) = (pictures.as_ref(), self.buildings.place("thumbnail")) {
                pictures.draw(&ui.screen, keyword, at + place.point());
            }
            self.buildings.draw(&ui.screen, "Frame", at);
            let bar = match state {
                Ok(()) => "Green Bar",
                Err(TownError::AlreadyBuilt) => "Gold Bar",
                Err(TownError::TooExpensive | TownError::BuiltToday) => "Gray Bar",
                Err(_) => "Red Bar",
            };
            self.buildings.draw(&ui.screen, bar, at);
            let name = scene.tables.buildings.info(town.town_type, b).map_or(keyword, |i| &i.name);
            if let Some(place) = self.buildings.place("Building_Text") {
                scene.fonts.text.draw_centered(&ui.screen, name, place.offset(at), Ink::RAISED);
            }
        }
        if let Some(place) = self.buildings.place("Title") {
            let title = name_on_ribbon(town, self.army.texts());
            scene.fonts.title.draw_centered(&ui.screen, &title, place.offset(corner), Ink::RAISED);
        }
        // the price of the building under the mouse, or else what there is
        let funds = object.owner.and_then(|c| scene.state.player(c)).map_or(Funds::default(), |p| p.resources);
        let info = hovered.and_then(|b| scene.tables.buildings.info(town.town_type, b));
        for (i, material) in MATERIALS.iter().enumerate() {
            self.buildings.draw(&ui.screen, material, corner);
            if let Some(place) = self.buildings.place(&format!("{material}_number")) {
                let text = info.map_or(funds[i].to_string(), |b| format!("-{}", b.cost[i]));
                scene.fonts.text.draw_centered(&ui.screen, &text, place.offset(corner), Ink::RAISED);
            }
        }
        if let (Some(b), Some(info)) = (hovered, info) {
            let mut text = info.help.clone();
            if let Err(e) = building_state(scene, object.owner, town, b) {
                text += &format!(" ({e}{})", missing(scene, town, b));
            }
            // over the bottom of the last row, where few towns have anything
            let area = Rect::new(corner.x + 235., corner.y + 440., 535., 90.);
            ui.screen.fill(area, PANEL);
            scene.fonts.text.draw_in(&ui.screen, &text, inset(area, 6.), Align::Left, Ink::light(WHITE));
        }
        let label = format!("{} (B)", self.army.texts().get("kingdom_overview_garrison.misc"));
        if text_button(ui, scene, "troops", Rect::new(corner.x + 620., corner.y + 3., 160., 24.), &label) {
            order = Some(WindowOrder::OtherPage);
        }
        let ok = self.buildings.place("OK_Button").map_or(corner, |r| r.point() + corner);
        if self.ok_button(ui, ok) {
            order = Some(WindowOrder::Close);
        }
        order
    }
}

/// What a passage is called: by the map, or by its model (`movement modifiers.Gateways.Gateway 2`).
pub fn passage_name(o: &MapObject) -> String {
    match &o.content {
        Content::Passage { name, .. } if !name.is_empty() => name.clone(),
        _ => o.model.rsplit('.').next().unwrap_or("passage").replace('_', " "),
    }
}

/// Where a passage leads to. In the game the exits are points on a small map of the world.
fn show_exits(object: ObjectId, scene: &Scene, ui: &mut Ui, corner: Vec2) -> Option<WindowOrder> {
    const ROW: f32 = 30.;
    let here = scene.state.object(object)?;
    let exits: Vec<&MapObject> = passages::exits(scene.state, object).into_iter().filter_map(|id| scene.state.object(id)).collect();
    let height = 110. + ROW * exits.len() as f32;
    let area = Rect::new(corner.x + 150., corner.y + ((SIZE.y - height) / 2.).max(0.), 500., height);
    ui.screen.fill(area, PANEL);
    let title = format!("{}: where to?", passage_name(here));
    scene.fonts.title.draw_centered(&ui.screen, &title, Rect::new(area.x, area.y + 12., area.w, 40.), Ink::light(YELLOW));
    let mut order = None;
    for (i, exit) in exits.into_iter().enumerate() {
        let below = if exit.at.level > 0 { ", underground" } else { "" };
        let label = format!("{} at {},{}{below}", passage_name(exit), exit.at.col, exit.at.row);
        let button = Rect::new(area.x + 60., area.y + 58. + i as f32 * ROW, area.w - 120., ROW - 4.);
        if text_button(ui, scene, ("exit", i), button, &label) {
            order = Some(WindowOrder::Choose(i));
        }
    }
    let stay = Rect::new(area.x + area.w / 2. - 70., area.y + area.h - 36., 140., 26.);
    if text_button(ui, scene, "leave", stay, "Stay (Esc)") {
        order = Some(WindowOrder::Close);
    }
    order
}

/// Parts of the names of the towns' pictures, in the order of `TOWN_TYPES`.
const SECTIONS: [&str; 6] = ["life", "order", "death", "chaos", "nature", "might"];

/// The mage guild of any level, or a library.
fn is_library(b: usize) -> bool {
    (building::MAGE_GUILD_1..building::MAGE_GUILD_1 + LEVELS).contains(&b) || building::LIBRARIES.contains(&b)
}

/// Its name; the kind of a town that has none.
pub fn town_name(town: &Town) -> &str {
    let kind = TOWN_TYPES.get(town.town_type).copied().unwrap_or("town");
    if town.name.is_empty() { kind } else { &town.name }
}

/// The buildings the window has room for: of the halls, forts and guilds only the best one
/// that stands and the next.
fn shown_buildings(town: &Town) -> Vec<usize> {
    // each of these needs the one before it
    const CHAINS: [&[usize]; 3] = [&[0, 1, 2], &[3, 4, 5], &[20, 21, 22, 23, 24]];
    let mut shown: Vec<usize> = Vec::new();
    for b in towns::buildings(town.town_type) {
        let Some(chain) = CHAINS.iter().find(|c| c.contains(&b.number)) else {
            shown.push(b.number);
            continue;
        };
        let next = chain.iter().copied().find(|&n| !town.built.contains(n)).unwrap_or(chain[chain.len() - 1]);
        if b.number == next {
            shown.push(b.number);
        }
    }
    shown
}

/// Whether the owner can build it now, money included.
fn building_state(scene: &Scene, owner: Option<Color>, town: &Town, number: usize) -> Result<(), TownError> {
    towns::can_build(town, number)?;
    let funds = owner.and_then(|c| scene.state.player(c)).map_or(Funds::default(), |p| p.resources);
    let info = scene.tables.buildings.info(town.town_type, number).ok_or(TownError::NotAllowed)?;
    if towns::affordable(&funds, &info.cost, 1) < 1 { Err(TownError::TooExpensive) } else { Ok(()) }
}

/// ": archery range, tavern" for what a building still needs.
fn missing(scene: &Scene, town: &Town, number: usize) -> String {
    if town.built.contains(number) || towns::requirements_met(town, number) {
        return String::new();
    }
    let name = |&n: &usize| scene.tables.buildings.info(town.town_type, n).map_or("?", |i| i.name.as_str());
    let Some(b) = towns::building(town.town_type, number) else { return String::new() };
    let needs = b.needs.iter().filter(|any| !any.iter().any(|&n| town.built.contains(n)));
    let needs: Vec<String> = needs.map(|any| any.iter().map(name).collect::<Vec<_>>().join(" / ")).collect();
    if needs.is_empty() { String::new() } else { format!(": {}", needs.join(", ")) }
}

fn inset(r: Rect, by: f32) -> Rect {
    Rect::new(r.x + by, r.y + by, r.w - 2. * by, r.h - 2. * by)
}

pub fn text_button(ui: &mut Ui, scene: &Scene, id: impl Into<h4_ui::WidgetId>, area: Rect, label: &str) -> bool {
    let response = ui.clickable(id, area);
    ui.screen.fill(area, if response.hovered || response.focused { HOVERED } else { BUTTON });
    scene.fonts.text.draw_centered(&ui.screen, label, area, Ink::light(WHITE));
    response.clicked
}

fn show_chest(gold: i32, experience: i32, scene: &Scene, ui: &mut Ui, corner: Vec2) -> Option<WindowOrder> {
    let area = Rect::new(corner.x + 220., corner.y + 210., 360., 150.);
    ui.screen.fill(area, PANEL);
    let title = Rect::new(area.x, area.y + 12., area.w, 40.);
    scene.fonts.title.draw_centered(&ui.screen, "A treasure chest", title, Ink::light(YELLOW));
    let button = |x: f32| Rect::new(area.x + x, area.y + 75., 160., 44.);
    let mut order = None;
    if text_button(ui, scene, "chest_gold", button(15.), &format!("{gold} gold (G)")) {
        order = Some(WindowOrder::TakeGold);
    }
    if text_button(ui, scene, "chest_learn", button(185.), &format!("{experience} experience (E)")) {
        order = Some(WindowOrder::Learn);
    }
    order
}

/// What a gem does, for the window and the message line.
pub fn gem_effect(gem: Gem) -> &'static str {
    match gem {
        Gem::Opal => "+6 spell points",
        Gem::Sapphire => "+6 defense",
        Gem::Ruby => "+6 attack",
        Gem::Emerald => "+2 speed",
    }
}

/// Who has won, and how everybody stands.
fn show_end(winner: Option<u8>, scene: &Scene, ui: &mut Ui, corner: Vec2) -> Option<WindowOrder> {
    let state = scene.state;
    let area = Rect::new(corner.x + 120., corner.y + 100., 560., 380.);
    ui.screen.fill(area, PANEL);
    let winners: Vec<&str> = state.players.iter().filter(|p| Some(p.team) == winner).map(|p| color_name(p.color)).collect();
    let title = match winner {
        None if !state.standing.is_over() => format!("You are defeated on day {}", state.day),
        Some(_) => format!("Victory of {} on day {}", winners.join(", "), state.day),
        None => format!("Nobody is left on day {}", state.day),
    };
    scene.fonts.title.draw_centered(&ui.screen, &title, Rect::new(area.x, area.y + 15., area.w, 40.), Ink::light(YELLOW));
    for (i, player) in state.players.iter().enumerate() {
        let color = Some(player.color);
        let owns = |want: fn(&Content) -> bool| state.objects.iter().filter(|o| o.owner == color && want(&o.content)).count();
        let line = format!(
            "{}{}:  towns {}, mines {}, armies {}, gold {}",
            color_name(player.color),
            if player.alive { "" } else { " (defeated)" },
            owns(|c| matches!(c, Content::Town(_))),
            owns(|c| matches!(c, Content::Mine { .. })),
            state.armies.iter().filter(|a| a.owner == color).count(),
            player.resources[0],
        );
        let ink = Ink::light(if Some(player.team) == winner { GREEN } else { LIGHTGRAY });
        scene.fonts.text.draw(&ui.screen, &line, vec2(area.x + 30., area.y + 80. + i as f32 * 28.), ink);
    }
    let button = |x: f32| Rect::new(area.x + x, area.y + 325., 200., 34.);
    let look = text_button(ui, scene, "end_ok", button(60.), "Look at the map (Esc)");
    let leave = text_button(ui, scene, "end_menu", button(300.), "Main menu");
    match (look, leave) {
        (true, _) => Some(WindowOrder::Close),
        (_, true) => Some(WindowOrder::MainMenu),
        _ => None,
    }
}

/// "Red wins in 2 days unless..." for the status line.
pub fn standing_line(state: &GameState) -> String {
    let team_name = |team: u8| {
        state.players.iter().filter(|p| p.team == team).map(|p| color_name(p.color)).collect::<Vec<_>>().join(", ")
    };
    match state.standing {
        Standing::Open => String::new(),
        Standing::Winning { team, days_left } => {
            format!("only {} has towns: victory in {days_left} days", team_name(team))
        }
        Standing::Won { team } => format!("the game is over, {} has won", team_name(team)),
        Standing::NobodyLeft => "the game is over, nobody is left".into(),
    }
}

/// The name of a hero. Only our own test hero has none.
pub fn hero_name(hero: &Hero) -> &str {
    if hero.name.is_empty() { "a hero" } else { &hero.name }
}

/// Members in words, for messages: "Tamara (knight 1, exp 0), 20 crossbowman".
pub fn describe(army: &Army) -> String {
    let member = |s: &Slot| match s {
        Slot::Hero(h) => {
            let class = CLASSES.get(h.current_class()).map_or("hero", |c| c.keyword).replace('_', " ");
            let dead = if h.dead { ", dead" } else { "" };
            format!("{} ({class} {}, exp {}{dead})", hero_name(h), h.level, h.experience)
        }
        Slot::Creatures(c) => format!("{} {}", c.count, KEYWORDS.get(c.creature).unwrap_or(&"?")),
    };
    army.slots.iter().flatten().map(member).collect::<Vec<_>>().join(", ")
}
