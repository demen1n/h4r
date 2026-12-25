//! The spell book of a hero and the book of a mage guild, with the game's own pictures
//! (`dialog.spell_book`, `dialog.mage_guild.book`). They only show: spells can't be cast yet.

use h4_formats::archive::Resources;
use h4_rules::magic::{self, SpellInfo, LEVELS};
use h4_rules::spells::KEYWORDS;
use h4_state::army::{ArmyId, Slot};
use h4_state::map::{Content, ObjectId};
use h4_ui::{Align, Button, ButtonLook, Ink, Layers, Ui};
use macroquad::prelude::{vec2, Color, Rect, Vec2, WHITE};

use crate::texts::Texts;
use crate::windows::{Scene, WindowOrder};

const SIZE: Vec2 = vec2(800., 600.);
/// Behind the description of a spell.
const NOTE: Color = Color::new(0.09, 0.07, 0.05, 0.95);

/// The schools as the pictures and texts call them, in the order of the town types.
const SCHOOLS: [&str; 5] = ["Life", "Order", "Death", "Chaos", "Nature"];

/// Bookmarks of the spell book, by number: all spells, a school (its number plus one), or by use.
pub const BOOKMARKS: [&str; 8] = ["All", "Life", "Order", "Death", "Chaos", "Nature", "Combat", "Adventure"];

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

/// The spell under the mouse and on which side of the book it is.
type Hovered = Option<(u8, bool)>;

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
        let corner = corner_of(ui);
        for part in ["Left", "Top", "Right", "Bottom", "Background"] {
            self.book.draw(&ui.screen, part, corner);
        }

        let infos = &scene.tables.spells;
        let shown = |info: &SpellInfo| match bookmark {
            0 => true,
            6 => info.in_battle,
            7 => info.on_map,
            school => info.school == Some(school - 1),
        };
        let known: Vec<u8> =
            magic::in_order(&hero.spells, infos).into_iter().filter(|&s| shown(&infos[usize::from(s)])).collect();
        let last_page = known.len().saturating_sub(1) / ON_PAGE;
        let page = page.min(last_page);

        let mut order = None;
        let mut hovered = None;
        for (i, &spell) in known.iter().skip(page * ON_PAGE).take(ON_PAGE).enumerate() {
            // the left page is filled first, row by row
            let (side, place) = (i / 6, i % 6);
            let at = corner + vec2(COLUMNS[side * 2 + place % 2], ROWS[place / 2]);
            if self.show_known(spell, &infos[usize::from(spell)], at, scene, ui) {
                hovered = Some((spell, side == 0));
            }
        }

        self.book.draw(&ui.screen, "Header_Background", corner);
        if let Some(header) = self.book.place("header") {
            scene.fonts.text.draw_centered(&ui.screen, &hero.name, header.offset(corner), Ink::RAISED);
        }
        self.book.draw(&ui.screen, "Points_Frame", corner);
        if let Some(points) = self.book.place("Points_Frame") {
            let text = format!("{}/{}", hero.spell_points, magic::most_points(hero));
            scene.fonts.text.draw_centered(&ui.screen, &text, points.offset(corner), Ink::light(WHITE));
        }

        let mut hint = None;
        for (i, name) in BOOKMARKS.into_iter().enumerate() {
            let (hovered, clicked) = self.bookmark(name, i == bookmark, corner, ui);
            if hovered {
                hint = self.texts.help("spellbook", name);
            }
            if clicked {
                order = Some(WindowOrder::Choose(i));
            }
        }
        if page > 0 && self.bookmark("Back", false, corner, ui).1 {
            order = Some(WindowOrder::TurnTo(page - 1));
        }
        if page < last_page && self.bookmark("Forward", false, corner, ui).1 {
            order = Some(WindowOrder::TurnTo(page + 1));
        }
        if self.bookmark("Done", false, corner, ui).1 {
            order = Some(WindowOrder::OtherPage);
        }
        if let Some(hint) = hint {
            let area = Rect::new(corner.x + 90., corner.y + 470., 270., 60.);
            note(&hint.name, area, scene, ui);
        }
        self.describe(hovered, corner, scene, ui);
        order
    }

    /// One spell in the book: its picture, price and name. Tells whether the mouse is over it.
    fn show_known(&self, spell: u8, info: &SpellInfo, at: Vec2, scene: &Scene, ui: &mut Ui) -> bool {
        // the window describes the first place of the page; all others are the same
        let first = at - vec2(COLUMNS[0], ROWS[0]);
        self.book.draw(&ui.screen, "Name_Background", first);
        self.book.draw(&ui.screen, "Cost_Background", first);
        self.draw_spell(spell, info, at - vec2(4., 4.), ui);
        if let Some(cost) = self.book.place("cost") {
            scene.fonts.text.draw_centered(&ui.screen, &info.cost.to_string(), cost.offset(first), Ink::RAISED);
        }
        if let Some(name) = self.book.place("name") {
            scene.fonts.text.draw_centered(&ui.screen, &info.name, name.offset(first), Ink::RAISED);
        }
        ui.clickable(("known_spell", usize::from(spell)), Rect::new(at.x - 4., at.y - 4., 145., 124.)).hovered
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
                    hovered = Some((spell, place.x < SIZE.x / 2.));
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
        self.describe(hovered, corner, scene, ui);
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
    fn describe(&self, hovered: Hovered, corner: Vec2, scene: &Scene, ui: &Ui) {
        let Some((spell, left)) = hovered else { return };
        let Some(info) = scene.tables.spells.get(usize::from(spell)) else { return };
        let x = if left { 425. } else { 80. };
        let text = format!("{}\nlevel {}, {} spell points\n\n{}", info.name, info.level, info.cost, info.description);
        note(&text, Rect::new(corner.x + x, corner.y + 150., 290., 260.), scene, ui);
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

fn note(text: &str, area: Rect, scene: &Scene, ui: &Ui) {
    ui.screen.fill(area, NOTE);
    let inner = Rect::new(area.x + 10., area.y + 8., area.w - 20., area.h - 16.);
    scene.fonts.text.draw_in(&ui.screen, text, inner, Align::Left, Ink::light(WHITE));
}
