//! The mouse in a battle: its picture tells what a click would do and how many turns it
//! takes (`decomp/battle_cursors.md`).

use h4_formats::archive::Resources;
use h4_ui::{Layers, Screen};
use macroquad::prelude::*;

use crate::orders::Pointer;

/// The strike pictures from the angle of the blow, 22.5 degrees each: clockwise, as the
/// attacker's angle grows (`15ebb0`, `16f7a0`). The arrows of a push are named the same
/// (`460be0`).
const STRIKES: [&str; 16] = [
    "northeast",
    "east_northeast",
    "east",
    "east_southeast",
    "southeast",
    "south_southeast",
    "south",
    "south_southwest",
    "southwest",
    "west_southwest",
    "west",
    "west_northwest",
    "northwest",
    "north_northwest",
    "north",
    "north_northeast",
];

/// The pictures of the mouse.
pub struct Cursors {
    normal: Layers,
    info: Layers,
    walk: Layers,
    fly: Layers,
    shoot: Layers,
    cast: Layers,
    no_cast: Layers,
    strikes: Vec<Layers>,
    arrows: Vec<Layers>,
    teleport: Layers,
    sand: Layers,
    victim: Layers,
    heir: Layers,
}

impl Cursors {
    pub fn load(res: &Resources) -> Result<Cursors, String> {
        let load = |name: &str| Layers::load(res, &format!("cursor.combat.{name}"));
        Ok(Cursors {
            normal: load("normal")?,
            info: load("info")?,
            walk: load("walk")?,
            fly: load("fly")?,
            shoot: load("shoot")?,
            cast: load("cast_spell")?,
            no_cast: load("no_cast")?,
            strikes: STRIKES.iter().map(|side| load(&format!("melee.{side}"))).collect::<Result<_, _>>()?,
            arrows: STRIKES.iter().map(|side| load(&format!("arrow.{side}"))).collect::<Result<_, _>>()?,
            teleport: load("teleport")?,
            sand: load("quicksand")?,
            victim: load("sacrifice")?,
            heir: load("sacrifice_client")?,
        })
    }

    /// Draw the mouse where it is, in place of the system's own, which stays hidden until
    /// somebody calls `show_mouse(true)`.
    pub fn draw(&self, pointer: Pointer) {
        let screen = Screen::current();
        let inside = Rect::new(0., 0., screen_width(), screen_height()).contains(mouse_position().into());
        show_mouse(!inside);
        // The pictures are named by the number that is drawn in them.
        let (cursor, frame) = match pointer {
            Pointer::Normal => (&self.normal, "Layer 1".to_string()),
            Pointer::Info => (&self.info, "Layer 1".to_string()),
            Pointer::Walk { turns } => (&self.walk, turns.to_string()),
            Pointer::Fly { turns } => (&self.fly, turns.to_string()),
            Pointer::Shoot { penalty } => (&self.shoot, penalty.to_string()),
            Pointer::Cast => (&self.cast, "Layer 1".to_string()),
            Pointer::NoCast => (&self.no_cast, "Layer 1".to_string()),
            Pointer::Push { angle } => (&self.arrows[strike_picture(angle)], "1".to_string()),
            Pointer::Teleport => (&self.teleport, "1".to_string()),
            Pointer::Sand => (&self.sand, "1".to_string()),
            Pointer::Victim => (&self.victim, "1".to_string()),
            Pointer::Heir => (&self.heir, "1".to_string()),
            Pointer::Strike { angle, turns } => (&self.strikes[strike_picture(angle)], turns.to_string()),
        };
        // The point of the picture that points; the plain arrow has none, it is its corner.
        let tip = cursor.place("hot_spot").map_or(Vec2::ZERO, |place| place.point());
        cursor.draw(&screen, &frame, screen.to_units(mouse_position().into()) - tip);
    }
}

/// Which of [`STRIKES`] shows a blow at this angle.
fn strike_picture(angle: i32) -> usize {
    ((angle * 4 + 45) / 90).rem_euclid(16) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_strike_has_the_picture_of_its_direction() {
        assert_eq!(STRIKES[strike_picture(0)], "northeast");
        assert_eq!(STRIKES[strike_picture(45)], "east");
        assert_eq!(STRIKES[strike_picture(180)], "southwest");
        // half a picture's width to either side
        assert_eq!(STRIKES[strike_picture(34)], "east");
        assert_eq!(STRIKES[strike_picture(33)], "east_northeast");
        assert_eq!(STRIKES[strike_picture(359)], "northeast");
    }
}
