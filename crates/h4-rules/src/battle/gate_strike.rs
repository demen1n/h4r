//! Breaking the gate of a castle: only blows do it, shots and spells can't be aimed at it
//! (`226ed0`, `227280`). The gate is struck like a unit that never answers, blocks or has
//! luck (`16ede0`, `155e90`; this order is only read from the disassembly). What it takes is in
//! [`super::siege`]. The numbers and the places to strike from are checked against the exe.

use super::attack_angles::{attack_positions_at, AngleAttacker, AngleTarget, AttackPosition};
use super::melee::{number_of_attacks, AttackCount};
use super::melee_command::{can_act, effects_of, roll_gate_blow, StackRules};
use super::move_command::{walk_to, walk_toward, MoveRules};
use super::path::{flags, PathSearch};
use super::siege::{Gate, GateBlow, GatePiece, GateReport};
use super::state::{BattleState, UnitId};
use super::Side;
use crate::effects::effect;

/// The places the active unit may strike the closed gate from, as
/// [`attack_positions_against`](super::move_command::attack_positions_against) a unit. Only
/// attackers do: to the defenders the gate is a friend.
pub(super) fn gate_positions(state: &BattleState, search: &PathSearch, unit: UnitId, rules: &MoveRules) -> Vec<AttackPosition> {
    let (Some(gate), Some(unit)) = (state.closed_gate(), state.unit(unit)) else { return Vec::new() };
    let Some(place) = unit.position.filter(|_| unit.controller() == Side::Attacker) else { return Vec::new() };
    let attacker = AngleAttacker {
        size: i32::from(place.size),
        movement: rules.movement,
        long_weapon: rules.long_weapon,
        effect_90: unit.has_effect(effect::SONG_OF_PEACE),
        tower: None,
    };
    attack_positions_at(&search.map, attacker, &gate_parts(gate))
}

/// The pieces of a gate, as the list of places to strike from asks about them.
pub(super) fn gate_parts(gate: &Gate) -> Vec<AngleTarget> {
    let part = |piece: &GatePiece| AngleTarget {
        position: (piece.at.0 * 16, piece.at.1 * 16),
        size: i32::from(piece.size),
        tower: None,
        // It has to be touched, even long weapons don't reach it from afar.
        slot_3c: true,
        effect_89: false,
    };
    gate.pieces.iter().map(part).collect()
}

/// Walk to `stand_at`, one of [`gate_positions`], and strike the gate; if that is too far for
/// this turn, only walk toward it.
pub(super) fn strike_gate(
    state: &mut BattleState,
    search: &PathSearch,
    unit: UnitId,
    stand_at: (i32, i32),
    rules: &MoveRules,
) -> Result<GateReport, String> {
    let places = gate_positions(state, search, unit, rules);
    let place = places.iter().find(|p| p.at == stand_at).ok_or("not a place to strike the gate from")?;
    if search.map.cell(stand_at).is_none_or(|cell| cell.flags & flags::REACHED == 0) {
        return Err("the gate cannot be reached".into());
    }
    let mut report = GateReport { unit, walked: None, blows: Vec::new() };
    if i64::from(place.cost) > i64::from(rules.movement) {
        report.walked = Some(walk_toward(state, unit, search, stand_at, rules)?);
        return Ok(report);
    }
    if place.cost > 0 {
        report.walked = Some(walk_to(state, unit, search, stand_at, rules)?);
    }

    let stack = StackRules::of_unit(state, unit);
    let attacks = number_of_attacks(&AttackCount {
        ranged: false,
        abilities: &stack.abilities,
        effects: &effects_of(state, unit),
        shots: state.unit(unit).map_or(0, |u| u.body.shots),
    });
    for _ in 0..attacks {
        let Some(gate) = state.closed_gate() else { break };
        if !can_act(state, unit, &stack) {
            break;
        }
        let (middle, left) = (gate.middle(), gate.hits - gate.lost);
        let id = gate.pieces.first().map_or(0, |piece| piece.id);
        let facing = state.facing_to_point(unit, middle)?;
        state.turn(unit, facing)?;
        let damage = roll_gate_blow(state, unit, (id, middle, left), place.cost as i32)?;
        let damage = state.damage_gate(unit, damage);
        let look = state.siege().and_then(|s| s.gate.as_ref()).ok_or("the gate is gone")?.look();
        report.blows.push(GateBlow { facing, damage, look });
    }
    Ok(report)
}
