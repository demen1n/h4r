//! Count the five extra bytes of every combat object by resolved type.
//!
//! The battlefield turns two of them into cell flags (RVA `183720`):
//! `attributes[3]` sets bit 0x01, `attributes[4]` sets bit 0x20 ("the line of
//! fire passes an obstacle"). See `decomp/shooting.md`.
use std::collections::BTreeMap;

use h4_formats::archive::{data_dir, Resources};
use h4_formats::combat_object::{CombatObject, OBSTACLE_TYPE_NAMES};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let res = Resources::open(data_dir(std::env::args().nth(1)))?;
    let names: Vec<String> = res
        .names()
        .filter(|n| n.starts_with("combat_object."))
        .map(str::to_owned)
        .collect();
    // (type name, attributes, flag) -> count
    let mut seen: BTreeMap<(String, [u8; 5], u8), usize> = BTreeMap::new();
    for name in names {
        let model = CombatObject::read(&res.read(&name)?)?;
        let ty = model.header.resolved_type();
        let ty_name = OBSTACLE_TYPE_NAMES.get(usize::from(ty)).copied().unwrap_or("?");
        *seen
            .entry((ty_name.to_owned(), model.header.attributes, model.header.flag))
            .or_default() += 1;
    }
    println!("type             attributes        flag  count");
    for ((ty, attributes, flag), count) in seen {
        println!("{ty:16} {attributes:?}  {flag:4}  {count}");
    }
    Ok(())
}
