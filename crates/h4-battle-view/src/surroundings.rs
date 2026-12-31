//! What stands beside the field in a wide window, and the shade over it.
//!
//! **Ours, not the game's** (`h4_rules::battle::ground_beyond`). The trees and rocks are copies
//! of those on the field, each on the kind of ground it was found on, so that both look like
//! one place. Nobody can go there; the shade shows where the field ends.

use std::collections::HashMap;

use h4_rules::battle::ground::{GroundTile, SECOND_KIND};
use h4_rules::battle::ground_beyond::Beyond;
use h4_rules::battlefield::BattlefieldGrid;
use h4_rules::obstacle_placement::ObstaclePlacement;
use h4_rules::random::GlobalRandom;
use macroquad::prelude::*;

use crate::ground::{HEIGHT, ROOM, SIDE, WIDTH};
use crate::scenery::{cell_corner, Scenery};

/// How dark the land beside the field is, 0 to 1.
const SHADE: f32 = 0.45;
/// So wide is the way from the light to the shade, and from there to the black at the far end,
/// in pixels of the field.
const EDGE: f32 = 48.;
const FAR_EDGE: f32 = 160.;

/// The ground of a tile, on the field or beside it.
pub(crate) fn ground_at(field: &BattlefieldGrid, beyond: &Beyond, row: i32, col: i32) -> Option<GroundTile> {
    beyond.tile(row, col).or_else(|| {
        // A tile has 2×2 cells. At the edge of the field some of them are missing.
        let cell = (0..4).find_map(|i| field.cell(2 * row + i / 2, 2 * col + i % 2))?;
        let terrain = cell.surface.terrain;
        Some(GroundTile { terrain: terrain & 0x1f, second_kind: terrain & SECOND_KIND != 0 })
    })
}

/// Copies of the field's scenery beside it, from the back to the front.
pub(crate) fn scatter(
    placed: &[ObstaclePlacement],
    pictures: &HashMap<usize, Scenery>,
    field: &BattlefieldGrid,
    beyond: &Beyond,
    seed: u32,
) -> Vec<ObstaclePlacement> {
    let mut random = GlobalRandom::new(seed);
    let mut below = |count: usize| random.next() as usize % count.max(1);
    // the ground under the middle of a model
    let ground = |p: &ObstaclePlacement| {
        let (rows, cols) = pictures.get(&p.model)?.middle;
        let middle = ((p.at.0 as f32 + rows) as i32, (p.at.1 as f32 + cols) as i32);
        ground_at(field, beyond, middle.0 >> 1, middle.1 >> 1).map(|tile| tile.terrain)
    };
    // A little fewer for its size than on the field, where the eye should be. Some places won't
    // do, so there are more tries.
    let wanted = placed.len() * 3 * SIDE / (2 * WIDTH);
    let mut chosen: Vec<ObstaclePlacement> = Vec::new();
    for _ in 0..wanted * 10 {
        if chosen.len() >= wanted {
            break;
        }
        let like = placed[below(placed.len())];
        let Some(scenery) = pictures.get(&like.model) else { continue };
        let across = below(2 * SIDE) as f32;
        let x = if across < SIDE as f32 { across - SIDE as f32 } else { across - SIDE as f32 + WIDTH as f32 };
        let y = below(HEIGHT) as f32;
        // the inverse of `cell_corner`
        let (columns, lines) = (((x - 590.) / 16.) as i32, ((y - 512.) / 8.) as i32 + 102);
        let new = ObstaclePlacement { model: like.model, at: ((lines - columns) >> 1, (lines + columns) >> 1) };
        let (left, right) = sides(scenery, new.at);
        // Nothing may reach into the field, where it would look like an obstacle, nor over the
        // far edge.
        let (field, side) = (WIDTH as f32, SIDE as f32);
        let beside = (left >= -side && right <= 0.) || (left >= field && right <= field + side);
        if beside && ground(&new) == ground(&like) && !chosen.iter().any(|other| touch(pictures, &new, other)) {
            chosen.push(new);
        }
    }
    chosen
}

/// The left and the right end of a model's picture on the field's.
fn sides(scenery: &Scenery, at: (i32, i32)) -> (f32, f32) {
    let corner = cell_corner(at.0, at.1).x;
    scenery.parts.iter().fold((f32::MAX, f32::MIN), |(left, right), part| {
        let x = corner + part.anchor.x + part.offset.x;
        (left.min(x + part.area.left as f32), right.max(x + part.area.right as f32))
    })
}

/// Whether two models have a cell in common or stand side by side.
fn touch(pictures: &HashMap<usize, Scenery>, a: &ObstaclePlacement, b: &ObstaclePlacement) -> bool {
    let end = |p: &ObstaclePlacement| {
        let (rows, cols) = pictures.get(&p.model).map_or((0., 0.), |s| s.middle);
        (p.at.0 + (2. * rows) as i32, p.at.1 + (2. * cols) as i32)
    };
    let (a_end, b_end) = (end(a), end(b));
    a.at.0 <= b_end.0 && b.at.0 <= a_end.0 && a.at.1 <= b_end.1 && b.at.1 <= a_end.1
}

/// Darken what is beside the field. `corner` is where the field's picture begins on the
/// screen.
pub(crate) fn draw_shade(corner: Vec2, scale: f32) {
    let (field, side) = (WIDTH as f32, SIDE as f32);
    // from the field outward: how far, and how dark it is there
    let steps = [(0., 0.), (EDGE, SHADE), (side - FAR_EDGE, SHADE), (side, 1.)];
    let mut vertices = Vec::new();
    let mut indices: Vec<u16> = Vec::new();
    for (edge, outward) in [(0., -1.), (field, 1.)] {
        for (i, (far, dark)) in steps.into_iter().enumerate() {
            let x = corner.x + (edge + outward * far) * scale;
            if i > 0 {
                // two triangles between this pair of points and the one before
                let n = vertices.len() as u16;
                indices.extend([n - 2, n - 1, n, n - 1, n, n + 1]);
            }
            // treetops reach over the field's upper edge
            for y in [corner.y - ROOM as f32 * scale, corner.y + HEIGHT as f32 * scale] {
                vertices.push(Vertex::new(x, y, 0., 0., 0., Color::new(0., 0., 0., dark)));
            }
        }
    }
    draw_mesh(&Mesh { vertices, indices, texture: None });
}
