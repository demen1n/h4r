//! Changing the colours of a picture the way the game does it for frozen and stoned units.
//!
//! The game goes through hue, saturation and value in whole numbers: a hue is 0..768 (red 0,
//! green 256, blue 512), the other two 0..=255 (`348460`, `3480a0`, `3480e0`, `348160`,
//! `3482f0`; `decomp/spell_animation.md`).

/// What to do with every colour of a picture. 256 is "as it is" for the last two; less takes
/// away, more brings closer to the full 255.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recolor {
    /// Give everything this hue.
    pub hue: Option<i32>,
    pub saturation: i32,
    pub brightness: i32,
}

impl Recolor {
    /// How a frozen unit looks in the end (`4794a0`): light blue all over.
    pub const FROZEN: Recolor = Recolor { hue: Some(430), saturation: 400, brightness: 500 };
    /// A unit turning to stone (`479140`): grey.
    pub const STONE: Recolor = Recolor { hue: None, saturation: 0, brightness: 256 };

    /// The new colour for this one.
    pub fn apply(&self, [r, g, b]: [u8; 3]) -> [u8; 3] {
        let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
        let value = r.max(g).max(b);
        let spread = value - r.min(g).min(b);
        let saturation = if value == 0 { 0 } else { spread * 255 / value };
        let own_hue = if spread == 0 {
            0
        } else if b == value {
            ((r - g) * 128 / spread + 512) % 768
        } else if g == value {
            (b - r) * 128 / spread + 256
        } else {
            ((g - b) * 128 / spread).rem_euclid(768)
        };
        let hue = self.hue.unwrap_or(own_hue);
        let (value, saturation) = (scale(value, self.brightness), scale(saturation, self.saturation));

        // Back again: the strongest colour is `value`, the weakest is `low`, and the third is
        // on its way from one to the other within a sixth of the circle.
        let spread = saturation * value / 255;
        let low = value - spread;
        let rising = |start: i32| low + (((hue - start) * spread) >> 7);
        let falling = |end: i32| low - (((hue - end) * spread) >> 7);
        let rgb = match hue >> 7 {
            0 => [value, rising(0), low],
            1 => [falling(256), value, low],
            2 => [low, value, rising(256)],
            3 => [low, falling(512), value],
            4 => [rising(512), low, value],
            _ => [value, low, falling(768)],
        };
        rgb.map(|c| c.clamp(0, 255) as u8)
    }
}

/// `by` / 256 of a number up to 255, or of what it lacks to 255 the other way round.
fn scale(number: i32, by: i32) -> i32 {
    if by <= 256 {
        (number * by) >> 8
    } else {
        255 - (255 - number) * 256 / by
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unchanged_colours_stay_almost_the_same() {
        let same = Recolor { hue: None, saturation: 256, brightness: 256 };
        for color in [[0, 0, 0], [255, 255, 255], [200, 30, 60], [20, 180, 90], [17, 16, 90], [90, 80, 10]] {
            let back = same.apply(color);
            for (a, b) in color.iter().zip(back) {
                assert!(a.abs_diff(b) <= 2, "{color:?} became {back:?}");
            }
        }
    }

    #[test]
    fn stone_is_grey_and_ice_is_blue() {
        let [r, g, b] = Recolor::STONE.apply([200, 30, 60]);
        assert_eq!((r, g, b), (200, 200, 200));
        let [r, g, b] = Recolor::FROZEN.apply([200, 30, 60]);
        assert!(r < g && g < b);
    }
}
