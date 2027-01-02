//! The small map in the frame around the adventure map (`decomp/map_window.md`): which color
//! every pixel has, and the textures they are kept in.
//!
//! The map is a diamond of tiles that fills a rectangle on screen, and the minimap is that
//! rectangle squeezed into a square. A pixel takes the color of the one tile under it: that of
//! the owner of what stands there, otherwise that of the ground.

use std::collections::HashMap;

use h4_formats::map::MapFile;
use h4_state::fog::Sight;
use h4_state::map::{AdventureMap, Content, MapObject};
use h4_state::{Color, GameState, Pos};
use h4_terrain::{light_level, vertex_light, FULL_LIGHT};
use macroquad::prelude::{FilterMode, Texture2D, Vec2};

pub type Rgb = [u8; 3];

/// The colors of the grounds, by type and subtype (`39f2c0`).
const GROUND: [[Rgb; 2]; 19] = [
    [[0x53, 0x85, 0xb7], [0x41, 0x68, 0x8f]], // water
    [[0x44, 0x60, 0x13], [0x2c, 0x67, 0x0f]], // grass
    [[0x7a, 0x79, 0x63], [0xb0, 0xaf, 0x90]], // rough
    [[0x3e, 0x41, 0x25], [0x6b, 0x70, 0x40]], // swamp
    [[0x83, 0x1a, 0x0d], [0x35, 0x21, 0x2f]], // volcanic
    [[0xe9, 0xec, 0xf5], [0xbe, 0xcb, 0xf1]], // snow
    [[0xde, 0xd2, 0x91], [0xfc, 0xce, 0x60]], // sand
    [[0x70, 0x58, 0x40], [0x58, 0x4c, 0x30]], // dirt
    [[0xa5, 0x9c, 0x6b], [0xd8, 0xd1, 0xb6]], // subterranean
    // the others have only one look
    [[0x53, 0x85, 0xb7]; 2], // river
    [[0xdf, 0x2f, 0x00]; 2], // lava
    [[0xbe, 0xcb, 0xf1]; 2], // ice
    [[0x69, 0x6b, 0x79]; 2], // the magical grounds from here on
    [[0xba, 0x7f, 0xd3]; 2],
    [[0x68, 0x53, 0xd3]; 2],
    [[0x1f, 0x1e, 0x2d]; 2],
    [[0x9b, 0x26, 0x26]; 2],
    [[0x3e, 0xc5, 0x50]; 2],
    [[0x90, 0x40, 0x0f]; 2],
];

/// The colors of the players, and the last one of what belongs to nobody (`39fc00`).
const OWNERS: [Rgb; 7] = [
    [0xe6, 0x3c, 0x3c],
    [0x16, 0x33, 0xe0],
    [0x14, 0xa0, 0x14],
    [0xf8, 0x9d, 0x0d],
    [0xd2, 0x46, 0xd2],
    [0x46, 0xdc, 0xdc],
    [0xa0, 0xa0, 0xa0],
];

pub fn owner_color(owner: Option<Color>) -> Rgb {
    owner.and_then(|color| OWNERS.get(usize::from(color))).copied().unwrap_or(OWNERS[6])
}

/// A tile that shows who owns what stands on it.
pub type Mark = (Pos, Option<Color>);

/// Whose color an object has on the minimap and with its flag: `None` if it isn't something to
/// own, `Some(None)` if nobody owns it yet.
pub fn owner_shown(o: &MapObject) -> Option<Option<Color>> {
    matches!(o.content, Content::Town(_) | Content::Mine { .. } | Content::Weekly { .. } | Content::Dwelling { .. } | Content::Shipyard | Content::Lighthouse).then_some(o.owner)
}

/// The tiles of everything that can be owned. All tiles of the footprint count, also those one
/// can walk on: the yard of a town shows as a full diamond.
pub fn marks_of_objects(state: &GameState) -> Vec<Mark> {
    let mut marks = Vec::new();
    for o in &state.objects {
        let Some(owner) = owner_shown(o) else { continue };
        for (row, col) in (0..o.size.0).flat_map(|row| (0..o.size.1).map(move |col| (row, col))) {
            marks.push((Pos { level: o.at.level, row: o.at.row + row, col: o.at.col + col }, owner));
        }
    }
    marks
}

/// The ground of one level, which never changes in a game.
pub struct Land {
    level: u8,
    size: i32,
    /// Row by row: the color, darker under trees and mountains, and the light that falls on the
    /// tile (1/32768). `None` off the map.
    tiles: Vec<Option<(Rgb, i32)>>,
}

impl Land {
    /// All levels of a real map.
    pub fn of_map(map: &MapFile, state: &GameState) -> Vec<Land> {
        let index = |n: i32| usize::try_from(n).ok();
        let levels = 0..state.map.levels;
        let land = |level: u8| {
            let on = usize::from(level);
            let subtype = |at: Pos| index(at.row).zip(index(at.col)).and_then(|(row, col)| map.tile(on, row, col)).map_or(0, |t| t.subtype);
            let height = |row: i32, col: i32| map.height(on, index(row)?, index(col)?).map(i32::from);
            Land::new(state, level, subtype, height)
        };
        levels.map(land).collect()
    }

    /// The flat ground of the test map.
    pub fn flat(state: &GameState) -> Vec<Land> {
        (0..state.map.levels).map(|level| Land::new(state, level, |_| 0, |_, _| Some(0))).collect()
    }

    /// `height`: of the vertex at a row and a column, which is the upper corner of that tile.
    fn new(state: &GameState, level: u8, subtype: impl Fn(Pos) -> u8, height: impl Fn(i32, i32) -> Option<i32>) -> Land {
        let map = &state.map;
        let mut land = Land { level, size: map.size, tiles: Vec::new() };
        for (row, col) in (0..map.size).flat_map(|row| (0..map.size).map(move |col| (row, col))) {
            let at = Pos { level, row, col };
            land.tiles.push(map.tile(at).filter(|t| t.inside).map(|tile| {
                let looks = GROUND.get(usize::from(tile.terrain)).unwrap_or(&GROUND[1]);
                // which corner lights the whole tile isn't known; this is the upper one
                let light = match height(row, col) {
                    Some(here) => vertex_light(height(row, col - 1), here, height(row, col + 1)),
                    None => FULL_LIGHT,
                };
                (looks[usize::from(subtype(at).min(1))], light)
            }));
        }
        // one thing on a tile darkens it, more don't make it any darker
        let mut covered: Vec<usize> = state
            .objects
            .iter()
            .filter(|o| o.type_name == "decorative")
            .flat_map(|o| &o.blocks)
            .filter(|p| p.level == level)
            .filter_map(|p| land.index(p.row, p.col))
            .collect();
        covered.sort_unstable();
        covered.dedup();
        for tile in covered {
            if let Some((color, _)) = &mut land.tiles[tile] {
                *color = scaled(*color, 3, 4);
            }
        }
        land
    }

    fn index(&self, row: i32, col: i32) -> Option<usize> {
        let there = (0..self.size).contains(&row) && (0..self.size).contains(&col);
        there.then(|| (row * self.size + col) as usize)
    }

    /// The minimap as RGBA pixels, `side` in both directions (`3a0960`, `3a0190`). Without
    /// `sight` everything is known.
    fn picture(&self, sight: Option<&Sight>, marks: &[Mark], side: i32) -> Vec<u8> {
        let mut owners: HashMap<usize, Rgb> = HashMap::new();
        for (at, owner) in marks.iter().filter(|(at, _)| at.level == self.level) {
            if let Some(tile) = self.index(at.row, at.col) {
                owners.insert(tile, owner_color(*owner));
            }
        }
        let mut pixels = Vec::with_capacity(4 * (side * side) as usize);
        for (y, x) in (0..side).flat_map(|y| (0..side).map(move |x| (y, x))) {
            let (row, col) = tile_under(x, y, side, self.size);
            let color = self.index(row, col).and_then(|tile| {
                let (ground, light) = self.tiles[tile]?;
                let shown = self.sixteenths_shown(sight, row, col);
                let color = owners.get(&tile).copied().unwrap_or(ground);
                // not by one product: the game rounds down after each step
                Some(scaled(scaled(color, shown, 16), light_level(light, x, y), 16))
            });
            let [r, g, b] = color.unwrap_or([0; 3]);
            pixels.extend([r, g, b, 255]);
        }
        pixels
    }

    /// How much of a tile's color is seen, in sixteenths: the known land fades out over the
    /// last tile of it and the first unknown one. Whether somebody looks there now makes no
    /// difference.
    fn sixteenths_shown(&self, sight: Option<&Sight>, row: i32, col: i32) -> i32 {
        let Some(sight) = sight else { return 16 };
        let known = |row: i32, col: i32| sight.explored(Pos { level: self.level, row, col });
        let own = known(row, col);
        let around = (-1..=1).flat_map(|r| (-1..=1).map(move |c| (row + r, col + c)));
        // beyond the edge of the map it is as at the edge
        let on_map = |&(row, col): &(i32, i32)| self.index(row, col).is_some_and(|tile| self.tiles[tile].is_some());
        let at_edge = around.into_iter().filter(on_map).any(|(row, col)| known(row, col) != own);
        match (own, at_edge) {
            (true, false) => 16,
            (true, true) => 11,
            (false, true) => 5,
            (false, false) => 0,
        }
    }
}

fn scaled(color: Rgb, by: i32, of: i32) -> Rgb {
    color.map(|c| (i32::from(c) * by / of).clamp(0, 255) as u8)
}

/// The tile under a pixel of a minimap `side` pixels wide and high, of a map with `size` rows
/// and columns (`3a0960`): row and column.
fn tile_under(x: i32, y: i32, side: i32, size: i32) -> (i32, i32) {
    let whole = 2 * side * side;
    let row = ((y - x) * side + side * side) * size / whole;
    let col = (x + y) * side * size / whole;
    (row, col)
}

/// The middle of a tile, in parts of the minimap's side.
pub fn place_of(at: Pos, map: &AdventureMap) -> Vec2 {
    let size = map.size as f32;
    let (row, col) = (at.row as f32 + 0.5, at.col as f32 + 0.5);
    Vec2::new((col - row) / size + 0.5, (row + col) / size - 0.5)
}

/// The minimaps of all levels, painted anew only when something on them has changed.
pub struct Minimap {
    lands: Vec<Land>,
    /// What the pictures show: what is known, and the owners.
    sight: Option<Sight>,
    marks: Vec<Mark>,
    /// By level and side.
    pictures: HashMap<(u8, u16), Picture>,
}

struct Picture {
    texture: Texture2D,
    stale: bool,
}

impl Minimap {
    pub fn new(lands: Vec<Land>) -> Minimap {
        Minimap { lands, sight: None, marks: Vec::new(), pictures: HashMap::new() }
    }

    /// Another game begins, perhaps on another map.
    pub fn restart(&mut self, lands: Vec<Land>) {
        *self = Minimap::new(lands);
    }

    /// What is known now, and who stands or owns something where. Later marks lie over earlier
    /// ones.
    pub fn update(&mut self, sight: Option<&Sight>, marks: Vec<Mark>) {
        if self.sight.as_ref() == sight && self.marks == marks {
            return;
        }
        self.sight = sight.cloned();
        self.marks = marks;
        for picture in self.pictures.values_mut() {
            picture.stale = true;
        }
    }

    /// The picture of a level, `side` pixels wide and high. `None`: there is no such level.
    pub fn picture(&mut self, level: u8, side: u16) -> Option<&Texture2D> {
        let land = self.lands.get(usize::from(level))?;
        let painted = self.pictures.get(&(level, side)).is_some_and(|p| !p.stale);
        if !painted {
            let pixels = land.picture(self.sight.as_ref(), &self.marks, side.into());
            let texture = Texture2D::from_rgba8(side, side, &pixels);
            texture.set_filter(FilterMode::Nearest);
            self.pictures.insert((level, side), Picture { texture, stale: false });
        }
        self.pictures.get(&(level, side)).map(|p| &p.texture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::map::ObjectId;
    use h4_state::Player;

    /// A square map of grass where only the diamond counts, as on real maps.
    fn game(size: i32) -> GameState {
        let player = Player { color: 1, team: 0, human: true, resources: [0; 7], gold_fraction: 0, alive: true };
        let mut state = GameState::new(AdventureMap::new(size, 1), vec![player]);
        for (row, col) in (0..size).flat_map(|row| (0..size).map(move |col| (row, col))) {
            let half = size / 2;
            let inside = (half..3 * half).contains(&(row + col)) && (col - row).abs() <= half;
            if let Some(tile) = state.map.tile_mut(Pos { level: 0, row, col }) {
                tile.inside = inside;
            }
        }
        state
    }

    fn object(type_name: &str, at: Pos, size: (i32, i32), content: Content) -> MapObject {
        MapObject {
            id: ObjectId(0),
            model: String::new(),
            type_name: type_name.into(),
            at,
            size,
            owner: None,
            map_index: None,
            blocks: vec![at],
            doors: Vec::new(),
            sworn: false,
            content,
        }
    }

    fn pixel(pixels: &[u8], side: i32, x: i32, y: i32) -> Rgb {
        let at = 4 * (y * side + x) as usize;
        [pixels[at], pixels[at + 1], pixels[at + 2]]
    }

    #[test]
    fn corners_of_the_minimap_are_the_middles_of_the_edges_of_the_square() {
        // the map's upper left corner is halfway down the left edge of the square of tiles
        assert_eq!(tile_under(0, 0, 148, 152), (76, 0));
        assert_eq!(tile_under(147, 0, 148, 152), (0, 75));
        assert_eq!(tile_under(0, 147, 148, 152), (151, 75));
        assert_eq!(tile_under(74, 74, 148, 152), (76, 76));
    }

    #[test]
    fn a_tile_is_found_at_its_place() {
        let state = game(76);
        for (row, col) in [(38, 2), (10, 40), (38, 38), (60, 40)] {
            let at = Pos { level: 0, row, col };
            let place = place_of(at, &state.map) * 148.;
            assert_eq!(tile_under(place.x as i32, place.y as i32, 148, 76), (row, col));
        }
    }

    #[test]
    fn owners_lie_over_the_ground_and_trees_darken_it() {
        let mut state = game(20);
        let (tree, mine, free) = (Pos { level: 0, row: 10, col: 6 }, Pos { level: 0, row: 6, col: 10 }, Pos { level: 0, row: 12, col: 12 });
        state.add_object(object("decorative", tree, (1, 1), Content::Plain));
        let id = state.add_object(object("mine", mine, (2, 2), Content::Mine { material: 1 }));
        let land = Land::flat(&state);
        let color = |state: &GameState, at: Pos| {
            let place = place_of(at, &state.map) * 100.;
            pixel(&land[0].picture(None, &marks_of_objects(state), 100), 100, place.x as i32, place.y as i32)
        };
        let grass = GROUND[1][0];
        assert_eq!(color(&state, free), grass);
        assert_eq!(color(&state, tree), grass.map(|c| (u32::from(c) * 3 / 4) as u8));
        // nobody's mine is grey on all of its tiles
        assert_eq!(color(&state, Pos { row: 7, col: 11, ..mine }), OWNERS[6]);
        if let Some(o) = state.object_mut(id) {
            o.owner = Some(1);
        }
        assert_eq!(color(&state, mine), OWNERS[1]);
    }

    #[test]
    fn known_land_fades_out_at_its_edge() {
        let state = game(20);
        let land = &Land::flat(&state)[0];
        let mut sight = Sight::new(&state.map);
        for (row, col) in (8..=12).flat_map(|row| (8..=12).map(move |col| (row, col))) {
            sight.explore(Pos { level: 0, row, col });
        }
        let shown = |row, col| land.sixteenths_shown(Some(&sight), row, col);
        assert_eq!([shown(10, 10), shown(12, 10), shown(13, 10), shown(14, 10)], [16, 11, 5, 0]);
        // a corner counts as well
        assert_eq!([shown(12, 12), shown(13, 13)], [11, 5]);
        assert_eq!(land.sixteenths_shown(None, 14, 10), 16);
    }

    #[test]
    fn nothing_is_shown_of_what_nobody_has_seen() {
        let mut state = game(20);
        state.add_object(object("mine", Pos { level: 0, row: 10, col: 10 }, (1, 1), Content::Mine { material: 0 }));
        let pixels = Land::flat(&state)[0].picture(Some(&Sight::new(&state.map)), &marks_of_objects(&state), 50);
        assert!(pixels.chunks(4).all(|p| p == [0, 0, 0, 255]));
    }

    #[test]
    fn light_changes_the_color() {
        let state = game(20);
        // the ground rises towards larger columns: away from the light
        let dark = Land::new(&state, 0, |_| 0, |_, col| Some(20 * col));
        let bright = Land::new(&state, 0, |_| 0, |_, col| Some(400 - 20 * col));
        let middle = |land: &Land| pixel(&land.picture(None, &[], 40), 40, 20, 20)[1];
        assert!(middle(&dark) < GROUND[1][0][1] && middle(&bright) > GROUND[1][0][1]);
    }
}
