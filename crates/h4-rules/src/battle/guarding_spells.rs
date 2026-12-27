//! Spells that guard or forbid (`decomp/guarding_spells.md`, read from the disassembly):
//! cowardice, sanctuary, martyr, guardian angel, divine intervention, and stealing
//! enchantments.
//!
//! An angel and a martyr do their work when somebody is hurt, whatever hurt it. What they did
//! is written down in the battle ([`Aside`]) and [`BattleState::settle`] hands it over to the
//! report of the blow or the spell.

use serde::{Deserialize, Serialize};

use super::after_hit::AfterHit;
use super::casting::CastReport;
use super::state::{side_index, BattleState, CombatEvent, UnitId};
use super::{area_spells::SpellTarget, Side};
use crate::effects::{effect, flag};

/// The purposes of the dice that choose what is stolen and who gets it (`478260`).
const STOLEN_DIE: u32 = 0x0d;
const RECEIVER_DIE: u32 = 0x0e;

/// For how many rounds a side can't cast a sanctuary after the last one: counted from the
/// spell, or from the end of the last sanctuary, whichever is over first.
const ROUNDS_AFTER_CAST: u32 = 9;
const ROUNDS_AFTER_END: u32 = 3;

/// Until when a side can't cast another sanctuary (`+0x490`, `+0x498`): in the turns of that
/// round, those who are faster than `speed` still can't.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SanctuaryPause {
    pub round: u32,
    pub speed: i32,
}

/// Something that happened while a unit was being hurt and isn't in a report yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Aside {
    /// The guardian angel brought creatures back at once.
    Saved { unit: UnitId, revived: i32 },
    /// A martyr takes this damage on itself. `from`: whose it was, and before that whose.
    Passed { martyr: UnitId, damage: i32, from: Vec<UnitId> },
}

impl BattleState {
    /// Whether cowardice keeps `from` off this enemy (`1f52f0`): it only dares to touch those
    /// who have fewer hit points than itself.
    pub fn is_cowed_by(&self, from: UnitId, enemy: UnitId) -> bool {
        let (Some(from), Some(enemy)) = (self.unit(from), self.unit(enemy)) else { return false };
        from.controller() != enemy.controller()
            && from.has_effect(effect::COWARDICE)
            && from.total_hits() <= enemy.total_hits()
    }

    /// The active unit does something that a sanctuary doesn't forgive (`169000`): strikes,
    /// shoots or casts. Walking, waiting and defending are fine.
    pub(super) fn leave_sanctuary(&mut self, unit: UnitId) -> Result<(), String> {
        self.remove_effect(unit, effect::SANCTUARY)
    }

    /// Whether the side of `caster` has to wait before the next sanctuary (`17bee0`).
    pub fn sanctuary_is_too_soon(&self, caster: UnitId) -> bool {
        let Some(side) = self.unit(caster).map(|u| u.controller()) else { return false };
        let now = self.turns().round;
        self.sanctuary_pauses()[side_index(side)]
            .is_some_and(|pause| now < pause.round || (now == pause.round && pause.speed < self.speed(caster)))
    }

    /// A side has cast a sanctuary (`17be00`).
    pub(super) fn sanctuary_was_cast(&mut self, caster: UnitId) -> Result<(), String> {
        let side = self.unit(caster).ok_or("unknown battle unit")?.controller();
        let pause = SanctuaryPause { round: self.turns().round + ROUNDS_AFTER_CAST, speed: self.speed(caster) };
        self.sanctuary_pauses_mut()[side_index(side)] = Some(pause);
        Ok(())
    }

    /// `unit` of this side has just lost its sanctuary. After the last one the wait becomes
    /// shorter (`17be40`).
    pub(super) fn sanctuary_has_ended(&mut self, unit: UnitId, side: Side) {
        if self.units().iter().any(|u| u.controller() == side && u.has_effect(effect::SANCTUARY)) {
            return;
        }
        let round = self.turns().round + ROUNDS_AFTER_END;
        // At the end of a turn nobody is active any more, but it is this very unit's turn.
        let speed = self.speed(self.turns().active.unwrap_or(unit));
        let pause = &mut self.sanctuary_pauses_mut()[side_index(side)];
        if pause.is_none_or(|old| round < old.round || (round == old.round && speed > old.speed)) {
            *pause = Some(SanctuaryPause { round, speed });
        }
    }

    /// A stack has lost creatures and still stands: its angel brings them back at once, as
    /// many as it has lives left (`1f4ad0`).
    pub(super) fn call_angel(&mut self, unit: UnitId) -> Result<(), String> {
        let revived = self.spend_angel(unit)?;
        if revived > 0 {
            self.push_aside(Aside::Saved { unit, revived });
        }
        Ok(())
    }

    /// Whether a guardian angel is going to bring a dead unit back.
    pub(super) fn has_angel_waiting(&self, id: UnitId) -> bool {
        self.unit(id).is_some_and(|u| {
            let has_lives = u.effect(effect::GUARDIAN_ANGEL).is_some_and(|angel| angel.strength > 0);
            !u.alive()
                && has_lives
                && u.fallen().min(u.body.last_losses) > 0
                && u.position.is_some_and(|place| self.can_deploy(id, place))
        })
    }

    /// The angel gives back what the last blow took. Returns how many came back.
    fn spend_angel(&mut self, id: UnitId) -> Result<i32, String> {
        let unit = self.unit_mut(id)?;
        let fallen = unit.fallen();
        let body = &mut unit.body;
        let Some(angel) = body.effects.iter_mut().find(|e| e.id == effect::GUARDIAN_ANGEL) else { return Ok(0) };
        let revived = body.last_losses.min(angel.strength).min(fallen).max(0);
        angel.strength -= revived;
        body.count += revived;
        let used_up = angel.strength == 0;
        if revived > 0 {
            self.log(CombatEvent::Healed { unit: id, revived, healed: 0 });
        }
        if used_up {
            self.remove_effect(id, effect::GUARDIAN_ANGEL)?;
        }
        Ok(revived)
    }

    /// The angels of those who are dead: the game lets them act when the action that killed
    /// them is over (`1f4cb0`). They come before the phoenixes' own rebirth.
    pub(super) fn call_angels_of_the_dead(&mut self) -> Result<Vec<CastReport>, String> {
        let mut reports = Vec::new();
        let dead = self.units().iter().filter(|u| !u.alive() && u.has_effect(effect::GUARDIAN_ANGEL));
        for id in dead.map(|u| u.id).collect::<Vec<_>>() {
            if !self.has_angel_waiting(id) {
                // It had its chance; nobody rises later, in the middle of something else.
                self.remove_effect(id, effect::GUARDIAN_ANGEL)?;
                continue;
            }
            let (spell, target) = (effect::GUARDIAN_ANGEL, SpellTarget::Nobody);
            self.log(CombatEvent::SpellCast { unit: id, spell, cost: 0, target: target.clone() });
            let revived = self.spend_angel(id)?;
            self.stand_up(id)?;
            let after = vec![AfterHit::Saved { unit: id, revived }];
            reports.push(CastReport { caster: id, spell, cost: 0, target, walked: None, bursts: Vec::new(), after });
        }
        Ok(reports)
    }

    /// How much of the damage to `target` its martyr takes (`1f2800`): all that it has hit
    /// points for. `from` are those it has already gone through, so that it can't go in a
    /// circle: stolen martyrs can make one.
    pub(super) fn martyr_takes(&self, target: UnitId, damage: i32, from: &[UnitId]) -> Option<(UnitId, i32)> {
        let martyr = self.unit(target)?.body.martyr?;
        let unit = self.unit(martyr).filter(|u| u.alive() && martyr != target && !from.contains(&martyr))?;
        let taken = damage.min(unit.total_hits()? - unit.body.pending_damage);
        (taken > 0).then_some((martyr, taken))
    }

    /// The first unit takes all the damage of the second from now on (`38b970`, `1f5990`).
    pub(super) fn make_martyr(&mut self, martyr: UnitId, ward: UnitId) -> Result<(), String> {
        self.add_effect(ward, effect::MARTYR, 0)?;
        self.unit_mut(ward)?.body.martyr = Some(martyr);
        Ok(())
    }

    /// Finish what the angels and martyrs have begun: a martyr is hurt only now, and somebody
    /// else may be a martyr for it, too. What happened goes into the report.
    pub(super) fn settle(&mut self, after: &mut Vec<AfterHit>) -> Result<(), String> {
        while let Some(aside) = self.next_aside() {
            match aside {
                Aside::Saved { unit, revived } => after.push(AfterHit::Saved { unit, revived }),
                Aside::Passed { martyr, damage, from } => {
                    if self.unit(martyr).is_some_and(|u| u.alive()) {
                        self.add_damage_from(martyr, damage, false, from)?;
                        let losses = self.apply_damage(martyr)?;
                        after.push(AfterHit::Damage { unit: martyr, effect: effect::MARTYR, losses });
                    }
                }
            }
        }
        Ok(())
    }

    /// The blessings of `victim` that `thief` could give to somebody of its side (`1b2430`),
    /// the latest first, as the game keeps them.
    pub(super) fn loot(&self, thief: UnitId, victim: UnitId) -> Vec<u8> {
        let Some(victim) = self.unit(victim) else { return Vec::new() };
        let can_be_taken = |id| {
            self.spells().has(id, flag::BLESSING)
                && !self.spells().has(id, flag::CANNOT_BE_DISPELLED)
                && !self.receivers(thief, id).is_empty()
        };
        victim.body.effects.iter().rev().filter(|e| !e.lasting && can_be_taken(e.id)).map(|e| e.id).collect()
    }

    /// `1b3451`: a thief has to find something. Spells that don't steal don't mind.
    pub(super) fn has_loot(&self, thief: Option<UnitId>, spell: u8, victim: UnitId) -> bool {
        let steals = matches!(spell, effect::STEAL_ALL | effect::STEAL_ENCHANTMENT);
        !steals || thief.is_none_or(|thief| !self.loot(thief, victim).is_empty())
    }

    /// The living of the thief's side on whom the spell could be.
    fn receivers(&self, thief: UnitId, spell: u8) -> Vec<UnitId> {
        let side = self.unit(thief).map(|u| u.controller());
        let ours = self.units().iter().filter(|u| u.alive() && Some(u.controller()) == side);
        ours.map(|u| u.id).filter(|&id| self.can_be_affected(None, spell, id)).collect()
    }

    /// Take one blessing from `victim` and give it to a unit of the thief's side, both chosen
    /// by dice (`478260`). Returns whether there was anything to take.
    pub(super) fn steal(&mut self, thief: UnitId, victim: UnitId, after: &mut Vec<AfterHit>) -> Result<bool, String> {
        let loot = self.loot(thief, victim);
        if loot.is_empty() {
            return Ok(false);
        }
        let stolen = loot[self.roll(victim.0, thief.0, STOLEN_DIE) as usize % loot.len()];
        let receivers = self.receivers(thief, stolen);
        let receiver = receivers[self.roll(victim.0, thief.0, RECEIVER_DIE) as usize % receivers.len()];
        let from = self.unit(victim).ok_or("unknown battle unit")?;
        let (strength, martyr) = (from.effect(stolen).map_or(0, |e| e.strength), from.body.martyr);
        self.add_effect(receiver, stolen, strength)?;
        if stolen == effect::MARTYR {
            // The martyr stays the same, though it now suffers for an enemy.
            self.unit_mut(receiver)?.body.martyr = martyr;
        }
        self.remove_effect(victim, stolen)?;
        after.push(AfterHit::Effect { unit: victim, effect: effect::STEAL_ENCHANTMENT });
        after.push(AfterHit::Effect { unit: receiver, effect: stolen });
        Ok(true)
    }

    /// Steal from all enemies until there is nothing left to take (`478b70`).
    pub(super) fn steal_all(&mut self, thief: UnitId, spell: u8, after: &mut Vec<AfterHit>) -> Result<(), String> {
        loop {
            let victim = self.units().iter().map(|u| u.id).find(|&id| self.can_be_robbed(thief, spell, id));
            let Some(victim) = victim else { return Ok(()) };
            if !self.steal(thief, victim, after)? {
                return Ok(());
            }
        }
    }

    pub(super) fn can_be_robbed(&self, thief: UnitId, spell: u8, victim: UnitId) -> bool {
        self.unit(victim).is_some_and(|u| u.alive()) && self.can_aim_spell(thief, spell, victim)
    }

    /// Whether divine intervention has anything to do for a friend (`1b4c50`, `1b4060`): wounds,
    /// a curse, or a dead hero. Dead creatures stay dead.
    pub(super) fn needs_intervention(&self, id: UnitId) -> bool {
        let Some(unit) = self.unit(id) else { return false };
        if unit.alive() {
            return unit.body.wounds > 0 || unit.effect_ids().into_iter().any(|id| self.spells().has(id, flag::CURSE));
        }
        unit.creature().is_none() && unit.fallen() > 0 && unit.position.is_some_and(|p| self.can_deploy(id, p))
    }

    /// Divine intervention for one friend (`38d960`): all curses go, wounds close, a dead hero
    /// rises.
    pub(super) fn intervene(&mut self, id: UnitId, spell: u8, power: i32, after: &mut Vec<AfterHit>) -> Result<(), String> {
        let curses = self.unit(id).map_or(Vec::new(), |u| u.effect_ids());
        for curse in curses.into_iter().filter(|&c| self.spells().has(c, flag::CURSE)).collect::<Vec<_>>() {
            self.remove_effect(id, curse)?;
        }
        if !self.unit(id).is_some_and(|u| u.alive()) {
            return self.resurrect(id, spell, power, after);
        }
        let (revived, healed) = self.heal(id, power, false)?;
        after.push(AfterHit::Effect { unit: id, effect: spell });
        after.push(AfterHit::Healed { unit: id, revived, healed });
        Ok(())
    }
}
