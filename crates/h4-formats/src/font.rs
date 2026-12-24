//! Bitmap fonts (`font.*.h4d`): glyph pictures, their widths, and breaking text into lines.
//!
//! Layout (the exe's reader is rva `31bc60`, one glyph `31b820`): u16 version (1), u8 code of
//! the first glyph, u8 line height, u8 (unknown), u8 baseline, u8 number of glyphs. A glyph is
//! i32 width, height, space before and space after it, then `width * height` bytes. Each byte
//! holds two 4-bit opacities: the letter in the high half, its shadow in the low half.
//!
//! Text is cp1251 bytes, as in the game's tables ([`crate::cp1251::encode`]). See `decomp/font.md`.

use crate::reader::{bad, Reader};
use crate::Result;

/// The newest version in the game's files; older ones differ in the header and the pixels.
const VERSION: u16 = 1;
/// No real glyph is near this size; a larger one means a corrupt file.
const MAX_GLYPH_SIDE: i32 = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glyph {
    pub width: i32,
    pub height: i32,
    /// Empty columns before the glyph. Not used for the first glyph of a line.
    pub before: i32,
    /// Empty columns after the glyph; negative when the next one reaches under it.
    pub after: i32,
    /// `width * height` bytes, rows from the top: letter opacity << 4 | shadow opacity.
    pub pixels: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Font {
    /// Character code of `glyphs[0]`.
    pub first: u8,
    /// Distance between the tops of two lines of text.
    pub line_height: i32,
    /// Always somewhat larger than the line height; what the game does with it isn't known.
    pub unknown: u8,
    /// Rows from the top of a line down to the bottom of letters like "H".
    pub baseline: i32,
    pub glyphs: Vec<Glyph>,
}

/// A text broken into lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrapped {
    pub lines: Vec<Vec<u8>>,
    /// Width of the widest line as the game counts it while breaking.
    pub width: i32,
}

impl Font {
    pub fn read(data: &[u8]) -> Result<Font> {
        let mut r = Reader::new(data);
        let version = r.u16()?;
        if version != VERSION {
            return bad(format!("font version {version}, only {VERSION} is known"));
        }
        let first = r.u8()?;
        let line_height = r.u8()? as i32;
        let unknown = r.u8()?;
        let baseline = r.u8()? as i32;
        let count = r.u8()?;
        if count == 0 {
            return bad("font without glyphs");
        }
        let glyphs = (0..count).map(|_| read_glyph(&mut r)).collect::<Result<Vec<_>>>()?;
        if r.remaining() != 0 {
            return bad(format!("{} bytes after the last glyph", r.remaining()));
        }
        Ok(Font { first, line_height, unknown, baseline, glyphs })
    }

    /// Index of a character's glyph. Like the game, characters the font lacks show as glyph 0.
    pub fn glyph_index(&self, c: u8) -> usize {
        let index = c as usize;
        index.checked_sub(self.first as usize).filter(|&i| i < self.glyphs.len()).unwrap_or(0)
    }

    pub fn glyph(&self, c: u8) -> &Glyph {
        &self.glyphs[self.glyph_index(c)]
    }

    /// Where each character of a line goes: (glyph index, x of its left column).
    pub fn positions<'a>(&'a self, line: &'a [u8]) -> impl Iterator<Item = (usize, i32)> + 'a {
        let mut x = 0;
        line.iter().enumerate().map(move |(i, &c)| {
            let index = self.glyph_index(c);
            let g = &self.glyphs[index];
            if i > 0 {
                x += g.before;
            }
            let at = x;
            x += g.width + g.after;
            (index, at)
        })
    }

    /// Width of one line of text (rva `31bb60`): the space before the first and after the last
    /// character doesn't count.
    pub fn width(&self, line: &[u8]) -> i32 {
        self.positions(line).last().map_or(0, |(index, x)| x + self.glyphs[index].width)
    }

    /// Break a text into lines no wider than `max_width` (rva `31be80`), at spaces and at `\n`.
    /// A word that is too long by itself is cut. Spaces at a break disappear.
    pub fn wrap(&self, text: &[u8], max_width: i32) -> Wrapped {
        let space = self.glyph(b' ');
        let mut lines = Vec::new();
        let mut line: Vec<u8> = Vec::new();
        let mut line_width = 0;
        let mut widest = 0;
        // the space after the last character so far: it counts only if another one follows
        let mut after = 0;
        let mut at = 0;
        while at < text.len() {
            // Take the spaces before the next word, then the word itself. `gap` is what
            // separates them from the line so far.
            let mut word: Vec<u8> = Vec::new();
            let mut word_width = 0;
            let mut gap = after;
            after = 0;
            while text.get(at) == Some(&b' ') {
                if word_width >= 1 {
                    word_width += space.before;
                } else if line_width > 0 {
                    gap += space.before;
                }
                word_width += space.width + after;
                after = space.after;
                word.push(b' ');
                at += 1;
            }
            if text.get(at) == Some(&b'\n') {
                widest = widest.max(line_width);
                lines.push(std::mem::take(&mut line));
                line_width = 0;
                after = 0;
                at += 1;
                continue;
            }
            while let Some(&c) = text.get(at).filter(|&&c| c != b' ' && c != b'\n') {
                let g = self.glyph(c);
                if word_width >= 1 {
                    word_width += g.before;
                } else if line_width > 0 {
                    gap += g.before;
                }
                word_width += g.width + after;
                after = g.after;
                word.push(c);
                at += 1;
            }

            let total = line_width + gap + word_width;
            if total <= max_width {
                line.append(&mut word);
                line_width = total;
                continue;
            }
            // The word doesn't fit: it starts the next line, without its spaces.
            if line_width > 0 {
                widest = widest.max(line_width);
                lines.push(std::mem::take(&mut line));
                while word.first() == Some(&b' ') {
                    word.remove(0);
                    word_width -= space.width;
                    if let Some(&next) = word.first() {
                        word_width -= space.after + self.glyph(next).before;
                    }
                }
            }
            // Too long even for a line of its own: give characters back until it fits.
            while word_width > max_width && word.len() > 1 {
                let last = self.glyph(word[word.len() - 1]);
                after = self.glyph(word[word.len() - 2]).after;
                word_width -= last.before + last.width + after;
                word.pop();
                at -= 1;
            }
            line = word;
            line_width = word_width;
        }
        if line_width > 0 {
            lines.push(line);
        }
        Wrapped { lines, width: widest.max(line_width) }
    }
}

fn read_glyph(r: &mut Reader) -> Result<Glyph> {
    let (width, height, before, after) = (r.i32()?, r.i32()?, r.i32()?, r.i32()?);
    let sane = 0..=MAX_GLYPH_SIDE;
    let bearing = -MAX_GLYPH_SIDE..=MAX_GLYPH_SIDE;
    if !sane.contains(&width) || !sane.contains(&height) || !bearing.contains(&before) || !bearing.contains(&after) {
        return bad(format!("glyph {width}x{height}, spaces {before} and {after}"));
    }
    Ok(Glyph { width, height, before, after, pixels: r.take((width * height) as usize)?.to_vec() })
}

/// Opacity 0..=255 of a 4-bit value: the game blends with `(n + n / 8) / 16` (rva `31b5a0`),
/// so 15 is fully opaque.
pub fn opacity(n: u8) -> u8 {
    let sixteenths = (n & 15) as u32 + (n as u32 & 15) / 8;
    (sixteenths * 255 / 16) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font of `a` (width 3), `b` (width 4, a column before and two after) and the space.
    fn bytes() -> Vec<u8> {
        let mut d = vec![1, 0, b' ', 5, 7, 4, 67];
        for i in 0..67u8 {
            let [w, before, after]: [i32; 3] = match b' ' + i {
                b' ' => [2, 0, 1],
                b'b' => [4, 1, 2],
                _ => [3, 0, 1],
            };
            for v in [w, 1, before, after] {
                d.extend_from_slice(&v.to_le_bytes());
            }
            d.extend(std::iter::repeat_n(0xf3, w as usize));
        }
        d
    }

    fn lines(w: &Wrapped) -> Vec<&str> {
        w.lines.iter().map(|l| std::str::from_utf8(l).unwrap()).collect()
    }

    #[test]
    fn reads_and_measures() {
        let font = Font::read(&bytes()).unwrap();
        assert_eq!((font.line_height, font.baseline, font.glyphs.len()), (5, 4, 67));
        assert_eq!(font.glyph(b'b').pixels, [0xf3; 4]);
        // the outer spaces of a line don't count, the inner ones do
        assert_eq!(font.width(b"b"), 4);
        assert_eq!(font.width(b"ab"), 3 + 1 + 1 + 4);
        assert_eq!(font.width(b""), 0);
        // a character the font lacks shows as the first glyph
        assert_eq!(font.glyph_index(0xff), 0);
        assert_eq!(font.glyph_index(3), 0);
    }

    #[test]
    fn breaks_lines() {
        let font = Font::read(&bytes()).unwrap();
        let w = font.wrap(b"aa aa aa", 18);
        assert_eq!(lines(&w), ["aa aa", "aa"]);
        assert_eq!(w.width, font.width(b"aa aa"));
        assert_eq!(lines(&font.wrap(b"a\n\na", 100)), ["a", "", "a"]);
        // a long word is cut, and a line always gets at least one character
        assert_eq!(lines(&font.wrap(b"aaaaa", 8)), ["aa", "aa", "a"]);
        assert_eq!(lines(&font.wrap(b"aa", 1)), ["a", "a"]);
        assert!(font.wrap(b"", 10).lines.is_empty());
    }

    #[test]
    fn rejects_bad_files() {
        let good = bytes();
        for n in 0..good.len() {
            assert!(Font::read(&good[..n]).is_err(), "cut at {n}");
        }
        let mut longer = good.clone();
        longer.push(0);
        assert!(Font::read(&longer).is_err());
        let mut huge = good;
        huge[7..11].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(Font::read(&huge).is_err());
    }

    #[test]
    fn opacity_covers_the_range() {
        assert_eq!((opacity(0), opacity(7), opacity(15)), (0, 111, 255));
    }
}
