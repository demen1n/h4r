//! Save an animation (`animation.*`) as a PNG strip, one picture beside the other, or
//! check that all of them can be read.
//!
//! `cargo run --release --example dump_animation -- [name out.png]`, for instance
//! `animation.spell.stun.h4d stun.png`

use h4_formats::animation::Animation;
use h4_formats::archive::{data_dir, Resources};
use h4_formats::png;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let resources = Resources::open(data_dir(None))?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [name, out] = args.as_slice() {
        let animation = Animation::read(&resources.read(name)?)?;
        let area = animation.bounds().ok_or("no pictures")?;
        let (width, height) = (area.width() as usize, area.height() as usize);
        let count = animation.pictures.len();
        let mut strip = vec![0; 4 * width * count * height];
        for i in 0..count {
            for (y, row) in animation.picture(i, area).chunks(4 * width).enumerate() {
                let at = 4 * width * (y * count + i);
                strip[at..at + row.len()].copy_from_slice(row);
            }
        }
        std::fs::write(out, png::encode_rgba((width * count) as u32, height as u32, &strip))?;
        println!("{count} pictures, {} ms, steps {:?}", animation.milliseconds, animation.steps);
        return Ok(());
    }
    let (mut read, mut failed) = (0, 0);
    for name in resources.names().filter(|n| n.to_lowercase().starts_with("animation.")) {
        match resources.read(name).and_then(|data| Animation::read(&data)) {
            Ok(_) => read += 1,
            Err(e) => {
                failed += 1;
                println!("{name}: {e}");
            }
        }
    }
    println!("{read} read, {failed} failed");
    Ok(())
}
