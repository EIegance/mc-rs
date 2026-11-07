//! EXT-CTM (not vanilla; an extension): OptiFine-style connected textures for glass, glass panes and iron bars.
//!
//! A glass face whose neighbour in the face's plane is glass too loses its border on that side, so a wall of glass is one seamless sheet; a pane
//! or a bar next to the same pane or bar does the same where they join. The textures are made here from the vanilla ones when the block atlas is
//! stitched (no image asset): of a tile (`glass`, `iron_bars`) the border ring on each connected side is made fully transparent (the interior, the
//! streaks, stays), and where two connected sides meet but the diagonal neighbour is not connected, the corner pixel keeps the border (the "inner
//! corner" dot of the 47-tile set). The iron bars are the exception ([`make_variant_grille`]): their bars run to the tile's edge and have no frame, so
//! a joined border pixel there is the pixel inside it, not clear (a clear one cut every bar at each joint). Only the outer boundary of a whole glass area keeps its frame, as in OptiFine / CTM-mod glass. The tiles are sprites named `<base>_ctm_<key>` (see [`variant_name`]) that the atlas holds only while the option is on, so
//! with `connected_textures=off` the atlas, the meshes and the picture are the original's.
//!
//! The mesher (`block_renderer.rs`, shared by both renderers) picks the tile of a face from the neighbours: [`key`] turns the eight neighbours in
//! the face's plane into the tile's number.

/// `connected_textures`: which blocks get connected textures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum CtmLevel {
    /// Vanilla: every block face has its own border.
    #[default]
    Off,
    /// Only what the resource pack's CTM files say (`ctm_pack.rs`); none of the built-in looks.
    Pack,
    /// Glass blocks.
    Glass,
    /// Glass blocks, glass panes and iron bars.
    GlassPanes,
}

impl CtmLevel {
    /// The setting is a switch: `off` (also `false`, `no`, `0`) is [`CtmLevel::Off`]; `on` and every old word of the former choice (`pack`, `glass`,
    /// `glass+panes`, ...) is [`CtmLevel::GlassPanes`], everything together (glass, stained glass, panes, bars and the resource pack's rules). Only
    /// an empty value is no answer.
    pub fn parse(v: &str) -> Option<CtmLevel> {
        match v.trim().to_ascii_lowercase().as_str() {
            "" => None,
            "off" | "false" | "no" | "0" => Some(CtmLevel::Off),
            _ => Some(CtmLevel::GlassPanes),
        }
    }

    /// The value in the options file (`on` for every level above off).
    pub fn as_str(self) -> &'static str {
        if self == CtmLevel::Off { "off" } else { "on" }
    }
}

/// The sprites that get connected variants, and the level that makes them (`glass` is the face of the glass block and of the pane). The 16 stained
/// glass colours of the backports (`bp_glass_<colour>`, the face of stained glass and of its pane) follow clear glass: their tiles are made the same
/// way, but only for those present in the atlas (the sprites are stitched only while `bp_stained_glass` is on).
pub fn bases() -> Vec<(&'static str, CtmLevel)> {
    let mut v = vec![("glass", CtmLevel::Glass), ("iron_bars", CtmLevel::GlassPanes)];
    v.extend(crate::backport_blocks::stained_glass_sprites().iter().map(|n| (*n, CtmLevel::Glass)));
    v
}

/// The tile key bits: a connected side (the neighbour in that direction of the texture is the same block), ...
pub const LEFT: u8 = 1;
pub const RIGHT: u8 = 2;
pub const UP: u8 = 4;
pub const DOWN: u8 = 8;
/// ... and a corner that keeps its border pixels: both sides at the corner are connected but the diagonal neighbour is not.
pub const DOT_UL: u8 = 16;
pub const DOT_UR: u8 = 32;
pub const DOT_DL: u8 = 64;
pub const DOT_DR: u8 = 128;

/// The key of the tile for the eight neighbours of a face in its plane (true = the same block): `l r u d` the sides, then `ul ur dl dr` the
/// diagonals, all as seen on the texture.
#[allow(clippy::too_many_arguments)]
pub fn key(l: bool, r: bool, u: bool, d: bool, ul: bool, ur: bool, dl: bool, dr: bool) -> u8 {
    let mut k = 0;
    for (on, bit) in [(l, LEFT), (r, RIGHT), (u, UP), (d, DOWN)] {
        if on {
            k |= bit;
        }
    }
    for (on, bit) in [(l && u && !ul, DOT_UL), (r && u && !ur, DOT_UR), (l && d && !dl, DOT_DL), (r && d && !dr, DOT_DR)] {
        if on {
            k |= bit;
        }
    }
    k
}

/// Whether `k` is a key [`key`] can make: a corner keeps its border only when both its sides are connected.
pub fn is_valid(k: u8) -> bool {
    [(DOT_UL, LEFT | UP), (DOT_UR, RIGHT | UP), (DOT_DL, LEFT | DOWN), (DOT_DR, RIGHT | DOWN)].iter().all(|&(dot, sides)| k & dot == 0 || k & sides == sides)
}

/// All the keys: 47 tiles.
pub fn valid_keys() -> Vec<u8> {
    (0..=255u8).filter(|&k| is_valid(k)).collect()
}

/// The name of the sprite with the tile `k` of `base`.
pub fn variant_name(base: &str, k: u8) -> String {
    format!("{base}_ctm_{k:02x}")
}

/// The tile `k` made of `src` (`w` x `w` ARGB pixels): see the module text. The border ring is `w / 16` pixels wide (at least one). On a connected
/// side its pixels are fully transparent (the interior, the streaks, stays); where a connected side meets an unconnected one, the corner pixels
/// carry on the line of the unconnected side (the neighbouring pixel of that line); where two connected sides meet the corner is transparent too,
/// unless the diagonal neighbour is not connected: then the original corner pixel stays (the inner-corner dot).
pub fn make_variant(src: &[u32], w: i32, k: u8) -> Vec<u32> {
    make_variant_with(src, w, k, Mode::Clear)
}

/// Whether the sprite `base` is a grille (iron bars: vertical bars and rungs that run to the tile's edge, no frame): its tiles are made with
/// [`make_variant_grille`].
pub fn is_grille(base: &str) -> bool {
    base == "iron_bars"
}

/// The tile `k` of a grille (iron bars): a joined border pixel is the pixel just inside the border (the band mirrored about its inner edge) instead
/// of clear. A bar that runs to the edge of the tile (the vertical bars, the end of a rung) then goes on across the joint; a clear border would cut
/// every bar and rung there, so a column or a run of bars would read as separate boxes (CTM-BARS, user 2026-11-06). A tile with a frame loses it.
pub fn make_variant_grille(src: &[u32], w: i32, k: u8) -> Vec<u32> {
    make_variant_with(src, w, k, Mode::Mirror)
}

/// Whether the sprite `base` is a filled tint (a stained glass colour: a translucent colour over the whole face, with a border ring) rather than
/// a clear sheet with a frame: its tiles are made with [`make_variant_filled`].
pub fn is_filled(base: &str) -> bool {
    base.starts_with("bp_glass_") && !base.starts_with("bp_glass_pane_")
}

/// The tile `k` of a filled tint (stained glass): like [`make_variant`], but a joined border pixel takes the tint of the nearest pixel inside the
/// border instead of going transparent (which would leave a clear line between two blocks of the same colour). The interior and the border of the
/// unconnected sides are the sprite's own.
pub fn make_variant_filled(src: &[u32], w: i32, k: u8) -> Vec<u32> {
    make_variant_with(src, w, k, Mode::Fill)
}

/// The background of a filled tint: the pixel value that most of the interior (inside the border ring) has, when it is at least half of it. The 1.12
/// stained glass textures are a flat translucent colour (102 / 255 alpha) with a few lighter streak pixels, some of them in the column / row next to the
/// border; `None` for a tint without such a flat background (a gradient or a pattern: the border then copies the nearest pixel).
pub fn flat_background(src: &[u32], w: i32, b: i32) -> Option<u32> {
    let mut counts: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
    for py in b..w - b {
        for px in b..w - b {
            *counts.entry(src[(py * w + px) as usize]).or_default() += 1;
        }
    }
    let total = ((w - 2 * b) * (w - 2 * b)) as u32;
    // (the most frequent value; the larger value on a tie, so the answer does not depend on the hash order)
    let (&v, &n) = counts.iter().max_by_key(|(&v, &n)| (n, v))?;
    (n * 2 >= total).then_some(v)
}

/// What a joined border pixel becomes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Clear glass and panes: transparent.
    Clear,
    /// Stained glass: the tint.
    Fill,
    /// Iron bars: the pixel just inside the border.
    Mirror,
}

fn make_variant_with(src: &[u32], w: i32, k: u8, mode: Mode) -> Vec<u32> {
    let fill = mode == Mode::Fill;
    assert_eq!(src.len(), (w * w) as usize, "a square tile");
    let b = (w / 16).max(1);
    // the pixel of the unconnected line that a corner pixel carries on: the band's own pixel next to the corner, mirrored about the band's inner edge
    let along_left = |p: i32| 2 * b - 1 - p;
    let along_right = |p: i32| 2 * (w - b) - 1 - p;
    let mut out = src.to_vec();
    let background = if fill { flat_background(src, w, b) } else { None };
    // (a removed border pixel: clear, or the tint of the nearest pixel inside the border; where the tint has a flat background the pixel is that
    // background, so a streak pixel next to the border is not copied into the border: two blocks side by side would show it two pixels wide)
    let gone = |px: i32, py: i32| -> u32 {
        if mode == Mode::Mirror {
            // (each coordinate that is in a border band goes to the pixel inside the band)
            let m = |p: i32| if p < b { along_left(p) } else if p >= w - b { along_right(p) } else { p };
            src[(m(py) * w + m(px)) as usize]
        } else if !fill {
            0
        } else if let Some(bg) = background {
            bg
        } else {
            src[(py.clamp(b, w - b - 1) * w + px.clamp(b, w - b - 1)) as usize]
        }
    };
    for py in 0..w {
        for px in 0..w {
            let left = px < b;
            let right = px >= w - b;
            let top = py < b;
            let bottom = py >= w - b;
            let hc = (left && k & LEFT != 0) || (right && k & RIGHT != 0);
            let vc = (top && k & UP != 0) || (bottom && k & DOWN != 0);
            let dot = (top && left && k & DOT_UL != 0) || (top && right && k & DOT_UR != 0) || (bottom && left && k & DOT_DL != 0) || (bottom && right && k & DOT_DR != 0);
            let corner = (left || right) && (top || bottom);
            let o = (py * w + px) as usize;
            if corner {
                if hc && vc {
                    if !dot {
                        out[o] = gone(px, py);
                    }
                } else if hc {
                    // (the line of the top / bottom border goes on to the edge)
                    let sx = if left { along_left(px) } else { along_right(px) };
                    out[o] = src[(py * w + sx) as usize];
                } else if vc {
                    let sy = if top { along_left(py) } else { along_right(py) };
                    out[o] = src[(sy * w + px) as usize];
                }
            } else if ((left || right) && hc) || ((top || bottom) && vc) {
                out[o] = gone(px, py);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 16 x 16 tile: border pixels 9, inside 1, and the pixel at (1, 1) 5 (a highlight).
    fn tile() -> Vec<u32> {
        let mut t = vec![1u32; 256];
        for i in 0..16 {
            for edge in [(i, 0), (i, 15), (0, i), (15, i)] {
                t[edge.1 * 16 + edge.0] = 9;
            }
        }
        t[16 + 1] = 5;
        t
    }

    fn at(t: &[u32], x: usize, y: usize) -> u32 {
        t[y * 16 + x]
    }

    #[test]
    fn there_are_47_tiles_and_every_key_that_can_occur_is_one_of_them() {
        let keys = valid_keys();
        assert_eq!(keys.len(), 47);
        for bits in 0..256u32 {
            let (l, r, u, d, ul, ur, dl, dr) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0, bits & 16 != 0, bits & 32 != 0, bits & 64 != 0, bits & 128 != 0);
            assert!(keys.contains(&key(l, r, u, d, ul, ur, dl, dr)), "{bits}");
        }
        let names: std::collections::HashSet<String> = keys.iter().map(|&k| variant_name("glass", k)).collect();
        assert_eq!(names.len(), 47);
        assert_eq!(variant_name("glass", 0), "glass_ctm_00");
        assert_eq!(variant_name("iron_bars", 0xff), "iron_bars_ctm_ff");
    }

    #[test]
    fn a_corner_keeps_its_border_only_where_two_connected_sides_meet_at_an_unconnected_diagonal() {
        // all eight neighbours: seamless; the diagonal missing: that corner is a dot; a side alone: no dot
        assert_eq!(key(true, true, true, true, true, true, true, true), 15);
        assert_eq!(key(true, true, true, true, false, true, true, true), 15 | DOT_UL);
        assert_eq!(key(true, false, true, false, false, false, false, false), LEFT | UP | DOT_UL);
        assert_eq!(key(true, false, false, false, false, false, false, false), LEFT);
        // (a diagonal that is the same block without its sides changes nothing)
        assert_eq!(key(false, false, false, false, true, true, true, true), 0);
    }

    #[test]
    fn no_connection_is_the_vanilla_tile_and_a_connected_side_loses_its_border() {
        let t = tile();
        assert_eq!(make_variant(&t, 16, 0), t);
        let left = make_variant(&t, 16, LEFT);
        for y in 1..15 {
            // column 0 is transparent, the interior is untouched
            assert_eq!(at(&left, 0, y), 0, "row {y}");
            for x in 1..15 {
                assert_eq!(at(&left, x, y), at(&t, x, y));
            }
        }
        assert_eq!(at(&left, 15, 8), 9);
        assert_eq!(at(&left, 8, 0), 9);
        assert_eq!(at(&left, 8, 15), 9);
        // the corner at the connected side takes the line of the other side on: (0, 0) is the top border's pixel (1, 0)
        assert_eq!(at(&left, 0, 0), 9);
        assert_eq!(at(&left, 0, 15), 9);
    }

    #[test]
    fn two_connected_sides_meeting_give_a_dot_or_a_transparent_corner() {
        let t = tile();
        let dot = make_variant(&t, 16, LEFT | UP | DOT_UL);
        assert_eq!(at(&dot, 0, 0), 9, "the dot");
        assert_eq!(at(&dot, 1, 0), 0, "the top border is gone");
        assert_eq!(at(&dot, 0, 1), 0, "the left border is gone");
        let seamless = make_variant(&t, 16, LEFT | UP);
        assert_eq!(at(&seamless, 0, 0), 0, "no dot: transparent");
        // all sides, all diagonals: no border pixel is left, the interior is the glass's
        let all = make_variant(&t, 16, 15);
        for y in 0..16 {
            for x in 0..16 {
                let inside = (1..15).contains(&x) && (1..15).contains(&y);
                assert_eq!(at(&all, x, y), if inside { at(&t, x, y) } else { 0 }, "({x}, {y})");
            }
        }
    }

    /// A stained glass tile: a translucent tint inside (alpha 0x80), a more opaque border ring (alpha 0xc0).
    fn stained(rgb: u32) -> Vec<u32> {
        let mut t = vec![0x8000_0000 | rgb; 256];
        for y in 0..16usize {
            for x in 0..16usize {
                if x == 0 || y == 0 || x == 15 || y == 15 {
                    t[y * 16 + x] = 0xc000_0000 | rgb;
                }
            }
        }
        t
    }

    #[test]
    fn a_filled_tint_keeps_its_fill_where_the_border_is_joined() {
        let t = stained(0x3040a0);
        let fill = 0x8000_0000 | 0x3040a0;
        let ring = 0xc000_0000 | 0x3040a0;
        for k in valid_keys() {
            let v = make_variant_filled(&t, 16, k);
            for y in 0..16usize {
                for x in 0..16usize {
                    let inside = (1..15).contains(&x) && (1..15).contains(&y);
                    let p = v[y * 16 + x];
                    if inside {
                        assert_eq!(p, t[y * 16 + x], "interior ({x}, {y}) of tile {k:02x}");
                    }
                    // never clear: every pixel is the tint or its border
                    assert!(p == fill || p == ring, "({x}, {y}) of tile {k:02x} is {p:08x}");
                }
            }
            // a joined side has no border pixel left (except a dot's corner pixel)
            let bits = [(LEFT, (0usize, 8usize)), (RIGHT, (15, 8)), (UP, (8, 0)), (DOWN, (8, 15))];
            for (bit, (x, y)) in bits {
                assert_eq!(v[y * 16 + x] == fill, k & bit != 0, "side {bit} of tile {k:02x}");
            }
        }
        // no connection: the sprite itself
        assert_eq!(make_variant_filled(&t, 16, 0), t);
        // the dot keeps its corner pixel
        assert_eq!(make_variant_filled(&t, 16, LEFT | UP | DOT_UL)[0], ring);
        assert_eq!(make_variant_filled(&t, 16, LEFT | UP)[0], fill);
        // wider borders (32 x 32: 2 pixels)
        let mut big = vec![0x80112233u32; 32 * 32];
        for y in 0..32usize {
            for x in 0..32usize {
                if x < 2 || y < 2 || x >= 30 || y >= 30 {
                    big[y * 32 + x] = 0xc0112233;
                }
            }
        }
        let v = make_variant_filled(&big, 32, 15);
        assert!(v.iter().all(|&p| p == 0x80112233), "all joined: the tint everywhere");
    }

    /// The 1.12 stained glass look: a flat translucent background with a few lighter streak pixels, one of them in the column next to the border
    /// ring. A joined side is the background there: copying the streak pixel into the ring would show it two pixels wide (CTM-EDGE, user 2026-11-06).
    #[test]
    fn a_joined_border_pixel_is_the_background_not_a_copy_of_a_streak_pixel() {
        let bg = 0x6600_8000 | 0xff_ffff;
        let streak = 0x8300_8000 | 0xff_ffff;
        let ring = 0xb400_0000 | 0xff_ffff;
        for w in [16usize, 32] {
            let b = w / 16;
            let mut t = vec![bg; w * w];
            for y in 0..w {
                for x in 0..w {
                    if x < b || y < b || x >= w - b || y >= w - b {
                        t[y * w + x] = ring;
                    }
                }
            }
            // streak pixels right inside the border on every side (the 16 px texture has them at column 14 rows 9 and 10, column 1, row 14, row 1)
            let (e, n) = (w - b - 1, w / 2);
            for i in 0..2 {
                t[(n + i) * w + e] = streak;
                t[(n + i) * w + b] = streak;
                t[e * w + n + i] = streak;
                t[b * w + n + i] = streak;
            }
            for k in valid_keys() {
                let v = make_variant_filled(&t, w as i32, k);
                for (bit, xs, ys) in [(LEFT, 0..b, b..w - b), (RIGHT, w - b..w, b..w - b), (UP, b..w - b, 0..b), (DOWN, b..w - b, w - b..w)] {
                    if k & bit == 0 {
                        continue;
                    }
                    for y in ys.clone() {
                        for x in xs.clone() {
                            assert_eq!(v[y * w + x], bg, "w {w} key {k:02x}: joined border pixel ({x}, {y})");
                        }
                    }
                }
                // the streak pixels themselves stay where the sprite has them
                for i in 0..2 {
                    assert_eq!(v[(n + i) * w + e], streak, "w {w} key {k:02x}: streak (right)");
                    assert_eq!(v[e * w + n + i], streak, "w {w} key {k:02x}: streak (bottom)");
                }
            }
        }
        // no flat background (every interior pixel differs): the nearest interior pixel is copied, as before
        assert_eq!(flat_background(&noisy(16), 16, 1), None);
        assert_eq!(flat_background(&stained(0x112233), 16, 1), Some(0x8011_2233));
    }

    /// The backports' real stained glass textures (`vendor-private/backports`, the user's assets; skipped without them): every tile the game builds for
    /// each of the 16 colours has the background colour on every joined side, and the sprite's own interior and unjoined border. Set `CTM_DUMP=<dir>`
    /// to write the alpha of every tile as text.
    #[test]
    fn the_real_stained_glass_tiles_have_the_flat_background_on_every_joined_side() {
        let root = std::env::var("MC_BACKPORTS").map(std::path::PathBuf::from).unwrap_or_else(|_| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor-private/backports"));
        let mut checked = 0;
        for name in crate::backport_blocks::stained_glass_sprites() {
            let Some(l) = crate::atlas::load_sprite_file(&root.join(format!("textures/blocks/{name}.png"))) else { continue };
            let (w, src) = (l.width, &l.frames[0]);
            let wi = w as usize;
            let b = (wi / 16).max(1);
            let bg = flat_background(src, w, b as i32).unwrap_or_else(|| panic!("{name}: no flat background"));
            assert_eq!(bg >> 24, 102, "{name}: the background is 40 % opaque");
            for k in valid_keys() {
                let v = make_variant_filled(src, w, k);
                for y in 0..wi {
                    for x in 0..wi {
                        let hc = (x < b && k & LEFT != 0) || (x >= wi - b && k & RIGHT != 0);
                        let vc = (y < b && k & UP != 0) || (y >= wi - b && k & DOWN != 0);
                        let corner = (x < b || x >= wi - b) && (y < b || y >= wi - b);
                        if !corner && (hc || vc) {
                            assert_eq!(v[y * wi + x], bg, "{name} tile {k:02x}: ({x}, {y}) should be the background");
                        }
                        if corner && hc && vc {
                            let dot = (y < b && x < b && k & DOT_UL != 0) || (y < b && x >= wi - b && k & DOT_UR != 0) || (y >= wi - b && x < b && k & DOT_DL != 0) || (y >= wi - b && x >= wi - b && k & DOT_DR != 0);
                            assert_eq!(v[y * wi + x], if dot { src[y * wi + x] } else { bg }, "{name} tile {k:02x}: corner ({x}, {y})");
                        }
                        // (an interior pixel is the sprite's own)
                        if (b..wi - b).contains(&x) && (b..wi - b).contains(&y) {
                            assert_eq!(v[y * wi + x], src[y * wi + x], "{name} tile {k:02x}: interior ({x}, {y})");
                        }
                    }
                }
                if let Ok(dir) = std::env::var("CTM_DUMP") {
                    let mut text = String::new();
                    for y in 0..wi {
                        text.push_str(&(0..wi).map(|x| format!("{:3}", v[y * wi + x] >> 24)).collect::<Vec<_>>().join(" "));
                        text.push('\n');
                    }
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::fs::write(std::path::Path::new(&dir).join(format!("{name}_{k:02x}.txt")), text);
                }
            }
            checked += 1;
        }
        eprintln!("checked the tiles of {checked} real stained glass colours");
    }

    /// A tile of distinct pixels (every pixel tells where it came from), `w` x `w`.
    fn noisy(w: usize) -> Vec<u32> {
        (0..w * w).map(|i| 0x8000_0000 | ((i as u32).wrapping_mul(2654435761u32) >> 8)).collect()
    }

    fn mirror_x(t: &[u32], w: usize) -> Vec<u32> {
        (0..w * w).map(|i| t[(i / w) * w + (w - 1 - i % w)]).collect()
    }

    fn mirror_y(t: &[u32], w: usize) -> Vec<u32> {
        (0..w * w).map(|i| t[(w - 1 - i / w) * w + i % w]).collect()
    }

    /// The key seen in a mirror: left and right (or up and down) swap, and so do the corners.
    fn mirror_key(k: u8, horizontal: bool) -> u8 {
        let bit = |b: u8| k & b != 0;
        let (l, r, u, d, ul, ur, dl, dr) = (bit(LEFT), bit(RIGHT), bit(UP), bit(DOWN), bit(DOT_UL), bit(DOT_UR), bit(DOT_DL), bit(DOT_DR));
        let f = |on: bool, b: u8| if on { b } else { 0 };
        if horizontal {
            f(r, LEFT) | f(l, RIGHT) | f(u, UP) | f(d, DOWN) | f(ur, DOT_UL) | f(ul, DOT_UR) | f(dr, DOT_DL) | f(dl, DOT_DR)
        } else {
            f(l, LEFT) | f(r, RIGHT) | f(d, UP) | f(u, DOWN) | f(dl, DOT_UL) | f(dr, DOT_UR) | f(ul, DOT_DL) | f(ur, DOT_DR)
        }
    }

    /// The tiles have no preferred side: the tile of the mirror image is the mirror image of the tile, for all 47 keys, plain and filled, on a
    /// 16 and a 32 pixel tile (a border that is one pixel wider on the right than on the left shows as a mismatch here).
    #[test]
    fn the_tiles_are_symmetric_left_to_right_and_top_to_bottom() {
        for w in [16usize, 32] {
            let t = noisy(w);
            let (tx, ty) = (mirror_x(&t, w), mirror_y(&t, w));
            for k in valid_keys() {
                for fill in [false, true] {
                    let make = |src: &[u32], k: u8| if fill { make_variant_filled(src, w as i32, k) } else { make_variant(src, w as i32, k) };
                    assert_eq!(make(&tx, mirror_key(k, true)), mirror_x(&make(&t, k), w), "w {w} key {k:02x} fill {fill}: left / right");
                    assert_eq!(make(&ty, mirror_key(k, false)), mirror_y(&make(&t, k), w), "w {w} key {k:02x} fill {fill}: top / bottom");
                }
            }
        }
    }

    /// A joined side keeps none of the sprite's border pixels (the border ring is `w / 16` pixels), whatever the tile.
    #[test]
    fn a_joined_side_has_no_border_pixel_left_but_the_corner_dots() {
        for w in [16usize, 32, 64] {
            let b = w / 16;
            let t = noisy(w);
            for k in valid_keys() {
                for fill in [false, true] {
                    let v = if fill { make_variant_filled(&t, w as i32, k) } else { make_variant(&t, w as i32, k) };
                    for y in 0..w {
                        for x in 0..w {
                            let corner = (x < b || x >= w - b) && (y < b || y >= w - b);
                            let on_joined = (x < b && k & LEFT != 0) || (x >= w - b && k & RIGHT != 0) || (y < b && k & UP != 0) || (y >= w - b && k & DOWN != 0);
                            if on_joined && !corner {
                                // (a joined edge pixel is transparent, or the tint taken from the pixel beside it inside the ring)
                                if fill {
                                    assert_ne!(v[y * w + x], t[y * w + x], "w {w} key {k:02x}: ({x}, {y}) kept its border");
                                } else {
                                    assert_eq!(v[y * w + x], 0, "w {w} key {k:02x}: ({x}, {y}) kept its border");
                                }
                            }
                            // the pixels inside the ring are never touched
                            if (b..w - b).contains(&x) && (b..w - b).contains(&y) {
                                assert_eq!(v[y * w + x], t[y * w + x]);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn only_the_stained_glass_colours_are_filled_tints() {
        assert!(is_filled("bp_glass_blue") && is_filled("bp_glass_light_blue"));
        assert!(!is_filled("glass") && !is_filled("iron_bars") && !is_filled("bp_glass_pane_top_blue"));
        for n in crate::backport_blocks::stained_glass_sprites() {
            assert!(is_filled(n), "{n}");
        }
    }

    #[test]
    fn larger_tiles_use_a_wider_border() {
        // 32 x 32: the border band is 2 pixels
        let mut t = vec![1u32; 32 * 32];
        for i in 0..32usize {
            for k in 0..2usize {
                t[k * 32 + i] = 9;
                t[(31 - k) * 32 + i] = 9;
                t[i * 32 + k] = 9;
                t[i * 32 + 31 - k] = 9;
            }
        }
        let v = make_variant(&t, 32, RIGHT);
        for y in 4..28 {
            assert_eq!((v[y * 32 + 30], v[y * 32 + 31]), (0, 0), "row {y}");
            assert_eq!(v[y * 32], 9);
        }
    }

    #[test]
    fn the_level_reads_its_words() {
        assert_eq!(CtmLevel::parse("off"), Some(CtmLevel::Off));
        assert_eq!(CtmLevel::parse(" On "), Some(CtmLevel::GlassPanes));
        // (the former choice: every old word but off is on)
        for old in ["pack", " Glass ", "glass+panes", "glass_panes"] {
            assert_eq!(CtmLevel::parse(old), Some(CtmLevel::GlassPanes), "{old}");
        }
        assert_eq!(CtmLevel::parse(""), None);
        assert_eq!((CtmLevel::Off.as_str(), CtmLevel::GlassPanes.as_str()), ("off", "on"));
        for l in [CtmLevel::Off, CtmLevel::GlassPanes] {
            assert_eq!(CtmLevel::parse(l.as_str()), Some(l));
        }
        assert!(CtmLevel::Off < CtmLevel::Pack && CtmLevel::Pack < CtmLevel::Glass && CtmLevel::Glass < CtmLevel::GlassPanes);
    }

    /// The vanilla 1.6.4 `iron_bars` texture (alpha, # opaque): three vertical bars and three rungs, all running to the tile's edge, with no frame.
    const BARS: [&str; 16] = [
        "..##...##...##..", "..##...##...##..", "..#######...##..", "..#######...##..", "..##...##...##..", "..##...##...##..", "..##...##...##..", "####...##...####",
        "####...##...####", "..##...##...##..", "..##...##...##..", "..##...##...##..", "..##...#######..", "..##...#######..", "..##...##...##..", "..##...##...##..",
    ];

    fn bars() -> Vec<u32> {
        BARS.iter().flat_map(|row| row.chars().map(|c| if c == '#' { 0xff80_8080u32 } else { 0 })).collect()
    }

    /// CTM-BARS (user 2026-11-06: "connected textures doesn't look right on iron bars, they aren't connected"): the border of a joined side of the bars is
    /// not cleared (that cut every vertical bar and every rung at each joint, so a column read as separate boxes). The bars of the vanilla texture run to
    /// the tile's edge, so every tile of the 47 is the texture itself: the vertical bars go on over a joint above / below, the rungs over a joint at the
    /// sides, and a corner keeps both.
    #[test]
    fn the_tiles_of_the_vanilla_bars_are_the_texture_itself_so_bars_and_rungs_run_across_every_joint() {
        let t = bars();
        for k in valid_keys() {
            assert_eq!(make_variant_grille(&t, 16, k), t, "key {k:02x}");
        }
        // (the clear border cuts them: the vertical bars' top and bottom pixels, the rung ends)
        let cleared = make_variant(&t, 16, UP | DOWN | LEFT | RIGHT);
        assert_ne!(cleared, t);
        // a vertical join: each vertical bar is opaque in the top and bottom rows
        let v = make_variant_grille(&t, 16, UP | DOWN);
        for x in [2, 3, 7, 8, 12, 13] {
            assert!(v[x] != 0 && v[15 * 16 + x] != 0, "the vertical bar at column {x} is cut");
        }
        // a horizontal join: the middle rung is opaque at both edges of the tile
        let h = make_variant_grille(&t, 16, LEFT | RIGHT);
        for y in [7, 8] {
            assert!(h[y * 16] != 0 && h[y * 16 + 15] != 0, "the rung at row {y} is cut");
        }
        // an L corner (left and down joined, the diagonal not): both stay
        let c = make_variant_grille(&t, 16, LEFT | DOWN | DOT_DL);
        assert!(c[7 * 16] != 0 && c[15 * 16 + 7] != 0);
    }

    /// A grille with a frame (a resource pack's bars): a joined side loses the frame, taking the pixel just inside it (never clear), and the other sides
    /// keep it.
    #[test]
    fn a_framed_grille_loses_its_frame_on_a_joined_side_and_is_never_clear() {
        let t = tile();
        for k in valid_keys() {
            let v = make_variant_grille(&t, 16, k);
            for y in 0..16 {
                for x in 0..16 {
                    let joined = (x == 0 && k & LEFT != 0) || (x == 15 && k & RIGHT != 0) || (y == 0 && k & UP != 0) || (y == 15 && k & DOWN != 0);
                    let dot = [(0, 0, DOT_UL), (15, 0, DOT_UR), (0, 15, DOT_DL), (15, 15, DOT_DR)].iter().any(|&(dx, dy, bit)| (x, y) == (dx, dy) && k & bit != 0);
                    // (a joined side's pixel is the one just inside the border on that axis; the other axis stays; a dot keeps the corner)
                    let mx = if x == 0 && k & LEFT != 0 { 1 } else if x == 15 && k & RIGHT != 0 { 14 } else { x };
                    let my = if y == 0 && k & UP != 0 { 1 } else if y == 15 && k & DOWN != 0 { 14 } else { y };
                    if joined && !dot {
                        assert_eq!(at(&v, x, y), at(&t, mx, my), "key {k:02x}: ({x}, {y})");
                        assert_ne!(at(&v, x, y), 0, "key {k:02x}: ({x}, {y}) is clear");
                    } else {
                        assert_eq!(at(&v, x, y), at(&t, x, y), "key {k:02x}: ({x}, {y})");
                    }
                }
            }
        }
        assert!(is_grille("iron_bars") && !is_grille("glass") && !is_grille("bp_glass_red"));
    }
}
