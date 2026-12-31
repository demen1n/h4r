//! The soft edges of the fog of war: how dark every pixel of a tile is (`decomp/fog.md`).
//!
//! A tile is unknown, explored or seen. Where neighbours differ, the edge runs through the
//! same masks that blend the ground, only here they blend darkness.

use h4_formats::transition::Transitions;
use h4_formats::terrain::{column_height, TILE_HEIGHT, TILE_WIDTH};

use crate::tiles::{coverage, masks_for};

/// How much of a tile is known, the darker the smaller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Known {
    Nothing,
    /// The ground is, what walks there isn't.
    Ground,
    Everything,
}

/// How dark each is, of 16 (table at rva `58be48`, as `37bb80` uses it).
fn darkness(known: Known) -> f32 {
    match known {
        Known::Nothing => 16.,
        Known::Ground => 9.,
        Known::Everything => 0.,
    }
}

/// How many different masks there are for the same edge.
pub const VARIANTS: u32 = 5;

/// The edges of one tile: which neighbours' darkness comes over it, and through which mask
/// (a code as in `h4_formats::transition::corner_code`). Port of `4c27b0`.
///
/// `around`: the neighbours clockwise from the one behind the upper right edge of the diamond
/// (north-east): NE, E, SE, S, SW, W, NW, N. Those off the map are to be like the nearest tile on it.
pub fn edges(own: Known, around: [Known; 8]) -> Vec<(Known, i32)> {
    const PLACES: [i32; 4] = [1000, 100, 10, 1];
    const KNOWN: [Known; 3] = [Known::Nothing, Known::Ground, Known::Everything];
    // For every kind of neighbour, which of the two sides of each corner it comes from: a
    // digit is 1 for the side before the corner, 2 for the one after, 3 for both.
    let mut digits = [[0; 4]; 3];
    // neighbours that only touch a corner
    let mut corners = Vec::new();
    for (corner, place) in PLACES.into_iter().enumerate() {
        let (left, across, right) = (around[2 * corner], around[2 * corner + 1], around[(2 * corner + 2) % 8]);
        let mut side = |known: Known, which: i32| digits[known as usize][corner] |= which;
        let mut only_across = false;
        if left == own {
            if right != own && across != own {
                if own < right {
                    side(right, 2);
                }
                only_across = across > right && across > own;
            }
        } else if right == own {
            if across != own {
                if own < left {
                    side(left, 1);
                }
                only_across = across > left && across > own;
            }
        } else if across == own {
            // both sides brighter: the darkness goes on to the corner, nothing is drawn
            if own >= right || own >= left {
                if left == right {
                    side(left, 3);
                } else {
                    if own < left {
                        side(left, 1);
                    }
                    if own < right {
                        side(right, 2);
                    }
                }
            }
        } else if left == right {
            if left == across || left < own && left < across {
                side(left, 3); // even if it is darker
            } else {
                if own < left {
                    side(left, 3);
                }
                only_across = across > own && across > left;
            }
        } else {
            if own < left {
                side(left, 1);
            }
            if own < right {
                side(right, 2);
            }
            only_across = across > own && across > left && across > right;
        }
        if only_across {
            corners.push((across, 4 * place));
        }
    }
    let code = |digits: [i32; 4]| digits.iter().zip(PLACES).map(|(digit, place)| digit * place).sum::<i32>();
    let sides = KNOWN.into_iter().zip(digits).map(|(known, digits)| (known, code(digits)));
    sides.filter(|(_, code)| *code != 0).chain(corners).collect()
}

/// How dark every pixel of a tile's 64×32 box is, 0..=255, with its edges drawn one over the
/// other. The corners of the box outside the diamond repeat the nearest pixel inside, so that
/// a scaled picture has no seams. `variant` below [`VARIANTS`] picks one of the masks that all
/// fit; the game rolls it.
pub fn shade(transitions: &Transitions, own: Known, edges: &[(Known, i32)], variant: u32) -> Vec<u8> {
    let masks: Vec<_> = edges
        .iter()
        .map(|&(known, code)| {
            // The game takes the masks of the shores, which are soft: one half of them for
            // brighter neighbours, the other for darker ones (`MAP_MASK_SETS`).
            let kind = if own < known { "land_to_water" } else { "water_to_land" };
            let number = [1, 1, 2, 2, 3][(variant % VARIANTS) as usize];
            (darkness(known), masks_for(transitions, &format!("{kind} {number}"), code))
        })
        .collect();
    let mut shades = Vec::with_capacity(TILE_WIDTH * TILE_HEIGHT);
    for y in 0..TILE_HEIGHT {
        for x in 0..TILE_WIDTH {
            let height = column_height(x);
            let top = (TILE_HEIGHT - height) / 2;
            let y = y.clamp(top, top + height - 1);
            let dark = masks.iter().fold(darkness(own), |dark, (other, masks)| {
                dark + (other - dark) * f32::from(coverage(masks, x, y)) / 255.
            });
            shades.push((dark / 16. * 255.).round() as u8);
        }
    }
    shades
}

#[cfg(test)]
mod tests {
    use super::Known::{Everything, Ground, Nothing};
    use super::*;

    /// Neighbours in the order NE, E, SE, S, SW, W, NW, N.
    #[test]
    fn edges_come_from_brighter_neighbours() {
        assert_eq!(edges(Nothing, [Nothing; 8]), []);
        // a straight border along the upper right edge, seen from the dark side and from the bright one
        let border = [Everything, Everything, Nothing, Nothing, Nothing, Nothing, Nothing, Everything];
        assert_eq!(edges(Nothing, border), [(Everything, 1002)]);
        let border = [Nothing, Nothing, Everything, Everything, Everything, Everything, Everything, Nothing];
        assert_eq!(edges(Everything, border), []);
        // surrounded
        assert_eq!(edges(Ground, [Everything; 8]), [(Everything, 3333)]);
        // darkness behind two equal sides comes over a brighter corner
        assert_eq!(edges(Everything, [Nothing; 8]), [(Nothing, 3333)]);
        // a third kind at the corner between two sides
        let corner = [Ground, Everything, Nothing, Nothing, Nothing, Nothing, Nothing, Nothing];
        assert_eq!(edges(Nothing, corner), [(Ground, 1000), (Everything, 4000)]);
    }

    #[test]
    fn every_edge_has_its_mask() {
        let dir = h4_formats::archive::data_dir(None);
        let Ok(res) = h4_formats::archive::Resources::open(&dir) else {
            println!("skipped: no game data");
            return;
        };
        let transitions = Transitions::read(&res.read("transition.Transitions.h4d").unwrap()).unwrap();
        const KNOWN: [Known; 3] = [Nothing, Ground, Everything];
        let mut missing = std::collections::BTreeSet::new();
        for i in 0..3usize.pow(9) {
            let known = |place: u32| KNOWN[i / 3usize.pow(place) % 3];
            for (_, code) in edges(known(8), std::array::from_fn(|n| known(n as u32))) {
                for set in ["land_to_water 1", "land_to_water 2", "land_to_water 3", "water_to_land 1"] {
                    if transitions.mask(set, code).is_none() {
                        missing.insert(code);
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{missing:?}");
        // half a tile is bright, and the other half is not
        let shades = shade(&transitions, Nothing, &[(Everything, 1002)], 0);
        assert!(shades[2 * TILE_WIDTH + 34] < 100, "near the bright edge");
        assert_eq!(shades[16 * TILE_WIDTH + 2], 255);
    }
}
