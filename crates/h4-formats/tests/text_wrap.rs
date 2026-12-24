//! Text widths and line breaks against answers of the original exe
//! (`tools/testbench/text_wrap.py`, made-up fonts).

use h4_formats::font::{Font, Glyph};

const VECTORS: &str = include_str!("fixtures/text_wrap.tsv");

fn text(hex: &str) -> Vec<u8> {
    if hex == "-" {
        return Vec::new();
    }
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

fn font(first: &str, glyphs: &[&str]) -> Font {
    let glyph = |s: &&str| {
        let v: Vec<i32> = s.split(',').map(|v| v.parse().unwrap()).collect();
        Glyph { width: v[0], height: 0, before: v[1], after: v[2], pixels: Vec::new() }
    };
    let glyphs = glyphs.iter().map(glyph).collect();
    Font { first: first.parse().unwrap(), line_height: 10, unknown: 0, baseline: 8, glyphs }
}

#[test]
fn matches_the_original() {
    let mut current = None;
    let mut checked = 0;
    for (n, line) in VECTORS.lines().enumerate().filter(|(_, l)| !l.starts_with('#')) {
        let fields: Vec<&str> = line.split(' ').collect();
        if fields[0] == "F" {
            current = Some(font(fields[1], &fields[2..]));
            continue;
        }
        let font = current.as_ref().expect("a font comes first");
        if fields[0] == "W" {
            assert_eq!(font.width(&text(fields[1])).to_string(), fields[2], "line {}", n + 1);
        } else {
            let got = font.wrap(&text(fields[2]), fields[1].parse().unwrap());
            let want: Vec<Vec<u8>> = fields[4..].iter().map(|l| text(l)).collect();
            assert_eq!((got.width.to_string().as_str(), got.lines), (fields[3], want), "line {}", n + 1);
        }
        checked += 1;
    }
    assert!(checked > 1000, "only {checked} vectors");
}
