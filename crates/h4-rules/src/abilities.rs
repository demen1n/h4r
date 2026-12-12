//! Creature abilities: the game's ability enum (`t_creature_ability`) and which
//! creatures have which.
//!
//! The numbers and keywords come from the exe's keyword table (VA `0xa64160`,
//! `re/enum_creature_ability.tsv`). No game table lists a creature's abilities: the exe
//! builds them in a static initializer (`2545f0`: one record per creature type with one
//! to four ability numbers) and, after loading `table.creatures`, copies each list into
//! the creature's traits and its bit set (`255d60`). [`of_creature`] is that list,
//! read from the exe by `tools/testbench/creature_abilities.py`
//! (`tests/creature_abilities.tsv` checks it in CI).
//!
//! These are the creature's own abilities. In a battle a stack can gain or lose some
//! through spells and artifacts (for example `flying` from a spell, none under bind
//! flyer); that is the caller's business for now.
//!
//! Some modules keep their own few constants with the same numbers (`damage::ability`,
//! `battle::retaliation::abilities`); they are the same enum.


/// Number of abilities in the enum.
pub const COUNT: usize = 86;

pub const THREE_HEADED_ATTACK: u8 = 0x00;
pub const AGING: u8 = 0x01;
pub const AREA_EFFECT: u8 = 0x02;
pub const BERSERK: u8 = 0x03;
pub const BINDING: u8 = 0x04;
pub const BLIND: u8 = 0x05;
pub const BLINDING: u8 = 0x06;
pub const BLOCK: u8 = 0x07;
pub const BLOODLUST: u8 = 0x08;
pub const BREATH_ATTACK: u8 = 0x09;
pub const CHAOS_PROTECTION: u8 = 0x0a;
pub const CHARGING: u8 = 0x0b;
pub const COLD_ATTACK: u8 = 0x0c;
pub const COLD_RESISTANCE: u8 = 0x0d;
pub const CURSE: u8 = 0x0e;
pub const DEVOURING: u8 = 0x0f;
pub const DEATH_PROTECTION: u8 = 0x10;
pub const ELEMENTAL: u8 = 0x11;
pub const EXTRA_MELEE_ATTACK: u8 = 0x12;
pub const EXTRA_RANGED_ATTACK: u8 = 0x13;
pub const FIRE_ATTACK: u8 = 0x14;
pub const FIRE_RESISTANCE: u8 = 0x15;
pub const FIRE_SHIELD: u8 = 0x16;
pub const FIRST_STRIKE: u8 = 0x17;
pub const FIRST_STRIKE_IMMUNITY: u8 = 0x18;
pub const FLYING: u8 = 0x19;
pub const FORTUNE: u8 = 0x1a;
pub const FREEZE: u8 = 0x1b;
pub const GIANTSLAYER: u8 = 0x1c;
pub const HYDRA_STRIKE: u8 = 0x1d;
pub const HYPNOTIZE: u8 = 0x1e;
pub const IGNORE_WARDS: u8 = 0x1f;
pub const IGNORE_ZONES_OF_CONTROL: u8 = 0x20;
pub const INSUBSTANTIAL: u8 = 0x21;
pub const LIFE_PROTECTION: u8 = 0x22;
pub const LIGHTNING: u8 = 0x23;
pub const LONG_RANGE: u8 = 0x24;
pub const LONG_WEAPON: u8 = 0x25;
pub const MAGIC_IMMUNITY: u8 = 0x26;
pub const MAGIC_MIRROR: u8 = 0x27;
pub const MAGIC_RESISTANCE: u8 = 0x28;
pub const MANA_LEECH: u8 = 0x29;
pub const MECHANICAL: u8 = 0x2a;
pub const MELEE_GIANTSLAYER: u8 = 0x2b;
pub const MIRTH: u8 = 0x2c;
pub const NEGATE_MIND_IMMUNITY: u8 = 0x2d;
pub const NO_RETALIATION: u8 = 0x2e;
pub const NORMAL_MELEE: u8 = 0x2f;
pub const PANIC: u8 = 0x30;
pub const POISON: u8 = 0x31;
pub const RANDOM_CURSE: u8 = 0x32;
pub const RANGED: u8 = 0x33;
pub const RANGED_FIRST_STRIKE: u8 = 0x34;
pub const RANGED_GIANTSLAYER: u8 = 0x35;
pub const RANGED_STUN: u8 = 0x36;
pub const REBIRTH: u8 = 0x37;
pub const REGENERATION: u8 = 0x38;
pub const RESURRECTION: u8 = 0x39;
pub const SEA_BONUS: u8 = 0x3a;
pub const SHOOTS_TWICE: u8 = 0x3b;
pub const SHORT_RANGE: u8 = 0x3c;
pub const SIEGE_MACHINE: u8 = 0x3d;
pub const SKELETAL: u8 = 0x3e;
pub const SPELL_VULNERABILITY: u8 = 0x3f;
pub const SPELLCASTER: u8 = 0x40;
pub const STEALTH: u8 = 0x41;
pub const STONE_GAZE: u8 = 0x42;
pub const STONE_SKIN: u8 = 0x43;
pub const STRENGTH: u8 = 0x44;
pub const STRIKE_AND_RETURN: u8 = 0x45;
pub const STRIKES_TWICE: u8 = 0x46;
pub const STUNNING: u8 = 0x47;
pub const SUMMONS_DEMONS: u8 = 0x48;
pub const TAXPAYER: u8 = 0x49;
pub const TELEPORT: u8 = 0x4a;
pub const TERROR: u8 = 0x4b;
pub const TOUGHNESS: u8 = 0x4c;
pub const UNDEAD: u8 = 0x4d;
pub const UNLIMITED_RETALIATION: u8 = 0x4e;
pub const UNLIMITED_SHOTS: u8 = 0x4f;
pub const VAMPIRE: u8 = 0x50;
pub const WEAKNESS: u8 = 0x51;
pub const IGNORE_MAGIC_RESISTANCE: u8 = 0x52;
pub const LARGE_AREA_EFFECT: u8 = 0x53;
pub const ARC_BREATH_ATTACK: u8 = 0x54;
pub const NO_RANGED_PENALTIES: u8 = 0x55;

/// The keyword of each ability, by number (the names in `table.creature_abilities`).
pub const KEYWORDS: [&str; COUNT] = [
    "3_headed_attack",
    "aging",
    "area_effect",
    "berserk",
    "binding",
    "blind",
    "blinding",
    "block",
    "bloodlust",
    "breath_attack",
    "chaos_protection",
    "charging",
    "cold_attack",
    "cold_resistance",
    "curse",
    "devouring",
    "death_protection",
    "elemental",
    "extra_melee_attack",
    "extra_ranged_attack",
    "fire_attack",
    "fire_resistance",
    "fire_shield",
    "first_strike",
    "first_strike_immunity",
    "flying",
    "fortune",
    "freeze",
    "giantslayer",
    "hydra_strike",
    "hypnotize",
    "ignore_wards",
    "ignore_zones_of_control",
    "insubstantial",
    "life_protection",
    "lightning",
    "long_range",
    "long_weapon",
    "magic_immunity",
    "magic_mirror",
    "magic_resistance",
    "mana_leech",
    "mechanical",
    "melee_giantslayer",
    "mirth",
    "negate_mind_immunity",
    "no_retaliation",
    "normal_melee",
    "panic",
    "poison",
    "random_curse",
    "ranged",
    "ranged_first_strike",
    "ranged_giantslayer",
    "ranged_stun",
    "rebirth",
    "regeneration",
    "resurrection",
    "sea_bonus",
    "shoots_twice",
    "short_range",
    "siege_machine",
    "skeletal",
    "spell_vulnerability",
    "spellcaster",
    "stealth",
    "stone_gaze",
    "stone_skin",
    "strength",
    "strike_and_return",
    "strikes_twice",
    "stunning",
    "summons_demons",
    "taxpayer",
    "teleport",
    "terror",
    "toughness",
    "undead",
    "unlimited_retaliation",
    "unlimited_shots",
    "vampire",
    "weakness",
    "ignore_magic_resistance",
    "large_area_effect",
    "arc_breath_attack",
    "no_ranged_penalties",
];

/// Each creature's abilities by creature id (the order of `creatures::KEYWORDS`), in
/// the order the exe lists them.
const BY_CREATURE: [&[u8]; 74] = [
    &[FLYING, ELEMENTAL, INSUBSTANTIAL], // air elemental
    &[FLYING, RESURRECTION], // archangel
    &[RANGED, MECHANICAL, LONG_RANGE, SIEGE_MACHINE], // ballista
    &[STEALTH], // bandit
    &[STRENGTH], // behemoth
    &[RANGED, FLYING, RANDOM_CURSE], // beholder
    &[FLYING, MAGIC_IMMUNITY, BREATH_ATTACK], // black dragon
    &[FLYING, UNDEAD, SKELETAL, PANIC], // bone dragon
    &[RANGED, NORMAL_MELEE, SHORT_RANGE], // centaur
    &[NO_RETALIATION, THREE_HEADED_ATTACK], // cerberus
    &[FIRST_STRIKE, CHARGING], // champion
    &[RANGED, LONG_RANGE], // crossbowman
    &[STRIKES_TWICE, DEATH_PROTECTION], // crusader
    &[RANGED, AREA_EFFECT], // cyclops
    &[RANGED, POISON], // venom spawn
    &[TELEPORT, SUMMONS_DEMONS, LIFE_PROTECTION], // archdevil
    &[FIRST_STRIKE, FIRST_STRIKE_IMMUNITY, MECHANICAL], // dragon golem
    &[MAGIC_RESISTANCE], // dwarf
    &[ELEMENTAL, MAGIC_RESISTANCE], // earth elemental
    &[FLYING, FIRE_SHIELD, FIRE_ATTACK, FIRE_RESISTANCE], // efreet
    &[RANGED, SHOOTS_TWICE, RANGED_FIRST_STRIKE], // elf
    &[FLYING, SPELLCASTER, MAGIC_MIRROR], // faerie dragon
    &[RANGED, ELEMENTAL, FIRE_ATTACK, FIRE_RESISTANCE], // fire elemental
    &[FLYING, ELEMENTAL, STONE_SKIN], // gargoyle
    &[FLYING, SPELLCASTER], // genie
    &[FLYING, UNDEAD, AGING, INSUBSTANTIAL], // ghost
    &[STRIKES_TWICE, BERSERK], // berserker
    &[MECHANICAL, MAGIC_RESISTANCE], // gold golem
    &[FLYING, UNLIMITED_RETALIATION], // griffin
    &[RANGED, GIANTSLAYER], // halfling
    &[FLYING, NO_RETALIATION, STRIKE_AND_RETURN], // harpy
    &[NO_RETALIATION, HYDRA_STRIKE], // hydra
    &[FREEZE, COLD_ATTACK, COLD_RESISTANCE], // ice demon
    &[FLYING, MANA_LEECH], // imp
    &[FORTUNE], // leprechaun
    &[SPELLCASTER], // mage
    &[FLYING, FIRST_STRIKE, BINDING], // mantis
    &[RANGED, NORMAL_MELEE, UNLIMITED_SHOTS, STONE_GAZE], // medusa
    &[HYPNOTIZE], // mermaid
    &[BLOCK], // minotaur
    &[RANGED, DEATH_PROTECTION], // monk
    &[UNDEAD, CURSE], // mummy
    &[NO_RETALIATION], // naga
    &[TERROR], // nightmare
    &[FIRST_STRIKE], // nomad
    &[BLOODLUST], // ogre mage
    &[RANGED, NORMAL_MELEE, SHORT_RANGE], // orc
    &[TAXPAYER], // peasant
    &[FLYING, REBIRTH, BREATH_ATTACK, FIRE_RESISTANCE], // phoenix
    &[LONG_WEAPON, FIRST_STRIKE_IMMUNITY], // pikeman
    &[SEA_BONUS], // pirate
    &[MIRTH], // satyr
    &[DEVOURING], // sea monster
    &[UNDEAD, SKELETAL], // skeleton
    &[STUNNING], // squire
    &[FLYING, NO_RETALIATION], // sprite
    &[FLYING, LIGHTNING], // thunderbird
    &[RANGED, NORMAL_MELEE, CHAOS_PROTECTION], // titan
    &[BLIND], // troglodyte
    &[REGENERATION], // troll
    &[BLINDING], // unicorn
    &[UNDEAD, FLYING, NO_RETALIATION, VAMPIRE], // vampire
    &[ELEMENTAL, SPELLCASTER, COLD_RESISTANCE, COLD_ATTACK], // water elemental
    &[FIRST_STRIKE], // white tiger
    &[STRIKES_TWICE], // wolf
    &[UNDEAD, TOUGHNESS], // zombie
    &[RANGED, WEAKNESS], // waspwort
    &[MAGIC_RESISTANCE, STONE_SKIN, FIRST_STRIKE_IMMUNITY], // goblin knight
    &[TELEPORT, SPELLCASTER, MAGIC_MIRROR], // evil sorceress
    &[RANGED, SHOOTS_TWICE, AREA_EFFECT, NORMAL_MELEE], // gargantuan
    &[CHARGING, UNDEAD, TERROR, REGENERATION], // dark champion
    &[RANGED, MECHANICAL, NO_RANGED_PENALTIES, LARGE_AREA_EFFECT], // catapult
    &[MAGIC_IMMUNITY, BERSERK], // frenzied gnasher
    &[ARC_BREATH_ATTACK, MAGIC_RESISTANCE], // mega dragon
];

/// The abilities of creature `creature` (an index into `creatures::KEYWORDS`); empty for
/// an unknown id.
pub fn of_creature(creature: usize) -> &'static [u8] {
    BY_CREATURE.get(creature).copied().unwrap_or(&[])
}

/// The number of an ability keyword, ignoring case.
pub fn by_keyword(keyword: &str) -> Option<u8> {
    KEYWORDS.iter().position(|k| k.eq_ignore_ascii_case(keyword)).map(|i| i as u8)
}
