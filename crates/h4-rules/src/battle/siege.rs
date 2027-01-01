//! The castle a siege is fought for: walls nobody can break, and a gate that can be broken in
//! melee and opens for the defenders (`decomp/siege.md`).
//!
//! The battle starts as in the open field; the castle is put on the ground around
//! ([`super::ground::BattleGround::make_room_for`]) before the obstacles and the armies.
//! Checked against the exe's own code in `siege/vectors.rs`.
//!
//! Three towers of the best castles can be entered: whoever stops over one gets to its top,
//! strikes, shoots and defends itself twice as well from there, and no enemy below keeps it from shooting.

use h4_formats::castle::CastleLayout;
use h4_formats::combat_object::CombatObject;
use h4_state::town::Town;
use serde::{Deserialize, Serialize};

use super::move_command::MoveReport;
use super::path_prepare::GateState;
use super::shooting::{footprint_center, obstacle_types};
use super::state::{BattleState, CombatEvent, UnitId, UnitPosition};
use super::terrain_costs::CELL_AS_GRASS;
use super::wall_line::{wall_between, CastlePart as Barrier, WallField};
use super::Side;
use crate::abilities;
use crate::battlefield::{CombatFootprint, PlacedObstacle};
use crate::creatures::TOWN_TYPES;
use crate::damage::{AcrossWall, WALL_MULTIPLIERS};
use crate::towns::building;

/// Units of a [`CastlePart::position`] in a cell.
const UNITS: i32 = 16;
const GRASS: u8 = 1;

/// Hits of a gate by the level of the castle, and how many a blow can take at most
/// (VA `0x97ec20` and `0x97ec30`, the latter in `1bfb70`).
const GATE_HITS: [i32; 4] = [0, 50, 100, 150];
const GATE_HITS_PER_BLOW: i32 = 50;
/// The opened gate covers so many rows from its own first one (`1c0530`).
const OPEN_ROWS: i32 = 7;

/// One wall, tower, gate or piece of pavement, with what the files say about its model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CastlePart {
    /// The name after `combat_object.`.
    pub model: String,
    /// The upper corner of the model, in 1/16 of a cell. Some parts stick out of the field.
    pub position: (i32, i32),
    /// Rows and columns of cells.
    pub size: [u8; 2],
    /// How high it is (`parameter` of the model).
    pub height: u8,
    /// The pieces of the model from its corner, as for scenery
    /// ([`PlacedObstacle::all_segments`]); their IDs don't matter.
    pub pieces: Vec<PlacedObstacle>,
}

impl CastlePart {
    fn cell(&self) -> (i32, i32) {
        (self.position.0 >> 4, self.position.1 >> 4)
    }
}

/// The parts of `castle.<name>.h4d` with their models; `read` gets resources of the game by
/// their whole names.
pub fn read_parts(name: &str, read: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Result<Vec<CastlePart>, String> {
    let layout = CastleLayout::read(&read(&format!("castle.{name}.h4d"))?).map_err(|e| format!("castle {name}: {e}"))?;
    let part = |part: h4_formats::castle::CastlePart| {
        let object = CombatObject::read(&read(&format!("combat_object.{}.h4d", part.model))?);
        let object = object.map_err(|e| format!("{}: {e}", part.model))?;
        let pieces = PlacedObstacle::all_segments(&object)?;
        Ok(CastlePart { model: part.model, position: part.position, size: object.header.properties, height: object.header.parameter, pieces })
    };
    layout.parts.into_iter().map(part).collect()
}

/// A castle as it is before the battle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Castle {
    /// 1 a fort, 2 a citadel, 3 a castle.
    pub level: u8,
    pub parts: Vec<CastlePart>,
}

impl Castle {
    /// The row just outside the walls (`+0x64` of the field).
    pub fn outer_row(&self) -> i32 {
        self.parts.iter().map(|p| p.cell().0 + i32::from(p.size[0])).max().unwrap_or(0)
    }

    /// The row where the front wall begins (`+0x5c`).
    fn inner_row(&self) -> i32 {
        self.parts.iter().map(|p| p.cell().0).max().unwrap_or(0)
    }
}

/// How well a town is fortified (`15af0`): 0 not at all, 1 a fort, 2 a citadel, 3 a castle.
pub fn level_of(town: &Town) -> u8 {
    let built = |number| town.built.contains(number);
    if built(building::CASTLE) {
        3
    } else if built(building::CITADEL) {
        2
    } else {
        u8::from(built(building::FORT))
    }
}

/// The name of a town's castle after `castle.` in the game's files (`1605b0`); `None` without
/// walls.
pub fn castle_name(town: &Town) -> Option<String> {
    const BY_TOWN: [&str; TOWN_TYPES.len()] = ["life", "order", "death", "chaos", "nature", "might"];
    let kind = match level_of(town) {
        0 => return None,
        1 => "fort",
        2 => "citadel",
        _ => "castle",
    };
    Some(format!("{}.{kind}", BY_TOWN.get(town.town_type)?))
}

/// What the battle remembers of the castle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Siege {
    pub level: u8,
    /// The row where the front wall begins, and the row just outside of it.
    pub inner_row: i32,
    pub outer_row: i32,
    pub gate: Option<Gate>,
    /// Those one can stand in.
    pub towers: Vec<Tower>,
}

/// A tower for one unit, as big as its round footprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tower {
    /// The corner cell.
    pub at: (i32, i32),
    pub size: u8,
    /// How high its floor is, in pixels of the battlefield (`parameter` of the model).
    pub height: u8,
}

/// What a tower gives to who is in it (`1ed870`): neither the distance nor walls spoil a shot.
pub(super) const ABILITIES_IN_TOWER: [u8; 2] = [abilities::LONG_RANGE, abilities::SIEGE_MACHINE];

impl Tower {
    fn touches(&self, position: UnitPosition) -> bool {
        let tower = CombatFootprint { size: self.size };
        let (dx, dy) = (position.at.0 - self.at.0, position.at.1 - self.at.1);
        CombatFootprint { size: position.size }.cells().any(|(x, y)| tower.contains(x + dx, y + dy))
    }

    /// Where the corner of a unit of this size is in the tower, in 1/16 of a cell (`1f6610`).
    pub fn place_of(&self, size: u8) -> (i32, i32) {
        let margin = (i32::from(self.size) - i32::from(size)) * 8 + 1;
        (self.at.0 * UNITS + margin, self.at.1 * UNITS + margin)
    }

    /// The cell of that corner.
    fn middle_for(&self, size: u8) -> (i32, i32) {
        let place = self.place_of(size);
        (place.0 >> 4, place.1 >> 4)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gate {
    /// The first cell, and how many columns it is wide.
    pub at: (i32, i32),
    pub width: i32,
    /// What stands in the cells of the field: ID, corner and size.
    pub pieces: Vec<GatePiece>,
    pub hits: i32,
    /// Hits it has lost.
    pub lost: i32,
    /// Opened by a defender who stands in it.
    pub open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatePiece {
    pub id: u32,
    pub at: (i32, i32),
    pub size: u8,
}

/// How a gate looks, each with a model of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GateLook {
    Destroyed,
    HeavyDamage,
    LightDamage,
    Intact,
}

impl GateLook {
    /// The end of the model's name.
    pub fn suffix(self) -> &'static str {
        match self {
            GateLook::Destroyed => "destroyed",
            GateLook::HeavyDamage => "heavy_damage",
            GateLook::LightDamage => "light_damage",
            GateLook::Intact => "intact",
        }
    }
}

impl Gate {
    pub fn destroyed(&self) -> bool {
        self.lost >= self.hits
    }

    /// Whether anybody can go through (`1c0570`).
    pub fn lets_through(&self) -> bool {
        self.open || self.destroyed()
    }

    pub fn look(&self) -> GateLook {
        match (4 * self.hits - 3 * self.lost - 1) / self.hits.max(1) {
            i32::MIN..=0 => GateLook::Destroyed,
            1 => GateLook::HeavyDamage,
            2 => GateLook::LightDamage,
            _ => GateLook::Intact,
        }
    }

    /// The cells of the closed gate.
    pub fn covers(&self, cell: (i32, i32)) -> bool {
        self.pieces.iter().any(|p| CombatFootprint { size: p.size }.contains(cell.0 - p.at.0, cell.1 - p.at.1))
    }

    /// The middle of the piece that is struck, in 1/16 of a cell (`156630`).
    pub fn middle(&self) -> (i32, i32) {
        let piece = self.pieces.get(self.pieces.len() / 2);
        piece.map_or((self.at.0 * UNITS, self.at.1 * UNITS), |p| {
            footprint_center((p.at.0 * UNITS, p.at.1 * UNITS), i32::from(p.size))
        })
    }

    /// The cells the open gate takes.
    fn open_cells(&self) -> impl Iterator<Item = (i32, i32)> {
        let (at, width) = (self.at, self.width);
        (at.0..at.0 + OPEN_ROWS).flat_map(move |x| (at.1..at.1 + width).map(move |y| (x, y)))
    }
}

impl BattleState {
    /// The castle that is stormed in this battle.
    pub fn siege(&self) -> Option<&Siege> {
        self.siege_state().as_ref()
    }

    /// The gate, if it still stands in the way.
    pub fn closed_gate(&self) -> Option<&Gate> {
        self.siege()?.gate.as_ref().filter(|gate| !gate.lets_through())
    }

    /// Put a castle on the field (`162400`), before the scenery and the armies. The ground
    /// must have been made ready for it
    /// ([`make_room_for`](super::ground::BattleGround::make_room_for)).
    pub fn place_castle(&mut self, castle: &Castle) -> Result<(), String> {
        if self.siege().is_some() || self.turns().round != 0 || self.units().iter().any(|u| u.position.is_some()) {
            return Err("a castle is placed before everything else".into());
        }
        if !(1..=3).contains(&castle.level) {
            return Err(format!("a castle of level {}", castle.level));
        }
        let mut gate = None;
        let mut towers = Vec::new();
        let mut next_id = self.new_id()?.0;
        for part in &castle.parts {
            let corner = part.cell();
            // No hills, moat or shrubs under it.
            for x in corner.0..(part.position.0 + i32::from(part.size[0]) * UNITS + UNITS - 1) >> 4 {
                for y in corner.1..(part.position.1 + i32::from(part.size[1]) * UNITS + UNITS - 1) >> 4 {
                    if let Some(cell) = self.field_mut().surface_mut(x, y) {
                        cell.terrain = GRASS;
                    }
                }
            }
            let mut ids = Vec::new();
            for piece in &part.pieces {
                let mut piece = *piece;
                let kind = piece.occupant.obstacle_type.map(i32::from);
                // One citadel has a building of this kind; nobody gets into that.
                let tower = kind == Some(obstacle_types::TOWER) && !piece.occupant.blocks;
                if !tower && (!piece.occupant.blocks || piece.occupant.skip_blocking) {
                    continue; // pavement, only a picture
                }
                piece.at = (piece.at.0 + corner.0, piece.at.1 + corner.1);
                piece.occupant.id = next_id;
                next_id = next_id.checked_add(1).ok_or("castle IDs exhausted")?;
                self.field_mut().add_castle_piece(piece);
                if tower {
                    towers.push(Tower { at: piece.at, size: piece.footprint.size, height: part.height });
                }
                if kind == Some(obstacle_types::GATE) {
                    ids.push(GatePiece { id: piece.occupant.id, at: piece.at, size: piece.footprint.size });
                }
            }
            if !ids.is_empty() {
                let hits = GATE_HITS[usize::from(castle.level)];
                let width = i32::from(part.size[1]);
                gate = Some(Gate { at: corner, width, pieces: ids, hits, lost: 0, open: false });
            }
        }
        let (inner_row, outer_row) = (castle.inner_row(), castle.outer_row());
        *self.siege_state_mut() = Some(Siege { level: castle.level, inner_row, outer_row, gate, towers });
        Ok(())
    }

    /// The tower somebody who stands at this place is in: who is in one is in the middle of it.
    /// Defenders who step back from the wall at the start can stand half under a tower without
    /// being in it (`22da90`).
    pub fn tower_at(&self, position: UnitPosition) -> Option<&Tower> {
        self.tower_under(position).filter(|tower| tower.middle_for(position.size) == position.at)
    }

    /// The tower somebody who walks to this place gets into (`1f60a0`).
    pub fn tower_under(&self, position: UnitPosition) -> Option<&Tower> {
        self.siege()?.towers.iter().find(|tower| tower.touches(position))
    }

    /// The tower a unit is in.
    pub fn tower_of(&self, id: UnitId) -> Option<&Tower> {
        self.tower_at(self.unit(id)?.position?)
    }

    /// Who stops over a tower gets to the middle of it (`1f6670`).
    pub(super) fn in_tower(&self, position: UnitPosition) -> UnitPosition {
        let at = self.tower_under(position).map_or(position.at, |tower| tower.middle_for(position.size));
        UnitPosition { at, ..position }
    }

    /// The cells somebody at a place takes, as a corner and a size. Who is in a tower takes all
    /// of it (`1f6670`).
    pub(super) fn space_of(&self, position: UnitPosition) -> UnitPosition {
        self.tower_at(position).map_or(position, |tower| UnitPosition { at: tower.at, size: tower.size })
    }

    /// Whether a cell belongs to a tower. Only there two units can share cells: who gets into
    /// a tower takes all of it, even if somebody beside it stands on its edge.
    pub(super) fn is_in_a_tower(&self, x: i32, y: i32) -> bool {
        let covers = |t: &Tower| CombatFootprint { size: t.size }.contains(x - t.at.0, y - t.at.1);
        self.siege().is_some_and(|siege| siege.towers.iter().any(covers))
    }

    /// The corner of a unit in 1/16 of a cell. Only in a tower it isn't the corner of a cell.
    pub(super) fn exact_corner(&self, position: UnitPosition) -> (i32, i32) {
        let whole = (position.at.0 * UNITS, position.at.1 * UNITS);
        self.tower_at(position).map_or(whole, |tower| tower.place_of(position.size))
    }

    /// The gate for a path search.
    pub(super) fn gate_for_paths(&self) -> GateState {
        let Some(siege) = self.siege() else { return GateState::default() };
        let Some(gate) = &siege.gate else { return GateState::default() };
        GateState {
            present: true,
            state_177990: gate.lets_through(),
            state_1778c0: gate.lets_through() && self.somebody_in(gate),
            row: siege.outer_row,
        }
    }

    fn somebody_in(&self, gate: &Gate) -> bool {
        gate.open_cells().any(|(x, y)| self.living_in(x, y))
    }

    fn living_in(&self, x: i32, y: i32) -> bool {
        let here = self.field().cell(x, y);
        here.is_some_and(|cell| cell.occupants.iter().any(|o| self.unit(UnitId(o.id)).is_some_and(|u| u.alive())))
    }

    /// The ground with the gate open: over the lowered bridge everybody walks as on grass.
    /// `None` if this unit wouldn't find the gate open for it (`20c7f0`).
    pub(super) fn with_gate_opened_for(&self, id: UnitId) -> Option<BattleState> {
        let (unit, siege) = (self.unit(id)?, self.siege()?);
        self.closed_gate()?;
        if unit.controller() != Side::Defender || unit.position?.at.0 >= siege.outer_row {
            return None;
        }
        let mut opened = self.clone();
        opened.swing_gate(true);
        Some(opened)
    }

    /// Open or close the gate (`1779c0`).
    fn swing_gate(&mut self, open: bool) {
        let Some(gate) = self.siege_state_mut().as_mut().and_then(|s| s.gate.as_mut()) else { return };
        gate.open = open;
        let gate = gate.clone();
        for (x, y) in gate.open_cells() {
            if let Some(cell) = self.field_mut().surface_mut(x, y) {
                cell.flags = if open { cell.flags | CELL_AS_GRASS } else { cell.flags & !CELL_AS_GRASS };
            }
        }
        for piece in &gate.pieces {
            self.field_mut().set_blocks(piece.id, !open && !gate.destroyed());
        }
    }

    /// The gate opens for a defender about to go through it or to stop in it (`16bad0`,
    /// `16c270`): `corners` are the places of its footprint on the way. Whether it did.
    pub(super) fn open_gate_for(&mut self, id: UnitId, corners: &[(i32, i32)]) -> bool {
        let Some(gate) = self.closed_gate() else { return false };
        let Some((unit, place)) = self.unit(id).and_then(|u| Some((u, u.position?))) else { return false };
        let footprint = CombatFootprint { size: place.size };
        let touches = |corner: &(i32, i32)| footprint.cells().any(|(dx, dy)| gate.covers((corner.0 + dx, corner.1 + dy)));
        if unit.controller() != Side::Defender || !corners.iter().any(touches) {
            return false;
        }
        self.swing_gate(true);
        self.log(CombatEvent::GateOpened);
        true
    }

    /// An open gate closes when nobody is left in it (`177af0`), asked after every move.
    pub(super) fn close_empty_gate(&mut self) {
        let Some(gate) = self.siege().and_then(|s| s.gate.as_ref()) else { return };
        if gate.open && !gate.destroyed() && !self.somebody_in(gate) {
            self.swing_gate(false);
            self.log(CombatEvent::GateClosed);
        }
    }

    /// A blow falls on the gate. Returns the hits it takes (`155ca0` and what follows).
    pub(super) fn damage_gate(&mut self, by: UnitId, damage: i32) -> i32 {
        let Some(gate) = self.siege_state_mut().as_mut().and_then(|s| s.gate.as_mut()) else { return 0 };
        let damage = damage.clamp(0, GATE_HITS_PER_BLOW).min(gate.hits - gate.lost);
        gate.lost += damage;
        let broken = gate.destroyed().then(|| gate.pieces.clone());
        for piece in broken.into_iter().flatten() {
            self.field_mut().set_blocks(piece.id, false);
        }
        self.log(CombatEvent::GateStruck { unit: by, damage });
        damage
    }

    /// Whether a blow between two points (1/16 of a cell) goes over a castle wall, and how
    /// much that changes it (`1701f0`, `17b8f0`).
    pub(super) fn across_wall(&self, from: (i32, i32), to: (i32, i32)) -> (AcrossWall, f64) {
        let Some(siege) = self.siege() else { return (AcrossWall::No, WALL_MULTIPLIERS[0]) };
        let part = |at: (i32, i32)| {
            let first = self.field().cell(at.0, at.1).and_then(|c| c.occupants.iter().find_map(|o| o.obstacle_type));
            match first.map(i32::from) {
                Some(obstacle_types::WALL) => Barrier::Wall,
                Some(obstacle_types::GATE) => Barrier::Gate,
                _ => Barrier::None,
            }
        };
        let field = WallField {
            row_bounds: &|x| self.field().row_bounds(x),
            part: &part,
            gate_closed: self.closed_gate().is_some(),
        };
        (wall_between(&field, from, to), WALL_MULTIPLIERS[usize::from(siege.level.min(3))])
    }

    /// Whether the front wall shelters somebody from a shot that falls at a point
    /// (`176870`; the exe looks at the corner of the footprint, not at its middle). The point is
    /// in 1/16 of a cell.
    pub(super) fn is_sheltered(&self, position: UnitPosition, point: (i32, i32)) -> bool {
        self.siege().is_some_and(|siege| {
            self.exact_corner(position).0 >> 4 < siege.inner_row && point.0 >> 4 >= siege.inner_row
        })
    }
}

/// An attack on the gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateReport {
    pub unit: UnitId,
    pub walked: Option<MoveReport>,
    /// Empty if the unit has only come closer.
    pub blows: Vec<GateBlow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateBlow {
    pub facing: u8,
    pub damage: i32,
    /// The gate after it.
    pub look: GateLook,
}

#[cfg(test)]
mod vectors;

#[cfg(test)]
mod tests {
    use super::*;
    use h4_state::town::BuildingSet;

    #[test]
    fn a_gate_looks_worse_with_every_third_of_its_hits() {
        let look = |lost| Gate { at: (48, 46), width: 10, pieces: Vec::new(), hits: 150, lost, open: false }.look();
        assert_eq!([0, 49, 50, 99, 100, 149, 150].map(look), [
            GateLook::Intact,
            GateLook::Intact,
            GateLook::LightDamage,
            GateLook::LightDamage,
            GateLook::HeavyDamage,
            GateLook::HeavyDamage,
            GateLook::Destroyed,
        ]);
    }

    #[test]
    fn the_best_fortification_of_a_town_counts() {
        let mut town = Town {
            name: String::new(),
            town_type: 2,
            built: BuildingSet::default(),
            forbidden: BuildingSet::default(),
            built_today: false,
            days_to_hero: 0,
            days_to_vortex: 0,
            population: Default::default(),
            guild: Vec::new(),
        };
        assert_eq!(castle_name(&town), None);
        for (number, name) in [(building::FORT, "fort"), (building::CITADEL, "citadel"), (building::CASTLE, "castle")] {
            town.built.insert(number);
            assert_eq!(castle_name(&town), Some(format!("death.{name}")));
        }
    }
}
