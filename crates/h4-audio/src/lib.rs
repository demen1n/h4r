//! Sounds and music of the game: `sound.*` resources heard through the speakers.
//!
//! - [`decode`] turns a sound resource into samples, whole or piece by piece;
//! - [`mixer`] adds everything that is heard at the moment into one stream. It knows no
//!   device, so tests can listen to it;
//! - [`player`] is what a program uses: [`Audio`] takes orders ("play this", "this music
//!   from now on") and does the work on a thread of its own, so a frame never waits;
//! - [`output`] is the audio device.
//!
//! Which sound belongs to what is not decided here: see `h4_battle_view::sounds` for
//! battles and `h4-game/src/sounds.rs` for the map. How the game itself does all this is
//! described in `decomp/sound.md`.
//!
//! Silence is never an error: without a device, or with a broken sound file, a line goes to
//! the log and the game goes on.

pub mod decode;
pub mod mixer;
mod output;
pub mod player;

pub use player::{Audio, LoopId, Settings};
