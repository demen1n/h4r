//! The game's own interface texts, in the language of the installed game.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_formats::strings::StringTable;
use h4_formats::table::Table;
use h4_rules::artifacts;
use h4_rules::spells::KEYWORDS;

/// The name of an interface element and what it does, for hints.
pub struct Help {
    pub name: String,
    pub text: String,
}

pub struct Texts {
    strings: StringTable,
    /// By window and element, both in lower case.
    help: HashMap<(String, String), Help>,
    /// By the number of the artifact; `None` if the table doesn't have it.
    artifacts: Vec<Option<Help>>,
    /// Names of spells by keyword, in lower case.
    spells: HashMap<String, String>,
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
        let artifacts = artifact_help(&Table::read(&read("table.Artifacts.h4d")?, "table.Artifacts").map_err(|e| e.to_string())?)?;
        Ok(Texts { strings, artifacts, help: help.collect(), spells: spells.collect() })
    }

    /// The text of a key, such as `victorious.combat`. A key the game's files don't have
    /// shows itself: better than nothing on the screen.
    pub fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.strings.get(key).unwrap_or(key)
    }

    /// The hint for an element of a window, such as `combat_screen`, `wait`.
    pub fn help(&self, window: &str, element: &str) -> Option<&Help> {
        self.help.get(&(window.to_lowercase(), element.to_lowercase()))
    }

    /// The name of an artifact and what it does.
    pub fn artifact(&self, id: usize) -> Option<&Help> {
        self.artifacts.get(id)?.as_ref()
    }

    /// The name of a spell or an effect by its number. `None` if the game has no name for it.
    pub fn spell(&self, id: u8) -> Option<&str> {
        self.spells.get(*KEYWORDS.get(usize::from(id))?).map(String::as_str)
    }
}

fn artifact_help(table: &Table) -> Result<Vec<Option<Help>>, String> {
    let column = |title: &str| table.column(title).ok_or_else(|| format!("table.Artifacts has no column {title:?}"));
    let (keyword, name, text) = (column("Keyword")?, column("Name")?, column("Help Text")?);
    let help = |wanted: &&str| {
        let row = table.data_rows().iter().find(|r| r.get(keyword).is_some_and(|k| k.trim().eq_ignore_ascii_case(wanted)))?;
        Some(Help { name: row.get(name)?.clone(), text: row.get(text)?.clone() })
    };
    Ok(artifacts::KEYWORDS.iter().map(help).collect())
}
