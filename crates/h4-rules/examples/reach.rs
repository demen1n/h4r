//! How much of the maps an army on foot can come to, and what passages add to it. Armies in
//! the way don't count, nor does the number of days.
//!
//! For each map with a difference: the objects that can be entered from the towns and armies of
//! any player if rivers stopped nobody, on foot, and on foot and through passages
//! ([`h4_rules::passages`]). Then the pairs of players who can't come to each other.
//!
//! usage: cargo run --release -p h4-rules --example reach -- [folder with maps]

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use h4_formats::adv_object::ObjectModel;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::map::MapFile;
use h4_formats::table::Table;
use h4_rules::movement::DIRECTIONS;
use h4_rules::new_game::{self, Footprint, GameSetup};
use h4_rules::passages;
use h4_rules::placement::{place_random_objects, Setup};
use h4_rules::random::GlobalRandom;
use h4_rules::tables::Tables;
use h4_state::map::{terrain, Content, ObjectId};
use h4_state::{Color, GameState, Pos};

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read the maps folder").flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("h4c")) {
            out.push(path);
        }
    }
}

/// What an army may use on its way.
#[derive(Clone, Copy, PartialEq)]
enum Travels {
    /// Every river is dry.
    AcrossRivers,
    OnFoot,
    ThroughPassages,
}

/// Where the towns and armies of these players can come to.
fn reach(state: &GameState, players: &[Color], travels: Travels) -> HashSet<Pos> {
    let walkable = |at: Pos| {
        let tile = state.map.tile(at);
        let ford = |t: &h4_state::map::Tile| travels == Travels::AcrossRivers && t.terrain == terrain::RIVER;
        tile.is_some_and(|t| t.is_walkable() || t.inside && !t.blocked && ford(t))
    };
    let mut ways: HashMap<Pos, Vec<Pos>> = HashMap::new();
    if travels == Travels::ThroughPassages {
        for object in state.objects.iter().filter(|o| matches!(o.content, Content::Passage { .. })) {
            let exits = passages::exits(state, object.id);
            let out = exits.into_iter().filter_map(|id| state.object(id)).flat_map(|o| &o.doors).map(|d| d.outside);
            let out: Vec<Pos> = out.collect();
            for door in &object.doors {
                ways.entry(door.outside).or_default().extend(&out);
            }
        }
    }
    let own = |owner: Option<Color>| owner.is_some_and(|color| players.contains(&color));
    let armies = state.armies.iter().filter(|a| own(a.owner) && a.garrison_of.is_none()).map(|a| a.at);
    let towns = state.objects.iter().filter(|o| own(o.owner) && matches!(o.content, Content::Town(_)));
    let mut open: Vec<Pos> = armies.chain(towns.flat_map(|o| &o.doors).map(|d| d.outside).filter(|&at| walkable(at))).collect();
    let mut seen: HashSet<Pos> = open.iter().copied().collect();
    while let Some(at) = open.pop() {
        let beside = DIRECTIONS.iter().map(|(row, col)| Pos { row: at.row + row, col: at.col + col, ..at });
        for next in beside.chain(ways.get(&at).into_iter().flatten().copied()) {
            if walkable(next) && seen.insert(next) {
                open.push(next);
            }
        }
    }
    seen
}

/// The objects that can be entered there, passages aside.
fn entered(state: &GameState, reached: &HashSet<Pos>) -> HashSet<ObjectId> {
    let counts = state.objects.iter().filter(|o| !matches!(o.content, Content::Passage { .. }));
    counts.filter(|o| o.doors.iter().any(|d| reached.contains(&d.outside))).map(|o| o.id).collect()
}

fn main() {
    let data = data_dir(None);
    let maps = std::env::args().nth(1).map_or_else(|| data.parent().expect("the game's folder").join("maps"), PathBuf::from);
    let res = Resources::open(&data).expect("game data");
    let table = |name: &str| Table::read(&res.read(&format!("table.{name}.h4d")).map_err(|e| e.to_string())?, name).map_err(|e| e.to_string());
    let tables = Tables::load(table).expect("tables");
    let mut models: HashMap<String, Option<Footprint>> = HashMap::new();
    let mut files = Vec::new();
    collect(&maps, &mut files);
    files.sort();
    const WAYS: [Travels; 3] = [Travels::AcrossRivers, Travels::OnFoot, Travels::ThroughPassages];
    let mut behind_rivers = 0;
    let (mut objects, mut all, mut parted, mut pairs) = ([0; 3], 0, [0; 3], 0);
    for file in &files {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let map = MapFile::read(&std::fs::read(file).expect("read the map"), &name).expect("a map");
        let mut rng = GlobalRandom::new(1);
        let placements = place_random_objects(&map, &tables, &Setup::from_header(&map.header, 1), &mut rng);
        let footprint = |model: &str| {
            let read = || ObjectModel::read(&res.read(&format!("adv_object.{model}.h4d")).ok()?).ok().map(|m| Footprint::of(&m));
            models.entry(model.to_string()).or_insert_with(read).clone()
        };
        let state = new_game::from_map(&map, &placements, &GameSetup::default(), &tables, &mut rng, footprint).expect("a game");
        let colors: Vec<Color> = state.players.iter().map(|p| p.color).collect();
        let found = WAYS.map(|ways| entered(&state, &reach(&state, &colors, ways)));
        // what only rivers keep people from, and still keeps them from with all passages
        let cut_off = found[0].difference(&found[2]).count();
        behind_rivers += cut_off;
        let found = found.map(|objects| objects.len());
        // who can come to whom
        let mut apart = [0; 3];
        for (i, &a) in colors.iter().enumerate() {
            let from = WAYS.map(|ways| reach(&state, &[a], ways));
            for &b in &colors[i + 1..] {
                pairs += 1;
                let homes = WAYS.map(|ways| reach(&state, &[b], ways));
                for ((apart, from), homes) in apart.iter_mut().zip(&from).zip(&homes) {
                    *apart += usize::from(from.is_disjoint(homes));
                }
            }
        }
        if found.iter().any(|&n| n != found[0]) || apart.iter().any(|&n| n != apart[0]) {
            println!("{name}: {} objects across rivers, {} on foot, {} through passages ({cut_off} behind rivers); pairs apart {apart:?}", found[0], found[1], found[2]);
        }
        all += state.objects.iter().filter(|o| !o.doors.is_empty() && !matches!(o.content, Content::Passage { .. })).count();
        for i in 0..WAYS.len() {
            objects[i] += found[i];
            parted[i] += apart[i];
        }
    }
    println!("\n{} maps, {all} objects to enter: {} if rivers stopped nobody, {} on foot, {} through passages", files.len(), objects[0], objects[1], objects[2]);
    println!("{behind_rivers} are behind rivers that no passage crosses");
    println!("of {pairs} pairs of players {} can't come together if rivers stopped nobody, {} on foot, {} through passages", parted[0], parted[1], parted[2]);
}
