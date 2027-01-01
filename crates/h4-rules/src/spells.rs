//! The spell table: what every spell and battle effect is and whom it may touch
//! (`table.Spells`, `decomp/after_hit.md`).
//!
//! In the exe a spell and the effect it leaves on a unit share one number, and the same
//! list holds things nobody casts: the stun of a mace, the poison of a spider, potions.
//! The table gives each a school, a strength and a set of flags.

use std::collections::HashMap;

use h4_formats::table::Table;
use serde::{Deserialize, Serialize};

use crate::effects::flag;

/// One row of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SpellRecord {
    /// [`flag`] bits.
    pub flags: u32,
    /// Index into [`crate::creatures::TOWN_TYPES`]; `None` for a spell of no school.
    pub school: Option<u8>,
    /// Strength (`Base`), for example points of damage. 0 if the spell has none.
    pub base: i32,
    /// It grows by `increase` for every `per_level` levels of the hero who casts it.
    pub increase: i32,
    pub per_level: i32,
    /// 1..=5; 0 for effects nobody casts.
    pub level: u8,
    /// Spell points.
    pub cost: i32,
    /// Can be cast in a battle.
    pub in_battle: bool,
    /// The creature it summons or raises, a number of [`crate::creatures::KEYWORDS`].
    pub creature: Option<usize>,
}

impl SpellRecord {
    /// The strength of the spell cast by a hero of this level (`465490`); `percent` is what
    /// skills add, 100 for nothing. A creature has no level: 0.
    pub fn power(&self, level: i32, percent: i32) -> i32 {
        let (base, percent) = (i64::from(self.base), i64::from(percent));
        let power = if self.increase == 0 || self.per_level == 0 {
            base * percent / 100
        } else {
            let per_level = i64::from(self.per_level);
            (base * per_level + i64::from(self.increase) * i64::from(level)) * percent / (per_level * 100)
        };
        i32::try_from(power).unwrap_or(i32::MAX)
    }
}

/// The spells creatures cast in battle (static initializer `2569f0`; the table of the game
/// doesn't tell), in its order: the first that can be a usual one is that
/// ([`SpellTable::usual_spell_of`]). They need no skill for it.
const SPELLS_OF_CREATURES: [(usize, &[u8]); 13] = [
    (1, &[0x85]),                               // archangel: resurrection
    (15, &[0xa0]),                              // archdevil: summon ice demon
    (21, &[0x45, 0x15, 0x29, 0x2b]),            // faerie dragon: lightning, confusion, fire ring, fireball
    (24, &[0x3f, 0x69, 0x16, 0x40, 0x90, 0x94]), // genie: ice bolt, order slow, cowardice...
    (34, &[0x30]),                              // leprechaun: fortune
    (35, &[0x48, 0x17, 0x6f, 0x7d, 0x6d]),      // mage: magic fist, curse, poison, raise skeletons, blur
    (43, &[0xb4]),                              // nightmare: terror
    (45, &[0x0d]),                              // ogre mage: bloodlust
    (48, &[0x81]),                              // phoenix: rebirth
    (51, &[0x94]),                              // satyr: spiritual fervor
    (62, &[0x3f, 0x7b, 0x8d, 0xb9]),            // water elemental: ice bolt, quicksand, slow, weakness
    (68, &[0x41, 0x51, 0x05, 0x60]),            // evil sorceress: implosion, mass cancellation, banish, mass slow
    (70, &[0xb4]),                              // dark champion: terror
];

/// What a creature can cast; by its number.
pub fn spells_of_creature(creature: usize) -> &'static [u8] {
    SPELLS_OF_CREATURES.iter().find(|(c, _)| *c == creature).map_or(&[], |(_, spells)| spells)
}

/// All spells by number. Empty when a battle was made without the game's table: then no
/// effect can touch anybody.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SpellTable {
    records: Vec<SpellRecord>,
}

/// The flag each yes/no column sets (`4643a0`).
const FLAG_COLUMNS: [(&str, u32); 21] = [
    ("Bodies", flag::BODIES),
    ("Blessing", flag::BLESSING),
    ("Curse", flag::CURSE),
    ("Damage", flag::DAMAGE),
    ("Summoning", flag::SUMMONING),
    ("Elementals", flag::AFFECTS_ELEMENTALS),
    ("Enemies", flag::ENEMIES),
    ("Friends", flag::FRIENDS),
    ("Mechanical", flag::AFFECTS_MECHANICAL),
    ("Undead", flag::AFFECTS_UNDEAD),
    ("Can Be Default", flag::CAN_BE_USUAL),
    ("Cannot be dispelled", flag::CANNOT_BE_DISPELLED),
    ("Cold", flag::COLD),
    ("Fire", flag::FIRE),
    ("Healing", flag::HEALING),
    ("Teachable", flag::TEACHABLE),
    ("Fear", flag::BLOCKED_BY_BERSERK),
    ("Line of Sight", flag::LINE_OF_SIGHT),
    ("Mind", flag::NEGATE_MIND_IMMUNITY_APPLIES),
    ("Resisted", flag::RESISTIBLE),
    ("Resisted if Enemy", flag::RESISTIBLE_BETWEEN_SIDES),
];

/// The schools as the table names them, in the order of the town types.
pub(crate) const SCHOOLS: [&str; 6] = ["life", "order", "death", "chaos", "nature", "might"];

impl SpellTable {
    pub fn from_table(table: &Table) -> Result<SpellTable, String> {
        let column = |title: &str| table.column(title).ok_or_else(|| format!("table.Spells has no column {title:?}"));
        let flags = FLAG_COLUMNS
            .iter()
            .map(|&(title, bit)| Ok((column(title)?, bit)))
            .collect::<Result<Vec<_>, String>>()?;
        let (keyword, school, base) = (column("Keyword")?, column("Alignment")?, column("Base")?);
        let (increase, per_level) = (column("Increase")?, column("Per Level")?);
        let (level, cost, in_battle) = (column("Level")?, column("Cost")?, column("Combat")?);
        let creature = column("Summoned Creature")?;
        let ids: HashMap<String, usize> = KEYWORDS.iter().enumerate().map(|(id, k)| (k.to_lowercase(), id)).collect();

        let mut records = vec![SpellRecord::default(); KEYWORDS.len()];
        for row in table.data_rows() {
            let cell = |column: usize| row.get(column).map_or("", |c| c.trim());
            // The table keeps a few spells that were cut from the game; the exe has no
            // number for them.
            let Some(&id) = ids.get(&cell(keyword).to_lowercase()) else { continue };
            let name = cell(school).to_lowercase();
            let number = |column: usize| match cell(column) {
                "" => Ok(0),
                text => text.parse::<i32>().map_err(|_| format!("table.Spells: {text:?} of {} is not a number", KEYWORDS[id])),
            };
            records[id] = SpellRecord {
                flags: flags.iter().filter(|&&(c, _)| !cell(c).is_empty()).fold(0, |all, &(_, bit)| all | bit),
                school: SCHOOLS.iter().position(|s| *s == name).map(|i| i as u8),
                base: number(base)?,
                increase: number(increase)?,
                per_level: number(per_level)?,
                level: u8::try_from(number(level)?).map_err(|_| format!("table.Spells: bad level of {}", KEYWORDS[id]))?,
                cost: number(cost)?,
                in_battle: !cell(in_battle).is_empty(),
                creature: match cell(creature).to_lowercase() {
                    none if none.is_empty() => None,
                    // A few spells that were cut summon creatures that were cut too.
                    name => crate::creatures::KEYWORDS.iter().position(|k| *k == name),
                },
            };
        }
        Ok(SpellTable { records })
    }

    /// A table with only these spells, for tests and fixtures.
    pub fn from_records(spells: &[(u8, SpellRecord)]) -> SpellTable {
        let mut records = vec![SpellRecord::default(); KEYWORDS.len()];
        for &(id, record) in spells {
            records[usize::from(id)] = record;
        }
        SpellTable { records }
    }

    /// `None` for an unknown number and in an empty table.
    pub fn get(&self, spell: u8) -> Option<&SpellRecord> {
        self.records.get(usize::from(spell))
    }

    /// Whether the spell has any of these flags.
    pub fn has(&self, spell: u8, flags: u32) -> bool {
        self.get(spell).is_some_and(|r| r.flags & flags != 0)
    }

    /// The spell a creature is known for (`256d40`). `None` for those that cast none.
    pub fn usual_spell_of(&self, creature: usize) -> Option<u8> {
        spells_of_creature(creature).iter().copied().find(|&spell| self.has(spell, flag::CAN_BE_USUAL))
    }

    /// The small picture of a spell: the group of the pictures of its school, without the
    /// size, and the name in it (`4632d0`). `None` for effects the table doesn't have. Not
    /// every name has a picture.
    pub fn picture(&self, spell: u8) -> Option<(String, &'static str)> {
        let school = SCHOOLS.get(usize::from(self.get(spell)?.school?))?;
        Some((format!("icons.spells.{school}"), KEYWORDS.get(usize::from(spell))?))
    }

    /// How strong a spell is that comes from a blow by itself: the base of the table. Damage
    /// and summoning go by the creature's `Spell Power`, which none of those that have such
    /// abilities has, so for them it is 0. For spells that are cast see
    /// [`crate::battle::state::BattleState::spell_power`].
    pub fn creature_power(&self, spell: u8) -> i32 {
        match self.get(spell) {
            Some(record) if record.flags & (flag::DAMAGE | flag::SUMMONING) == 0 => record.base,
            _ => 0,
        }
    }
}

/// Keywords by number, from the exe's pairs at VA `0x994ac0`.
pub const KEYWORDS: [&str; 218] = [
    "acid", "aging", "animate dead", "anti magic", "armageddon", "banish", "berserk", "bind flyer",
    "bind wound", "binding", "bless", "blind", "bloodfrenzy", "bloodlust", "burning hands", "cancellation",
    "celestial armor", "chain lightning", "clone", "cloud of confusion", "cold resistance", "confusion",
    "cowardice", "curse", "death call", "despair", "disintegrate", "dispel", "displacement", "divine aura",
    "divine intervention", "divine protection", "divine retribution", "dragon strength", "evil hour",
    "exorcism", "fear", "fear_effect", "fire_aura_effect", "fire bolt", "fire resistance", "fire ring",
    "fire shield", "fireball", "firebreathing", "first strike", "flight", "forgetfulness", "fortune",
    "freeze", "choking gas", "giant strength", "greater forgetfulness", "guardian angel", "hand of death",
    "haste", "heal", "health boost", "holy armor", "holy retribution", "holy water", "holy word",
    "hypnotize", "ice bolt", "illusionary ally", "implosion", "inferno", "kreegan fire", "life drain",
    "lightning", "luck", "magic arrow", "magic fist", "magic leech", "magic mirror", "magic resistance",
    "mana", "mana flare", "mana_leech", "martyr", "mass bless", "mass cancellation", "mass curse",
    "mass dispel", "mass exorcism", "mass first strike", "mass fortune", "mass haste", "mass healing",
    "mass misfortune", "mass precision", "mass protection from chaos", "mass protection from death",
    "mass protection from nature", "mass protection from order", "mass slayer", "mass slow",
    "mass snake strike", "mass sorrow", "mass spiritual fervor", "mass weakness", "mire", "misfortune",
    "morale", "nature haste", "order slow", "pain mirror", "panic", "pathfinding", "blur", "plague",
    "poison", "poison attack", "power drain", "prayer", "precision", "immortality", "protection from chaos",
    "protection from death", "protection from life", "protection from nature", "protection from order",
    "quickness", "quicksand", "raise ghost", "raise skeletons", "raise vampires", "mass_blur",
    "ray of suffering", "rebirth", "reflexes", "regeneration", "endurance", "resurrection", "rock growth",
    "sacred ground", "sacrifice", "sanctuary", "short hypnotism", "simple healing", "slayer", "slow",
    "smoke", "snake strike", "song of peace", "sorrow", "speed", "spell shackle", "spiritual fervor",
    "steal all enchantments", "steal enchantment", "stoneskin", "stone_gaze", "strength", "stun",
    "summon elf", "summon tiger", "summon air elemental", "summon boat", "summon cerberus", "summon demon",
    "summon venom spawn", "summon devils", "summon earth elemental", "summon faerie dragon",
    "summon fire elemental", "summon griffin", "summon ice demon", "summon imps", "summon leprechaun",
    "summon mantis", "summon phoenix", "summon satyr", "summon sprite", "summon stinkbug", "summon unicorn",
    "summon water elemental", "summon wolf", "teleport", "terrain walk", "terror", "town gate",
    "vampiric touch", "visions", "water walk", "weakness", "frozen", "summon_waspwort", "berserk_effect",
    "block", "devour", "robe_of_the_guardian", "hypnotize_effect", "martyr_client", "sacrifice_client",
    "vampirism", "acid_potion", "binding_potion", "cold_potion", "despair_potion", "endurance_potion",
    "fire_potion", "fire_resistance_potion", "gas_potion", "healing_potion", "health_potion",
    "holy_water_potion", "luck_potion", "mana_potion", "mirth_potion", "poison_potion",
    "precognition_potion", "quickness_potion", "resistance_potion", "restoration_potion", "smoke_potion",
    "speed_potion", "strength_potion",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_flags_by_column_title() {
        let row = |cells: &[&str]| cells.iter().map(|c| c.to_string()).collect::<Vec<_>>();
        let mut titles = vec!["Keyword", "Alignment", "Base", "Increase", "Per Level", "Level", "Cost", "Combat", "Summoned Creature"];
        titles.extend(FLAG_COLUMNS.iter().map(|c| c.0));
        let mut poison = vec![""; titles.len()];
        poison[..8].copy_from_slice(&["Poison", "Death", "10", "1", "2", "1", "3", "x"]);
        for flag in ["Curse", "Damage", "Resisted"] {
            poison[titles.iter().position(|t| *t == flag).unwrap()] = "x";
        }
        let table = Table { rows: vec![row(&[]), row(&titles), row(&poison), row(&["a cut spell"])] };
        let spells = SpellTable::from_table(&table).unwrap();
        let expected = SpellRecord { flags: flag::CURSE | flag::DAMAGE | flag::RESISTIBLE, school: Some(2), base: 10, increase: 1, per_level: 2, level: 1, cost: 3, in_battle: true, creature: None };
        assert_eq!(spells.get(crate::effects::effect::POISON), Some(&expected));
        assert_eq!(spells.creature_power(crate::effects::effect::POISON), 0);
        assert_eq!(spells.picture(crate::effects::effect::POISON), Some(("icons.spells.death".into(), "poison")));
        assert_eq!(spells.picture(crate::effects::effect::BLOCK), None);
        assert_eq!(spells.get(0), Some(&SpellRecord::default()));
        // 10 and a half for each of five levels, and a fifth more
        assert_eq!(expected.power(5, 120), 15);
        assert_eq!(SpellRecord { base: 10, ..SpellRecord::default() }.power(5, 120), 12);
    }
}
