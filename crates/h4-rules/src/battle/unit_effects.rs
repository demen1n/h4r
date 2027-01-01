//! Effects on the units of a battle: spells, poison, stun... (`decomp/after_hit.md`).
//!
//! In the exe a unit has one place for every effect number with "is it on", the turns left
//! and a strength; here it is a list of those that are on ([`Body::effects`]). This module
//! puts them on and takes them off by the game's rules (who cancels whom, how long it
//! lasts), asks whether an effect may touch a unit at all, and gives the numbers that
//! effects change: speed, attack, defense, damage, luck.
//!
//! The rules look up what an effect is in the battle's spell table
//! ([`BattleState::spells`]); without a table nothing takes effect.
//!
//! [`Body::effects`]: super::state::Body

use h4_state::army::Hero;
use serde::{Deserialize, Serialize};

use super::area_spells::half;
use super::influence::Influence;
use super::initiative::defending_defense;
use super::state::{BattleState, BattleUnit, CombatEvent, UnitId, UnitKind};
use super::wounds::{self, rescale};
use crate::artifact_effects::{worn_effects, Does, Whom};
use crate::damage::ability;
use crate::effects::{effect, flag, Effectiveness, ImmunityFilters, ResistanceGate};
use crate::hero_stats::skill;
use crate::{abilities, creatures};

/// One effect on a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitEffect {
    /// Number in the spell enum ([`crate::spells::KEYWORDS`]).
    pub id: u8,
    /// Turns of the unit until it wears off; 0 lasts until the end of the battle.
    pub turns: u8,
    /// What it means depends on the effect: damage a turn for poison, for many nothing.
    pub strength: i32,
    /// It comes from an artifact ([`super::influence::Influence`]): nothing takes it off
    /// while the hero who wears it stands. The same spell may be on the unit besides.
    pub lasting: bool,
}

/// Effects that give an ability while they are on (`1ed870`).
const ABILITIES_BY_EFFECT: [(u8, u8); 16] = [
    (effect::PROTECTION_FROM_CHAOS, abilities::CHAOS_PROTECTION),
    (effect::COLD_RESISTANCE, abilities::COLD_RESISTANCE),
    (effect::PROTECTION_FROM_DEATH, abilities::DEATH_PROTECTION),
    (effect::FIRE_RESISTANCE, abilities::FIRE_RESISTANCE),
    (effect::FIRST_STRIKE, abilities::FIRST_STRIKE),
    (effect::SNAKE_STRIKE, abilities::FIRST_STRIKE),
    (effect::FREEZE, abilities::FREEZE),
    (effect::PROTECTION_FROM_LIFE, abilities::LIFE_PROTECTION),
    // the game's precision: no penalty for distance and obstacles
    (effect::PRECISION, abilities::LONG_RANGE),
    (effect::PRECISION, abilities::SIEGE_MACHINE),
    (effect::ANTI_MAGIC, abilities::MAGIC_IMMUNITY),
    (effect::MAGIC_MIRROR, abilities::MAGIC_MIRROR),
    (effect::ILLUSIONARY_ALLY, abilities::MECHANICAL),
    (effect::CLONE, abilities::MECHANICAL),
    (effect::ANIMATE_DEAD, abilities::UNDEAD),
    (effect::DEATH_CALL, abilities::UNDEAD),
];

/// With one of these a unit loses its turn (`1eed50`).
const CANNOT_ACT: [u8; 6] =
    [effect::BLIND, effect::STUN, effect::TERROR, effect::CONFUSION, effect::SUMMON_STINKBUG, effect::FROZEN];

/// Raised and conjured creatures die when the effect that brought them ends (`1f1f80`).
const LIFE_BY_MAGIC: [u8; 7] = [
    effect::ANIMATE_DEAD,
    effect::CLONE,
    effect::DEATH_CALL,
    effect::ILLUSIONARY_ALLY,
    effect::RAISE_GHOST,
    effect::RAISE_SKELETONS,
    effect::RAISE_VAMPIRES,
];

/// Magic resistance by mastery of the skill, without the skill first (VA `0x989264`).
const RESISTANCE_BY_SKILL: [i32; 6] = [0, 30, 50, 70, 80, 100];

/// The spells whose creatures any dispelling destroys.
pub(super) fn makes_undead_or_phantom(id: u8) -> bool {
    matches!(id, effect::ANIMATE_DEAD | effect::DEATH_CALL | effect::CLONE | effect::ILLUSIONARY_ALLY)
}

/// How many turns an effect lasts (`1efdd0`); most last until the battle ends.
fn duration(id: u8) -> u8 {
    match id {
        effect::BLIND | effect::COWARDICE | effect::HYPNOTIZE => 3,
        effect::QUICKNESS | effect::TERROR | effect::FROZEN => 2,
        effect::CONFUSION | effect::STUN | effect::SUMMON_STINKBUG | effect::SHORT_HYPNOTISM | effect::SONG_OF_PEACE => 1,
        effect::SANCTUARY => 6,
        _ => 0,
    }
}

/// Whether an effect works on the dead and isn't lost with the unit's life (`1f4f70`).
pub(super) fn stays_on_dead(id: u8) -> bool {
    matches!(id, effect::SACRED_GROUND | effect::GUARDIAN_ANGEL)
}

/// Effects that a new one takes off first (`1efdd0`).
fn cancels(id: u8) -> &'static [u8] {
    match id {
        effect::BERSERK => &[effect::SONG_OF_PEACE],
        effect::SONG_OF_PEACE => &[effect::BERSERK],
        effect::BLESS => &[effect::CURSE],
        effect::CURSE => &[effect::BLESS],
        effect::DESPAIR | effect::SORROW => &[effect::SPIRITUAL_FERVOR],
        effect::SPIRITUAL_FERVOR | MIRTH => &[effect::SORROW],
        effect::FORTUNE => &[effect::MISFORTUNE],
        effect::MISFORTUNE => &[effect::FORTUNE],
        effect::HASTE | effect::NATURE_HASTE => &[effect::SLOW, effect::ORDER_SLOW],
        effect::SLOW | effect::ORDER_SLOW => &[effect::HASTE, effect::NATURE_HASTE],
        _ => &[],
    }
}

/// The spell `morale`.
const MIRTH: u8 = 0x67;

/// Spells that leave nothing on a unit, so they aren't in [`effect`].
pub(super) mod spell {
    pub const BIND_WOUND: u8 = 0x08;
    pub const DISPLACEMENT: u8 = 0x1c;
    pub const EXORCISM: u8 = 0x23;
    pub const HAND_OF_DEATH: u8 = 0x36;
    pub const HEAL: u8 = 0x38;
    pub const HOLY_WORD: u8 = 0x3d;
    pub const QUICKSAND: u8 = 0x7b;
    pub const TELEPORT: u8 = 0xb2;
}

/// What healing takes off besides wounds (`21c1d0`).
pub(super) const HEALED_AWAY: [u8; 3] = [effect::POISON, effect::STUN, effect::PLAGUE];

/// Alignments, numbered like [`crate::creatures::TOWN_TYPES`].
const LIFE: usize = 0;
const DEATH: usize = 2;
const NATURE: usize = 4;

/// Resistance to magic that a unit has by itself, percent (`+0xac`).
fn own_resistance(unit: &BattleUnit) -> i32 {
    match &unit.kind {
        UnitKind::Creature { .. } if unit.own_abilities().contains(&ability::MAGIC_IMMUNITY) => 100,
        UnitKind::Creature { creature, .. } => creature_resistance(*creature),
        UnitKind::Hero { hero, .. } => hero_resistance(hero, unit.body.dampening),
    }
}

/// How much magic a kind of creature resists, percent (`23e230`).
pub(crate) fn creature_resistance(creature: usize) -> i32 {
    match creatures::KEYWORDS.get(creature) {
        _ if crate::abilities::of_creature(creature).contains(&ability::MAGIC_IMMUNITY) => 100,
        Some(&("dwarf" | "earth elemental" | "goblin knight" | "mega dragon")) => 50,
        Some(&"gold golem") => 75,
        _ => 0,
    }
}

/// How much magic a hero resists, percent (`3337e0`): each artifact stops its share of what the
/// skill lets through, the towns' magic dampeners theirs of the rest.
pub(crate) fn hero_resistance(hero: &Hero, dampening: i32) -> i32 {
    let row = hero.skills.get(&skill::RESISTANCE).map_or(0, |&mastery| usize::from(mastery) + 1);
    let skill = RESISTANCE_BY_SKILL.get(row).copied().unwrap_or(0);
    let artifacts = worn_effects(hero).into_iter().fold(0, |stopped, (whom, does)| match (whom, does) {
        (Whom::Wearer | Whom::Everybody, Does::MagicResistance(n)) => stopped + (100 - stopped) * n / 100,
        _ => stopped,
    });
    let own = skill + artifacts * (100 - skill) / 100;
    own + (100 - own) * dampening / 100
}

/// Both make a unit obey the other side.
pub(super) fn is_hypnotism(id: u8) -> bool {
    matches!(id, effect::HYPNOTIZE | effect::SHORT_HYPNOTISM)
}

impl BattleUnit {
    pub fn effect(&self, id: u8) -> Option<&UnitEffect> {
        self.body.effects.iter().find(|e| e.id == id)
    }

    pub fn has_effect(&self, id: u8) -> bool {
        self.effect(id).is_some()
    }

    pub fn effect_ids(&self) -> Vec<u8> {
        self.body.effects.iter().map(|e| e.id).collect()
    }

    fn has_ability(&self, id: u8) -> bool {
        self.abilities().contains(&id)
    }

    /// Put the list of its abilities together again: its own, those from artifacts of
    /// heroes, those its effects give.
    pub(super) fn update_abilities(&mut self) {
        let mut all = self.own_abilities().to_vec();
        all.extend(&self.body.influence.abilities);
        if all.contains(&abilities::NO_RANGED_PENALTIES) {
            all.extend([abilities::LONG_RANGE, abilities::SIEGE_MACHINE]);
        }
        all.extend(ABILITIES_BY_EFFECT.iter().filter(|(effect, _)| self.has_effect(*effect)).map(|(_, ability)| ability));
        all.sort_unstable();
        all.dedup();
        self.body.abilities = all;
    }

    /// Alive, and nothing takes its turn away.
    pub fn can_act(&self) -> bool {
        self.alive() && self.held_by().is_none()
    }

    /// Curses and damaging spells come back at whoever cast them.
    pub fn has_magic_mirror(&self) -> bool {
        self.has_ability(abilities::MAGIC_MIRROR) || self.has_effect(effect::MAGIC_MIRROR)
    }

    /// The effect that keeps it from acting; of several the one the game shows (VA
    /// `0xa58d48`; it shows nothing for a frozen unit).
    fn held_by(&self) -> Option<u8> {
        CANNOT_ACT.into_iter().find(|&id| self.has_effect(id))
    }

    /// Resistance to an effect of this school, percent. `None` asks for the resistance to
    /// magic in general, without the wards against a school.
    pub fn resistance(&self, school: Option<u8>) -> i32 {
        if self.has_ability(abilities::SPELL_VULNERABILITY) {
            return 0;
        }
        let own = resistance(own_resistance(self), school, self.abilities(), &self.effect_ids());
        // `1f1ee0`: the artifacts of others stop their share of the rest
        100 - (100 - own) * (100 - self.body.influence.aura.resistance.clamp(0, 100)) / 100
    }

    /// How much of a stone gaze gets through, percent: weak creatures suffer the most
    /// (`23ded0`, VA `0x984600`; heroes `331b90`).
    pub fn stone_gaze_power(&self) -> i32 {
        match &self.kind {
            UnitKind::Creature { stats, .. } => match stats.level {
                1 => 250,
                2 => 100,
                3 => 50,
                4 => 20,
                _ => 0,
            },
            UnitKind::Hero { hero, .. } => 500 / (i32::try_from(hero.level).unwrap_or(i32::MAX - 10) + 10),
        }
    }
}

/// Speed with effects (`1ed620`). The bonus of a battle at sea isn't here (#197).
pub fn speed_with_effects(speed: i32, effects: &[u8]) -> i32 {
    let any = |ids: &[u8]| ids.iter().any(|id| effects.contains(id));
    let mut speed = speed;
    if any(&[effect::SPEED]) {
        speed += 3;
    }
    if any(&[effect::HASTE, effect::NATURE_HASTE]) {
        speed += 3;
    }
    if any(&[effect::AGING]) {
        speed >>= 1;
    }
    if any(&[effect::SLOW, effect::ORDER_SLOW, effect::BIND_FLYER]) {
        speed >>= 1;
    }
    speed
}

/// Luck with effects, -10..10 (`1efb00`).
pub fn luck_with_effects(luck: i32, effects: &[u8]) -> i32 {
    if effects.contains(&effect::FORTUNE) {
        10
    } else if effects.contains(&effect::MISFORTUNE) {
        -10
    } else {
        (luck + if effects.contains(&effect::LUCK) { 5 } else { 0 }).clamp(-10, 10)
    }
}

/// Resistance in percent (`c8c0`) of a unit that has `own` by itself.
pub fn resistance(own: i32, school: Option<u8>, abilities: &[u8], effects: &[u8]) -> i32 {
    if abilities.contains(&ability::SPELL_VULNERABILITY) {
        return 0;
    }
    let mut passes = 100 - own;
    // Every ward halves what is left; an odd remainder is rounded up.
    let mut ward = |on: bool| {
        if on {
            passes -= passes >> 1;
        }
    };
    ward(effects.contains(&effect::MAGIC_RESISTANCE));
    ward(match school {
        Some(0) => abilities.contains(&crate::abilities::LIFE_PROTECTION),
        Some(1) => effects.contains(&effect::PROTECTION_FROM_ORDER),
        Some(2) => abilities.contains(&crate::abilities::DEATH_PROTECTION),
        Some(3) => abilities.contains(&crate::abilities::CHAOS_PROTECTION),
        Some(4) => effects.contains(&effect::PROTECTION_FROM_NATURE),
        _ => false,
    });
    100 - passes.max(0)
}

/// What changes a unit's attack and defense besides effects.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Surroundings {
    /// Percents from the heroes of its side ([`super::influence::Aura`]).
    pub attack: i32,
    pub defense: i32,
    pub footing: super::influence::Footing,
    /// It stands in a tower of a castle: twice the attack and the defense.
    pub in_tower: bool,
    /// It has the ability `sea_bonus` and the battle is at sea.
    pub at_sea: bool,
}

/// A unit's attack in battle (`1edd20`): `attack` is its own. The factors go in the exe's
/// order and each result is rounded to `f32`, as it stores them. `ranged`: for a shot.
pub fn attack_with_effects(attack: f32, ranged: bool, around: &Surroundings, effects: &[u8]) -> f32 {
    let aura = (f64::from(around.attack) * PERCENT + 1.0) as f32;
    let mut attack = attack * aura;
    if around.in_tower {
        attack += attack;
    }
    if effects.contains(if ranged { &effect::PRECISION } else { &effect::BLOODLUST }) {
        attack *= 1.25;
    }
    if around.footing.mired && !ranged {
        attack *= 0.75;
    }
    if around.at_sea {
        attack *= 1.5;
    }
    let factors = [
        (effect::PRAYER, 1.25),
        (effect::BINDING, 0.5),
        (effect::AGING, 0.75),
        (effect::WEAKNESS, 0.75),
        (effect::EVIL_HOUR, 0.8),
        (effect::CHOKING_GAS, 0.85),
    ];
    multiply(attack, &factors, effects)
}

/// One percent as the exe multiplies by it: the `f32` 0.01, in the FPU's wider numbers.
const PERCENT: f64 = 0.01f32 as f64;

/// `value` and `percent` more.
fn raise(value: f32, percent: i32) -> f32 {
    (f64::from(100 + percent) * f64::from(value) * PERCENT) as f32
}

/// A unit's defense in battle (`1f1a80`): `defense` is its own, `defending`: it took the
/// defensive stance.
pub fn defense_with_effects(
    defense: f32,
    ranged: bool,
    defending: bool,
    around: &Surroundings,
    effects: &[u8],
) -> f32 {
    let defense = if around.in_tower { defense + defense } else { defense };
    let blurred = ranged && effects.contains(&effect::BLUR);
    let defense = if blurred { defense * 1.5 } else { defense };
    let defense = raise(defense, around.defense);
    let defense =
        if defending { defending_defense(defense, effects.contains(&effect::DIVINE_PROTECTION)) } else { defense };
    let defense = if around.at_sea { defense * 1.5 } else { defense };
    let mut defense = multiply(defense, &[(effect::HOLY_ARMOR, 1.25), (effect::STONESKIN, 1.25)], effects);
    if around.footing.cover {
        defense = raise(defense, 25);
    }
    if around.footing.mired {
        defense *= 0.8;
    }
    let factors = [
        (effect::ACID, 0.8),
        (effect::AGING, 0.8),
        (effect::EVIL_HOUR, 0.8),
        (effect::RAY_OF_SUFFERING, 0.8),
        (effect::CHOKING_GAS, 0.85),
    ];
    multiply(defense, &factors, effects)
}

fn multiply(value: f32, factors: &[(u8, f32)], effects: &[u8]) -> f32 {
    factors.iter().filter(|(id, _)| effects.contains(id)).fold(value, |v, (_, factor)| v * factor)
}

/// The damage range with effects (`1edcc0`, `1edb70`, `1edbd0`): a blessed unit always does
/// its highest damage, a cursed one its lowest.
pub fn damage_with_effects(low: i32, high: i32, effects: &[u8]) -> (i32, i32) {
    let has = |id: u8| effects.contains(&id);
    let grown = |damage: i32, highest: bool| {
        let mut damage = if has(effect::DRAGON_STRENGTH) { damage * 2 } else { damage };
        for id in [effect::STRENGTH, effect::GIANT_STRENGTH] {
            if has(id) {
                // A quarter more; the highest damage rounds it up, the lowest down.
                damage += (damage + if highest { 3 } else { 0 }) / 4;
            }
        }
        damage
    };
    let (lowest, highest) = (grown(low, false), grown(high, true));
    (
        if has(effect::BLESS) { highest } else { lowest },
        if has(effect::CURSE) { lowest } else { highest },
    )
}

/// Damage of a spell or an effect after the target's resistance, rounded up; in the evil
/// hour a quarter more (`ce00`, without a caster's abilities).
pub fn damage_through_resistance(target: &BattleUnit, school: Option<u8>, damage: i32) -> i32 {
    damage_through(target, target.resistance(school), damage)
}

/// The same with the resistance already worked out.
pub(super) fn damage_through(target: &BattleUnit, resistance: i32, damage: i32) -> i32 {
    if resistance > 99 {
        return 0;
    }
    let passed = ((100 - resistance) * damage + 99) / 100;
    if target.has_effect(effect::EVIL_HOUR) {
        passed + (passed >> 2)
    } else {
        passed
    }
}

impl BattleState {
    /// Whether `id` may be put on `target` (`1b30a0`): immunities, whom the spell works
    /// on, resistance, and whether it is there already. `caster` is `None` for effects
    /// that come from an ability by themselves.
    ///
    /// Not here: the conditions of spells that nothing in these rules casts yet.
    pub fn can_be_affected(&self, caster: Option<UnitId>, id: u8, target: UnitId) -> bool {
        let (Some(record), Some(unit)) = (self.spells().get(id).copied(), self.unit(target)) else { return false };
        let caster = caster.and_then(|c| self.unit(c));
        if !unit.alive() && (record.flags & flag::BODIES == 0 || unit.position.is_none()) {
            return false;
        }
        if self.is_undone_by_dispelling(id, unit) {
            return true;
        }
        if unit.body.influence.immunities.contains(&id) {
            return false;
        }
        // Nobody drinks its own life.
        if id == effect::LIFE_DRAIN && caster.is_some_and(|c| c.id == target) {
            return false;
        }
        let effects = unit.effect_ids();
        let immunities = ImmunityFilters {
            flags: record.flags,
            caster_abilities: caster.map(|c| c.abilities()),
            target_abilities: unit.abilities(),
            target_effects: &effects,
        };
        let same_side = caster.is_some_and(|c| c.controller() == unit.controller());
        let gate = ResistanceGate {
            immunities,
            hostile: caster.is_some_and(|c| c.has_enemy(unit)),
            same_side,
            resistance: unit.resistance(record.school),
        };
        // `1b3cf0`: the spell has to be meant for enemies, or for friends.
        let meant_for_it = caster.is_none_or(|c| {
            let (friend, enemy) = (c.has_friend(unit), c.has_enemy(unit));
            let peaceful = c.has_effect(effect::SONG_OF_PEACE)
                && record.flags & (flag::CURSE | flag::DAMAGE | flag::SUMMONING) != 0;
            // Who is neither (berserk, hypnotized) can be reached by both kinds.
            let wrong = (enemy && record.flags & flag::ENEMIES == 0) || (friend && record.flags & flag::FRIENDS == 0);
            !wrong && (friend || !peaceful)
        });
        // `1b5a80`: once is enough, unless this one is stronger.
        let is_new = match unit.effect(id) {
            Some(old) if !is_hypnotism(id) => {
                caster.is_some_and(|c| self.spell_power(c.id, id) > old.strength)
            }
            _ => true,
        };
        immunities.allows_general()
            && immunities.allows_target_kind()
            && gate.allows()
            && self.makes_sense(id, unit, immunities)
            && self.can_give_life(caster.map(|c| c.id), id, unit)
            && meant_for_it
            && is_new
            && self.has_loot(caster.map(|c| c.id), id, target)
    }

    /// Conditions of single spells (`1b4770`), only of those that are in use here.
    fn makes_sense(&self, id: u8, target: &BattleUnit, immunities: ImmunityFilters) -> bool {
        match id {
            effect::BLIND | effect::STONE_GAZE => immunities.allows_effect_98(),
            // With a single damage number there is nothing to bless or curse.
            effect::BLESS | effect::CURSE => match &target.kind {
                UnitKind::Creature { stats, .. } => stats.damage_low != stats.damage_high,
                UnitKind::Hero { stats, .. } => stats.damage_low != stats.damage_high,
            },
            effect::CANCELLATION => target.body.effects.iter().any(|e| !e.lasting && self.can_be_cancelled(e.id)),
            effect::DISPEL => {
                target.body.effects.iter().any(|e| !e.lasting && !self.spells().has(e.id, flag::CANNOT_BE_DISPELLED))
            }
            spell::EXORCISM => !self.curses_to_lift(target).is_empty(),
            effect::FORGETFULNESS | effect::PRECISION => target.has_ability(abilities::RANGED),
            effect::FEAR => ![abilities::PANIC, abilities::NO_RETALIATION].iter().any(|&a| target.has_ability(a)),
            spell::DISPLACEMENT => !target.has_effect(effect::BINDING),
            effect::FLIGHT => !target.has_ability(abilities::FLYING),
            effect::VAMPIRIC_TOUCH => !target.has_ability(abilities::VAMPIRE),
            effect::PROTECTION_FROM_CHAOS => !target.has_ability(abilities::CHAOS_PROTECTION),
            effect::PROTECTION_FROM_DEATH => !target.has_ability(abilities::DEATH_PROTECTION),
            effect::SPIRITUAL_FERVOR | MIRTH => ![effect::SPIRITUAL_FERVOR, MIRTH].iter().any(|&id| target.has_effect(id)),
            spell::BIND_WOUND => target.body.wounds > 0,
            spell::HEAL => target.body.wounds > 0 || HEALED_AWAY.iter().any(|&id| target.has_effect(id)),
            // Holy word is for the dead, a prayer and the evil hour for the servants of life.
            // Heroes needn't fear the word, whatever they serve.
            spell::HOLY_WORD => {
                matches!(target.kind, UnitKind::Creature { .. })
                    && (target.alignment() == DEATH || target.has_ability(abilities::UNDEAD))
            }
            effect::PRAYER | effect::EVIL_HOUR => target.alignment() == LIFE,
            effect::LIFE_DRAIN => [LIFE, NATURE].contains(&target.alignment()),
            effect::PLAGUE => target.alignment() != DEATH,
            effect::MANA_FLARE | effect::POWER_DRAIN | effect::SPELL_SHACKLE => target.body.spell_points > 0,
            effect::FROZEN => match &target.kind {
                UnitKind::Creature { creature, .. } => {
                    !matches!(creatures::KEYWORDS.get(*creature), Some(&("fire elemental" | "phoenix")))
                }
                UnitKind::Hero { .. } => true,
            },
            _ => true,
        }
    }

    /// The curses that exorcism takes off (`21c5b0`).
    pub(super) fn curses_to_lift(&self, target: &BattleUnit) -> Vec<u8> {
        let goes = |id| self.spells().has(id, flag::CURSE) && !self.spells().has(id, flag::CANNOT_BE_DISPELLED);
        target.body.effects.iter().filter(|e| !e.lasting && goes(e.id)).map(|e| e.id).collect()
    }

    /// Cancellation takes off blessings and summoning, unless they can't be dispelled.
    fn can_be_cancelled(&self, id: u8) -> bool {
        self.spells().has(id, flag::BLESSING | flag::SUMMONING) && !self.spells().has(id, flag::CANNOT_BE_DISPELLED)
    }

    /// How much of `id` cast by `caster` gets through to `target`, percent (`1f1de0`).
    pub fn effectiveness(&self, caster: UnitId, id: u8, target: UnitId) -> i32 {
        let (Some(from), Some(to), Some(record)) = (self.unit(caster), self.unit(target), self.spells().get(id)) else {
            return 0;
        };
        Effectiveness {
            eligible: self.can_be_affected(Some(caster), id, target),
            resisted: record.flags & flag::RESISTIBLE != 0,
            resisted_between_sides: record.flags & flag::RESISTIBLE_BETWEEN_SIDES != 0,
            same_side: from.controller() == to.controller(),
            bypass_resistance: from.has_ability(ability::IGNORE_MAGIC_RESISTANCE),
            generic_resistance_only: from.has_ability(ability::IGNORE_WARDS),
            effect_resistance: to.resistance(record.school),
            generic_resistance: to.resistance(None),
        }
        .percent()
    }

    /// Whether the spell gets past the target's resistance (`175c80`): the check of
    /// [`Self::can_be_affected`], then a die of purpose 1, which is rolled even if the
    /// spell can't be resisted.
    pub fn gets_through(&mut self, caster: UnitId, id: u8, target: UnitId) -> bool {
        if !self.can_be_affected(Some(caster), id, target) {
            return false;
        }
        let chance = self.effectiveness(caster, id, target);
        let die = self.roll(target.0, caster.0, 1);
        i64::from(die % 100) < i64::from(chance)
    }

    /// A creature's ability casts `id` (`365810`): it can be resisted, and a magic mirror
    /// sends it back with half the strength, which can be resisted as well. Returns who has the
    /// effect now.
    pub(super) fn cast_by_ability(&mut self, caster: UnitId, id: u8, target: UnitId) -> Result<Vec<UnitId>, String> {
        let mirror = self.unit(target).is_some_and(|u| u.has_magic_mirror());
        if !self.gets_through(caster, id, target) {
            return Ok(Vec::new());
        }
        let strength = self.spells().creature_power(id);
        self.add_effect(target, id, strength)?;
        let mut affected = vec![target];
        if mirror && self.can_be_affected(None, id, caster) && self.gets_through(target, id, caster) {
            self.add_effect(caster, id, half(strength))?;
            affected.push(caster);
        }
        Ok(affected)
    }

    /// Put an effect on a unit (`1efdd0`), without asking whether it may be there.
    /// Effects against each other cancel; the same effect again starts anew.
    pub fn add_effect(&mut self, unit: UnitId, id: u8, strength: i32) -> Result<(), String> {
        if !self.unit(unit).ok_or("unknown battle unit")?.alive() && !stays_on_dead(id) {
            return Err("a dead unit can't have effects".into());
        }
        // These three only take others away and leave nothing of their own, except that
        // anti-magic stays.
        if matches!(id, effect::CANCELLATION | effect::DISPEL | effect::ANTI_MAGIC) {
            for old in self.unit(unit).map_or(Vec::new(), |u| u.effect_ids()) {
                let goes = match id {
                    effect::CANCELLATION => self.can_be_cancelled(old),
                    _ => !self.spells().has(old, flag::CANNOT_BE_DISPELLED),
                };
                if goes {
                    self.remove_effect(unit, old)?;
                }
            }
            // It may have lived by magic.
            if id != effect::ANTI_MAGIC || !self.unit(unit).is_some_and(|u| u.alive()) {
                return Ok(());
            }
        }
        let obeyed = self.unit(unit).ok_or("unknown battle unit")?.controller();
        if is_hypnotism(id) && obeyed != self.unit(unit).map_or(obeyed, |u| u.side) {
            // A second hypnotist only brings it back to its own side.
            self.remove_effect(unit, effect::HYPNOTIZE)?;
            return self.remove_effect(unit, effect::SHORT_HYPNOTISM);
        }
        if is_hypnotism(id) {
            self.abandon_wards(unit)?;
        }
        for &other in cancels(id) {
            self.remove_effect(unit, other)?;
        }
        // A second drain adds to what is left of the first.
        let strength = match self.unit(unit).and_then(|u| u.effect(id)) {
            Some(old) if id == effect::LIFE_DRAIN => strength.saturating_add(old.strength),
            _ => strength,
        };
        let mut turns = duration(id);
        // An angel can guard no more creatures than there are.
        let strength = match self.unit(unit) {
            Some(target) if id == effect::GUARDIAN_ANGEL => strength.min(target.body.count),
            _ => strength,
        };
        // The turn it is on now doesn't count.
        if turns > 0 && self.turns().active == Some(unit) {
            turns += 1;
        }
        let before = self.speed_now(unit);
        let target = self.unit_mut(unit)?;
        let effects = &mut target.body.effects;
        let new = UnitEffect { id, turns, strength, lasting: false };
        match effects.iter_mut().find(|e| e.id == id && !e.lasting) {
            Some(old) => *old = new,
            None => effects.push(new),
        }
        target.update_abilities();
        self.log(CombatEvent::EffectAdded { unit, effect: id, strength, turns });
        self.control_changed(unit, obeyed)?;
        if id == effect::BERSERK {
            // It has no friends now, or has them again, and that is whom artifacts help.
            self.refresh_influence()?;
        }
        self.speed_changed(unit, before)
    }

    /// Take an effect off (`1f1f80`). Nothing happens if it isn't there or comes from an
    /// artifact.
    pub fn remove_effect(&mut self, unit: UnitId, id: u8) -> Result<(), String> {
        self.take_effect_off(unit, id, false)
    }

    /// The effects from artifacts have changed: `old` were there, now it is what the unit's
    /// influence says.
    pub(super) fn change_lasting_effects(&mut self, unit: UnitId, old: &[u8]) -> Result<(), String> {
        let new = self.unit(unit).ok_or("unknown battle unit")?.body.influence.effects.clone();
        for &id in old.iter().filter(|id| !new.contains(id)) {
            self.take_effect_off(unit, id, true)?;
        }
        for &id in new.iter().filter(|id| !old.contains(id)) {
            let target = self.unit_mut(unit)?;
            let hit_points = target.hit_points();
            target.body.effects.push(UnitEffect { id, turns: 0, strength: 0, lasting: true });
            target.body.wounds = rescale(target.body.wounds, hit_points, target.hit_points());
            self.log(CombatEvent::EffectAdded { unit, effect: id, strength: 0, turns: 0 });
        }
        Ok(())
    }

    fn take_effect_off(&mut self, unit: UnitId, id: u8, lasting: bool) -> Result<(), String> {
        let before = self.speed_now(unit);
        let obeyed = self.unit(unit).ok_or("unknown battle unit")?.controller();
        let target = self.unit_mut(unit)?;
        let hit_points = target.hit_points();
        let Some(index) = target.body.effects.iter().position(|e| e.id == id && e.lasting == lasting) else { return Ok(()) };
        target.body.effects.remove(index);
        target.update_abilities();
        target.body.wounds = rescale(target.body.wounds, hit_points, target.hit_points());
        let left = target.total_hits().ok_or("stack hit points overflow")?;
        target.body.pending_damage = target.body.pending_damage.min(left);
        if id == effect::MARTYR {
            target.body.martyr = None;
        }
        self.log(CombatEvent::EffectRemoved { unit, effect: id });
        if id == effect::SANCTUARY {
            self.sanctuary_has_ended(unit, obeyed);
        }
        if is_hypnotism(id) {
            self.abandon_wards(unit)?;
        }
        if LIFE_BY_MAGIC.contains(&id) {
            // Nothing else kept it in the world.
            let count = self.unit(unit).map_or(0, |u| u.body.count);
            self.kill(unit, count)?;
            return Ok(());
        }
        self.control_changed(unit, obeyed)?;
        if id == effect::BERSERK {
            // It has no friends now, or has them again, and that is whom artifacts help.
            self.refresh_influence()?;
        }
        self.speed_changed(unit, before)
    }

    /// What the shields of a unit take of the damage that falls on it now (`1eee40`):
    /// celestial armor first, then life drain, each until it is used up. Returns the rest.
    pub(super) fn absorb(&mut self, unit: UnitId, mut damage: i32) -> Result<i32, String> {
        for id in [effect::CELESTIAL_ARMOR, effect::LIFE_DRAIN] {
            let body = &mut self.unit_mut(unit)?.body;
            let Some(shield) = body.effects.iter_mut().find(|e| e.id == id) else { continue };
            let taken = damage.min(shield.strength);
            if taken == 0 {
                continue;
            }
            shield.strength -= taken;
            damage -= taken;
            let used_up = shield.strength == 0;
            self.log(CombatEvent::Absorbed { unit, effect: id, damage: taken });
            if used_up {
                self.remove_effect(unit, id)?;
            }
        }
        Ok(damage)
    }

    fn speed_now(&self, unit: UnitId) -> i32 {
        self.speed(unit)
    }

    /// The order of turns looks at the speed as it is now, also in the middle of a round.
    pub(super) fn speed_changed(&mut self, unit: UnitId, before: i32) -> Result<(), String> {
        let speed = self.speed_now(unit);
        let in_round = self.turns().initiative.as_ref().is_some_and(|r| r.entries.iter().any(|e| e.unit == unit));
        if speed != before && in_round {
            self.set_turn_speed(unit, speed)?;
        }
        Ok(())
    }

    /// A unit's turn is over: one turn less for what lasts a number of turns (`1f22e0`).
    pub(super) fn count_down_effects(&mut self, unit: UnitId) -> Result<(), String> {
        let mut over = Vec::new();
        for effect in &mut self.unit_mut(unit)?.body.effects {
            if effect.turns > 0 {
                effect.turns -= 1;
                if effect.turns == 0 {
                    over.push(effect.id);
                }
            }
        }
        over.into_iter().try_for_each(|id| self.remove_effect(unit, id))
    }

    /// A dead unit has no effects, holds nobody and nobody has to hold it.
    pub(super) fn clear_effects(&mut self, unit: UnitId) -> Result<(), String> {
        self.release_held(unit)?;
        let obeyed = self.unit(unit).ok_or("unknown battle unit")?.controller();
        let dead = self.unit_mut(unit)?;
        let had_sanctuary = dead.has_effect(effect::SANCTUARY);
        // Nothing brings a phantom back, no angel either.
        let is_phantom = dead.has_effect(effect::CLONE);
        dead.body.effects.retain(|e| stays_on_dead(e.id) && !(is_phantom && e.id == effect::GUARDIAN_ANGEL));
        dead.body.martyr = None;
        dead.body.influence = Influence::default();
        dead.body.pending_poison = 0;
        dead.update_abilities();
        self.control_changed(unit, obeyed)?;
        let holders: Vec<UnitId> = self.units().iter().filter(|u| u.body.holds == Some(unit)).map(|u| u.id).collect();
        for holder in holders {
            self.unit_mut(holder)?.body.holds = None;
        }
        self.abandon_wards(unit)?;
        if had_sanctuary {
            self.sanctuary_has_ended(unit, obeyed);
        }
        Ok(())
    }

    /// Whom `martyr` suffered for has to suffer for itself: the martyr died or changed sides
    /// (`1f57d0`), and it doesn't matter to which.
    fn abandon_wards(&mut self, martyr: UnitId) -> Result<(), String> {
        let wards: Vec<UnitId> = self.units().iter().filter(|u| u.body.martyr == Some(martyr)).map(|u| u.id).collect();
        wards.into_iter().try_for_each(|ward| self.remove_effect(ward, effect::MARTYR))
    }

    /// `holder` grabs `target` and lets go of whom it held (`1f4610`). The target can't
    /// walk until the holder moves away, dies or grabs somebody else.
    pub(super) fn hold(&mut self, holder: UnitId, target: UnitId) -> Result<(), String> {
        if self.unit(holder).and_then(|u| u.body.holds) == Some(target) {
            return Ok(());
        }
        self.release_held(holder)?;
        if !self.unit(target).is_some_and(|u| u.has_effect(effect::BINDING)) {
            self.add_effect(target, effect::BINDING, 0)?;
        }
        self.unit_mut(holder)?.body.holds = Some(target);
        Ok(())
    }

    /// `holder` lets go (`1f4550`): it walks, or it is dead.
    pub(super) fn release_held(&mut self, holder: UnitId) -> Result<(), String> {
        let Some(held) = self.unit_mut(holder)?.body.holds.take() else { return Ok(()) };
        if self.units().iter().any(|u| u.body.holds == Some(held)) {
            return Ok(());
        }
        self.remove_effect(held, effect::BINDING)
    }

    /// Poison of a hit that isn't applied yet (`1fa9e0`).
    pub(super) fn add_poison(&mut self, unit: UnitId, amount: i32) -> Result<(), String> {
        self.unit_mut(unit)?.body.pending_poison += amount;
        Ok(())
    }

    /// The poison of the hits becomes an effect together with their damage (`1eee40`). It
    /// doesn't pile up on what is there: the stronger one counts.
    pub(super) fn apply_poison(&mut self, unit: UnitId) -> Result<(), String> {
        let target = self.unit_mut(unit)?;
        let old = target.effect(effect::POISON).map_or(0, |e| e.strength);
        let poison = std::mem::take(&mut target.body.pending_poison);
        if poison > old && target.alive() {
            self.add_effect(unit, effect::POISON, poison)?;
        }
        Ok(())
    }

    /// A troll's wounds close by themselves, and so do those of whom the spell was cast on: once
    /// a round (`167810`). Nobody comes back to life by it.
    fn regenerate(&mut self, unit: UnitId) -> Result<(), String> {
        let target = self.unit(unit).ok_or("unknown battle unit")?;
        let by_spell = target.effect(effect::REGENERATION).map(|e| e.strength);
        let amount = match &target.kind {
            _ if !target.has_ability(abilities::REGENERATION) => by_spell,
            UnitKind::Creature { .. } => Some(50),
            UnitKind::Hero { hero, .. } => Some(20 + 2 * i32::try_from(hero.level).unwrap_or(1000)),
        };
        let Some(amount) = amount.filter(|_| !target.body.regenerated && target.body.wounds > 0) else { return Ok(()) };
        self.unit_mut(unit)?.body.regenerated = true;
        self.heal(unit, amount, false)?;
        Ok(())
    }

    /// What happens to a unit before it may act (`167d10`): its wounds close if it can do
    /// that, poison and plague hurt it, each once a round; then a unit that can't act loses its turn. Returns whether it can go
    /// on; if not, its turn is over.
    pub fn start_turn(&mut self) -> Result<bool, String> {
        let unit = self.turns().active.ok_or("there is no active turn")?;
        self.regenerate(unit)?;
        for id in [effect::POISON, effect::PLAGUE] {
            let body = &mut self.unit_mut(unit)?.body;
            let done = if id == effect::POISON { &mut body.poison_done } else { &mut body.plague_done };
            let Some(strength) = body.effects.iter().find(|e| e.id == id).map(|e| e.strength) else { continue };
            if std::mem::replace(done, true) {
                continue;
            }
            self.add_damage(unit, strength, false)?;
            let died = self.apply_damage(unit)?.died;
            // What a martyr or an angel did is in the log.
            self.settle(&mut Vec::new())?;
            if died {
                return Ok(false);
            }
        }
        let Some(effect) = self.unit(unit).and_then(|u| u.held_by()) else { return Ok(true) };
        self.log(CombatEvent::TurnSkipped { unit, effect });
        self.finish_turn()?;
        Ok(false)
    }

    /// Give a stack `amount` hit points back (`1f34a0`): the wounds of the top creature
    /// first; with `revive` also creatures that fell in this battle, except those that
    /// died for good. Returns (creatures back, wounds healed).
    pub(super) fn heal(&mut self, unit: UnitId, amount: i32, revive: bool) -> Result<(i32, i32), String> {
        let target = self.unit_mut(unit)?;
        let hit_points = target.hit_points();
        let fallen = if revive { target.fallen() } else { 0 };
        let body = &mut target.body;
        let (revived, healed) = wounds::revive(fallen, body.wounds, hit_points, amount);
        body.wounds -= healed;
        body.count += revived;
        if revived != 0 || healed != 0 {
            self.log(CombatEvent::Healed { unit, revived, healed });
        }
        Ok((revived, healed))
    }
}
