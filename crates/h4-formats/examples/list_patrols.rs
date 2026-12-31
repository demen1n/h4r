//! What the maps tell armies and random monsters to do on their own: guard or wander, and how
//! far. Counts over all `.h4c` maps of a folder.
//!
//! usage: cargo run --release --example list_patrols -- <maps folder>

use std::collections::BTreeMap;

use h4_formats::map::MapFile;
use h4_formats::map_army::Stack;
use h4_formats::map_body::ObjectKind;

fn main() {
    let dir = std::env::args().nth(1).expect("usage: list_patrols <maps folder>");
    let mut counts = BTreeMap::new();
    for entry in std::fs::read_dir(&dir).expect("read the folder").flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "h4c") {
            continue;
        }
        let name = path.display().to_string();
        let map = MapFile::read(&std::fs::read(&path).expect("read map"), &name).unwrap_or_else(|e| panic!("{e}"));
        for o in &map.body.as_ref().unwrap_or_else(|e| panic!("{name}: {e}")).objects {
            let (who, patrol) = match &o.kind {
                ObjectKind::Army { owner, army, patrol, .. } => {
                    let heroes = army.stacks.iter().any(|s| matches!(s, Stack::Hero(_)));
                    let empty = army.stacks.iter().all(|s| matches!(s, Stack::Empty));
                    let whose = if *owner == 6 { "neutral" } else { "player's" };
                    let what = if empty { "empty army" } else if heroes { "army with heroes" } else { "army" };
                    (format!("{whose} {what}"), patrol)
                }
                ObjectKind::Placed(p) if p.type_name.ends_with("random_monster") => (p.type_name.clone(), &p.patrol),
                _ => continue,
            };
            let set = patrol.map_or("not set".to_string(), |p| format!("kind {}, radius {}", p.kind, p.radius));
            *counts.entry((who, set)).or_insert(0) += 1;
        }
    }
    for ((who, set), n) in counts {
        println!("{n:6}  {who:28} {set}");
    }
}
