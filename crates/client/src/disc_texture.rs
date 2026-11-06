//! LATHE-COLORS: the texture of a Custom Disc, drawn from a pattern and two dye colours (`mc_core::custom_art::tag::DiscLook`).
//!
//! The shapes follow the vanilla record items (`textures/items/record_*.png`): a round 16 x 16 disc of dark vinyl with a lighter rim, a hole in the middle and a
//! label (the colour of each vanilla record). Five patterns: [`NAMES`]. Each is two layers, drawn one over the other like a leather armour's two layers
//! (`ItemGui.layered`, so the inventory, the hand, dropped items and item frames all draw it without a texture per colour):
//!
//! - layer 0 (`ca_disc_<n>_a`): the vinyl (dark grey) with the A regions in white, tinted by colour A (the vinyl stays nearly black under any dye),
//! - layer 1 (`ca_disc_<n>_b`): the B regions in white on transparent, tinted by colour B.
//!
//! The two layers are stitched into the items atlas ([`sprites`]); [`composite`] gives the finished 16 x 16 picture (the Disc Lathe's preview and the tests).

use mc_core::custom_art::tag::{DiscLook, DISC_PATTERNS};

/// The patterns' names, in the order of `DiscLook::pattern`.
pub const NAMES: [&str; DISC_PATTERNS as usize] = ["Label", "Rings", "Grooves", "Halves", "Stripe"];

/// The sprite names of the layers of each pattern (A, then B).
pub const SPRITES: [[&str; 2]; DISC_PATTERNS as usize] = [
    ["ca_disc_0_a", "ca_disc_0_b"],
    ["ca_disc_1_a", "ca_disc_1_b"],
    ["ca_disc_2_a", "ca_disc_2_b"],
    ["ca_disc_3_a", "ca_disc_3_b"],
    ["ca_disc_4_a", "ca_disc_4_b"],
];

/// The vinyl and its rim (ARGB), opaque.
const VINYL: u32 = 0xFF24_2424;
const RIM: u32 = 0xFF33_3333;
const WHITE: u32 = 0xFFFF_FFFF;
/// The disc's radius and the hole's, in pixels from the centre (8, 8).
const RADIUS: f32 = 7.6;
const HOLE: f32 = 1.0;
const RIM_FROM: f32 = 6.9;

/// What a pixel is: outside the disc, the hole, vinyl, or in the A / B region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Outside,
    Hole,
    Vinyl,
    Rim,
    A,
    B,
}

/// The cell of pixel `(x, y)` (0..16) of `pattern` (out of range: the last pattern). A pixel in both regions is B (the second layer lies over the first).
pub fn cell(pattern: u8, x: i32, y: i32) -> Cell {
    // the pixel's centre from the disc's centre, in half pixels (always odd), and its radius in pixels
    let (dx2, dy2) = (2 * x + 1 - 16, 2 * y + 1 - 16);
    let d = ((dx2 * dx2 + dy2 * dy2) as f32).sqrt() / 2.0;
    if d > RADIUS {
        return Cell::Outside;
    }
    if d < HOLE {
        return Cell::Hole;
    }
    let between = |lo: f32, hi: f32| d >= lo && d < hi;
    let (a, b) = match pattern.min(DISC_PATTERNS - 1) {
        // a label with a ring round the hole
        0 => (d < 4.2, between(HOLE, 2.2)),
        // two rings
        1 => (between(2.0, 3.4), between(4.4, 5.8)),
        // a small label, two grooves
        2 => (d < 3.0, between(4.0, 4.8) || between(5.6, 6.4)),
        // the left half and the right half of the inner disc
        3 => (d < 5.6 && dx2 < 0, d < 5.6 && dx2 > 0),
        // a label crossed by a diagonal bar
        _ => (d < 4.4, d < 6.6 && (dx2 - dy2).abs() <= 3),
    };
    if b {
        Cell::B
    } else if a {
        Cell::A
    } else if d >= RIM_FROM {
        Cell::Rim
    } else {
        Cell::Vinyl
    }
}

/// The two layers of a pattern as ARGB, 16 x 16 each, row by row: layer 0 (vinyl and the A regions, white to be tinted) and layer 1 (the B regions).
pub fn layers(pattern: u8) -> ([u32; 256], [u32; 256]) {
    let (mut l0, mut l1) = ([0u32; 256], [0u32; 256]);
    for y in 0..16 {
        for x in 0..16 {
            let i = (y * 16 + x) as usize;
            match cell(pattern, x, y) {
                Cell::Outside | Cell::Hole => {}
                Cell::Vinyl => l0[i] = VINYL,
                Cell::Rim => l0[i] = RIM,
                Cell::A => l0[i] = WHITE,
                // (the A layer holds the vinyl under a B region too: a half-transparent edge would show the world through the disc)
                Cell::B => {
                    l0[i] = VINYL;
                    l1[i] = WHITE;
                }
            }
        }
    }
    (l0, l1)
}

/// Every layer sprite for the items atlas: `(name, 16 x 16 ARGB)`.
pub fn sprites() -> Vec<(String, Vec<u32>)> {
    let mut out = Vec::with_capacity(SPRITES.len() * 2);
    for (p, names) in SPRITES.iter().enumerate() {
        let (l0, l1) = layers(p as u8);
        out.push((names[0].to_string(), l0.to_vec()));
        out.push((names[1].to_string(), l1.to_vec()));
    }
    out
}

/// `argb` multiplied by the colour `rgb` (0xRRGGBB), as the tint of a layer does.
fn tinted(argb: u32, rgb: u32) -> u32 {
    let mul = |c: u32, t: u32| (c * t + 127) / 255;
    let (r, g, b) = (mul(argb >> 16 & 0xFF, rgb >> 16 & 0xFF), mul(argb >> 8 & 0xFF, rgb >> 8 & 0xFF), mul(argb & 0xFF, rgb & 0xFF));
    (argb & 0xFF00_0000) | r << 16 | g << 8 | b
}

/// The finished picture of a disc, 16 x 16 ARGB row by row: layer 0 tinted by colour A, the B regions over it tinted by colour B.
pub fn composite(look: DiscLook) -> [u32; 256] {
    let look = look.clamped();
    let (ca, cb) = look.rgb();
    let (l0, l1) = layers(look.pattern);
    let mut out = [0u32; 256];
    for i in 0..256 {
        out[i] = if l1[i] != 0 { tinted(l1[i], cb) } else { tinted(l0[i], ca) };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(px: &[u32; 256], x: usize, y: usize) -> u32 {
        px[y * 16 + x]
    }

    #[test]
    fn the_disc_is_round_with_a_hole_and_every_pattern_keeps_the_vanilla_outline() {
        for p in 0..DISC_PATTERNS {
            let (l0, _) = layers(p);
            // the corners are outside, the middle four pixels are the hole, the edge mid-points are the rim
            for (x, y) in [(0, 0), (15, 0), (0, 15), (15, 15)] {
                assert_eq!(at(&l0, x, y), 0, "pattern {p}: corner {x},{y}");
            }
            for (x, y) in [(7, 7), (8, 7), (7, 8), (8, 8)] {
                assert_eq!(at(&l0, x, y), 0, "pattern {p}: hole {x},{y}");
            }
            for (x, y) in [(8, 1), (1, 8), (14, 7), (7, 14)] {
                assert_eq!(at(&l0, x, y) >> 24, 0xFF, "pattern {p}: the disc at {x},{y}");
            }
            // the outline is the same for every pattern
            let outline = |l: &[u32; 256]| l.iter().map(|&c| c != 0).collect::<Vec<_>>();
            assert_eq!(outline(&l0), outline(&layers(0).0), "pattern {p}");
        }
    }

    #[test]
    fn a_pattern_and_two_colours_give_the_expected_pixels() {
        // the label pattern, red (dye 1) and white (dye 15): the label red, the ring round the hole white, the vinyl dark grey, the rim lighter, the hole empty
        let px = composite(DiscLook { pattern: 0, color_a: 1, color_b: 15 });
        assert_eq!(at(&px, 5, 8), tinted(WHITE, 0xb3312c), "label: A");
        assert_eq!(at(&px, 5, 8), 0xFFB3_312C);
        assert_eq!(at(&px, 9, 9), 0xFFF0_F0F0, "the ring round the hole: B, white dye");
        assert_eq!(at(&px, 8, 8), 0, "hole");
        assert_eq!(at(&px, 8, 3), tinted(VINYL, 0xb3312c), "vinyl under the A tint is nearly black");
        assert_eq!(at(&px, 8, 3), 0xFF19_0706);
        assert_eq!(at(&px, 0, 0), 0, "outside");
        // the halves: left A, right B
        let h = composite(DiscLook { pattern: 3, color_a: 0, color_b: 14 });
        assert_eq!(at(&h, 4, 8), 0xFF1E_1B1B);
        assert_eq!(at(&h, 11, 8), 0xFFEB_8844);
    }

    #[test]
    fn every_pattern_shows_both_colours_and_the_patterns_differ() {
        let look = |p| DiscLook { pattern: p, color_a: 1, color_b: 2 };
        let mut seen = std::collections::HashSet::new();
        for p in 0..DISC_PATTERNS {
            let px = composite(look(p));
            assert!(px.contains(&0xFFB3_312C), "pattern {p} has colour A");
            assert!(px.contains(&0xFF3B_511A), "pattern {p} has colour B");
            assert!(seen.insert(px.to_vec()), "pattern {p} repeats another");
        }
        assert_eq!(NAMES.len(), SPRITES.len());
    }

    #[test]
    fn the_atlas_sprites_are_the_layers() {
        let all = sprites();
        assert_eq!(all.len(), 2 * DISC_PATTERNS as usize);
        for (i, (name, px)) in all.iter().enumerate() {
            assert_eq!(*name, SPRITES[i / 2][i % 2]);
            assert_eq!(px.len(), 256);
        }
        // an out-of-range pattern or colour is clamped, never a panic
        let _ = composite(DiscLook { pattern: 255, color_a: 255, color_b: 255 });
    }
}
