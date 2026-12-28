//! Spells that bring new units into a battle or raise the dead (`decomp/summoning.md`, read
//! from the disassembly): summoning, phantom images, animated dead and raised undead,
//! resurrection and rebirth, and banishment, which sends the summoned away.
//!
//! A unit a spell has brought belongs to no army ([`BattleUnit::slot`] is `None`). It lives by
//! the spell, which stays on it as an effect: whoever takes the effect off destroys it. When it
//! dies it leaves no body, and nothing of it is left after the battle.

use serde::{Deserialize, Serialize};

use super::after_hit::AfterHit;
use super::area_spells::SpellTarget;
use super::casting::{middle, rules_of, CastReport, Works};
use super::path_prepare::{angle, direction};
use super::shooting::edge_distance;
use super::state::{BattleState, BattleUnit, Body, CombatEvent, UnitId, UnitKind, UnitPosition};
use super::unit_effects::makes_undead_or_phantom;
use super::Side;
use crate::abilities;
use crate::creatures::CreatureStats;
use crate::effects::effect;

/// A creature that spells can bring: a battle keeps what it needs to know about it, so that it
/// never has to look into the game's files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summon {
    pub creature: usize,
    pub stats: CreatureStats,
    /// Footprint diameter of its model.
    pub size: u8,
}

/// The purpose of the die that chooses the place.
const PLACE_DIE: u32 = 0x10;
/// The purpose of the die for morale, thrown for a new unit when it is made.
const MORALE_DIE: u32 = 0x1c;
/// Places so much farther than the nearest one will do too, in 1/16 of a cell.
const NEAR_ENOUGH: i32 = 0x40;

/// A unit to be made: what it is and how many.
struct Newcomer {
    summon: Summon,
    number: i32,
    /// Hit points the stack is given; `None` for a stack that comes whole.
    hits: Option<i32>,
    spell_points: i32,
}

impl BattleState {
    /// The creatures that the spells known in this battle can bring, for
    /// [`BattleState::set_summons`].
    pub fn summonable(&self) -> Vec<usize> {
        let mut creatures: Vec<usize> = self
            .units()
            .iter()
            .flat_map(|u| self.known_spells(u.id))
            .filter(|&spell| rules_of(spell).is_some())
            .filter_map(|spell| self.spells().get(spell)?.creature)
            .collect();
        creatures.sort_unstable();
        creatures.dedup();
        creatures
    }

    pub(super) fn summon_of(&self, spell: u8) -> Option<&Summon> {
        let creature = self.spells().get(spell)?.creature?;
        self.summons().iter().find(|s| s.creature == creature)
    }

    /// The unit of `side` that this spell has already brought, of this creature (`177e80`):
    /// the spell makes it larger instead of bringing another. Both phantom spells count as
    /// one.
    fn brought_before(&self, side: Side, spell: u8, creature: usize) -> Option<UnitId> {
        let by_it = |unit: &BattleUnit| match spell {
            effect::CLONE | effect::ILLUSIONARY_ALLY => {
                unit.has_effect(effect::CLONE) || unit.has_effect(effect::ILLUSIONARY_ALLY)
            }
            _ => unit.has_effect(spell),
        };
        let is_it = |unit: &&BattleUnit| {
            unit.summoned() && unit.alive() && unit.controller() == side && by_it(unit) && unit.creature() == Some(creature)
        };
        self.units().iter().find(is_it).map(|u| u.id)
    }

    /// Every corner cell where somebody of this size could stand, in the game's order: rows
    /// from the last to the first (`177030`).
    fn free_places(&self, size: u8) -> impl Iterator<Item = (i32, i32)> + '_ {
        let rows = (0..self.field().row_count() as i32).rev();
        // Nobody has the ID 0, so nobody's cells count as free.
        let fits = move |&at: &(i32, i32)| self.can_deploy(UnitId(0), UnitPosition { at, size });
        rows.filter_map(|x| self.field().row_bounds(x).map(|(start, end)| (x, start, end)))
            .flat_map(|(x, start, end)| (start..end).map(move |y| (x, y)))
            .filter(fits)
    }

    /// Whether what the spell brings has a place to appear. Otherwise the game says that there
    /// is no room, and nothing is paid.
    pub(super) fn has_room_for(&self, caster: UnitId, spell: u8, target: UnitId) -> bool {
        let (Some(caster), Some(target)) = (self.unit(caster), self.unit(target)) else { return false };
        let by_spell = self.summon_of(spell);
        let Some(creature) = by_spell.map(|s| s.creature).or(target.creature()) else { return false };
        if self.brought_before(caster.controller(), spell, creature).is_some() {
            return true;
        }
        let Some(size) = by_spell.map(|s| s.size).or(target.position.map(|p| p.size)) else { return false };
        self.free_places(size).next().is_some()
    }

    /// Choose a place for a new unit beside the caster and where it faces (`47bca0`): of the
    /// nearest places those that are ahead of the caster, and one of these by a die.
    fn place_beside(&mut self, caster: UnitId, id: UnitId, side: Side, size: u8) -> Result<(UnitPosition, u8), String> {
        let anchor = self.unit(caster).ok_or("unknown battle unit")?;
        let from = middle(anchor).ok_or("the caster is not on the field")?;
        let ahead = i32::from(anchor.facing);
        let center = |at: (i32, i32)| (at.0 * 16 + i32::from(size) * 8, at.1 * 16 + i32::from(size) * 8);
        let distance = |at| {
            let to = center(at);
            f64::from((to.0 - from.0).pow(2) + (to.1 - from.1).pow(2)).sqrt() as i32
        };
        let mut places: Vec<_> = self.free_places(size).map(|at| (distance(at), at)).collect();
        let nearest = places.iter().map(|p| p.0).min().ok_or("there is no room for a new unit")?;
        places.retain(|p| p.0 <= nearest + NEAR_ENOUGH);
        // A plain difference of the numbers: for the game 7 and 0 are far apart.
        let turned = |at| (direction(from, center(at)) as i32 - ahead).abs();
        let least = places.iter().map(|p| turned(p.1)).min().unwrap_or(0);
        places.retain(|p| turned(p.1) <= least);

        let die = self.roll(id.0, caster.0, PLACE_DIE) as usize;
        let at = places[die % places.len()].1;
        // The game's slip: it takes the direction to the number of the cell as if that were
        // sixteenths, that is, to a corner of the field. Mostly it is an odd one, and then the
        // unit turns to the enemy.
        let facing = self.straight_facing(direction(from, at) as i32, center(at), size, side);
        Ok((UnitPosition { at, size }, facing))
    }

    /// Creatures stand facing one of the four straight directions. Of the two next to a slanted
    /// one, the one nearer to the nearest enemy (`1f5a70`).
    fn straight_facing(&self, facing: i32, center: (i32, i32), size: u8, side: Side) -> u8 {
        if facing % 2 == 0 {
            return facing as u8;
        }
        let looks = facing * 45;
        let apart = |angle: i32| {
            let d = (angle - looks).abs() % 360;
            if d > 180 { 360 - d } else { d }
        };
        let mut nearest: Option<(i32, i32, i32)> = None;
        for enemy in self.units().iter().filter(|u| u.alive() && u.controller() != side) {
            let (Some(to), Some(p)) = (middle(enemy), enemy.position) else { continue };
            let corner = (p.at.0 * 16, p.at.1 * 16);
            let distance = edge_distance(center, size.into(), corner, p.size.into());
            let at = angle((to.0 - center.0, to.1 - center.1));
            // Of the equally near, the last one of those it looks at most directly.
            if nearest.is_none_or(|(d, a, _)| (distance, apart(at)) <= (d, a)) {
                nearest = Some((distance, apart(at), at));
            }
        }
        let clockwise = match nearest {
            Some((_, _, at)) => (at + 720 - looks) % 360 <= 180,
            None => facing < 4,
        };
        ((if clockwise { facing + 1 } else { facing - 1 }) & 7) as u8
    }

    /// Make a new unit and put it beside the caster, on whose side it fights.
    fn bring(&mut self, caster: UnitId, spell: u8, new: Newcomer, after: &mut Vec<AfterHit>) -> Result<(), String> {
        let side = self.unit(caster).ok_or("unknown battle unit")?.controller();
        let id = self.new_id()?;
        let Newcomer { summon: Summon { creature, stats, size }, number, hits, spell_points } = new;
        let morale_roll = (self.roll(0, id.0, MORALE_DIE) % 10) as u8;
        let (position, facing) = self.place_beside(caster, id, side, size)?;
        let mut body = Body::new(number, stats.shots, spell_points);
        if let Some(hits) = hits {
            let (count, healed) = super::wounds::revive(number, 0, stats.hit_points, hits);
            (body.count, body.wounds) = (count, -healed);
        }
        let kind = UnitKind::Creature { creature, stats };
        let unit = BattleUnit { id, side, slot: None, kind, body, position: Some(position), facing };
        self.add_unit(unit, spell, morale_roll, super::action::initiative_stats)?;
        after.push(AfterHit::Appeared { unit: id, spell });
        Ok(())
    }

    /// Make a stack that a spell brought larger by so many hit points (`1f9130`, `1f34a0`).
    fn reinforce(&mut self, unit: UnitId, spell: u8, hits: i32, after: &mut Vec<AfterHit>) -> Result<(), String> {
        let target = self.unit_mut(unit)?;
        let hit_points = target.hit_points();
        let total = target.total_hits().ok_or("stack hit points overflow")?;
        let needed = total.checked_add(hits).and_then(|n| n.checked_add(hit_points - 1)).ok_or("stack hit points overflow")?;
        let number = needed / hit_points - target.body.count;
        if number > 0 {
            target.body.initial_count += number;
            self.log(CombatEvent::Reinforced { unit, number });
        }
        let (revived, healed) = self.heal(unit, hits, true)?;
        after.push(AfterHit::Effect { unit, effect: spell });
        after.push(AfterHit::Healed { unit, revived, healed });
        Ok(())
    }

    /// Summon creatures (`47bfb0`, `47c3a0`): the power of such a spell is their number.
    fn summon(&mut self, caster: UnitId, spell: u8, number: i32, after: &mut Vec<AfterHit>) -> Result<(), String> {
        let summon = self.summon_of(spell).ok_or("the battle doesn't know the creature of this spell")?.clone();
        let side = self.unit(caster).ok_or("unknown battle unit")?.controller();
        let spell_points = summon.stats.spell_points;
        if let Some(old) = self.brought_before(side, spell, summon.creature) {
            let hits = self.unit(old).map_or(0, |u| u.hit_points()).saturating_mul(number);
            self.unit_mut(old)?.body.spell_points = spell_points;
            return self.reinforce(old, spell, hits, after);
        }
        self.bring(caster, spell, Newcomer { summon, number, hits: None, spell_points }, after)
    }

    /// A phantom of a unit (`47d230`): so many hit points of it, and it can't cast spells.
    fn phantom(&mut self, caster: UnitId, of: UnitId, spell: u8, hits: i32, after: &mut Vec<AfterHit>) -> Result<(), String> {
        let summon = self.as_summon(of)?;
        let side = self.unit(caster).ok_or("unknown battle unit")?.controller();
        if let Some(old) = self.brought_before(side, spell, summon.creature) {
            return self.reinforce(old, spell, hits, after);
        }
        let number = creatures_in(hits, summon.stats.hit_points);
        self.bring(caster, spell, Newcomer { summon, number, hits: Some(hits), spell_points: 0 }, after)
    }

    /// The same creature as a unit.
    fn as_summon(&self, unit: UnitId) -> Result<Summon, String> {
        let unit = self.unit(unit).ok_or("unknown battle unit")?;
        let UnitKind::Creature { creature, stats } = &unit.kind else { return Err("a hero can't be copied".into()) };
        let size = unit.position.ok_or("the unit is not on the field")?.size;
        Ok(Summon { creature: *creature, stats: stats.clone(), size })
    }

    /// Make undead of the bodies of a stack (`405890`): the same creatures if the spell has no
    /// creature of its own, otherwise that one. They serve the caster and appear beside it,
    /// and the bodies are used up.
    fn raise(&mut self, caster: UnitId, dead: UnitId, spell: u8, power: i32, after: &mut Vec<AfterHit>) -> Result<(), String> {
        let side = self.unit(caster).ok_or("unknown battle unit")?.controller();
        let corpse = self.unit(dead).ok_or("unknown battle unit")?;
        let (fallen, hit_points) = (corpse.fallen(), corpse.hit_points());
        let all = fallen.saturating_mul(hit_points);
        // Hit points the undead get, and those that take bodies.
        let (summon, hits, spent) = match self.summon_of(spell) {
            // Here the power is a number of undead: not more than bodies, and not more than
            // the hit points of the dead are enough for (`406750`).
            Some(undead) => {
                let own = undead.stats.hit_points;
                let number = power.min(fallen).min(creatures_in(all, own));
                (undead.clone(), number.saturating_mul(own), power.saturating_mul(own))
            }
            None => (self.as_summon(dead)?, power.min(all), power),
        };
        let bodies = creatures_in(spent, hit_points).min(fallen);
        match self.brought_before(side, spell, summon.creature) {
            Some(old) => self.reinforce(old, spell, hits, after)?,
            None => {
                let number = creatures_in(hits, summon.stats.hit_points);
                let spell_points = summon.stats.spell_points;
                self.bring(caster, spell, Newcomer { summon, number, hits: Some(hits), spell_points }, after)?;
            }
        }
        let body = &mut self.unit_mut(dead)?.body;
        body.permanent_deaths += bodies;
        self.log(CombatEvent::BodiesUsed { unit: dead, number: bodies });
        let gone = |u: &BattleUnit| !u.alive() && u.fallen() == 0;
        if self.unit(dead).is_some_and(gone) {
            self.vanish(dead)?;
            after.push(AfterHit::Vanished { unit: dead });
        }
        Ok(())
    }

    /// Bring the dead of a stack back to life (`403fc0`).
    pub(super) fn resurrect(&mut self, target: UnitId, spell: u8, power: i32, after: &mut Vec<AfterHit>) -> Result<(), String> {
        let unit = self.unit(target).ok_or("unknown battle unit")?;
        let was_dead = !unit.alive();
        let needed = unit.fallen().saturating_mul(unit.hit_points()).saturating_add(unit.body.wounds);
        let (revived, healed) = self.heal(target, power.min(needed), true)?;
        if was_dead && revived > 0 {
            self.stand_up(target)?;
        }
        after.push(AfterHit::Effect { unit: target, effect: spell });
        after.push(AfterHit::Healed { unit: target, revived, healed });
        Ok(())
    }

    /// Who can get the life of `victim` if it is sacrificed (`407c90`): friends with somebody to
    /// bring back. A dead one needs its place free, and the victim still stands on its own.
    /// Empty if this unit can't be sacrificed.
    pub fn heirs(&self, caster: UnitId, victim: UnitId) -> Vec<UnitId> {
        if !self.can_aim_spell(caster, effect::SACRIFICE, victim) {
            return Vec::new();
        }
        let others = self.units().iter().map(|u| u.id).filter(|&id| id != victim);
        others.filter(|&id| self.can_aim_spell(caster, effect::SACRIFICE_CLIENT, id)).collect()
    }

    /// One stack dies, never to come back, and another gets twice the hit points it had
    /// (`4080d0`, `407ff0`).
    pub(super) fn sacrifice(&mut self, victim: UnitId, heir: UnitId, after: &mut Vec<AfterHit>) -> Result<(), String> {
        let unit = self.unit(victim).ok_or("unknown battle unit")?;
        let life = unit.total_hits().ok_or("stack hit points overflow")?.saturating_mul(2);
        let number = unit.body.count;
        // The angel would bring them back.
        self.remove_effect(victim, effect::GUARDIAN_ANGEL)?;
        let losses = self.kill_forever(victim, number)?;
        after.push(AfterHit::Damage { unit: victim, effect: effect::SACRIFICE, losses });
        self.resurrect(heir, effect::RESURRECTION, life, after)
    }

    /// The spells of this module at work on one unit.
    pub(super) fn cast_life(
        &mut self,
        caster: UnitId,
        target: UnitId,
        works: Works,
        spell: u8,
        power: i32,
        after: &mut Vec<AfterHit>,
    ) -> Result<(), String> {
        match works {
            Works::Summon => self.summon(caster, spell, power, after),
            Works::Phantom => self.phantom(caster, target, spell, power, after),
            Works::Raise => self.raise(caster, target, spell, power, after),
            _ => self.resurrect(target, spell, power, after),
        }
    }

    /// What the spells of this module ask of their target (`1b4770`, `1b42b0`, `1b1c40`).
    pub(super) fn can_give_life(&self, caster: Option<UnitId>, spell: u8, target: &BattleUnit) -> bool {
        let is_creature = target.creature().is_some();
        let power = caster.map(|c| self.spell_power(c, spell));
        // The second half of a sacrifice is a resurrection (`1b30a0`).
        let works = match spell {
            effect::SACRIFICE_CLIENT => Some(Works::Resurrect),
            _ => rules_of(spell).map(|r| r.works),
        };
        match works {
            Some(Works::Raise) => {
                let protected = target.has_effect(effect::SACRED_GROUND)
                    && !target.abilities().contains(&abilities::SPELL_VULNERABILITY);
                is_creature && target.fallen() > 0 && target.position.is_some() && !protected
            }
            // A dead stack needs its place back.
            Some(Works::Resurrect) => {
                target.fallen() > 0 && target.position.is_some_and(|p| target.alive() || self.can_deploy(target.id, p))
            }
            // `1b531a`
            Some(Works::Sacrifice) => is_creature && !target.summoned(),
            Some(Works::Intervene) => self.needs_intervention(target.id),
            Some(Works::Phantom) => is_creature && power.is_none_or(|p| p >= target.hit_points() / 2),
            // It has to be enough for one creature.
            Some(Works::Banish) => {
                target.summoned()
                    && caster.is_none_or(|c| self.harm(c, target.id, spell, power.unwrap_or(0)) >= target.hit_points())
            }
            _ => true,
        }
    }

    /// Whether a dead unit is going to come back to life by itself (`1f4f70`): a guardian
    /// angel sees to it, or it is a phoenix, which casts rebirth if it has the spell points.
    pub(super) fn will_rise(&self, id: UnitId) -> bool {
        self.has_angel_waiting(id) || self.unit(id).is_some_and(|u| {
            !u.alive()
                && u.position.is_some()
                && u.own_abilities().contains(&abilities::REBIRTH)
                && u.body.spell_points >= self.spell_cost(id, effect::REBIRTH)
                && self.can_be_affected(None, effect::REBIRTH, id)
        })
    }

    /// Those who can come back by themselves do so. The game puts that off until the action
    /// that killed them is over, and so must the caller.
    pub(super) fn rise_again(&mut self) -> Result<Vec<CastReport>, String> {
        let mut reports = self.call_angels_of_the_dead()?;
        let dead: Vec<UnitId> = self.units().iter().map(|u| u.id).filter(|&id| self.will_rise(id)).collect();
        for id in dead {
            let (spell, target) = (effect::REBIRTH, SpellTarget::Nobody);
            let (cost, power) = (self.spell_cost(id, spell), self.spell_power(id, spell));
            self.unit_mut(id)?.body.spell_points -= cost;
            self.log(CombatEvent::SpellCast { unit: id, spell, cost, target: target.clone() });
            let mut after = Vec::new();
            self.resurrect(id, spell, power, &mut after)?;
            reports.push(CastReport { caster: id, spell, cost, target, walked: None, bursts: Vec::new(), after });
        }
        Ok(reports)
    }

    /// Whether the unit is the work of a spell that dispelling destroys, whoever it serves
    /// (`1b30a0`).
    pub(super) fn is_undone_by_dispelling(&self, spell: u8, unit: &BattleUnit) -> bool {
        matches!(spell, effect::DISPEL | effect::CANCELLATION) && unit.effect_ids().into_iter().any(makes_undead_or_phantom)
    }
}

/// How many creatures it takes to have so many hit points, the last one not whole.
fn creatures_in(hits: i32, hit_points: i32) -> i32 {
    // The hit points of a creature are at least 1.
    hits / hit_points + i32::from(hits % hit_points > 0)
}
