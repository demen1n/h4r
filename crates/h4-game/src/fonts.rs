//! The fonts of the game's texts, and the look of the plain text bands that stand in for the
//! original's panels (#114, #115) for now.

use h4_formats::archive::Resources;
use h4_ui::{Ink, Screen, TextFont};
use macroquad::prelude::{Color, Rect};

/// Behind text that lies over a picture.
pub const BAND: Color = Color::new(0., 0., 0., 0.55);
/// Space between the edge of the window and a text, in interface units.
pub const MARGIN: f32 = 12.;

/// The original's usual typeface in the sizes used here. Which size the game takes for
/// which text isn't known yet.
pub struct Fonts {
    pub title: TextFont,
    pub text: TextFont,
}

impl Fonts {
    pub fn load(res: &Resources) -> Result<Fonts, String> {
        Ok(Fonts {
            title: TextFont::load(res, "prose_antique.20")?,
            text: TextFont::load(res, "prose_antique.16")?,
        })
    }
}

/// One line in the middle of its place, in a font of this height, or a smaller one if the place
/// is too narrow for it. `fonts`: the largest first.
pub fn write_fitting(fonts: &[TextFont], screen: &Screen, text: &str, place: Rect, height: f32, ink: Ink) {
    let fits = |font: &&TextFont| font.line_height() <= height + 2. && font.width(text) <= place.w;
    if let Some(font) = fonts.iter().find(fits).or(fonts.last()) {
        font.draw_centered(screen, text, place, ink);
    }
}
