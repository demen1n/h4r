//! Battlefield pictures: preset backdrops and scenery models cut into square segments.
//!
//! Coordinates are battlefield pixels: the 1180×1024 picture where the top corner of
//! cell (x, y) is at `(590 + 16(y − x), 512 + 8(x + y − 102))` (`decomp/battlefield.md`).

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
    /// The middle of the segment: x + y of its cell from the model origin. What decides in the
    /// game which of two things is nearer.
    pub middle: f32,
    pub frames: Vec<Texture2D>,
    pub area: Rect,
    pub offset: Vec2,
    pub fps: f32,
    /// Index of the segment in `CombatObject::segments`, like in `Scenery::collision`.
    pub segment: usize,
}

impl SceneryPart {
    /// Where its picture is on the battlefield picture if the model origin is at `at`.
    pub fn place(&self, at: Vec2) -> macroquad::math::Rect {
        let corner = at + self.anchor + self.offset + vec2(self.area.left as f32, self.area.top as f32);
        macroquad::math::Rect::new(corner.x, corner.y, self.area.width() as f32, self.area.height() as f32)
    }
}

/// A scenery model: its pictures and its segments for the battlefield grid.
pub struct Scenery {
    /// The obstacle type of the model (`h4_rules::battlefield::OBSTACLE_TYPE_NAMES`).
    pub kind: u16,
    /// The middle of the whole model, in cells from its origin. All its pieces are raised
    /// like the ground there (`237940`).
    pub middle: (f32, f32),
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
            middle: (x + y + i32::from(segment.size)) as f32,
            frames,
            area,
            offset: vec2(image.offset.0 as f32, image.offset.1 as f32),
            fps: f32::from(model.header.frames_per_second.max(1)),
            segment: index,
        });
    }
    let [rows, columns] = model.header.properties.map(f32::from);
    Ok(Scenery {
        kind: model.header.resolved_type(),
        middle: (rows / 2., columns / 2.),
        parts,
        collision: PlacedObstacle::all_segments(&model)?,
        details: format!(
            "type {} / {}, properties {:?}",
            model.header.type_id, model.header.type_name, model.header.properties
        ),
    })
}

/// Draw a scenery piece whose model origin is at `at` (battlefield pixels), its animation
/// going round and round.
pub fn draw_part(part: &SceneryPart, at: Vec2, origin: Vec2, scale: f32, elapsed: f32) {
    draw_part_frame(part, (elapsed * part.fps) as usize % part.frames.len(), at, origin, scale, 1.);
}

/// Draw one frame of a scenery piece, or its last one.
pub fn draw_part_frame(part: &SceneryPart, index: usize, at: Vec2, origin: Vec2, scale: f32, alpha: f32) {
    let index = index.min(part.frames.len() - 1); // a part always has a picture
    let place = part.place(at);
    let pos = origin + place.point() * scale;
    draw_texture_ex(&part.frames[index], pos.x, pos.y, Color::new(1., 1., 1., alpha), DrawTextureParams {
        dest_size: Some(place.size() * scale),
        ..Default::default()
    });
}
