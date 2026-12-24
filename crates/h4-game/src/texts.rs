//! The game's own interface texts, in the language of the installed game.

use std::collections::HashMap;

use h4_formats::archive::Resources;
use h4_formats::strings::StringTable;
use h4_formats::table::Table;

/// The name of an interface element and what it does, for hints.
pub struct Help {
    pub name: String,
    pub text: String,
}

pub struct Texts {
    strings: StringTable,
    /// By window and element, both in lower case.
    help: HashMap<(String, String), Help>,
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
        Ok(Texts { strings, help: help.collect() })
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
}
