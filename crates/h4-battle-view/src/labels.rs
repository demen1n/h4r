//! The plates over the units: a number for a stack, two bars for a hero, in the color of
//! the player. The plate of the unit whose turn it is has an arrow (`decomp/battle_labels.md`).

use h4_formats::archive::Resources;
use h4_rules::battle::Side;
use h4_ui::{font_for_height, Align, Ink, Layers, Screen, TextFont};
use macroquad::prelude::*;

/// The middle of a plate is this much above the unit's height (`201430`).
const ABOVE_UNIT: f32 = 52.;
/// Seconds that one picture of a waving plate is shown.
const FRAME_SECONDS: f32 = 0.1;
/// How many pictures there are of the usual plate and of the one with the arrow.
const FRAMES: usize = 4;
const SELECTED_FRAMES: usize = 8;

/// What a plate tells.
pub enum Content {
    Count(i32),
    /// Of a hero: what is left and how much there can be.
    Bars { health: (i32, i32), spell_points: (i32, i32) },
}

/// One plate to draw.
pub struct Label {
    /// The point of the screen the unit's height reaches, in units.
    pub head: Vec2,
    pub side: Side,
    pub selected: bool,
    pub content: Content,
}

/// The pictures of the plates in one battle.
pub struct Labels {
    attacker: Plate,
    defender: Plate,
    bars: Layers,
    font: TextFont,
}

/// The plates of one color.
struct Plate {
    layers: Layers,
    /// Everything the pictures cover, whichever is shown.
    area: Rect,
    selected_area: Rect,
    text: Rect,
    bars: Vec2,
}

impl Plate {
    fn load(res: &Resources, color: &str) -> Result<Plate, String> {
        let layers = Layers::load(res, &format!("icons.combat_labels.{}", color.to_lowercase()))?;
        let place = |name: &str| layers.place(name).ok_or(format!("the {color} plate has no {name}"));
        let around = |name: fn(usize) -> String, count| {
            let all = (0..count).map(|i| place(&name(i))).collect::<Result<Vec<_>, _>>()?;
            all.into_iter().reduce(|a, b| a.combine_with(b)).ok_or("no pictures".to_string())
        };
        let area = around(usual, FRAMES)?;
        let selected_area = around(selected, SELECTED_FRAMES)?;
        let (text, bars) = (place("text")?, place("health_bar")?.point());
        Ok(Plate { layers, area, selected_area, text, bars })
    }

    fn area(&self, selected: bool) -> Rect {
        if selected { self.selected_area } else { self.area }
    }

    /// Where the pictures' own (0, 0) comes when the plate is over this point.
    fn corner(&self, head: Vec2) -> Vec2 {
        // the game rounds the halves down, and takes the plate without the arrow for both
        (head - vec2(0., ABOVE_UNIT)).round() - (self.area.size() / 2.).floor()
    }
}

fn usual(frame: usize) -> String {
    format!("frame_{}", frame + 1)
}

fn selected(frame: usize) -> String {
    format!("selected_{}", frame + 1)
}

impl Labels {
    /// `colors`: the names of the players' colors, the attacker's first; "gray" for nobody's.
    pub fn load(res: &Resources, colors: [&str; 2]) -> Result<Labels, String> {
        let [attacker, defender] = colors;
        let attacker = Plate::load(res, attacker)?;
        let font = TextFont::load(res, font_for_height(attacker.text.h as u32))?;
        Ok(Labels {
            attacker,
            defender: Plate::load(res, defender)?,
            bars: Layers::load(res, "icons.combat_labels.health")?,
            font,
        })
    }

    /// Draw all plates of the field; `clock` in seconds.
    pub fn draw(&self, screen: &Screen, labels: &[Label], clock: f32) {
        let mut taken = Vec::new();
        for label in labels {
            let plate = match label.side {
                Side::Attacker => &self.attacker,
                Side::Defender => &self.defender,
            };
            let corner = plate.corner(label.head);
            let area = plate.area(label.selected).offset(corner);
            let free = make_room(area, &taken);
            taken.push(free);
            self.draw_one(screen, plate, label, corner + vec2(0., free.y - area.y), clock);
        }
    }

    fn draw_one(&self, screen: &Screen, plate: &Plate, label: &Label, corner: Vec2, clock: f32) {
        let step = (clock / FRAME_SECONDS) as usize;
        let picture = if label.selected { selected(step % SELECTED_FRAMES) } else { usual(step % FRAMES) };
        plate.layers.draw(screen, &picture, corner);
        match label.content {
            Content::Count(count) => {
                let text = short_number(count, |text| self.font.width(text) <= plate.text.w);
                // One line from the top of its place, though the font can be a little higher.
                let area = plate.text.offset(corner);
                let area = Rect { h: area.h.max(self.font.line_height()), ..area };
                self.font.draw_in(screen, &text, area, Align::Center, Ink::light(WHITE));
            }
            Content::Bars { health, spell_points } => {
                let corner = corner + plate.bars;
                self.bars.draw(screen, "background", corner);
                self.draw_bar(screen, "health_bar", health, corner);
                self.draw_bar(screen, "mana_bar", spell_points, corner);
            }
        }
    }

    /// The left part of a bar, as much of it as is left (`200ce0`).
    fn draw_bar(&self, screen: &Screen, name: &str, (left, of): (i32, i32), corner: Vec2) {
        let Some(place) = self.bars.place(name) else { return };
        let of = of.max(1);
        let width = (place.w as i32 * left.clamp(0, of) / of) as f32;
        if width > 0. {
            self.bars.draw_part(screen, name, Rect::new(0., 0., width, place.h), corner + place.point());
        }
    }
}

/// Move a plate down until it is on the screen and covers none of those already there
/// (`1671e0`).
fn make_room(mut plate: Rect, taken: &[Rect]) -> Rect {
    plate.y = plate.y.max(0.);
    while let Some(other) = taken.iter().find(|other| overlap(&plate, other)) {
        plate.y = other.bottom() + 1.;
    }
    plate
}

/// Macroquad's own test also takes rectangles that only touch.
pub(crate) fn overlap(a: &Rect, b: &Rect) -> bool {
    a.left() < b.right() && b.left() < a.right() && a.top() < b.bottom() && b.top() < a.bottom()
}

/// A number that `fits`: 1,234, then 1.2k, then 1k, and so on with millions (`1660`).
fn short_number(number: i32, fits: impl Fn(&str) -> bool) -> String {
    let mut left = number.max(0);
    let mut suffix = "";
    for next in ["k", "M", "G"] {
        let whole = format!("{}{suffix}", grouped(left));
        if left < 1000 || fits(&whole) {
            return whole;
        }
        let tenth = left / 100 % 10;
        left /= 1000;
        suffix = next;
        let with_tenth = format!("{}.{tenth}{suffix}", grouped(left));
        if fits(&with_tenth) {
            return with_tenth;
        }
    }
    format!("{}{suffix}", grouped(left))
}

/// 1234567 as 1,234,567.
fn grouped(number: i32) -> String {
    if number < 1000 {
        return number.to_string();
    }
    format!("{},{:03}", grouped(number / 1000), number % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_numbers_are_shortened_until_they_fit() {
        let short = |number, letters| short_number(number, |text| text.len() <= letters);
        assert_eq!(short(0, 4), "0");
        assert_eq!(short(999, 1), "999"); // nothing shorter to write
        assert_eq!(short(1234, 5), "1,234");
        assert_eq!(short(1234, 4), "1.2k");
        assert_eq!(short(12_345, 4), "12k");
        assert_eq!(short(1_250_000, 4), "1.2M");
        assert_eq!(short(1_002_003, 9), "1,002,003");
    }

    #[test]
    fn a_plate_moves_below_those_in_its_way() {
        let plate = Rect::new(10., 10., 44., 23.);
        assert_eq!(make_room(plate, &[]), plate);
        assert_eq!(make_room(plate, &[Rect::new(54., 10., 44., 23.)]), plate); // side by side
        let lower = make_room(plate, &[Rect::new(20., 40., 44., 23.), Rect::new(0., 0., 44., 23.)]);
        assert_eq!(lower.y, 64.); // out of the way of the second, it met the first
        assert_eq!(make_room(Rect::new(0., -9., 44., 23.), &[]).y, 0.);
    }
}
