//! Hero classes and how a hero looks on the adventure map.

use crate::creatures::TOWN_TYPES;

/// One of the eleven base hero classes (records at VA `0x989440`: id, keyword, alignment,
/// primary skill...). The higher ids are the advanced classes heroes grow into.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeroClass {
    pub keyword: &'static str,
    /// Index into [`TOWN_TYPES`]; the barbarian is "might" (stronghold).
    pub alignment: usize,
    /// Drawn with the spellcaster model. The exe keeps a list of such classes at VA
    /// `0x989a54` (rva `337c50`); among the base classes it is the odd ids.
    pub spellcaster: bool,
}

/// Base classes in the game's order (ids 0..=10, as stored in maps).
pub const BASE_CLASSES: [HeroClass; 11] = [
    HeroClass { keyword: "knight", alignment: 0, spellcaster: false },
    HeroClass { keyword: "priest", alignment: 0, spellcaster: true },
    HeroClass { keyword: "lord", alignment: 1, spellcaster: false },
    HeroClass { keyword: "mage", alignment: 1, spellcaster: true },
    HeroClass { keyword: "death_knight", alignment: 2, spellcaster: false },
    HeroClass { keyword: "necromancer", alignment: 2, spellcaster: true },
    HeroClass { keyword: "thief", alignment: 3, spellcaster: false },
    HeroClass { keyword: "sorcerer", alignment: 3, spellcaster: true },
    HeroClass { keyword: "archer", alignment: 4, spellcaster: false },
    HeroClass { keyword: "druid", alignment: 4, spellcaster: true },
    HeroClass { keyword: "barbarian", alignment: 5, spellcaster: false },
];

/// Any class, as the rules of learning see it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClassSkills {
    /// Its name in the game's tables and texts.
    pub keyword: &'static str,
    /// A base class starts with these skills. An advanced one is made of them: they are the
    /// two primary skills a hero has to be good at, or five for the archmage.
    pub skills: &'static [u8],
}

const fn class(keyword: &'static str, skills: &'static [u8]) -> ClassSkills {
    ClassSkills { keyword, skills }
}

/// All classes by id: first the [`BASE_CLASSES`], then the advanced ones (records at VA
/// `0x989440`, there in another order).
pub const CLASSES: [ClassSkills; 48] = [
    class("knight", &[0, 10]),
    class("priest", &[4, 21]),
    class("lord", &[3, 18]),
    class("mage", &[5, 24]),
    class("death_knight", &[0, 9]),
    class("necromancer", &[6, 27]),
    class("thief", &[2, 17]),
    class("sorcerer", &[7, 30]),
    class("archer", &[1, 13]),
    class("druid", &[8, 33]),
    class("barbarian", &[1, 12, 14]),
    class("crusader", &[0, 4]),
    class("paladin", &[1, 4]),
    class("prophet", &[2, 4]),
    class("cardinal", &[3, 4]),
    class("monk", &[4, 5]),
    class("illusionist", &[0, 5]),
    class("battle_mage", &[1, 5]),
    class("seer", &[2, 5]),
    class("wizard_king", &[3, 5]),
    class("wizard", &[5, 7]),
    class("enchanter", &[5, 8]),
    class("reaver", &[0, 6]),
    class("assassin", &[1, 6]),
    class("ninja", &[2, 6]),
    class("dark_lord", &[3, 6]),
    class("dark_priest", &[4, 6]),
    class("shadow_mage", &[5, 6]),
    class("demonologist", &[6, 8]),
    class("pyromancer", &[0, 7]),
    class("fireguard", &[1, 7]),
    class("fire_diviner", &[2, 7]),
    class("witch_king", &[3, 7]),
    class("heretic", &[4, 7]),
    class("lich", &[6, 7]),
    class("warlock", &[7, 8]),
    class("warden", &[0, 8]),
    class("green_knight", &[1, 8]),
    class("bard", &[2, 8]),
    class("beast_lord", &[3, 8]),
    class("summoner", &[4, 8]),
    class("guildmaster", &[2, 3]),
    class("general", &[0, 1]),
    class("lord_commander", &[0, 3]),
    class("warlord", &[1, 3]),
    class("ranger", &[1, 2]),
    class("field_marshal", &[0, 2]),
    class("archmage", &[4, 5, 6, 7, 8]),
];

/// Alignment names in hero model names (VA `0x996634`), in [`TOWN_TYPES`] order.
pub(crate) const MODEL_ALIGNMENTS: [&str; 6] = ["life", "order", "death", "chaos", "nature", "might"];

/// The `adv_actor` of a hero of a base class: `hero.<alignment>_<might|magic>_<male|female>`
/// (rva `2ad50` builds it, `737ca0` the part after `hero.`). The game passes the hero's
/// alignment, `gender == 1` as "male" and the spellcaster flag (call at rva `32e18d`). `None` for
/// a class or gender the map leaves random (-1) or that isn't a base class.
pub fn adv_model_name(class: i8, gender: i8) -> Option<String> {
    let c = BASE_CLASSES.get(usize::try_from(class).ok()?)?;
    let sex = match gender {
        0 => "female",
        1 => "male",
        _ => return None,
    };
    let kind = if c.spellcaster { "magic" } else { "might" };
    debug_assert_eq!(TOWN_TYPES.len(), MODEL_ALIGNMENTS.len());
    Some(format!("hero.{}_{kind}_{sex}", MODEL_ALIGNMENTS[c.alignment]))
}

/// The `combat_actor` of a hero: `hero.<alignment>_<fighter|archer|mage>_<male|female>`.
/// Rule from rva `32dde0` and `1d8650`: a spellcaster class (never might) is a mage even
/// if it can shoot, anyone else who can shoot (`ranged`, by the archery skill or an
/// artifact) is an archer. `None` for a class that isn't a base class.
pub fn combat_model_name(class: usize, male: bool, shoots: bool) -> Option<String> {
    let c = BASE_CLASSES.get(class)?;
    let kind = if c.spellcaster {
        "mage"
    } else if shoots {
        "archer"
    } else {
        "fighter"
    };
    let sex = if male { "male" } else { "female" };
    Some(format!("hero.{}_{kind}_{sex}", MODEL_ALIGNMENTS[c.alignment]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_names() {
        assert_eq!(adv_model_name(0, 1).as_deref(), Some("hero.life_might_male"));
        assert_eq!(adv_model_name(7, 0).as_deref(), Some("hero.chaos_magic_female"));
        assert_eq!(adv_model_name(10, 1).as_deref(), Some("hero.might_might_male"));
        assert_eq!(adv_model_name(-1, 1), None);
        assert_eq!(adv_model_name(3, -1), None);
    }
}
