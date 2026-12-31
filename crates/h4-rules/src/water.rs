//! Which tiles of the adventure map are water for armies: the sea and rivers, but not where
//! the land beside them reaches across the tile. The rule is the game's (rva `5340`), see
//! `decomp/movement.md`.
//!
//! A map says for each tile which neighbours are drawn over it and through which mask. The
//! code of a mask has one digit for every corner of the tile (`h4_formats::transition`): what
//! of that corner is covered.

use h4_formats::map::Tile;
use h4_formats::transition::MASK_CODES;
use h4_state::map::terrain;

/// Land over these corners makes the tile land (VA `0x99762c`): it covers opposite corners,
/// so that water no longer leads through between them. Land along one side or two sides that
/// meet isn't enough: that is an ordinary shore.
const COVERED: [i32; 45] = [
    101, 102, 103, 121, 123, 201, 202, 203, 212, 301, 302, 303, 312, 331, 333, 1010, 1012, 1030, 1202, 1203, 1210, 1212,
    1230, 1233, 2020, 2021, 2030, 2031, 2101, 2120, 2121, 2301, 2331, 3010, 3012, 3020, 3030, 3033, 3120, 3123, 3302,
    3303, 3312, 3330, 3333,
];

/// Whether a tile of a map is water for armies and monsters. Bridges are not looked at here.
pub fn is_water(tile: &Tile) -> bool {
    let codes = tile.terrain_transitions.iter().filter_map(|t| Some((t.terrain, *MASK_CODES.get(t.id as usize)?)));
    terrain::is_sea(tile.terrain) && !land_reaches_across(codes)
}

/// Whether what lies over a water tile, each a terrain and the code of its mask, makes it land.
fn land_reaches_across(over: impl Iterator<Item = (u8, i32)>) -> bool {
    let mut covered = [0; 4];
    for (_, code) in over.filter(|&(terrain, _)| !terrain::is_sea(terrain)) {
        let digits = [1000, 100, 10, 1].map(|place| code / place % 10);
        // a 4 is land that only touches the tile at a corner
        if digits.contains(&4) {
            continue;
        }
        // The two bits of a digit are the two halves of the corner, so several lands together
        // may cover what none of them does alone.
        for (corner, digit) in covered.iter_mut().zip(digits) {
            *corner |= digit;
        }
    }
    COVERED.contains(&covered.iter().fold(0, |code, digit| code * 10 + digit))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the game itself answers (`tools/testbench/river_tiles.py`).
    #[test]
    fn as_in_the_exe() {
        let mut compared = 0;
        for line in include_str!("../tests/river_tiles_vectors.tsv").lines().filter(|l| !l.starts_with('#')) {
            let (given, land) = line.split_once(" -> ").unwrap();
            let (terrain, over) = given.split_once(" | ").unwrap();
            let over = over.split("; ").filter_map(|t| t.split_once(' ')).map(|(t, code)| (t.parse().unwrap(), code.parse().unwrap()));
            let ours = !terrain::is_sea(terrain.parse().unwrap()) || land_reaches_across(over);
            assert_eq!(ours, land == "1", "{line}");
            compared += 1;
        }
        assert_eq!(compared, 1194);
    }

    #[test]
    fn a_river_is_water_until_land_reaches_across() {
        use h4_formats::map::TerrainTransition;
        let over = |code: i32| TerrainTransition {
            terrain: 1,
            subtype: 0,
            id: MASK_CODES.iter().position(|c| *c == code).unwrap() as u16,
            mask_set: 15,
        };
        let river = |codes: &[i32]| Tile { terrain: terrain::RIVER, terrain_transitions: codes.iter().map(|c| over(*c)).collect(), ..Tile::default() };
        assert!(is_water(&river(&[])));
        assert!(is_water(&river(&[1002])), "land along one side");
        assert!(!is_water(&river(&[1212])), "land along two sides opposite each other");
        assert!(!is_water(&river(&[1002, 210])), "the same, two lands");
        assert!(!is_water(&Tile { terrain: 11, ..Tile::default() }), "ice carries an army");
    }
}
