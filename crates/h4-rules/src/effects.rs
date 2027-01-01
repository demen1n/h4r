//! Effect immunity/resistance filters and effectiveness from the original exe.
//! This is a partial eligibility pipeline: effect records, side/refresh/artifact
//! filters and the target resistance accessor are not yet connected to combat.
//! [`StoneGazeContext`] assembles damage inputs once the caller resolves those checks.

use crate::damage::ability;

/// Effect ids read from the exe keyword pairs at VA 0x994ac0.
/// These are spell/effect ids, a different namespace from creature abilities.
pub mod effect {
    pub const ACID: u8 = 0x00;
    pub const AGING: u8 = 0x01;
    pub const ANIMATE_DEAD: u8 = 0x02;
    pub const ANTI_MAGIC: u8 = 0x03;
    pub const BERSERK: u8 = 0x06;
    pub const BIND_FLYER: u8 = 0x07;
    pub const BINDING: u8 = 0x09;
    pub const BLESS: u8 = 0x0a;
    pub const BLIND: u8 = 0x0b;
    pub const BLOODLUST: u8 = 0x0d;
    pub const CANCELLATION: u8 = 0x0f;
    pub const CELESTIAL_ARMOR: u8 = 0x10;
    pub const CLONE: u8 = 0x12;
    pub const COLD_RESISTANCE: u8 = 0x14;
    pub const CONFUSION: u8 = 0x15;
    pub const COWARDICE: u8 = 0x16;
    pub const CURSE: u8 = 0x17;
    pub const DEATH_CALL: u8 = 0x18;
    pub const DESPAIR: u8 = 0x19;
    pub const DISPEL: u8 = 0x1b;
    pub const DIVINE_INTERVENTION: u8 = 0x1e;
    pub const DIVINE_PROTECTION: u8 = 0x1f;
    pub const DRAGON_STRENGTH: u8 = 0x21;
    pub const EVIL_HOUR: u8 = 0x22;
    pub const FEAR: u8 = 0x24;
    pub const FIRE_AURA: u8 = 0x26;
    pub const FIRE_RESISTANCE: u8 = 0x28;
    pub const FIRE_SHIELD: u8 = 0x2a;
    pub const FIREBREATHING: u8 = 0x2c;
    pub const FIRST_STRIKE: u8 = 0x2d;
    pub const FLIGHT: u8 = 0x2e;
    pub const FORGETFULNESS: u8 = 0x2f;
    pub const FORTUNE: u8 = 0x30;
    pub const FREEZE: u8 = 0x31;
    pub const CHOKING_GAS: u8 = 0x32;
    pub const GIANT_STRENGTH: u8 = 0x33;
    pub const GUARDIAN_ANGEL: u8 = 0x35;
    pub const HASTE: u8 = 0x37;
    pub const HEALTH_BOOST: u8 = 0x39;
    pub const HOLY_ARMOR: u8 = 0x3a;
    pub const HOLY_RETRIBUTION: u8 = 0x3b;
    pub const HYPNOTIZE: u8 = 0x3e;
    pub const ILLUSIONARY_ALLY: u8 = 0x40;
    pub const LIFE_DRAIN: u8 = 0x44;
    pub const LIGHTNING: u8 = 0x45;
    pub const LUCK: u8 = 0x46;
    pub const MAGIC_LEECH: u8 = 0x49;
    pub const MAGIC_MIRROR: u8 = 0x4a;
    pub const MAGIC_RESISTANCE: u8 = 0x4b;
    pub const MANA_FLARE: u8 = 0x4d;
    pub const MARTYR: u8 = 0x4f;
    pub const MISFORTUNE: u8 = 0x66;
    pub const NATURE_HASTE: u8 = 0x68;
    pub const ORDER_SLOW: u8 = 0x69;
    pub const BLUR: u8 = 0x6d;
    pub const PAIN_MIRROR: u8 = 0x6a;
    pub const PLAGUE: u8 = 0x6e;
    pub const POISON: u8 = 0x6f;
    pub const POISON_ATTACK: u8 = 0x70;
    pub const POWER_DRAIN: u8 = 0x71;
    pub const PRAYER: u8 = 0x72;
    pub const PRECISION: u8 = 0x73;
    pub const PROTECTION_FROM_CHAOS: u8 = 0x75;
    pub const PROTECTION_FROM_DEATH: u8 = 0x76;
    pub const PROTECTION_FROM_LIFE: u8 = 0x77;
    pub const PROTECTION_FROM_NATURE: u8 = 0x78;
    pub const PROTECTION_FROM_ORDER: u8 = 0x79;
    pub const QUICKNESS: u8 = 0x7a;
    pub const RAISE_GHOST: u8 = 0x7c;
    pub const RAISE_SKELETONS: u8 = 0x7d;
    pub const RAISE_VAMPIRES: u8 = 0x7e;
    pub const RAY_OF_SUFFERING: u8 = 0x80;
    pub const REBIRTH: u8 = 0x81;
    pub const REGENERATION: u8 = 0x83;
    pub const RESURRECTION: u8 = 0x85;
    pub const SACRED_GROUND: u8 = 0x87;
    pub const SACRIFICE: u8 = 0x88;
    pub const SANCTUARY: u8 = 0x89;
    pub const SHORT_HYPNOTISM: u8 = 0x8a;
    pub const SLAYER: u8 = 0x8c;
    pub const SLOW: u8 = 0x8d;
    pub const SNAKE_STRIKE: u8 = 0x8f;
    pub const SONG_OF_PEACE: u8 = 0x90;
    pub const SORROW: u8 = 0x91;
    pub const SPEED: u8 = 0x92;
    pub const SPELL_SHACKLE: u8 = 0x93;
    pub const SPIRITUAL_FERVOR: u8 = 0x94;
    pub const STEAL_ALL: u8 = 0x95;
    pub const STEAL_ENCHANTMENT: u8 = 0x96;
    pub const STONESKIN: u8 = 0x97;
    pub const STONE_GAZE: u8 = 0x98;
    pub const STRENGTH: u8 = 0x99;
    pub const STUN: u8 = 0x9a;
    pub const SUMMON_STINKBUG: u8 = 0xae;
    pub const TERROR: u8 = 0xb4;
    pub const VAMPIRIC_TOUCH: u8 = 0xb6;
    pub const WATER_WALK: u8 = 0xb8;
    pub const WEAKNESS: u8 = 0xb9;
    pub const TERRAIN_WALK: u8 = 0xb3;
    pub const FROZEN: u8 = 0xba;
    // The rest aren't effects: numbers of pictures the game shows on a unit.
    pub const BERSERK_SIGN: u8 = 0xbc;
    pub const BLOCK: u8 = 0xbd;
    pub const DEVOUR: u8 = 0xbe;
    pub const HYPNOTIZE_SIGN: u8 = 0xc0;
    pub const VAMPIRISM: u8 = 0xc3;
    /// Only a picture: over the one who has a [`MARTYR`].
    pub const MARTYR_CLIENT: u8 = 0xc1;
    /// Nobody casts it: its row of the table says who can get the life of a [`SACRIFICE`].
    pub const SACRIFICE_CLIENT: u8 = 0xc2;
}

/// Bits of an effect record's +0x3c word, one for each yes/no column of `table.Spells`
/// ([`crate::spells`]). Only those the rules here use.
pub mod flag {
    /// May be put on enemies / on friends.
    pub const ENEMIES: u32 = 0x04;
    pub const FRIENDS: u32 = 0x08;
    pub const BLESSING: u32 = 0x0200;
    pub const CURSE: u32 = 0x1000;
    pub const SUMMONING: u32 = 0x0400_0000;
    pub const CANNOT_BE_DISPELLED: u32 = 0x0040_0000;
    pub const AFFECTS_ELEMENTALS: u32 = 0x02;
    pub const AFFECTS_MECHANICAL: u32 = 0x10;
    pub const AFFECTS_UNDEAD: u32 = 0x20;
    /// The caster has to see the target.
    pub const LINE_OF_SIGHT: u32 = 0x0008_0000;
    pub const COLD: u32 = 0x0400;
    /// Damage spells. Full resistance stops them even without RESISTIBLE.
    pub const DAMAGE: u32 = 0x2000;
    pub const CHECK_FULL_RESISTANCE: u32 = DAMAGE;
    /// Fear: berserkers know none.
    pub const BLOCKED_BY_BERSERK: u32 = 0x4000;
    pub const FIRE: u32 = 0x8000;
    pub const HEALING: u32 = 0x0002_0000;
    /// A creature that has several spells can be known for this one ("Can Be Default").
    pub const CAN_BE_USUAL: u32 = 0x0200_0000;
    /// Heroes can learn it.
    pub const TEACHABLE: u32 = 0x1000_0000;
    /// Spells of the mind. Enables the caster's negate_mind_immunity exception to target-kind checks.
    pub const NEGATE_MIND_IMMUNITY_APPLIES: u32 = 0x200000;
    pub const RESISTIBLE: u32 = 0x800000;
    /// Works on the dead too.
    pub const BODIES: u32 = 0x0800_0000;
    pub const RESISTIBLE_BETWEEN_SIDES: u32 = 0x1000000;
}

/// Inputs supplied by the effect record and combat participants.
#[derive(Debug, Clone, Copy)]
pub struct Effectiveness {
    /// All target-eligibility checks passed, including filters outside this module.
    /// A rejected effect must stay at zero even if the caster ignores resistance.
    pub eligible: bool,
    /// Whether the record has [`flag::RESISTIBLE`].
    pub resisted: bool,
    /// Whether the record has [`flag::RESISTIBLE_BETWEEN_SIDES`].
    pub resisted_between_sides: bool,
    /// Equality of the two side ids, not friendliness or alliance.
    pub same_side: bool,
    /// Attacker [`ability::IGNORE_MAGIC_RESISTANCE`], checked before ignore wards.
    pub bypass_resistance: bool,
    /// Attacker [`ability::IGNORE_WARDS`]: query resistance with effect id -1.
    pub generic_resistance_only: bool,
    /// Target virtual slot +0x7c(effect id).
    pub effect_resistance: i32,
    /// Target virtual slot +0x7c(-1).
    pub generic_resistance: i32,
}

impl Effectiveness {
    /// Percentage used by effect arithmetic. The exe does not clamp this value.
    pub fn percent(self) -> i32 {
        if !self.eligible {
            return 0;
        }
        if !(self.resisted || (self.resisted_between_sides && !self.same_side))
            || self.bypass_resistance
        {
            return 100;
        }
        100_i32.wrapping_sub(if self.generic_resistance_only {
            self.generic_resistance
        } else {
            self.effect_resistance
        })
    }
}

/// Confirmed immunity filters from RVA 1b3540, 1b3a10 and the 0x98 branch
/// of 1b4770. These are only part of the full 1b30a0 eligibility pipeline.
#[derive(Debug, Clone, Copy)]
pub struct ImmunityFilters<'a> {
    /// Effect-record flags (+0x3c); passed explicitly until records are loaded.
    pub flags: u32,
    /// None represents an effect without a caster.
    pub caster_abilities: Option<&'a [u8]>,
    pub target_abilities: &'a [u8],
    /// Active effect ids, as queried through the target's virtual slot +8.
    pub target_effects: &'a [u8],
}

impl ImmunityFilters<'_> {
    /// General ability/effect immunities (1b3540).
    pub fn allows_general(self) -> bool {
        let has_ability = |id| self.target_abilities.contains(&id);
        let has_effect = |id| self.target_effects.contains(&id);
        // Vulnerability bypasses these immunities, but not every eligibility filter.
        if has_ability(ability::SPELL_VULNERABILITY) {
            return true;
        }
        !(has_ability(ability::MAGIC_IMMUNITY)
            || has_effect(effect::SANCTUARY)
            || has_effect(effect::ANTI_MAGIC)
            || ((self.flags & flag::FIRE != 0)
                && (has_effect(effect::FIRE_RESISTANCE) || has_ability(ability::FIRE_RESISTANCE)))
            || ((self.flags & flag::COLD != 0)
                && (has_effect(effect::COLD_RESISTANCE) || has_ability(ability::COLD_RESISTANCE)))
            || ((self.flags & flag::BLOCKED_BY_BERSERK != 0) && has_ability(ability::BERSERK)))
    }

    /// Target-kind immunities and the caster's negate-mind-immunity exception (1b3a10).
    pub fn allows_target_kind(self) -> bool {
        let has_ability = |id| self.target_abilities.contains(&id);
        if has_ability(ability::SPELL_VULNERABILITY)
            || ((self.flags & flag::NEGATE_MIND_IMMUNITY_APPLIES != 0)
                && self
                    .caster_abilities
                    .is_some_and(|a| a.contains(&ability::NEGATE_MIND_IMMUNITY)))
        {
            return true;
        }
        !(((self.flags & flag::AFFECTS_MECHANICAL == 0) && has_ability(ability::MECHANICAL))
            || ((self.flags & flag::AFFECTS_UNDEAD == 0) && has_ability(ability::UNDEAD))
            || ((self.flags & flag::AFFECTS_ELEMENTALS == 0) && has_ability(ability::ELEMENTAL)))
    }

    /// The stone-gaze branch of 1b4770 (also shared by the blind spell).
    /// Blind targets cannot be affected by the gaze, unless they have spell vulnerability.
    pub fn allows_effect_98(self) -> bool {
        !self.target_abilities.contains(&ability::BLIND)
            || self
                .target_abilities
                .contains(&ability::SPELL_VULNERABILITY)
    }
}

/// Resistance gate in eligibility (1b5750), before effectiveness is calculated.
/// Hostility and side equality are separate: allied different sides may be non-hostile.
#[derive(Debug, Clone, Copy)]
pub struct ResistanceGate<'a> {
    pub immunities: ImmunityFilters<'a>,
    /// Result of the combat hostility predicate; may differ from side-id inequality.
    pub hostile: bool,
    /// Equality of the two side ids, not friendliness or alliance.
    pub same_side: bool,
    /// Target virtual slot +0x7c(effect id), including all of its bonuses.
    pub resistance: i32,
}

impl ResistanceGate<'_> {
    pub fn allows(self) -> bool {
        let input = self.immunities;
        // Non-hostile targets are exempt here; immunity filters still apply separately.
        if (input.caster_abilities.is_some() && !self.hostile)
            || input
                .target_abilities
                .contains(&ability::SPELL_VULNERABILITY)
            || (input
                .caster_abilities
                .is_some_and(|a| a.contains(&ability::IGNORE_MAGIC_RESISTANCE))
                && !input.target_abilities.contains(&ability::MAGIC_IMMUNITY))
        {
            return true;
        }
        let applies = (input.flags & (flag::RESISTIBLE | flag::CHECK_FULL_RESISTANCE) != 0)
            || ((input.flags & flag::RESISTIBLE_BETWEEN_SIDES != 0)
                && input.caster_abilities.is_some()
                && !self.same_side);
        !applies || self.resistance < 100
    }
}

/// Resolves the spell-rule inputs needed by damage's stone-gaze bonus.
///
/// The four implemented filters and effectiveness share one set of abilities, flags
/// and resistance values, so a caller cannot accidentally resolve them differently.
/// This is not the full spell system: callers must supply the remaining checks.
#[derive(Debug, Clone, Copy)]
pub struct StoneGazeContext<'a> {
    /// Flags, abilities, active effects, sides and resistance for the stone-gaze record.
    pub resistance_gate: ResistanceGate<'a>,
    /// Result of all checks not implemented here (target state, artifacts, side/caster
    /// restrictions and refresh). None means unknown; never assume these checks pass.
    pub remaining_eligibility: Option<bool>,
    /// Target resistance queried with effect id -1, used by ignore_wards.
    pub generic_resistance: i32,
    /// Whether the target can be cast to a combat creature (as opposed to a wall).
    pub is_creature: bool,
    /// Target's virtual stone-gaze power (+0x90), used by finalization.
    pub power_percent: i32,
    /// HP of one target creature, not the remaining HP of its whole stack.
    pub creature_hit_points: i32,
}

impl StoneGazeContext<'_> {
    /// None keeps the damage API's "unknown: no bonus" behavior. An absent caster
    /// also leaves the result unresolved: stone gaze always needs an attacking stack.
    pub fn resolve(self) -> Option<crate::damage::Ability42Target> {
        let remaining_allowed = self.remaining_eligibility?;
        let input = self.resistance_gate.immunities;
        let caster = input.caster_abilities?;
        let can_affect = remaining_allowed
            && input.allows_general()
            && input.allows_target_kind()
            && input.allows_effect_98()
            && self.resistance_gate.allows();
        // Eligibility uses effect-specific resistance even with ignore_wards; only
        // the effectiveness helper switches to generic resistance afterwards.
        let effectiveness = Effectiveness {
            eligible: can_affect,
            resisted: input.flags & flag::RESISTIBLE != 0,
            resisted_between_sides: input.flags & flag::RESISTIBLE_BETWEEN_SIDES != 0,
            same_side: self.resistance_gate.same_side,
            bypass_resistance: caster.contains(&ability::IGNORE_MAGIC_RESISTANCE),
            generic_resistance_only: caster.contains(&ability::IGNORE_WARDS),
            effect_resistance: self.resistance_gate.resistance,
            generic_resistance: self.generic_resistance,
        };
        Some(crate::damage::Ability42Target {
            is_creature: self.is_creature,
            can_affect,
            effectiveness_percent: effectiveness.percent(),
            power_percent: self.power_percent,
            creature_hit_points: self.creature_hit_points,
        })
    }
}
