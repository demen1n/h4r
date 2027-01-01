//! Readers for Heroes of Might and Magic IV data files.
//!
//! - [`adv_actor`]: adventure map animation definitions (speeds, walk lengths).
//! - [`combat_actor`]: combat animation definitions, explicit directions and frame rates.
//! - [`archive`]: `.h4r` resource archives and the game's archive priority order.
//! - [`bitmap_raw`]: full-screen pictures without a palette (main menu backgrounds).
//! - [`font`]: bitmap fonts, the width of text and breaking it into lines.
//! - [`sprite`]: paletted sprite layers (`t_bitmap_layer_24`), bitmap groups and actor sequences.
//! - [`animation`]: animations of spells, towns and the interface (`animation.*`).
//! - [`castle`]: which walls, towers and gates a castle has in a siege, and where.
//! - [`catalog`]: actors and their animations by action and direction.
//! - [`terrain`]: terrain metatiles; [`transition`]: masks for edges between terrains.
//! - [`map`]: adventure maps (`.h4c`): header and tiles; [`map_body`]: events and objects in
//!   between ([`map_script`]: scripts and events, [`map_army`]: armies and heroes);
//!   [`cp1251`]: Russian text.
//! - [`table`]: spreadsheet-like game tables (`table.*.h4d`: creatures, spells, ...);
//!   [`strings`]: texts by key (`strings.*.h4d`: interface, messages).
//! - [`sound`]: sound effects, voice-overs and music (PCM or MP3 with a short header).
//! - [`png`]: a minimal RGBA PNG writer for dumping decoded images.

pub mod adv_actor;
pub mod adv_object;
pub mod animation;
pub mod archive;
pub mod battlefield;
pub mod bitmap_raw;
pub mod castle;
pub mod catalog;
pub mod combat_actor;
pub mod combat_object;
pub mod cp1251;
pub mod font;
pub mod map;
pub mod map_army;
pub mod map_body;
pub mod map_script;
pub mod png;
pub mod recolor;
pub mod sound;
pub mod sprite;
pub mod strings;
pub mod table;
pub mod terrain;
pub mod transition;

mod reader;

pub use reader::{Error, Result};
