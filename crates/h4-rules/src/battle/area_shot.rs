//! Shots that hit everybody around a point: cyclops, gargantuan, catapult
//! (`decomp/area_shot.md`; aiming and the circle are checked against the executed original,
//! `tests/area_shot_vectors.tsv`). Friends in the circle are hit too.

use crate::abilities;
use crate::battle::attack_angles::rounded_length;
use crate::battle::facing;
use crate::battle::fire_field::{position_in_sixteenths, BattleFire};
use crate::battle::shooting::{footprint_center, range_effect, trace_line_of_fire, FireField, LineOfFire};
use crate::battle::state::{BattleState, BattleUnit, UnitId, UnitKind};
use crate::effects::effect;

/// The circle of an area shot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blast {
    /// In 1/16 of a cell, up to the edge of a footprint.
    pub radius: i32,
    /// A fiery one: whoever resists fire is spared, unless the shot falls right on it.
    pub fiery: bool,
}

/// The circle by the creature's number (`176790`); `None` is a hero.
pub fn blast_of(creature: Option<usize>) -> Blast {
    match creature {
        None => Blast { radius: 0x50, fiery: true },
        Some(0x0d | 0x45) => Blast { radius: 0x50, fiery: false }, // cyclops, gargantuan
        Some(0x47) => Blast { radius: 0x80, fiery: true },         // catapult
        Some(_) => Blast { radius: 0, fiery: false },
    }
}

/// Whether shots with these abilities hit an area (`1faa30`).
pub fn shoots_areas(own: &[u8]) -> bool {
    own.contains(&abilities::AREA_EFFECT) || own.contains(&abilities::LARGE_AREA_EFFECT)
}

/// The distance from a point to the edge of a footprint, in 1/16 of a cell (`1f40f0`);
/// negative inside.
pub fn distance_to_edge(center: (i32, i32), size: i32, point: (i32, i32)) -> i32 {
    let (dx, dy) = (point.0 - center.0, point.1 - center.1);
    (f64::from(dx * dx + dy * dy).sqrt() + 0.5) as i32 - size * 8
}

/// The middle of a cell, in 1/16 of a cell.
pub fn cell_center(cell: (i32, i32)) -> (i32, i32) {
    (cell.0 * 16 + 8, cell.1 * 16 + 8)
}

fn center_of(unit: &BattleUnit) -> Option<(i32, i32)> {
    let position = unit.position?;
    Some(footprint_center(position_in_sixteenths(position), i32::from(position.size)))
}

/// Whether a shot at a cell gets there (`1704b0`): no wall refuses it, and the first unit on
/// the way, if any, stands no nearer than the cell.
pub(super) fn reaches<F: FireField>(field: &F, shooter: F::Ref, cell: (i32, i32)) -> bool {
    let (from, to) = (field.stack(shooter).center, cell_center(cell));
    let (hit, verdict) = trace_line_of_fire(field, shooter, from, to, false, None);
    if verdict == LineOfFire::Blocked {
        return false;
    }
    let Some(first) = hit.map(|unit| field.stack(unit).center) else { return true };
    // How far the cell lies beyond the unit's middle, along the way from the shooter.
    (to.0 - first.0) * (first.0 - from.0) + (to.1 - first.1) * (first.1 - from.1) < 1
}

/// The cell of a unit nearest to the shooter, on the line between their middles (`1f55d0`).
fn near_side<F: FireField>(field: &F, unit: F::Ref, start: (i32, i32), end: (i32, i32)) -> (i32, i32) {
    let way = (end.0 - start.0, end.1 - start.1);
    let steps = way.0.abs().max(way.1.abs());
    let on_way = |i: i32| (start.0 + way.0 * i / steps.max(1), start.1 + way.1 * i / steps.max(1));
    let covered = |cell: (i32, i32)| {
        // Outside the field there is nobody; the exe never asks there.
        (0..field.rows()).contains(&cell.0) && {
            let (from, to) = field.row_bounds(cell.0);
            (from..to).contains(&cell.1) && field.cell(cell.0, cell.1).creature == Some(unit)
        }
    };
    // The middle can lie outside a big unit's cells: go on until the unit begins, then to
    // its last cell.
    let mut i = 0;
    while i < steps && !covered(on_way(i)) {
        i += 1;
    }
    while i < steps && covered(on_way(i + 1)) {
        i += 1;
    }
    on_way(i)
}

/// Where a shot meant for a cell falls: there, or on the near side of the unit under the
/// mouse when somebody stands in the way (the first half of `1710d0`).
pub fn aim<F: FireField>(
    field: &F,
    shooter: F::Ref,
    cell: (i32, i32),
    under_mouse: Option<F::Ref>,
) -> Option<(i32, i32)> {
    if reaches(field, shooter, cell) {
        return Some(cell);
    }
    let whole = |unit| {
        let (x, y) = field.stack(unit).center;
        (x >> 4, y >> 4)
    };
    let unit = under_mouse?;
    let near = near_side(field, unit, whole(unit), whole(shooter));
    reaches(field, shooter, near).then_some(near)
}

impl BattleState {
    /// The circle of a unit's shots, if they hit areas.
    pub fn blast(&self, shooter: UnitId) -> Option<Blast> {
        let unit = self.unit(shooter).filter(|u| shoots_areas(u.abilities()))?;
        Some(blast_of(match unit.kind {
            UnitKind::Creature { creature, .. } => Some(creature),
            UnitKind::Hero { .. } => None,
        }))
    }

    /// Everybody a shot falling on a point (1/16 of a cell) hits, in the order the damage is
    /// rolled (`176870`). The front wall of a castle shelters whoever is behind it from a shot
    /// that falls outside.
    pub fn caught_in(&self, blast: Blast, point: (i32, i32)) -> Vec<UnitId> {
        let caught = |unit: &&BattleUnit| {
            let (Some(center), Some(position)) = (center_of(unit), unit.position) else { return false };
            let distance = distance_to_edge(center, i32::from(position.size), point);
            let spared = blast.fiery && distance > 0 && unit.abilities().contains(&abilities::FIRE_RESISTANCE);
            unit.alive() && !spared && !unit.has_effect(effect::SANCTUARY) && distance < blast.radius
                && !self.is_sheltered(position, point)
        };
        self.units().iter().filter(caught).map(|u| u.id).collect()
    }

    /// Aim an area shot at a cell (`1710d0`): the cell it will fall on. `None` when it
    /// doesn't get there or hits only friends. Whether the unit may shoot at all is
    /// [`crate::battle::action::options`]'s to say.
    pub fn aim_area(&self, shooter: UnitId, cell: (i32, i32)) -> Option<(i32, i32)> {
        let blast = self.blast(shooter)?;
        let me = self.unit(shooter)?;
        let effects = |id| super::melee_command::effects_of(self, id);
        let field = BattleFire { state: self, effects: &effects };
        let under_mouse = self.field().cell(cell.0, cell.1).and_then(|_| field.cell(cell.0, cell.1).creature);
        let at = aim(&field, shooter, cell, under_mouse)?;
        let point = cell_center(at);
        let hits_enemy = |id| self.unit(id).is_some_and(|u| !me.has_friend(u));
        self.caught_in(blast, point).into_iter().any(hits_enemy).then_some(at)
    }

    /// What the distance alone divides an area shot at a cell by (`225cd0`, `1f4050`). The game
    /// shows it while aiming; everybody hit has a penalty of his own.
    pub fn aim_penalty(&self, shooter: UnitId, at: (i32, i32)) -> Option<i32> {
        let unit = self.unit(shooter)?;
        let (from, to) = (center_of(unit)?, cell_center(at));
        let distance = rounded_length((to.0 - from.0, to.1 - from.1)) - i32::from(unit.position?.size) * 8;
        Some(range_effect(distance >> 4, unit.abilities(), false))
    }

    /// The direction from a unit's middle to a point (1/16 of a cell).
    pub fn facing_to_point(&self, who: UnitId, point: (i32, i32)) -> Result<u8, String> {
        let center = self.unit(who).and_then(center_of).ok_or("the unit is not on the field")?;
        Ok(facing::straight(center, point))
    }
}
