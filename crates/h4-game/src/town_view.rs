//! The picture of a town: the land it stands on and its buildings (`decomp/town_window.md`).
//!
//! The game keeps one large picture for each kind of town (`layers.town.<kind>.layout`) with
//! every building at its place, and one of the land for each ground (`layers.town.<kind>.<ground>`).
//! What stands is drawn over the land in a fixed order; some buildings also have an animation,
//! smoke or flags, which lies over the still picture. All of it is made for a screen 1280
//! pixels wide and becomes smaller on others.

use std::cell::OnceCell;
use std::collections::HashMap;

use h4_formats::animation::Animation;
use h4_formats::archive::Resources;
use h4_formats::sprite::{read_bitmap_group, Layer};
use h4_rules::towns;
use h4_state::map::{AdventureMap, MapObject, ObjectId};
use h4_state::town::Town;
use h4_ui::Screen;
use macroquad::prelude::{draw_texture_ex, vec2, Color, DrawTextureParams, FilterMode, Rect, Texture2D, Vec2, WHITE};

use crate::town_list::{ALIGNMENTS, GROUNDS};

/// The size of the pictures.
pub const PICTURE: Vec2 = vec2(1280., 825.);

/// Above this row of the picture there is only the sky: no building of any town is higher. The
/// game's smallest window cuts off exactly so much.
pub const SKY: f32 = 184.;

/// The buildings of each kind of town from the farthest to the nearest (`4a3490`, VA `0x996488`).
const ORDER: [&[usize]; 6] = [
    &[0, 1, 2, 11, 3, 4, 5, 7, 8, 14, 15, 16, 17, 18, 19, 10, 28, 29, 27, 20, 21, 22, 23, 24, 25, 26, 12, 13, 6, 9],
    &[3, 4, 5, 0, 1, 2, 11, 8, 7, 18, 19, 16, 17, 14, 15, 31, 10, 20, 21, 22, 23, 24, 25, 26, 9, 30, 12, 13, 6],
    &[0, 1, 2, 3, 4, 5, 7, 8, 11, 14, 15, 16, 17, 18, 19, 10, 20, 21, 22, 23, 24, 25, 26, 12, 13, 32, 33, 9, 6],
    &[11, 0, 1, 2, 3, 4, 5, 14, 15, 16, 17, 18, 19, 7, 8, 13, 35, 10, 26, 20, 21, 22, 23, 24, 25, 34, 12, 9, 6, 36],
    &[0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 38, 17, 16, 19, 18, 15, 14, 20, 21, 22, 23, 24, 25, 26, 39, 12, 13, 9, 37],
    &[11, 0, 1, 2, 3, 4, 5, 6, 7, 8, 18, 19, 16, 17, 14, 15, 40, 35, 42, 12, 13, 10, 41, 9],
];

/// Buildings that take the place of those before them in the same row (`4a33d0`).
const REPLACED: [&[usize]; 3] = [&[0, 1, 2], &[3, 4, 5], &[20, 21, 22, 23, 24]];

/// A new building appears, and the one it replaces disappears, in 15 steps of 50 ms
/// (`4b4e10`, `4b50b0`).
const FADE_SECONDS: f64 = 15. * 0.05;

/// The building under the mouse is so much brighter (`4ab4c0`).
const BRIGHTER: u32 = 0x180;

/// What stands in the town and is to be seen, from the farthest to the nearest.
pub fn seen_buildings(town: &Town) -> Vec<usize> {
    let has = |b: usize| town.built.contains(b);
    let replaced = |b: usize| REPLACED.iter().any(|row| row.iter().skip_while(|&&x| x != b).skip(1).any(|&later| has(later)));
    let order = ORDER.get(town.town_type).copied().unwrap_or(&[]);
    order.iter().copied().filter(|&b| has(b) && !replaced(b)).collect()
}

/// The ground a town stands on: that of its door, or if no town is painted on such a ground,
/// that of the nearest tile under the town (`494d80`).
pub fn ground_of(object: &MapObject, map: &AdventureMap) -> u8 {
    let painted = |terrain: &u8| (1..=8).contains(terrain);
    let door = object.doors.first().map_or(object.at, |d| d.inside);
    let terrain = |at| map.tile(at).map(|t| t.terrain);
    let own = terrain(door).unwrap_or(1);
    if painted(&own) {
        return own;
    }
    let tiles = (0..object.size.0).flat_map(|row| (0..object.size.1).map(move |col| (row, col)));
    let tiles = tiles.map(|(row, col)| h4_state::Pos { row: object.at.row + row, col: object.at.col + col, ..object.at });
    let distance = |p: &h4_state::Pos| (p.row - door.row).pow(2) + (p.col - door.col).pow(2);
    // the last one of those equally near
    let near = tiles.rev().filter(|&p| terrain(p).is_some_and(|t| painted(&t))).min_by_key(distance);
    near.and_then(terrain).unwrap_or(own)
}

/// The picture of the land for a terrain id (`4ab250`). This is a table of the town window
/// alone, other than the one of battles: water and rivers look like sand, and all magic grounds
/// like grass.
fn ground_picture(terrain: u8) -> &'static str {
    match terrain {
        1..=8 => GROUNDS[usize::from(terrain)],
        0 | 9 => "sand",
        10 => "volcanic",
        11 => "snow",
        _ => "grass",
    }
}

/// Where the picture of the town is on screen.
#[derive(Debug, Clone, Copy)]
pub struct Place {
    /// Its upper left corner, in units. It may be above the part that is seen.
    pub corner: Vec2,
    /// Units for one pixel of the picture.
    pub scale: f32,
    /// What is seen of it.
    pub seen: Rect,
    /// What it has to fill. Where it is not wide enough, the land goes on as in a mirror.
    pub filled: Rect,
}

impl Place {
    /// The strips beside the picture, and where the mirror stands.
    pub fn sides(&self) -> impl Iterator<Item = (Rect, f32)> {
        let (seen, filled) = (self.seen, self.filled);
        let left = Rect::new(filled.x, seen.y, seen.x - filled.x, seen.h);
        let right = Rect::new(seen.right(), seen.y, filled.right() - seen.right(), seen.h);
        [(left, seen.x), (right, seen.right())].into_iter().filter(|(side, _)| side.w > 0.)
    }
}

/// One layer as a texture, and brightened for the mouse. Both are made when first drawn.
struct Picture {
    layer: Layer,
    plain: OnceCell<Option<Texture2D>>,
    bright: OnceCell<Option<Texture2D>>,
    /// Which pixels belong to it, for the mouse.
    solid: OnceCell<Vec<bool>>,
}

impl Picture {
    fn new(layer: Layer) -> Picture {
        Picture { layer, plain: OnceCell::new(), bright: OnceCell::new(), solid: OnceCell::new() }
    }

    fn texture(&self, bright: bool) -> Option<&Texture2D> {
        let make = || {
            // some are empty
            let (w, h) = (u16::try_from(self.layer.rect.width()).ok()?, u16::try_from(self.layer.rect.height()).ok()?);
            if w == 0 || h == 0 {
                return None;
            }
            let mut rgba = self.layer.to_rgba();
            if bright {
                brighten(&mut rgba);
            }
            let texture = Texture2D::from_rgba8(w, h, &rgba);
            texture.set_filter(FilterMode::Linear); // the picture is made smaller
            Some(texture)
        };
        if bright { self.bright.get_or_init(make).as_ref() } else { self.plain.get_or_init(make).as_ref() }
    }

    /// Draw it, moved by `from` in pixels of the town's picture.
    fn draw(&self, screen: &Screen, place: &Place, from: Vec2, bright: bool, alpha: f32) {
        let Some(texture) = self.texture(bright) else { return };
        let r = self.layer.rect;
        let corner = place.corner + (from + vec2(r.left as f32, r.top as f32)) * place.scale;
        let whole = Rect::new(corner.x, corner.y, r.width() as f32 * place.scale, r.height() as f32 * place.scale);
        let Some(seen) = whole.intersect(place.seen).filter(|s| s.w > 0. && s.h > 0.) else { return };
        let part = Rect::new((seen.x - whole.x) / place.scale, (seen.y - whole.y) / place.scale, seen.w / place.scale, seen.h / place.scale);
        let to = screen.to_window(seen);
        let params = DrawTextureParams { dest_size: Some(to.size()), source: Some(part), ..Default::default() };
        draw_texture_ex(texture, to.x, to.y, Color::new(1., 1., 1., alpha), params);
    }

    /// Draw its reflection in an upright mirror at `mirror`, as far as it gets into `side`.
    fn draw_mirrored(&self, screen: &Screen, place: &Place, side: Rect, mirror: f32) {
        let Some(texture) = self.texture(false) else { return };
        let r = self.layer.rect;
        let corner = place.corner + vec2(r.left as f32, r.top as f32) * place.scale;
        let size = vec2(r.width() as f32, r.height() as f32) * place.scale;
        let whole = Rect::new(2. * mirror - corner.x - size.x, corner.y, size.x, size.y);
        let Some(seen) = whole.intersect(side).filter(|s| s.w > 0. && s.h > 0.) else { return };
        // the part is given in the picture, where left and right are the other way round
        let part = Rect::new((whole.right() - seen.right()) / place.scale, (seen.y - whole.y) / place.scale, seen.w / place.scale, seen.h / place.scale);
        let to = screen.to_window(seen);
        let params = DrawTextureParams { dest_size: Some(to.size()), source: Some(part), flip_x: true, ..Default::default() };
        draw_texture_ex(texture, to.x, to.y, WHITE, params);
    }

    /// Whether a point of the town's picture is on it.
    fn is_at(&self, point: Vec2) -> bool {
        let r = self.layer.rect;
        let (x, y) = (point.x.floor() as i32 - r.left, point.y.floor() as i32 - r.top);
        if x < 0 || y < 0 || x >= r.width() || y >= r.height() {
            return false;
        }
        // more than half of it has to be there: the soft edges don't count
        let solid = self.solid.get_or_init(|| self.layer.to_rgba().chunks(4).map(|p| p[3] >= 128).collect());
        solid.get((y * r.width() + x) as usize).copied().unwrap_or(false)
    }
}

fn brighten(rgba: &mut [u8]) {
    for pixel in rgba.chunks_mut(4) {
        for color in &mut pixel[..3] {
            *color = ((u32::from(*color) * BRIGHTER) >> 8).min(255) as u8;
        }
    }
}

/// Smoke, flags and lights of a building, over its still picture.
struct Moving {
    pictures: Vec<Picture>,
    steps: Vec<usize>,
    step_seconds: f64,
}

impl Moving {
    fn load(res: &Resources, name: &str) -> Option<Moving> {
        // not every building has one
        let data = res.read(&format!("animation.town.{name}.h4d")).ok()?;
        let animation = Animation::read(&data).map_err(|e| log::error!("animation town.{name}: {e}")).ok()?;
        Some(Moving {
            step_seconds: f64::from(animation.milliseconds.max(1)) / 1000.,
            steps: animation.steps,
            pictures: animation.pictures.into_iter().map(Picture::new).collect(),
        })
    }

    fn now(&self, seconds: f64) -> Option<&Picture> {
        let step = (seconds / self.step_seconds) as usize % self.steps.len().max(1);
        self.pictures.get(*self.steps.get(step)?)
    }
}

/// The pictures of one kind of town.
struct Buildings {
    /// By name, in lower case: the buildings and their shadows.
    layers: HashMap<String, Picture>,
    /// By the number of the building, loaded when first seen.
    moving: HashMap<usize, Option<Moving>>,
}

impl Buildings {
    fn load(res: &Resources, kind: &str) -> Result<Buildings, String> {
        let layers = read_layers(res, &format!("town.{kind}.layout"))?;
        let named = layers.into_iter().map(|layer| (layer.name.to_lowercase(), Picture::new(layer)));
        Ok(Buildings { layers: named.collect(), moving: HashMap::new() })
    }
}

fn read_layers(res: &Resources, name: &str) -> Result<Vec<Layer>, String> {
    let data = res.read(&format!("layers.{name}.h4d")).map_err(|e| e.to_string())?;
    read_bitmap_group(&data).map_err(|e| format!("layers {name}: {e}"))
}

/// A building that is just appearing or disappearing.
struct Fade {
    building: usize,
    appears: bool,
    since: f64,
}

/// The name of a building's layer. Prison and grail are nowhere in the tables of the rules.
fn layer_name(kind: usize, building: usize) -> Option<&'static str> {
    match building {
        towns::building::PRISON => Some("prison"),
        towns::building::GRAIL => Some("grail"),
        _ => towns::building(kind, building).map(|b| b.keyword),
    }
}

/// Draws the town that is open. Only the pictures of the last kind of town are kept.
#[derive(Default)]
pub struct TownView {
    kind: Option<usize>,
    /// `None`: can't be loaded.
    buildings: Option<Buildings>,
    /// The kind of town and the name of its ground.
    ground_of: Option<(usize, &'static str)>,
    /// The land, and what is in front of the buildings.
    ground: Vec<Picture>,
    /// What was seen in which town in the last frame.
    before: Option<(ObjectId, Vec<usize>)>,
    fades: Vec<Fade>,
}

impl TownView {
    /// Load what the town needs and isn't there yet, and notice what was built.
    pub fn look_at(&mut self, res: &Resources, id: ObjectId, town: &Town, terrain: u8, now: f64) {
        let kind = town.town_type;
        let Some(name) = ALIGNMENTS.get(kind) else { return };
        if self.kind != Some(kind) {
            self.kind = Some(kind);
            self.buildings = Buildings::load(res, name).map_err(|e| log::error!("{e}")).ok();
        }
        let ground = ground_picture(terrain);
        if self.ground_of != Some((kind, ground)) {
            self.ground_of = Some((kind, ground));
            let load = |ground: &str| read_layers(res, &format!("town.{name}.{ground}"));
            let layers = load(ground).or_else(|e| {
                log::warn!("{e}");
                load("grass")
            });
            let layers = layers.map_err(|e| log::error!("{e}")).unwrap_or_default();
            self.ground = layers.into_iter().map(Picture::new).collect();
        }
        let seen = seen_buildings(town);
        if let Some(buildings) = &mut self.buildings {
            for &b in &seen {
                let Some(layer) = layer_name(kind, b) else { continue };
                buildings.moving.entry(b).or_insert_with(|| Moving::load(res, &format!("{name}.{layer}")));
            }
        }
        self.notice_changes(id, seen, now);
    }

    fn notice_changes(&mut self, id: ObjectId, seen: Vec<usize>, now: f64) {
        self.fades.retain(|f| now - f.since < FADE_SECONDS);
        match &self.before {
            Some((before, old)) if *before == id => {
                let new = seen.iter().filter(|b| !old.contains(b)).map(|&building| (building, true));
                let gone = old.iter().filter(|b| !seen.contains(b)).map(|&building| (building, false));
                self.fades.extend(new.chain(gone).map(|(building, appears)| Fade { building, appears, since: now }));
            }
            _ => self.fades.clear(), // another town: all of it is there at once
        }
        self.before = Some((id, seen));
    }

    /// How much of a building is there: 1 for all of it.
    fn strength(&self, building: usize, now: f64) -> f32 {
        let Some(fade) = self.fades.iter().find(|f| f.building == building) else { return 1. };
        let part = ((now - fade.since) / FADE_SECONDS).clamp(0., 1.) as f32;
        if fade.appears { part } else { 1. - part }
    }

    /// What is drawn now, from the farthest to the nearest: also what is just disappearing.
    fn drawn(&self) -> Vec<usize> {
        let (Some(kind), Some((_, seen))) = (self.kind, &self.before) else { return Vec::new() };
        let gone = |b: &usize| self.fades.iter().any(|f| !f.appears && f.building == *b);
        ORDER[kind].iter().copied().filter(|b| seen.contains(b) || gone(b)).collect()
    }

    fn picture(&self, building: usize, shadow: bool) -> Option<&Picture> {
        let name = layer_name(self.kind?, building)?;
        let name = if shadow { format!("{name} shadow") } else { name.to_string() };
        self.buildings.as_ref()?.layers.get(&name)
    }

    /// The building at a point of the screen.
    pub fn building_at(&self, point: Vec2, place: &Place) -> Option<usize> {
        if !place.seen.contains(point) {
            return None;
        }
        let point = (point - place.corner) / place.scale;
        let seen = &self.before.as_ref()?.1;
        seen.iter().rev().copied().find(|&b| self.picture(b, false).is_some_and(|p| p.is_at(point)))
    }

    /// Draw the town; `pointed` is the building under the mouse.
    pub fn draw(&self, screen: &Screen, place: &Place, pointed: Option<usize>, now: f64) {
        if let Some(land) = self.ground.first() {
            land.draw(screen, place, Vec2::ZERO, false, 1.);
        }
        for (side, mirror) in place.sides() {
            for land in &self.ground {
                land.draw_mirrored(screen, place, side, mirror);
            }
        }
        let drawn = self.drawn();
        // all shadows lie under all buildings, those of the nearest buildings lowest
        for &b in drawn.iter().rev() {
            if let Some(shadow) = self.picture(b, true) {
                shadow.draw(screen, place, Vec2::ZERO, false, self.strength(b, now));
            }
        }
        for &b in &drawn {
            let Some(picture) = self.picture(b, false) else { continue };
            let (bright, strength) = (pointed == Some(b), self.strength(b, now));
            picture.draw(screen, place, Vec2::ZERO, bright, strength);
            let moving = self.buildings.as_ref().and_then(|all| all.moving.get(&b)?.as_ref());
            if let Some(now) = moving.and_then(|m| m.now(now)) {
                let corner = vec2(picture.layer.rect.left as f32, picture.layer.rect.top as f32);
                now.draw(screen, place, corner, bright, strength);
            }
        }
        for front in self.ground.iter().skip(1) {
            front.draw(screen, place, Vec2::ZERO, false, 1.);
        }
    }
}

#[cfg(test)]
mod tests {
    use h4_rules::creatures::TOWN_TYPES;
    use h4_rules::towns::building::{CASTLE, CITADEL, FORT, GRAIL, PRISON};
    use h4_state::town::BuildingSet;

    use super::*;

    fn town(town_type: usize, built: &[usize]) -> Town {
        Town {
            name: String::new(),
            town_type,
            built: BuildingSet::of(built),
            forbidden: BuildingSet::default(),
            built_today: false,
            days_to_hero: 0,
            days_to_vortex: 0,
            population: Default::default(),
            guild: Vec::new(),
        }
    }

    #[test]
    fn every_building_is_drawn_once() {
        for (kind, order) in ORDER.iter().enumerate() {
            let mut expected: Vec<usize> = towns::buildings(kind).map(|b| b.number).chain([PRISON, GRAIL]).collect();
            let mut drawn = order.to_vec();
            expected.sort();
            drawn.sort();
            assert_eq!(drawn, expected, "{}", TOWN_TYPES[kind]);
        }
    }

    #[test]
    fn a_better_building_hides_those_it_replaces() {
        assert_eq!(seen_buildings(&town(0, &[0, FORT])), [0, FORT]);
        assert_eq!(seen_buildings(&town(0, &[0, 1, FORT, CITADEL, CASTLE, 20, 21])), [1, CASTLE, 21]);
        // where the walls are farther away than the hall
        assert_eq!(seen_buildings(&town(1, &[0, FORT])), [FORT, 0]);
    }

    #[test]
    fn towns_on_odd_grounds_look_like_others() {
        assert_eq!([0, 1, 8, 9, 10, 11, 15].map(ground_picture), ["sand", "grass", "subterranean", "sand", "volcanic", "snow", "grass"]);
    }

    #[test]
    fn a_new_building_appears_and_the_old_one_goes() {
        let mut view = TownView { kind: Some(0), ..TownView::default() };
        let id = ObjectId(1);
        view.notice_changes(id, vec![0], 0.);
        assert!(view.fades.is_empty());
        view.notice_changes(id, vec![1], 10.);
        assert_eq!(view.drawn(), [0, 1]);
        let half = 10. + FADE_SECONDS / 2.;
        assert!((view.strength(0, half) - 0.5).abs() < 0.01 && (view.strength(1, half) - 0.5).abs() < 0.01);
        view.notice_changes(id, vec![1], 11.);
        assert_eq!(view.drawn(), [1]);
        // another town is not being rebuilt
        view.notice_changes(ObjectId(2), vec![0, 3], 12.);
        assert!(view.fades.is_empty());
    }

    #[test]
    fn what_the_mouse_is_on_is_half_as_bright_again() {
        let mut pixels = [100, 200, 0, 77];
        brighten(&mut pixels);
        assert_eq!(pixels, [150, 255, 0, 77]);
    }

    /// Needs the game: every building has its picture, and every kind of town its land.
    #[test]
    fn the_game_has_the_pictures_of_all_towns() {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        for (kind, name) in ALIGNMENTS.iter().enumerate() {
            let buildings = Buildings::load(&res, name).unwrap();
            for &b in ORDER[kind] {
                let layer = layer_name(kind, b).unwrap();
                assert!(buildings.layers.contains_key(layer), "{name} has no {layer}");
                assert!(buildings.layers[layer].layer.rect.top >= SKY as i32, "{name}: {layer} is in the sky");
            }
            for terrain in 0..19 {
                let ground = ground_picture(terrain);
                let layers = read_layers(&res, &format!("town.{name}.{ground}"));
                match layers {
                    Ok(layers) => assert_eq!(layers[0].name.to_lowercase(), "background", "{name} {ground}"),
                    Err(e) => panic!("{name} {ground}: {e}"),
                }
            }
        }
    }
}
