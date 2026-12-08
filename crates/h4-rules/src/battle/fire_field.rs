//! The battle state as the field a shot flies over: the line of fire and the
//! distance penalty of [`crate::battle::shooting`] read from [`BattleState`] itself.
//!
//! What the exe's trace (`16fe00`) asks of a cell, and where it comes from here:
//!
//! - the cell flag [`FLAG_OBSTRUCTS_SHOTS`] (`0x20`) — set by the grid when an object
//!   that "obstructs shots" is added to the cell (RVA `183720`; static scenery answers
//!   with the fifth extra byte of its resource) and never cleared;
//! - the obstacle type — of the first static scenery object of the cell (`1838d0`);
//! - the creature — the first living unit of the cell (`183870`).
//!
//! Not in the state yet, so taken from the caller or left out: the stacks' effects
//! (spells, #8), the creature byte `+0x9bc` (always false here, #174) and castle gates
//! (there are no castles, #74). The threat count of the shooter comes from
//! [`BattleState::threats_against`] (`battle::threats`).

use super::shooting::{shot_range_penalty, FireCell, FireField, FireStack, ShotInput};
use super::state::{BattleState, UnitId, UnitKind, UnitPosition};
use super::Side;
use crate::battlefield::FLAG_OBSTRUCTS_SHOTS;

/// A [`BattleState`] seen by the line of fire. `effects` gives the effects
/// (`t_spell` numbers) on a unit, which the state doesn't keep yet.
pub struct BattleFire<'a> {
    pub state: &'a BattleState,
    pub effects: &'a dyn Fn(UnitId) -> Vec<u16>,
}

/// The corner of a unit's footprint in 16ths of a cell, as the exe keeps positions.
pub fn position_in_sixteenths(position: UnitPosition) -> (i32, i32) {
    (position.at.0 * 16, position.at.1 * 16)
}

impl FireField for BattleFire<'_> {
    type Ref = UnitId;

    fn rows(&self) -> i32 {
        // The standard field has 102 rows; any stored grid is far below i32::MAX.
        i32::try_from(self.state.field().row_count()).expect("a battlefield has few rows")
    }

    fn row_bounds(&self, x: i32) -> (i32, i32) {
        // The trace asks only for rows 0..rows(); a row without cells is empty.
        self.state.field().row_bounds(x).unwrap_or((0, 0))
    }

    fn cell(&self, x: i32, y: i32) -> FireCell<UnitId> {
        let Some(cell) = self.state.field().cell(x, y) else {
            return FireCell { obstacle_flag: false, obstacle: None, creature: None };
        };
        let obstacle = cell.occupants.iter().find_map(|o| o.obstacle_type).map(i32::from);
        // Occupant IDs of units are their unit IDs; scenery has other IDs.
        let creature = cell.occupants.iter().find_map(|o| {
            let unit = self.state.unit(UnitId(o.id))?;
            unit.alive().then_some(unit.id)
        });
        FireCell {
            obstacle_flag: cell.surface.flags & FLAG_OBSTRUCTS_SHOTS != 0,
            obstacle,
            creature,
        }
    }

    fn stack(&self, stack: UnitId) -> FireStack {
        let Some(unit) = self.state.unit(stack) else {
            return FireStack::default();
        };
        let center = unit
            .position
            .map(|p| super::shooting::footprint_center(position_in_sixteenths(p), i32::from(p.size)))
            .unwrap_or_default();
        FireStack {
            // Only "the same side or not" matters to the trace.
            side: unit.side == Side::Defender,
            flag_9bc: false,
            effects: (self.effects)(stack),
            center,
        }
    }

    fn gate_open(&self) -> Option<bool> {
        None
    }
}

/// What the state does not know about a shot (see the module notes).
pub struct ShotRules<'a> {
    /// Abilities of any unit (the game's creature ability numbers): the shooter's, and
    /// those of the units that may threaten it (`long_weapon`, `hydra_strike`).
    pub abilities: &'a dyn Fn(UnitId) -> Vec<u8>,
    /// Effects on any unit.
    pub effects: &'a dyn Fn(UnitId) -> Vec<u16>,
}

impl BattleState {
    /// The distance penalty of `shooter` shooting at `target` (`170800`, ported in
    /// [`shot_range_penalty`]): 0 when it can't shoot at it — no shots, an enemy
    /// next to it, or the line of fire meets another stack first or is blocked;
    /// otherwise 1, 2, 4 or 8 by distance and by whether the shot passes an
    /// obstacle. This is the number [`crate::battle::melee_command`] divides by.
    /// The threat count is the shooter's threat list ([`BattleState::threats_against`]).
    pub fn shot_penalty(&self, shooter: UnitId, target: UnitId, rules: &ShotRules) -> Result<i32, String> {
        let place = |id: UnitId| -> Result<(UnitPosition, i32), String> {
            let unit = self.unit(id).ok_or("unknown battle unit")?;
            let shots = match &unit.kind {
                UnitKind::Creature { shots, .. } => *shots,
                UnitKind::Hero(_) => 0,
            };
            Ok((unit.position.ok_or("the unit is not on the field")?, shots))
        };
        let (from, shots) = place(shooter)?;
        let (to, _) = place(target)?;
        let field = BattleFire { state: self, effects: rules.effects };
        let abilities = (rules.abilities)(shooter);
        let threats = self.threats_against(shooter, rules.abilities, rules.effects)?.len();
        let input = ShotInput {
            shooter_abilities: &abilities,
            shots,
            threats: i32::try_from(threats).expect("a battle has few units"),
            shooter_position: position_in_sixteenths(from),
            shooter_size: i32::from(from.size),
            target_position: position_in_sixteenths(to),
            target_size: i32::from(to.size),
        };
        Ok(shot_range_penalty(&field, shooter, target, &input))
    }
}
