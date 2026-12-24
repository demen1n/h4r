//! Draw text with every font of the game into a PNG.
//!
//! usage: draw_text <out.png> [text] [data dir]

use h4_formats::archive::{data_dir, Resources};
use h4_formats::font::{opacity, Font};
use h4_formats::{cp1251, png};

const WIDTH: i32 = 900;
const PAPER: [u8; 3] = [214, 190, 150];
const INK: [u8; 3] = [60, 20, 10];
const SHADOW: [u8; 3] = [255, 245, 220];

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("usage: draw_text <out.png> [text] [data dir]");
    let text = args.next().unwrap_or("Съешь же ещё этих мягких французских булок, да выпей чаю. Heroes IV: 0123456789 «№—»".into());
    let res = Resources::open(data_dir(args.next())).unwrap();

    let mut names: Vec<String> = res.names().filter(|n| n.to_lowercase().starts_with("font.")).map(String::from).collect();
    names.sort();
    let mut picture = Vec::new(); // rows of WIDTH pixels, RGB
    for name in &names {
        let font = Font::read(&res.read(name).unwrap()).unwrap();
        let line = format!("{}: {text}", name.trim_start_matches("font.").trim_end_matches(".h4d"));
        for line in font.wrap(&cp1251::encode(&line), WIDTH - 20).lines {
            let top = picture.len() as i32 / WIDTH;
            picture.resize(picture.len() + (WIDTH * font.line_height) as usize, PAPER);
            for (index, x) in font.positions(&line) {
                let g = &font.glyphs[index];
                for (i, &p) in g.pixels.iter().enumerate() {
                    let (px, py) = (10 + x + i as i32 % g.width, top + i as i32 / g.width);
                    if (0..WIDTH).contains(&px) && py < top + font.line_height {
                        let pixel = &mut picture[(py * WIDTH + px) as usize];
                        blend(pixel, SHADOW, opacity(p & 15));
                        blend(pixel, INK, opacity(p >> 4));
                    }
                }
            }
        }
        picture.resize(picture.len() + (WIDTH * 6) as usize, PAPER);
    }
    let rgba: Vec<u8> = picture.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect();
    let height = picture.len() as u32 / WIDTH as u32;
    std::fs::write(&out, png::encode_rgba(WIDTH as u32, height, &rgba)).unwrap();
    println!("{} fonts -> {out}", names.len());
}

fn blend(under: &mut [u8; 3], color: [u8; 3], alpha: u8) {
    for (u, c) in under.iter_mut().zip(color) {
        *u = ((*u as u32 * (255 - alpha as u32) + c as u32 * alpha as u32) / 255) as u8;
    }
}
