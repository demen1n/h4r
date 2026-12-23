//! Pictures of single ground tiles, and drawing them through transition masks.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_formats::terrain::{Metatile, METATILE_SIZE, TILE_HEIGHT, TILE_WIDTH};
use h4_formats::transition::{Mask, Transitions};

use crate::mosaic::Mosaic;

/// How far apart metatiles are laid where there is no mosaic.
const STEP: i32 = 5;
const TILE_BYTES: usize = 4 * TILE_WIDTH * TILE_HEIGHT;

/// Resource names (`terrain.road.<name>.<n>.h4d`) of road types 1..=3 as maps store them
/// (the order of the exe's road texture array at rva `58ca68`).
pub const ROAD_NAMES: [&str; 3] = ["gravel", "dirt", "cobblestone"];

/// Corner digits of a mask code, east first: e, s, w, n (see
/// `h4_formats::transition::corner_code`).
const CORNER_PLACES: [i32; 4] = [1000, 100, 10, 1];

/// Metatiles loaded on first use, by resource name (`terrain.grass.1.2.h4d`).
pub struct Metatiles<'a> {
    res: &'a Resources,
    loaded: HashMap<String, Metatile>,
    /// For a real map: the game's layout of metatiles, and the level drawn. Without it
    /// (the generated map) metatiles are laid every `STEP` tiles in a checkerboard.
    mosaic: Option<(&'a Mosaic, i32)>,
}

/// What a tile picture is of, so the mosaic can say which metatile of the pair a block uses.
#[derive(Clone, Copy)]
pub enum Kind {
    Terrain(u8, u8),
    Road(u8),
    /// The generated map, which has no mosaic.
    Generated,
}

impl<'a> Metatiles<'a> {
    pub fn new(res: &'a Resources, mosaic: Option<(&'a Mosaic, i32)>) -> Metatiles<'a> {
        Metatiles { res, loaded: HashMap::new(), mosaic }
    }

    fn get(&mut self, name: &str) -> Result<&Metatile, String> {
        if !self.loaded.contains_key(name) {
            let m = self.res.read(name).and_then(|d| Metatile::read(&d)).map_err(|e| format!("{name}: {e}"))?;
            self.loaded.insert(name.to_string(), m);
        }
        Ok(&self.loaded[name])
    }

    /// One map tile of a terrain (or road) as a 64x32 RGBA picture, put together from the
    /// four metatiles that overlap at that spot. `name(alt)` is the resource name of the
    /// set's first (`alt` 0) or second metatile.
    pub fn tile(&mut self, (row, col): (i32, i32), kind: Kind, name: impl Fn(u8) -> String) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; TILE_BYTES];
        if let Some((mosaic, level)) = self.mosaic {
            for paint in mosaic.paints(row, col, level) {
                let alt = match kind {
                    Kind::Terrain(t, s) => paint.block.terrain_picture(t, s),
                    Kind::Road(r) => paint.block.road_picture(r),
                    Kind::Generated => 0,
                };
                let m = self.get(&name(alt))?;
                m.draw_tile(m.tile(paint.row, paint.col), &mut buf, TILE_WIDTH, 0, 0);
            }
            return Ok(buf);
        }
        // metatile anchors (multiples of STEP) whose 10x10 area contains this tile
        let anchors = |v: i32| {
            let a = v.div_euclid(STEP) * STEP;
            [a - STEP, a]
        };
        for row0 in anchors(row) {
            for col0 in anchors(col) {
                let alt = ((row0.div_euclid(STEP) + col0.div_euclid(STEP)).rem_euclid(2)) as u8;
                let (r, c) = ((row - row0) as usize, (col - col0) as usize);
                if r >= METATILE_SIZE || c >= METATILE_SIZE {
                    continue;
                }
                let m = self.get(&name(alt))?;
                m.draw_tile(m.tile(r, c), &mut buf, TILE_WIDTH, 0, 0);
            }
        }
        Ok(buf)
    }

    /// A tile of a terrain that has a single picture instead of a metatile pair (magic
    /// all/life/order). The game doesn't overlap these: it splits the map into 4x4 blocks and
    /// fills each block from the middle 4x4 tiles (3..=6) of the one picture
    /// (`FUN_0078b0d0`, rva `38b0d0`).
    fn single_tile(&mut self, (row, col): (i32, i32), name: &str) -> Result<Vec<u8>, String> {
        let mut buf = vec![0u8; TILE_BYTES];
        let m = self.get(name)?;
        let (r, c) = (row.rem_euclid(4) as usize + 3, col.rem_euclid(4) as usize + 3);
        m.draw_tile(m.tile(r, c), &mut buf, TILE_WIDTH, 0, 0);
        Ok(buf)
    }

    /// The picture of a tile of the game's terrain `terrain` (index into
    /// `h4_formats::map::TERRAIN_NAMES`) and `subtype`.
    pub fn map_terrain(&mut self, (row, col): (i32, i32), terrain: u8, subtype: u8) -> Result<Vec<u8>, String> {
        // Resource names from the texture tables of the exe (rva 397b70 and its neighbours).
        // The terrains with two looks have `<name>.<subtype>.<alt>`, the others `<name>.<alt>`.
        let pair = |base: String| move |alt: u8| format!("terrain.{base}.{}.h4d", alt + 1);
        let kind = Kind::Terrain(terrain, subtype);
        match terrain {
            0..=8 => {
                // water, grass, rough, swamp, volcanic, snow, sand, dirt, subterranean
                let names = ["water", "grass", "rough", "swamp", "lava", "snow", "sand", "dirt", "subterranean"];
                self.tile((row, col), kind, pair(format!("{}.{}", names[terrain as usize], subtype + 1)))
            }
            9 => self.tile((row, col), kind, pair("river.water".into())),
            10 => self.tile((row, col), kind, pair("river.lava".into())),
            11 => self.tile((row, col), kind, pair("river.ice".into())),
            12 => self.single_tile((row, col), "terrain.magic.all.h4d"),
            13 => self.single_tile((row, col), "terrain.magic.life.h4d"),
            14 => self.single_tile((row, col), "terrain.magic.order.h4d"),
            15 => self.tile((row, col), kind, pair("magic.death".into())),
            16 => self.tile((row, col), kind, pair("magic.chaos".into())),
            17 => self.tile((row, col), kind, pair("magic.nature".into())),
            18 => self.tile((row, col), kind, pair("special.personal_combat".into())),
            t => Err(format!("unknown terrain {t}")),
        }
    }

    /// A tile of road type 1..=3 as stored in maps.
    pub fn map_road(&mut self, (row, col): (i32, i32), road: u8) -> Result<Vec<u8>, String> {
        let name = ROAD_NAMES.get(usize::from(road).wrapping_sub(1)).ok_or_else(|| format!("unknown road {road}"))?;
        self.tile((row, col), Kind::Road(road), |alt| format!("terrain.road.{name}.{}.h4d", alt + 1))
    }
}

/// Alpha-blend a 64x32 tile picture onto the canvas at (x, y), scaled by `coverage(x, y)`.
pub fn blend(canvas: &mut [u8], width: usize, x: i32, y: i32, tile: &[u8], coverage: impl Fn(usize, usize) -> u8) {
    for ty in 0..TILE_HEIGHT {
        for tx in 0..TILE_WIDTH {
            let src = &tile[4 * (ty * TILE_WIDTH + tx)..][..4];
            let a = src[3] as u32 * coverage(tx, ty) as u32 / 255;
            if a == 0 {
                continue;
            }
            let (cx, cy) = (x + tx as i32, y + ty as i32);
            if cx < 0 || cy < 0 || cx as usize >= width {
                continue;
            }
            let o = 4 * (cy as usize * width + cx as usize);
            let Some(dst) = canvas.get_mut(o..o + 4) else { continue };
            for c in 0..3 {
                dst[c] = ((src[c] as u32 * a + dst[c] as u32 * (255 - a)) / 255) as u8;
            }
            dst[3] = dst[3].max(a as u8);
        }
    }
}

/// The masks that together make up corner code `code` in `set`: the mask of the whole
/// code if the set has one, else one mask per corner (the map editor splits codes the same
/// way: a tile can store several masks of one border).
pub fn masks_for<'t>(transitions: &'t Transitions, set: &str, code: i32) -> Vec<&'t Mask> {
    if code == 0 {
        return Vec::new();
    }
    if let Some(m) = transitions.mask(set, code) {
        return vec![m];
    }
    CORNER_PLACES
        .iter()
        .map(|place| code / place % 10 * place)
        .filter(|&c| c != 0)
        .filter_map(|c| transitions.mask(set, c))
        .collect()
}

/// How much of pixel (x, y) the masks cover together: the strongest one counts.
pub fn coverage(masks: &[&Mask], x: usize, y: usize) -> u8 {
    masks.iter().map(|m| m.alpha(x, y)).max().unwrap_or(0)
}
