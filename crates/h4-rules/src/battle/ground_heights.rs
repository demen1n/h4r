//! How high the ground of a battle in the open field is raised (`22ca00`, `185fa0`,
//! `decomp/battle_ground.md`): hills by halving, flat along the edges and at a river. Our
//! rules don't use it, only the picture does.
//! Checked against the exe together with the ground (`tests/battle_ground_vectors.rs`).

use super::ground::{row_bounds as tile_bounds, BattleGround, RIVER, ROWS};
use crate::random::CombatRandom;

/// The height of the edges, in pixels up the screen. The hills go up and down from it.
pub const BASE: i32 = 30;
/// The steepest slope between neighbouring vertices.
const SLOPE: i32 = 16;
/// How far a height may be moved in the middle of the whole field; half of it on each half.
const FIRST_SWING: f64 = 800.;
/// What the combat rolls are for.
const HEIGHT_ROLL: u32 = 0x26;

/// Rows of vertices: one more than of tiles.
pub const VERTEX_ROWS: i32 = ROWS + 1;

/// Columns `start..end` of a row of vertices: the corners of all tiles of the field.
pub fn vertex_bounds(row: i32) -> (i32, i32) {
    let above = (row > 0).then(|| tile_bounds(row - 1));
    let below = (row < ROWS).then(|| tile_bounds(row));
    let (a, b) = match (above, below) {
        (Some(a), Some(b)) => (a, b),
        (Some(a), None) | (None, Some(a)) => (a, a),
        (None, None) => return (0, 0),
    };
    (a.0.min(b.0), a.1.max(b.1) + 1)
}

/// Heights of the vertices, in pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heights {
    /// By row, from the first column of [`vertex_bounds`].
    rows: Vec<Vec<i32>>,
}

type Point = (i32, i32);

/// A part of the field still to be raised.
struct Part {
    from: Point,
    to: Point,
    swing: f64,
}

impl Heights {
    pub fn flat(height: i32) -> Heights {
        Heights::formed(|_, _| height)
    }

    /// Every vertex as high as `height(row, column)` says.
    pub(super) fn formed(height: impl Fn(i32, i32) -> i32) -> Heights {
        let of_row = |row| {
            let (start, end) = vertex_bounds(row);
            (start..end).map(|col| height(row, col)).collect()
        };
        Heights { rows: (0..VERTEX_ROWS).map(of_row).collect() }
    }

    /// Height of the vertex at the upper corner of tile (`row`, `col`).
    pub fn vertex(&self, row: i32, col: i32) -> Option<i32> {
        let heights = self.rows.get(usize::try_from(row).ok()?)?;
        heights.get(usize::try_from(col - vertex_bounds(row).0).ok()?).copied()
    }

    /// The height of the edges of the field, and of everything off it (`1615a0`).
    pub fn base(&self) -> i32 {
        self.vertex(0, vertex_bounds(0).0).unwrap_or(BASE)
    }

    /// How high the ground is at a point of the field, in battle cells (`163100`, `1633a0`):
    /// what stands there is drawn that much higher. The exe counts in whole pixels, so it may
    /// be one off.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        // Two cells to a tile.
        let (row, col) = ((x / 2.).floor(), (y / 2.).floor());
        let (down, across) = (x / 2. - row, y / 2. - col);
        let corner = |r, c| self.vertex(row as i32 + r, col as i32 + c).unwrap_or(self.base()) as f32;
        let near = corner(0, 0) + (corner(0, 1) - corner(0, 0)) * across;
        let far = corner(1, 0) + (corner(1, 1) - corner(1, 0)) * across;
        near + (far - near) * down
    }

    /// Set a vertex that is on the field; the callers have checked it.
    fn set(&mut self, (row, col): Point, height: i32) {
        let start = vertex_bounds(row).0;
        let place = usize::try_from(row).ok().and_then(|r| self.rows.get_mut(r));
        let place = place.and_then(|r| r.get_mut(usize::try_from(col - start).ok()?));
        if let Some(place) = place {
            *place = height;
        }
    }

    /// A corner of a part: off the tiles of the field the ground is flat.
    fn corner(&self, ground: &BattleGround, at: Point) -> i32 {
        if ground.tile(at.0, at.1).is_none() {
            return BASE;
        }
        self.vertex(at.0, at.1).unwrap_or(BASE)
    }

    /// The hills of a battle; `rng` is the generator the ground was made with.
    pub fn hills(ground: &BattleGround, has_river: bool, rng: &mut CombatRandom) -> Heights {
        let mut heights = Heights::flat(BASE);
        // The exe forgets the last row of vertices, the lower tip of the field.
        heights.rows[ROWS as usize].fill(0);
        let mut parts = vec![Part { from: (0, 0), to: (ROWS, ROWS), swing: FIRST_SWING }];
        while let Some(part) = parts.pop() {
            heights.raise(ground, &part, rng, &mut parts);
        }
        if has_river {
            heights.flatten_river(ground);
        }
        heights
    }

    /// Set the middles of a part's sides and its own middle, then leave its four quarters
    /// for later.
    fn raise(&mut self, ground: &BattleGround, part: &Part, rng: &mut CombatRandom, parts: &mut Vec<Part>) {
        let (from, to) = (part.from, part.to);
        let middle = ((from.0 + to.0) / 2, (from.1 + to.1) / 2);
        let (left, right) = ((to.0, from.1), (from.0, to.1));
        for (a, b) in [(from, right), (from, left), (right, to), (left, to)] {
            self.raise_side(ground, a, b);
        }
        let on_field = middle.0 < ROWS && edge_distance(middle).is_some();
        if middle.0 != from.0 && middle.1 != from.1 && on_field {
            let height = self.middle_height(ground, [from, right, left, to], middle, part.swing, rng);
            self.set(middle, height);
        }
        let quarters = [
            (from, middle),
            ((from.0, middle.1), (middle.0, to.1)),
            (middle, to),
            ((middle.0, from.1), (to.0, middle.1)),
        ];
        for (from, to) in quarters {
            if to.0 - from.0 > 1 || to.1 - from.1 > 1 {
                parts.push(Part { from, to, swing: part.swing * 0.5 });
            }
        }
    }

    /// The middle of a side is halfway between its ends (`22b9c0`).
    fn raise_side(&mut self, ground: &BattleGround, a: Point, b: Point) {
        let middle = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
        if ground.tile(middle.0, middle.1).is_none() {
            return;
        }
        let Some(inside) = edge_distance(middle).filter(|&d| d >= 1) else {
            self.set(middle, BASE);
            return;
        };
        let mean = (self.corner(ground, a) + self.corner(ground, b)) >> 1;
        // The lower limit is applied first, as in the exe; they never cross.
        self.set(middle, mean.max(BASE - inside * SLOPE).min(BASE + inside * SLOPE));
    }

    /// The middle of a part: the mean of its corners and a random swing, not steeper than
    /// allowed toward any corner or the edge of the field.
    fn middle_height(
        &self,
        ground: &BattleGround,
        corners: [Point; 4],
        middle: Point,
        swing: f64,
        rng: &mut CombatRandom,
    ) -> i32 {
        let Some(inside) = edge_distance(middle).filter(|&d| d >= 1) else { return BASE };
        let (mut low, mut high) = (BASE - inside * SLOPE, BASE + inside * SLOPE);
        let mut sum = 0;
        for corner in corners {
            let height = self.corner(ground, corner);
            let far = (middle.0 - corner.0).abs().max((middle.1 - corner.1).abs());
            low = low.max(height - far * SLOPE);
            high = high.min(height + far * SLOPE);
            sum += height;
        }
        (low, high) = (low.max(0), high.min(255));
        let mut height = sum >> 1;
        let swing = (swing as i32).min(high - low);
        // Water, swamp, rivers and ice lie smoothly.
        let smooth = ground.tile(middle.0, middle.1).is_some_and(|t| matches!(t.terrain, 0 | 3 | 9 | 11));
        if !smooth && swing > 0 {
            let roll = rng.roll(middle.0 as u32, middle.1 as u32, HEIGHT_ROLL) as i32;
            height += roll % (2 * swing + 1) - swing;
        }
        (height >> 1).max(low).min(high)
    }

    /// Bring every corner of a river's tiles to the base height, and what is around down or
    /// up to it (`185fa0`).
    pub(super) fn flatten_river(&mut self, ground: &BattleGround) {
        for row in 0..ROWS {
            let (start, end) = tile_bounds(row);
            for col in start..end {
                if !ground.tile(row, col).is_some_and(|t| matches!(t.terrain, RIVER | 11)) {
                    continue;
                }
                for corner in [(row, col), (row, col + 1), (row + 1, col), (row + 1, col + 1)] {
                    if ground.tile(corner.0, corner.1).is_some() {
                        self.level(ground, corner, BASE);
                    }
                }
            }
        }
    }

    /// Bring the ground under a castle part to the base height (`1619a0`): `position` and the
    /// size in cells as [`super::siege::CastlePart`] has them.
    pub(super) fn flatten_under(&mut self, ground: &BattleGround, position: (i32, i32), size: [u8; 2]) {
        // Two cells of 16 units to a tile; the last vertex is the one behind the part.
        let end = |from: i32, cells: u8| (from + i32::from(cells) * 16 + 0x1f) >> 5;
        for row in position.0 >> 5..=end(position.0, size[0]) {
            for col in position.1 >> 5..=end(position.1, size[1]) {
                if ground.tile(row, col).is_some() {
                    self.level(ground, (row, col), self.base());
                }
            }
        }
    }

    /// Set one vertex and pull its neighbours after it wherever the slope became too steep
    /// (`185d30`); a diagonal step may be half as steep again.
    fn level(&mut self, ground: &BattleGround, at: Point, height: i32) {
        const AROUND: [(Point, i32); 8] = [
            ((-1, 0), SLOPE),
            ((-1, 1), SLOPE * 3 / 2),
            ((0, 1), SLOPE),
            ((1, 1), SLOPE * 3 / 2),
            ((1, 0), SLOPE),
            ((1, -1), SLOPE * 3 / 2),
            ((0, -1), SLOPE),
            ((-1, -1), SLOPE * 3 / 2),
        ];
        if self.vertex(at.0, at.1) == Some(height) {
            return;
        }
        self.set(at, height);
        let mut changed = std::collections::VecDeque::from([at]);
        while let Some(at) = changed.pop_front() {
            let Some(height) = self.vertex(at.0, at.1) else { continue };
            for ((row, col), steepest) in AROUND {
                let next = (at.0 + row, at.1 + col);
                if ground.tile(next.0, next.1).is_none() {
                    continue;
                }
                let Some(old) = self.vertex(next.0, next.1) else { continue };
                let new = old.clamp(height - steepest, height + steepest);
                if new != old {
                    self.set(next, new);
                    changed.push_back(next);
                }
            }
        }
    }
}

/// How many vertices away from the ends of its row a vertex is, less two; the hills begin at
/// 1. `None`: it isn't on the field.
fn edge_distance((row, col): Point) -> Option<i32> {
    let (start, end) = vertex_bounds(row);
    (start..end).contains(&col).then(|| (end - col - 2).min(col - start - 2))
}
