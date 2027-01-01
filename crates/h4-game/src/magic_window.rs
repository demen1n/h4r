//! The spell book of a hero and the book of a mage guild, with the game's own pictures
//! (`dialog.spell_book`, `dialog.mage_guild.book`). A spell for the map or for the battle is
//! chosen here ([`MagicWindow::show_book`], [`MagicWindow::open_book`]).

use h4_formats::archive::Resources;
use h4_rules::magic::{self, SpellInfo, LEVELS};
use h4_rules::map_magic;
use h4_rules::spells::KEYWORDS;
use h4_state::army::{ArmyId, Slot};
use h4_state::map::{Content, ObjectId};
use h4_ui::{Align, Button, ButtonLook, Ink, Layers, Response, Ui};
use macroquad::prelude::{vec2, Color, Rect, Vec2, WHITE};

use crate::fonts::Fonts;
use crate::play::map_spells::can_cast;
use crate::texts::Texts;
use crate::windows::{Scene, WindowOrder};

const SIZE: Vec2 = vec2(800., 600.);
/// Over the picture of a spell that can't be cast now.
const UNUSABLE: Color = Color::new(0., 0., 0., 0.55);
/// Behind the description of a spell.
const NOTE: Color = Color::new(0.09, 0.07, 0.05, 0.95);

/// The schools as the pictures and texts call them, in the order of the town types.
const SCHOOLS: [&str; 5] = ["Life", "Order", "Death", "Chaos", "Nature"];

/// Bookmarks of the spell book, by number: all spells, a school (its number plus one), or by use.
pub const BOOKMARKS: [&str; 8] = ["All", "Life", "Order", "Death", "Chaos", "Nature", "Combat", "Adventure"];

/// The number of the last one, where the book opens for a spell on the map.
pub const ADVENTURE: usize = 7;

/// Where a page of the spell book has its spells: two columns of three on each side.
const COLUMNS: [f32; 4] = [74., 238., 407., 571.];
const ROWS: [f32; 3] = [142., 272., 404.];
const ON_PAGE: usize = COLUMNS.len() * ROWS.len();

/// The places for spells of each level on the pages of a guild's book.
const GUILD_PLACES: [usize; LEVELS] = [7, 7, 6, 4, 3];

pub struct MagicWindow {
    book: Layers,
    guild: Layers,
    frames: Layers,
    /// Pictures of spells by school.
    spells: Vec<Layers>,
    close: Button,
    last: Button,
    next: Button,
    texts: Texts,
}

/// Whose book it is and what is in it.
pub struct Book<'a> {
    pub owner: &'a str,
    /// Spell points: now and at most.
    pub points: (i32, i32),
    pub known: &'a [u8],
}

/// What a spell is for the one who holds the book.
pub struct Facts {
    pub cost: i32,
    pub usable: bool,
    /// Damage and the like; 0 if there is nothing to tell.
    pub power: i32,
}

/// What everything in a book is written with and about.
pub struct Paper<'a> {
    pub fonts: &'a Fonts,
    /// By spell number.
    pub spells: &'a [SpellInfo],
}

/// A click in an open book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookClick {
    Bookmark(usize),
    Page(usize),
    Spell(u8),
    Close,
}

/// The spell under the mouse and whether it is on the left side of the book.
type Hovered = Option<(u8, Facts, bool)>;

impl MagicWindow {
    pub fn load(res: &Resources) -> Result<MagicWindow, String> {
        let spells = SCHOOLS.iter().map(|s| Layers::load(res, &format!("icons.spells.{}.52", s.to_lowercase())));
        Ok(MagicWindow {
            book: Layers::load(res, "dialog.spell_book")?,
            guild: Layers::load(res, "dialog.mage_guild.book")?,
            frames: Layers::load(res, "icons.spell_frames")?,
            spells: spells.collect::<Result<_, _>>()?,
            close: Button::load(res, "mage_guild.close")?,
            last: Button::load(res, "mage_guild.last_spell")?,
            next: Button::load(res, "mage_guild.next_spell")?,
            texts: Texts::load(res)?,
        })
    }

    /// The spells a hero knows. `bookmark` is a number of [`BOOKMARKS`], `page` a pair of pages.
    pub fn show_book(
        &self,
        (army, slot): (ArmyId, usize),
        (bookmark, page): (usize, usize),
        scene: &Scene,
        ui: &mut Ui,
    ) -> Option<WindowOrder> {
        let Some(Slot::Hero(hero)) = scene.state.army(army)?.army.slots.get(slot)? else { return None };
        let paper = Paper { fonts: scene.fonts, spells: &scene.tables.spells };
        let known: Vec<u8> = hero.spells.iter().copied().collect();
        let book = Book { owner: &hero.name, points: (hero.spell_points, magic::most_points(hero)), known: &known };
        let owner = scene.state.army(army)?.owner;
        let facts = |spell: u8| {
            let info = &paper.spells[usize::from(spell)];
            let usable = can_cast(scene.state, scene.tables, scene.eyes, (army, slot), spell).is_ok();
            // the strength of spells for a battle is told there
            let power = match spell {
                map_magic::REGENERATION => 0, // on the map it heals everything
                _ if info.on_map && info.record.base > 0 => map_magic::power(scene.state, owner, hero, spell, scene.tables),
                _ => 0,
            };
            Facts { cost: map_magic::cost(hero, spell, scene.tables), usable, power }
        };
        match self.open_book(&book, (bookmark, page), &facts, &paper, ui)? {
            BookClick::Bookmark(i) => Some(WindowOrder::Choose(i)),
            BookClick::Page(page) => Some(WindowOrder::TurnTo(page)),
            BookClick::Close => Some(WindowOrder::OtherPage),
            BookClick::Spell(spell) => Some(WindowOrder::Cast(spell)),
        }
    }

    /// Show an open book and say what was clicked in it.
    pub fn open_book(
        &self,
        book: &Book,
        (bookmark, page): (usize, usize),
        facts: &dyn Fn(u8) -> Facts,
        paper: &Paper,
        ui: &mut Ui,
    ) -> Option<BookClick> {
        let corner = corner_of(ui);
        for part in ["Left", "Top", "Right", "Bottom", "Background"] {
            self.book.draw(&ui.screen, part, corner);
        }

        let infos = paper.spells;
        let shown = |info: &SpellInfo| match bookmark {
            0 => true,
            6 => info.in_battle,
            7 => info.on_map,
            school => info.school == Some(school - 1),
        };
        let known = magic::in_order(&book.known.iter().copied().collect(), infos);
        let known: Vec<u8> = known.into_iter().filter(|&s| shown(&infos[usize::from(s)])).collect();
        let last_page = known.len().saturating_sub(1) / ON_PAGE;
        let page = page.min(last_page);

        let mut order = None;
        let mut hovered = None;
        for (i, &spell) in known.iter().skip(page * ON_PAGE).take(ON_PAGE).enumerate() {
            // the left page is filled first, row by row
            let (side, place) = (i / 6, i % 6);
            let at = corner + vec2(COLUMNS[side * 2 + place % 2], ROWS[place / 2]);
            let response = self.show_known(spell, &facts(spell), at, paper, ui);
            if response.hovered {
                hovered = Some((spell, side == 0));
            }
            if response.clicked {
                order = Some(BookClick::Spell(spell));
            }
        }

        self.book.draw(&ui.screen, "Header_Background", corner);
        if let Some(header) = self.book.place("header") {
            paper.fonts.text.draw_centered(&ui.screen, book.owner, header.offset(corner), Ink::RAISED);
        }
        self.book.draw(&ui.screen, "Points_Frame", corner);
        if let Some(points) = self.book.place("Points_Frame") {
            let text = format!("{}/{}", book.points.0, book.points.1);
            paper.fonts.text.draw_centered(&ui.screen, &text, points.offset(corner), Ink::light(WHITE));
        }

        let mut hint = None;
        for (i, name) in BOOKMARKS.into_iter().enumerate() {
            let (hovered, clicked) = self.bookmark(name, i == bookmark, corner, ui);
            if hovered {
                hint = self.texts.help("spellbook", name);
            }
            if clicked {
                order = Some(BookClick::Bookmark(i));
            }
        }
        if page > 0 && self.bookmark("Back", false, corner, ui).1 {
            order = Some(BookClick::Page(page - 1));
        }
        if page < last_page && self.bookmark("Forward", false, corner, ui).1 {
            order = Some(BookClick::Page(page + 1));
        }
        if self.bookmark("Done", false, corner, ui).1 {
            order = Some(BookClick::Close);
        }
        if let Some(hint) = hint {
            let area = Rect::new(corner.x + 90., corner.y + 470., 270., 60.);
            note(&hint.name, area, paper, ui);
        }
        self.describe(hovered.map(|(spell, left)| (spell, facts(spell), left)), corner, paper, ui);
        order
    }

    /// One spell in the book: its picture, price and name. One that can't be used is dark.
    fn show_known(&self, spell: u8, facts: &Facts, at: Vec2, paper: &Paper, ui: &mut Ui) -> Response {
        let info = &paper.spells[usize::from(spell)];
        // the window describes the first place of the page; all others are the same
        let first = at - vec2(COLUMNS[0], ROWS[0]);
        self.book.draw(&ui.screen, "Name_Background", first);
        self.book.draw(&ui.screen, "Cost_Background", first);
        self.draw_spell(spell, info, at - vec2(4., 4.), ui);
        if !facts.usable {
            ui.screen.fill(Rect::new(at.x - 4., at.y - 4., 60., 60.), UNUSABLE);
        }
        if let Some(cost) = self.book.place("cost") {
            paper.fonts.text.draw_centered(&ui.screen, &facts.cost.to_string(), cost.offset(first), Ink::RAISED);
        }
        if let Some(name) = self.book.place("name") {
            paper.fonts.text.draw_centered(&ui.screen, &info.name, name.offset(first), Ink::RAISED);
        }
        ui.clickable(("known_spell", usize::from(spell)), Rect::new(at.x - 4., at.y - 4., 145., 124.))
    }

    /// A button of the book, whose pictures lie in the window itself. Tells whether the mouse
    /// is over it and whether it was clicked.
    fn bookmark(&self, name: &'static str, chosen: bool, corner: Vec2, ui: &mut Ui) -> (bool, bool) {
        let Some(place) = self.book.place(&format!("{name}_Released")) else { return (false, false) };
        let (look, clicked) = ui.button(name, place.offset(corner), true);
        let suffix = match look {
            ButtonLook::Pressed => "Pressed",
            ButtonLook::Highlighted => "Highlighted",
            _ if chosen => "Highlighted",
            _ => "Released",
        };
        self.book.draw(&ui.screen, &format!("{name}_{suffix}"), corner);
        (look == ButtonLook::Highlighted, clicked)
    }

    /// The spells a town teaches now. The book has two pairs of pages: levels 1 and 2, then
    /// 3, 4 and 5.
    pub fn show_guild(&self, town: ObjectId, page: usize, scene: &Scene, ui: &mut Ui) -> Option<WindowOrder> {
        let Content::Town(t) = &scene.state.object(town)?.content else { return None };
        let corner = corner_of(ui);
        self.guild.draw(&ui.screen, "Book_Pages", corner);
        let infos = &scene.tables.spells;
        let open = magic::open_spells(t, magic::has_order_grail(scene.state, town), infos);
        let paper = Paper { fonts: scene.fonts, spells: infos };
        let mut order = None;
        let mut hovered = None;
        let levels = if page == 0 { 1..=2 } else { 3..=LEVELS };
        for level in levels {
            // Level 3 is on the left like level 1, and level 4 on the right like level 2.
            let background = ["Level_1_Spells_Background", "Level_2_Spells_Background"][(level + 1) % 2];
            let background = if level == LEVELS { "Level_5_Spells_Background" } else { background };
            self.guild.draw(&ui.screen, background, corner);
            if let Some(title) = self.guild.place(&format!("level_{level}_spells")) {
                scene.fonts.text.draw_centered(&ui.screen, &format!("Level {level}"), title.offset(corner), Ink::RAISED);
            }
            let spells = open.iter().filter(|&&s| infos.get(usize::from(s)).is_some_and(|i| i.level == level));
            for (i, &spell) in spells.take(GUILD_PLACES[level - 1]).enumerate() {
                let Some(place) = self.guild.place(&format!("level_{level}_frame_{}", i + 1)) else { continue };
                let (at, info) = (place.point() + corner, &infos[usize::from(spell)]);
                self.draw_spell(spell, info, at, ui);
                // the window has a place only for the name of the first spell; ours is a little
                // wider, for the long names
                let name = Rect::new(at.x - 32., at.y + 63., 125., 42.);
                scene.fonts.text.draw_in(&ui.screen, &info.name, name, Align::Center, Ink::RAISED);
                if ui.clickable(("guild_spell", usize::from(spell)), Rect::new(at.x, at.y, 60., 60.)).hovered {
                    let facts = Facts { cost: info.cost, usable: true, power: 0 };
                    hovered = Some((spell, facts, place.x < SIZE.x / 2.));
                }
            }
        }
        let (button, place, to) = if page == 0 { (&self.next, "Next_Page", 1) } else { (&self.last, "Previous_Page", 0) };
        if show_button(button, "guild_page", self.guild.place(place)?, corner, ui) {
            order = Some(WindowOrder::TurnTo(to));
        }
        if show_button(&self.close, "guild_close", self.guild.place("close_button")?, corner, ui) {
            order = Some(WindowOrder::OtherPage);
        }
        self.describe(hovered, corner, &paper, ui);
        order
    }

    /// The picture of a spell in the frame of its school.
    fn draw_spell(&self, spell: u8, info: &SpellInfo, at: Vec2, ui: &Ui) {
        let (Some(school), Some(keyword)) = (info.school, KEYWORDS.get(usize::from(spell))) else { return };
        if let (Some(pictures), Some(name)) = (self.spells.get(school), SCHOOLS.get(school)) {
            pictures.draw(&ui.screen, keyword, at + vec2(4., 4.));
            self.frames.draw(&ui.screen, name, at);
        }
    }

    /// What the spell under the mouse does, on the other side of the book.
    fn describe(&self, hovered: Hovered, corner: Vec2, paper: &Paper, ui: &Ui) {
        let Some((spell, facts, left)) = hovered else { return };
        let Some(info) = paper.spells.get(usize::from(spell)) else { return };
        let x = if left { 425. } else { 80. };
        let strength = if facts.power > 0 { format!(", strength {}", facts.power) } else { String::new() };
        let text = format!(
            "{}\nlevel {}, {} spell points{strength}\n\n{}",
            info.name, info.level, facts.cost, info.description
        );
        note(&text, Rect::new(corner.x + x, corner.y + 150., 290., 260.), paper, ui);
    }
}

fn corner_of(ui: &Ui) -> Vec2 {
    ((ui.screen.size - SIZE) / 2.).max(Vec2::ZERO).floor()
}

fn show_button(button: &Button, id: &'static str, place: Rect, corner: Vec2, ui: &mut Ui) -> bool {
    let at = place.point() + corner;
    let (look, clicked) = ui.button(id, button.area(at), true);
    button.draw(&ui.screen, at, look);
    clicked
}

fn note(text: &str, area: Rect, paper: &Paper, ui: &Ui) {
    ui.screen.fill(area, NOTE);
    let inner = Rect::new(area.x + 10., area.y + 8., area.w - 20., area.h - 16.);
    paper.fonts.text.draw_in(&ui.screen, text, inner, Align::Left, Ink::light(WHITE));
}
