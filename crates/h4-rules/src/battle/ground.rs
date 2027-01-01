//! The ground of a battle in the open field, made from the map around it
//! (`22bae0`, `decomp/battle_ground.md`).
//!
//! The field is laid out in tiles as large on the screen as the map's own, each covering 2×2
//! battle cells ([`BattleGround::tile_of_cell`]). It shows the place of the battle enlarged:
//! a map tile would be 80 field tiles wide, more than the whole field, so the field is one
//! ground or a ragged border between a few. If a border runs close by, the field is moved
//! towards it. River and water become the ground of the nearest land; only a river that
//! passes between two banks next to the battle is drawn across the field.
//!
//! The rolls come from a generator of its own with the battle's seed, so they don't disturb
//! the rolls of the battle. Checked against the exe in Unicorn
//! (`tools/testbench/battle_ground.py`). The hills are in [`super::ground_heights`], what is seen
//! beside the field in a wide window in [`super::ground_beyond`]. Not here:
//! the ready-made backdrops of bridges and ships. A siege has none: a castle stands on this
//! same ground ([`BattleGround::make_room_for`]).

use super::ground_beyond::Beyond;
use super::ground_heights::{Heights, BASE};
use super::siege::Castle;
use h4_state::map::{terrain, AdventureMap};
use h4_state::Pos;

use crate::battlefield::{BattlefieldGrid, CellSurface, FLAG_10};
use crate::obstacle_placement::{TERRAIN_CLASS, TERRAIN_CLASSES};
use crate::random::CombatRandom;

/// Rows of tiles of a field: half its 102 rows of cells.
pub const ROWS: i32 = 51;

const GRASS: u8 = 1;
pub const RIVER: u8 = 9;
const ICE: u8 = 11;

/// Rows of tiles of a moat.
const MOAT_ROWS: i32 = 2;

/// The bit of a cell's terrain byte that says "second kind" (`183780`). It only changes the
/// picture; the rules look at the terrain id in the low five bits.
pub const SECOND_KIND: u8 = 0x20;

/// Which of its two looks a ground (index = terrain id 0..=8) usually has, and which it has
/// on every seventh tile or so (VA `0x9842e0`). The two are the same for most grounds.
const USUAL_KIND: [bool; TERRAIN_CLASSES] = [false, true, false, true, false, false, false, false, false];
const ODD_KIND: [bool; TERRAIN_CLASSES] = [false, false, false, false, false, true, false, true, true];

/// Row and column steps to the eight neighbours, clockwise from the row above (`3054b0`).
const DIRECTIONS: [(i32, i32); 8] = [(-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1)];

/// What a combat roll is for (the third number of [`CombatRandom::roll`]).
mod purpose {
    pub const GROUND: u32 = 0x24;
    pub const CENTER: u32 = 0x25;
    pub const ODD_KIND: u32 = 0x27;
    pub const RIVER_START: u32 = 0x28;
    pub const RIVER_END: u32 = 0x29;
    pub const RIVER_BEND: u32 = 0x2a;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroundTile {
    /// Terrain id of the map (grass 1 … subterranean 8, river 9).
    pub terrain: u8,
    /// The second look of the terrain, for the picture only.
    pub second_kind: bool,
}

/// Columns `start..end` of a row of field tiles (the layout of `34db60` for tiles).
pub fn row_bounds(row: i32) -> (i32, i32) {
    ((18 - row).max(row - 19).max(0), (20 + row).min(83 - row).min(ROWS))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BattleGround {
    /// By row, from the first column of [`row_bounds`].
    rows: Vec<Vec<GroundTile>>,
    /// How far the ground is raised, for the picture.
    pub heights: Heights,
    /// The land to the left and right of the field, for the picture in a wide window.
    pub beyond: Beyond,
}

/// Where on the map the battle is.
#[derive(Debug, Clone, Copy)]
pub struct BattlePlace {
    pub at: Pos,
    /// The armies meet on a bridge.
    pub on_bridge: bool,
    /// A castle is attacked: no river crosses the field.
    pub siege: bool,
}

impl BattleGround {
    /// The same ground everywhere.
    pub fn plain(terrain: u8) -> BattleGround {
        let tile = GroundTile { terrain, second_kind: false };
        let rows = (0..ROWS)
            .map(|row| {
                let (start, end) = row_bounds(row);
                vec![tile; (end - start) as usize]
            })
            .collect();
        BattleGround { rows, heights: Heights::flat(BASE), beyond: Beyond::plain(tile) }
    }

    pub fn tile(&self, row: i32, col: i32) -> Option<GroundTile> {
        let tiles = self.rows.get(usize::try_from(row).ok()?)?;
        tiles.get(usize::try_from(col - row_bounds(row).0).ok()?).copied()
    }

    /// The tile a battle cell lies on (`1632e0`).
    pub fn tile_of_cell(&self, x: i32, y: i32) -> Option<GroundTile> {
        self.tile(x >> 1, y >> 1)
    }

    /// An empty battlefield with this ground.
    pub fn field(&self) -> BattlefieldGrid {
        let mut field = BattlefieldGrid::standard(CellSurface { terrain: GRASS, flags: FLAG_10 });
        for x in 0..field.row_count() as i32 {
            let (start, end) = field.row_bounds(x).unwrap_or((0, 0));
            for y in start..end {
                if let (Some(cell), Some(tile)) = (field.surface_mut(x, y), self.tile_of_cell(x, y)) {
                    cell.terrain = tile.terrain | if tile.second_kind { SECOND_KIND } else { 0 };
                }
            }
        }
        field
    }

    /// Ground for a test: every tile, and the height of every vertex.
    #[cfg(test)]
    pub(super) fn formed(tile: impl Fn(i32, i32) -> GroundTile, height: impl Fn(i32, i32) -> i32) -> BattleGround {
        let mut ground = BattleGround::plain(GRASS);
        for (row, tiles) in (0..).zip(&mut ground.rows) {
            for (col, old) in (row_bounds(row).0..).zip(tiles) {
                *old = tile(row, col);
            }
        }
        ground.heights = Heights::formed(height);
        ground
    }

    /// The ground for a battle at `place`. `seed` is the seed of the battle.
    pub fn from_map(map: &AdventureMap, place: BattlePlace, seed: u32) -> BattleGround {
        // Every purpose used here is above 0x1d, for those the id modulus doesn't matter.
        let mut rng = CombatRandom::new(seed, 1);
        let mut ground = BattleGround::plain(GRASS);
        let here = map.tile(place.at).map(|tile| tile.terrain);
        if place.on_bridge && matches!(here, Some(terrain::WATER | RIVER)) {
            let river = GroundTile { terrain: RIVER, second_kind: false };
            ground.fill((0, 0), (ROWS, ROWS), river);
            ground.heights = Heights::flat(0);
            ground.beyond = Beyond::plain(river);
            return ground;
        }
        let center = most_varied_point(map, place.at, &mut rng);
        ground.lay(map, place.at, center, &mut rng);
        ground.vary_kinds(&mut rng);
        let mut river = Vec::new();
        if place.on_bridge {
            ground.heights = Heights::flat(0);
        } else {
            let has_river = !place.siege && river_near(map, place.at);
            if has_river {
                river = ground.draw_river(&mut rng);
            }
            ground.heights = Heights::hills(&ground, has_river, &mut rng);
        }
        ground.beyond = Beyond::from_map(map, place.at, center, &river, seed);
        ground
    }

    /// Level the ground for a castle and dig the moat of the better ones (`1615a0`): two rows
    /// of tiles of river in front of the walls. The castle itself comes with
    /// [`super::state::BattleState::place_castle`].
    pub fn make_room_for(&mut self, castle: &Castle) {
        // Taken out while the tiles are looked at, and put back.
        let mut heights = std::mem::replace(&mut self.heights, Heights::flat(BASE));
        for part in &castle.parts {
            heights.flatten_under(self, part.position, part.size);
        }
        if castle.level > 1 {
            let first = (castle.outer_row() + 1) >> 1;
            self.fill((first, 0), (MOAT_ROWS, ROWS), GroundTile { terrain: RIVER, second_kind: false });
            heights.flatten_river(self);
        }
        self.heights = heights;
    }

    /// Set the tiles of a rectangle that are on the field (`22c240`).
    fn fill(&mut self, from: (i32, i32), size: (i32, i32), tile: GroundTile) {
        for row in from.0..from.0 + size.0 {
            for col in from.1..from.1 + size.1 {
                if let Some(old) = self.tile_mut(row, col) {
                    *old = tile;
                }
            }
        }
    }

    fn tile_mut(&mut self, row: i32, col: i32) -> Option<&mut GroundTile> {
        let tiles = self.rows.get_mut(usize::try_from(row).ok()?)?;
        tiles.get_mut(usize::try_from(col - row_bounds(row).0).ok()?)
    }

    /// The grounds of the map around `at`, in blocks of 2×2 field tiles. The blocks of a row
    /// start at the row's first tile, so the rows' ragged ends can stay without a block:
    /// they keep the grass they had.
    fn lay(&mut self, map: &AdventureMap, at: Pos, center: (i32, i32), rng: &mut CombatRandom) {
        for row in (0..ROWS).step_by(2) {
            let (start, end) = row_bounds(row);
            for col in (start..end).step_by(2) {
                let weights = weights_at(map, at, center, (row, col));
                self.lay_block((row, col), &weights, rng);
            }
        }
    }

    /// Roll the ground of each tile of a block by the weights (`22c320`).
    fn lay_block(&mut self, from: (i32, i32), weights: &Weights, rng: &mut CombatRandom) {
        for row in from.0..from.0 + 2 {
            for col in from.1..from.1 + 2 {
                let Some(tile) = self.tile_mut(row, col) else { continue };
                let class = roll_ground(weights, (row, col), rng);
                *tile = GroundTile { terrain: class as u8, second_kind: USUAL_KIND[class] };
            }
        }
    }

    /// About every seventh tile gets the other look of its ground.
    fn vary_kinds(&mut self, rng: &mut CombatRandom) {
        for row in (0..ROWS).rev() {
            let start = row_bounds(row).0;
            for (i, tile) in self.rows[row as usize].iter_mut().enumerate() {
                if rng.roll(row as u32, start as u32 + i as u32, purpose::ODD_KIND) % 100 < 15 {
                    tile.second_kind = ODD_KIND[usize::from(tile.terrain)];
                }
            }
        }
    }

    /// A river from the lower left edge of the field to the upper right one.
    /// Returns its course with both ends; the bends may lie off the field.
    fn draw_river(&mut self, rng: &mut CombatRandom) -> Vec<(i32, i32)> {
        let start_row = rng.roll(0, 0, purpose::RIVER_START) as i32 % ROWS;
        let mut end_roll = |low: i32, high: i32| low + rng.roll(0, 0, purpose::RIVER_END) as i32 % (high - low + 1);
        // One that starts near a corner doesn't end near the same corner.
        let (quarter, three_quarters) = (ROWS / 4, 3 * ROWS / 4);
        let end_row = if start_row < quarter {
            end_roll(quarter, ROWS - 1)
        } else if start_row > three_quarters {
            end_roll(0, three_quarters)
        } else {
            end_roll(0, ROWS - 1)
        };
        let start = (start_row, row_bounds(start_row).0);
        let end = (end_row, row_bounds(end_row).1);
        let mut course = river_course(start, end, rng);
        for &point in &course {
            self.fill(point, (2, 2), GroundTile { terrain: RIVER, second_kind: false });
        }
        course.push(end);
        course
    }
}

/// The grounds of the map at a tile of the field, which may also lie beyond its edges. `center`
/// is the middle of the field ([`most_varied_point`]).
pub(super) fn weights_at(map: &AdventureMap, at: Pos, center: (i32, i32), (row, col): (i32, i32)) -> Weights {
    // The first row and column of the field, seen from the place, in 1/128 of a field tile.
    let origin = (center.0 * 128 + 128 - ROWS * 64, center.1 * 128 + 128 - ROWS * 64);
    // 80 field tiles to a map tile: from here on in 1/128 of a map tile.
    let (tile_row, part_row) = split((row * 128 + origin.0) / 80 + at.row * 128);
    let (tile_col, part_col) = split((col * 128 + origin.1) / 80 + at.col * 128);
    ground_weights(map, Pos { row: tile_row, col: tile_col, level: at.level }, (part_row, part_col))
}

/// Roll the ground class of a tile by the weights (`22c320`).
pub(super) fn roll_ground(weights: &Weights, (row, col): (i32, i32), rng: &mut CombatRandom) -> usize {
    let total: i32 = weights[1..].iter().sum();
    let mut left = rng.roll(row as u32, col as u32, purpose::GROUND) as i32 % total;
    let mut class = TERRAIN_CLASSES - 1;
    while class > 1 {
        left -= weights[class];
        if left < 0 {
            break;
        }
        class -= 1;
    }
    class
}

/// A tile of this ground class; about every seventh has the other look.
pub(super) fn kind_of(class: usize, (row, col): (i32, i32), rng: &mut CombatRandom) -> GroundTile {
    let odd = rng.roll(row as u32, col as u32, purpose::ODD_KIND) % 100 < 15;
    GroundTile { terrain: class as u8, second_kind: if odd { ODD_KIND[class] } else { USUAL_KIND[class] } }
}

/// A winding line of neighbouring tiles from `start` up to, not including, `end` (`22d050`):
/// the line is halved again and again, its middle moved sideways by up to a quarter of its
/// length.
pub(super) fn river_course(start: (i32, i32), end: (i32, i32), rng: &mut CombatRandom) -> Vec<(i32, i32)> {
    let mut course = Vec::new();
    let mut here = start;
    // Points still to be reached, the next one last.
    let mut ahead = vec![end];
    while let Some(&next) = ahead.last() {
        let (rows, cols) = (next.0 - here.0, next.1 - here.1);
        if rows.abs() < 2 && cols.abs() < 2 {
            course.push(here);
            here = next;
            ahead.pop();
            continue;
        }
        let (rows, cols) = (rows / 2, cols / 2);
        let length = f64::from(rows * rows + cols * cols).sqrt() as i32;
        let reach = length / 2;
        let mut aside = 0;
        if reach > 0 {
            aside = rng.roll(next.0 as u32, next.1 as u32, purpose::RIVER_BEND) as i32 % (2 * reach + 1) - reach;
        }
        let mut middle = (here.0 + rows, here.1 + cols);
        if aside != 0 {
            middle.0 -= aside * cols / length;
            middle.1 += aside * rows / length;
        }
        ahead.push(middle);
    }
    course
}

/// The map tile of a coordinate in 1/128 of a tile, and how far into the border zone towards
/// the next tile it is, 0..=15: up to 56/128 all is this tile, from 72/128 on all is the next.
fn split(position: i32) -> (i32, i32) {
    let (tile, part) = (position >> 7, (position & 0x7f) - 0x38);
    match part {
        ..0 => (tile, 0),
        0..=15 => (tile, part),
        _ => (tile + 1, 0),
    }
}

/// How much of each ground there is around a point, by ground class.
pub(super) type Weights = [i32; TERRAIN_CLASSES];

fn terrain_at(map: &AdventureMap, at: Pos) -> Option<u8> {
    map.tile(at).filter(|tile| tile.inside).map(|tile| tile.terrain)
}

fn is_river(terrain: u8) -> bool {
    matches!(terrain, terrain::WATER | RIVER | ICE)
}

/// The ground class of a map tile that is land.
fn land_class(map: &AdventureMap, at: Pos) -> Option<usize> {
    let terrain = terrain_at(map, at).filter(|&t| !is_river(t))?;
    TERRAIN_CLASS.get(usize::from(terrain)).copied()
}

/// The grounds of the up to four map tiles under a square as large as a tile whose corner is
/// `part` sixteenths into `tile`, by the area each takes (`22c480`). All together 256.
fn ground_weights(map: &AdventureMap, tile: Pos, part: (i32, i32)) -> Weights {
    // Sixteenths can be negative: they are of the tile before then.
    let spans = |tile: i32, part: i32| {
        let from = tile * 16 + part;
        let into = from & 15;
        [(from >> 4, 16 - into), ((from >> 4) + 1, into)]
    };
    let mut weights = [0; TERRAIN_CLASSES];
    for (row, height) in spans(tile.row, part.0) {
        for (col, width) in spans(tile.col, part.1) {
            if height * width > 0 {
                weights[nearest_ground(map, Pos { row, col, ..tile })] += height * width;
            }
        }
    }
    weights
}

/// The ground class of a tile. For water, rivers and places off the map it is the commonest
/// one of the smallest square around it that has any land.
fn nearest_ground(map: &AdventureMap, at: Pos) -> usize {
    if let Some(class) = land_class(map, at) {
        return class;
    }
    // Places are at most a few tiles off the map, so this square covers all of it.
    for reach in 1..=2 * map.size {
        let mut counts = [0; TERRAIN_CLASSES];
        for row in at.row - reach..=at.row + reach {
            for col in at.col - reach..=at.col + reach {
                if let Some(class) = land_class(map, Pos { row, col, ..at }) {
                    counts[class] += 1;
                }
            }
        }
        // The first of the most frequent ones.
        let best = (1..TERRAIN_CLASSES).fold(1, |best, class| if counts[class] > counts[best] { class } else { best });
        if counts[best] > 0 {
            return best;
        }
    }
    // No land on this level at all: the exe would search forever.
    usize::from(GRASS)
}

/// Where the middle of the field is, relative to the place of the battle and in tiles of the
/// field (`22c780`): a point where the grounds differ from those of the place itself, on its
/// own tile or else on one of the eight around it. (0, 0) if there is no such point.
fn most_varied_point(map: &AdventureMap, at: Pos, rng: &mut CombatRandom) -> (i32, i32) {
    let here = ground_weights(map, at, (0, 0));
    for reach in 0..=1 {
        let mut points = Vec::new();
        for row in -reach..=reach {
            for col in -reach..=reach {
                let tile = Pos { row: at.row + row, col: at.col + col, ..at };
                for (dr, dc) in DIRECTIONS {
                    if ground_weights(map, tile, (dr * 8, dc * 8)) != here {
                        points.push((row * 80 + dr * 25, col * 80 + dc * 25));
                    }
                }
            }
        }
        if !points.is_empty() {
            return points[rng.roll(0, 0, purpose::CENTER) as usize % points.len()];
        }
    }
    (0, 0)
}

/// Whether a river flows by: on the place or next to it is a tile of a river with banks.
fn river_near(map: &AdventureMap, at: Pos) -> bool {
    let around = |row: i32| (-1..=1).map(move |col| (row, col));
    (-1..=1).flat_map(around).any(|(row, col)| has_banks(map, Pos { row: at.row + row, col: at.col + col, ..at }))
}

/// A water, river or ice tile whose first such neighbour (clockwise from the row above) has
/// land on both sides: there the river goes on, with banks (`22d2e0`). A neighbour off the
/// map before it spoils it.
fn has_banks(map: &AdventureMap, at: Pos) -> bool {
    if !terrain_at(map, at).is_some_and(is_river) {
        return false;
    }
    let neighbour = |direction: usize| {
        let (row, col) = DIRECTIONS[direction % 8];
        terrain_at(map, Pos { row: at.row + row, col: at.col + col, ..at })
    };
    let is_land = |direction: usize| neighbour(direction).is_some_and(|t| !is_river(t));
    for direction in 0..8 {
        match neighbour(direction) {
            None => return false,
            Some(terrain) if is_river(terrain) => return is_land(direction + 1) && is_land(direction + 7),
            Some(_) => {}
        }
    }
    false
}
