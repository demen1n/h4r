//! Drawing the fog of war over the map (`decomp/fog.md`): black where nobody has been, a
//! shadow where nobody looks now, with the soft edges of `h4_terrain::fog`.
//!
//! The fog lies over everything, tile by tile, raised with the ground. Tiles with the same
//! neighbours look the same, so every picture is made once and kept in one big texture; a
//! step of an army changes a few hundred numbers and no pictures at all.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_formats::sprite::{read_bitmap_group, Layer};
use h4_formats::terrain::{TILE_HEIGHT, TILE_WIDTH};
use h4_formats::transition::Transitions;
use h4_state::fog::Sight;
use h4_state::map::AdventureMap;
use h4_terrain::fog::{edges, shade, Known, VARIANTS};
use macroquad::prelude::*;

use crate::relief::Relief;
use crate::terrain_view::{tile_hash, Iso};
use crate::world::Pos;
use crate::Camera;

/// The big texture is so many pixels wide and high.
const SHEET: usize = 2048;
/// Room for one picture: the tile with a pixel of margin on every side, so that scaling
/// doesn't mix it with its neighbours.
const CELL: (usize, usize) = (TILE_WIDTH + 2, TILE_HEIGHT + 2);
const PER_ROW: usize = SHEET / CELL.0;
const PICTURES: usize = PER_ROW * (SHEET / CELL.1);

/// So many tiles go into one mesh: macroquad draws at most 5000 indices at once.
const TILES_PER_MESH: usize = 800;

/// A tile and its eight neighbours, in the order of [`edges`], and the variant of the masks.
type Look = (Known, [Known; 8], u32);

pub struct FogView {
    transitions: Transitions,
    /// The unknown land: tiny stars on black, repeated all over it ([`repeated`]).
    stars: Texture2D,
    sheet: Texture2D,
    /// Which pictures are in the sheet, by number.
    pictures: HashMap<Look, usize>,
    /// What `known` was made from.
    shown: Option<(Sight, u8)>,
    /// What each tile of the shown level is, row by row; off the map `None`.
    known: Vec<Option<Known>>,
    /// The map is a rectangle on screen. The first and the last `row + col` on it (lines from
    /// its top to its bottom) and `col - row` (from left to right).
    lines: (i32, i32),
    columns: (i32, i32),
    size: i32,
}

impl FogView {
    pub fn load(res: &Resources) -> Result<FogView, String> {
        let read = |name: &str| res.read(name).map_err(|e| format!("{name}: {e}"));
        let transitions = Transitions::read(&read("transition.Transitions.h4d")?).map_err(|e| e.to_string())?;
        let layers = read_bitmap_group(&read("layers.shroud.h4d")?).map_err(|e| e.to_string())?;
        let stars = repeated(layers.first().ok_or("layers.shroud is empty")?);
        stars.set_filter(FilterMode::Linear);
        let sheet = Texture2D::from_rgba8(SHEET as u16, SHEET as u16, &vec![0; 4 * SHEET * SHEET]);
        sheet.set_filter(FilterMode::Linear);
        Ok(FogView {
            transitions,
            stars,
            sheet,
            pictures: HashMap::new(),
            shown: None,
            known: Vec::new(),
            lines: (0, 0),
            columns: (0, 0),
            size: 0,
        })
    }

    /// Look at what is known of `level` now.
    pub fn update(&mut self, sight: &Sight, map: &AdventureMap, level: u8) {
        if self.shown.as_ref().is_some_and(|(shown, on)| shown == sight && *on == level) {
            return;
        }
        self.shown = Some((sight.clone(), level));
        self.size = map.size;
        self.known.clear();
        (self.lines, self.columns) = ((i32::MAX, i32::MIN), (i32::MAX, i32::MIN));
        let widen = |range: &mut (i32, i32), n: i32| *range = (range.0.min(n), range.1.max(n));
        for (row, col) in (0..map.size).flat_map(|row| (0..map.size).map(move |col| (row, col))) {
            let at = h4_state::Pos { level, row, col };
            self.known.push(map.tile(at).filter(|t| t.inside).map(|_| match () {
                _ if sight.visible(at) => Known::Everything,
                _ if sight.explored(at) => Known::Ground,
                _ => Known::Nothing,
            }));
            if self.known.last().is_some_and(Option::is_some) {
                widen(&mut self.lines, row + col);
                widen(&mut self.columns, col - row);
            }
        }
    }

    /// What a tile of the map is, `None` off it.
    fn on_map(&self, p: Pos) -> Option<Known> {
        let there = (0..self.size).contains(&p.row) && (0..self.size).contains(&p.col);
        if there { self.known[(p.row * self.size + p.col) as usize] } else { None }
    }

    /// What a tile is; off the map, what the nearest one is (as `4c2010` looks at neighbours).
    fn known(&self, p: Pos) -> Known {
        self.on_map(p).unwrap_or_else(|| {
            let line = (p.row + p.col).clamp(self.lines.0, self.lines.1);
            let mut column = (p.col - p.row).clamp(self.columns.0, self.columns.1);
            // a line has every other column
            if (line - column) % 2 != 0 {
                column += if column > 0 { -1 } else { 1 };
            }
            self.on_map(Pos { row: (line - column) / 2, col: (line + column) / 2 }).unwrap_or(Known::Nothing)
        })
    }

    /// Whether anything can be seen of what is drawn within `area` (map pixels): some tile
    /// there is known.
    pub fn shows(&self, iso: &Iso, relief: &Relief, area: Rect) -> bool {
        tiles_within(iso, relief, area).any(|p| self.known(p) != Known::Nothing)
    }

    pub fn draw(&mut self, camera: &Camera, iso: &Iso, relief: &Relief) {
        let corner = camera.to_map(Vec2::ZERO);
        let far = camera.to_map(vec2(screen_width(), screen_height()));
        let window = Rect::new(corner.x, corner.y, far.x - corner.x, far.y - corner.y);
        let (mut unknown, mut foggy) = (Tiles::default(), Tiles::default());
        let (stars_w, stars_h) = (self.stars.width(), self.stars.height());
        let sky = vec2(stars_w - TILE_WIDTH as f32, stars_h - TILE_HEIGHT as f32);
        for p in tiles_within(iso, relief, window) {
            let own = self.known(p);
            let on_map = self.on_map(p).is_some();
            const AROUND: [(i32, i32); 8] = [(-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1)];
            // Beyond the edge of the map it is as dark as at the edge: treetops reach over it.
            let around = match on_map {
                true => AROUND.map(|(rows, cols)| self.known(Pos { row: p.row + rows, col: p.col + cols })),
                false => [own; 8],
            };
            let uniform = around.iter().all(|&known| known == own);
            if uniform && own == Known::Everything {
                continue;
            }
            let corners = relief.diamond(iso, p).map(|c| camera.to_screen(c));
            let (w, h) = (TILE_WIDTH as f32, TILE_HEIGHT as f32);
            let diamond = |x: f32, y: f32| [vec2(x + w / 2., y), vec2(x + w, y + h / 2.), vec2(x + w / 2., y + h), vec2(x, y + h / 2.)];
            if uniform && own == Known::Nothing && on_map {
                // the stars lie still on the map
                let (x, y) = iso.tile_corner(p);
                let places = diamond((x as f32).rem_euclid(sky.x), (y as f32).rem_euclid(sky.y));
                unknown.add(corners, places.map(|c| c / vec2(stars_w, stars_h)), &self.stars);
                continue;
            }
            let picture = self.picture((own, around, if uniform { 0 } else { tile_hash(p) % VARIANTS }));
            let (x, y) = ((picture % PER_ROW * CELL.0 + 1) as f32, (picture / PER_ROW * CELL.1 + 1) as f32);
            foggy.add(corners, diamond(x, y).map(|c| c / SHEET as f32), &self.sheet);
        }
        unknown.draw(&self.stars);
        foggy.draw(&self.sheet);
    }

    /// The number of a picture in the sheet; it is made if it isn't there yet.
    fn picture(&mut self, look: Look) -> usize {
        if let Some(&number) = self.pictures.get(&look) {
            return number;
        }
        // With all its places taken the sheet starts anew. The tiles of this frame that already
        // have a place may flicker once; a map would need thousands of different edges for that.
        if self.pictures.len() >= PICTURES {
            self.pictures.clear();
        }
        let number = self.pictures.len();
        let (own, around, variant) = look;
        let shades = shade(&self.transitions, own, &edges(own, around), variant);
        let mut image = Image::gen_image_color(CELL.0 as u16, CELL.1 as u16, BLACK);
        for y in 0..CELL.1 {
            for x in 0..CELL.0 {
                let nearest = (y.clamp(1, TILE_HEIGHT) - 1) * TILE_WIDTH + x.clamp(1, TILE_WIDTH) - 1;
                image.bytes[4 * (y * CELL.0 + x) + 3] = shades[nearest];
            }
        }
        let (x, y) = (number % PER_ROW * CELL.0, number / PER_ROW * CELL.1);
        self.sheet.update_part(&image, x as i32, y as i32, CELL.0 as i32, CELL.1 as i32);
        self.pictures.insert(look, number);
        number
    }
}

/// A picture that fits its own edges, with the beginning repeated after its right and lower
/// edge: a tile that starts anywhere in the picture finds all of its pixels.
fn repeated(layer: &Layer) -> Texture2D {
    let (w, h) = (layer.rect.width() as usize, layer.rect.height() as usize);
    let pixels = layer.to_rgba();
    let (wide, high) = (w + TILE_WIDTH, h + TILE_HEIGHT);
    let mut larger = Vec::with_capacity(4 * wide * high);
    for (y, x) in (0..high).flat_map(|y| (0..wide).map(move |x| (y, x))) {
        let from = 4 * (y % h * w + x % w);
        larger.extend_from_slice(&pixels[from..from + 4]);
    }
    Texture2D::from_rgba8(wide as u16, high as u16, &larger)
}

/// The tiles, on the map or not, whose raised picture may touch `area` (map pixels).
fn tiles_within<'a>(iso: &'a Iso, relief: &Relief, area: Rect) -> impl Iterator<Item = Pos> + 'a {
    let (half_w, half_h) = (TILE_WIDTH as f32 / 2., TILE_HEIGHT as f32 / 2.);
    // Rows of tiles go down the screen by half a tile, every other one shifted by half a tile.
    // Raised ground shows above its place, so more rows are looked at below.
    let down = ((area.h + relief.max() as f32) / half_h) as i32 + 3;
    let across = (area.w / (2. * half_w)) as i32 + 4;
    let first = iso.tile_at(area.x, area.y - half_h);
    (0..down).flat_map(move |d| {
        // one step down is a row more or a column more, in turn
        let start = Pos { row: first.row + (d + 1) / 2, col: first.col - 1 + d / 2 };
        (0..across).map(move |a| Pos { row: start.row + 1 - a, col: start.col + a })
    })
}

/// Diamonds with a picture, to be drawn together.
#[derive(Default)]
struct Tiles {
    vertices: Vec<Vertex>,
    indices: Vec<u16>,
}

impl Tiles {
    /// `corners` on screen and `places` in the texture: top, right, bottom, left.
    fn add(&mut self, corners: [Vec2; 4], places: [Vec2; 4], texture: &Texture2D) {
        if self.vertices.len() >= 4 * TILES_PER_MESH {
            self.draw(texture);
        }
        let first = self.vertices.len() as u16;
        for (corner, place) in corners.into_iter().zip(places) {
            self.vertices.push(Vertex::new(corner.x, corner.y, 0., place.x, place.y, WHITE));
        }
        // two triangles along the vertical diagonal, as the ground is raised (`crate::relief`)
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }

    fn draw(&mut self, texture: &Texture2D) {
        if self.indices.is_empty() {
            return;
        }
        let (vertices, indices) = (std::mem::take(&mut self.vertices), std::mem::take(&mut self.indices));
        draw_mesh(&Mesh { vertices, indices, texture: Some(texture.clone()) });
    }
}
