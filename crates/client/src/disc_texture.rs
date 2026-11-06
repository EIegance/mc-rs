//! DISC-LOOK-VANILLA: the texture of a Custom Disc, the vanilla record sprite with a recoloured label (`mc_core::custom_art::tag::DiscLook`).
//!
//! A disc's PATTERN is the label design of one of the twelve vanilla records (13, cat, blocks, ... wait); the colours A and B recolour only the label's
//! coloured middle pixels. The vinyl, the rim, the hole, the shape and everything else stay the record's own pixels (taken at runtime from the loaded
//! `record_<name>` item textures, the user's assets or a resource pack; no game asset is in the repository).
//!
//! **The label**: [`analyse`] finds it in a record's picture: the pixels inside the small zone round the hole that are not the dark grey of the vinyl (saturated,
//! bright, or black), see [`is_label_pixel`]. The label has one or two tones; its pixels are split in two groups by tone (the darker pixels are A, the lighter
//! B; a one-tone label is split along the diagonal, top left A, bottom right B), and each pixel keeps its **shading**: its brightness relative to the brightest
//! pixel of its group. A pixel of group A is colour A times its shade, a pixel of group B is colour B times its shade.
//!
//! **The sprites**: the item is two layers drawn one over the other (`ItemGui.layered`, so the inventory, the hand, dropped items and item frames all draw it
//! without a texture per colour), stitched into the items atlas ([`sprites`]):
//! - layer 0 (`ca_disc_<pattern>_a<colour A>`, 12 x 16 sprites, drawn untinted): the record with its label in colour A,
//! - layer 1 (`ca_disc_<pattern>_b`, drawn tinted by colour B): the B group's pixels as grey shades on transparent, over the label.
//!
//! [`composite`] gives the finished 16 x 16 picture the same way (the Disc Lathe's pattern cells and the tests).

use mc_core::custom_art::tag::{DiscLook, DISC_PATTERNS, DISC_PATTERN_NAMES};
use std::sync::{Arc, Mutex, OnceLock};

/// The patterns' names, in the order of `DiscLook::pattern`: the vanilla records' texture names.
pub const NAMES: [&str; DISC_PATTERNS as usize] = DISC_PATTERN_NAMES;

/// The side of the picture the Disc Lathe and the tests use.
pub const PICTURE: usize = 16;

/// The item sprite of record `pattern` (`textures/items/record_<name>.png`).
pub fn record_sprite(pattern: u8) -> String {
    format!("record_{}", NAMES[pattern.min(DISC_PATTERNS - 1) as usize])
}

/// The layer sprites' names: `a[pattern * 16 + colour A]` and `b[pattern]` (leaked once: an `ItemGui` holds `&'static str`).
fn names() -> &'static (Vec<&'static str>, Vec<&'static str>) {
    static NAMES: OnceLock<(Vec<&'static str>, Vec<&'static str>)> = OnceLock::new();
    NAMES.get_or_init(|| {
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let a = (0..DISC_PATTERNS as usize * 16).map(|i| leak(format!("ca_disc_{}_a{}", i / 16, i % 16))).collect();
        let b = (0..DISC_PATTERNS as usize).map(|p| leak(format!("ca_disc_{p}_b"))).collect();
        (a, b)
    })
}

/// The two layer sprites of a look (layer 0 for colour A, layer 1 for the B group; out-of-range values are clamped).
pub fn sprite_names(look: DiscLook) -> [&'static str; 2] {
    let look = look.clamped();
    let n = names();
    [n.0[look.pattern as usize * 16 + look.color_a as usize], n.1[look.pattern as usize]]
}

// ---------------------------------------------------------------------------------------------------------------- records

/// A record's picture: `size` x `size` ARGB (frame 0 of its texture).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub size: usize,
    pub px: Vec<u32>,
}

/// The twelve records last stitched (the game's, or a resource pack's); [`composite`] reads them. Before the first stitch (tests, no assets) the stand-in discs.
static RECORDS: Mutex<Option<Arc<Vec<Record>>>> = Mutex::new(None);

fn records() -> Arc<Vec<Record>> {
    let mut g = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(|| Arc::new((0..DISC_PATTERNS).map(standin).collect())).clone()
}

/// A plain 16 x 16 record for a texture that is missing: dark vinyl with a lighter rim, the hole and a two-tone label ring (the vanilla shape). Only used when
/// the real texture cannot be loaded, and by the tests.
pub fn standin(_pattern: u8) -> Record {
    const VINYL: u32 = 0xFF40_4040;
    const RIM: u32 = 0xFF26_2626;
    const HOLE: u32 = 0xFF26_2626;
    let mut px = vec![0u32; 256];
    for y in 0..16usize {
        for x in 0..16usize {
            let (dx, dy) = (x as f32 + 0.5 - 8.0, y as f32 + 0.5 - 8.0);
            let d = (dx * dx + dy * dy).sqrt();
            if d <= 7.6 {
                px[y * 16 + x] = if d >= 6.8 { RIM } else { VINYL };
            }
        }
    }
    px[7 * 16 + 7] = HOLE;
    // the label: the vanilla ring of ten pixels round the hole, two tones (the outer ring yellow, the inner white)
    for (x, y, c) in LABEL_RING {
        px[y * 16 + x] = c;
    }
    Record { size: 16, px }
}

/// The ten label pixels of the vanilla records (x, y at 16 x 16) and the tones the stand-in gives them.
const LABEL_RING: [(usize, usize, u32); 10] = [
    (6, 6, 0xFFFF_D800),
    (7, 6, 0xFFFF_D800),
    (8, 6, 0xFFFF_D800),
    (5, 7, 0xFFFF_D800),
    (6, 7, 0xFFFF_D800),
    (8, 7, 0xFFFF_FFFF),
    (9, 7, 0xFFFF_FFFF),
    (6, 8, 0xFFFF_FFFF),
    (7, 8, 0xFFFF_FFFF),
    (8, 8, 0xFFFF_FFFF),
];

// ---------------------------------------------------------------------------------------------------------------- the label

/// Which group a pixel of the label is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// Not the label: the record's own pixel.
    Vinyl,
    /// The label's group A (the darker tone).
    A,
    /// The label's group B (the lighter tone).
    B,
}

/// The label of a record: per pixel its group and its shade (the brightness relative to the brightest pixel of its group, 0..=1).
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub size: usize,
    pub cell: Vec<Cell>,
    pub shade: Vec<f32>,
}

fn channels(argb: u32) -> (f32, f32, f32, f32) {
    ((argb >> 16 & 0xFF) as f32 / 255.0, (argb >> 8 & 0xFF) as f32 / 255.0, (argb & 0xFF) as f32 / 255.0, (argb >> 24) as f32 / 255.0)
}

/// The brightness of a colour (Rec. 601 luma), 0..=1.
fn luma(argb: u32) -> f32 {
    let (r, g, b, _) = channels(argb);
    0.299 * r + 0.587 * g + 0.114 * b
}

/// Whether the pixel `argb` at texel `(x, y)` of a `size` x `size` record is a label pixel: opaque, inside the zone round the hole (the vanilla label's ring
/// reaches 2 pixels from the hole's pixel, at 16 x 16; the zone is 2.6) and not the dark grey of the vinyl: a colour (saturated and not dark), bright (white,
/// yellow) or black. The vinyl palette of all twelve records is greys from 0x11 to 0x51 (value 0.07..0.32), so those stay.
pub fn is_label_pixel(size: usize, x: usize, y: usize, argb: u32) -> bool {
    if argb >> 24 < 128 {
        return false;
    }
    let k = size as f32 / 16.0;
    let (dx, dy) = ((x as f32 + 0.5) / k - 7.5, (y as f32 + 0.5) / k - 7.5);
    if (dx * dx + dy * dy).sqrt() > 2.6 {
        return false;
    }
    let (r, g, b, _) = channels(argb);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let sat = if max > 0.0 { (max - min) / max } else { 0.0 };
    // (a dark tinted pixel, like the navy of the "wait" record's hole, is shading of the vinyl, not label)
    (sat >= 0.2 && max >= 0.3) || max >= 0.55 || max < 0.06
}

/// Finds the label of a record and splits it in the groups A / B with its shading (see the module's text). A picture with no label pixel gives an all-`Vinyl`
/// label (the disc is then the record, whatever the colours).
pub fn analyse(size: usize, px: &[u32]) -> Label {
    let n = size * size;
    let mut cell = vec![Cell::Vinyl; n];
    let mut shade = vec![1.0f32; n];
    if px.len() < n || size == 0 {
        return Label { size, cell: vec![Cell::Vinyl; size * size], shade: vec![1.0; size * size] };
    }
    let label: Vec<usize> = (0..n).filter(|&i| is_label_pixel(size, i % size, i / size, px[i])).collect();
    if label.is_empty() {
        return Label { size, cell, shade };
    }
    let ys: Vec<f32> = label.iter().map(|&i| luma(px[i])).collect();
    let (lo, hi) = (ys.iter().cloned().fold(f32::MAX, f32::min), ys.iter().cloned().fold(f32::MIN, f32::max));
    let k = size as f32 / 16.0;
    let mut in_b = vec![false; label.len()];
    if hi - lo < 0.10 {
        // one tone: the diagonal, top left A, bottom right B
        for (j, &i) in label.iter().enumerate() {
            let (dx, dy) = ((i % size) as f32 + 0.5, (i / size) as f32 + 0.5);
            in_b[j] = (dx + dy) / k - 15.0 > 0.0;
        }
    } else {
        // two tones: 1-D two-means, the lighter cluster is B
        let (mut c0, mut c1) = (lo, hi);
        for _ in 0..12 {
            let (mut s0, mut n0, mut s1, mut n1) = (0.0, 0, 0.0, 0);
            for &y in &ys {
                if (y - c0).abs() <= (y - c1).abs() {
                    s0 += y;
                    n0 += 1;
                } else {
                    s1 += y;
                    n1 += 1;
                }
            }
            if n0 > 0 {
                c0 = s0 / n0 as f32;
            }
            if n1 > 0 {
                c1 = s1 / n1 as f32;
            }
        }
        for (j, &y) in ys.iter().enumerate() {
            in_b[j] = (y - c0).abs() > (y - c1).abs();
        }
    }
    // the shade: the brightness against the brightest pixel of the pixel's group (a black group is all shade 1)
    let mut top = [0.0f32; 2];
    for (j, &y) in ys.iter().enumerate() {
        let g = usize::from(in_b[j]);
        top[g] = top[g].max(y);
    }
    for (j, &i) in label.iter().enumerate() {
        let g = usize::from(in_b[j]);
        cell[i] = if in_b[j] { Cell::B } else { Cell::A };
        shade[i] = if top[g] > 0.0 { (ys[j] / top[g]).clamp(0.0, 1.0) } else { 1.0 };
    }
    Label { size, cell, shade }
}

/// `rgb` (0xRRGGBB) times `shade`, as an opaque ARGB.
fn shaded(rgb: u32, shade: f32) -> u32 {
    let ch = |c: u32| ((c as f32 * shade).round() as u32).min(255);
    0xFF00_0000 | ch(rgb >> 16 & 0xFF) << 16 | ch(rgb >> 8 & 0xFF) << 8 | ch(rgb & 0xFF)
}

/// Layer 0 of a disc: the record with every label pixel in colour `a` (0xRRGGBB) times its shade. Everything else is the record's pixel, untouched.
pub fn layer_a(rec: &Record, label: &Label, a: u32) -> Vec<u32> {
    (0..rec.px.len()).map(|i| if label.cell.get(i).is_some_and(|c| *c != Cell::Vinyl) { shaded(a, label.shade[i]) } else { rec.px[i] }).collect()
}

/// Layer 1 of a disc (to be tinted by colour B): the B group's pixels as grey shades, transparent elsewhere.
pub fn layer_b(label: &Label) -> Vec<u32> {
    (0..label.cell.len())
        .map(|i| {
            if label.cell[i] == Cell::B {
                let g = (label.shade[i] * 255.0).round() as u32;
                0xFF00_0000 | g << 16 | g << 8 | g
            } else {
                0
            }
        })
        .collect()
}

/// `argb` multiplied by the colour `rgb` (0xRRGGBB), as the tint of a layer does.
fn tinted(argb: u32, rgb: u32) -> u32 {
    let mul = |c: u32, t: u32| (c * t + 127) / 255;
    let (r, g, b) = (mul(argb >> 16 & 0xFF, rgb >> 16 & 0xFF), mul(argb >> 8 & 0xFF, rgb >> 8 & 0xFF), mul(argb & 0xFF, rgb & 0xFF));
    (argb & 0xFF00_0000) | r << 16 | g << 8 | b
}

/// The finished picture of a look at the record's own size: layer 0, the B group's layer over it tinted by colour B.
pub fn composite_full(rec: &Record, look: DiscLook) -> Vec<u32> {
    let (a, b) = look.clamped().rgb();
    let label = analyse(rec.size, &rec.px);
    let (l0, l1) = (layer_a(rec, &label, a), layer_b(&label));
    (0..l0.len()).map(|i| if l1[i] != 0 { tinted(l1[i], b) } else { l0[i] }).collect()
}

/// The finished 16 x 16 picture of a disc (the Disc Lathe's cells and the tests; a record of another size is sampled).
pub fn composite(look: DiscLook) -> [u32; 256] {
    let look = look.clamped();
    let recs = records();
    let rec = &recs[look.pattern as usize];
    let full = composite_full(rec, look);
    let mut out = [0u32; 256];
    for y in 0..PICTURE {
        for x in 0..PICTURE {
            out[y * PICTURE + x] = full.get((y * rec.size / PICTURE) * rec.size + x * rec.size / PICTURE).copied().unwrap_or(0);
        }
    }
    out
}

/// A generated sprite for the items atlas: its name, its side and its ARGB pixels.
pub type GeneratedSprite = (String, usize, Vec<u32>);

/// The twelve records (a missing or broken one is the stand-in) and every layer sprite for the items atlas made from them.
fn build(recs: Vec<Option<Record>>) -> (Vec<Record>, Vec<GeneratedSprite>) {
    let recs: Vec<Record> = recs.into_iter().enumerate().map(|(p, r)| r.filter(|r| r.size > 0 && r.px.len() == r.size * r.size).unwrap_or_else(|| standin(p as u8))).collect();
    let n = names();
    let mut out = Vec::with_capacity(DISC_PATTERNS as usize * 17);
    for (p, rec) in recs.iter().enumerate() {
        let label = analyse(rec.size, &rec.px);
        for a in 0..16usize {
            out.push((n.0[p * 16 + a].to_string(), rec.size, layer_a(rec, &label, dye(a))));
        }
        out.push((n.1[p].to_string(), rec.size, layer_b(&label)));
    }
    (recs, out)
}

/// [`build`], and the records are kept for [`composite`].
pub fn sprites_from(recs: Vec<Option<Record>>) -> Vec<GeneratedSprite> {
    let (recs, out) = build(recs);
    *RECORDS.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(recs));
    out
}

/// The 0xRRGGBB of dye `i`.
fn dye(i: usize) -> u32 {
    mc_core::custom_art::tag::DYE_RGB[i.min(15)]
}

/// The sprites for the atlas: the twelve `record_<name>` textures of the loaded resources (a missing one is a stand-in).
pub fn sprites(res: &mut crate::resources::Resources) -> Vec<GeneratedSprite> {
    let recs = (0..DISC_PATTERNS)
        .map(|p| {
            let l = crate::atlas::load_sprite(res, "items", &record_sprite(p))?;
            let size = l.width.max(0) as usize;
            let px = l.frames.into_iter().next()?;
            Some(Record { size, px })
        })
        .collect();
    sprites_from(recs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(px: &[u32; 256], x: usize, y: usize) -> u32 {
        px[y * 16 + x]
    }

    /// A record like the vanilla ones with a label of the given tones: `(x, y, colour)` for the ten label pixels.
    fn record_with(label: [u32; 10]) -> Record {
        let mut r = standin(0);
        for (i, (x, y, _)) in LABEL_RING.iter().enumerate() {
            r.px[y * 16 + x] = label[i];
        }
        r
    }

    #[test]
    fn the_label_is_the_coloured_pixels_round_the_hole_and_nothing_else() {
        let r = standin(0);
        let l = analyse(16, &r.px);
        let label: Vec<usize> = (0..256).filter(|&i| l.cell[i] != Cell::Vinyl).collect();
        let want: Vec<usize> = { let mut v: Vec<usize> = LABEL_RING.iter().map(|(x, y, _)| y * 16 + x).collect(); v.sort(); v };
        assert_eq!(label, want, "exactly the ring of ten");
        // the vinyl greys (every shade of the vanilla records), the hole and the transparent corner are never label, wherever they are
        for grey in [0x40u32, 0x51, 0x26, 0x28, 0x21, 0x11] {
            let argb = 0xFF00_0000 | grey << 16 | grey << 8 | grey;
            for (x, y) in [(6, 6), (7, 7), (9, 7), (8, 8)] {
                assert!(!is_label_pixel(16, x, y, argb), "grey {grey:x} at {x},{y}");
            }
        }
        assert!(!is_label_pixel(16, 6, 6, 0), "transparent");
        assert!(!is_label_pixel(16, 7, 7, 0xFF1F_1F35), "the dark navy of a hole is vinyl shading");
        // white, yellow, a colour and black count inside the zone and not outside it
        for c in [0xFFFF_FFFFu32, 0xFFFF_D800, 0xFF4C_FF00, 0xFF1F_6800, 0xFF00_0000] {
            assert!(is_label_pixel(16, 6, 6, c), "{c:x}");
            assert!(!is_label_pixel(16, 2, 8, c), "{c:x} far from the hole");
        }
    }

    #[test]
    fn the_zone_scales_with_the_texture_size() {
        // at 32 x 32 the same label sits on 2 x 2 texels each
        let mut big = vec![0xFF40_4040u32; 32 * 32];
        for (x, y, c) in LABEL_RING {
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                big[(y * 2 + dy) * 32 + x * 2 + dx] = c;
            }
        }
        let l = analyse(32, &big);
        assert_eq!(l.cell.iter().filter(|c| **c != Cell::Vinyl).count(), 40);
    }

    #[test]
    fn two_tones_split_dark_to_a_and_light_to_b_and_keep_their_shading() {
        // cat: bright green with dark green pixels
        let mut tones = [0xFF4C_FF00u32; 10];
        tones[1] = 0xFF1F_6800;
        tones[4] = 0xFF1F_6800;
        let r = record_with(tones);
        let l = analyse(16, &r.px);
        let idx = |k: usize| LABEL_RING[k].1 * 16 + LABEL_RING[k].0;
        assert_eq!(l.cell[idx(1)], Cell::A, "the dark tone is A");
        assert_eq!(l.cell[idx(0)], Cell::B, "the light tone is B");
        assert!((l.shade[idx(0)] - 1.0).abs() < 1e-6 && (l.shade[idx(1)] - 1.0).abs() < 1e-6, "the brightest of each group is shade 1");
        // three tones (wait): the shades fall between
        let tones = [0xFF63_8ECB, 0xFF81_A9E2, 0xFF63_8ECB, 0xFF81_A9E2, 0xFF48_74B3, 0xFF48_74B3, 0xFF63_8ECB, 0xFF81_A9E2, 0xFF63_8ECB, 0xFF81_A9E2];
        let l = analyse(16, &record_with(tones).px);
        let shades: Vec<f32> = LABEL_RING.iter().map(|(x, y, _)| l.shade[y * 16 + x]).collect();
        assert!(shades.iter().all(|s| (0.0..=1.0).contains(s)));
        assert!(shades.contains(&1.0) && shades.iter().any(|s| *s < 0.95), "{shades:?}");
        // the darkest tone has the lowest shade
        assert!(shades[4] <= shades.iter().cloned().fold(f32::MAX, f32::min) + 1e-6);
    }

    #[test]
    fn one_tone_is_split_along_the_diagonal_and_black_or_white_labels_work() {
        for tone in [0xFFE2_543Bu32, 0xFF00_0000, 0xFFFF_FFFF] {
            let r = record_with([tone; 10]);
            let l = analyse(16, &r.px);
            let cells: Vec<Cell> = LABEL_RING.iter().map(|(x, y, _)| l.cell[y * 16 + x]).collect();
            assert!(cells.contains(&Cell::A) && cells.contains(&Cell::B), "{tone:x}: both colours are used");
            // top left is A, bottom right B
            assert_eq!(l.cell[6 * 16 + 6], Cell::A);
            assert_eq!(l.cell[8 * 16 + 8], Cell::B);
            // a flat label is all full shade (a black label is not a dark one)
            assert!(LABEL_RING.iter().all(|(x, y, _)| l.shade[y * 16 + x] == 1.0), "{tone:x}");
        }
    }

    #[test]
    fn a_recoloured_disc_is_the_record_outside_the_label_and_the_two_colours_inside() {
        let rec = standin(0);
        let look = DiscLook { pattern: 0, color_a: 1, color_b: 15 };
        let full = composite_full(&rec, look);
        let l = analyse(16, &rec.px);
        let (red, white) = (0xFFB3_312Cu32, 0xFFF0_F0F0u32);
        for (i, c) in full.iter().enumerate() {
            if l.cell[i] == Cell::Vinyl {
                assert_eq!(*c, rec.px[i], "pixel {i} outside the label is the record's");
            }
        }
        // the yellow (darker) ring is A, the white one B (white dye 0xf0f0f0: the shade-1 pixels are exactly the dye)
        assert_eq!(full[6 * 16 + 6], red);
        assert_eq!(full[8 * 16 + 8], white);
        assert_eq!(full[7 * 16 + 7], rec.px[7 * 16 + 7], "the hole is untouched");
        assert!(full.iter().all(|c| *c == 0 || c >> 24 == 0xFF), "opaque or transparent only");
    }

    #[test]
    fn the_two_layers_draw_the_composite() {
        let rec = standin(0);
        let l = analyse(16, &rec.px);
        let a = layer_a(&rec, &l, 0x3b511a);
        let b = layer_b(&l);
        assert_eq!(a.len(), 256);
        assert_eq!(b.iter().filter(|c| **c != 0).count(), l.cell.iter().filter(|c| **c == Cell::B).count());
        // layer 0 is the record outside the label and has no transparent hole where the record has none
        for (i, c) in a.iter().enumerate() {
            assert_eq!(c >> 24, rec.px[i] >> 24, "alpha of {i}");
        }
        // layer 1 shows no vinyl
        assert!((0..256).all(|i| l.cell[i] == Cell::B || b[i] == 0));
    }

    #[test]
    fn composite_uses_the_stitched_records_and_clamps() {
        let px = composite(DiscLook { pattern: 0, color_a: 1, color_b: 15 });
        assert_eq!(at(&px, 0, 0), 0, "the corner is outside");
        assert_ne!(at(&px, 8, 3), 0, "the disc");
        let _ = composite(DiscLook { pattern: 255, color_a: 255, color_b: 255 });
        // sprites_from makes 12 x (16 + 1) sprites and a missing record is a stand-in
        let (_, all) = build((0..DISC_PATTERNS).map(|p| if p == 3 { None } else { Some(standin(p)) }).collect());
        assert_eq!(all.len(), DISC_PATTERNS as usize * 17);
        assert!(all.iter().all(|(_, s, px)| px.len() == s * s));
        let names: std::collections::HashSet<&str> = all.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(names.len(), all.len(), "every sprite name is its own");
        let look = DiscLook { pattern: 4, color_a: 9, color_b: 2 };
        assert!(names.contains(sprite_names(look)[0]) && names.contains(sprite_names(look)[1]));
        assert_eq!(sprite_names(look), ["ca_disc_4_a9", "ca_disc_4_b"]);
        assert_eq!(record_sprite(10), "record_11");
    }

    #[test]
    fn a_pack_with_a_larger_or_broken_record_does_not_panic() {
        // a record of 32 x 32, one with the wrong pixel count (stand-in), a picture with no label at all
        let big = Record { size: 32, px: vec![0xFF40_4040; 32 * 32] };
        let (recs, all) = build((0..DISC_PATTERNS).map(|p| if p == 0 { Some(big.clone()) } else if p == 1 { Some(Record { size: 16, px: vec![0; 3] }) } else { None }).collect());
        assert_eq!(all[0].1, 32);
        assert_eq!(all[17].1, 16, "the broken record is a stand-in");
        assert_eq!(recs[1], standin(1));
        let full = composite_full(&big, DiscLook { pattern: 0, color_a: 1, color_b: 2 });
        assert_eq!(full, big.px, "with no label, the record is left as it is");
    }
}
