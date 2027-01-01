//! Automatic scenery of a battle: the obstacle placer and the obstruction pass run on
//! the battle's own field with the battle's own dice.
//!
//! In the exe both live on the battlefield object: the placer (`20a270`,
//! `decomp/obstacle_placement.md`) rolls the battlefield's generator with purposes
//! 0x1e..0x23, so its rolls belong to the battle just like the damage rolls. Here they
//! go through [`BattleState::roll`]: they are written to the log and the generator's
//! counters, and a JSON snapshot taken afterwards replays them like any other roll.
//!
//! Purposes from 30 (0x1e) up reduce the ids modulo 200, not the battle's own modulus
//! (`crate::random`), so the placement depends on the seed only, as in the obstacle
//! vectors.
//!
//! Rules don't open game archives, so the caller turns a model into its segments
//! (`CombatObject::segments` + `PlacedObstacle::from_segment`): only the image knows
//! which square pieces of a compound model exist.

use std::collections::BTreeSet;

use h4_formats::combat_object::CombatHeaderEntry;

use super::state::BattleState;
use crate::battlefield::PlacedObstacle;
use crate::obstacle_placement::{place_obstacles, ObstaclePlacement, ObstacleWeights, PlacerContext};
use crate::obstruction::open_cut_off_areas;

/// Obstacle types from `castle_gate` (0x22) up are castle parts: the obstruction pass
/// never removes them (`decomp/obstacle_placement.md`).
const FIRST_CASTLE_TYPE: u16 = 0x22;

/// What [`BattleState::place_scenery`] put on the field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scenery {
    /// The placer's choices, in its order (indices into the `models` given).
    pub placed: Vec<ObstaclePlacement>,
    /// For each placement, the occupant IDs of its segments, in the order the caller
    /// gave the segments. A segment the obstruction pass removed keeps its ID here.
    pub segments: Vec<Vec<u32>>,
    /// Segments the obstruction pass took off the field to open the way to cut-off
    /// places (empty on a bridge, where the exe skips that pass).
    pub removed: Vec<u32>,
    /// The parts of a castle, in the order of its file: models and places as in
    /// [`super::siege::CastlePart`].
    pub castle: Vec<(String, (i32, i32))>,
}

impl Scenery {
    /// Whether a segment is still on the field.
    pub fn is_removed(&self, id: u32) -> bool {
        self.removed.contains(&id)
    }
}

impl BattleState {
    /// Choose obstacles for this battle's field and put them on it, then clear the ways
    /// to places they cut off — what the game does before the armies stand up.
    ///
    /// `segments(model)` gives the pieces of `models[model]` with positions relative to
    /// the model's top-left cell; their occupant IDs are ignored (each segment gets a
    /// fresh one here). Non-blocking pieces belong on the field too: shrubs make the
    /// ground rough and some scenery obstructs shots without blocking.
    ///
    /// Only before deployment: the placer keeps the start slots free itself and units
    /// standing on the field would be seen as scenery. Fails without changing anything.
    pub fn place_scenery(
        &mut self,
        models: &[CombatHeaderEntry],
        weights: &ObstacleWeights,
        context: &PlacerContext,
        segments: &dyn Fn(usize) -> Result<Vec<PlacedObstacle>, String>,
    ) -> Result<Scenery, String> {
        if self.turns().round != 0 || self.units().iter().any(|u| u.position.is_some()) {
            return Err("scenery is placed before the armies are deployed".into());
        }
        // Work on a copy, so an error leaves the battle as it was (rolls included).
        let mut trial = self.clone();
        // The placer reads the field while the battle rolls the dice: give it a copy
        // of the field, since the battle can't lend both at once.
        let field = trial.field().clone();
        let placed = place_obstacles(&field, models, weights, context, &mut trial);

        // Fresh IDs above every unit and every object already on the field.
        let mut next_id = used_ids(&trial).last().copied().unwrap_or(0);
        let mut scenery = Scenery { placed, ..Default::default() };
        // Which placement each ID belongs to, for the "removable" question below.
        let mut owner_of = std::collections::BTreeMap::new();
        for (index, p) in scenery.placed.iter().enumerate() {
            let model = models.get(p.model).ok_or("the placer chose an unknown model")?;
            let mut ids = Vec::new();
            for piece in segments(p.model).map_err(|e| format!("{}: {e}", model.name))? {
                next_id = next_id.checked_add(1).ok_or("scenery IDs exhausted")?;
                let mut obstacle = piece;
                obstacle.at = (
                    p.at.0.checked_add(piece.at.0).ok_or("scenery coordinate overflow")?,
                    p.at.1.checked_add(piece.at.1).ok_or("scenery coordinate overflow")?,
                );
                obstacle.occupant.id = next_id;
                trial
                    .field_mut()
                    .add_obstacle(obstacle)
                    .map_err(|e| format!("{} at {:?}: {e}", model.name, obstacle.at))?;
                owner_of.insert(next_id, index);
                ids.push(next_id);
            }
            scenery.segments.push(ids);
        }

        // The exe skips the obstruction pass in a battle on a bridge.
        if !context.on_bridge {
            let removable = |id: u32| {
                owner_of.get(&id).is_some_and(|&index| {
                    models[scenery.placed[index].model].header.resolved_type() < FIRST_CASTLE_TYPE
                })
            };
            let opening = open_cut_off_areas(trial.field_mut(), context.siege.is_some(), removable);
            scenery.removed = opening.removed;
        }
        *self = trial;
        Ok(scenery)
    }
}

/// Every ID in use: units and objects on the field.
fn used_ids(battle: &BattleState) -> BTreeSet<u32> {
    let mut ids: BTreeSet<u32> = battle.units().iter().map(|u| u.id.0).collect();
    let field = battle.field();
    for x in 0..field.row_count() as i32 {
        let Some((start, end)) = field.row_bounds(x) else { continue };
        for y in start..end {
            if let Some(cell) = field.cell(x, y) {
                ids.extend(cell.occupants.iter().map(|o| o.id));
            }
        }
    }
    ids
}
