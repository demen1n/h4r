//! The battlefield picture: ground, scenery, units.
//!
//! Not the game's battle screen yet: units and scenery are drawn in our own order (by the
//! near corner), not the game's. What an action did is played by [`crate::playback`]; until
//! it's over the picture is behind the battle.

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use h4_formats::adv_actor::DIRECTIONS;
use h4_formats::animation;
use h4_audio::Audio;
use h4_formats::archive::Resources;
use h4_formats::combat_actor::CombatActorModel;
use h4_formats::recolor::Recolor;
use h4_formats::sprite::{ActorSequence, Rect as Area};
use h4_rules::battle::action::Performed;
use h4_rules::battle::ground_beyond::Beyond;
use h4_rules::battle::ground_heights::Heights;
use h4_rules::battle::scenery::Scenery as PlacedScenery;
use h4_rules::battle::state::{BattleState, BattleUnit, CombatEvent, UnitId, UnitKind, UnitPosition};
use h4_rules::battlefield::{CombatFootprint, FLAG_NO_GRID};
use h4_rules::obstacle_placement::ObstaclePlacement;
use h4_rules::effects::effect;
use h4_rules::missiles::{Impact, SAND};
use h4_rules::spells;
use h4_ui::Screen;
use macroquad::prelude::*;

use crate::castle::{CastleView, Wall};
use crate::files::BattleData;
use crate::ground;
use crate::labels::{Content, Label, Labels};
use crate::messages::Messages;
use crate::sounds::BattleSounds;
use crate::playback::{Clip, Clips, Effect, Playback, Shown, SpellClip, Tint, WalkLengths};
use crate::orders::{unit_at, Click};
use crate::shading::{grid_colors, GridColors, REACH};
use crate::surroundings::{draw_shade, scatter};
use crate::scenery::{cell_corner, draw_part, draw_part_frame, load_scenery, texture, Scenery, SceneryPart};

/// Size of the battlefield picture in its own pixels.
const FIELD: Vec2 = vec2(ground::WIDTH as f32, ground::HEIGHT as f32);

/// Where the battlefield picture is in the window.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    origin: Vec2,
    scale: f32,
}

impl Layout {
    /// As large as fits in this part of the window, in its middle.
    pub fn fit(area: Rect) -> Layout {
        let scale = (area.w / FIELD.x).min(area.h / FIELD.y).max(0.01);
        Layout { origin: area.point() + (area.size() - FIELD * scale) / 2., scale }
    }

    fn to_field(self, window: Vec2) -> Vec2 {
        (window - self.origin) / self.scale
    }

    fn to_window(self, field: Vec2) -> Vec2 {
        self.origin + field * self.scale
    }
}

/// The raised ground: where the points of the field are on its picture.
struct Relief {
    heights: Heights,
}

impl Relief {
    /// How far the ground at a point in cells is above the edges of the field, which are at
    /// their flat place.
    fn lift(&self, x: f32, y: f32) -> f32 {
        self.heights.at(x, y) - self.heights.base() as f32
    }

    /// A point of the ground on the battlefield picture.
    fn point(&self, x: f32, y: f32) -> Vec2 {
        field_point(x, y) - vec2(0., self.lift(x, y))
    }

    /// The cell under a point of the picture. May be off the field.
    fn cell_at(&self, p: Vec2) -> (i32, i32) {
        // the inverse of `field_point`
        let u = (p.x - 590.) / 16.; // y - x
        let v = (p.y - 512.) / 8. + 102.; // x + y
        let flat = (((v - u) / 2.).floor() as i32, ((v + u) / 2.).floor() as i32);
        // The ground only goes straight up or down, so the cell is one above or below the
        // flat one on the screen: 16 pixels to a step. Of several the nearest one is seen.
        let deepest = self.heights.base() / 16 + 2;
        let highest = 255 / 16 + 1;
        for down in (-deepest..=highest).rev() {
            for (dx, dy) in [(1, 0), (0, 1), (0, 0)] {
                let (x, y) = (flat.0 + down + dx, flat.1 + down + dy);
                let [left, top, right, bottom] = self.diamond(x, y);
                if in_triangle(p, left, top, bottom) || in_triangle(p, top, right, bottom) {
                    return (x, y);
                }
            }
        }
        flat
    }

    /// The corners of a cell on the picture: left, top, right, bottom.
    fn diamond(&self, x: i32, y: i32) -> [Vec2; 4] {
        [(x + 1, y), (x, y), (x, y + 1), (x + 1, y + 1)].map(|(x, y)| self.point(x as f32, y as f32))
    }

    fn fill_cell(&self, layout: &Layout, x: i32, y: i32, color: Color) {
        // Half of a cell at the side is off the picture: its corner there goes to the edge.
        let [a, b, c, d] = self.diamond(x, y).map(|p| layout.to_window(vec2(p.x.clamp(0., FIELD.x), p.y)));
        draw_triangle(a, b, c, color);
        draw_triangle(a, c, d, color);
    }
}

/// A point of the field in cells (x = row, y = column, continuous) on the battlefield
/// picture: the cell center formula of `164b40`, `decomp/battlefield.md`.
fn field_point(x: f32, y: f32) -> Vec2 {
    vec2(590. + 16. * (y - x), 512. + 8. * (x + y - 102.))
}

/// Whether `p` is inside triangle `a`, `b`, `c` (either winding).
fn in_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let side = |u: Vec2, v: Vec2| (v - u).perp_dot(p - u);
    let sides = [side(a, b), side(b, c), side(c, a)];
    sides.iter().all(|s| *s >= 0.) || sides.iter().all(|s| *s <= 0.)
}

/// One loaded animation: frames with their placement relative to the feet.
struct Animation {
    frames: Vec<Texture2D>,
    area: Area,
    /// The first frame alone, without its shadow.
    body: Area,
    offset: Vec2,
    fps: u8,
    /// See [`Clip::key_frame`].
    key_frame: u8,
}

/// The picture of a spell or an effect on a unit.
struct SpellPicture {
    pictures: Vec<Texture2D>,
    /// Which picture to show at each step.
    steps: Vec<usize>,
    milliseconds: u32,
    /// Where its upper left corner is, from the point over the unit.
    corner: Vec2,
}

/// Lower than this the game moves a picture down when it would stick out at the top.
const TALL_PICTURE: f32 = 350.;

/// Combat models and animations, loaded on first use. `None` remembers a missing one, so
/// that it isn't looked for again every frame.
#[derive(Default)]
struct Sprites {
    models: HashMap<String, Option<CombatActorModel>>,
    /// By model, action and facing.
    animations: HashMap<(String, &'static str, u8), Option<Animation>>,
    /// The same animations in other colours and without shadows, to be drawn over them.
    tinted: HashMap<(String, &'static str, u8, Tint), Option<Animation>>,
    /// By the number of the spell.
    spells: HashMap<u8, Option<SpellPicture>>,
}

impl Sprites {
    fn model(&mut self, res: &Resources, name: &str) -> Option<&CombatActorModel> {
        self.models
            .entry(name.to_string())
            .or_insert_with(|| {
                let data = res.read(&format!("combat_actor.{name}.h4d")).ok()?;
                CombatActorModel::read(&data).ok()
            })
            .as_ref()
    }

    fn animation(&mut self, res: &Resources, name: &str, action: &'static str, facing: u8) -> Option<&Animation> {
        let key = (name.to_string(), action, facing);
        if !self.animations.contains_key(&key) {
            let loaded = self.model(res, name).and_then(|model| load_animation(res, model, action, facing, None));
            if loaded.is_none() {
                log::warn!("{name}: no animation {action} toward {facing}");
            }
            self.animations.insert(key.clone(), loaded);
        }
        self.animations.get(&key)?.as_ref()
    }

    fn tinted(&mut self, res: &Resources, name: &str, action: &'static str, facing: u8, tint: Tint) -> Option<&Animation> {
        let key = (name.to_string(), action, facing, tint);
        if !self.tinted.contains_key(&key) {
            let recolor = match tint {
                Tint::Ice => Recolor::FROZEN,
                Tint::Stone => Recolor::STONE,
            };
            let loaded = self.model(res, name).and_then(|m| load_animation(res, m, action, facing, Some(recolor)));
            self.tinted.insert(key.clone(), loaded);
        }
        self.tinted.get(&key)?.as_ref()
    }

    /// Spells without a picture of their own have that of misfortune, as in the game
    /// (`462050`).
    fn spell(&mut self, res: &Resources, spell: u8) -> Option<&SpellPicture> {
        self.spells
            .entry(spell)
            .or_insert_with(|| load_spell(res, spell).or_else(|| load_spell(res, effect::MISFORTUNE)))
            .as_ref()
    }
}

fn load_spell(res: &Resources, spell: u8) -> Option<SpellPicture> {
    let keyword = spells::KEYWORDS.get(usize::from(spell))?;
    let data = res.read(&format!("animation.spell.{keyword}.h4d")).ok()?;
    let animation = animation::Animation::read(&data).ok()?;
    let (area, corner) = (animation.bounds()?, animation.corner()?);
    let pictures = (0..animation.pictures.len())
        .map(|i| texture(area.width(), area.height(), &animation.picture(i, area)).ok())
        .collect::<Option<Vec<_>>>()?;
    Some(SpellPicture {
        pictures,
        steps: animation.steps,
        milliseconds: animation.milliseconds.into(),
        corner: vec2(corner.0 as f32, corner.1 as f32),
    })
}

/// `recolor`: only the unit itself in these colours, without the shadow.
fn load_animation(
    res: &Resources,
    model: &CombatActorModel,
    action: &str,
    facing: u8,
    recolor: Option<Recolor>,
) -> Option<Animation> {
    let name = model.sequence(action, DIRECTIONS[usize::from(facing % 8)])?;
    let described = model.action(action)?;
    let mut sequence = res.read(&name).and_then(|d| ActorSequence::read(&d)).ok()?;
    let area = sequence.bounds()?;
    if let Some(recolor) = recolor {
        for frame in &mut sequence.frames {
            *frame = frame.recolored(recolor);
        }
    }
    let frames = (0..sequence.frames.len().max(1))
        .map(|i| texture(area.width(), area.height(), &sequence.compose(i, area, recolor.is_none())).ok())
        .collect::<Option<Vec<_>>>()?;
    Some(Animation {
        frames,
        area,
        body: sequence.frames.first().map_or(area, |frame| frame.rect),
        offset: vec2((sequence.offset.0 + model.offset.0) as f32, (sequence.offset.1 + model.offset.1) as f32),
        fps: described.frames_per_second.max(1),
        key_frame: described.key_frame,
    })
}

/// The sprites together with the archives they come from, to answer the playback.
struct SpriteClips<'a> {
    sprites: &'a mut Sprites,
    res: &'a Resources,
    relief: &'a Relief,
    gate_seconds: f32,
}

impl Clips for SpriteClips<'_> {
    fn gate_seconds(&self) -> f32 {
        self.gate_seconds
    }

    fn clip(&mut self, unit: &BattleUnit, action: &'static str, facing: u8) -> Option<Clip> {
        self.effect_clip(&unit.model_name().ok()?, action, facing)
    }

    fn effect_clip(&mut self, model: &str, action: &'static str, facing: u8) -> Option<Clip> {
        let animation = self.sprites.animation(self.res, model, action, facing)?;
        Some(Clip {
            frames: animation.frames.len(),
            fps: animation.fps.into(),
            key_frame: animation.key_frame.into(),
        })
    }

    fn walk_lengths(&mut self, unit: &BattleUnit) -> Option<WalkLengths> {
        let model = self.sprites.model(self.res, &unit.model_name().ok()?)?;
        Some(WalkLengths {
            prewalk: model.prewalk_length.into(),
            walk: model.walk_length.into(),
            postwalk: model.postwalk_length.into(),
        })
    }

    fn spell_clip(&mut self, spell: u8) -> Option<SpellClip> {
        let picture = self.sprites.spell(self.res, spell)?;
        Some(SpellClip { steps: picture.steps.len(), milliseconds: picture.milliseconds })
    }

    fn missile_stride(&mut self, model: &str) -> Option<u32> {
        Some(self.sprites.model(self.res, model)?.walk_length.into())
    }

    fn muzzle(&mut self, unit: &BattleUnit, facing: u8) -> Option<(i32, i32, i32)> {
        let model = self.sprites.model(self.res, &unit.model_name().ok()?)?;
        Some(model.directional_points[usize::from(facing % 8)])
    }

    fn height(&mut self, unit: &BattleUnit) -> i32 {
        let model = unit.model_name().ok().and_then(|name| self.sprites.model(self.res, &name));
        model.map_or(0, |m| m.height().into())
    }

    fn ground(&self, (x, y): (f32, f32)) -> f32 {
        self.relief.lift(x, y)
    }
}

/// What to point out on the field.
#[derive(Default)]
pub struct Marks {
    /// The unit whose turn it is, or that acts now.
    pub active: Option<UnitId>,
    /// Whom a click would hit.
    pub targets: Vec<UnitId>,
    /// A place to stand, as a footprint corner and size: where a click would lead.
    pub place: Option<((i32, i32), u8)>,
    /// Cells drawn for a spell.
    pub stroke: Vec<(i32, i32)>,
    /// Show the cells, also under scenery.
    pub grid: bool,
    /// Cells to show as within reach (`Options::reach`).
    pub reach: Vec<(i32, i32)>,
}

/// Everything needed to draw one battle.
pub struct BattleView {
    castle: Option<CastleView>,
    ground: Texture2D,
    relief: Relief,
    scenery: PlacedScenery,
    /// Trees and rocks beside the field, from the back to the front.
    around: Vec<ObstaclePlacement>,
    /// Pictures of the placed models, by model index.
    pictures: HashMap<usize, Scenery>,
    sprites: Sprites,
    playback: Playback,
    grid_colors: GridColors,
    labels: Labels,
    messages: Messages,
    rings: Rings,
    sounds: BattleSounds,
}

/// The rings on the ground around units, by the size of the footprint: a golden one for the
/// active unit, another for whom a click would hit (`1f3dd0`).
#[derive(Default)]
struct Rings(HashMap<(&'static str, u8), Option<Scenery>>);

impl Rings {
    /// `name`: `active_shadow` or `target_shadow`.
    fn get(&mut self, res: &Resources, name: &'static str, size: u8) -> Option<&Scenery> {
        let load = || {
            let resource = format!("combat_object.{name}.{size}.h4d");
            load_scenery(res, &resource, true).map_err(|e| log::error!("{resource}: {e}")).ok()
        };
        self.0.entry((name, size)).or_insert_with(load).as_ref()
    }

    /// The rings a unit has now: under the active one and under those that can be chosen.
    fn draw(&mut self, res: &Resources, picture: &UnitPicture, marks: &Marks, relief: &Relief, layout: &Layout, clock: f32) {
        let id = picture.unit.id;
        let rings = [("target_shadow", marks.targets.contains(&id)), ("active_shadow", marks.active == Some(id))];
        for (name, _) in rings.into_iter().filter(|&(_, shown)| shown) {
            let Some(ring) = self.get(res, name, picture.size) else { continue };
            let at = picture.cell();
            let lift = picture.floor + relief.lift(at.0 as f32 + ring.middle.0, at.1 as f32 + ring.middle.1);
            for part in &ring.parts {
                draw_part(part, cell_corner(at.0, at.1) - vec2(0., lift), layout.origin, layout.scale, clock);
            }
        }
    }
}

/// A unit as it is on the screen now.
struct UnitPicture<'a> {
    unit: &'a BattleUnit,
    size: u8,
    shown: &'a Shown,
    /// How high above the ground it stands: on the floor of a castle tower.
    floor: f32,
}

impl UnitPicture<'_> {
    /// The middle of the footprint on the battlefield picture.
    fn feet(&self, relief: &Relief) -> Vec2 {
        let half = f32::from(self.size) / 2.;
        relief.point(self.shown.corner.0 + half, self.shown.corner.1 + half) - vec2(0., self.floor)
    }

    /// The footprint corner, on the nearest cell while walking.
    fn cell(&self) -> (i32, i32) {
        (self.shown.corner.0.round() as i32, self.shown.corner.1.round() as i32)
    }
}

/// The height of the floor under a unit: it is up in a tower once it has come to its middle.
fn floor(battle: &BattleState, shown: &Shown) -> f32 {
    let at = (shown.corner.0.round() as i32, shown.corner.1.round() as i32);
    let Some(tower) = battle.tower_at(UnitPosition { at, size: shown.size }) else { return 0. };
    let place = tower.place_of(shown.size);
    if (place.0 >> 4, place.1 >> 4) == at { f32::from(tower.height) } else { 0. }
}

/// A picture closer than this to the edges of another one is still hidden behind it.
const COVER_MARGIN: f32 = 15.;
/// The colour of cells drawn for a spell.
const STROKE: Color = Color::new(1., 0.8, 0.3, 0.6);
/// How much is left of the color of a unit that stands in the way: 8 of 15.
const SEE_THROUGH: f32 = 8. / 15.;

/// A unit's picture for the question who hides whom.
struct Silhouette {
    /// `None`: a part of a castle.
    id: Option<UnitId>,
    area: macroquad::math::Rect,
    /// Larger is nearer (`1f68f0`): the middle of the footprint, large units a little nearer.
    depth: f32,
}

impl Silhouette {
    fn depth(corner: (f32, f32), size: u8) -> f32 {
        corner.0 + corner.1 + f32::from(size) + f32::from(size.saturating_sub(4))
    }

    /// Whether the other one is behind this one and can't be seen past it (`176520`).
    fn hides(&self, other: &Silhouette) -> bool {
        self.depth > other.depth
            && self.area.left() - COVER_MARGIN <= other.area.left()
            && self.area.right() + COVER_MARGIN >= other.area.right()
            && self.area.top() - COVER_MARGIN <= other.area.top()
            && self.area.bottom() + COVER_MARGIN >= other.area.bottom()
    }
}

/// Something upright on the field.
enum Upright<'a> {
    Unit(&'a UnitPicture<'a>),
    Part(&'a SceneryPart, Vec2),
    /// A part of a castle and how opaque it is.
    Wall(&'a Wall<'a>, f32),
    Effect(&'a Effect),
}

impl BattleView {
    /// Load the pictures for a battle that was started with `data`; `scenery` is what the
    /// start placed on the field, `heights` those of the ground it was started on, `beyond` the
    /// land beside it, `colors` the names of the players' colors, the attacker's first ("gray" for nobody's).
    pub fn new(
        res: &Resources,
        data: &BattleData,
        battle: &BattleState,
        scenery: PlacedScenery,
        heights: Heights,
        beyond: &Beyond,
        colors: [&str; 2],
    ) -> Result<BattleView, String> {
        let mut pictures = HashMap::new();
        for p in &scenery.placed {
            if let Entry::Vacant(slot) = pictures.entry(p.model) {
                slot.insert(load_scenery(res, &data.scenery_name(p.model), true)?);
            }
        }
        // The battle's own seed, so that the same battle always looks the same.
        let seed = match battle.events().first() {
            Some(CombatEvent::Created { seed }) => *seed,
            _ => 0,
        };
        // All parts are of one town: "castle.life.fort.…".
        let whose = scenery.castle.first().and_then(|(name, _)| name.split('.').nth(1));
        let sounds = BattleSounds::of_castle(whose.unwrap_or_default());
        let castle = CastleView::load(res, battle, &scenery.castle)?;
        let ground = ground::paint(res, battle.field(), beyond, &heights, seed)?;
        let mut around = scatter(&scenery.placed, &pictures, battle.field(), beyond, seed);
        around.sort_by_key(|p| p.at.0 + p.at.1);
        Ok(BattleView {
            castle,
            ground: texture(ground::WIDE as i32, (ground.len() / (4 * ground::WIDE)) as i32, &ground)?,
            relief: Relief { heights },
            scenery,
            around,
            pictures,
            sprites: Sprites::default(),
            playback: Playback::new(battle),
            grid_colors: grid_colors(res, battle.field())?,
            labels: Labels::load(res, colors)?,
            messages: Messages::load(res, colors)?,
            rings: Rings::default(),
            sounds,
        })
    }

    /// Show what an action did. The battle must have no further action until this has been
    /// played ([`BattleView::is_playing`]) or skipped.
    pub fn play(&mut self, done: &Performed) {
        self.playback.play(&done.report);
        self.playback.play_rebirths(&done.reborn);
    }

    /// Show what happened by itself as a turn began ([`Playback::play_turn_start`]).
    pub fn play_turn_start(&mut self, events: &[CombatEvent]) {
        self.playback.play_turn_start(events);
    }

    /// The cell under a point of the window. May be off the field.
    pub fn cell_at(&self, layout: &Layout, point: Vec2) -> (i32, i32) {
        self.relief.cell_at(layout.to_field(point))
    }

    /// A click on the picture of somebody in a tower, if that is what is at this point of the
    /// battlefield picture.
    fn click_on_tower(&self, battle: &BattleState, point: Vec2, melee: bool) -> Option<Click> {
        /// About the size of a unit's picture above its feet.
        const BODY: Rect = Rect { x: -25., y: -75., w: 50., h: 85. };
        battle.units().iter().filter(|unit| unit.alive()).find_map(|unit| {
            let (tower, place) = (battle.tower_of(unit.id)?, unit.position?);
            let half = f32::from(place.size) / 2.;
            let feet = self.relief.point(place.at.0 as f32 + half, place.at.1 as f32 + half) - vec2(0., f32::from(tower.height));
            let offset = point - feet;
            let middle = i32::from(place.size) / 2;
            let cell = (place.at.0 + middle, place.at.1 + middle);
            let from_middle = Some((offset.x as i32, offset.y as i32));
            BODY.contains(offset).then_some(Click { cell, from_middle, melee })
        })
    }

    /// A click at a point of the window.
    pub fn click_at(&self, battle: &BattleState, layout: &Layout, point: Vec2, melee: bool) -> Click {
        // Whoever stands in a tower is far above its cells.
        if let Some(click) = self.click_on_tower(battle, layout.to_field(point), melee) {
            return click;
        }
        let cell = self.cell_at(layout, point);
        let under = unit_at(battle, cell).and_then(|id| battle.unit(id)?.position);
        let from_middle = under.map(|p| {
            let half = f32::from(p.size) / 2.;
            let offset = layout.to_field(point) - self.relief.point(p.at.0 as f32 + half, p.at.1 as f32 + half);
            (offset.x as i32, offset.y as i32)
        });
        Click { cell, from_middle, melee }
    }

    pub fn is_playing(&self) -> bool {
        self.playback.is_playing()
    }

    /// Show the battle as it is now, without the rest of the last action.
    pub fn skip(&mut self, battle: &BattleState) {
        self.playback.skip(battle);
    }

    /// Go on with what is being played by `dt` seconds.
    pub fn update(&mut self, res: &Resources, battle: &BattleState, dt: f32) {
        // Loading a new animation can take a while: that time isn't the unit's.
        let dt = dt.min(0.1);
        let gate_seconds = self.castle.as_ref().map_or(0., CastleView::gate_seconds);
        let mut clips = SpriteClips { sprites: &mut self.sprites, res, relief: &self.relief, gate_seconds };
        self.playback.update(battle, &mut clips, dt);
        self.messages.update(dt);
    }

    /// Let everything be heard that has begun since the last call. `battle` is the battle after
    /// the action, as in [`Self::update`].
    pub fn play_sounds(&mut self, battle: &BattleState, audio: &mut Audio) {
        self.sounds.play(self.playback.take_cues(), battle, audio);
    }

    /// Whether the gate of a castle is still opening, closing or falling.
    pub fn gate_moves(&self) -> bool {
        self.castle.as_ref().is_some_and(CastleView::moves)
    }

    /// Fill the window with the battle: the field where `layout` says, the land around it beside. `clock` is the time in seconds, for animations.
    pub fn draw(&mut self, res: &Resources, battle: &BattleState, layout: &Layout, marks: &Marks, clock: f32) {
        clear_background(BLACK);
        let told = self.playback.take_messages();
        // The picture is raised by the whole heights and has room for that above.
        let corner = layout.to_window(vec2(-(ground::SIDE as f32), self.relief.heights.base() as f32 - ground::ROOM as f32));
        draw_texture_ex(&self.ground, corner.x, corner.y, WHITE, DrawTextureParams {
            dest_size: Some(self.ground.size() * layout.scale),
            ..Default::default()
        });
        for placed in &self.around {
            let at = cell_corner(placed.at.0, placed.at.1);
            for part in self.pictures.get(&placed.model).iter().flat_map(|model| &model.parts) {
                draw_part(part, at, layout.origin, layout.scale, clock);
            }
        }
        if let Some(castle) = &mut self.castle {
            castle.update(self.playback.gate(), clock);
            for (at, part) in castle.pavement() {
                draw_part(part, at, layout.origin, layout.scale, clock);
            }
            // A lowered bridge is under everybody and their rings.
            for bridge in castle.walls().filter(|wall| wall.lies) {
                draw_part_frame(bridge.part, bridge.frame, bridge.at, layout.origin, layout.scale, 1.);
            }
        }
        draw_shade(layout.origin, layout.scale);
        if marks.grid {
            draw_grid(battle, &self.grid_colors, &self.relief, layout);
        }
        for &(x, y) in &marks.reach {
            self.relief.fill_cell(layout, x, y, REACH);
        }

        // Far to near, like everything: the patches cover one another.
        let mut sand = self.playback.sand().to_vec();
        sand.sort_by_key(|&(x, y)| (x + y, x));
        for (x, y) in sand {
            let at = (x as f32 + 0.5, y as f32 + 0.5);
            let Impact { model, actions } = SAND;
            let height = self.relief.lift(at.0, at.1);
            let patch = Effect { model: model.into(), action: actions[0], facing: 0, frame: usize::MAX, at, height };
            draw_effect(res, &mut self.sprites, &patch, layout);
        }
        for &(x, y) in &marks.stroke {
            self.relief.fill_cell(layout, x, y, STROKE);
        }

        let (standing, fallen): (Vec<_>, Vec<_>) = battle
            .units()
            .iter()
            .filter_map(|unit| {
                // Whoever has just vanished from the battle is still to be seen falling.
                let shown = self.playback.shown(unit.id)?;
                Some(UnitPicture { unit, size: shown.size, shown, floor: floor(battle, shown) })
            })
            .partition(|picture| picture.shown.alive);

        if let Some((at, size)) = marks.place {
            for (dx, dy) in (CombatFootprint { size }).cells() {
                self.relief.fill_cell(layout, at.0 + dx, at.1 + dy, Color::new(1., 0.9, 0.4, 0.35));
            }
        }

        // The rings are there only while the player chooses, not during an action (`169000`).
        if !self.playback.is_playing() {
            // A spell can also be aimed at the dead. A ring up in a tower is drawn after it.
            for picture in standing.iter().chain(&fallen).filter(|picture| picture.floor == 0.) {
                self.rings.draw(res, picture, marks, &self.relief, layout, clock);
            }
        }

        // Bodies lie on the ground, whoever stands there stands over them.
        for picture in &fallen {
            draw_unit(res, &mut self.sprites, picture, &self.relief, layout, clock, 1.);
        }

        // Whoever hides the active unit or a target is seen through while the player chooses.
        // Trees and rocks are not: in the game only units and parts of a castle are.
        let walls: Vec<Wall> = self.castle.iter().flat_map(CastleView::walls).filter(|wall| !wall.lies).collect();
        let mut wall_alpha = vec![1.; walls.len()];
        let mut see_through: Vec<UnitId> = Vec::new();
        if !self.playback.is_playing() {
            let silhouettes: Vec<Silhouette> =
                standing.iter().filter_map(|p| silhouette(res, &mut self.sprites, p, &self.relief)).collect();
            let chosen = |s: &&Silhouette| s.id.is_some_and(|id| marks.active == Some(id) || marks.targets.contains(&id));
            for hidden in silhouettes.iter().filter(chosen) {
                see_through.extend(silhouettes.iter().filter(|s| s.hides(hidden)).filter_map(|s| s.id));
                for (wall, alpha) in walls.iter().zip(&mut wall_alpha) {
                    let silhouette = Silhouette { id: None, area: wall.part.place(wall.at), depth: wall.middle };
                    if silhouette.hides(hidden) {
                        *alpha = SEE_THROUGH;
                    }
                }
            }
        }

        // Units and scenery pieces far to near, by the screen y of their near corner.
        let mut upright: Vec<(f32, Upright)> = Vec::new();
        for picture in &standing {
            // On top of a tower it is in front of all of it.
            let near = f32::from(picture.size) + if picture.floor > 0. { 8. } else { 0. };
            let corner = field_point(picture.shown.corner.0 + near, picture.shown.corner.1 + near);
            upright.push((corner.y, Upright::Unit(picture)));
        }
        for (placed, segments) in self.scenery.placed.iter().zip(&self.scenery.segments) {
            let Some(model) = self.pictures.get(&placed.model) else { continue };
            let at = cell_corner(placed.at.0, placed.at.1);
            let lift = self.relief.lift(placed.at.0 as f32 + model.middle.0, placed.at.1 as f32 + model.middle.1);
            for part in &model.parts {
                // Segments cleared away for a passage are gone from the field.
                if segments.get(part.segment).is_some_and(|&id| self.scenery.is_removed(id)) {
                    continue;
                }
                upright.push((at.y + part.depth, Upright::Part(part, at - vec2(0., lift))));
            }
        }
        for (wall, alpha) in walls.iter().zip(&wall_alpha) {
            upright.push((wall.at.y + wall.part.depth, Upright::Wall(wall, *alpha)));
        }
        let effects = self.playback.effects();
        for effect in &effects {
            // Like a unit of size 1; an impact is in front of whoever was hit.
            upright.push((field_point(effect.at.0 + 0.5, effect.at.1 + 0.5).y, Upright::Effect(effect)));
        }
        upright.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, picture) in &upright {
            match picture {
                Upright::Part(part, at) => draw_part(part, *at, layout.origin, layout.scale, clock),
                Upright::Wall(wall, alpha) => {
                    draw_part_frame(wall.part, wall.frame, wall.at, layout.origin, layout.scale, *alpha);
                }
                Upright::Unit(picture) => {
                    if picture.floor > 0. && !self.playback.is_playing() {
                        self.rings.draw(res, picture, marks, &self.relief, layout, clock);
                    }
                    let alpha = if see_through.contains(&picture.unit.id) { SEE_THROUGH } else { 1. };
                    draw_unit(res, &mut self.sprites, picture, &self.relief, layout, clock, alpha);
                }
                Upright::Effect(effect) => draw_effect(res, &mut self.sprites, effect, layout),
            }
        }

        // Pictures of spells are over everything on the field; a sign waits while one is played.
        let spells = self.playback.spells();
        for picture in standing.iter().chain(&fallen) {
            let of_unit = spells.iter().filter(|s| s.unit == picture.unit.id);
            let mut shown: Vec<(u8, usize)> = of_unit.map(|s| (s.spell, s.step)).collect();
            if let Some(sign) = picture.shown.sign.filter(|_| shown.is_empty()) {
                let Some(loaded) = self.sprites.spell(res, sign) else { continue };
                // The signs go round and round, whatever the combat speed.
                let step = (clock * 1000. / loaded.milliseconds.max(1) as f32) as usize % loaded.steps.len().max(1);
                shown.push((sign, step));
            }
            for (spell, step) in shown {
                draw_spell(res, &mut self.sprites, picture, (spell, step), &self.relief, layout);
            }
        }

        // The plates are on top of everything. The active one is last: it makes room for the
        // others, which so stay where they were.
        let screen = Screen::current();
        let mut labels: Vec<Label> = standing
            .iter()
            .map(|picture| {
                let model = picture.unit.model_name().ok().and_then(|name| self.sprites.model(res, &name));
                let height = model.map_or(0., |m| f32::from(m.height()));
                Label {
                    head: screen.to_units(layout.to_window(picture.feet(&self.relief) - vec2(0., height))),
                    side: picture.unit.side,
                    selected: marks.active == Some(picture.unit.id),
                    content: label_content(picture),
                }
            })
            .collect();
        labels.sort_by_key(|label| label.selected);
        self.labels.draw(&screen, &labels, clock);

        // A unit of the game's full field is a pixel of its picture.
        let scale = layout.scale / screen.scale;
        for message in told {
            let Some(picture) = standing.iter().chain(&fallen).find(|p| p.unit.id == message.unit) else { continue };
            let model = picture.unit.model_name().ok().and_then(|name| self.sprites.model(res, &name));
            let height = model.map_or(0., |m| f32::from(m.height()));
            let head = screen.to_units(layout.to_window(picture.feet(&self.relief) - vec2(0., height)));
            self.messages.add(res, message, picture.unit.side, head, scale);
        }
        self.messages.draw(&screen);
    }
}

fn label_content(picture: &UnitPicture) -> Content {
    let left = picture.shown.number;
    match picture.unit.kind {
        UnitKind::Creature { .. } => Content::Count(left),
        // Nobody has spell points yet (#231).
        UnitKind::Hero { .. } => Content::Bars { health: (left, picture.unit.hit_points()), spell_points: (0, 0) },
    }
}

/// The grid: a checkerboard over the whole field, also under scenery (`188890`).
fn draw_grid(battle: &BattleState, colors: &GridColors, relief: &Relief, layout: &Layout) {
    let field = battle.field();
    for x in 0..field.row_count() as i32 {
        let Some((start, end)) = field.row_bounds(x) else { continue };
        for y in start..end {
            let hidden = field.cell(x, y).is_some_and(|cell| cell.surface.flags & FLAG_NO_GRID != 0);
            if let Some(color) = colors[((x + y) & 1) as usize].filter(|_| !hidden) {
                relief.fill_cell(layout, x, y, color);
            }
        }
    }
}

/// The picture of a unit at rest. The game takes the frame shown when somebody is chosen;
/// always the first one keeps ours from blinking.
fn silhouette(res: &Resources, sprites: &mut Sprites, picture: &UnitPicture, relief: &Relief) -> Option<Silhouette> {
    let model = picture.unit.model_name().ok()?;
    let anim = sprites.animation(res, &model, "wait", picture.shown.facing)?;
    let at = picture.feet(relief) + anim.offset + vec2(anim.body.left as f32, anim.body.top as f32);
    Some(Silhouette {
        id: Some(picture.unit.id),
        area: macroquad::math::Rect::new(at.x, at.y, anim.body.width() as f32, anim.body.height() as f32),
        // Up in a tower it is nearer than everything.
        depth: if picture.floor > 0. { f32::INFINITY } else { Silhouette::depth(picture.shown.corner, picture.size) },
    })
}

fn draw_unit(
    res: &Resources,
    sprites: &mut Sprites,
    picture: &UnitPicture,
    relief: &Relief,
    layout: &Layout,
    clock: f32,
    alpha: f32,
) {
    let Ok(model) = picture.unit.model_name() else { return };
    let facing = picture.shown.facing;
    let (action, frame) = match picture.shown.action {
        Some((action, frame)) if sprites.animation(res, &model, action, facing).is_some() => (action, Some(frame)),
        _ => ("wait", None),
    };
    let Some(anim) = sprites.animation(res, &model, action, facing) else { return };
    let frame = match frame {
        Some(frame) => frame.min(anim.frames.len() - 1),
        None => (clock * f32::from(anim.fps)) as usize % anim.frames.len(),
    };
    draw_frame(anim, frame, picture.feet(relief), layout, alpha);
    // The game computes the colours in between; laying the new ones over the old ones more
    // and more looks the same and needs no new pictures.
    if let Some((tint, share)) = picture.shown.tint {
        if let Some(anim) = sprites.tinted(res, &model, action, facing, tint) {
            draw_frame(anim, frame, picture.feet(relief), layout, share * alpha);
        }
    }
}

/// A missile or its impact.
fn draw_effect(res: &Resources, sprites: &mut Sprites, effect: &Effect, layout: &Layout) {
    let Some(anim) = sprites.animation(res, &effect.model, effect.action, effect.facing) else { return };
    let at = field_point(effect.at.0, effect.at.1) - vec2(0., effect.height);
    draw_frame(anim, effect.frame.min(anim.frames.len() - 1), at, layout, 1.);
}

/// A step of a spell's picture over the head of a unit (`1f6b90`).
fn draw_spell(
    res: &Resources,
    sprites: &mut Sprites,
    picture: &UnitPicture,
    (spell, step): (u8, usize),
    relief: &Relief,
    layout: &Layout,
) {
    let model = picture.unit.model_name().ok().and_then(|name| sprites.model(res, &name));
    let height = model.map_or(0., |m| f32::from(m.height()));
    let Some(loaded) = sprites.spell(res, spell) else { return };
    let Some(shown) = loaded.steps.get(step).and_then(|&i| loaded.pictures.get(i)) else { return };
    let mut at = picture.feet(relief) - vec2(0., height) + loaded.corner;
    if shown.height() < TALL_PICTURE {
        at.y = at.y.max(0.);
    }
    let at = layout.to_window(at);
    draw_texture_ex(shown, at.x, at.y, WHITE, DrawTextureParams {
        dest_size: Some(shown.size() * layout.scale),
        ..Default::default()
    });
}

/// One frame of an animation, standing at a point of the battlefield picture.
fn draw_frame(anim: &Animation, frame: usize, feet: Vec2, layout: &Layout, alpha: f32) {
    let at = layout.to_window(feet + anim.offset + vec2(anim.area.left as f32, anim.area.top as f32));
    draw_texture_ex(&anim.frames[frame], at.x, at.y, Color::new(1., 1., 1., alpha), DrawTextureParams {
        dest_size: Some(vec2(anim.area.width() as f32, anim.area.height() as f32) * layout.scale),
        ..Default::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use h4_rules::battle::ground::BattleGround;
    use h4_rules::random::CombatRandom;

    #[test]
    fn only_a_nearer_unit_that_covers_another_hides_it() {
        let unit = |corner: (f32, f32), size, x, y, w, h| Silhouette {
            id: Some(UnitId(0)),
            area: macroquad::math::Rect::new(x, y, w, h),
            depth: Silhouette::depth(corner, size),
        };
        let small = unit((40., 40.), 3, 100., 100., 40., 60.);
        let large = unit((44., 44.), 6, 90., 110., 80., 90.); // ten pixels too low, which is allowed
        assert!(large.hides(&small));
        assert!(!small.hides(&large));
        assert!(!unit((44., 44.), 6, 90., 116., 80., 90.).hides(&small));
        assert!(!unit((30., 30.), 6, 90., 90., 80., 90.).hides(&small)); // behind it
        assert!(!small.hides(&small));
    }

    #[test]
    fn a_cell_is_found_under_its_own_center() {
        let layout = Layout::fit(Rect::new(0., 100., 1280., 700.));
        let found = |relief: &Relief, (x, y): (i32, i32)| {
            let center = layout.to_window(relief.point(x as f32 + 0.5, y as f32 + 0.5));
            relief.cell_at(layout.to_field(center))
        };
        for heights in [Heights::flat(0), Heights::flat(30)] {
            let relief = Relief { heights };
            for cell in [(0, 51), (50, 50), (51, 20), (101, 51)] {
                assert_eq!(found(&relief, cell), cell);
            }
        }
        // On hills too, except where a nearer slope hides the cell.
        let ground = BattleGround::plain(1);
        let relief = Relief { heights: Heights::hills(&ground, false, &mut CombatRandom::new(7, 1)) };
        let mut lifted = 0;
        for cell in (10..90).flat_map(|x| (40..60).map(move |y| (x, y))) {
            let got = found(&relief, cell);
            assert!(got == cell || got.0 + got.1 > cell.0 + cell.1, "{cell:?} found as {got:?}");
            lifted += usize::from(got == cell && relief.lift(cell.0 as f32, cell.1 as f32).abs() > 16.);
        }
        assert!(lifted > 100, "only {lifted} cells high up or low down");
    }
}
