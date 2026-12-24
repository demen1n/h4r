//! Where saved games lie. What is in them: `h4_rules::save`.

use std::path::{Path, PathBuf};

use h4_rules::random::GlobalRandom;
use h4_rules::save::SavedGame;
use h4_state::GameState;

/// The folder for our files, by the custom of the system; `H4_SAVES` overrides it.
fn folder() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(chosen) = var("H4_SAVES") {
        return chosen;
    }
    let home = || var("HOME").unwrap_or_default();
    let data = if cfg!(windows) {
        var("APPDATA").unwrap_or_default()
    } else if cfg!(target_os = "macos") {
        home().join("Library/Application Support")
    } else {
        var("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share"))
    };
    data.join("h4r").join("saves")
}

/// The one place to save to, until there is a window to choose.
pub fn quick() -> PathBuf {
    folder().join("quick.json")
}

/// The file is written beside and then renamed, so that a failure halfway doesn't destroy the
/// older save.
pub fn write(path: &Path, map: &str, state: &GameState, rng: &GlobalRandom) -> Result<(), String> {
    // the game may be started from another folder next time
    let map = std::fs::canonicalize(map).map_or(map.to_string(), |p| p.to_string_lossy().into_owned());
    let json = SavedGame::new(map, state.clone(), rng).to_json()?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let part = path.with_extension("part");
    std::fs::write(&part, json).map_err(|e| format!("{}: {e}", part.display()))?;
    std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn read(path: &Path) -> Result<SavedGame, String> {
    let json = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    SavedGame::from_json(&json)
}
