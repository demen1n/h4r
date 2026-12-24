//! What helps a unit in battle besides its own numbers: the heroes of its side and the
//! ground under it (`decomp/influence.md`).
//!
//! A hero helps every creature of its side wherever it stands (`1f0ab0`): tactics gives
//! speed and movement, offense and defense percents, leadership luck and morale. Of several
//! heroes the best counts, for each number separately (`1f0ea0`). Heroes don't help other
//! heroes or themselves, and a fallen hero helps nobody.

use h4_state::army::Hero;

use super::state::{BattleState, BattleUnit, UnitId, UnitKind};
use crate::battlefield::{CombatFootprint, FLAG_HALF_MOVEMENT, FLAG_ROUGH};
use crate::effects::effect;
use crate::hero_stats::skill;
use crate::movement::is_native_terrain;

/// The terrain number of a river.
const RIVER: u8 = 9;

/// What the heroes of a side give its creatures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Aura {
    /// Percent added to the attack and to the defense.
    pub attack: i32,
    pub defense: i32,
    pub speed: i32,
    /// Movement points, 100 for a plain step.
    pub movement: i32,
    pub luck: i32,
    pub morale: i32,
}

impl Aura {
    /// The help of one hero. In a battle at sea the skills except leadership are worth no
    /// more than the hero's seamanship.
    pub fn of_hero(hero: &Hero, at_sea: bool) -> Aura {
        let at_most = if at_sea { level(hero, skill::SEAMANSHIP) } else { 5 };
        let fighting = |skill: u8| level(hero, skill).min(at_most);
        let tactics = fighting(skill::TACTICS);
        let leadership = level(hero, skill::LEADERSHIP) as i32;
        Aura {
            attack: fighting(skill::OFFENSE) as i32 * 10, // VA 0x988f8c
            defense: fighting(skill::DEFENSE) as i32 * 10, // VA 0x988f74
            speed: tactics as i32,                        // VA 0x988fa4
            movement: [0, 300, 450, 600, 750, 900][tactics], // VA 0x988fd4
            luck: leadership,                             // VA 0x988fec
            morale: leadership,                           // VA 0x988fbc
        }
    }

    fn best(self, other: Aura) -> Aura {
        Aura {
            attack: self.attack.max(other.attack),
            defense: self.defense.max(other.defense),
            speed: self.speed.max(other.speed),
            movement: self.movement.max(other.movement),
            luck: self.luck.max(other.luck),
            morale: self.morale.max(other.morale),
        }
    }
}

/// 0 without the skill, then 1 basic .. 5 grandmaster.
fn level(hero: &Hero, skill: u8) -> usize {
    hero.skills.get(&skill).map_or(0, |&mastery| (usize::from(mastery) + 1).min(5))
}

/// The ground under a unit, as the attack and the defense see it (`1f1870`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Footing {
    /// Part of the footprint is in a river or quicksand: worse defense and melee attack.
    pub mired: bool,
    /// Part of it is among bushes on the unit's native terrain: a quarter more defense.
    pub cover: bool,
}

impl BattleUnit {
    /// The unit is at home on this terrain (`1f5e00`). A hero never is by itself, only by
    /// artifacts (#106).
    pub fn is_native(&self, terrain: u8) -> bool {
        self.has_effect(effect::TERRAIN_WALK)
            || matches!(&self.kind, UnitKind::Creature { stats, .. } if is_native_terrain(stats.alignment, terrain))
    }

    /// A hero's mastery of pathfinding: it walks more easily itself, creatures don't.
    pub fn pathfinding(&self) -> Option<i32> {
        match &self.kind {
            UnitKind::Hero { hero, .. } => hero.skills.get(&skill::PATHFINDING).map(|&mastery| mastery.into()),
            UnitKind::Creature { .. } => None,
        }
    }
}

impl BattleState {
    /// What the heroes of its side give this unit.
    pub fn aura(&self, id: UnitId) -> Aura {
        let Some(unit) = self.unit(id) else { return Aura::default() };
        if matches!(unit.kind, UnitKind::Hero { .. }) {
            return Aura::default();
        }
        // Battles at sea aren't in the state yet (#197).
        let at_sea = false;
        self.units()
            .iter()
            .filter(|u| u.controller() == unit.controller() && u.alive() && u.position.is_some())
            .filter_map(|u| match &u.kind {
                UnitKind::Hero { hero, .. } => Some(Aura::of_hero(hero, at_sea)),
                UnitKind::Creature { .. } => None,
            })
            .fold(Aura::default(), Aura::best)
    }

    /// A fallen hero's tactics no longer hurry its side: the rest of the round goes by the
    /// new speeds. Everything else an aura gives is asked for when it is needed.
    pub(super) fn hero_fell(&mut self, id: UnitId) -> Result<(), String> {
        let Some(unit) = self.unit(id) else { return Ok(()) };
        let UnitKind::Hero { hero, .. } = &unit.kind else { return Ok(()) };
        if Aura::of_hero(hero, false).speed == 0 {
            return Ok(());
        }
        let side = unit.controller();
        let Some(round) = &self.turns().initiative else { return Ok(()) };
        let slower: Vec<(UnitId, i32)> = round
            .entries
            .iter()
            .filter(|e| self.unit(e.unit).is_some_and(|u| u.controller() == side && u.alive()))
            .map(|e| (e.unit, e.stats.speed, self.speed(e.unit)))
            .filter(|(_, before, now)| before != now)
            .map(|(unit, _, now)| (unit, now))
            .collect();
        slower.into_iter().try_for_each(|(unit, speed)| self.set_turn_speed(unit, speed))
    }

    pub fn footing(&self, id: UnitId) -> Footing {
        let mut footing = Footing::default();
        let Some((unit, place)) = self.unit(id).and_then(|u| Some((u, u.position?))) else { return footing };
        for (dx, dy) in (CombatFootprint { size: place.size }).cells() {
            let Some(cell) = self.field().cell(place.at.0 + dx, place.at.1 + dy) else { continue };
            let ground = cell.surface;
            footing.mired |= ground.flags & FLAG_HALF_MOVEMENT != 0 || ground.terrain == RIVER;
            footing.cover |= ground.flags & FLAG_ROUGH != 0 && unit.is_native(ground.terrain);
        }
        footing
    }

    /// Speed with auras and effects, for the turn order.
    pub fn speed(&self, id: UnitId) -> i32 {
        let Some(unit) = self.unit(id) else { return 0 };
        super::unit_effects::speed_with_effects(unit.speed() + self.aura(id).speed, &unit.effect_ids())
    }

    /// Luck from auras and effects, -10..10. The bonus a unit brings from the map is #213.
    pub fn luck(&self, id: UnitId) -> i32 {
        let Some(unit) = self.unit(id) else { return 0 };
        super::unit_effects::luck_with_effects(self.aura(id).luck, &unit.effect_ids())
    }
}
