//! Battles on screen, shared by `h4-game` and the viewers in `h4-viewer`.
//!
//! The rules (`h4_rules::battle`) know nothing about windows, and each program decides
//! itself when somebody acts. What the programs have in common is here:
//! - [`files`] — what a battle needs from the game's archives;
//! - [`ground`] — the picture of the ground;
//! - [`scenery`] — pictures of backdrops and obstacles;
//! - [`view`] — the field with its scenery and units;
//! - [`playback`] — an action's report as walks, blows and deaths over time;
//! - [`sounds`] — which sounds the action makes;
//! - [`cursors`] — the pictures of the mouse;
//! - [`orders`] — what a click on the field means, and an action's result in words.

pub mod castle;
pub mod cursors;
pub mod files;
pub mod ground;
mod labels;
mod messages;
pub mod orders;
pub mod playback;
pub mod scenery;
mod shading;
pub mod sounds;
mod surroundings;
pub mod view;
