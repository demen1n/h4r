//! The picture of the ground under a battle, made from the terrain //! and heights of the field's cells
//! (`decomp/battle_ground.md`).

use h4_formats::archive::Resources;
use h4_formats::terrain::{TILE_HEIGHT, TILE_WIDTH};
use h4_formats::transition::{corner_code, Neighbours, Transitions};
use h4_rules::battle::ground::{row_bounds, ROWS, SECOND_KIND};
use h4_rules::battle::ground_heights::Heights;
use h4_rules::battlefield::BattlefieldGrid;
use h4_terrain::{
    blend, coverage, masks_for, raise_tile, shade_tile, vertex_light, Corners, Metatiles, Mosaic, FULL_LIGHT,
};

/// Size of the battlefield, and of the picture without [`ROOM`].
pub const WIDTH: usize = 1180;
pub const HEIGHT: usize = 1024;

/// Rows of pixels above the field in the picture: a vertex can be raised by up to 255.
pub const ROOM: usize = 256;

/// Which terrain goes over which where two meet, by terrain id: the higher number over the
/// lower one (VA `0x996884`).
const PRIORITY: [i32; 19] = [4, 6, 7, 5, 8, 9, 10, 11, 12, 1, 2, 3, 13, 14, 15, 16, 17, 18, 19];

/// Water and rivers (also of lava and ice): the land's edge over them is a soft shore.
fn is_wet(terrain: u8) -> bool {
    matches!(terrain, 0 | 9..=11)
}

/// Terrain id and look (0 or 1) of a tile.
type Look = (u8, u8);

/// Of two looks of one terrain the first goes over the second (`4c25c0`).
fn rank((terrain, second): Look) -> i32 {
    PRIORITY.get(usize::from(terrain)).map_or(0, |p| p * 3) - i32::from(second)
}

/// The look of a tile of 2×2 cells. At the edge of the field some of its cells are missing.
fn look(field: &BattlefieldGrid, row: i32, col: i32) -> Option<Look> {
    let cell = (0..4).find_map(|i| field.cell(2 * row + i / 2, 2 * col + i % 2))?;
    let terrain = cell.surface.terrain;
    Some((terrain & 0x1f, u8::from(terrain & SECOND_KIND != 0)))
}

/// Which neighbours of a tile look like `over`. Row and column are as on the map: columns
/// grow to the lower right of the screen, rows to the lower left.
fn neighbours(field: &BattlefieldGrid, row: i32, col: i32, over: Look) -> Neighbours {
    let has = |dr: i32, dc: i32| look(field, row + dr, col + dc) == Some(over);
    Neighbours {
        n: has(-1, -1),
        ne: has(-1, 0),
        e: has(-1, 1),
        se: has(0, 1),
        s: has(1, 1),
        sw: has(1, 0),
        w: has(1, -1),
        nw: has(0, -1),
    }
}

/// A stable number per tile, to choose one of three alike masks.
fn pick(seed: u32, row: i32, col: i32) -> u32 {
    let mixed = seed ^ (row as u32).wrapping_mul(73856093) ^ (col as u32).wrapping_mul(19349663);
    (mixed ^ (mixed >> 13)).wrapping_mul(0x5bd1e995) >> 7
}

/// Draw the ground as RGBA pixels, `WIDTH` to a row, raised by its whole heights: below
/// [`ROOM`] the field, without the rows its lower edge has left. `seed` only varies the picture: which
/// of several alike metatiles and masks are used (the game takes its global random numbers).
///
/// Metatiles are laid as on the adventure map. The masks along borders are chosen by our own
/// simpler rule, not the exe's (`4c2150`).
pub fn paint(res: &Resources, field: &BattlefieldGrid, heights: &Heights, seed: u32) -> Result<Vec<u8>, String> {
    let transitions = res
        .read("transition.Transitions.h4d")
        .and_then(|data| Transitions::read(&data))
        .map_err(|e| format!("transitions: {e}"))?;
    let rows: Vec<(usize, usize)> = (0..ROWS)
        .map(|row| {
            let (start, end) = row_bounds(row);
            (start as usize, end as usize)
        })
        .collect();
    let mosaic = Mosaic::new(&rows, 1, seed);
    let mut metatiles = Metatiles::new(res, Some((&mosaic, 0)));
    // The lowest tiles reach below the field; they have to be whole to be raised.
    let mut canvas = vec![0; 4 * WIDTH * (ROOM + HEIGHT + TILE_HEIGHT)];

    for row in 0..ROWS {
        let (start, end) = row_bounds(row);
        for col in start..end {
            let Some(own) = look(field, row, col) else { continue };
            let (x, y) = tile_corner(row, col);
            let base = metatiles.map_terrain((row, col), own.0, own.1)?;
            blend(&mut canvas, WIDTH, x, y, &base, |_, _| 255);

            // What lies higher spills over the tile's edges, the lowest of it first.
            let mut over: Vec<Look> = (0..9)
                .filter_map(|i| look(field, row + i / 3 - 1, col + i % 3 - 1))
                .filter(|&other| rank(other) > rank(own))
                .collect();
            over.sort_by_key(|&other| rank(other));
            over.dedup();
            for other in over {
                let kind = if is_wet(own.0) && !is_wet(other.0) { "land_to_water" } else { "land" };
                let set = format!("{kind} {}", 1 + pick(seed, row, col) % 3);
                let masks = masks_for(&transitions, &set, corner_code(neighbours(field, row, col, other)));
                let picture = metatiles.map_terrain((row, col), other.0, other.1)?;
                blend(&mut canvas, WIDTH, x, y, &picture, |px, py| coverage(&masks, px, py));
            }
        }
    }
    raise(&mut canvas, heights);
    // The edge of the field was raised as well, so its bottom is that much higher now.
    let base = usize::try_from(heights.base()).unwrap_or(0);
    canvas.truncate(4 * WIDTH * (ROOM + HEIGHT - base));
    Ok(canvas)
}

/// Where the picture of a flat tile begins. The tile's upper corner is that of its first cell
/// (`view::field_point`), half a tile to the right of it.
fn tile_corner(row: i32, col: i32) -> (i32, i32) {
    let x = 590 + 32 * (col - row) - TILE_WIDTH as i32 / 2;
    let y = ROOM as i32 + 512 + (row + col - ROWS) * TILE_HEIGHT as i32 / 2;
    (x, y)
}

/// Light the slopes and raise the ground, like on the adventure map (`decomp/heights.md`).
fn raise(canvas: &mut [u8], heights: &Heights) {
    let light = |row, col| match heights.vertex(row, col) {
        Some(here) => vertex_light(heights.vertex(row, col - 1), here, heights.vertex(row, col + 1)),
        None => FULL_LIGHT,
    };
    let corners = |row: i32, col: i32, of: &dyn Fn(i32, i32) -> i32| Corners {
        top: of(row, col) as f32,
        right: of(row, col + 1) as f32,
        bottom: of(row + 1, col + 1) as f32,
        left: of(row + 1, col) as f32,
    };
    let mut tiles: Vec<(i32, i32)> = (0..ROWS)
        .flat_map(|row| {
            let (start, end) = row_bounds(row);
            (start..end).map(move |col| (row, col))
        })
        .collect();
    // From the back to the front, as `raise_tile` needs it.
    tiles.sort_by_key(|(row, col)| row + col);
    for (row, col) in tiles {
        let (x, y) = tile_corner(row, col);
        shade_tile(canvas, WIDTH, x, y, corners(row, col, &light));
        raise_tile(canvas, WIDTH, x, y, corners(row, col, &|r, c| heights.vertex(r, c).unwrap_or(0)));
    }
}
