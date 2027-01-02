//! Our own saved games: JSON with the whole [`GameState`] and the random generator, so that a
//! loaded game goes on exactly as it would have. The original's saves are another matter
//! (#136).
//!
//! The file is two lines: a short [`Heading`] and the game itself. A list of saves reads only
//! the headings; the game is half a megabyte. The first saves had no heading, they are still
//! read.

use h4_state::{Color, GameState, VERSION};
use serde::{Deserialize, Serialize};

use crate::random::GlobalRandom;

/// Tells our files from any other JSON.
const KIND: &str = "h4r saved game";
const HEADING_KIND: &str = "h4r saved game heading";

/// What a list of saved games tells about one of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heading {
    kind: String,
    /// The same as in the game below it.
    version: u32,
    /// How many bytes the game takes: a file cut short is found out without reading it.
    size: u64,
    /// The name of the map, as its author wrote it.
    pub map_name: String,
    pub day: u32,
    /// Whose turn it is.
    pub player: Option<Color>,
}

impl Heading {
    /// Read the first line of a file. `None`: it isn't a heading.
    pub fn from_line(line: &str) -> Option<Heading> {
        serde_json::from_str(line).ok().filter(|heading: &Heading| heading.kind == HEADING_KIND)
    }

    /// Whether the game below can be loaded, as far as that is known without reading it: it
    /// should be `size` bytes long.
    pub fn check(&self, size: u64) -> Result<(), String> {
        check_version(self.version)?;
        if size != self.size {
            return Err("damaged saved game: a part of it is missing".into());
        }
        Ok(())
    }
}

fn check_version(version: u32) -> Result<(), String> {
    if version != VERSION {
        return Err(format!("saved by another version of the game ({version}, this one reads {VERSION})"));
    }
    Ok(())
}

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

    /// The whole file, with the heading. `map_name` is for people.
    pub fn to_file(&self, map_name: &str) -> Result<String, String> {
        let game = self.to_json()?;
        let heading = serde_json::to_string(&self.heading(map_name, game.len() as u64)).map_err(|e| e.to_string())?;
        Ok(format!("{heading}\n{game}"))
    }

    /// The heading for this game, which takes `size` bytes in its file.
    pub fn heading(&self, map_name: &str, size: u64) -> Heading {
        let player = self.state.players.get(self.state.current_player).map(|p| p.color);
        Heading { kind: HEADING_KIND.into(), version: self.version, size, map_name: map_name.into(), day: self.state.day, player }
    }

    /// Read a file with a heading, or one of the first ones without.
    pub fn from_file(text: &str) -> Result<SavedGame, String> {
        match text.split_once('\n') {
            Some((first, game)) if Heading::from_line(first).is_some() => SavedGame::from_json(game),
            _ => SavedGame::from_json(text),
        }
    }

    pub fn from_json(json: &str) -> Result<SavedGame, String> {
        let header: Header = serde_json::from_str(json).map_err(|_| "not a saved game of h4r")?;
        if header.kind != KIND {
            return Err("not a saved game of h4r".into());
        }
        check_version(header.version)?;
        let saved: SavedGame = serde_json::from_str(json).map_err(|e| format!("damaged saved game: {e}"))?;
        saved.state.check().map_err(|e| format!("damaged saved game: {e}"))?;
        Ok(saved)
    }
}
