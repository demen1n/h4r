//! A creature as it stands on the battlefield, in a box of a window.
//!
//! As in the game (`2050c0`, `2054e0`): up to three of them, as many as the box has places for,
//! before a picture of their town's land, and all of it smaller in a small box. In the game
//! they also walk and strike there; ours only wait.

use h4_formats::archive::Resources;
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::sprite::ActorSequence;
use h4_rules::creatures::{CreatureStats, KEYWORDS, TOWN_TYPES};
use h4_ui::{Layers, Screen};
use macroquad::prelude::*;

/// Towns in the names of the pictures, in the order of `TOWN_TYPES`.
const LANDS: [&str; TOWN_TYPES.len()] = ["life", "order", "death", "chaos", "nature", "might"];

/// They look to the lower left.
const LOOKS: &str = "sw";

/// The middle of a cell of a battlefield is so far above its lower corner, for each cell that the
/// creature takes along a side.
const HALF_CELL: f32 = 8.;

/// The box that the places for one, two and three creatures are made for.
const WHOLE: &str = "1_of_1";

/// So much of its animation is behind the one before it, in seconds: they don't move as one.
const BEHIND: f64 = 0.37;

struct Picture {
    creature: usize,
    frames: Vec<Texture2D>,
    /// From the feet to the left upper corner of the frames.
    offset: Vec2,
    frames_per_second: f32,
    /// How much room it needs when it walks, and how far its feet are above the lower edge of
    /// that.
    room: Vec2,
    feet: f32,
}

/// The pictures of the creature shown last: they are large, and only one is looked at.
#[derive(Default)]
pub struct CreaturePicture {
    shown: Option<Picture>,
    /// What can't be loaded isn't tried again in every frame.
    missing: Option<usize>,
    land: Option<(usize, Layers)>,
    /// Places for them in the largest box.
    places: Option<Layers>,
}

impl CreaturePicture {
    pub fn draw(&mut self, res: &Resources, screen: &Screen, creature: usize, stats: &CreatureStats, area: Rect) {
        if self.places.is_none() {
            self.places = Layers::load(res, "control.creature_model").map_err(|e| log::warn!("{e}")).ok();
        }
        let whole = self.places.as_ref().and_then(|p| p.place(WHOLE)).map_or(area.size(), |p| p.size());
        let scale = (area.size() / whole).min_element().min(1.);
        self.draw_land(res, screen, stats.alignment, scale, area);
        if self.shown.as_ref().is_none_or(|p| p.creature != creature) && self.missing != Some(creature) {
            self.shown = load(res, creature).map_err(|e| log::warn!("no picture of creature {creature}: {e}")).ok();
            self.missing = self.shown.is_none().then_some(creature);
        }
        let Some(picture) = self.shown.as_ref().filter(|p| p.creature == creature) else { return };
        let Some(places) = &self.places else { return };
        for (i, feet) in feet_of(picture, places).into_iter().enumerate() {
            picture.draw(screen, area.point() + feet * scale, scale, area, get_time() + i as f64 * BEHIND);
        }
    }

    /// The middle of the land of the creature's town.
    fn draw_land(&mut self, res: &Resources, screen: &Screen, alignment: usize, scale: f32, area: Rect) {
        if self.land.as_ref().is_none_or(|(known, _)| *known != alignment) {
            let Some(name) = LANDS.get(alignment) else { return };
            let land = Layers::load(res, &format!("control.creature_model.{name}"));
            self.land = land.map_err(|e| log::warn!("{e}")).ok().map(|land| (alignment, land));
        }
        let Some((_, land)) = &self.land else { return };
        if let Some(whole) = land.place("background") {
            // as much smaller as the creature
            let size = (area.size() / scale).min(whole.size());
            let from = (whole.size() - size) / 2.;
            land.draw_resized(screen, "background", Rect::new(from.x, from.y, size.x, size.y), area);
        }
    }
}

/// Where the creatures stand in the largest box: three of them if each has room in its place,
/// or else two, or one.
fn feet_of(picture: &Picture, places: &Layers) -> Vec<Vec2> {
    let of = |count: usize| (1..=count).filter_map(|i| places.place(&format!("{i}_of_{count}"))).collect::<Vec<_>>();
    let has_room = |places: &[Rect]| places.iter().all(|p| picture.room.cmple(p.size()).all());
    let chosen = [3, 2].map(of).into_iter().find(|places| has_room(places)).unwrap_or_else(|| of(1));
    chosen.iter().map(|p| p.center() + vec2(0., picture.room.y / 2. - picture.feet)).collect()
}

impl Picture {
    /// One creature. Large ones are bigger than the box: what is outside `area` is left out.
    fn draw(&self, screen: &Screen, feet: Vec2, scale: f32, area: Rect, time: f64) {
        let frame = (time * f64::from(self.frames_per_second)) as usize % self.frames.len().max(1);
        let Some(texture) = self.frames.get(frame) else { return };
        let corner = feet + self.offset * scale;
        let whole = Rect::new(corner.x, corner.y, texture.width() * scale, texture.height() * scale);
        let Some(seen) = whole.intersect(area).filter(|seen| seen.w > 0. && seen.h > 0.) else { return };
        let to = screen.to_window(seen);
        let part = Rect::new((seen.x - whole.x) / scale, (seen.y - whole.y) / scale, seen.w / scale, seen.h / scale);
        draw_texture_ex(texture, to.x, to.y, WHITE, DrawTextureParams { dest_size: Some(to.size()), source: Some(part), ..Default::default() });
    }
}

fn load(res: &Resources, creature: usize) -> Result<Picture, String> {
    let name = KEYWORDS.get(creature).ok_or("there is no such creature")?;
    let model = res.read(&format!("combat_actor.{name}.h4d")).and_then(|data| CombatActorModel::read(&data)).map_err(|e| e.to_string())?;
    let read = |action: &str| {
        let sequence = model.sequence(action, LOOKS)?;
        res.read(&sequence).and_then(|data| ActorSequence::read(&data)).map_err(|e| log::warn!("{sequence}: {e}")).ok()
    };
    let frames = read("wait").ok_or("it has no animation")?;
    let area = frames.bounds().ok_or("the animation is empty")?;
    let (Ok(width), Ok(height)) = (u16::try_from(area.width()), u16::try_from(area.height())) else { return Err("too large".into()) };
    let textures = (0..frames.frames.len()).map(|i| {
        let texture = Texture2D::from_rgba8(width, height, &frames.compose(i, area, true));
        // mostly drawn smaller than it is
        texture.set_filter(FilterMode::Linear);
        texture
    });
    // (those who can't walk are measured as they wait)
    let walking = read("walk").and_then(|walk| walk.bounds()).unwrap_or(area);
    Ok(Picture {
        room: vec2(walking.width() as f32, walking.height() as f32),
        feet: model.footprint_size() as f32 * HALF_CELL,
        creature,
        frames: textures.collect(),
        offset: vec2((area.left + frames.offset.0 + model.offset.0) as f32, (area.top + frames.offset.1 + model.offset.1) as f32),
        frames_per_second: model.action("wait").map_or(10., |a| f32::from(a.frames_per_second)).max(1.),
    })
}
