//! Battlefield pictures shared by `h4-battlefield` and `h4-sandbox`: preset backdrops
//! and scenery models cut into square segments. Both binaries include this file with
//! `#[path]`, so it has no crate of its own.
//!
//! Coordinates are battlefield pixels: the 1180×1024 picture where the top corner of
//! cell (x, y) is at `(590 + 16(y − x), 512 + 8(x + y − 102))` (`decomp/battlefield.md`).

// Each binary uses only part of this file, and would warn about the rest.
#![allow(dead_code)]

use h4_formats::archive::Resources;
use h4_formats::battlefield::BattlefieldPreset;
use h4_formats::combat_object::CombatObject;
use h4_formats::sprite::{ActorSequence, Rect};
use h4_rules::battlefield::PlacedObstacle;
use macroquad::prelude::*;

/// The top corner of cell (x, y) in battlefield pixels. Works outside the stored rows
/// too: a model's origin may lie off the field while its pieces are on it.
pub fn cell_corner(x: i32, y: i32) -> Vec2 {
    vec2(590. + 16. * (y - x) as f32, 512. + 8. * (x + y - 102) as f32)
}

/// One layer of a preset backdrop.
pub struct Backdrop {
    pub texture: Texture2D,
    pub area: Rect,
}

/// The backdrop layers of a `battlefield_preset_map` resource.
pub fn load_backdrop(res: &Resources, name: &str) -> Result<Vec<Backdrop>, String> {
    let model = res.read(name).and_then(|b| BattlefieldPreset::read(&b)).map_err(|e| e.to_string())?;
    model
        .layers
        .iter()
        .filter(|l| !l.is_empty())
        .map(|l| Ok(Backdrop { texture: texture(l.rect.width(), l.rect.height(), &l.to_rgba())?, area: l.rect }))
        .collect()
}

pub fn draw_backdrop(layers: &[Backdrop], origin: Vec2, scale: f32) {
    for l in layers {
        draw_texture_ex(&l.texture, origin.x + l.area.left as f32 * scale, origin.y + l.area.top as f32 * scale, WHITE, DrawTextureParams {
            dest_size: Some(vec2(l.area.width() as f32, l.area.height() as f32) * scale),
            ..Default::default()
        });
    }
}

/// One drawable square piece of a scenery model.
pub struct SceneryPart {
    /// Position relative to the model origin, in battlefield pixels.
    pub anchor: Vec2,
    /// Screen y of the segment's near (bottom) corner, relative to the model origin:
    /// what decides which piece is drawn over which.
    pub depth: f32,
    pub frames: Vec<Texture2D>,
    pub area: Rect,
    pub offset: Vec2,
    pub fps: f32,
    /// Index of the segment in `CombatObject::segments`, like in `Scenery::collision`.
    pub segment: usize,
}

/// A scenery model: its pictures and its segments for the battlefield grid.
pub struct Scenery {
    pub parts: Vec<SceneryPart>,
    pub details: String,
    /// Every segment, relative to the model origin, with occupant IDs 1, 2, … in
    /// segment order (a caller placing several models assigns its own). Non-blocking
    /// segments are here too: they can make the ground rough or stop shots.
    pub collision: Vec<PlacedObstacle>,
}

pub fn texture(width: i32, height: i32, rgba: &[u8]) -> Result<Texture2D, String> {
    let w = u16::try_from(width).map_err(|_| "invalid image width")?;
    let h = u16::try_from(height).map_err(|_| "invalid image height")?;
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    let t = Texture2D::from_rgba8(w, h, rgba);
    t.set_filter(FilterMode::Nearest);
    Ok(t)
}

/// The segments of a `combat_object` resource, without loading any pictures.
pub fn scenery_segments(res: &Resources, name: &str) -> Result<Vec<PlacedObstacle>, String> {
    let model = res.read(name).and_then(|b| CombatObject::read(&b)).map_err(|e| e.to_string())?;
    collision(&model)
}

fn collision(model: &CombatObject) -> Result<Vec<PlacedObstacle>, String> {
    model
        .segments()
        .map_err(|e| e.to_string())?
        .iter()
        .enumerate()
        .map(|(i, segment)| PlacedObstacle::from_segment(model, segment, (0, 0), i as u32 + 1).map_err(str::to_owned))
        .collect()
}

/// A `combat_object` resource with its pictures (`shadow` — with the shadow layers).
pub fn load_scenery(res: &Resources, name: &str, shadow: bool) -> Result<Scenery, String> {
    let model = res.read(name).and_then(|b| CombatObject::read(&b)).map_err(|e| e.to_string())?;
    let segments = model.segments().map_err(|e| e.to_string())?;
    let mut parts = Vec::new();
    for (index, segment) in segments.iter().enumerate() {
        // The native crop can retain empty segments. They still take part in
        // collision, but have no pixels to upload.
        let Some(area) = segment.image.bounds() else {
            continue;
        };
        let image: &ActorSequence = &segment.image;
        let frames = (0..image.frames.len().max(1))
            .map(|i| texture(area.width(), area.height(), &image.compose(i, area, shadow)))
            .collect::<Result<Vec<_>, _>>()?;
        let (x, y) = segment.at;
        parts.push(SceneryPart {
            anchor: vec2(16. * (y - x) as f32, 8. * (x + y) as f32),
            depth: 8. * (x + y + 2 * i32::from(segment.size)) as f32,
            frames,
            area,
            offset: vec2(image.offset.0 as f32, image.offset.1 as f32),
            fps: f32::from(model.header.frames_per_second.max(1)),
            segment: index,
        });
    }
    Ok(Scenery {
        parts,
        collision: collision(&model)?,
        details: format!(
            "type {} / {}, properties {:?}",
            model.header.type_id, model.header.type_name, model.header.properties
        ),
    })
}

/// Draw one frame of a scenery piece whose model origin is at `at` (battlefield pixels).
pub fn draw_part(part: &SceneryPart, at: Vec2, origin: Vec2, scale: f32, elapsed: f32) {
    let index = (elapsed * part.fps) as usize % part.frames.len();
    let pos = origin + (at + part.anchor + part.offset + vec2(part.area.left as f32, part.area.top as f32)) * scale;
    draw_texture_ex(&part.frames[index], pos.x, pos.y, WHITE, DrawTextureParams {
        dest_size: Some(vec2(part.area.width() as f32, part.area.height() as f32) * scale),
        ..Default::default()
    });
}
