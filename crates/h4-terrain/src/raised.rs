//! Lighting and raising the ground by the heights of its vertices, as the game does it
//! (`decomp/heights.md`). A picture is first painted flat; then every tile is lit and its
//! corners are moved up, one pixel per unit of height. The adventure map and the
//! battlefield share this; each knows itself where its tiles and vertices are.

use h4_formats::terrain::{column_height, TILE_HEIGHT, TILE_WIDTH};

/// The light of flat ground: colors stay as they are.
pub const FULL_LIGHT: i32 = 32768;

/// Something known at the four corners of a tile: heights or lights.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corners {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Corners {
    fn all(&self, value: f32) -> bool {
        [self.top, self.right, self.bottom, self.left] == [value; 4]
    }
}

/// Light of a slope between two neighbouring vertices of a row, in 1/32768 (32768 = as
/// is): rva `14230` (`decomp/heights.md`). `a` is the vertex with
/// the smaller column. The light falls from the side of larger columns (the screen's lower
/// right) at 45°: a slope down towards it is brighter, one up towards it darker. Brightness
/// falls off linearly with the angle between the slope and the light, down to 1/6.
fn edge_light(a: i32, b: i32) -> i32 {
    use std::f64::consts::PI;
    // the horizontal distance between two vertices, in height units (one per pixel)
    let run = 64.0 / 2f64.sqrt();
    let slope = ((a - b) as f64).atan2(run);
    // the exe's steps: x = slope + 3π/4, folded back above π, minus π/2
    let mut x = slope + PI * 0.75;
    if x > PI {
        x = 2.0 * PI - x;
    }
    x -= PI / 2.0;
    if x <= 0.0 {
        return 0x1555;
    }
    // the exe rounds the product to an integer (`__ftol`)
    0x1555 + (x * 54614.0 / (PI / 2.0)).round() as i32
}

/// Light of a vertex: rva `6820` on the map, `185c10` on the battlefield. The mean of the
/// slopes to its neighbours in the same row of vertices (columns ±1); at the ends of a row,
/// the one slope there is. Only the row direction counts.
pub fn vertex_light(before: Option<i32>, here: i32, after: Option<i32>) -> i32 {
    match (before, after) {
        (Some(before), Some(after)) => (edge_light(before, here) + edge_light(here, after)) / 2,
        (None, Some(after)) => edge_light(here, after),
        (Some(before), None) => edge_light(before, here),
        (None, None) => FULL_LIGHT,
    }
}

/// Brightness of a pixel lit by `light` (1/32768), in sixteenths (rva `309520`):
/// `(light + 256) >> 11`, plus a quarter step spread over a 2×2
/// checkerboard by the parity of the pixel's x and y, so the steps don't show as bands.
pub fn light_level(light: i32, x: i32, y: i32) -> i32 {
    let rounded = light + 256;
    let (odd_x, odd_y) = (x & 1 == 1, y & 1 == 1);
    let extra = match (rounded >> 9) & 3 {
        1 => odd_x && odd_y,
        2 => odd_x != odd_y,
        3 => odd_x || odd_y,
        _ => false,
    };
    (rounded >> 11) + extra as i32
}

/// Light the still flat tile whose picture begins at (`x0`, `y0`) of an RGBA canvas by the
/// lights of its corners ([`vertex_light`]).
///
/// How the game spreads the corner lights over a tile isn't decompiled yet; here it is
/// linear over the two triangles the game cuts a tile into for raising it (split along
/// the vertical diagonal).
pub fn shade_tile(canvas: &mut [u8], width: usize, x0: i32, y0: i32, light: Corners) {
    if light.all(FULL_LIGHT as f32) {
        return; // flat: nothing changes
    }
    for py in 0..TILE_HEIGHT as i32 {
        for px in 0..TILE_WIDTH as i32 {
            // inside the diamond: u from the left corner (0) to the right one (2),
            // v from the top corner (0) to the bottom one (1)
            let u = (px as f32 + 0.5) / 32.0;
            let v = (py as f32 + 0.5) / 32.0;
            let side = 1.0 - (u - 1.0).abs(); // 0 at the left/right corner, 1 in the middle
            if (v - 0.5).abs() > side / 2.0 {
                continue;
            }
            // along the middle column the light goes from top to bottom; towards the
            // side corner it moves linearly to that corner's light
            let along = (v - 0.5 + side / 2.0) / side; // side > 0: px is a pixel's middle
            let middle = light.top + (light.bottom - light.top) * along;
            let corner = if u < 1.0 { light.left } else { light.right };
            let light = corner + (middle - corner) * side;
            let (x, y) = (x0 + px, y0 + py);
            if x < 0 || y < 0 || x as usize >= width {
                continue;
            }
            let level = light_level(light.round() as i32, x, y);
            let i = 4 * (y as usize * width + x as usize);
            let Some(pixel) = canvas.get_mut(i..i + 3) else { continue };
            for c in pixel {
                *c = (*c as i32 * level / 16).min(255) as u8;
            }
        }
    }
}

/// Move the corners of a flat tile, whose picture begins at (`x0`, `y0`) of an RGBA canvas,
/// up by their heights (none below 0). The canvas needs room for that above.
///
/// Every pixel column of the tile is stretched between the raised edges: in the left half
/// between the edges left→top and left→bottom, in the right half between top→right and
/// bottom→right (rva `309070`).
///
/// Go from the back of the picture to the front, so that a raised tile covers the ones
/// behind it. This works in place: ground only moves up, onto tiles already done, and each
/// column's pixels are taken out before they are put back raised.
pub fn raise_tile(canvas: &mut [u8], width: usize, x0: i32, y0: i32, height: Corners) {
    if height.all(0.0) {
        return; // flat: stays where it is
    }
    let mut column = Vec::with_capacity(4 * TILE_HEIGHT);
    for px in 0..TILE_WIDTH {
        let x = x0 + px as i32;
        if x < 0 || x as usize >= width {
            continue;
        }
        // the column in the flat picture, as the terrain files cut it
        let h = column_height(px);
        let top = y0 + ((TILE_HEIGHT - h) / 2) as i32;
        if top < 0 {
            continue; // cut off by the canvas
        }
        // how far its upper and lower ends are raised, at the column's centre
        let t = (px as f32 + 0.5) / 32.0;
        let (lift_top, lift_bottom) = if t < 1.0 {
            (height.left + (height.top - height.left) * t, height.left + (height.bottom - height.left) * t)
        } else {
            let t = t - 1.0;
            (height.top + (height.right - height.top) * t, height.bottom + (height.right - height.bottom) * t)
        };
        let to_top = top as f32 - lift_top;
        let to_bottom = (top + h as i32) as f32 - lift_bottom;

        // take the column out
        column.clear();
        for y in top..top + h as i32 {
            let i = 4 * (y as usize * width + x as usize);
            if let Some(px) = canvas.get_mut(i..i + 4) {
                column.extend_from_slice(px);
                px.fill(0);
            }
        }
        if column.len() != 4 * h || to_bottom <= to_top {
            continue; // cut off by the canvas, or a slope facing away: hidden
        }
        // and put it back stretched between the raised ends
        let (from, to) = (to_top.round() as i32, to_bottom.round() as i32);
        for y in from.max(0)..to {
            let along = (y as f32 + 0.5 - to_top) / (to_bottom - to_top);
            let source = ((along * h as f32) as usize).min(h - 1);
            let i = 4 * (y as usize * width + x as usize);
            if let Some(px) = canvas.get_mut(i..i + 4) {
                px.copy_from_slice(&column[4 * source..4 * source + 4]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_light_of_slopes() {
        // flat ground is lit as is
        assert_eq!(edge_light(10, 10), 32768);
        // down towards larger columns is brighter, up is darker, by the same amount
        let (down, up) = (edge_light(16, 0), edge_light(0, 16));
        assert!(down > 32768 && up < 32768);
        assert_eq!(down - 32768, 32768 - up);
        // a 45° slope facing the light is the brightest, facing away the darkest
        assert_eq!(edge_light(1000, 0).max(edge_light(45, 0)), edge_light(45, 0));
        assert_eq!(edge_light(-1000, 0), 0x1555);
    }

    #[test]
    fn light_levels_dither_quarters() {
        // 32768 is 16 sixteenths everywhere
        assert!([(0, 0), (1, 0), (0, 1), (1, 1)].iter().all(|&(x, y)| light_level(32768, x, y) == 16));
        // half a step up: every other pixel of a checkerboard gets one more
        let half = 32768 + 1024;
        let levels: Vec<i32> = [(0, 0), (1, 0), (0, 1), (1, 1)].iter().map(|&(x, y)| light_level(half, x, y)).collect();
        assert_eq!(levels, [16, 17, 17, 16]);
    }
}
