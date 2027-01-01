//! Text in the game's fonts ([`h4_formats::font`]).
//!
//! The letters and their shadows are put into one texture, white; drawing tints them, so one
//! font serves for any color.

use h4_formats::archive::Resources;
use h4_formats::cp1251;
use h4_formats::font::{opacity, Font, Glyph};
use macroquad::prelude::*;

use crate::Screen;

/// Width of the texture with the letters. Its height follows from the font.
const SHEET_WIDTH: i32 = 512;

/// The game's fonts for texts of a given height: (from this height on, name). The table is at
/// VA `0xa85030`, the names at `0xa850a8`; the heights are a little off the real ones.
const BY_HEIGHT: [(u32, &str); 15] = [
    (9, "small fonts5"),
    (11, "small fonts6"),
    (12, "prose_antique.12"),
    (14, "prose_antique.14"),
    (16, "prose_antique.16"),
    (18, "prose_antique.18"),
    (20, "prose_antique.20"),
    (23, "prose_antique.22"),
    (25, "prose_antique.24"),
    (27, "prose_antique.26"),
    (29, "prose_antique.28"),
    (30, "prose_antique.30"),
    (33, "prose_antique.32"),
    (34, "prose_antique.34"),
    (36, "prose_antique.36"),
];

/// The font the game takes for a text that should be `height` units high: the largest one
/// that is not above it (rva `475de0`).
pub fn font_for_height(height: u32) -> &'static str {
    let (_, smallest) = BY_HEIGHT[0];
    BY_HEIGHT.into_iter().rev().find(|&(h, _)| h <= height).map_or(smallest, |(_, name)| name)
}

/// Colors of a text.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ink {
    pub color: Color,
    /// `None`: no shadow.
    pub shadow: Option<Color>,
}

impl Ink {
    /// Light text for dark backgrounds, with a black shadow.
    pub const fn light(color: Color) -> Ink {
        Ink { color, shadow: Some(BLACK) }
    }

    /// Black text on the game's parchment. In its larger texts the letters have a light
    /// shadow (rva `2a9c30`: 200 of 255).
    pub const PLAIN: Ink = Ink { color: BLACK, shadow: None };
    pub const RAISED: Ink = Ink { color: BLACK, shadow: Some(Color::new(200. / 255., 200. / 255., 200. / 255., 1.)) };
}

/// Where the lines of a text go within its rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct TextFont {
    pub font: Font,
    sheet: Texture2D,
    places: Vec<Place>,
}

/// Where the letter and the shadow of a glyph are in the texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    letter: (i32, i32),
    shadow: (i32, i32),
}

impl TextFont {
    /// Load a font by its name in the game, such as `prose_antique.16`.
    pub fn load(res: &Resources, name: &str) -> Result<TextFont, String> {
        let data = res.read(&format!("font.{name}.h4d")).map_err(|e| e.to_string())?;
        let font = Font::read(&data).map_err(|e| format!("font {name}: {e}"))?;
        let (places, height) = arrange(&font.glyphs);
        let pixels = paint(&font.glyphs, &places, height);
        let sheet = Texture2D::from_rgba8(SHEET_WIDTH as u16, height as u16, &pixels);
        // units are whole pixels: smoothing would only blur the letters
        sheet.set_filter(FilterMode::Nearest);
        Ok(TextFont { font, sheet, places })
    }

    pub fn line_height(&self) -> f32 {
        self.font.line_height as f32
    }

    /// Width of one line of text.
    pub fn width(&self, text: &str) -> f32 {
        self.font.width(&cp1251::encode(text)) as f32
    }

    /// How many lines a text takes in an area so wide.
    pub fn lines(&self, text: &str, width: f32) -> usize {
        self.font.wrap(&cp1251::encode(text), width as i32).lines.len()
    }

    /// Draw one line; `at` is its top left corner in units.
    pub fn draw(&self, screen: &Screen, text: &str, at: Vec2, ink: Ink) {
        self.draw_line(screen, &cp1251::encode(text), at, ink);
    }

    /// Draw a text broken into lines that fit the rectangle's width. As in the game, lines
    /// that would reach below the rectangle are left out.
    pub fn draw_in(&self, screen: &Screen, text: &str, area: Rect, align: Align, ink: Ink) {
        let lines = self.font.wrap(&cp1251::encode(text), area.w as i32).lines;
        let fitting = (area.h / self.line_height()) as usize;
        for (i, line) in lines.iter().take(fitting).enumerate() {
            let x = line_start(area.w as i32, self.font.width(line), align) as f32;
            self.draw_line(screen, line, area.point() + vec2(x, i as f32 * self.line_height()), ink);
        }
    }

    /// A text in the middle of a rectangle, both ways. The first line is always shown, even
    /// if the rectangle is a little low for the font.
    pub fn draw_centered(&self, screen: &Screen, text: &str, area: Rect, ink: Ink) {
        let mut lines = self.font.wrap(&cp1251::encode(text), area.w as i32).lines;
        lines.truncate(((area.h / self.line_height()) as usize).max(1));
        let top = area.y + (area.h - lines.len() as f32 * self.line_height()) / 2.;
        for (i, line) in lines.iter().enumerate() {
            let x = area.x + line_start(area.w as i32, self.font.width(line), Align::Center) as f32;
            self.draw_line(screen, line, vec2(x, top + i as f32 * self.line_height()), ink);
        }
    }

    fn draw_line(&self, screen: &Screen, line: &[u8], at: Vec2, ink: Ink) {
        let at = at.round(); // on whole units, to stay sharp
        for (index, x) in self.font.positions(line) {
            let glyph = &self.font.glyphs[index];
            let size = vec2(glyph.width as f32, glyph.height as f32);
            let to = screen.to_window(Rect::new(at.x + x as f32, at.y, size.x, size.y));
            let place = self.places[index];
            let stamp = |(left, top): (i32, i32), color| {
                let source = Rect::new(left as f32, top as f32, size.x, size.y);
                let params = DrawTextureParams { dest_size: Some(to.size()), source: Some(source), ..Default::default() };
                draw_texture_ex(&self.sheet, to.x, to.y, color, params);
            };
            // glyph by glyph, like the game: a letter's shadow can fall on the one before it
            if let Some(shadow) = ink.shadow {
                stamp(place.shadow, shadow);
            }
            stamp(place.letter, ink.color);
        }
    }
}

/// Where a line starts in `width` columns (rva `486e60`); one that is too long starts at
/// the left edge.
fn line_start(width: i32, line: i32, align: Align) -> i32 {
    let free = (width - line).max(0);
    match align {
        Align::Left => 0,
        Align::Center => free / 2,
        Align::Right => free,
    }
}

/// Places for all glyphs in rows of a sheet, and the sheet's height. An empty column and row
/// between them keep neighbors from showing at the edges.
fn arrange(glyphs: &[Glyph]) -> (Vec<Place>, i32) {
    let (mut x, mut y, mut row_height) = (0, 0, 0);
    let mut put = |g: &Glyph| {
        if x + g.width > SHEET_WIDTH {
            (x, y, row_height) = (0, y + row_height, 0);
        }
        let place = (x, y);
        x += g.width + 1;
        row_height = row_height.max(g.height + 1);
        place
    };
    let places = glyphs.iter().map(|g| Place { letter: put(g), shadow: put(g) }).collect();
    (places, (y + row_height).max(1))
}

/// The sheet's RGBA pixels: white, as opaque as the letters and the shadows are.
fn paint(glyphs: &[Glyph], places: &[Place], height: i32) -> Vec<u8> {
    let mut pixels = [255, 255, 255, 0].repeat((SHEET_WIDTH * height) as usize);
    for (g, place) in glyphs.iter().zip(places) {
        for (i, &p) in g.pixels.iter().enumerate() {
            let (px, py) = (i as i32 % g.width, i as i32 / g.width);
            for ((left, top), level) in [(place.letter, p >> 4), (place.shadow, p & 15)] {
                let at = ((top + py) * SHEET_WIDTH + left + px) as usize;
                pixels[4 * at + 3] = opacity(level);
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_do_not_overlap_in_the_sheet() {
        let glyph = |i: i32| {
            let (width, height) = (1 + i % 30, 20);
            Glyph { width, height, before: 0, after: 0, pixels: vec![0xff; (width * height) as usize] }
        };
        let glyphs: Vec<Glyph> = (0..226).map(glyph).collect();
        let (places, height) = arrange(&glyphs);
        let pixels = paint(&glyphs, &places, height);
        // every pixel of every letter and shadow has one of its own
        let painted = pixels.chunks(4).filter(|p| p[3] == 255).count();
        assert_eq!(painted, glyphs.iter().map(|g| 2 * g.pixels.len()).sum::<usize>());
    }

    #[test]
    fn fonts_by_height() {
        assert_eq!(font_for_height(14), "prose_antique.14");
        assert_eq!(font_for_height(21), "prose_antique.20");
        assert_eq!(font_for_height(1), "small fonts5");
        assert_eq!(font_for_height(99), "prose_antique.36");
    }

    #[test]
    fn lines_are_aligned() {
        assert_eq!(line_start(100, 31, Align::Left), 0);
        assert_eq!(line_start(100, 31, Align::Center), 34);
        assert_eq!(line_start(100, 31, Align::Right), 69);
        assert_eq!(line_start(20, 31, Align::Right), 0);
    }
}
