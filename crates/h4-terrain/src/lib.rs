//! Putting the ground together from the game's metatiles, for the adventure map and the
//! battlefield: which picture goes where ([`Mosaic`]), the pictures of single tiles
//! ([`Metatiles`]) and drawing them over each other through transition masks ([`blend`]).
//!
//! Everything is drawn on the CPU into plain RGBA buffers; nothing here needs a window.

mod mosaic;
mod tiles;

pub use mosaic::{Block, Mosaic, Paint};
pub use tiles::{blend, coverage, masks_for, Kind, Metatiles, ROAD_NAMES};
