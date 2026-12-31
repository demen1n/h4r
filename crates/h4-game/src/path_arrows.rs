//! The arrows that show an army's way on the map, as the game draws them (`d8540`, see
//! `decomp/movement.md`): one on every tile of the way, a cross on the last one. Green ones can
//! be reached today, red ones can't.
//!
//! The game has yellow arrows too, for tiles that somebody hostile can reach. We don't work that
//! out yet, so such tiles are green here.
//!
//! When they are shown is ours: the game draws them after a click on the tile, and only a second
//! click sends the army. Here one click sends it, so they follow the mouse.

use std::rc::Rc;

use h4_formats::archive::Resources;

use crate::actor_view::direction;
use crate::object_view::{ObjectKind, Placed};
use crate::play::Route;
use crate::relief::Relief;

/// The directions on the screen in the game's order: each is an eighth of a turn to the right of
/// the one before.
const DIRECTIONS: [&str; 8] = ["ne", "e", "se", "s", "sw", "w", "nw", "n"];

/// Where in a color's pictures the ones of a shape begin; each has one for every direction.
const STRAIGHT: usize = 0;
const LEFT: usize = 8;
const RIGHT: usize = 16;
/// The cross at the end.
const DESTINATION: usize = 24;

/// Which picture stands on a tile that was entered in the direction `came` and is left in the
/// direction `goes` (`3dbf50`). There are pictures only for turning by an eighth, and they are
/// named after the direction before the turn. After a sharper turn the arrow is a straight one.
fn picture(came: usize, goes: Option<usize>) -> usize {
    let Some(goes) = goes else { return DESTINATION };
    match (goes + 8 - came) % 8 {
        1 => RIGHT + came,
        7 => LEFT + came,
        _ => STRAIGHT + goes,
    }
}

/// The pictures of one color, in the order of the constants above. They are small map objects.
type Pictures = Vec<Option<Rc<ObjectKind>>>;

pub struct PathArrows {
    green: Pictures,
    red: Pictures,
}

impl PathArrows {
    /// A picture that can't be read is left out, with a line in the log.
    pub fn load(res: &Resources) -> PathArrows {
        let load = |name: String| ObjectKind::load(res, &format!("internal.{name}")).map(Rc::new);
        let color = |color: &str| {
            let shapes = ["straight", "left", "right"].into_iter();
            let mut names: Vec<String> =
                shapes.flat_map(|shape| DIRECTIONS.map(|to| format!("{color}_arrow.{shape}.{to}"))).collect();
            names.push(format!("{color}_arrow.dest"));
            names.into_iter().map(load).collect()
        };
        PathArrows { green: color("green"), red: color("red") }
    }

    /// The arrows of a way, ready to be drawn with the objects of the map.
    pub fn along(&self, route: &Route, relief: &Relief) -> Vec<Placed> {
        // the direction of each step
        let before = std::iter::once(&route.from).chain(&route.steps);
        let turns: Vec<usize> = before
            .zip(&route.steps)
            .filter_map(|(a, b)| {
                let to = direction(b.col - a.col, b.row - a.row);
                DIRECTIONS.iter().position(|&d| d == to)
            })
            .collect();
        let arrow = |(i, (&at, &came))| {
            let color = if i < route.today { &self.green } else { &self.red };
            let kind = color.get(picture(came, turns.get(i + 1).copied()))?.clone()?;
            Some(Placed { id: None, kind, at, lift: relief.object_height(at, 1, 1) as f32 })
        };
        route.steps.iter().zip(&turns).enumerate().filter_map(arrow).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> usize {
        DIRECTIONS.iter().position(|&d| d == name).unwrap()
    }

    /// Against the table of names in the exe (VA `0xa76b88`).
    #[test]
    fn pictures_as_in_the_game() {
        let of = |came, goes| picture(named(came), Some(named(goes)));
        assert_eq!(of("e", "e"), STRAIGHT + named("e"));
        assert_eq!(of("e", "se"), RIGHT + named("e"));
        assert_eq!(of("e", "ne"), LEFT + named("e"));
        assert_eq!(of("n", "ne"), RIGHT + named("n"), "past the end of the list");
        assert_eq!(of("ne", "n"), LEFT + named("ne"));
        assert_eq!(of("e", "s"), STRAIGHT + named("s"), "a sharp turn");
        assert_eq!(picture(named("e"), None), DESTINATION);
    }
}
