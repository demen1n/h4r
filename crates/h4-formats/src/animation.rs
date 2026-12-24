//! Animations of the interface, the towns and the spells, `animation.*.h4d`.
//!
//! Layout (reader rva `11f4c0`): a bitmap group (u16 count and that many layers), u16
//! version, u16 milliseconds per picture, u32 length and that many u32: which picture to
//! show when (a length of 0 means every picture once, in order). Version 2 adds two bytes
//! and two i32: whether the point below is given in x and in y, and the point of the
//! picture that is put on the place where the animation is played. Without it the middle
//! of the lower edge is put there (`1f6b90`).

use crate::reader::{bad, Reader, Result};
use crate::sprite::{Layer, Rect};

/// Longer than any animation of the game (the longest has some 50 steps).
const MAX_STEPS: u32 = 10_000;

#[derive(Debug, Clone)]
pub struct Animation {
    pub pictures: Vec<Layer>,
    /// How long one step lasts at normal speed.
    pub milliseconds: u16,
    /// The picture of each step.
    pub steps: Vec<usize>,
    /// The point that is put on the place, in x and in y, if the file gives it.
    pub anchor: (Option<i32>, Option<i32>),
}

impl Animation {
    pub fn read(data: &[u8]) -> Result<Animation> {
        let mut r = Reader::new(data);
        let count = r.u16()?;
        let pictures = (0..count).map(|_| Layer::read(&mut r)).collect::<Result<Vec<_>>>()?;
        let version = r.u16()?;
        // The exe also takes 11 and more, without anything after it; no file has that.
        if !(1..=2).contains(&version) {
            return bad(format!("unknown animation version {version}"));
        }
        let milliseconds = r.u16()?;
        let length = r.u32()?;
        if length > MAX_STEPS {
            return bad(format!("an animation of {length} steps"));
        }
        let mut steps = (0..length).map(|_| Ok(r.u32()? as usize)).collect::<Result<Vec<_>>>()?;
        if let Some(step) = steps.iter().find(|&&step| step >= pictures.len()) {
            return bad(format!("step to picture {step} of {}", pictures.len()));
        }
        if steps.is_empty() {
            steps = (0..pictures.len()).collect();
        }
        let mut anchor = (None, None);
        if version == 2 {
            let (has_x, has_y) = (r.u8()? != 0, r.u8()? != 0);
            let (x, y) = (r.i32()?, r.i32()?);
            anchor = (has_x.then_some(x), has_y.then_some(y));
        }
        if r.remaining() != 0 {
            return bad(format!("{} bytes after an animation", r.remaining()));
        }
        Ok(Animation { pictures, milliseconds, steps, anchor })
    }

    /// What all pictures together cover, so that they can share one canvas.
    pub fn bounds(&self) -> Option<Rect> {
        self.pictures.iter().map(|p| p.rect).reduce(|a, b| a.union(&b))
    }

    /// Where the upper left corner of [`Self::bounds`] goes if the animation is played at
    /// the origin.
    pub fn corner(&self) -> Option<(i32, i32)> {
        let bounds = self.bounds()?;
        // In the files of the spells the pictures start at (0, 0), so it doesn't matter that
        // the game measures the middle and the lower edge from the size alone.
        Some((
            bounds.left - self.anchor.0.unwrap_or(bounds.width() / 2),
            bounds.top - self.anchor.1.unwrap_or(bounds.height()),
        ))
    }

    /// One picture as RGBA8 over `area` (usually [`Self::bounds`]).
    pub fn picture(&self, i: usize, area: Rect) -> Vec<u8> {
        let mut canvas = vec![0; 4 * (area.width() * area.height()).max(0) as usize];
        if let Some(picture) = self.pictures.get(i) {
            picture.draw_onto(&mut canvas, area);
        }
        canvas
    }
}
