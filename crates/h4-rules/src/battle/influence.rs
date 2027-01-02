//! What helps a unit in battle besides its own numbers: the heroes of its side and the
//! ground under it (`decomp/influence.md`).
//!
//! A hero helps every creature of its side wherever it stands (`1f0ab0`): tactics gives
//! speed and movement, offense and defense percents, leadership luck and morale. Of several
//! heroes the best counts, for each number separately (`1f0ea0`). A fallen hero helps nobody.
//!
//! Skills help creatures only. What heroes wear may work on anybody, the enemy too
//! ([`crate::artifact_effects`]): the numbers are chosen like those of the skills and added
//! to them, abilities, lasting spells and immunities pile up. All this is worked out when
//! the battle starts and again when a hero falls or somebody changes sides, and stays on
//! the unit in between ([`Influence`]).

use serde::{Deserialize, Serialize};

use h4_state::army::Hero;

use super::state::{BattleState, BattleUnit, UnitId, UnitKind};
use crate::artifact_effects::{worn_effects, Does, Whom};
use crate::battlefield::{CombatFootprint, FLAG_HALF_MOVEMENT, FLAG_ROUGH};
use crate::effects::effect;
use crate::hero_stats::skill;
use crate::movement::is_native_terrain;

/// The terrain number of a river.
const RIVER: u8 = 9;

/// The numbers heroes give a unit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aura {
    /// Percent added to the attack and to the defense.
    pub attack: i32,
    pub defense: i32,
    pub speed: i32,
    /// Movement points, 100 for a plain step.
    pub movement: i32,
    pub luck: i32,
    pub morale: i32,
    /// Magic resistance, percent; only artifacts give it to others.
    pub resistance: i32,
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
            resistance: 0,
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
            resistance: self.resistance.max(other.resistance),
        }
    }

    fn plus(self, other: Aura) -> Aura {
        Aura {
            attack: self.attack + other.attack,
            defense: self.defense + other.defense,
            speed: self.speed + other.speed,
            movement: self.movement + other.movement,
            luck: self.luck + other.luck,
            morale: self.morale + other.morale,
            resistance: self.resistance + other.resistance,
        }
    }

    /// Count one artifact in.
    fn add(&mut self, does: Does) {
        match does {
            Does::CreatureAttack(n) => self.attack += n,
            Does::Defense(n, _) => self.defense += n,
            Does::Speed(n) => self.speed += n,
            Does::CombatMovement(n) => self.movement += n,
            Does::Luck(n) => self.luck += n,
            Does::Morale(n) => self.morale += n,
            Does::MagicResistance(n) => self.resistance += n,
            _ => {}
        }
    }
}

/// What the heroes of both sides do to a unit, as long as they stand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Influence {
    pub aura: Aura,
    /// Abilities of [`crate::abilities`] it has from artifacts.
    pub abilities: Vec<u8>,
    /// Spells that last while the artifact is there; they are among the unit's effects.
    pub effects: Vec<u8>,
    /// Spells that don't work on it.
    pub immunities: Vec<u8>,
}

/// Whether an artifact of a hero works on a unit that isn't the hero itself (`1cfb60`).
fn reaches(whom: Whom, same_side: bool, unit_is_hero: bool) -> bool {
    match whom {
        Whom::Wearer => false,
        Whom::EnemyCreatures => !same_side && !unit_is_hero,
        Whom::EnemyHeroes => !same_side && unit_is_hero,
        Whom::Creatures => same_side && !unit_is_hero,
        Whom::Heroes => same_side && unit_is_hero,
        Whom::Everybody => true,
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
    /// artifacts (`331b30`). Horses that pathfinders have lent help both.
    pub fn is_native(&self, terrain: u8) -> bool {
        self.has_effect(effect::TERRAIN_WALK)
            || self.body.at_home_on.contains(&terrain)
            || match &self.kind {
                UnitKind::Creature { stats, .. } => is_native_terrain(stats.alignment, terrain),
                UnitKind::Hero { hero, .. } => {
                    worn_effects(hero).iter().any(|&(_, does)| does == Does::EasyTerrain(terrain))
                }
            }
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
    /// The numbers that heroes give this unit.
    pub fn aura(&self, id: UnitId) -> Aura {
        self.unit(id).map_or(Aura::default(), |u| u.body.influence.aura)
    }

    /// Work out what heroes do to `target` now (`1d0290`, `1f0ea0`).
    fn influence_on(&self, target: &BattleUnit) -> Influence {
        // Battles at sea aren't in the state yet (#197).
        let at_sea = false;
        let is_hero = matches!(target.kind, UnitKind::Hero { .. });
        let mut result = Influence::default();
        let (mut skills, mut artifacts) = (Aura::default(), Aura::default());
        let heroes = self.units().iter().filter(|u| u.alive()).filter_map(|u| match &u.kind {
            UnitKind::Hero { hero, .. } => Some((u, hero)),
            UnitKind::Creature { .. } => None,
        });
        // A hero's own luck and morale are what those of the others have to beat.
        let mut own = Aura::default();
        for (unit, hero) in heroes {
            let same_side = unit.controller() == target.controller();
            // Artifacts ask for a friend: nobody helps the berserk and the hypnotized.
            let friend = unit.has_friend(target);
            let itself = unit.id == target.id;
            if same_side && !is_hero {
                skills = skills.best(Aura::of_hero(hero, at_sea));
            }
            let mut numbers = Aura::default();
            for (whom, does) in worn_effects(hero) {
                let works = if itself {
                    matches!(whom, Whom::Wearer | Whom::Everybody)
                } else {
                    reaches(whom, friend, is_hero)
                };
                if !works {
                    continue;
                }
                match does {
                    // Its abilities are among the hero's own (`hero_stats`).
                    Does::Ability(ability) if !itself => result.abilities.push(ability),
                    Does::Effect(id) => result.effects.push(id),
                    Does::Immunity(spells) => result.immunities.extend_from_slice(spells),
                    _ if !itself => numbers.add(does),
                    Does::Luck(_) | Does::Morale(_) => own.add(does),
                    _ => {} // the hero's other numbers are in `hero_stats`
                }
            }
            artifacts = artifacts.best(numbers);
        }
        if is_hero {
            artifacts.luck = if artifacts.luck > 0 { own.luck.max(artifacts.luck) } else { own.luck };
            artifacts.morale = if artifacts.morale > 0 { own.morale.max(artifacts.morale) } else { own.morale };
        }
        result.aura = skills.plus(artifacts);
        for list in [&mut result.abilities, &mut result.effects, &mut result.immunities] {
            list.sort_unstable();
            list.dedup();
        }
        result
    }

    /// Put the influence of heroes on everybody anew: a hero fell or changed sides, or the
    /// battle begins.
    pub(super) fn refresh_influence(&mut self) -> Result<(), String> {
        let living: Vec<UnitId> = self.units().iter().filter(|u| u.alive()).map(|u| u.id).collect();
        for id in living {
            let unit = self.unit(id).ok_or("unknown battle unit")?;
            let influence = self.influence_on(unit);
            if influence == unit.body.influence {
                continue;
            }
            let before = self.speed(id);
            let old = std::mem::replace(&mut self.unit_mut(id)?.body.influence, influence);
            self.change_lasting_effects(id, &old.effects)?;
            self.unit_mut(id)?.update_abilities();
            self.speed_changed(id, before)?;
        }
        Ok(())
    }

    /// Everything a fallen hero gave is gone, so the rest of the round goes by new speeds.
    pub(super) fn hero_fell(&mut self, id: UnitId) -> Result<(), String> {
        match self.unit(id).map(|u| &u.kind) {
            Some(UnitKind::Hero { .. }) => self.refresh_influence(),
            _ => Ok(()),
        }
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

    /// Luck a unit brought from the map, from auras and effects, -10..10 (`1efb00`).
    pub fn luck(&self, id: UnitId) -> i32 {
        let Some(unit) = self.unit(id) else { return 0 };
        super::unit_effects::luck_with_effects(unit.body.luck + self.aura(id).luck, &unit.effect_ids())
    }
}
