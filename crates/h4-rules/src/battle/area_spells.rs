//! Spells that work on a place and not on one unit (`decomp/combat_magic.md`, read from the
//! disassembly): explosions and clouds around a cell, the fire ring, the sparks in front of
//! the caster, and chain lightning, which goes from one unit to the next.
//!
//! All of them hit friends too, if the spell works on friends at all.

use super::after_hit::AfterHit;
use super::area_shot::{aim, cell_center, distance_to_edge, reaches};
use super::casting::{middle, rules_of, Aim, Rules};
use super::facing;
use super::fire_field::BattleFire;
use super::path_prepare::angle;
use super::state::{BattleState, BattleUnit, UnitId, UnitPosition};
use super::zone_of_control::ThreatFootprint;
use crate::battlefield::CombatFootprint;
use crate::effects::effect;
use serde::{Deserialize, Serialize};

/// How wide the fire ring is, in 1/16 of a cell, counted from the edge of what it surrounds
/// (`315980`).
const RING_WIDTH: i32 = 0x30;
/// Half of what a ring around a cell surrounds: as if somebody of 3 cells stood there.
const RING_AROUND_CELL: i32 = 3 * 8;
/// How far the sparks fly, in cells from the caster's edge (`4663c0`).
const SPARKS_REACH: i32 = 3;
/// They cover everything ahead of the caster: this many degrees.
const SPARKS_ARC: i32 = 180;
/// How many units a chain lightning hits at most (`1c7800`).
const CHAIN_LENGTH: usize = 5;
/// The purpose of the die that chooses between units equally near to the last one hit.
const CHAIN_DIE: u32 = 0x18;

/// Where a spell is aimed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpellTarget {
    /// Nowhere: it finds its targets itself.
    Nobody,
    Unit(UnitId),
    Cell((i32, i32)),
    /// An enemy the caster walks up to first ([`Aim::Front`]).
    Near { target: UnitId, stand_at: (i32, i32) },
    /// A unit and where to push it ([`super::moving_spells::push_direction`]).
    Push { unit: UnitId, direction: (i32, i32) },
    /// A unit and the footprint corner it is taken to.
    Teleport { unit: UnitId, to: (i32, i32) },
    /// Who takes all the damage of whom.
    Martyr { martyr: UnitId, ward: UnitId },
    /// Who dies, and who gets twice its hit points.
    Sacrifice { victim: UnitId, heir: UnitId },
    /// The cells a stroke of quicksand covers, in the order it was drawn.
    Sand(Vec<(i32, i32)>),
}

impl SpellTarget {
    pub fn unit(&self) -> Option<UnitId> {
        match *self {
            SpellTarget::Unit(unit)
            | SpellTarget::Near { target: unit, .. }
            | SpellTarget::Push { unit, .. }
            | SpellTarget::Martyr { ward: unit, .. }
            // the caster looks at the one who dies (`408660`)
            | SpellTarget::Sacrifice { victim: unit, .. }
            | SpellTarget::Teleport { unit, .. } => Some(unit),
            SpellTarget::Nobody | SpellTarget::Cell(_) | SpellTarget::Sand(_) => None,
        }
    }
}

/// Where a spell burst, to show it there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Burst {
    /// In 1/16 of a cell.
    pub at: (i32, i32),
    /// For a ring, half the size of what it goes around, in 1/16 of a cell.
    pub ring: Option<i32>,
}

impl BattleState {
    /// Aim a spell that needs a place at the cell under the mouse. `None` if it doesn't get
    /// there or would catch no enemy, and for all other spells. [`Aim::Front`] isn't here: it
    /// is aimed like a blow, at one of the places next to an enemy.
    pub fn aim_spell(&self, caster: UnitId, spell: u8, cell: (i32, i32)) -> Option<SpellTarget> {
        self.unit(caster)?.position?;
        let effects = |id| super::melee_command::effects_of(self, id);
        let field = BattleFire { state: self, effects: &effects };
        self.field().cell(cell.0, cell.1)?;
        let under_mouse = self.living_on(cell);
        let target = match rules_of(spell)?.aim {
            // `170e90`, the same as for area shots
            Aim::Around { .. } => SpellTarget::Cell(aim(&field, caster, cell, under_mouse)?),
            // `3155b0`: around whoever stands there, or around the empty place
            Aim::Ring => match under_mouse {
                Some(unit) => return self.can_ring(caster, spell, unit).then_some(SpellTarget::Unit(unit)),
                None => reaches(&field, caster, cell).then_some(SpellTarget::Cell(cell))?,
            },
            Aim::Unit | Aim::All | Aim::Caster | Aim::Front | Aim::Push | Aim::Teleport => return None,
            Aim::Martyr | Aim::Sacrifice | Aim::Draw => return None,
        };
        self.catches_enemy(caster, spell, &target).then_some(target)
    }

    /// Whether a ring can be made around a unit, anybody's: the caster sees it and an enemy
    /// stands near it.
    pub fn can_ring(&self, caster: UnitId, spell: u8, unit: UnitId) -> bool {
        let (Some(from), Some(to)) = (self.unit(caster), self.unit(unit)) else { return false };
        to.alive() && self.sees(from, to) && self.catches_enemy(caster, spell, &SpellTarget::Unit(unit))
    }

    /// `1b70e0`: a spell isn't cast at a place where it catches only friends.
    fn catches_enemy(&self, caster: UnitId, spell: u8, target: &SpellTarget) -> bool {
        let Some(me) = self.unit(caster) else { return false };
        self.spell_catches(caster, spell, target).into_iter().filter_map(|id| self.unit(id)).any(|u| !me.has_friend(u))
    }

    /// Everybody a spell aimed at a place is going to hit, in the game's order. Empty for
    /// spells that aren't aimed at places.
    pub fn spell_catches(&self, caster: UnitId, spell: u8, target: &SpellTarget) -> Vec<UnitId> {
        let Some(rules) = rules_of(spell) else { return Vec::new() };
        match (rules.aim, target.clone()) {
            (Aim::Around { radius }, SpellTarget::Cell(cell)) => {
                self.near_point(caster, spell, cell_center(cell), radius, None)
            }
            (Aim::Ring, SpellTarget::Cell(cell)) => {
                self.near_point(caster, spell, cell_center(cell), RING_AROUND_CELL + RING_WIDTH, None)
            }
            // The one in the middle of the ring isn't hurt.
            (Aim::Ring, SpellTarget::Unit(unit)) => match self.unit(unit).and_then(ring_around) {
                Some(Burst { at, ring: Some(half) }) => {
                    self.near_point(caster, spell, at, half + RING_WIDTH, Some(unit))
                }
                _ => Vec::new(),
            },
            (Aim::Front, SpellTarget::Near { target, stand_at }) => {
                let place = self.unit(caster).and_then(|u| u.position).map(|p| UnitPosition { at: stand_at, ..p });
                let whom = self.unit(target).and_then(middle);
                let (Some(place), Some(whom)) = (place, whom) else { return Vec::new() };
                // A caster turns only in the four straight directions, so here the sparks do too.
                let half = i32::from(place.size) * 8;
                let from = (place.at.0 * 16 + half, place.at.1 * 16 + half);
                self.in_front(caster, spell, place, facing::quarter(angle((whom.0 - from.0, whom.1 - from.1))))
            }
            _ => Vec::new(),
        }
    }

    /// Everybody the spell works on whose edge is nearer to a point than `radius`, in 1/16 of
    /// a cell (`316e20`, `315980`).
    fn near_point(
        &self,
        caster: UnitId,
        spell: u8,
        point: (i32, i32),
        radius: i32,
        except: Option<UnitId>,
    ) -> Vec<UnitId> {
        let near = |unit: &BattleUnit| {
            let (Some(center), Some(position)) = (middle(unit), unit.position) else { return false };
            distance_to_edge(center, i32::from(position.size), point) < radius
        };
        self.units()
            .iter()
            .filter(|u| Some(u.id) != except && near(u) && self.can_be_affected(Some(caster), spell, u.id))
            .map(|u| u.id)
            .collect()
    }

    /// Everybody ahead of a caster who stands at `place` and faces `facing` (`4663c0`): the
    /// game goes through the cells near the caster, row by row.
    fn in_front(&self, caster: UnitId, spell: u8, place: UnitPosition, facing: u8) -> Vec<UnitId> {
        let width = i32::from(place.size) + 2 * SPARKS_REACH;
        let area = ThreatFootprint::new(width, facing.into(), SPARKS_ARC);
        let mut caught = Vec::new();
        for i in 0..width {
            for j in 0..width {
                if !area.contains(i, j) {
                    continue;
                }
                let cell = (place.at.0 - SPARKS_REACH + i, place.at.1 - SPARKS_REACH + j);
                let Some(unit) = self.living_on(cell) else { continue };
                if unit != caster && !caught.contains(&unit) && self.can_be_affected(Some(caster), spell, unit) {
                    caught.push(unit);
                }
            }
        }
        caught
    }

    fn living_on(&self, cell: (i32, i32)) -> Option<UnitId> {
        let stands = |unit: &&BattleUnit| {
            let covers = |p: UnitPosition| {
                CombatFootprint { size: p.size }.contains(cell.0 - p.at.0, cell.1 - p.at.1)
            };
            unit.alive() && unit.position.is_some_and(covers)
        };
        self.units().iter().find(stands).map(|u| u.id)
    }

    /// A spell aimed at a place works on everybody there (`317260`, `314af0`, `467300`). Then
    /// each magic mirror among them, a friend's too, answers with half of the strength.
    /// Returns where the spell and its reflections are seen.
    pub(super) fn cast_around(
        &mut self,
        caster: UnitId,
        spell: u8,
        rules: &Rules,
        power: i32,
        target: &SpellTarget,
        after: &mut Vec<AfterHit>,
    ) -> Result<Vec<Burst>, String> {
        let mut bursts = Vec::new();
        bursts.extend(match *target {
            SpellTarget::Cell(cell) => {
                let ring = (rules.aim == Aim::Ring).then_some(RING_AROUND_CELL);
                Some(Burst { at: cell_center(cell), ring })
            }
            SpellTarget::Unit(unit) => self.unit(unit).and_then(ring_around),
            _ => None,
        });
        let caught = self.spell_catches(caster, spell, target);
        for &unit in &caught {
            self.cast_on(caster, unit, rules, power, after)?;
        }
        for mirror in caught {
            if self.unit(mirror).is_some_and(|u| u.alive() && u.has_magic_mirror()) {
                bursts.extend(self.reflect_around(caster, mirror, spell, rules, half(power), after)?);
            }
        }
        Ok(bursts)
    }

    /// What a mirror makes of a spell aimed at a place depends on the spell.
    fn reflect_around(
        &mut self,
        caster: UnitId,
        mirror: UnitId,
        spell: u8,
        rules: &Rules,
        power: i32,
        after: &mut Vec<AfterHit>,
    ) -> Result<Option<Burst>, String> {
        let place = |id| self.unit(id).and_then(|u| u.position).ok_or("the unit is not on the field");
        let center = self.unit(caster).and_then(middle).ok_or("the caster is not on the field")?;
        let (caught, burst) = match rules.aim {
            // It bursts once more, around the caster (`317860`).
            Aim::Around { .. } => {
                let cell = (center.0 >> 4, center.1 >> 4);
                let caught = self.spell_catches(mirror, spell, &SpellTarget::Cell(cell));
                (caught, Some(Burst { at: cell_center(cell), ring: None }))
            }
            // The owner of the mirror sends sparks toward the caster (`467d10`), and here all
            // eight directions will do.
            Aim::Front => {
                let (from, to) = (place(mirror)?, place(caster)?);
                let facing = facing::toward(from.at, from.size, to.at, to.size);
                (self.in_front(mirror, spell, from, facing), None)
            }
            // A ring appears around the caster and burns only it (`3151b0`).
            _ => (vec![caster], self.unit(caster).and_then(ring_around)),
        };
        for unit in caught {
            self.cast_on(mirror, unit, rules, power, after)?;
        }
        Ok(burst)
    }

    /// Chain lightning (`1c8270`, `1c7800`): the whole damage to the first unit, then half as
    /// much to each next one, always the nearest of those not hit yet, friend or enemy.
    pub(super) fn chain(
        &mut self,
        caster: UnitId,
        first: UnitId,
        spell: u8,
        mut power: i32,
        after: &mut Vec<AfterHit>,
    ) -> Result<(), String> {
        let mut hit = vec![first];
        let mut last = first;
        loop {
            self.hurt(caster, last, effect::LIGHTNING, power, after)?;
            power /= 2;
            if power < 1 || hit.len() >= CHAIN_LENGTH {
                return Ok(());
            }
            let nearest = self.nearest_for_chain(caster, spell, last, &hit);
            if nearest.is_empty() {
                return Ok(());
            }
            let die = self.roll(last.0, caster.0, CHAIN_DIE) as usize;
            last = nearest[die % nearest.len()];
            hit.push(last);
        }
    }

    /// The nearest units the lightning can go to, middle to middle: several if they are
    /// equally far (`1c7b00`).
    fn nearest_for_chain(&self, caster: UnitId, spell: u8, from: UnitId, hit: &[UnitId]) -> Vec<UnitId> {
        let Some(start) = self.unit(from).and_then(middle) else { return Vec::new() };
        let distances: Vec<_> = self
            .units()
            .iter()
            .filter(|u| !hit.contains(&u.id) && self.can_be_affected(Some(caster), spell, u.id))
            .filter_map(|u| {
                let to = middle(u)?;
                Some(((to.0 - start.0).pow(2) + (to.1 - start.1).pow(2), u.id))
            })
            .collect();
        let least = distances.iter().map(|d| d.0).min();
        distances.into_iter().filter(|d| Some(d.0) == least).map(|d| d.1).collect()
    }
}

/// The strength of what a magic mirror sends back (`365780`).
pub(super) fn half(power: i32) -> i32 {
    (power + 1) / 2
}

/// A fire ring around a unit.
fn ring_around(unit: &BattleUnit) -> Option<Burst> {
    Some(Burst { at: middle(unit)?, ring: Some(i32::from(unit.position?.size) * 8) })
}
