//! The battlefield picture: ground, scenery, units.
//!
//! Not the game's battle screen yet: there is no backdrop (#202), so the ground is a plain
//! color; units only stand and never play their attacks (#58); units and scenery are drawn
//! in our own order (by the near corner), not the game's.

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use h4_formats::adv_actor::DIRECTIONS;
use h4_formats::archive::Resources;
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::sprite::{ActorSequence, Rect};
use h4_rules::battle::scenery::Scenery as PlacedScenery;
use h4_rules::battle::state::{BattleState, BattleUnit, UnitId, UnitKind};
use h4_rules::battle::Side;
use h4_rules::battlefield::CombatFootprint;
use macroquad::prelude::*;

use crate::files::BattleData;
use crate::scenery::{cell_corner, draw_part, load_scenery, texture, Scenery, SceneryPart};

/// Size of the battlefield picture in its own pixels.
const FIELD: Vec2 = vec2(1180., 1024.);

/// A color for each ground a battlefield can have (terrain ids 0..=8, see
/// `h4_rules::battle::terrain_costs`), to paint the field without a backdrop.
const GROUND_COLORS: [[u8; 3]; 9] = [
    [40, 70, 110],   // water
    [52, 70, 44],    // grass
    [84, 72, 50],    // rough
    [46, 58, 48],    // swamp
    [56, 42, 40],    // volcanic
    [150, 156, 166], // snow
    [150, 130, 90],  // sand
    [90, 70, 48],    // dirt
    [56, 50, 58],    // subterranean
];

/// Where the battlefield picture is in the window.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    origin: Vec2,
    scale: f32,
}

impl Layout {
    /// As large as fits in the `window` below a band of `top` pixels for text.
    pub fn fit(window: Vec2, top: f32) -> Layout {
        let scale = (window.x / FIELD.x).min((window.y - top) / FIELD.y).max(0.01);
        Layout { origin: vec2((window.x - FIELD.x * scale) / 2., top), scale }
    }

    /// The cell under a point of the window. May be off the field.
    pub fn cell_at(&self, point: Vec2) -> (i32, i32) {
        // the inverse of `field_point`
        let p = (point - self.origin) / self.scale;
        let u = (p.x - 590.) / 16.; // y - x
        let v = (p.y - 512.) / 8. + 102.; // x + y
        (((v - u) / 2.).floor() as i32, ((v + u) / 2.).floor() as i32)
    }

    fn to_window(self, field: Vec2) -> Vec2 {
        self.origin + field * self.scale
    }

    /// The corners of a cell's diamond in the window.
    fn diamond(&self, x: i32, y: i32) -> [Vec2; 4] {
        let c = self.to_window(field_point(x as f32 + 0.5, y as f32 + 0.5));
        [vec2(-16., 0.), vec2(0., -8.), vec2(16., 0.), vec2(0., 8.)].map(|v| c + v * self.scale)
    }

    fn fill_cell(&self, x: i32, y: i32, color: Color) {
        let [a, b, c, d] = self.diamond(x, y);
        draw_triangle(a, b, c, color);
        draw_triangle(a, c, d, color);
    }

    fn outline_cell(&self, x: i32, y: i32, color: Color) {
        let corners = self.diamond(x, y);
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            draw_line(a.x, a.y, b.x, b.y, 1., color);
        }
    }
}

/// A point of the field in cells (x = row, y = column, continuous) on the battlefield
/// picture: the cell center formula of `164b40`, `decomp/battlefield.md`.
fn field_point(x: f32, y: f32) -> Vec2 {
    vec2(590. + 16. * (y - x), 512. + 8. * (x + y - 102.))
}

/// One loaded animation: frames with their placement relative to the feet.
struct Animation {
    frames: Vec<Texture2D>,
    area: Rect,
    offset: Vec2,
    fps: f32,
}

/// Combat models and animations, loaded on first use. `None` remembers a missing one, so
/// that it isn't looked for again every frame.
#[derive(Default)]
struct Sprites {
    models: HashMap<String, Option<CombatActorModel>>,
    animations: HashMap<(String, usize), Option<Animation>>,
}

impl Sprites {
    /// The unit standing, looking toward `facing`.
    fn standing(&mut self, res: &Resources, name: &str, facing: usize) -> Option<&Animation> {
        let model = self.models.entry(name.to_string()).or_insert_with(|| {
            let data = res.read(&format!("combat_actor.{name}.h4d")).ok()?;
            CombatActorModel::read(&data).ok()
        });
        self.animations
            .entry((name.to_string(), facing))
            // not every model has a waiting animation
            .or_insert_with(|| load_animation(res, model.as_ref()?, &["wait", "fidget", "melee"], facing))
            .as_ref()
    }
}

/// The first of `actions` the model has.
fn load_animation(res: &Resources, model: &CombatActorModel, actions: &[&str], facing: usize) -> Option<Animation> {
    let (name, fps) = actions.iter().find_map(|action| {
        let name = model.sequence(action, DIRECTIONS[facing % 8])?;
        let fps = model.action(action).map(|a| f32::from(a.frames_per_second.max(1)))?;
        Some((name, fps))
    })?;
    let sequence = res.read(&name).and_then(|d| ActorSequence::read(&d)).ok()?;
    let area = sequence.bounds()?;
    let frames = (0..sequence.frames.len().max(1))
        .map(|i| texture(area.width(), area.height(), &sequence.compose(i, area, true)).ok())
        .collect::<Option<Vec<_>>>()?;
    Some(Animation { frames, area, offset: vec2(sequence.offset.0 as f32, sequence.offset.1 as f32), fps })
}

/// What to point out on the field.
#[derive(Default)]
pub struct Marks {
    /// The unit whose turn it is.
    pub active: Option<UnitId>,
    /// A place to stand, as a footprint corner and size: where a click would lead.
    pub place: Option<((i32, i32), u8)>,
    /// Outline the free cells and darken the blocked ones, also under scenery.
    pub grid: bool,
}

/// Everything needed to draw one battle.
pub struct BattleView {
    ground: Color,
    scenery: PlacedScenery,
    /// Pictures of the placed models, by model index.
    pictures: HashMap<usize, Scenery>,
    sprites: Sprites,
}

/// Something upright on the field.
enum Upright<'a> {
    Unit(&'a BattleUnit),
    Part(&'a SceneryPart, Vec2),
}

impl BattleView {
    /// Load the pictures for a battle that was started with `data`; `scenery` is what the
    /// start placed on the field.
    pub fn new(res: &Resources, data: &BattleData, battle: &BattleState, scenery: PlacedScenery) -> Result<BattleView, String> {
        let mut pictures = HashMap::new();
        for p in &scenery.placed {
            if let Entry::Vacant(slot) = pictures.entry(p.model) {
                slot.insert(load_scenery(res, &data.scenery_name(p.model), true)?);
            }
        }
        // the whole field has one ground so far, any cell tells it
        let terrain = battle.field().cell(50, 50).map_or(0, |c| usize::from(c.surface.terrain));
        let [r, g, b] = GROUND_COLORS.get(terrain).copied().unwrap_or(GROUND_COLORS[1]);
        Ok(BattleView { ground: Color::from_rgba(r, g, b, 255), scenery, pictures, sprites: Sprites::default() })
    }

    /// Fill the window with the battle. `clock` is the time in seconds, for animations.
    pub fn draw(&mut self, res: &Resources, battle: &BattleState, layout: &Layout, marks: &Marks, clock: f32) {
        clear_background(self.ground);
        draw_field(battle, layout, marks.grid);

        // Footprints on the ground, colored by side, under every picture.
        let units: Vec<_> = battle.units().iter().filter(|u| u.alive() && u.position.is_some()).collect();
        for unit in &units {
            let p = unit.position.expect("filtered above");
            let alpha = if Some(unit.id) == marks.active { 0.55 } else { 0.25 };
            let tint = match unit.side {
                Side::Attacker => Color::new(0.9, 0.3, 0.2, alpha),
                Side::Defender => Color::new(0.2, 0.4, 0.9, alpha),
            };
            for (dx, dy) in (CombatFootprint { size: p.size }).cells() {
                layout.fill_cell(p.at.0 + dx, p.at.1 + dy, tint);
            }
        }
        if let Some((at, size)) = marks.place {
            for (dx, dy) in (CombatFootprint { size }).cells() {
                layout.fill_cell(at.0 + dx, at.1 + dy, Color::new(1., 0.9, 0.4, 0.35));
            }
        }

        self.draw_upright(res, &units, layout, clock);

        // Stack sizes on top, so trees don't hide them.
        for unit in &units {
            draw_count(unit, layout);
        }
    }

    /// Units and scenery pieces far to near, by the screen y of their near corner.
    fn draw_upright(&mut self, res: &Resources, units: &[&BattleUnit], layout: &Layout, clock: f32) {
        let mut upright: Vec<(f32, Upright)> = Vec::new();
        for &unit in units {
            let p = unit.position.expect("the caller gives units on the field");
            let size = i32::from(p.size);
            upright.push((cell_corner(p.at.0 + size, p.at.1 + size).y, Upright::Unit(unit)));
        }
        for (placed, segments) in self.scenery.placed.iter().zip(&self.scenery.segments) {
            let Some(model) = self.pictures.get(&placed.model) else { continue };
            let at = cell_corner(placed.at.0, placed.at.1);
            for part in &model.parts {
                // Segments cleared away for a passage are gone from the field.
                if segments.get(part.segment).is_some_and(|&id| self.scenery.is_removed(id)) {
                    continue;
                }
                upright.push((at.y + part.depth, Upright::Part(part, at)));
            }
        }
        upright.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, picture) in &upright {
            match picture {
                Upright::Part(part, at) => draw_part(part, *at, layout.origin, layout.scale, clock),
                Upright::Unit(unit) => draw_unit(res, &mut self.sprites, unit, layout, clock),
            }
        }
    }
}

/// The diamond of cells. Without the grid only the blocked ground shows (the field's
/// edges); cells under scenery are left to its pictures.
fn draw_field(battle: &BattleState, layout: &Layout, grid: bool) {
    let field = battle.field();
    for x in 0..field.row_count() as i32 {
        let Some((start, end)) = field.row_bounds(x) else { continue };
        for y in start..end {
            let under_scenery = field.cell(x, y).is_some_and(|c| !c.occupants.is_empty());
            if field.is_blocked(x, y, None) {
                if grid || !under_scenery {
                    layout.fill_cell(x, y, Color::new(0., 0., 0., 0.35));
                }
            } else if grid {
                layout.outline_cell(x, y, Color::new(1., 1., 1., 0.12));
            }
        }
    }
}

/// The middle of a unit's footprint on the battlefield picture.
fn feet(unit: &BattleUnit) -> Option<Vec2> {
    let p = unit.position?;
    let half = f32::from(p.size) / 2.;
    Some(field_point(p.at.0 as f32 + half, p.at.1 as f32 + half))
}

fn draw_unit(res: &Resources, sprites: &mut Sprites, unit: &BattleUnit, layout: &Layout, clock: f32) {
    let (Ok(model), Some(feet)) = (unit.model_name(), feet(unit)) else { return };
    let Some(anim) = sprites.standing(res, &model, usize::from(unit.facing)) else { return };
    let frame = (clock * anim.fps) as usize % anim.frames.len();
    let at = layout.to_window(feet + anim.offset + vec2(anim.area.left as f32, anim.area.top as f32));
    draw_texture_ex(&anim.frames[frame], at.x, at.y, WHITE, DrawTextureParams {
        dest_size: Some(vec2(anim.area.width() as f32, anim.area.height() as f32) * layout.scale),
        ..Default::default()
    });
}

/// How many creatures, or how many hit points the hero has left.
fn draw_count(unit: &BattleUnit, layout: &Layout) {
    let Some(feet) = feet(unit) else { return };
    let count = match unit.kind {
        UnitKind::Creature { .. } => unit.body.count,
        UnitKind::Hero { .. } => unit.top_hit_points(),
    };
    let center = layout.to_window(feet);
    draw_rectangle(center.x - 14., center.y + 4., 28., 16., Color::new(0., 0., 0., 0.7));
    draw_text(count.to_string(), center.x - 11., center.y + 17., 18., WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_is_found_under_its_own_center() {
        let layout = Layout::fit(vec2(1280., 800.), 100.);
        for (x, y) in [(0, 51), (50, 50), (51, 20), (101, 51)] {
            let center = layout.to_window(field_point(x as f32 + 0.5, y as f32 + 0.5));
            assert_eq!(layout.cell_at(center), (x, y));
        }
    }
}
