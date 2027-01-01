//! The pictures of a castle on the battlefield (`decomp/siege.md`): the pavement lies on the
//! ground, walls and towers stand among the units, and the gate opens, closes and breaks.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_rules::battle::siege::GateLook;
use h4_rules::battle::state::BattleState;
use macroquad::prelude::*;

use crate::scenery::{load_scenery, Scenery, SceneryPart};

/// Obstacle types of the parts.
const GATE: u16 = 0x22;
const PAVEMENT: u16 = 0x25;

/// Something upright of a castle, as it is now.
pub struct Wall<'a> {
    pub part: &'a SceneryPart,
    /// The upper corner of its model on the battlefield picture.
    pub at: Vec2,
    pub frame: usize,
    /// How near it is: x + y of the middle of its footprint, in cells.
    pub middle: f32,
    /// An open gate is a bridge on the ground.
    pub lies: bool,
}

/// One part and where the upper corner of its model is on the battlefield picture.
struct Placed {
    at: Vec2,
    /// x + y of that corner, in cells.
    corner: f32,
    model: Scenery,
}

pub struct CastleView {
    parts: Vec<Placed>,
    gate: Option<GateView>,
}

struct GateView {
    at: Vec2,
    /// x + y of that corner, in cells.
    corner: f32,
    /// Every look is a model of its own. Its animation is the opening; that of the broken gate
    /// is its fall.
    looks: HashMap<GateLook, Scenery>,
    look: GateLook,
    open: bool,
    /// How much of the animation has been shown, in frames.
    frame: f32,
    /// It is on its way.
    moves: bool,
    /// When it was drawn last, in seconds.
    clock: f32,
}

/// A point in 1/16 of a cell (x, y) on the battlefield picture, as `scenery::cell_corner`.
fn point((x, y): (i32, i32)) -> Vec2 {
    vec2(590. + (y - x) as f32, 512. + (x + y) as f32 / 2. - 816.)
}

impl CastleView {
    /// `parts`: names of models and their places, as `h4_rules::battle::scenery::Scenery` has
    /// them. `None` if there are none.
    pub fn load(res: &Resources, battle: &BattleState, parts: &[(String, (i32, i32))]) -> Result<Option<CastleView>, String> {
        if parts.is_empty() {
            return Ok(None);
        }
        let load = |name: &str| load_scenery(res, &format!("combat_object.{name}.h4d"), true).map_err(|e| format!("{name}: {e}"));
        let mut castle = CastleView { parts: Vec::new(), gate: None };
        for (name, position) in parts {
            let (at, model) = (point(*position), load(name)?);
            let corner = (position.0 + position.1) as f32 / 16.;
            let gate = battle.siege().and_then(|siege| siege.gate.as_ref());
            let (Some(gate), Some((stem, _)), GATE) = (gate, name.rsplit_once('.'), model.kind) else {
                castle.parts.push(Placed { at, corner, model });
                continue;
            };
            let all = [GateLook::Intact, GateLook::LightDamage, GateLook::HeavyDamage, GateLook::Destroyed];
            let looks = all.map(|look| load(&format!("{stem}.{}", look.suffix())).map(|model| (look, model)));
            castle.gate = Some(GateView {
                at,
                corner,
                looks: looks.into_iter().collect::<Result<_, _>>()?,
                look: gate.look(),
                open: gate.open,
                // A battle that is already under way begins with the end of it.
                frame: if gate.lets_through() { f32::INFINITY } else { 0. },
                moves: false,
                clock: 0.,
            });
        }
        Ok(Some(castle))
    }

    /// Go on with the animation of the gate: `now` is how it should look by now.
    pub fn update(&mut self, now: Option<(GateLook, bool)>, clock: f32) {
        let (Some(gate), Some((look, open))) = (&mut self.gate, now) else { return };
        if look == GateLook::Destroyed && gate.look != look {
            gate.frame = 0.;
        }
        (gate.look, gate.open) = (look, open);
        let parts = gate.looks.get(&look).map_or(&[][..], |model| &model.parts);
        let last = parts.iter().map(|part| part.frames.len()).max().unwrap_or(1) - 1;
        let fps = parts.first().map_or(10., |part| part.fps);
        // Nothing was drawn for a while: don't jump.
        let moved = (clock - gate.clock).clamp(0., 0.1) * fps;
        gate.clock = clock;
        let goes_up = open || look == GateLook::Destroyed;
        let moved = if goes_up { moved } else { -moved };
        gate.frame = (gate.frame.min(last as f32) + moved).clamp(0., last as f32);
        gate.moves = if goes_up { gate.frame < last as f32 } else { gate.frame > 0. };
    }

    /// How long the gate takes to open.
    pub fn gate_seconds(&self) -> f32 {
        let parts = self.gate.iter().filter_map(|gate| gate.looks.get(&gate.look)).flat_map(|model| &model.parts);
        parts.map(|part| part.frames.len() as f32 / part.fps).fold(0., f32::max)
    }

    /// Whether the gate is opening, closing or falling.
    pub fn moves(&self) -> bool {
        self.gate.as_ref().is_some_and(|gate| gate.moves)
    }

    /// What lies on the ground, in the order it is drawn.
    pub fn pavement(&self) -> impl Iterator<Item = (Vec2, &SceneryPart)> {
        let lies = self.parts.iter().filter(|placed| placed.model.kind == PAVEMENT);
        lies.flat_map(|placed| placed.model.parts.iter().map(|part| (placed.at, part)))
    }

    /// What stands on it.
    pub fn walls(&self) -> impl Iterator<Item = Wall<'_>> {
        let stands = self.parts.iter().filter(|placed| placed.model.kind != PAVEMENT);
        let walls = stands.flat_map(|placed| {
            let wall = |part| Wall { part, at: placed.at, frame: 0, middle: placed.corner + part.middle, lies: false };
            placed.model.parts.iter().map(wall)
        });
        let gate = self.gate.iter().flat_map(|gate| {
            let model = gate.looks.get(&gate.look);
            model.into_iter().flat_map(|model| &model.parts).map(|part| Wall {
                part,
                at: gate.at,
                frame: gate.frame as usize,
                middle: gate.corner + part.middle,
                lies: gate.open && !gate.moves,
            })
        });
        walls.chain(gate)
    }
}
