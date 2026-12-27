//! Spells that put a unit elsewhere (displacement, teleport) and quicksand
//! (`decomp/moving_spells.md`, read from the disassembly).

use std::f64::consts::PI;

use super::after_hit::AfterHit;
use super::area_spells::SpellTarget;
use super::state::{BattleState, CombatEvent, UnitId, UnitPosition};
use crate::battlefield::{CellOccupant, CombatFootprint, PlacedObstacle, FLAG_HALF_MOVEMENT};

/// How far displacement moves a unit, in cells: two metres (`4603f0`).
const PUSH_REACH: i32 = 8;
/// The length of a push's direction. It only decides how fine the directions are.
const DIRECTION_LENGTH: f64 = 10.;

/// The direction in which a unit is pushed when the mouse points at it at this angle, in
/// degrees (`460cc0`): away from the mouse, along the field's own x and y.
pub fn push_direction(angle: i32) -> (i32, i32) {
    let (sin, cos) = (f64::from(angle) * PI / 180.).sin_cos();
    ((-DIRECTION_LENGTH * cos) as i32, (DIRECTION_LENGTH * sin) as i32)
}

impl BattleState {
    /// Where a unit gets to when it is pushed (`4603f0`): cell by cell until something is in
    /// the way. `None` if it can't move at all; the game would let the spell be wasted then.
    pub fn push_place(&self, unit: UnitId, direction: (i32, i32)) -> Option<(i32, i32)> {
        let place = self.unit(unit)?.position?;
        let (dx, dy) = direction;
        let longest = dx.abs().max(dy.abs());
        if longest == 0 {
            return None;
        }
        let mut reached = None;
        for step in 1..=PUSH_REACH {
            let (x, y) = (dx * step / longest, dy * step / longest);
            let at = (place.at.0 + x, place.at.1 + y);
            if x * x + y * y > PUSH_REACH * PUSH_REACH || !self.can_deploy(unit, UnitPosition { at, ..place }) {
                break;
            }
            reached = Some(at);
        }
        reached
    }

    /// Whether this is a push the spell can give: some angle has this direction, and the unit
    /// moves.
    pub(super) fn can_push(&self, unit: UnitId, direction: (i32, i32)) -> bool {
        (0..360).any(|angle| push_direction(angle) == direction) && self.push_place(unit, direction).is_some()
    }

    /// Displacement and teleport (`4607b0`, `47ea20`): the unit may resist. A magic mirror
    /// sends the very same order back (`2148e0`): the caster is pushed the same way, or taken
    /// to the same place. If its owner stands there already nothing comes of that.
    pub(super) fn carry(
        &mut self,
        caster: UnitId,
        spell: u8,
        target: &SpellTarget,
        after: &mut Vec<AfterHit>,
    ) -> Result<(), String> {
        let unit = target.unit().ok_or("the spell needs a target")?;
        self.carry_one(caster, unit, spell, target, after)?;
        if self.unit(unit).is_some_and(|u| u.has_magic_mirror()) && self.mirror_answers(caster, unit, spell) {
            self.carry_one(unit, caster, spell, target, after)?;
        }
        Ok(())
    }

    fn carry_one(
        &mut self,
        caster: UnitId,
        unit: UnitId,
        spell: u8,
        target: &SpellTarget,
        after: &mut Vec<AfterHit>,
    ) -> Result<(), String> {
        if !self.gets_through(caster, spell, unit) {
            after.push(AfterHit::Resisted { unit });
            return Ok(());
        }
        let place = self.unit(unit).and_then(|u| u.position).ok_or("the unit is not on the field")?;
        let to = match *target {
            SpellTarget::Push { direction, .. } => self.push_place(unit, direction),
            SpellTarget::Teleport { to, .. } => Some(to),
            _ => None,
        };
        let to = to.filter(|&at| self.can_deploy(unit, UnitPosition { at, ..place }));
        if let Some(to) = to {
            // The game doesn't turn it, and whoever it holds stays held.
            self.put(unit, to)?;
            self.log(CombatEvent::Carried { unit, from: place.at, to });
            let pushed = matches!(target, SpellTarget::Push { .. });
            after.push(AfterHit::Carried { unit, from: place.at, to, pushed });
        }
        Ok(())
    }

    /// Whether quicksand can be laid on a cell (`3f21c0`): nobody and nothing stands there,
    /// and there is none yet.
    pub fn takes_sand(&self, (x, y): (i32, i32)) -> bool {
        let sandy = |flags: u8| flags & FLAG_HALF_MOVEMENT != 0;
        !self.field().is_blocked(x, y, None) && self.field().cell(x, y).is_some_and(|c| !sandy(c.surface.flags))
    }

    /// Go on with a stroke of quicksand in a straight line to a cell (`3f27a0`), over whatever
    /// can't take it. Returns whether all the sand is used up: `most` cells of it.
    pub fn draw_sand(&self, stroke: &mut Vec<(i32, i32)>, to: (i32, i32), most: i32) -> bool {
        let from = *stroke.last().unwrap_or(&to);
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let longest = dx.abs().max(dy.abs()).max(1);
        // The first cell of a stroke is the one pointed at.
        for step in 0..=longest {
            if used_up(stroke, most) {
                break;
            }
            let cell = (from.0 + dx * step / longest, from.1 + dy * step / longest);
            if !stroke.contains(&cell) && self.takes_sand(cell) {
                stroke.push(cell);
            }
        }
        used_up(stroke, most)
    }

    /// Whether a whole stroke of quicksand can be laid.
    pub(super) fn is_stroke(&self, cells: &[(i32, i32)], most: i32) -> bool {
        let new = |(i, cell): (usize, &(i32, i32))| !cells[..i].contains(cell) && self.takes_sand(*cell);
        !cells.is_empty() && cells.len() as i32 == most && cells.iter().enumerate().all(new)
    }

    /// Every cell of quicksand is an object of its own (`3f2270`), which stays until the
    /// battle ends and slows everybody down.
    pub(super) fn lay_sand(&mut self, target: &SpellTarget) -> Result<(), String> {
        let SpellTarget::Sand(cells) = target else { return Err("the spell needs a stroke".into()) };
        for &at in cells {
            let id = self.new_id()?.0;
            let occupant = CellOccupant { id, skip_blocking: true, half_movement: true, ..Default::default() };
            let sand = PlacedObstacle { at, footprint: CombatFootprint { size: 1 }, occupant };
            self.field_mut().add_obstacle(sand)?;
        }
        Ok(())
    }

    /// The cells with quicksand on them.
    pub fn quicksand(&self) -> Vec<(i32, i32)> {
        let field = self.field();
        let rows = (0..field.row_count() as i32).filter_map(|x| field.row_bounds(x).map(|(start, end)| (x, start, end)));
        let cells = rows.flat_map(|(x, start, end)| (start..end).map(move |y| (x, y)));
        // Nothing else on a field halves the movement.
        cells
            .filter(|&(x, y)| field.cell(x, y).is_some_and(|c| c.occupants.iter().any(|o| o.half_movement)))
            .collect()
    }
}

fn used_up(stroke: &[(i32, i32)], most: i32) -> bool {
    stroke.len() as i32 >= most
}
