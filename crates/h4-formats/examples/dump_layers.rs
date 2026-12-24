//! List the layers of an interface resource (`layers.*`) with their places, and draw them
//! into a PNG: all of them on top of each other, or only the named ones.
//!
//! usage: dump_layers <name, such as combat.1024> [out.png [layer name]...]

use h4_formats::archive::{data_dir, Resources};
use h4_formats::png;
use h4_formats::sprite::{read_bitmap_group, Layer};

fn main() {
    let mut args = std::env::args().skip(1);
    let name = args.next().expect("usage: dump_layers <name> [out.png [layer name]...]");
    let out = args.next();
    let wanted: Vec<String> = args.collect();
    let res = Resources::open(data_dir(None)).unwrap();
    let layers = read_bitmap_group(&res.read(&format!("layers.{name}.h4d")).unwrap()).unwrap();
    for l in &layers {
        let r = l.rect;
        println!("{:30} {:5},{:<5} {}x{}", l.name, r.left, r.top, r.width(), r.height());
    }
    let Some(out) = out else { return };
    let shown: Vec<&Layer> = layers.iter().filter(|l| wanted.is_empty() || wanted.contains(&l.name)).collect();
    let area = shown.iter().map(|l| l.rect).reduce(|a, b| a.union(&b)).expect("no such layers");
    // on a loud background, to tell what is transparent
    let mut canvas = [255, 0, 255, 255].repeat((area.width() * area.height()) as usize);
    for l in &shown {
        l.draw_onto(&mut canvas, area);
    }
    std::fs::write(&out, png::encode_rgba(area.width() as u32, area.height() as u32, &canvas)).unwrap();
}
