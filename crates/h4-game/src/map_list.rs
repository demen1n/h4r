//! The maps one can choose from: every single map in the game's `maps` folder and the folders
//! in it. Only the beginning of each file is read.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use h4_formats::map::MapHeader;

/// A line of the list.
#[derive(Debug, Clone)]
pub struct MapEntry {
    pub path: PathBuf,
    /// As the map calls itself, or like its file.
    pub title: String,
    pub header: MapHeader,
}

/// The columns of the list: it can be sorted by each of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Size,
    Difficulty,
    /// All players.
    Players,
    /// Those that people can play.
    Humans,
    Allies,
    /// Which expansion the map needs.
    Kind,
}

impl Column {
    /// For scripts: `name`, `size`, `difficulty`, `players`, `humans`, `allies`, `kind`.
    pub fn parse(s: &str) -> Option<Column> {
        Some(match s {
            "name" => Column::Name,
            "size" => Column::Size,
            "difficulty" => Column::Difficulty,
            "players" => Column::Players,
            "humans" => Column::Humans,
            "allies" => Column::Allies,
            "kind" => Column::Kind,
            _ => return None,
        })
    }
}

impl MapEntry {
    pub fn read(path: PathBuf) -> Result<MapEntry, String> {
        let file = std::fs::File::open(&path).map_err(|e| e.to_string())?;
        let header = MapHeader::read_file(file).map_err(|e| e.to_string())?;
        let title = match header.name.trim() {
            "" => path.file_stem().map_or(String::new(), |name| name.to_string_lossy().into_owned()),
            name => name.to_string(),
        };
        Ok(MapEntry { path, title, header })
    }

    /// The letters the game shows for the size (`3b2040`).
    pub fn size_name(&self) -> &'static str {
        match self.header.size {
            0..=76 => "S",
            77..=152 => "M",
            153..=228 => "L",
            _ => "XL",
        }
    }

    pub fn players(&self) -> usize {
        self.header.players.len()
    }

    /// How many colors people can play.
    pub fn humans(&self) -> usize {
        self.header.players.iter().filter(|player| player.playable).count()
    }

    /// The teams in which a person can play; the game counts only these (`37a320`).
    pub fn teams(&self) -> usize {
        let in_team = |team: u8, color: u8| team & (1 << color) != 0;
        self.header.teams.iter().filter(|&&team| self.header.players.iter().any(|p| p.playable && in_team(team, p.color))).count()
    }

    fn compare(&self, other: &MapEntry, column: Column) -> Ordering {
        let number = |entry: &MapEntry| match column {
            Column::Name => 0,
            Column::Size => usize::from(entry.header.size),
            Column::Difficulty => usize::from(entry.header.difficulty),
            Column::Players => entry.players(),
            Column::Humans => entry.humans(),
            Column::Allies => entry.teams(),
            Column::Kind => usize::from(entry.header.expansion) * 2 + usize::from(entry.header.multiplayer),
        };
        number(self).cmp(&number(other))
    }

    /// Among equals the order of the alphabet, and for two maps with one name that of the files.
    fn by_name(&self, other: &MapEntry) -> Ordering {
        let name = |entry: &MapEntry| entry.title.to_lowercase();
        name(self).cmp(&name(other)).then_with(|| self.path.cmp(&other.path))
    }
}

/// `backwards` turns the column around, not the names within it.
pub fn sort(maps: &mut [MapEntry], column: Column, backwards: bool) {
    maps.sort_by(|a, b| {
        let by_name = a.by_name(b);
        let order = if column == Column::Name { by_name } else { a.compare(b, column) };
        (if backwards { order.reverse() } else { order }).then(by_name)
    });
}

/// Every map of the folder that can be read. Campaigns, which are files of the same kind, and
/// broken files are only named in the log.
pub fn read(folder: &Path) -> Vec<MapEntry> {
    let mut files = Vec::new();
    collect(folder, &mut files, 3);
    files.into_iter().filter_map(|path| {
        let name = path.display().to_string();
        MapEntry::read(path).inspect_err(|e| log::info!("{name}: not in the list of maps: {e}")).ok()
    }).collect()
}

/// `depth` keeps a folder that links to itself from going on forever.
fn collect(folder: &Path, files: &mut Vec<PathBuf>, depth: usize) {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) => return log::warn!("{}: {e}", folder.display()),
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            if depth > 0 {
                collect(&path, files, depth - 1);
            }
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("h4c")) {
            files.push(path);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use h4_formats::map::PlayerSlot;

    /// A map that exists only here. `playable`: which of its colors people can play.
    pub fn entry(title: &str, size: u16, playable: &[bool], teams: &[u8]) -> MapEntry {
        let player = |(color, &playable): (usize, &bool)| PlayerSlot { color: color as u8, playable, unknown: 0, town_types: 0x3f };
        let header = MapHeader {
            version: 29,
            expansion: 0,
            size,
            levels: 1,
            terrain_seed: 0,
            players: playable.iter().enumerate().map(player).collect(),
            name: title.into(),
            difficulty: 1,
            description: String::new(),
            teams: teams.to_vec(),
            loss_text: None,
            victory_text: None,
            standard_victory: true,
            cut_scenes: [None, None],
            notes: String::new(),
            multiplayer: false,
        };
        MapEntry { path: format!("{title}.h4c").into(), title: title.into(), header }
    }

    fn titles(maps: &[MapEntry]) -> Vec<&str> {
        maps.iter().map(|map| map.title.as_str()).collect()
    }

    #[test]
    fn maps_are_sorted_by_any_column_and_then_by_name() {
        let mut maps = vec![entry("b", 152, &[true], &[1]), entry("В", 304, &[true, true], &[1, 2]), entry("A", 152, &[true, true, false], &[3, 4])];
        sort(&mut maps, Column::Name, false);
        assert_eq!(titles(&maps), ["A", "b", "В"]);
        sort(&mut maps, Column::Size, true);
        assert_eq!(titles(&maps), ["В", "A", "b"]);
        sort(&mut maps, Column::Humans, false);
        assert_eq!(titles(&maps), ["b", "A", "В"]);
        let counts: Vec<_> = maps.iter().map(|map| (map.players(), map.humans(), map.teams(), map.size_name())).collect();
        assert_eq!(counts, [(1, 1, 1, "M"), (3, 2, 1, "M"), (2, 2, 2, "XL")]);
    }

    #[test]
    fn broken_files_are_left_out() {
        let folder = std::env::temp_dir().join(format!("h4r-maps-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("more")).unwrap();
        for (file, content) in [("empty.h4c", &b""[..]), ("campaign.H4C", b"H4CAMPAIGN\x16\0\0\0\x01"), ("more/text.h4c", b"no map"), ("notes.txt", b"")] {
            std::fs::write(folder.join(file), content).unwrap();
        }
        assert!(read(&folder).is_empty());
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(read(&folder).is_empty(), "no folder at all");
    }

    /// The maps of the game itself, and how long the list takes to appear.
    #[test]
    fn the_games_maps_are_listed_quickly() {
        let folder = h4_formats::archive::data_dir(None).with_file_name("maps");
        if !folder.is_dir() {
            println!("skipped: no game data");
            return;
        }
        let begin = std::time::Instant::now();
        let maps = read(&folder);
        println!("{} maps in {:?}", maps.len(), begin.elapsed());
        assert!(maps.iter().all(|map| !map.title.is_empty() && map.humans() > 0));
        assert!(maps.iter().any(|map| map.path.ends_with("Beyond the lake.h4c")));
    }
}
