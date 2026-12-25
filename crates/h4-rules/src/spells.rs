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
}

/// All spells by number. Empty when a battle was made without the game's table: then no
/// effect can touch anybody.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SpellTable {
    records: Vec<SpellRecord>,
}

/// The flag each yes/no column sets (`4643a0`).
const FLAG_COLUMNS: [(&str, u32); 16] = [
    ("Blessing", flag::BLESSING),
    ("Curse", flag::CURSE),
    ("Damage", flag::DAMAGE),
    ("Summoning", flag::SUMMONING),
    ("Elementals", flag::AFFECTS_ELEMENTALS),
    ("Enemies", flag::ENEMIES),
    ("Friends", flag::FRIENDS),
    ("Mechanical", flag::AFFECTS_MECHANICAL),
    ("Undead", flag::AFFECTS_UNDEAD),
    ("Cannot be dispelled", flag::CANNOT_BE_DISPELLED),
    ("Cold", flag::COLD),
    ("Fire", flag::FIRE),
    ("Fear", flag::BLOCKED_BY_BERSERK),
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
        let ids: HashMap<String, usize> = KEYWORDS.iter().enumerate().map(|(id, k)| (k.to_lowercase(), id)).collect();

        let mut records = vec![SpellRecord::default(); KEYWORDS.len()];
        for row in table.data_rows() {
            let cell = |column: usize| row.get(column).map_or("", |c| c.trim());
            // The table keeps a few spells that were cut from the game; the exe has no
            // number for them.
            let Some(&id) = ids.get(&cell(keyword).to_lowercase()) else { continue };
            let name = cell(school).to_lowercase();
            records[id] = SpellRecord {
                flags: flags.iter().filter(|&&(c, _)| !cell(c).is_empty()).fold(0, |all, &(_, bit)| all | bit),
                school: SCHOOLS.iter().position(|s| *s == name).map(|i| i as u8),
                base: match cell(base) {
                    "" => 0,
                    number => number.parse().map_err(|_| format!("table.Spells: bad base {number:?} of {}", KEYWORDS[id]))?,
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

    /// The small picture of a spell: the group of the pictures of its school, without the
    /// size, and the name in it (`4632d0`). `None` for effects the table doesn't have. Not
    /// every name has a picture.
    pub fn picture(&self, spell: u8) -> Option<(String, &'static str)> {
        let school = SCHOOLS.get(usize::from(self.get(spell)?.school?))?;
        Some((format!("icons.spells.{school}"), KEYWORDS.get(usize::from(spell))?))
    }

    /// How strong the spell is when a creature uses it (`23d8c0`, `465490`): the base of
    /// the table. Damage and summoning grow with the creature's own `Spell Power` and
    /// number instead; that belongs to the casters (#76), none of the abilities that work
    /// by themselves after a blow has any, so here it is 0.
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
        let mut titles = vec!["Keyword", "Alignment", "Base"];
        titles.extend(FLAG_COLUMNS.iter().map(|c| c.0));
        let mut poison = vec![""; titles.len()];
        (poison[0], poison[1], poison[2]) = ("Poison", "Death", "10");
        for flag in ["Curse", "Damage", "Resisted"] {
            poison[titles.iter().position(|t| *t == flag).unwrap()] = "x";
        }
        let table = Table { rows: vec![row(&[]), row(&titles), row(&poison), row(&["a cut spell"])] };
        let spells = SpellTable::from_table(&table).unwrap();
        let expected = SpellRecord { flags: flag::CURSE | flag::DAMAGE | flag::RESISTIBLE, school: Some(2), base: 10 };
        assert_eq!(spells.get(crate::effects::effect::POISON), Some(&expected));
        assert_eq!(spells.creature_power(crate::effects::effect::POISON), 0);
        assert_eq!(spells.picture(crate::effects::effect::POISON), Some(("icons.spells.death".into(), "poison")));
        assert_eq!(spells.picture(crate::effects::effect::BLOCK), None);
        assert_eq!(spells.get(0), Some(&SpellRecord::default()));
    }
}
