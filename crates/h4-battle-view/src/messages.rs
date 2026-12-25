//! Numbers over the units: damage, deaths, healing. Each has a picture beside it and the
//! color of the unit's player, and floats away for two seconds (`decomp/battle_messages.md`).

use h4_formats::archive::Resources;
use h4_rules::battle::Side;
use h4_ui::{font_for_height, Ink, Layers, Screen, TextFont};
use macroquad::prelude::*;

use crate::labels::overlap;
use crate::playback::{Icon, Message};

/// 3 s divided by the combat speed of 150% (`166010`).
const SECONDS: f32 = 2.;
/// Once in this time a message moves a pixel up and a pixel to the left.
const MOVE_SECONDS: f32 = 0.1;
/// The font on the field in its full size (1180 pixels / 29.5).
const FONT_HEIGHT: f32 = 40.;

/// The color of a player's messages (`1f6fd0`), brighter than that of the plates.
fn color_of(player: &str) -> Color {
    let (r, g, b) = match player.to_lowercase().as_str() {
        "red" => (0xff, 0x00, 0x00),
        "blue" => (0x20, 0x3e, 0xff),
        "green" => (0x64, 0xff, 0x30),
        "orange" => (0xff, 0xa0, 0x21),
        "purple" => (0xff, 0x27, 0xff),
        "teal" => (0x03, 0xd9, 0xff),
        _ => (0xd9, 0xd9, 0xd9),
    };
    Color::from_rgba(r, g, b, 255)
}

fn picture_of(icon: Icon) -> &'static str {
    match icon {
        Icon::Damage => "damage",
        Icon::LuckyDamage => "good_luck",
        Icon::UnluckyDamage => "bad_luck",
        Icon::Deaths => "death",
        Icon::Healing => "heal",
        Icon::Stoned => "stoned",
    }
}

/// A line of a message, placed from the message's corner.
struct Line {
    text: String,
    text_at: Vec2,
    picture: &'static str,
    picture_at: Rect,
}

struct Floating {
    lines: Vec<Line>,
    color: Color,
    /// Where it appeared, in units.
    area: Rect,
    /// The game doesn't move those that would leave the field.
    moves: bool,
    clock: f32,
}

impl Floating {
    fn new(area: Rect, lines: Vec<Line>, color: Color) -> Floating {
        let way = (SECONDS / MOVE_SECONDS).round();
        Floating { lines, color, area, moves: area.x >= way && area.y >= way, clock: 0. }
    }

    /// Where it is now.
    fn area(&self) -> Rect {
        let moved = if self.moves { (self.clock / MOVE_SECONDS).floor() } else { 0. };
        self.area.offset(vec2(-moved, -moved))
    }
}

/// The messages on the field.
pub struct Messages {
    pictures: Layers,
    colors: [Color; 2],
    /// The font last used and its name. It depends on how large the field is shown.
    font: Option<(&'static str, TextFont)>,
    floating: Vec<Floating>,
}

impl Messages {
    /// `colors`: the names of the players' colors, the attacker's first.
    pub fn load(res: &Resources, colors: [&str; 2]) -> Result<Messages, String> {
        let pictures = Layers::load(res, "icons.combat_messages")?;
        Ok(Messages { pictures, colors: colors.map(color_of), font: None, floating: Vec::new() })
    }

    pub fn update(&mut self, dt: f32) {
        for message in &mut self.floating {
            message.clock += dt;
        }
        self.floating.retain(|message| message.clock < SECONDS);
    }

    /// Show a message. `head`: the point the unit's height reaches, in units; `scale`: how
    /// large the field is shown, 1 for its full size.
    pub fn add(&mut self, res: &Resources, message: Message, side: Side, head: Vec2, scale: f32) {
        let name = font_for_height((FONT_HEIGHT * scale) as u32);
        if self.font.as_ref().is_none_or(|(loaded, _)| *loaded != name) {
            match TextFont::load(res, name) {
                Ok(font) => self.font = Some((name, font)),
                Err(e) => return log::error!("no messages over the units: {e}"),
            }
        }
        let Some((_, font)) = &self.font else { return };
        let place = |name: &str| self.pictures.place(name).unwrap_or_default();
        let (lines, size) = arrange(&message.lines, scale, font.line_height(), |text| font.width(text), place);
        let color = match side {
            Side::Attacker => self.colors[0],
            Side::Defender => self.colors[1],
        };
        let taken: Vec<Rect> = self.floating.iter().map(Floating::area).collect();
        let area = make_room(Rect::new(head.x, head.y, size.x, size.y), &taken);
        self.floating.push(Floating::new(area, lines, color));
    }

    pub fn draw(&self, screen: &Screen) {
        let Some((_, font)) = &self.font else { return };
        for message in &self.floating {
            let corner = message.area().point().round();
            for line in &message.lines {
                font.draw(screen, &line.text, corner + line.text_at, Ink::light(message.color));
                let Some(place) = self.pictures.place(line.picture) else { continue };
                let whole = Rect::new(0., 0., place.w, place.h);
                self.pictures.draw_resized(screen, line.picture, whole, line.picture_at.offset(corner));
            }
        }
    }
}

/// Lay out the lines (`166010`, `1664d0`): each number is followed by its picture, the second
/// number ends where the first does. Returns them with the size of the whole message.
fn arrange(
    lines: &[(Icon, i32)],
    scale: f32,
    line_height: f32,
    width: impl Fn(&str) -> f32,
    place: impl Fn(&str) -> Rect,
) -> (Vec<Line>, Vec2) {
    let mut placed: Vec<Line> = Vec::new();
    let mut size = Vec2::ZERO;
    let mut first_ends = 0.;
    for (i, &(icon, number)) in lines.iter().enumerate() {
        let text = number.to_string();
        let own = width(&text);
        if i == 0 {
            first_ends = own;
        }
        let text_at = vec2((first_ends - own).max(0.), i as f32 * line_height);
        let picture = picture_of(icon);
        let place = place(picture);
        let picture_at = Rect::new(
            text_at.x + own + place.x * scale,
            text_at.y + place.y * scale,
            place.w * scale,
            place.h * scale,
        );
        size = size.max(vec2(picture_at.right(), picture_at.bottom().max(text_at.y + line_height)));
        placed.push(Line { text, text_at, picture, picture_at });
    }
    (placed, size)
}

/// Move a new message onto the screen and below those already there (`166cd0`).
fn make_room(mut area: Rect, taken: &[Rect]) -> Rect {
    (area.x, area.y) = (area.x.max(0.), area.y.max(0.));
    while let Some(other) = taken.iter().find(|other| overlap(&area, other)) {
        area.y = other.bottom();
    }
    area
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_numbers_end_at_the_same_place() {
        let place = |_: &str| Rect::new(2., 4., 30., 20.);
        let lines = [(Icon::Damage, 125), (Icon::Deaths, 7)];
        let (placed, size) = arrange(&lines, 0.5, 20., |text| text.len() as f32 * 10., place);
        assert_eq!((placed[0].text_at, placed[1].text_at), (vec2(0., 0.), vec2(20., 20.)));
        assert_eq!(placed[1].picture_at, Rect::new(31., 22., 15., 10.));
        assert_eq!(size, vec2(46., 40.));
        // a longer second number starts at the edge
        let (placed, _) = arrange(&[(Icon::Damage, 1), (Icon::Deaths, 100)], 1., 20., |t| t.len() as f32, place);
        assert_eq!(placed[1].text_at.x, 0.);
    }

    #[test]
    fn a_message_floats_up_and_to_the_left_unless_it_would_leave() {
        let mut message = Floating::new(Rect::new(100., 100., 40., 20.), Vec::new(), WHITE);
        message.clock = 0.55;
        assert_eq!(message.area().point(), vec2(95., 95.));
        let mut message = Floating::new(Rect::new(100., 10., 40., 20.), Vec::new(), WHITE);
        message.clock = 0.55;
        assert_eq!(message.area().point(), vec2(100., 10.));
    }

    #[test]
    fn a_new_message_goes_below_the_others() {
        let area = Rect::new(10., -5., 40., 20.);
        assert_eq!(make_room(area, &[]).y, 0.);
        assert_eq!(make_room(area, &[Rect::new(0., 0., 40., 20.), Rect::new(0., 25., 40., 20.)]).y, 45.);
    }
}
