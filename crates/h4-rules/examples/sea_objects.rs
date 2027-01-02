//! What stands in the water on the maps of the game, and whether a ship can come to it.
//!
//! For every kind of object: how many are in the water, on how many maps, how many of them a
//! ship can enter (a door of the model with navigable water before it), and how many the rules
//! know nothing about ([`Content::Plain`]).
//!
//! usage: cargo run --release -p h4-rules --example sea_objects -- [folder with maps]

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use h4_formats::adv_object::ObjectModel;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::map::MapFile;
use h4_formats::map_body::ObjectKind;
use h4_formats::table::Table;
use h4_rules::new_game::{self, Footprint, GameSetup};
use h4_rules::placement::{place_random_objects, Setup};
use h4_rules::random::GlobalRandom;
use h4_rules::tables::Tables;
use h4_state::map::{Content, Tile};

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

#[derive(Default)]
struct Count {
    maps: BTreeSet<String>,
    all: usize,
    open: usize,
    plain: usize,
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
    let mut counts: BTreeMap<String, Count> = BTreeMap::new();
    for file in &files {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let map = MapFile::read(&std::fs::read(file).expect("read the map"), &name).expect("a map");
        let mut rng = GlobalRandom::new(1);
        let placements = place_random_objects(&map, &tables, &Setup::from_header(&map.header, 1), &mut rng);
        let mut footprint = |model: &str| {
            let read = || ObjectModel::read(&res.read(&format!("adv_object.{model}.h4d")).ok()?).ok().map(|m| Footprint::of(&m));
            models.entry(model.to_string()).or_insert_with(read).clone()
        };
        let state = new_game::from_map(&map, &placements, &GameSetup::default(), &tables, &mut rng, &mut footprint).expect("a game");
        for object in state.objects.iter().filter(|o| !matches!(o.type_name.as_str(), "decorative" | "bridge")) {
            if !state.map.tile(object.at).is_some_and(Tile::is_open_water) {
                continue;
            }
            // objects that do nothing have no doors in the state, so look at the model
            let doors = footprint(&object.model).map_or(Vec::new(), |f| f.doors(object.at));
            let open = doors.iter().any(|d| state.map.tile(d.outside).is_some_and(Tile::is_navigable));
            let major = match &map.body.as_ref().expect("objects").objects[object.map_index.expect("from the map")].kind {
                ObjectKind::Placed(p) => p.major.clone(),
                ObjectKind::Army { .. } => String::new(),
            };
            let count = counts.entry(format!("{} {major}", object.type_name)).or_default();
            count.maps.insert(name.to_string());
            count.all += 1;
            count.open += usize::from(open);
            count.plain += usize::from(object.content == Content::Plain);
            if !open {
                println!("no way in: {name}: {} {major} ({}) at {:?}", object.type_name, object.model, object.at);
            }
        }
    }
    println!("{:45} {:>5} {:>5} {:>6} {:>6}", "", "all", "maps", "open", "plain");
    let mut counts: Vec<(String, Count)> = counts.into_iter().collect();
    counts.sort_by_key(|(_, c)| std::cmp::Reverse(c.all));
    for (kind, c) in counts {
        println!("{kind:45} {:5} {:5} {:6} {:6}", c.all, c.maps.len(), c.open, c.plain);
    }
}
