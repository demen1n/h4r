//! What a team knows of the map: which tiles it has seen, and which it sees right now.
//!
//! Players of one team share their eyes, so this is kept by team, as in the game
//! (`decomp/fog.md`). Who sees how far is a rule: `h4_rules::vision`.

use serde::{Deserialize, Serialize};

use crate::map::AdventureMap;
use crate::Pos;

/// The numbers a tile can hold, the game's own.
const UNKNOWN: u8 = 0;
const EXPLORED: u8 = 1;
/// Seen now by somebody who doesn't notice hidden armies. Every step up from here notices
/// better hidden ones; [`MOST`] is the best.
const SEEN: u8 = 2;
const MOST: u8 = 7;

/// How well hidden armies are noticed starts at -1 (not at all); 0 is a basic scout and 4 a
/// grandmaster.
pub const NO_SCOUTING: i32 = -1;

/// What one team knows of the whole map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "PackedSight", into = "PackedSight")]
pub struct Sight {
    size: i32,
    /// Level by level, then row by row, like the tiles of the map.
    tiles: Vec<u8>,
}

impl Sight {
    /// A map nobody has seen anything of.
    pub fn new(map: &AdventureMap) -> Sight {
        Sight { size: map.size, tiles: vec![UNKNOWN; map.tile_count()] }
    }

    /// Whether this was made for a map of the same shape.
    pub(crate) fn fits(&self, map: &AdventureMap) -> bool {
        self.size == map.size && self.tiles.len() == map.tile_count()
    }

    fn index(&self, at: Pos) -> Option<usize> {
        if !(0..self.size).contains(&at.row) || !(0..self.size).contains(&at.col) {
            return None;
        }
        let size = self.size as usize;
        let i = (usize::from(at.level) * size + at.row as usize) * size + at.col as usize;
        (i < self.tiles.len()).then_some(i)
    }

    fn get(&self, at: Pos) -> u8 {
        self.index(at).map_or(UNKNOWN, |i| self.tiles[i])
    }

    /// Somebody of the team has been near enough once: the ground and the buildings are known.
    pub fn explored(&self, at: Pos) -> bool {
        self.get(at) >= EXPLORED
    }

    /// Somebody of the team sees the tile now, with the armies on it.
    pub fn visible(&self, at: Pos) -> bool {
        self.get(at) >= SEEN
    }

    /// How well hidden armies are noticed there: [`NO_SCOUTING`]..=4, `None` if nobody sees
    /// the tile now.
    pub fn scouting(&self, at: Pos) -> Option<i32> {
        let value = self.get(at);
        (value >= SEEN).then(|| i32::from(value - SEEN) + NO_SCOUTING)
    }

    /// The tile becomes known, if it wasn't.
    pub fn explore(&mut self, at: Pos) {
        if let Some(i) = self.index(at) {
            self.tiles[i] = self.tiles[i].max(EXPLORED);
        }
    }

    /// Somebody sees the tile now. Of several who do, the best scout counts.
    pub fn see(&mut self, at: Pos, scouting: i32) {
        if let Some(i) = self.index(at) {
            let value = (scouting - NO_SCOUTING).clamp(0, i32::from(MOST - SEEN)) as u8 + SEEN;
            self.tiles[i] = self.tiles[i].max(value);
        }
    }

    /// Nobody looks any more; what was seen stays known.
    pub fn look_away(&mut self) {
        for tile in &mut self.tiles {
            *tile = (*tile).min(EXPLORED);
        }
    }
}

/// How [`Sight`] is saved: runs of equal tiles, "300a12c" for 300 unknown tiles and 12 seen
/// ones (`a` is the number 0). A map has up to 185 thousand tiles and few borders between
/// them, so this is far shorter than a list of numbers.
#[derive(Clone, Serialize, Deserialize)]
struct PackedSight {
    size: i32,
    runs: String,
}

impl From<Sight> for PackedSight {
    fn from(sight: Sight) -> PackedSight {
        let mut runs = String::new();
        for run in sight.tiles.chunk_by(|a, b| a == b) {
            runs.push_str(&run.len().to_string());
            runs.push(char::from(b'a' + run[0]));
        }
        PackedSight { size: sight.size, runs }
    }
}

impl TryFrom<PackedSight> for Sight {
    type Error = String;

    fn try_from(packed: PackedSight) -> Result<Sight, String> {
        /// More tiles than any map has: a damaged file must not eat all the memory.
        const TOO_MANY: usize = 1024 * 1024 * 2;
        let mut tiles = Vec::new();
        let mut count = 0usize;
        for c in packed.runs.bytes() {
            match c {
                b'0'..=b'9' => count = count.saturating_mul(10).saturating_add(usize::from(c - b'0')),
                b'a'..=b'h' => {
                    if count.saturating_add(tiles.len()) > TOO_MANY {
                        return Err("the explored part is larger than any map".into());
                    }
                    tiles.resize(tiles.len() + count, c - b'a');
                    count = 0;
                }
                _ => return Err(format!("{:?} in the explored part of the map", char::from(c))),
            }
        }
        Ok(Sight { size: packed.size, tiles })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(row: i32, col: i32) -> Pos {
        Pos { level: 0, row, col }
    }

    #[test]
    fn what_was_seen_stays_known() {
        let mut sight = Sight::new(&AdventureMap::new(8, 2));
        sight.see(at(1, 2), 0);
        sight.see(at(1, 2), -1); // a worse scout takes nothing away
        sight.explore(at(1, 2));
        assert_eq!(sight.scouting(at(1, 2)), Some(0));
        assert!(!sight.explored(Pos { level: 1, ..at(1, 2) }));
        sight.look_away();
        assert!(sight.explored(at(1, 2)) && !sight.visible(at(1, 2)));
        // off the map there is nothing to know, and nothing breaks
        sight.see(at(-1, 9), 4);
        assert!(!sight.explored(at(-1, 9)));
        assert!(!sight.explored(Pos { level: 7, ..at(0, 0) }));
    }

    #[test]
    fn saved_as_runs() {
        let mut sight = Sight::new(&AdventureMap::new(8, 1));
        sight.see(at(0, 3), 4);
        sight.explore(at(0, 4));
        let json = serde_json::to_string(&sight).unwrap();
        assert_eq!(json, r#"{"size":8,"runs":"3a1h1b59a"}"#);
        assert_eq!(serde_json::from_str::<Sight>(&json).unwrap(), sight);
        for bad in ["3x", "99999999999999999999999a", "9999999a"] {
            assert!(serde_json::from_str::<Sight>(&format!(r#"{{"size":8,"runs":"{bad}"}}"#)).is_err(), "{bad}");
        }
    }
}
