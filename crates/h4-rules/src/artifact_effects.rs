//! What each artifact does for the hero who wears it (`decomp/artifacts.md`).
//!
//! The exe keeps this in code, not in `table.Artifacts`: a static initializer (`259250`)
//! makes a list of small effect objects for every artifact, each with a kind, whom it
//! works on and a value. [`EFFECTS`] is that list. `tools/testbench/artifact_effects.py`
//! runs the initializer and writes the list down, and `tests/artifact_effects.rs` compares
//! it with this table.
//!
//! Only what a hero wears works; things in the backpack do nothing.

use h4_state::army::Hero;

use crate::effects::{effect, flag};
use crate::abilities;
use crate::hero_stats::skill;
use crate::spells::SpellRecord;

/// Whom an effect works on, seen from the hero who wears the artifact (`1cfb60`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whom {
    Wearer,
    EnemyCreatures,
    EnemyHeroes,
    /// Creatures of its own side.
    Creatures,
    /// The other heroes of its side.
    Heroes,
    /// Friends, enemies and the hero itself.
    Everybody,
}

/// In which attacks a number counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attacks {
    pub melee: bool,
    pub ranged: bool,
}

pub const MELEE: Attacks = Attacks { melee: true, ranged: false };
pub const SHOTS: Attacks = Attacks { melee: false, ranged: true };
pub const BOTH: Attacks = Attacks { melee: true, ranged: true };

impl Attacks {
    pub fn include(self, ranged: bool) -> bool {
        if ranged { self.ranged } else { self.melee }
    }
}

/// The elements of [`Does::ExtraDamage`]. The exe has more numbers, but only these two do
/// anything in a battle (`1531b0`); the 0 of two artifacts is only shown to the player.
pub mod element {
    pub const FIRE: u8 = 2;
    pub const LIGHTNING: u8 = 3;
}

/// The spells that an artifact makes stronger or cheaper. The exe keeps lists of numbers, which
/// it makes from the flags of `table.Spells`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spells {
    All,
    /// Of this school.
    Of(u8),
    OfEither(u8, u8),
    /// Of this school, and the table gives them a strength, as to those that do damage.
    WithStrength(u8),
    WithoutStrength(u8),
    /// Of this school, and heroes can learn them.
    Teachable(u8),
    Healing,
    Summoning,
    These(&'static [u8]),
}

impl Spells {
    pub fn include(self, spell: u8, record: &SpellRecord) -> bool {
        let of = |school: u8| record.school == Some(school);
        match self {
            Spells::All => true,
            Spells::Of(school) => of(school),
            Spells::OfEither(one, other) => of(one) || of(other),
            Spells::WithStrength(school) => of(school) && record.base > 0,
            Spells::WithoutStrength(school) => of(school) && record.base <= 0,
            Spells::Teachable(school) => of(school) && record.flags & flag::TEACHABLE != 0,
            Spells::Healing => record.flags & flag::HEALING != 0 && record.base > 0,
            Spells::Summoning => record.flags & flag::SUMMONING != 0,
            Spells::These(spells) => spells.contains(&spell),
        }
    }
}

/// What an artifact does; the comments give the number of the kind in the exe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    /// 0x00: more movement on the map, by land or at sea.
    Travel { percent: i32, at_sea: bool },
    /// 0x05: movement in battle, 100 for a plain step.
    CombatMovement(i32),
    /// 0x06: creatures cost less, percent.
    Discount(i32),
    /// 0x07: more creatures are born, percent for each of the four levels. Not in use.
    Growth([i32; 4]),
    /// 0x08: the attack of creatures, percent.
    CreatureAttack(i32),
    /// 0x09: more damage after a hit, growing with the hero's level.
    ExtraDamage { base: i32, a_level: i32, element: u8, attacks: Attacks },
    /// 0x0a: for the wearer in hundredths of the defense value (10 is one point of the
    /// tables), for creatures in percent.
    Defense(i32, Attacks),
    /// 0x37: like the defense of the wearer.
    Attack(i32, Attacks),
    /// 0x0f: that many hits in a battle do nothing.
    AbsorbHits(i32),
    /// 0x10: percent.
    HitPoints(i32),
    /// 0x11: these spells don't work on it.
    Immunity(&'static [u8]),
    /// 0x12: a day, gold first, then the materials.
    Income([i32; 7]),
    /// 0x16
    Luck(i32),
    /// 0x17: percent.
    MagicResistance(i32),
    /// 0x19: more spell points at most.
    SpellPoints(i32),
    /// 0x1a: spell points back every day. Not in use yet (#231).
    SpellPointsADay(i32),
    /// 0x1b
    Morale(i32),
    /// 0x26: tiles. Not in use: the map is always seen whole.
    Scouting(i32),
    /// 0x27: attack and defense of creatures in battles at sea, percent. Not in use (#197).
    CreaturesAtSea(i32),
    /// 0x2a: speed in battle.
    Speed(i32),
    /// 0x2b: a spell that lasts all the battle and can't be taken off.
    Effect(u8),
    /// 0x2d: these spells are so many percent stronger.
    SpellPower(i32, Spells),
    /// 0x2f: these spells cost so many percent and so many points more or, mostly, less.
    SpellCost { percent: i32, points: i32, spells: Spells },
    /// 0x31: casts a spell on whom the hero hits, always.
    CastOnHit(u8, Attacks),
    /// 0x32: makes a skill the hero has stronger.
    SkillPower(u8, i32),
    /// 0x36: this terrain is as easy to cross as grass.
    EasyTerrain(u8),
    /// 0x38: an ability of [`crate::abilities`].
    Ability(u8),
    /// 0x3b: more effects while all these artifacts are worn together.
    WholeSet(&'static [usize], &'static [(Whom, Does)]),
    /// Kinds without rules here: 0x01 the magic of an alignment, 0x04 a spell to cast,
    /// 0x0b attack against an alignment (the exe never asks for it either), 0x0d a part of
    /// the statue of legion, 0x14 a parchment, 0x24 nobody can retreat, 0x28 the seaman's
    /// hat, 0x2c spell books, 0x2e charges of a wand or potion, 0x39 the grail, 0x3a a spell cast
    /// once in a battle.
    Other(u8),
}

use Does::*;
use Whom::*;

/// Every spell of the mind, for the mind shield.
const MIND_SPELLS: [u8; 22] = [
    0x06, 0x0c, 0x0d, 0x13, 0x15, 0x16, 0x25, 0x2f, 0x34, 0x3e, 0x5a, 0x62, 0x63, 0x67, 0x6b, 0x73, 0x8a, 0x90, 0x91,
    0x94, 0xb4, 0xb7,
];

/// Artifact number and its effects. An artifact that isn't here does nothing.
#[rustfmt::skip]
const EFFECTS: &[(usize, &[(Whom, Does)])] = &[
    (0, &[(Wearer, Defense(500, BOTH))]), // adamantine_armor
    (1, &[(Creatures, Defense(50, BOTH)), (Wearer, Defense(30, BOTH))]), // adamantine_shield
    (2, &[(Wearer, Effect(effect::FEAR))]), // amulet_of_fear
    (3, &[(Wearer, SkillPower(skill::NECROMANCY, 10))]), // amulet_of_the_undertaker
    (4, &[(Wearer, SkillPower(skill::RESURRECTION, 10))]), // ankh_of_life
    (5, &[(Wearer, Other(0x2c))]), // apprentices_handbook
    (6, &[(Wearer, Other(0x2c))]), // archmages_spellbook
    (7, &[(Wearer, Defense(200, BOTH)), (Wearer, Effect(effect::PROTECTION_FROM_ORDER))]), // armor_of_chaos
    (8, &[(Wearer, Defense(200, BOTH)), (Wearer, Effect(effect::PROTECTION_FROM_LIFE))]), // armor_of_darkness
    (9, &[(Wearer, Defense(200, BOTH)), (Wearer, Effect(effect::PROTECTION_FROM_DEATH))]), // armor_of_light
    (10, &[(Wearer, Defense(200, BOTH)), (Wearer, Effect(effect::PROTECTION_FROM_CHAOS))]), // armor_of_order
    (11, &[(Wearer, Other(0x0d)), (Wearer, Growth([0, 0, 50, 0]))]), // arms_of_legion
    (12, &[(Wearer, Ability(abilities::RANGED_GIANTSLAYER))]), // arrow_of_slaying
    (13, &[(Wearer, Ability(abilities::RANGED_STUN))]), // arrow_of_stunning
    (14, &[(Wearer, Attack(80, MELEE)), (Wearer, Speed(-1))]), // axe
    (15, &[(Wearer, Attack(80, MELEE)), (Creatures, CreatureAttack(40))]), // axe_of_legends
    (16, &[(Creatures, Immunity(&[0x25, 0x6b, 0xb4]))]), // badge_of_courage
    (17, &[(Wearer, Income([500, 0, 0, 0, 0, 0, 0]))]), // bag_of_gold
    (19, &[(Wearer, Other(0x2e))]), // binding_liquid
    // barbarian_throwing_club
    (21, &[
        (Wearer, Ability(abilities::STUNNING)),
        (Wearer, Ability(abilities::RANGED)),
        (Wearer, Ability(abilities::RANGED_STUN)),
        (Wearer, Attack(50, BOTH)),
    ]),
    (23, &[(Wearer, Effect(effect::WATER_WALK))]), // boots_of_levitation
    (24, &[(Wearer, Travel { percent: 50, at_sea: false })]), // boots_of_speed
    (25, &[(Wearer, Attack(500, SHOTS)), (Wearer, Ability(abilities::RANGED))]), // bow_of_the_white_stag
    (26, &[(Wearer, Income([0, 0, 0, 0, 1, 0, 0]))]), // brazier_of_sulfur
    (27, &[(Wearer, Defense(200, BOTH)), (Wearer, Ability(abilities::REGENERATION))]), // breastplate_of_regeneration
    (28, &[(Wearer, Defense(200, BOTH)), (Wearer, Ability(abilities::FIRE_SHIELD))]), // brimstone_breastplate
    (29, &[(Wearer, SkillPower(skill::RESURRECTION, 20)), (Wearer, SpellPower(100, Spells::Healing))]), // caduceus
    (30, &[(Wearer, SpellPoints(5)), (Wearer, SpellPointsADay(1))]), // cap_of_knowledge
    (31, &[(Creatures, MagicResistance(30))]), // cape_of_protection
    (32, &[(Wearer, Income([0, 2, 0, 0, 0, 0, 0]))]), // cart_of_lumber
    (33, &[(Wearer, Income([0, 0, 2, 0, 0, 0, 0]))]), // cart_of_ore
    // centaurs_spear
    (34, &[
        (Wearer, Attack(80, BOTH)),
        (Wearer, Ability(abilities::RANGED)),
        (Creatures, Ability(abilities::NORMAL_MELEE)),
    ]),
    (36, &[(Wearer, Defense(80, BOTH)), (Wearer, CombatMovement(-300)), (Wearer, SpellCost { percent: 0, points: 1, spells: Spells::All })]), // chainmail
    (41, &[(Wearer, SpellPoints(10)), (Wearer, SpellPointsADay(2))]), // circlet_of_wisdom
    (42, &[(Wearer, Ability(abilities::IGNORE_ZONES_OF_CONTROL))]), // cloak_of_confusion
    (43, &[(Wearer, Other(0x2e))]), // cloud_of_despair
    (44, &[(Wearer, Travel { percent: 50, at_sea: true })]), // compass
    (45, &[(Wearer, MagicResistance(50))]), // cowl_of_resistance
    (46, &[(Wearer, Morale(1)), (Heroes, Morale(1)), (Creatures, Morale(1))]), // crest_of_valor
    // crossbow
    (47, &[
        (Wearer, Attack(30, SHOTS)),
        (Wearer, Ability(abilities::LONG_RANGE)),
        (Wearer, Ability(abilities::RANGED)),
    ]),
    (50, &[(Wearer, Ability(abilities::NEGATE_MIND_IMMUNITY))]), // crown_of_the_mind
    (51, &[(Wearer, Scouting(2))]), // crystal_of_light
    // crystal_of_memory
    (52, &[
        (Creatures, Immunity(&[0x2f])),
        (Heroes, Immunity(&[0x2f])),
        (Wearer, Immunity(&[0x2f])),
    ]),
    (53, &[(Wearer, Income([0, 0, 0, 1, 0, 0, 0]))]), // cube_of_crystals
    // davids_sling
    (55, &[
        (Creatures, Ability(abilities::RANGED_GIANTSLAYER)),
        (Wearer, Ability(abilities::RANGED)),
    ]),
    (56, &[(Creatures, Other(0x0b)), (Wearer, Attack(30, MELEE)), (Wearer, Defense(30, MELEE))]), // demon_slayer
    (57, &[(Wearer, SpellPower(100, Spells::These(&[0x9f, 0xa1, 0xa2, 0xa7, 0xa8])))]), // demonary
    (58, &[(Wearer, Defense(250, BOTH)), (Wearer, Effect(effect::FIRE_RESISTANCE))]), // dragon_scale_armor
    // dragon_scale_shield
    (59, &[
        (Creatures, Defense(25, BOTH)),
        (Wearer, Defense(30, BOTH)),
        (Creatures, Effect(effect::FIRE_RESISTANCE)),
    ]),
    (60, &[(Wearer, SkillPower(skill::SUMMONING, 1))]), // druids_chain
    (61, &[(Wearer, Attack(100, MELEE))]), // dwarven_hammer
    (62, &[(Creatures, Defense(20, BOTH)), (Wearer, Defense(30, BOTH))]), // dwarven_shield
    (64, &[(Wearer, Defense(100, BOTH))]), // elven_chainmail
    (65, &[(Wearer, Attack(300, SHOTS)), (Wearer, Ability(abilities::RANGED))]), // emerald_longbow
    (66, &[(Wearer, Travel { percent: 25, at_sea: false })]), // equestrians_gloves
    (68, &[(Wearer, EasyTerrain(4))]), // fireproof_boots
    // fizbin_of_misfortune
    (69, &[
        (EnemyCreatures, Effect(effect::MISFORTUNE)),
        (EnemyHeroes, Effect(effect::MISFORTUNE)),
    ]),
    (70, &[(Wearer, Ability(abilities::AREA_EFFECT))]), // flaming_arrow
    // flaming_sword
    (71, &[
        (Wearer, Attack(30, MELEE)),
        (Wearer, Defense(30, MELEE)),
        (Wearer, ExtraDamage { base: 40, a_level: 4, element: element::FIRE, attacks: MELEE }),
    ]),
    (72, &[(Wearer, Income([0, 0, 0, 0, 0, 1, 0]))]), // flask_of_mercury
    (73, &[(Wearer, Luck(1)), (Heroes, Luck(1)), (Creatures, Luck(1))]), // four_leaf_clover
    (74, &[(Wearer, Luck(1)), (Heroes, Luck(1)), (Creatures, Luck(1))]), // gamblers_deck
    // giant_slayer
    (75, &[
        (Wearer, Attack(30, MELEE)),
        (Wearer, Defense(30, MELEE)),
        (Wearer, Ability(abilities::MELEE_GIANTSLAYER)),
    ]),
    (76, &[(Wearer, Income([0, 0, 0, 0, 0, 0, 1]))]), // gias_gems
    (77, &[(Wearer, Defense(250, BOTH)), (Wearer, SpellCost { percent: 0, points: 1, spells: Spells::All })]), // golden_plate_mail
    (78, &[(Everybody, Ability(abilities::SPELL_VULNERABILITY))]), // greater_ring_of_vulnerability
    (79, &[(Wearer, Attack(125, MELEE))]), // greatsword
    (80, &[(Wearer, Defense(300, BOTH))]), // gryphonhearts_plate_mail
    (81, &[(Wearer, Other(0x2c))]), // guildmasters_compendium
    // halberd_of_speed
    (82, &[
        (Wearer, Speed(2)),
        (Wearer, Ability(abilities::FIRST_STRIKE_IMMUNITY)),
        (Wearer, Ability(abilities::LONG_WEAPON)),
        (Wearer, Attack(250, MELEE)),
    ]),
    // hawkins_bow_of_speed
    (83, &[
        (Wearer, Attack(50, SHOTS)),
        (Wearer, Ability(abilities::RANGED)),
        (Creatures, Ability(abilities::EXTRA_RANGED_ATTACK)),
    ]),
    (84, &[(Wearer, Other(0x0d)), (Wearer, Growth([0, 0, 0, 50]))]), // head_of_legion
    // helm_of_command
    (85, &[
        (Creatures, CreatureAttack(20)),
        (Creatures, Defense(20, BOTH)),
        (Creatures, Speed(1)),
    ]),
    (86, &[(Wearer, SpellPoints(20)), (Wearer, SpellPointsADay(4))]), // helm_of_power
    // helm_of_vision
    (87, &[
        (Creatures, Immunity(&[0x0b])),
        (Heroes, Immunity(&[0x0b])),
        (Wearer, Immunity(&[0x0b])),
    ]),
    (88, &[(Wearer, Ability(abilities::PANIC))]), // hideous_mask
    (90, &[(Wearer, Other(0x2e))]), // holy_water
    (91, &[(Wearer, Luck(1)), (Heroes, Luck(1)), (Creatures, Luck(1))]), // horseshoe
    (94, &[(Wearer, Other(0x2c))]), // journeymans_notebook
    (95, &[(Wearer, Other(0x2e))]), // kreegan_fire
    (96, &[(Wearer, Defense(50, BOTH))]), // leather_armor
    (99, &[(Wearer, Other(0x0d)), (Wearer, Growth([50, 0, 0, 0]))]), // legs_of_legion
    (100, &[(Wearer, Luck(2)), (Heroes, Luck(2)), (Creatures, Luck(2))]), // leprechauns_ring
    (101, &[(Wearer, Ability(abilities::IGNORE_WARDS))]), // lesser_ring_of_vulnerability
    (102, &[(Creatures, Defense(40, BOTH)), (Wearer, Defense(30, BOTH))]), // lions_shield_of_courage
    // logbook_of_the_master_sailor
    (103, &[
        (Wearer, Travel { percent: 50, at_sea: true }),
        (Creatures, CreaturesAtSea(20)),
    ]),
    (104, &[(Wearer, Attack(50, SHOTS)), (Wearer, Ability(abilities::RANGED))]), // longbow
    (105, &[(Wearer, Attack(30, MELEE)), (Wearer, Defense(30, MELEE))]), // longsword
    (106, &[(Wearer, SpellCost { percent: 0, points: -1, spells: Spells::All })]), // mages_robe
    (107, &[(Wearer, SpellCost { percent: 0, points: -1, spells: Spells::All })]), // mages_staff
    (108, &[(Creatures, SpellCost { percent: -33, points: 0, spells: Spells::All })]), // magic_amplifier
    (110, &[(Wearer, MagicResistance(70))]), // mantle_of_spell_turning
    (111, &[(Wearer, Morale(3)), (Heroes, Morale(3)), (Creatures, Morale(3))]), // marantheas_mug
    (112, &[(Wearer, Other(0x2c))]), // masters_journal
    (113, &[(Wearer, Morale(2)), (Heroes, Morale(2)), (Creatures, Morale(2))]), // medal_of_honor
    // mind_shield
    (114, &[
        (Wearer, Immunity(&MIND_SPELLS)),
        (Creatures, Immunity(&MIND_SPELLS)),
        (Heroes, Immunity(&MIND_SPELLS)),
    ]),
    (115, &[(Wearer, Attack(500, MELEE))]), // minotaurs_battleax
    (116, &[(Wearer, Effect(effect::MAGIC_MIRROR))]), // mirror_of_spell_turning
    (117, &[(Creatures, CreatureAttack(30))]), // monks_mace
    // mullichs_helm_of_leadership
    (118, &[
        (Wearer, Morale(2)),
        (Heroes, Morale(2)),
        (Creatures, Morale(2)),
        (Creatures, Speed(1)),
    ]),
    (119, &[(Wearer, SkillPower(skill::CHARM, 5))]), // necklace_of_charm
    (120, &[(Wearer, MagicResistance(100))]), // neeners_invulnerable_cloak
    (121, &[(Wearer, EasyTerrain(2))]), // ogs_sandals
    // orb_of_summoning
    (122, &[
        (Everybody, Other(0x01)),
        (Everybody, Other(0x01)),
        (Everybody, Other(0x01)),
        (Everybody, Effect(effect::PROTECTION_FROM_CHAOS)),
        (Everybody, Effect(effect::PROTECTION_FROM_NATURE)),
        (Everybody, SpellPower(100, Spells::WithStrength(1))),
        (Everybody, SpellCost { percent: -50, points: 0, spells: Spells::WithoutStrength(1) }),
    ]),
    (123, &[(Wearer, Scouting(1))]), // breeze_the_falcon
    (124, &[(Wearer, Other(0x14))]), // parchment
    (125, &[(Wearer, Attack(200, SHOTS)), (Wearer, Ability(abilities::RANGED))]), // nomad_blackbow
    (126, &[(Wearer, Defense(100, BOTH)), (Wearer, CombatMovement(-600)), (Wearer, SpellCost { percent: 0, points: 2, spells: Spells::All })]), // plate_mail
    (127, &[(Wearer, CastOnHit(effect::POISON, SHOTS))]), // poison_arrow
    (128, &[(Wearer, CastOnHit(effect::POISON, MELEE))]), // poison_ring
    (129, &[(Wearer, Other(0x2e))]), // potion_of_cold
    (130, &[(Wearer, Other(0x2e))]), // potion_of_endurance
    (131, &[(Wearer, Other(0x2e))]), // potion_of_fire_resistance
    (132, &[(Wearer, Other(0x2e))]), // potion_of_healing
    (133, &[(Wearer, Other(0x2e))]), // potion_of_health
    (134, &[(Wearer, Other(0x2e))]), // potion_of_luck
    (135, &[(Wearer, Other(0x2e))]), // potion_of_mana
    (136, &[(Wearer, Other(0x2e))]), // potion_of_mirth
    (137, &[(Wearer, Other(0x2e))]), // potion_of_precognition
    (138, &[(Wearer, Other(0x2e))]), // potion_of_quickness
    (139, &[(Wearer, Other(0x2e))]), // potion_of_resistance
    (140, &[(Wearer, Other(0x2e))]), // potion_of_restoration
    (141, &[(Wearer, Other(0x2e))]), // potion_of_speed
    (142, &[(Wearer, Other(0x2e))]), // potion_of_strength
    (143, &[(Wearer, Income([250, 0, 0, 0, 0, 0, 0]))]), // purse_of_gold
    (144, &[(Wearer, Discount(10))]), // purse_of_pennypinching
    (146, &[(Wearer, Other(0x2e))]), // deadwood_staff
    (150, &[(Wearer, SpellPower(100, Spells::These(&[0x9d, 0xa3, 0xa5, 0xb0])))]), // ring_of_elementals
    (151, &[(Wearer, HitPoints(50))]), // ring_of_health
    // ring_of_permanency
    (152, &[
        (Wearer, Immunity(&[0x0f, 0x1b, 0x51, 0x53, 0x95, 0x96])),
        (Creatures, Immunity(&[0x0f, 0x1b, 0x51, 0x53, 0x95, 0x96])),
        (Heroes, Immunity(&[0x0f, 0x1b, 0x51, 0x53, 0x95, 0x96])),
    ]),
    (153, &[(Creatures, Defense(20, BOTH))]), // ring_of_protection
    (154, &[(Wearer, Ability(abilities::REGENERATION))]), // ring_of_regeneration
    (155, &[(Creatures, Speed(2)), (Wearer, Speed(2))]), // ring_of_speed
    (156, &[(Wearer, Attack(50, BOTH))]), // ring_of_strength
    (158, &[(Wearer, AbsorbHits(3))]), // robe_of_the_guardian
    (161, &[(Wearer, Income([750, 0, 0, 0, 0, 0, 0]))]), // sack_of_gold
    (163, &[(Wearer, EasyTerrain(6))]), // sandwalker_sandals
    (165, &[(Wearer, Defense(100, BOTH)), (Wearer, Attack(100, BOTH))]), // scale_mail_of_strength
    (166, &[(Wearer, Other(0x04)), (Wearer, SpellCost { percent: -50, points: 0, spells: Spells::These(&[0x47]) })]), // scroll
    (167, &[(Wearer, Other(0x28))]), // seamans_hat
    (169, &[(Everybody, Other(0x24))]), // shackles_of_war
    (170, &[(Wearer, Defense(30, BOTH))]), // shield
    // shield_of_chaos
    (171, &[
        (Creatures, Defense(30, BOTH)),
        (Wearer, Defense(30, BOTH)),
        (Creatures, Effect(effect::PROTECTION_FROM_ORDER)),
    ]),
    // shield_of_darkness
    (172, &[
        (Creatures, Defense(30, BOTH)),
        (Wearer, Defense(30, BOTH)),
        (Creatures, Effect(effect::PROTECTION_FROM_LIFE)),
    ]),
    // shield_of_light
    (173, &[
        (Creatures, Defense(30, BOTH)),
        (Wearer, Defense(30, BOTH)),
        (Creatures, Effect(effect::PROTECTION_FROM_DEATH)),
    ]),
    // shield_of_order
    (174, &[
        (Creatures, Defense(30, BOTH)),
        (Wearer, Defense(30, BOTH)),
        (Creatures, Effect(effect::PROTECTION_FROM_CHAOS)),
    ]),
    // snipers_crossbow
    (176, &[
        (Creatures, Ability(abilities::LONG_RANGE)),
        (Wearer, Ability(abilities::RANGED)),
        (Wearer, Ability(abilities::LONG_RANGE)),
        (Wearer, Attack(30, SHOTS)),
    ]),
    (177, &[(Wearer, EasyTerrain(5))]), // snowshoes
    // soul_stealer
    (178, &[
        (Wearer, Attack(40, MELEE)),
        (Wearer, Defense(40, MELEE)),
        (Wearer, Ability(abilities::VAMPIRE)),
    ]),
    (179, &[(Wearer, CastOnHit(effect::BIND_FLYER, SHOTS))]), // spiders_silk_arrow
    (180, &[(Wearer, SpellPower(100, Spells::Summoning))]), // staads_scarab_of_summoning
    (181, &[(Wearer, SpellPower(50, Spells::These(&[0x02, 0x18, 0x36, 0x44, 0x6e, 0x6f, 0x7c, 0x7d, 0x7e])))]), // staff_of_death
    (182, &[(Wearer, SpellCost { percent: -50, points: 0, spells: Spells::Teachable(1) })]), // staff_of_enchantment
    (183, &[(Wearer, SpellCost { percent: -33, points: 0, spells: Spells::All })]), // staff_of_power
    (184, &[(Wearer, SpellCost { percent: -50, points: 0, spells: Spells::Summoning })]), // staff_of_summoning
    (185, &[(Wearer, SpellPower(50, Spells::These(&[0x04, 0x0e, 0x11, 0x1a, 0x27, 0x29, 0x2c, 0x41, 0x42, 0x45, 0x47])))]), // staff_of_the_witch_king
    (186, &[(Wearer, SkillPower(skill::DIPLOMACY, 10))]), // statesmans_medal
    (187, &[(Wearer, Growth([100, 100, 100, 100]))]), // statue_of_legion
    (188, &[(Creatures, Defense(30, BOTH)), (Wearer, Defense(30, BOTH))]), // steadfast_shield
    (189, &[(Wearer, SpellPoints(50)), (Wearer, SpellPointsADay(10))]), // supreme_crown_of_the_magi
    // surefooted_boots
    (190, &[
        (Wearer, EasyTerrain(2)),
        (Wearer, EasyTerrain(3)),
        (Wearer, EasyTerrain(4)),
        (Wearer, EasyTerrain(5)),
        (Wearer, EasyTerrain(6)),
        (Wearer, EasyTerrain(9)),
        (Wearer, EasyTerrain(11)),
    ]),
    (191, &[(Wearer, EasyTerrain(3))]), // swamp_boots
    // sword_of_swiftness
    (192, &[
        (Wearer, Attack(60, MELEE)),
        (Wearer, Defense(60, MELEE)),
        (Wearer, Ability(abilities::EXTRA_MELEE_ATTACK)),
    ]),
    // sword_of_the_gods
    (193, &[
        (Wearer, Attack(30, MELEE)),
        (Wearer, Defense(30, MELEE)),
        (Creatures, CreatureAttack(50)),
    ]),
    (194, &[(Wearer, Attack(100, SHOTS)), (Wearer, Ability(abilities::RANGED))]), // tavins_sling
    (195, &[(Wearer, Scouting(1))]), // telescope
    (196, &[(Wearer, Attack(80, BOTH)), (Wearer, Ability(abilities::RANGED))]), // throwing_spear
    // thunder_hammer
    (197, &[
        (Wearer, Attack(80, MELEE)),
        (Wearer, ExtraDamage { base: 70, a_level: 7, element: element::LIGHTNING, attacks: MELEE }),
    ]),
    (198, &[(Wearer, Other(0x2c))]), // tome_of_chaos
    (199, &[(Wearer, Other(0x2c))]), // tome_of_death
    (200, &[(Wearer, Other(0x2c))]), // tome_of_life
    (201, &[(Wearer, Other(0x2c))]), // tome_of_nature
    (202, &[(Wearer, Other(0x2c))]), // tome_of_order
    (203, &[(Wearer, Other(0x0d)), (Wearer, Growth([0, 50, 0, 0]))]), // torso_of_legion
    (204, &[(Wearer, CastOnHit(effect::SORROW, MELEE))]), // tynans_dagger_of_despair
    (205, &[(Wearer, Defense(200, BOTH)), (Wearer, Effect(effect::PROTECTION_FROM_NATURE))]), // unnatural_armor
    // unnatural_shield
    (206, &[
        (Creatures, Defense(30, BOTH)),
        (Wearer, Defense(30, BOTH)),
        (Creatures, Effect(effect::PROTECTION_FROM_NATURE)),
    ]),
    // valders_bow_of_sloth
    (207, &[
        (Wearer, Attack(50, SHOTS)),
        (Wearer, Ability(abilities::RANGED)),
        (Wearer, CastOnHit(effect::SLOW, SHOTS)),
    ]),
    // vampiric_amulet
    (208, &[
        (Everybody, Other(0x01)),
        (Everybody, Other(0x01)),
        (Everybody, Other(0x01)),
        (Everybody, Effect(effect::PROTECTION_FROM_LIFE)),
        (Everybody, Effect(effect::PROTECTION_FROM_NATURE)),
        (Everybody, SpellPower(100, Spells::WithStrength(2))),
        (Everybody, SpellCost { percent: -50, points: 0, spells: Spells::WithoutStrength(2) }),
    ]),
    (209, &[(Wearer, Other(0x2e))]), // vial_of_acid
    (210, &[(Wearer, Other(0x2e))]), // vial_of_blinding_smoke
    (211, &[(Wearer, Other(0x2e))]), // vial_of_choking_gas
    (212, &[(Wearer, Other(0x2e))]), // vial_of_poison
    (214, &[(Wearer, Morale(1)), (Heroes, Morale(1)), (Creatures, Morale(1))]), // victory_banner
    (215, &[(Wearer, Other(0x2e))]), // wand_of_animate_dead
    (216, &[(Wearer, Other(0x2e))]), // wand_of_bless
    (217, &[(Wearer, Other(0x2e))]), // wand_of_curse
    (218, &[(Wearer, Other(0x2e))]), // wand_of_fire
    (219, &[(Wearer, Other(0x2e))]), // wand_of_fireball
    (220, &[(Wearer, Other(0x2e))]), // wand_of_haste
    (221, &[(Wearer, Other(0x2e))]), // wand_of_healing
    (222, &[(Wearer, Other(0x2e))]), // wand_of_ice
    (223, &[(Wearer, Other(0x2e))]), // wand_of_illusion
    (224, &[(Wearer, Other(0x2e))]), // wand_of_weakness
    (225, &[(Wearer, MagicResistance(30))]), // warding_robe
    (226, &[(Creatures, CreatureAttack(20))]), // warlords_ring
    (227, &[(Creatures, CombatMovement(600))]), // winged_sandals
    (228, &[(Wearer, SpellPoints(5)), (Wearer, SpellPointsADay(1))]), // wizards_ring
    // true_gryphonheart_blade
    (229, &[
        (Wearer, Attack(80, MELEE)),
        (Wearer, Defense(80, MELEE)),
        (Creatures, CreatureAttack(40)),
    ]),
    (230, &[(Wearer, Attack(80, MELEE)), (Wearer, Defense(80, MELEE))]), // false_gryphonheart_blade
    (231, &[(Wearer, Other(0x39))]), // grail
    // cloak_of_darkness
    (232, &[
        (Wearer, Defense(100, BOTH)),
        (Wearer, SpellPower(25, Spells::Of(2))),
        (Wearer, Effect(effect::PROTECTION_FROM_LIFE)),
        (Wearer, WholeSet(&[232, 233], &[(Wearer, Other(0x3a))])),
    ]),
    // ring_of_light
    (233, &[
        (Wearer, ExtraDamage { base: 10, a_level: 0, element: 0, attacks: BOTH }),
        (Wearer, SpellPower(25, Spells::Of(0))),
        (Wearer, Effect(effect::PROTECTION_FROM_DEATH)),
        (Wearer, WholeSet(&[232, 233], &[(Wearer, Other(0x3a))])),
    ]),
    // tiger_armor
    (234, &[
        (Wearer, Defense(250, BOTH)),
        (Wearer, Speed(2)),
        (Wearer, CombatMovement(600)),
        (Wearer, WholeSet(
            &[234, 235, 236],
            &[(Wearer, Ability(abilities::REGENERATION)), (Wearer, Effect(effect::DRAGON_STRENGTH))],
        )),
    ]),
    // tiger_helm
    (235, &[
        (Wearer, Defense(50, BOTH)),
        (Wearer, ExtraDamage { base: 5, a_level: 0, element: 0, attacks: BOTH }),
        (Wearer, Ability(abilities::FIRST_STRIKE_IMMUNITY)),
        (Wearer, WholeSet(
            &[234, 235, 236],
            &[(Wearer, Ability(abilities::REGENERATION)), (Wearer, Effect(effect::DRAGON_STRENGTH))],
        )),
    ]),
    // frost_hammer
    (236, &[
        (Wearer, Attack(250, MELEE)),
        (Wearer, Effect(effect::FREEZE)),
        (Wearer, WholeSet(
            &[234, 235, 236],
            &[(Wearer, Ability(abilities::REGENERATION)), (Wearer, Effect(effect::DRAGON_STRENGTH))],
        )),
    ]),
    // harmonic_chainmail
    (237, &[
        (Wearer, Defense(150, BOTH)),
        (Wearer, Effect(effect::SPIRITUAL_FERVOR)),
        (Wearer, WholeSet(&[237, 238, 239], &[(Wearer, CastOnHit(effect::SONG_OF_PEACE, MELEE))])),
    ]),
    // necklace_of_muses
    (238, &[
        (Wearer, SpellPoints(15)),
        (Wearer, SpellPointsADay(5)),
        (Wearer, WholeSet(&[237, 238, 239], &[(Wearer, CastOnHit(effect::SONG_OF_PEACE, MELEE))])),
    ]),
    // aiffes_mandolin
    (239, &[
        (Wearer, Other(0x04)),
        (Wearer, SpellCost { percent: -50, points: 0, spells: Spells::These(&[0x90]) }),
        (Wearer, Other(0x04)),
        (Wearer, SpellCost { percent: -50, points: 0, spells: Spells::These(&[0x63]) }),
        (Wearer, Other(0x04)),
        (Wearer, SpellCost { percent: -50, points: 0, spells: Spells::These(&[0x22]) }),
        (Wearer, WholeSet(&[237, 238, 239], &[(Wearer, CastOnHit(effect::SONG_OF_PEACE, MELEE))])),
    ]),
    // necklace_of_balance
    (240, &[
        (Wearer, SpellPower(25, Spells::OfEither(1, 3))),
        (Wearer, WholeSet(&[240, 241, 242], &[(Wearer, Effect(effect::MAGIC_MIRROR))])),
    ]),
    // flame_of_chaos
    (241, &[
        (Wearer, SpellCost { percent: 0, points: -2, spells: Spells::Of(3) }),
        (Wearer, Effect(effect::PROTECTION_FROM_ORDER)),
        (Wearer, Effect(effect::COLD_RESISTANCE)),
        (Wearer, WholeSet(&[240, 241, 242], &[(Wearer, Effect(effect::MAGIC_MIRROR))])),
    ]),
    // ice_scales
    (242, &[
        (Wearer, SpellCost { percent: 0, points: -2, spells: Spells::Of(1) }),
        (Wearer, Effect(effect::PROTECTION_FROM_CHAOS)),
        (Wearer, Effect(effect::FIRE_RESISTANCE)),
        (Wearer, WholeSet(&[240, 241, 242], &[(Wearer, Effect(effect::MAGIC_MIRROR))])),
    ]),
    // archmages_hat
    (243, &[
        (Wearer, SpellPoints(10)),
        (Wearer, SpellPointsADay(2)),
        (Wearer, Effect(effect::BLUR)),
        (Wearer, WholeSet(&[243, 244, 245, 246, 247], &[(Wearer, Ability(abilities::IGNORE_MAGIC_RESISTANCE))])),
    ]),
    // staff_of_disruption
    (244, &[
        (Wearer, SpellPoints(10)),
        (Wearer, SpellPointsADay(0)),
        (Wearer, Ability(abilities::IGNORE_WARDS)),
        (Wearer, WholeSet(&[243, 244, 245, 246, 247], &[(Wearer, Ability(abilities::IGNORE_MAGIC_RESISTANCE))])),
    ]),
    // wayfaring_boots
    (245, &[
        (Wearer, SpellPoints(10)),
        (Wearer, SpellPointsADay(0)),
        (Wearer, Travel { percent: 25, at_sea: false }),
        (Wearer, EasyTerrain(2)),
        (Wearer, EasyTerrain(3)),
        (Wearer, EasyTerrain(4)),
        (Wearer, EasyTerrain(5)),
        (Wearer, EasyTerrain(6)),
        (Wearer, EasyTerrain(9)),
        (Wearer, EasyTerrain(11)),
        (Wearer, WholeSet(&[243, 244, 245, 246, 247], &[(Wearer, Ability(abilities::IGNORE_MAGIC_RESISTANCE))])),
    ]),
    // ring_of_flares
    (246, &[
        (Wearer, SpellPoints(10)),
        (Wearer, SpellPointsADay(0)),
        (Wearer, SpellCost { percent: 0, points: -2, spells: Spells::All }),
        (Wearer, WholeSet(&[243, 244, 245, 246, 247], &[(Wearer, Ability(abilities::IGNORE_MAGIC_RESISTANCE))])),
    ]),
    // angelfeather_cloak
    (247, &[
        (Wearer, SpellPoints(10)),
        (Wearer, SpellPointsADay(0)),
        (Wearer, Effect(effect::FLIGHT)),
        (Wearer, Other(0x3a)),
        (Wearer, WholeSet(&[243, 244, 245, 246, 247], &[(Wearer, Ability(abilities::IGNORE_MAGIC_RESISTANCE))])),
    ]),
];

/// What an artifact does; empty for one that does nothing.
pub fn effects_of(artifact: usize) -> &'static [(Whom, Does)] {
    EFFECTS.binary_search_by_key(&artifact, |(id, _)| *id).map_or(&[], |i| EFFECTS[i].1)
}

/// Everything that the hero's equipment does (`331bb0`), a complete set once.
pub fn worn_effects(hero: &Hero) -> Vec<(Whom, Does)> {
    let worn = |artifact: usize| hero.equipped.contains(&Some(artifact));
    let mut all = Vec::new();
    for artifact in hero.equipped.iter().flatten() {
        for &(whom, does) in effects_of(*artifact) {
            match does {
                // Every part names the set; the first one answers for all.
                WholeSet(parts, gives) => {
                    if parts.first() == Some(artifact) && parts.iter().all(|&part| worn(part)) {
                        all.extend_from_slice(gives);
                    }
                }
                _ => all.push((whom, does)),
            }
        }
    }
    all
}

/// The sum of a number over what works on the hero itself.
pub fn sum(hero: &Hero, value: impl Fn(Does) -> Option<i32>) -> i32 {
    worn_effects(hero).into_iter().filter(|(whom, _)| matches!(whom, Wearer | Everybody)).filter_map(|(_, does)| value(does)).sum()
}

/// How much stronger artifacts make one of the hero's skills (`325270`).
pub fn skill_power(hero: &Hero, skill: u8) -> i32 {
    sum(hero, |does| match does {
        SkillPower(s, more) if s == skill => Some(more),
        _ => None,
    })
}

/// How much stronger artifacts make a spell of this hero, percent (`3251d0`).
pub fn spell_power(hero: &Hero, spell: u8, record: &SpellRecord) -> i32 {
    sum(hero, |does| match does {
        SpellPower(more, spells) if spells.include(spell, record) => Some(more),
        _ => None,
    })
}

/// What a spell costs this hero with its artifacts, at least one point (`3250a0`).
pub fn spell_cost(hero: &Hero, spell: u8, record: &SpellRecord) -> i32 {
    let (mut percent, mut points) = (100, 0);
    for (whom, does) in worn_effects(hero) {
        if let (Wearer | Everybody, SpellCost { percent: p, points: n, spells }) = (whom, does) {
            if spells.include(spell, record) {
                percent = percent * (100 + p) / 100;
                points += n;
            }
        }
    }
    (record.cost * percent / 100 + points).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_in_order() {
        assert!(EFFECTS.windows(2).all(|w| w[0].0 < w[1].0));
        assert_eq!(effects_of(18), []); // "binding" is no real artifact
    }

    #[test]
    fn a_set_works_only_whole() {
        let mut hero = Hero::new(0, true);
        // necklace of balance, flame of chaos, ice scales: together a magic mirror
        let mirror = (Wearer, Effect(effect::MAGIC_MIRROR));
        hero.equipped[8] = Some(240);
        hero.equipped[4] = Some(241);
        assert!(!worn_effects(&hero).contains(&mirror));
        hero.equipped[12] = Some(242);
        assert_eq!(worn_effects(&hero).iter().filter(|e| **e == mirror).count(), 1);
    }
}
