//! The passages of maps: gateways, teleporters, tunnels to the underground, ferries and
//! whirlpools (those are for ships). For each map, how many of each group there are; at the end the
//! totals. A group is what one can travel within: the gateways or teleporters of one kind.
//!
//! usage: cargo run --release --example list_passages -- <map.h4c or folder>

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use h4_formats::map::MapFile;
use h4_formats::map_body::ObjectKind;

const PASSAGES: [&str; 6] = ["ferry", "gateway", "subterranean_gate", "teleporter_entrance", "teleporter_exit", "whirlpool"];

fn collect(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).expect("read the folder").flatten() {
            collect(&entry.path(), out);
        }
    } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("h4c")) {
        out.push(path.to_path_buf());
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: list_passages <map.h4c or folder>");
    let mut files = Vec::new();
    collect(Path::new(&path), &mut files);
    files.sort();
    // (type, kind) -> how many objects, on how many maps, and the most on one map
    let mut totals: BTreeMap<(String, String), (usize, usize, usize)> = BTreeMap::new();
    for file in &files {
        let name = file.file_stem().unwrap_or_default().to_string_lossy();
        let map = MapFile::read(&std::fs::read(file).expect("read the map"), &name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let body = map.body.as_ref().unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut groups: BTreeMap<(String, String), usize> = BTreeMap::new();
        for object in &body.objects {
            let ObjectKind::Placed(p) = &object.kind else { continue };
            if PASSAGES.contains(&p.type_name.as_str()) {
                *groups.entry((p.type_name.clone(), p.major.clone())).or_default() += 1;
            }
        }
        if !groups.is_empty() {
            let list: Vec<String> = groups.iter().map(|((kind, group), n)| format!("{kind} {group}: {n}")).collect();
            println!("{name}: {}", list.join(", "));
        }
        for (group, n) in groups {
            let total = totals.entry(group).or_default();
            *total = (total.0 + n, total.1 + 1, total.2.max(n));
        }
    }
    println!("\n{} maps", files.len());
    for ((kind, group), (objects, maps, most)) in totals {
        println!("{kind:20} {group:12} {objects:4} on {maps:3} maps, at most {most} on one");
    }
}
