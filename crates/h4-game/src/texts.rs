//! The game's own interface texts, in the language of the installed game.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_formats::strings::StringTable;
use h4_formats::table::Table;
use h4_rules::{abilities, artifacts, creatures};
use h4_rules::spells::KEYWORDS;

/// The name of an interface element and what it does, for hints.
pub struct Help {
    pub name: String,
    pub text: String,
}

/// What the tables say about a creature.
pub struct CreatureHelp {
    /// The name of many of them.
    pub plural: String,
    pub text: String,
}

/// Varieties of mines in `table.Adventure Object`, by material.
const MINES: [&str; 7] = ["gold_mine", "sawmill", "ore_pit", "crystal_mine", "sulfur_mine", "alchemists_lab", "gem_mine"];

pub struct Texts {
    strings: StringTable,
    /// By window and element, both in lower case.
    help: HashMap<(String, String), Help>,
    /// By the number of the artifact; `None` if the table doesn't have it.
    artifacts: Vec<Option<Help>>,
    /// By the number of the creature, and of the ability of creatures.
    creatures: Vec<Option<CreatureHelp>>,
    abilities: Vec<Option<Help>>,
    /// Names of spells by keyword, in lower case.
    spells: HashMap<String, String>,
    /// Texts about objects of the map, by kind, variety (may be empty) and key, in lower case.
    objects: HashMap<[String; 3], String>,
}

impl Texts {
    pub fn load(res: &Resources) -> Result<Texts, String> {
        let read = |name: &str| res.read(name).map_err(|e| e.to_string());
        let strings = StringTable::read(&read("strings.Text.h4d")?, "strings.Text").map_err(|e| e.to_string())?;
        let table = Table::read(&read("table.Interface.h4d")?, "table.Interface").map_err(|e| e.to_string())?;
        let help = table.rows.into_iter().filter_map(|row| {
            let [window, element, name, text] = <[String; 4]>::try_from(row.into_iter().take(4).collect::<Vec<_>>()).ok()?;
            Some(((window.to_lowercase(), element.to_lowercase()), Help { name, text }))
        });
        let table = Table::read(&read("table.Spells.h4d")?, "table.Spells").map_err(|e| e.to_string())?;
        let column = |title: &str| table.column(title).ok_or_else(|| format!("table.Spells has no column {title:?}"));
        let (keyword, name) = (column("Keyword")?, column("Name")?);
        let spells = table.data_rows().iter().filter_map(|row| Some((row.get(keyword)?.trim().to_lowercase(), row.get(name)?.clone())));
        let table = Table::read(&read("table.Artifacts.h4d")?, "table.Artifacts").map_err(|e| e.to_string())?;
        let artifacts = artifact_help(&table)?;
        let creatures = creature_help(&Table::read(&read("table.creatures.h4d")?, "table.creatures").map_err(|e| e.to_string())?)?;
        let abilities = Table::read(&read("table.creature_abilities.h4d")?, "table.creature_abilities").map_err(|e| e.to_string())?;
        let abilities = ability_help(&abilities);
        let table = Table::read(&read("table.Adventure Object.h4d")?, "table.Adventure Object").map_err(|e| e.to_string())?;
        let objects = table.rows.into_iter().filter_map(|row| {
            let [kind, variety, _, key, text] = <[String; 5]>::try_from(row.into_iter().take(5).collect::<Vec<_>>()).ok()?;
            Some(([kind, variety, key].map(|s| s.trim().to_lowercase()), text))
        });
        Ok(Texts { objects: objects.collect(), strings, artifacts, creatures, abilities, help: help.collect(), spells: spells.collect() })
    }

    /// The text of a key, such as `victorious.combat`. A key the game's files don't have
    /// shows itself: better than nothing on the screen.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.strings.get(key).unwrap_or(key)
    }

    /// The same with names and numbers put in: `values` are `("town_name", "Rapax")`. The game
    /// writes a capital letter in the place of a name that begins a sentence.
    pub fn fill(&self, key: &str, values: &[(&str, &str)]) -> String {
        fill(self.get(key), values)
    }

    /// A text about an object of the map, such as `mine`, any variety (empty), `initial`.
    pub fn object<'a>(&'a self, kind: &str, variety: &str, key: &'a str) -> &'a str {
        self.find_object(kind, variety, key).unwrap_or(key)
    }

    /// The same, if the game has such a text.
    pub fn find_object(&self, kind: &str, variety: &str, key: &str) -> Option<&str> {
        self.objects.get(&[kind.to_string(), variety.to_string(), key.to_lowercase()]).map(String::as_str)
    }

    /// The name of a mine by its material.
    pub fn mine(&self, material: usize) -> &str {
        MINES.get(material).map_or("mine", |variety| self.object("mine", variety, "name"))
    }

    /// The hint for an element of a window, such as `combat_screen`, `wait`.
    pub fn help(&self, window: &str, element: &str) -> Option<&Help> {
        self.help.get(&(window.to_lowercase(), element.to_lowercase()))
    }

    /// The name of an artifact and what it does.
    pub fn artifact(&self, id: usize) -> Option<&Help> {
        self.artifacts.get(id)?.as_ref()
    }

    pub fn creature(&self, id: usize) -> Option<&CreatureHelp> {
        self.creatures.get(id)?.as_ref()
    }

    /// The name of an ability of creatures and what it does.
    pub fn ability(&self, id: u8) -> Option<&Help> {
        self.abilities.get(usize::from(id))?.as_ref()
    }

    /// The name of a spell or an effect by its number. `None` if the game has no name for it.
    pub fn spell(&self, id: u8) -> Option<&str> {
        self.spells.get(*KEYWORDS.get(usize::from(id))?).map(String::as_str)
    }
}

/// The word as it begins a sentence.
pub fn with_capital(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
}

pub fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut text = text.to_string();
    for (name, value) in values {
        let mut capital = name.to_string();
        capital[..1].make_ascii_uppercase();
        text = text.replace(&format!("%{name}"), value).replace(&format!("%{capital}"), value);
    }
    text
}

/// Names and texts in the order of the game's enum of artifacts.
fn artifact_help(table: &Table) -> Result<Vec<Option<Help>>, String> {
    let column = |name: &str| table.column(name).ok_or_else(|| format!("table.Artifacts has no column {name:?}"));
    let (keyword, name, text) = (column("Keyword")?, column("Name")?, column("Help Text")?);
    let help = |wanted: &&str| {
        let row = row_of(table.data_rows(), keyword, wanted)?;
        Some(Help { name: row.get(name)?.clone(), text: row.get(text)?.clone() })
    };
    Ok(artifacts::KEYWORDS.iter().map(help).collect())
}

/// The same for the abilities of creatures. This table has only one row of headers: a keyword,
/// a name and a text.
fn ability_help(table: &Table) -> Vec<Option<Help>> {
    let help = |wanted: &&str| match row_of(&table.rows, 0, wanted)?.as_slice() {
        [_, name, text, ..] => Some(Help { name: name.clone(), text: text.clone() }),
        _ => None,
    };
    abilities::KEYWORDS.iter().map(help).collect()
}

fn creature_help(table: &Table) -> Result<Vec<Option<CreatureHelp>>, String> {
    let column = |name: &str| table.column(name).ok_or_else(|| format!("table.creatures has no column {name:?}"));
    let (keyword, plural, text) = (column("Keyword")?, column("Plural Name")?, column("Long Help Text")?);
    let help = |wanted: &&str| {
        let row = row_of(table.data_rows(), keyword, wanted)?;
        Some(CreatureHelp { plural: row.get(plural)?.clone(), text: row.get(text)?.clone() })
    };
    Ok(creatures::KEYWORDS.iter().map(help).collect())
}

fn row_of<'a>(rows: &'a [Vec<String>], column: usize, keyword: &str) -> Option<&'a Vec<String>> {
    rows.iter().find(|r| r.get(column).is_some_and(|k| k.trim().eq_ignore_ascii_case(keyword)))
}

#[cfg(test)]
mod tests {
    use super::fill;

    #[test]
    fn names_go_into_texts() {
        let values = [("hero_name", "Tawni"), ("town_name", "Rapax")];
        assert_eq!(fill("%Hero_name flees to %town_name.", &values), "Tawni flees to Rapax.");
        assert_eq!(fill("nothing to fill", &values), "nothing to fill");
    }
}
