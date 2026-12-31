//! The land to the left and right of a battlefield, for windows wider than the field.
//!
//! **This is ours, not the game's**: its screens are just as wide as the field and the panel.
//! Nobody can go there and no rule looks at it. It is the same ground the field would have if
//! it were larger: the map around the battle, enlarged as in [`super::ground`]. The rolls come
//! from a generator of its own, so the battle is the same with it and without it.

use std::collections::HashMap;

use h4_state::map::AdventureMap;
use h4_state::Pos;

use super::ground::{kind_of, river_course, roll_ground, row_bounds, weights_at, GroundTile, RIVER, ROWS};
use crate::random::CombatRandom;

/// How many tiles the land goes on for on each side. A tile is 64 pixels wide: with 1024 rows
/// of pixels this is enough for a window of 21:9.
pub const TILES: i32 = 10;

/// The tiles around a field by row and column. The numbers go on from those of the field, so
/// they can be negative.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Beyond {
    tiles: HashMap<(i32, i32), GroundTile>,
}

/// All tiles of the wide picture, those of the field too, from the back to the front.
pub fn wide_tiles() -> impl Iterator<Item = (i32, i32)> {
    // `row + col` counts lines from the top of the screen, `col - row` columns from its middle:
    // half a tile each. The field has 65 lines around line 50 and reaches 19 columns far.
    let far = 19 + 2 * TILES;
    (17..=84).flat_map(move |line: i32| {
        (-far..=far).filter(move |column| (line + column) % 2 == 0).map(move |column| ((line - column) / 2, (line + column) / 2))
    })
}

/// Whether a tile gets its ground from [`super::ground`]. Its blocks of 2×2 tiles leave out
/// single tiles at the ragged edge, which stay grass whatever is around them. At the edge of the
/// picture that didn't show; in the middle of a wide one it would.
fn is_laid(row: i32, col: i32) -> bool {
    let on_field = |row: i32, col: i32| {
        let (start, end) = row_bounds(row);
        (0..ROWS).contains(&row) && (start..end).contains(&col)
    };
    let block_row = row & !1;
    let start = row_bounds(block_row).0;
    on_field(row, col) && col >= start && on_field(block_row, start + (col - start) / 2 * 2)
}

impl Beyond {
    /// The same ground everywhere.
    pub(super) fn plain(tile: GroundTile) -> Beyond {
        let tiles = wide_tiles().filter(|&(row, col)| !is_laid(row, col));
        Beyond { tiles: tiles.map(|at| (at, tile)).collect() }
    }

    /// The land around a field whose middle is `center` ([`super::ground`]) from `at`.
    /// `river`: the course of the river across the field, with both ends; empty without one.
    pub(super) fn from_map(
        map: &AdventureMap,
        at: Pos,
        center: (i32, i32),
        river: &[(i32, i32)],
        seed: u32,
    ) -> Beyond {
        let mut rng = CombatRandom::new(seed, 1);
        let mut beyond = Beyond::default();
        for (row, col) in wide_tiles().filter(|&(row, col)| !is_laid(row, col)) {
            let class = roll_ground(&weights_at(map, at, center, (row, col)), (row, col), &mut rng);
            beyond.tiles.insert((row, col), kind_of(class, (row, col), &mut rng));
        }
        if let (Some(&start), Some(&end)) = (river.first(), river.last()) {
            beyond.draw_river(river.iter().copied());
            // From the ends on. It may also come from the top or leave at the bottom; then
            // there is nothing more to see of it.
            let far = 2 * TILES + 2;
            if start.1 - start.0 <= -19 {
                beyond.draw_river(river_course(start, (start.0 + far, start.1 - far), &mut rng).into_iter());
            }
            if end.1 - end.0 >= 19 {
                beyond.draw_river(river_course(end, (end.0 - far, end.1 + far), &mut rng).into_iter());
            }
        }
        beyond
    }

    fn draw_river(&mut self, course: impl Iterator<Item = (i32, i32)>) {
        for (row, col) in course {
            // as wide as on the field
            for at in [(row, col), (row, col + 1), (row + 1, col), (row + 1, col + 1)] {
                if let Some(tile) = self.tiles.get_mut(&at) {
                    *tile = GroundTile { terrain: RIVER, second_kind: false };
                }
            }
        }
    }

    /// `None` where the field's own ground is, and too far away.
    pub fn tile(&self, row: i32, col: i32) -> Option<GroundTile> {
        self.tiles.get(&(row, col)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::ground::{BattleGround, BattlePlace};
    use h4_state::map::Tile;

    /// A map of 10×10 tiles with this ground by row and column.
    fn map_of(terrain: impl Fn(i32, i32) -> u8) -> AdventureMap {
        let mut map = AdventureMap::new(10, 1);
        for (row, col) in (0..100).map(|i| (i / 10, i % 10)) {
            *map.tile_mut(Pos { level: 0, row, col }).unwrap() = Tile { terrain: terrain(row, col), ..Tile::EMPTY };
        }
        map
    }

    /// Grass, and snow from the fifth column on.
    fn border() -> (AdventureMap, BattlePlace) {
        let map = map_of(|_, col| if col < 5 { 1 } else { 5 });
        (map, BattlePlace { at: Pos { level: 0, row: 5, col: 4 }, on_bridge: false, siege: false })
    }

    #[test]
    fn no_gaps_between_the_field_and_the_land_around() {
        let (map, place) = border();
        let ground = BattleGround::from_map(&map, place, 3);
        for (row, col) in wide_tiles() {
            let laid = is_laid(row, col);
            assert_eq!(ground.beyond.tile(row, col).is_none(), laid, "{row},{col}");
            assert!(!laid || ground.tile(row, col).is_some(), "{row},{col}");
        }
        // every tile of the field is in the wide picture
        let wide: std::collections::HashSet<_> = wide_tiles().collect();
        for row in 0..ROWS {
            let (start, end) = row_bounds(row);
            assert!((start..end).all(|col| wide.contains(&(row, col))), "row {row}");
        }
    }

    #[test]
    fn the_land_goes_on_as_on_the_map() {
        let (map, place) = border();
        let ground = BattleGround::from_map(&map, place, 3);
        // columns of the map grow to the lower right, so the snow is on the right
        let snow = |right: bool| {
            let side = ground.beyond.tiles.iter().filter(|((row, col), _)| if right { col - row > 24 } else { col - row < -24 });
            let (mut snow, mut all) = (0, 0);
            for (_, tile) in side {
                (snow, all) = (snow + i32::from(tile.terrain == 5), all + 1);
            }
            100 * snow / all
        };
        assert!(snow(true) > snow(false), "{} and {} percent", snow(true), snow(false));
        assert_eq!(BattleGround::from_map(&map, place, 3), ground);
    }

    #[test]
    fn a_river_goes_on_beyond_the_edges() {
        let map = map_of(|row, _| if row == 5 { RIVER } else { 1 });
        let place = BattlePlace { at: Pos { level: 0, row: 4, col: 5 }, on_bridge: false, siege: false };
        let mut seen = 0;
        for seed in 0..20 {
            let ground = BattleGround::from_map(&map, place, seed);
            let wet = |right: bool| {
                let far = |row: i32, col: i32| if right { col - row > 30 } else { col - row < -30 };
                ground.beyond.tiles.iter().any(|(&(row, col), tile)| tile.terrain == RIVER && far(row, col))
            };
            seen += i32::from(wet(false)) + i32::from(wet(true));
        }
        assert!(seen > 10, "{seen} ends of 40");
    }
}
