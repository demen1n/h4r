//! Our own saved games: JSON with the whole [`GameState`] and the random generator, so that a
//! loaded game goes on exactly as it would have. The original's saves are another matter
//! (#136).

use h4_state::{GameState, VERSION};
use serde::{Deserialize, Serialize};

use crate::random::GlobalRandom;

/// Tells our files from any other JSON.
const KIND: &str = "h4r saved game";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedGame {
    kind: String,
    /// [`h4_state::VERSION`] at the time of saving.
    version: u32,
    /// The map file it is played on: the pictures of the ground come from it.
    pub map: String,
    /// The state of the [`GlobalRandom`].
    random: u32,
    pub state: GameState,
}

/// The beginning of any version of the file.
#[derive(Deserialize)]
struct Header {
    kind: String,
    version: u32,
}

impl SavedGame {
    pub fn new(map: String, state: GameState, rng: &GlobalRandom) -> SavedGame {
        SavedGame { kind: KIND.into(), version: VERSION, map, random: rng.state, state }
    }

    pub fn rng(&self) -> GlobalRandom {
        GlobalRandom::new(self.random)
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    pub fn from_json(json: &str) -> Result<SavedGame, String> {
        let header: Header = serde_json::from_str(json).map_err(|_| "not a saved game of h4r")?;
        if header.kind != KIND {
            return Err("not a saved game of h4r".into());
        }
        if header.version != VERSION {
            return Err(format!("saved by another version of the game ({}, this one reads {VERSION})", header.version));
        }
        let saved: SavedGame = serde_json::from_str(json).map_err(|e| format!("damaged saved game: {e}"))?;
        saved.state.check().map_err(|e| format!("damaged saved game: {e}"))?;
        Ok(saved)
    }
}
