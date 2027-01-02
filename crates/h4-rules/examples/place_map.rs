//! Place the random objects of one map and print what they became.
//!
//! usage: cargo run --release -p h4-rules --example place_map -- <map.h4c> [seed] [difficulty 0..4]

use h4_formats::archive::{data_dir, Resources};
use h4_formats::map::MapFile;
use h4_formats::map_body::ObjectKind;
use h4_formats::table::Table;
use h4_rules::creatures::TOWN_TYPES;
use h4_rules::placement::{place_random_objects, Placement, Setup, MATERIALS};
use h4_rules::random::GlobalRandom;
use h4_rules::tables::Tables;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: place_map <map.h4c> [seed] [difficulty]");
    let seed = args.next().map_or(1, |s| s.parse().expect("seed"));
    let difficulty = args.next().map_or(1, |s| s.parse().expect("difficulty"));

    let res = Resources::open(data_dir(None)).expect("game data");
    let table = |name: &str| Table::read(&res.read(&format!("table.{name}.h4d")).map_err(|e| e.to_string())?, name).map_err(|e| e.to_string());
    let tables = Tables::load(table).expect("tables");
    let by_id = &tables.creatures;
    let map = MapFile::read(&std::fs::read(&path).expect("read map"), &path).expect("map");
    let setup = Setup::from_header(&map.header, difficulty);
    let placed = place_random_objects(&map, &tables, &setup, &mut GlobalRandom::new(seed));

    let body = map.body.as_ref().expect("objects");
    for (o, result) in body.objects.iter().zip(&placed.objects) {
        let Some(result) = result else { continue };
        let label = match &o.kind {
            ObjectKind::Placed(p) => format!("{} {}", p.type_name, p.major),
            ObjectKind::Army { owner, .. } => format!("army of {owner}"),
        };
        let what = match result {
            Placement::Town { town_type, model } => format!("{} town ({model})", TOWN_TYPES[*town_type]),
            Placement::Monster { stacks } => {
                let s: Vec<String> = stacks.iter().map(|&(c, n)| format!("{n} {}", by_id[c].keyword)).collect();
                s.join(" + ")
            }
            Placement::Dwelling { creature, model } => format!("{} dwelling ({model})", by_id[*creature].keyword),
            Placement::MaterialPile { material, amount, .. } => format!("{amount} {}", MATERIALS[*material]),
            Placement::Chest { gold, .. } => format!("{gold} gold"),
            Placement::Wagon { potions, .. } => format!("{} potions", potions.len()),
            Placement::SeaFind { find, .. } => format!("{find:?}"),
            Placement::Campfire { gold, material, amount, .. } => format!("{gold} gold, {amount} {}", MATERIALS[*material]),
            Placement::WeeklyGenerator { material, amount, model, .. } => format!("{amount} {} a week ({model})", MATERIALS[*material]),
            Placement::Shrine { model, .. } => model.clone(),
            Placement::Temple { model, .. } => model.clone(),
            Placement::Teacher { model, .. } => model.clone(),
            Placement::Artifact { artifact, model } => format!("{} ({model})", h4_rules::artifacts::KEYWORDS[*artifact]),
        };
        println!("({:3},{:3}) L{} {:28} {}", o.x, o.y, o.level, label, what);
    }
    for (&i, army) in &placed.armies {
        let o = &body.objects[i];
        let mut members: Vec<String> =
            army.heroes.iter().flatten().map(|h| format!("{} ({})", h.name, h4_rules::heroes::CLASSES[h.class].keyword)).collect();
        members.extend(army.counts.iter().map(|(slot, n)| format!("stack {slot}: {n}")));
        println!("({:3},{:3}) L{} {:28} {}", o.x, o.y, o.level, "army", members.join(", "));
    }
}
