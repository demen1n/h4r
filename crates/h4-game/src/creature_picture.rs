//! A creature as it stands on the battlefield, in a box of a window.
//!
//! The game shows such models too (`204fd0`), before a picture of their town's land; which way
//! they look there and how they move isn't read yet: ours wait as in a battle.

use h4_formats::archive::Resources;
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::sprite::ActorSequence;
use h4_rules::creatures::{CreatureStats, KEYWORDS, TOWN_TYPES};
use h4_ui::{Layers, Screen};
use macroquad::prelude::*;

/// Towns in the names of the pictures, in the order of `TOWN_TYPES`.
const LANDS: [&str; TOWN_TYPES.len()] = ["life", "order", "death", "chaos", "nature", "might"];

/// The feet stand so high above the lower edge of the box, in parts of its height.
const FEET: f32 = 0.22;

struct Picture {
    creature: usize,
    frames: Vec<Texture2D>,
    /// From the feet to the left upper corner of the frames.
    offset: Vec2,
    frames_per_second: f32,
}

/// The pictures of the creature shown last: they are large, and only one is looked at.
#[derive(Default)]
pub struct CreaturePicture {
    shown: Option<Picture>,
    /// What can't be loaded isn't tried again in every frame.
    missing: Option<usize>,
    land: Option<(usize, Layers)>,
}

impl CreaturePicture {
    pub fn draw(&mut self, res: &Resources, screen: &Screen, creature: usize, stats: &CreatureStats, area: Rect) {
        self.draw_land(res, screen, stats.alignment, area);
        if self.shown.as_ref().is_none_or(|p| p.creature != creature) && self.missing != Some(creature) {
            self.shown = load(res, creature).map_err(|e| log::warn!("no picture of creature {creature}: {e}")).ok();
            self.missing = self.shown.is_none().then_some(creature);
        }
        let Some(picture) = self.shown.as_ref().filter(|p| p.creature == creature) else { return };
        let frame = (get_time() as f32 * picture.frames_per_second) as usize % picture.frames.len().max(1);
        let Some(texture) = picture.frames.get(frame) else { return };
        let feet = vec2(area.center().x, area.bottom() - area.h * FEET);
        // large ones are bigger than the box: what is outside is left out
        let corner = (feet + picture.offset).round();
        let whole = Rect::new(corner.x, corner.y, texture.width(), texture.height());
        let Some(seen) = whole.intersect(area).filter(|seen| seen.w > 0. && seen.h > 0.) else { return };
        let to = screen.to_window(seen);
        let part = Rect::new(seen.x - whole.x, seen.y - whole.y, seen.w, seen.h);
        draw_texture_ex(texture, to.x, to.y, WHITE, DrawTextureParams { dest_size: Some(to.size()), source: Some(part), ..Default::default() });
    }

    /// The middle of the land of the creature's town.
    fn draw_land(&mut self, res: &Resources, screen: &Screen, alignment: usize, area: Rect) {
        if self.land.as_ref().is_none_or(|(known, _)| *known != alignment) {
            let Some(name) = LANDS.get(alignment) else { return };
            let land = Layers::load(res, &format!("control.creature_model.{name}"));
            self.land = land.map_err(|e| log::warn!("{e}")).ok().map(|land| (alignment, land));
        }
        let Some((_, land)) = &self.land else { return };
        if let Some(whole) = land.place("background") {
            let size = area.size().min(whole.size());
            let from = ((whole.size() - size) / 2.).floor();
            land.draw_part(screen, "background", Rect::new(from.x, from.y, size.x, size.y), area.point());
        }
    }
}

fn load(res: &Resources, creature: usize) -> Result<Picture, String> {
    let name = KEYWORDS.get(creature).ok_or("there is no such creature")?;
    let model = res.read(&format!("combat_actor.{name}.h4d")).and_then(|data| CombatActorModel::read(&data)).map_err(|e| e.to_string())?;
    let sequence = model.sequence("wait", "se").ok_or("it has no animation")?;
    let frames = res.read(&sequence).and_then(|data| ActorSequence::read(&data)).map_err(|e| e.to_string())?;
    let area = frames.bounds().ok_or("the animation is empty")?;
    let (Ok(width), Ok(height)) = (u16::try_from(area.width()), u16::try_from(area.height())) else { return Err("too large".into()) };
    let textures = (0..frames.frames.len()).map(|i| {
        let texture = Texture2D::from_rgba8(width, height, &frames.compose(i, area, true));
        texture.set_filter(FilterMode::Nearest);
        texture
    });
    Ok(Picture {
        creature,
        frames: textures.collect(),
        offset: vec2((area.left + frames.offset.0 + model.offset.0) as f32, (area.top + frames.offset.1 + model.offset.1) as f32),
        frames_per_second: model.action("wait").map_or(10., |a| f32::from(a.frames_per_second)).max(1.),
    })
}
