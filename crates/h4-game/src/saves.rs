//! Where saved games lie and which there are. What is in them: `h4_rules::save`.
//!
//! Every game is a file of one folder, called as the player has named it. Three names are
//! ours: the quick save (F5) and the two automatic ones.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use h4_rules::random::GlobalRandom;
use h4_rules::save::{Heading, SavedGame};
use h4_state::GameState;

pub const QUICK: &str = "quick";
/// The beginning of this turn and of the one before, as in the game (`b5220` moves the first
/// to the second and writes the first anew).
pub const THIS_TURN: &str = "autosave";
pub const LAST_TURN: &str = "autosave-previous";

const EXTENSION: &str = "json";
/// What a name can't have in it: the game's own list (VA `0xaba598`). Windows forbids most of
/// these, and with the dots and slashes nobody leaves the folder.
const FORBIDDEN: &str = "<>*?.:|/\"'\\";
pub const LONGEST_NAME: usize = 40;
/// A heading is much shorter. The first line of an old save is the whole game.
const LONGEST_HEADING: u64 = 16 * 1024;

/// A file in the list of saved games.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    pub written: Option<SystemTime>,
    /// Or why it can't be loaded.
    pub about: Result<Heading, String>,
}

/// The folder with the saved games.
#[derive(Debug, Clone)]
pub struct Saves {
    folder: PathBuf,
}

/// A game as it is now, to be saved.
pub struct Now<'a> {
    /// The file of the map, and its name for people.
    pub map: &'a str,
    pub map_name: &'a str,
    pub state: &'a GameState,
    pub rng: &'a GlobalRandom,
}

/// A variable of the environment with a path.
fn path_from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The folder for our files, by the custom of the system.
pub fn our_folder() -> PathBuf {
    let home = || path_from_env("HOME").unwrap_or_default();
    let data = if cfg!(windows) {
        path_from_env("APPDATA").unwrap_or_default()
    } else if cfg!(target_os = "macos") {
        home().join("Library/Application Support")
    } else {
        path_from_env("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share"))
    };
    data.join("h4r")
}

impl Saves {
    /// The usual folder; `H4_SAVES` overrides it.
    pub fn usual() -> Saves {
        Saves::in_folder(path_from_env("H4_SAVES").unwrap_or_else(|| our_folder().join("saves")))
    }

    pub fn in_folder(folder: PathBuf) -> Saves {
        Saves { folder }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.join(format!("{name}.{EXTENSION}"))
    }

    pub fn exists(&self, name: &str) -> bool {
        self.path(name).exists()
    }

    /// The saved games, the latest first. Only the beginning of each file is read. What isn't
    /// a game of ours is in the list too, with the reason.
    pub fn list(&self) -> Vec<Entry> {
        let Ok(files) = std::fs::read_dir(&self.folder) else {
            return Vec::new(); // nothing has been saved yet
        };
        let mut entries: Vec<Entry> = files.filter_map(|file| entry(&file.ok()?.path())).collect();
        entries.sort_by(|a, b| b.written.cmp(&a.written).then(a.name.cmp(&b.name)));
        entries
    }

    pub fn write(&self, name: &str, now: &Now) -> Result<(), String> {
        let part = self.write_part(name, now)?;
        rename(&part, &self.path(name))
    }

    /// Save the beginning of a turn; what was saved so before becomes the last turn.
    pub fn write_turn(&self, now: &Now) -> Result<(), String> {
        // first of all the new file: if the disk is full, both old ones stay
        let part = self.write_part(THIS_TURN, now)?;
        if self.exists(THIS_TURN) {
            rename(&self.path(THIS_TURN), &self.path(LAST_TURN))?;
        }
        rename(&part, &self.path(THIS_TURN))
    }

    /// Write a game beside its place. Only a finished file is renamed to it, so that a failure
    /// halfway doesn't destroy the older save.
    fn write_part(&self, name: &str, now: &Now) -> Result<PathBuf, String> {
        // the game may be started from another folder next time
        let map = std::fs::canonicalize(now.map).map_or(now.map.to_string(), |p| p.to_string_lossy().into_owned());
        let text = SavedGame::new(map, now.state.clone(), now.rng).to_file(now.map_name)?;
        std::fs::create_dir_all(&self.folder).map_err(|e| format!("{}: {e}", self.folder.display()))?;
        let part = self.path(name).with_extension("part");
        std::fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
        Ok(part)
    }

    pub fn delete(&self, name: &str) -> Result<(), String> {
        let path = self.path(name);
        std::fs::remove_file(&path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

fn rename(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::rename(from, to).map_err(|e| format!("{}: {e}", to.display()))
}

pub fn read(path: &Path) -> Result<SavedGame, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    SavedGame::from_file(&text)
}

/// Whether a player may call a game so, or why not.
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("the game needs a name");
    }
    if name.starts_with(' ') || name.ends_with(' ') {
        return Err("the name can't begin or end with a space");
    }
    if name.chars().count() > LONGEST_NAME {
        return Err("the name is too long");
    }
    if !name.chars().all(can_be_in_name) {
        return Err("the name has characters that files can't have");
    }
    // these are overwritten without asking; small and large letters are the same to some systems
    if [QUICK, THIS_TURN, LAST_TURN].contains(&name.to_lowercase().as_str()) {
        return Err("the game itself saves under this name");
    }
    Ok(())
}

pub fn can_be_in_name(c: char) -> bool {
    // what the game's fonts can't show can't be typed either
    !c.is_control() && !FORBIDDEN.contains(c) && h4_formats::cp1251::encode_char(c).is_some()
}

/// What the list tells about a file; `None` if it has nothing to do there.
fn entry(path: &Path) -> Option<Entry> {
    if path.extension()? != EXTENSION || !path.is_file() {
        return None;
    }
    let Some(name) = path.file_stem()?.to_str() else {
        log::warn!("{}: skipped, a strange name", path.display());
        return None;
    };
    let written = path.metadata().and_then(|m| m.modified()).ok();
    let about = heading(path).inspect_err(|e| log::info!("{}: {e}", path.display()));
    Some(Entry { name: name.to_string(), written, about })
}

fn heading(path: &Path) -> Result<Heading, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let mut line = Vec::new();
    let mut beginning = BufReader::new(file).take(LONGEST_HEADING);
    beginning.read_until(b'\n', &mut line).map_err(|e| e.to_string())?;
    let found = std::str::from_utf8(&line).ok().and_then(Heading::from_line);
    if let Some(heading) = found {
        heading.check(size - line.len() as u64)?;
        return Ok(heading);
    }
    // one of the first saves, or not a game at all: everything has to be read
    let saved = read(path)?;
    let map = Path::new(&saved.map).file_stem().map_or(String::new(), |stem| stem.to_string_lossy().into_owned());
    Ok(saved.heading(&map, size))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder for one test, empty at the beginning.
    pub fn saves_for(test: &str) -> Saves {
        let folder = std::env::temp_dir().join(format!("h4r-saves-{}-{test}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        Saves::in_folder(folder)
    }

    pub fn write(saves: &Saves, name: &str, day: u32) {
        let state = GameState { day, ..GameState::new(h4_state::map::AdventureMap::new(4, 1), Vec::new()) };
        saves.write(name, &Now { map: "no such.h4c", map_name: "За озером", state: &state, rng: &GlobalRandom::new(1) }).unwrap();
    }

    fn days(saves: &Saves) -> Vec<(String, Option<u32>)> {
        let mut found: Vec<_> = saves.list().into_iter().map(|e| (e.name, e.about.ok().map(|h| h.day))).collect();
        found.sort(); // files written at once may have the same time
        found
    }

    #[test]
    fn saves_are_listed_by_their_headings() {
        let saves = saves_for("headings");
        assert!(saves.list().is_empty(), "no folder yet");
        write(&saves, "Мой бой", 7);
        let list = saves.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Мой бой");
        assert_eq!(list[0].about.as_ref().unwrap().map_name, "За озером");
        assert_eq!(read(&saves.path("Мой бой")).unwrap().state.day, 7);
        saves.delete("Мой бой").unwrap();
        assert!(saves.list().is_empty());
        std::fs::remove_dir_all(&saves.folder).unwrap();
    }

    #[test]
    fn old_damaged_and_strange_files_do_no_harm() {
        let saves = saves_for("damaged");
        write(&saves, "good", 3);
        let text = std::fs::read_to_string(saves.path("good")).unwrap();
        let (first, game) = text.split_once('\n').unwrap();
        let put = |name: &str, text: &str| std::fs::write(saves.path(name), text).unwrap();
        put("without heading", game);
        put("cut", &text[..text.len() - 9]);
        put("empty", "");
        put("not a game", "{}");
        put("another version", &format!("{}\n{game}", first.replace("\"version\":", "\"version\":9")));
        std::fs::write(saves.path("no text"), [0xff; 50]).unwrap();
        std::fs::write(saves.folder.join("notes.txt"), "not ours").unwrap();
        let day = |name: &str, day| (name.to_string(), day);
        let expected = [
            day("another version", None),
            day("cut", None),
            day("empty", None),
            day("good", Some(3)),
            day("no text", None),
            day("not a game", None),
            day("without heading", Some(3)),
        ];
        assert_eq!(days(&saves), expected);
        assert!(read(&saves.path("cut")).is_err());
        std::fs::remove_dir_all(&saves.folder).unwrap();
    }

    #[test]
    fn a_turn_is_kept_until_the_one_after_the_next() {
        let saves = saves_for("turns");
        write(&saves, "mine", 1);
        for day in 1..=3 {
            let state = GameState { day, ..GameState::new(h4_state::map::AdventureMap::new(4, 1), Vec::new()) };
            saves.write_turn(&Now { map: "", map_name: "", state: &state, rng: &GlobalRandom::new(1) }).unwrap();
        }
        let expected = [(THIS_TURN, 3), (LAST_TURN, 2), ("mine", 1)].map(|(name, day)| (name.to_string(), Some(day)));
        assert_eq!(days(&saves), expected);
        std::fs::remove_dir_all(&saves.folder).unwrap();
    }

    #[test]
    fn names_stay_in_the_folder() {
        for good in ["a", "За озером 2", "day 7 - before the siege"] {
            assert_eq!(check_name(good), Ok(()), "{good}");
        }
        for bad in ["", " a", "a ", "../a", "a/b", "a\\b", "C:a", "a.b", "a\nb", "Quick", "autosave", "漢"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        assert!(check_name(&"я".repeat(LONGEST_NAME)).is_ok());
        assert!(check_name(&"я".repeat(LONGEST_NAME + 1)).is_err());
    }
}
