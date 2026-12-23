//! Terrain drawing. The whole map's ground is drawn once on the CPU into one big picture,
//! which is then cut into GPU textures of `CHUNK` pixels.
//!
//! How the game tiles terrain (worked out by experiment): metatiles of 10x10 tiles are laid
//! every 5 tiles in both directions, so each map tile is covered by four of them; their ragged
//! edges overlap and leave no holes. The two metatiles of a set alternate like a checkerboard.
//!
//! Where terrains meet, the higher-priority one is drawn over the edge of the lower tile
//! through a transition mask (see `h4_formats::transition`). Land over water uses the soft
//! 4-bit "land_to_water" masks, which makes the shoreline.
//!
//! The generated test map works out those masks itself ([`TerrainView::build`]). A real map
//! from a `.h4c` file already has them, chosen by the map editor, so [`TerrainView::build_map`]
//! just draws what each tile lists, the way the game's tile drawer does (`FUN_0078a750` for
//! terrain, `FUN_0078aad0` for roads; see `decomp/terrain_draw.md`).

use h4_formats::archive::Resources;
use h4_formats::map::{row_ranges, MapFile};
use crate::relief::Relief;
use h4_formats::terrain::{TILE_HEIGHT, TILE_WIDTH};
use h4_formats::transition::{corner_code, Mask, Neighbours, Transitions};
use h4_terrain::{blend, coverage, masks_for, Kind, Metatiles, Mosaic};
use macroquad::prelude::*;

use crate::world::{Pos, Road, Terrain, Tile, World};

const CHUNK: i32 = 1024;

/// Screen geometry of the isometric map, in unscaled pixels.
pub struct Iso {
    /// Shift that puts the leftmost tile at x = 0.
    origin_x: i32,
    /// Room above the top tile for ground raised by its height (`crate::relief`).
    origin_y: i32,
    pub width: i32,
    pub height: i32,
}

impl Iso {
    /// A map of `cols` × `rows` tiles, with `top` pixels of room above it for raised ground.
    pub fn new(cols: i32, rows: i32, top: i32) -> Iso {
        let origin_x = (rows - 1) * TILE_WIDTH as i32 / 2;
        Iso {
            origin_x,
            origin_y: top,
            width: (cols + rows) * TILE_WIDTH as i32 / 2,
            height: top + (cols + rows) * TILE_HEIGHT as i32 / 2 + TILE_HEIGHT as i32,
        }
    }

    /// Top-left corner of the tile's 64x32 box, on flat ground.
    pub fn tile_corner(&self, p: Pos) -> (i32, i32) {
        (
            self.origin_x + (p.col - p.row) * TILE_WIDTH as i32 / 2,
            self.origin_y + (p.col + p.row) * TILE_HEIGHT as i32 / 2,
        )
    }

    /// Centre of the tile's diamond.
    pub fn tile_center(&self, p: Pos) -> Vec2 {
        let (x, y) = self.tile_corner(p);
        vec2((x + TILE_WIDTH as i32 / 2) as f32, (y + TILE_HEIGHT as i32 / 2) as f32)
    }

    /// The tile whose flat diamond contains map pixel (x, y). With raised ground, see
    /// `Relief::pick`.
    pub fn tile_at(&self, x: f32, y: f32) -> Pos {
        let u = (x - self.origin_x as f32 - TILE_WIDTH as f32 / 2.0) / (TILE_WIDTH as f32 / 2.0);
        let v = (y - self.origin_y as f32 - TILE_HEIGHT as f32 / 2.0) / (TILE_HEIGHT as f32 / 2.0);
        Pos { col: ((u + v) / 2.0).round() as i32, row: ((v - u) / 2.0).round() as i32 }
    }
}

/// Resource name of one metatile of a terrain of the generated map.
fn terrain_name(t: Terrain, set: u8, alt: u8) -> String {
    format!("terrain.{}.{}.{}.h4d", t.resource_name(), set + 1, alt + 1)
}

fn road_name(road: Road, alt: u8) -> String {
    format!("terrain.road.{}.{}.h4d", road.resource_name(), alt + 1)
}

/// Terrain plus texture set, like the game's `t_full_terrain_type` (type + subtype): the two
/// sets of a terrain look different, so their border needs a transition too.
type FullType = (Terrain, u8);

fn full_type(world: &World, p: Pos) -> FullType {
    let t = world.tile(p);
    (t.terrain, t.set)
}

/// Drawing order at borders: by terrain priority, then set.
fn rank(t: FullType) -> (u8, u8) {
    (t.0.priority(), t.1)
}

/// Which neighbours of `p` have full terrain type `t`.
fn neighbours_with(world: &World, p: Pos, t: FullType) -> Neighbours {
    neighbours(world, p, |tile| (tile.terrain, tile.set) == t)
}

/// Which neighbours of `p` are on the map and pass `test`.
fn neighbours(world: &World, p: Pos, test: impl Fn(&Tile) -> bool) -> Neighbours {
    let has = |dc: i32, dr: i32| {
        let q = Pos { col: p.col + dc, row: p.row + dr };
        world.contains(q) && test(world.tile(q))
    };
    // map column grows to the screen's lower right, row to the lower left
    Neighbours {
        n: has(-1, -1),
        ne: has(0, -1),
        e: has(1, -1),
        se: has(1, 0),
        s: has(1, 1),
        sw: has(0, 1),
        w: has(-1, 1),
        nw: has(-1, 0),
    }
}

/// Corner digits of a code, east first: e, s, w, n (see `corner_code`).
const CORNER_PLACES: [i32; 4] = [1000, 100, 10, 1];

/// What the map editor keeps of the code of a road tile's neighbours without road. Found in
/// the transitions stored in the installed maps: the code is kept, except that of two
/// neighbouring corners with digit 3 one is dropped, which one at random (3333 becomes 3030 or
/// 0303, 3123 becomes 3120 or 0123). `hash` stands in for the editor's random pick.
fn road_cut_code(code: i32, hash: u32) -> i32 {
    let mut digits = CORNER_PLACES.map(|place| code / place % 10);
    let start = (hash % 4) as usize;
    for k in 0..4 {
        let i = (start + k) % 4;
        let next = (i + 1) % 4;
        if digits[i] == 3 && digits[next] == 3 {
            digits[next] = 0;
        }
    }
    digits.iter().zip(CORNER_PLACES).map(|(d, place)| d * place).sum()
}

/// What the map editor keeps of the code of a road around a tile without road: only the
/// corners where the road runs along both edges (digit 3, the inside of a turn). A road
/// passing by one edge (1, 2) or touching a corner (4) stores nothing (seen in all maps:
/// 3102 is stored as 3000, 21 as no transition at all).
fn road_edge_code(code: i32) -> i32 {
    CORNER_PLACES.iter().map(|&place| if code / place % 10 == 3 { 3 * place } else { 0 }).sum()
}

/// A stable pseudo-random number for a tile, so the same map always looks the same.
fn tile_hash(p: Pos) -> u32 {
    let h = (p.col as u32).wrapping_mul(73856093) ^ (p.row as u32).wrapping_mul(19349663);
    (h ^ (h >> 13)).wrapping_mul(0x5bd1e995) >> 7
}

pub struct TerrainView {
    chunks: Vec<(Vec2, Texture2D)>,
}

impl TerrainView {
    pub fn build(res: &Resources, world: &World, iso: &Iso) -> Result<TerrainView, String> {
        let transitions = res
            .read("transition.Transitions.h4d")
            .and_then(|d| Transitions::read(&d))
            .map_err(|e| format!("transitions: {e}"))?;
        let mut metatiles = Metatiles::new(res, None);
        let width = iso.width as usize;
        let mut canvas = vec![0u8; 4 * width * iso.height as usize];

        for row in 0..world.height {
            for col in 0..world.width {
                let p = Pos { col, row };
                let here = *world.tile(p);
                let (x, y) = iso.tile_corner(p);

                // the tile's own terrain
                let base = metatiles.tile((p.row, p.col), Kind::Generated, |alt| terrain_name(here.terrain, here.set, alt))?;
                blend(&mut canvas, width, x, y, &base, |_, _| 255);

                // higher terrains around it spill over its edges, lowest first
                let mine = full_type(world, p);
                let mut over: Vec<FullType> = Vec::new();
                for dr in -1..=1 {
                    for dc in -1..=1 {
                        let q = Pos { col: col + dc, row: row + dr };
                        if world.contains(q) {
                            let t = full_type(world, q);
                            if rank(t) > rank(mine) && !over.contains(&t) {
                                over.push(t);
                            }
                        }
                    }
                }
                over.sort_by_key(|t| rank(*t));
                for t in over {
                    let code = corner_code(neighbours_with(world, p, t));
                    let set = match (here.terrain == Terrain::Water, t.0 == Terrain::Water) {
                        (true, true) => format!("water {}", 1 + tile_hash(p) % 2),
                        (true, false) => format!("land_to_water {}", 1 + tile_hash(p) % 3),
                        _ => format!("land {}", 1 + tile_hash(p) % 3),
                    };
                    let Some(mask) = transitions.mask(&set, code) else { continue };
                    let texture = metatiles.tile((p.row, p.col), Kind::Generated, |alt| terrain_name(t.0, t.1, alt))?;
                    blend(&mut canvas, width, x, y, &texture, |mx, my| mask.alpha(mx, my));
                }

                // Roads as the map editor lays them (see `road_cut_code`, `road_edge_code`): a
                // road tile loses its edges towards tiles without road, and a tile without road
                // gets the inner corners of a road turning around it.
                let road_set = format!("road {}", 1 + tile_hash(p) % 2);
                match here.road {
                    Some(road) => {
                        let bare = road_cut_code(corner_code(neighbours(world, p, |t| t.road.is_none())), tile_hash(p));
                        let cut = masks_for(&transitions, &road_set, bare);
                        let texture = metatiles.tile((p.row, p.col), Kind::Generated, |alt| road_name(road, alt))?;
                        blend(&mut canvas, width, x, y, &texture, |mx, my| 255 - coverage(&cut, mx, my));
                    }
                    None => {
                        for road in [Road::Gravel, Road::Dirt, Road::Cobblestone] {
                            let code = road_edge_code(corner_code(neighbours(world, p, |t| t.road == Some(road))));
                            if code == 0 {
                                continue;
                            }
                            let edge = masks_for(&transitions, &road_set, code);
                            let texture = metatiles.tile((p.row, p.col), Kind::Generated, |alt| road_name(road, alt))?;
                            blend(&mut canvas, width, x, y, &texture, |mx, my| coverage(&edge, mx, my));
                        }
                    }
                }
            }
        }

        Ok(TerrainView::from_canvas(&canvas, iso))
    }

    /// Draw one level of a real map by the transitions stored in its tiles, lit and raised
    /// by its heights (`relief`; `iso` must leave room for them above the map). Tiles outside
    /// the map's diamond aren't drawn.
    pub fn build_map(res: &Resources, map: &MapFile, level: usize, iso: &Iso, relief: &Relief) -> Result<TerrainView, String> {
        let transitions = res
            .read("transition.Transitions.h4d")
            .and_then(|d| Transitions::read(&d))
            .map_err(|e| format!("transitions: {e}"))?;
        let mask = |set: u8, id: u16| transitions.map_mask(set, id).ok_or_else(|| format!("no mask {id} in mask set {set}"));
        let mosaic = Mosaic::new(&row_ranges(map.header.size as usize), map.header.levels, map.header.terrain_seed);
        let mut metatiles = Metatiles::new(res, Some((&mosaic, level as i32)));
        let width = iso.width as usize;
        let mut canvas = vec![0u8; 4 * width * iso.height as usize];
        let size = map.header.size as i32;

        for row in 0..size {
            for col in 0..size {
                let Some(tile) = map.tile(level, row as usize, col as usize) else { continue };
                let p = Pos { col, row };
                let (x, y) = iso.tile_corner(p);

                // the tile's own terrain, then the neighbours' edges in the stored order
                let base = metatiles.map_terrain((p.row, p.col), tile.terrain, tile.subtype)?;
                blend(&mut canvas, width, x, y, &base, |_, _| 255);
                for t in &tile.terrain_transitions {
                    let m = mask(t.mask_set, t.id)?;
                    let texture = metatiles.map_terrain((p.row, p.col), t.terrain, t.subtype)?;
                    blend(&mut canvas, width, x, y, &texture, |mx, my| m.alpha(mx, my));
                }

                if tile.road == 0 {
                    // a road next door spills over this tile's edge
                    for t in &tile.road_transitions {
                        let m = mask(t.mask_set, t.id)?;
                        let texture = metatiles.map_road((p.row, p.col), t.road)?;
                        blend(&mut canvas, width, x, y, &texture, |mx, my| m.alpha(mx, my));
                    }
                } else {
                    // The tile's own road. Transitions with road 0 cut its edge away where the
                    // road ends; transitions with another road type paint that road over it.
                    // As in the game, the cut applies to the finished picture.
                    let mut road = metatiles.map_road((p.row, p.col), tile.road)?;
                    let mut cuts: Vec<&Mask> = Vec::new();
                    for t in &tile.road_transitions {
                        let m = mask(t.mask_set, t.id)?;
                        if t.road == 0 {
                            cuts.push(m);
                        } else {
                            let other = metatiles.map_road((p.row, p.col), t.road)?;
                            blend(&mut road, TILE_WIDTH, 0, 0, &other, |mx, my| m.alpha(mx, my));
                        }
                    }
                    let kept = |mx: usize, my: usize| if cuts.iter().any(|m| m.alpha(mx, my) != 0) { 0 } else { 255 };
                    blend(&mut canvas, width, x, y, &road, kept);
                }
            }
        }
        // light first, on flat ground, as the game lights vertices before it raises them
        shade_by_height(&mut canvas, width, map, level, iso);
        relief.raise(&mut canvas, width, iso);
        Ok(TerrainView::from_canvas(&canvas, iso))
    }

    /// Cut the finished picture of the map into GPU textures.
    fn from_canvas(canvas: &[u8], iso: &Iso) -> TerrainView {
        let width = iso.width as usize;
        let mut chunks = Vec::new();
        for cy in (0..iso.height).step_by(CHUNK as usize) {
            for cx in (0..iso.width).step_by(CHUNK as usize) {
                let w = CHUNK.min(iso.width - cx) as usize;
                let h = CHUNK.min(iso.height - cy) as usize;
                let mut part = Vec::with_capacity(4 * w * h);
                for y in 0..h {
                    let start = 4 * ((cy as usize + y) * width + cx as usize);
                    part.extend_from_slice(&canvas[start..start + 4 * w]);
                }
                let t = Texture2D::from_rgba8(w as u16, h as u16, &part);
                t.set_filter(FilterMode::Nearest);
                chunks.push((vec2(cx as f32, cy as f32), t));
            }
        }
        TerrainView { chunks }
    }

    pub fn draw(&self, camera: &crate::Camera) {
        for (pos, t) in &self.chunks {
            let size = t.size() * camera.zoom;
            let at = camera.to_screen(*pos);
            if at.x > screen_width() || at.y > screen_height() || at.x + size.x < 0.0 || at.y + size.y < 0.0 {
                continue;
            }
            draw_texture_ex(t, at.x, at.y, WHITE, DrawTextureParams { dest_size: Some(size), ..Default::default() });
        }
    }
}

/// Light of a slope between two neighbouring vertices of a row, in 1/32768 (32768 = as
/// is): rva `14230` (`decomp/heights.md`). `a` is the vertex with
/// the smaller column. The light falls from the side of larger columns (the screen's lower
/// right) at 45°: a slope down towards it is brighter, one up towards it darker. Brightness
/// falls off linearly with the angle between the slope and the light, down to 1/6.
fn edge_light(a: i32, b: i32) -> i32 {
    use std::f64::consts::PI;
    // the horizontal distance between two vertices, in height units (one per pixel)
    let run = 64.0 / 2f64.sqrt();
    let slope = ((a - b) as f64).atan2(run);
    // the exe's steps: x = slope + 3π/4, folded back above π, minus π/2
    let mut x = slope + PI * 0.75;
    if x > PI {
        x = 2.0 * PI - x;
    }
    x -= PI / 2.0;
    if x <= 0.0 {
        return 0x1555;
    }
    // the exe rounds the product to an integer (`__ftol`)
    0x1555 + (x * 54614.0 / (PI / 2.0)).round() as i32
}

/// Light of a vertex: rva `6820`. The mean of the slopes to its
/// neighbours in the same row of vertices (columns ±1); at the ends of a row, the one slope
/// there is. Only the row direction counts.
fn vertex_light(map: &MapFile, level: usize, row: i32, col: i32) -> i32 {
    let height = |col: i32| -> Option<i32> {
        if row < 0 || col < 0 {
            return None;
        }
        map.height(level, row as usize, col as usize).map(i32::from)
    };
    let Some(here) = height(col) else { return 32768 };
    match (height(col - 1), height(col + 1)) {
        (Some(before), Some(after)) => (edge_light(before, here) + edge_light(here, after)) / 2,
        (None, Some(after)) => edge_light(here, after),
        (Some(before), None) => edge_light(before, here),
        (None, None) => 32768,
    }
}

/// Brightness of a pixel lit by `light` (1/32768), in sixteenths, as `do_apply_lighting`
/// (rva `309520`) does it: `(light + 256) >> 11`, plus a quarter step spread over a 2×2
/// checkerboard by the parity of the pixel's x and y, so the steps don't show as bands.
fn light_level(light: i32, x: i32, y: i32) -> i32 {
    let rounded = light + 256;
    let (odd_x, odd_y) = (x & 1 == 1, y & 1 == 1);
    let extra = match (rounded >> 9) & 3 {
        1 => odd_x && odd_y,
        2 => odd_x != odd_y,
        3 => odd_x || odd_y,
        _ => false,
    };
    (rounded >> 11) + extra as i32
}

/// Light and shade the ground by the map's vertex heights, with the exe's formulas
/// (`decomp/heights.md`): every vertex gets a light from the slopes along its row, and
/// the pixels of a tile take it from the tile's corners.
///
/// How the game spreads the corner lights over a tile isn't decompiled yet; here it is
/// linear over the two triangles the game cuts a tile into for raising it (split along
/// the vertical diagonal). The ground is raised afterwards (`Relief::raise`).
fn shade_by_height(canvas: &mut [u8], width: usize, map: &MapFile, level: usize, iso: &Iso) {
    let size = map.header.size as i32;
    for row in 0..size {
        for col in 0..size {
            if map.tile(level, row as usize, col as usize).is_none() {
                continue;
            }
            // corners: top = vertex (row, col), right = (row, col + 1),
            // left = (row + 1, col), bottom = (row + 1, col + 1)
            let top = vertex_light(map, level, row, col) as f32;
            let right = vertex_light(map, level, row, col + 1) as f32;
            let left = vertex_light(map, level, row + 1, col) as f32;
            let bottom = vertex_light(map, level, row + 1, col + 1) as f32;
            if [top, right, left, bottom] == [32768.0; 4] {
                continue; // flat: nothing changes
            }
            let (x0, y0) = iso.tile_corner(Pos { col, row });
            for py in 0..TILE_HEIGHT as i32 {
                for px in 0..TILE_WIDTH as i32 {
                    // inside the diamond: u from the left corner (0) to the right one (2),
                    // v from the top corner (0) to the bottom one (1)
                    let u = (px as f32 + 0.5) / 32.0;
                    let v = (py as f32 + 0.5) / 32.0;
                    let side = 1.0 - (u - 1.0).abs(); // 0 at the left/right corner, 1 in the middle
                    if (v - 0.5).abs() > side / 2.0 {
                        continue;
                    }
                    // along the middle column the light goes from top to bottom; towards the
                    // side corner it moves linearly to that corner's light
                    let middle = if side > 0.0 { top + (bottom - top) * ((v - 0.5 + side / 2.0) / side) } else { top };
                    let corner = if u < 1.0 { left } else { right };
                    let light = corner + (middle - corner) * side;
                    let (x, y) = (x0 + px, y0 + py);
                    if x < 0 || y < 0 || x as usize >= width {
                        continue;
                    }
                    let level = light_level(light.round() as i32, x, y);
                    let i = 4 * (y as usize * width + x as usize);
                    let Some(pixel) = canvas.get_mut(i..i + 3) else { continue };
                    for c in pixel {
                        *c = (*c as i32 * level / 16).min(255) as u8;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_light_of_slopes() {
        // flat ground is lit as is
        assert_eq!(edge_light(10, 10), 32768);
        // down towards larger columns is brighter, up is darker, by the same amount
        let (down, up) = (edge_light(16, 0), edge_light(0, 16));
        assert!(down > 32768 && up < 32768);
        assert_eq!(down - 32768, 32768 - up);
        // a 45° slope facing the light is the brightest, facing away the darkest
        assert_eq!(edge_light(1000, 0).max(edge_light(45, 0)), edge_light(45, 0));
        assert_eq!(edge_light(-1000, 0), 0x1555);
    }

    #[test]
    fn light_levels_dither_quarters() {
        // 32768 is 16 sixteenths everywhere
        assert!([(0, 0), (1, 0), (0, 1), (1, 1)].iter().all(|&(x, y)| light_level(32768, x, y) == 16));
        // half a step up: every other pixel of a checkerboard gets one more
        let half = 32768 + 1024;
        let levels: Vec<i32> = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|&(x, y)| light_level(half, x, y)).collect();
        assert_eq!(levels, [16, 17, 17, 16]);
    }
}
