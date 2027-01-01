//! Draw every `castle.*` (the walls, towers and gates of a siege) into PNG files.
//!
//! `cargo run --release --example dump_castles -- [data dir] [out dir]`

use h4_formats::archive::{data_dir, Resources};
use h4_formats::castle::{CastleLayout, UNITS_PER_CELL};
use h4_formats::combat_object::CombatObject;
use h4_formats::png;
use h4_formats::sprite::{Layer, Rect};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let resources = Resources::open(data_dir(args.next()))?;
    let out = std::path::PathBuf::from(args.next().unwrap_or_else(|| "castles".into()));
    std::fs::create_dir_all(&out)?;

    let mut names: Vec<_> = resources.names().filter(|n| n.to_lowercase().starts_with("castle.")).collect();
    names.sort();
    for name in names {
        let castle = CastleLayout::read(&resources.read(name)?)?;
        // Our own order, from far to near by the lower corner of the model; the ground first.
        let mut parts = Vec::new();
        for part in &castle.parts {
            let object = CombatObject::read(&resources.read(&format!("combat_object.{}.h4d", part.model))?)?;
            let [width, height] = object.header.properties.map(i32::from);
            let (x, y) = part.position;
            let near = x + y + (width + height) * UNITS_PER_CELL;
            parts.push((!part.model.ends_with(".ground"), near, (x, y), object));
        }
        parts.sort_by_key(|(standing, near, ..)| (*standing, *near));

        // A cell is a 32x16 diamond, so a sixteenth of a cell is 1 pixel across and 1/2 down.
        let mut layers: Vec<Layer> = Vec::new();
        for (_, _, (x, y), object) in &parts {
            let corner = (y - x + object.image.offset.0, (x + y) / 2 + object.image.offset.1);
            for layer in object.image.shadows.iter().take(1).chain(&object.image.base).chain(object.image.frames.first()) {
                let mut layer = layer.clone();
                let r = layer.rect;
                layer.rect = Rect {
                    left: r.left + corner.0,
                    right: r.right + corner.0,
                    top: r.top + corner.1,
                    bottom: r.bottom + corner.1,
                };
                layers.push(layer);
            }
        }
        let Some(area) = layers.iter().filter(|l| !l.is_empty()).map(|l| l.rect).reduce(|a, b| a.union(&b)) else {
            println!("{name}: nothing to draw");
            continue;
        };
        let mut canvas = vec![0; (area.width() * area.height() * 4) as usize];
        for layer in &layers {
            layer.draw_onto(&mut canvas, area);
        }
        // Names come from the archive: drop path separators so a file can't land outside `out`.
        let path = out.join(format!("{}.png", name.replace(['/', '\\'], "_")));
        std::fs::write(&path, png::encode_rgba(area.width() as u32, area.height() as u32, &canvas))?;
        println!("{name}: {} parts -> {}", castle.parts.len(), path.display());
    }
    Ok(())
}
