//! Ships of the adventure map. In the game an army at sea and its ship are one thing: an army
//! that looks like a ship. A ship whose army went ashore stays behind as an army of nobody.
//! Here such ships are a list of their own, so that whoever goes through the armies never
//! meets one with nobody in it.

use serde::{Deserialize, Serialize};

use crate::{Color, Pos};

/// How many kinds of ships there are: every town type builds its own.
pub const HULLS: usize = 6;

/// The ship an army is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aboard {
    /// Which ship it is, by town type (`h4_rules::creatures::TOWN_TYPES`).
    pub hull: usize,
    /// A lighthouse of the team lets it sail farther. Kept here because the movement of an
    /// army is asked for where the rest of the map isn't at hand;
    /// `h4_rules::ships::look_for_lights` keeps it right.
    pub lighthouse: bool,
}

/// A ship with nobody on board. Anybody may board it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmptyShip {
    pub at: Pos,
    /// Whose ship it is. Only for the looks: its flag, and who may call it from afar.
    pub owner: Option<Color>,
    pub hull: usize,
}
