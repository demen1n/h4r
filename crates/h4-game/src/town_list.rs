//! The lists of towns, beside the map and in the town window: a small picture of each town with
//! bars that tell how much of it is built, and where on the map it is. And the scroll bar that
//! such lists have.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_rules::obstacle_placement::terrain_class;
use h4_rules::towns::{self, building};
use h4_state::map::{Content, MapObject, ObjectId};
use h4_state::town::Town;
use h4_state::{Color, GameState};
use h4_ui::{Layers, Screen};
use macroquad::prelude::{draw_texture_ex, vec2, DrawTextureParams, Rect, Vec2, WHITE};

use crate::minimap::{place_of, Minimap};
use crate::windows::Scene;

/// Names of the towns' pictures, by town type.
pub const ALIGNMENTS: [&str; 6] = ["life", "order", "death", "chaos", "nature", "might"];
/// The grounds behind the towns in these pictures, by [`terrain_class`].
pub const GROUNDS: [&str; 9] = ["water", "grass", "rough", "swamp", "volcanic", "snow", "sand", "dirt", "subterranean"];

/// The bars over the picture of a town: the buildings they count, by their numbers, and how
/// many of them make a full bar at most (`4b9a0`, lists at VA `0x976628`).
const TOWN_BARS: [(&str, &[usize], usize); 3] = [
    ("misc", &[0, 1, 2, 7, 8, 9, 10, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42], 100),
    ("magic", &[20, 21, 22, 23, 24, 25, 26], 100),
    ("creatures", &[12, 13, 14, 15, 16, 17, 18, 19, 37], 6),
];

/// The towns of a player.
pub fn towns_of(state: &GameState, color: Color) -> Vec<ObjectId> {
    state.objects.iter().filter(|o| o.owner == Some(color) && matches!(o.content, Content::Town(_))).map(|o| o.id).collect()
}

/// What the rows of a list of towns are drawn with. There are two sizes of them.
pub struct TownRows {
    /// The frame, and the places of what is in it.
    pub frame: Layers,
    bars: Layers,
    /// By town type, loaded when first needed. `None`: can't be loaded.
    pictures: HashMap<usize, Option<Layers>>,
}

impl TownRows {
    /// `layers.town.small_list` or `layers.town.list`.
    pub fn load(res: &Resources, name: &str) -> Result<TownRows, String> {
        Ok(TownRows { frame: Layers::load(res, name)?, bars: Layers::load(res, "town.graph")?, pictures: HashMap::new() })
    }

    /// One row, perhaps empty.
    pub fn draw(&mut self, screen: &Screen, scene: &Scene, at: Vec2, object: Option<&MapObject>, chosen: bool, minimap: &mut Minimap) {
        let town = object.and_then(|o| if let Content::Town(town) = &o.content { Some((o, town)) } else { None });
        let Some((object, town)) = town else {
            self.frame.draw(screen, "frame", at);
            return;
        };
        if let Some(place) = self.frame.place("town").map(|p| p.offset(at)) {
            self.draw_picture(screen, scene, place, object, town);
        }
        if let Some(place) = self.frame.place("map").map(|p| p.offset(at)) {
            if let Some(texture) = minimap.picture(object.at.level, place.h as u16) {
                let to = screen.to_window(place);
                let params = DrawTextureParams { dest_size: Some(to.size()), ..Default::default() };
                draw_texture_ex(texture, to.x, to.y, WHITE, params);
            }
            // in the middle of the town
            if let Some(marker) = self.frame.place("marker") {
                let corner = place_of(object.at, &scene.state.map);
                let far = h4_state::Pos { row: object.at.row + object.size.0 - 1, col: object.at.col + object.size.1 - 1, ..object.at };
                let middle = (corner + place_of(far, &scene.state.map)) / 2. * place.size();
                let to = (middle - marker.size() / 2.).clamp(Vec2::ZERO, place.size() - marker.size());
                let part = Rect::new(0., 0., marker.w, marker.h);
                self.frame.draw_part(screen, "marker", part, place.point() + to);
            }
        }
        self.frame.draw(screen, if chosen { "highlighted" } else { "frame" }, at);
        if town.built_today {
            self.frame.draw(screen, "built", at);
        }
    }

    /// The land a town stands on, its walls, and the bars that tell how much of it is built.
    /// The pictures are wider than the place for them: their right end is left out.
    fn draw_picture(&mut self, screen: &Screen, scene: &Scene, area: Rect, object: &MapObject, town: &Town) {
        let pictures = self.pictures.entry(town.town_type).or_insert_with_key(|&kind| {
            let name = ALIGNMENTS.get(kind)?;
            Layers::load(scene.res, &format!("town.{name}.tiny")).map_err(|e| log::error!("{e}")).ok()
        });
        let Some(pictures) = pictures else { return };
        let door = object.doors.first().map_or(object.at, |d| d.inside);
        let ground = scene.state.map.tile(door).map_or(1, |t| terrain_class(t.terrain));
        draw_within(screen, pictures, GROUNDS[ground], area);
        let walls = [(building::CASTLE, "castle"), (building::CITADEL, "citadel"), (building::FORT, "fort")];
        let walls = walls.iter().find(|&&(b, _)| town.built.contains(b)).map_or("village", |&(_, name)| name);
        draw_within(screen, pictures, walls, area);
        for (bar, buildings, most) in TOWN_BARS {
            let (Some(place), Some(picture)) = (pictures.place(bar), self.bars.place(bar)) else { continue };
            let width = town_bar(town, buildings, most, place.w as i32) as f32;
            if width > 0. {
                let part = Rect::new(0., 0., width.min(picture.w).min(area.w - place.x), picture.h);
                let to = area.point() + place.point();
                self.bars.draw_part(screen, &format!("{bar} shadow"), part, to + Vec2::ONE);
                self.bars.draw_part(screen, bar, part, to);
            }
        }
    }
}

/// The game's upright scroll bar.
pub struct Scrollbar(Layers);

impl Scrollbar {
    pub fn load(res: &Resources) -> Result<Scrollbar, String> {
        Layers::load(res, "control.vertical_scroll").map(Scrollbar)
    }

    /// The arrows and the thumb; `at`: 0 at the top, 1 at the bottom.
    pub fn draw(&self, screen: &Screen, bar: Rect, at: f32) {
        let (up, down) = ends_of_scrollbar(bar);
        let mut y = up.y + up.h;
        while let Some(middle) = self.0.place("background").filter(|_| y < down.y) {
            let height = middle.h.min(down.y - y);
            self.0.draw_part(screen, "background", Rect::new(0., 0., middle.w, height), vec2(bar.x, y));
            y += height;
        }
        self.0.draw_part(screen, "up_released", Rect::new(0., 0., up.w, up.h), up.point());
        self.0.draw_part(screen, "down_released", Rect::new(0., 0., down.w, down.h), down.point());
        if let Some(thumb) = self.0.place("thumb") {
            let way = (down.y - up.y - up.h - thumb.h).max(0.);
            let to = vec2(bar.x + thumb.x, up.y + up.h + way * at);
            self.0.draw_part(screen, "thumb", Rect::new(0., 0., thumb.w, thumb.h), to);
        }
    }
}

/// The arrows at the ends of a scroll bar.
pub fn ends_of_scrollbar(bar: Rect) -> (Rect, Rect) {
    // the pictures are a little wider than the places
    let (width, up, down) = (39., 50., 56.);
    (Rect::new(bar.x, bar.y, width, up), Rect::new(bar.x, bar.bottom() - down, width, down))
}

/// Draw a picture at its place in an area, without what reaches beyond the right edge.
fn draw_within(screen: &Screen, layers: &Layers, name: &str, area: Rect) {
    if let Some(place) = layers.place(name) {
        let part = Rect::new(0., 0., place.w.min(area.w - place.x), place.h);
        layers.draw_part(screen, name, part, area.point() + place.point());
    }
}

/// How long a bar over the picture of a town is, in a place of `width` (`4b6f0`).
fn town_bar(town: &Town, buildings: &[usize], most: usize, width: i32) -> i32 {
    let known = |&&b: &&usize| towns::building(town.town_type, b).is_some();
    let possible = buildings.iter().filter(known).count().min(most);
    let built = buildings.iter().filter(known).filter(|&&b| town.built.contains(b)).count();
    if possible == 0 {
        return 0;
    }
    ((width - 1) * built as i32 / possible as i32).min(width - 1)
}

#[cfg(test)]
mod tests {
    use h4_state::town::BuildingSet;

    use super::*;

    #[test]
    fn bars_of_a_town_count_what_it_can_have() {
        let town = |built: &[usize]| Town {
            name: String::new(),
            town_type: 0,
            built: BuildingSet::of(built),
            forbidden: BuildingSet::default(),
            built_today: false,
            days_to_hero: 0,
            days_to_vortex: 0,
            population: Default::default(),
            guild: Vec::new(),
        };
        let guilds = TOWN_BARS[1];
        assert_eq!(town_bar(&town(&[]), guilds.1, guilds.2, 85), 0);
        // haven: five guilds and two libraries
        assert_eq!(town_bar(&town(&[20]), guilds.1, guilds.2, 85), 84 / 7);
        assert_eq!(town_bar(&town(guilds.1), guilds.1, guilds.2, 85), 84);
        // with all eight dwellings the bar is not longer than full
        let dwellings = TOWN_BARS[2];
        assert_eq!(town_bar(&town(&[12, 13, 14, 15, 16, 17, 18, 19]), dwellings.1, dwellings.2, 85), 84);
    }

    #[test]
    fn the_game_has_what_the_lists_draw() {
        let Ok(res) = Resources::open(h4_formats::archive::data_dir(None)) else {
            println!("skipped: no game data");
            return;
        };
        let has = |of: &str, names: &[&str]| {
            let layers = Layers::load(&res, of).unwrap();
            for name in names {
                assert!(layers.place(name).is_some(), "{of} has no {name}");
            }
        };
        for list in ["town.small_list", "town.list"] {
            has(list, &["frame", "highlighted", "town", "map", "marker", "built"]);
        }
        for alignment in ALIGNMENTS {
            let picture = format!("town.{alignment}.tiny");
            has(&picture, &GROUNDS);
            has(&picture, &["village", "fort", "citadel", "castle"]);
            has(&picture, &TOWN_BARS.map(|(bar, _, _)| bar));
        }
    }
}
