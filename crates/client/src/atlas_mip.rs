//! The mip chain of the blocks atlas for the Vulkan terrain (slice F5; **not vanilla**, an extension: 1.6.4 uploads one level, see
//! `TextureUtil.upload`). Built on the CPU when the atlas is stitched (or a sprite's animation moves on), per tile:
//!
//! - **No bleeding.** Every sprite is shrunk on its own, so level `k` holds the sprite at `(x >> k, y >> k)` with `(w >> k) x (h >> k)` texels
//!   made from that sprite's texels only; a filter never averages a texel of one sprite into its neighbour's levels. (The terrain shader
//!   also keeps the bilinear footprint inside the tile, `terrain.wgsl`.) Sprites and their sizes must sit on the `2^k` grid for this, which
//!   [`Atlas::mip_level_cap`] checks (the stitcher's vanilla layout does for 16 x 16 tiles and up to 4 levels).
//! - **Cut-outs keep their shape.** Colours are averaged weighted by alpha (a transparent texel's hidden colour does not darken the edge)
//!   and the alpha of each level is scaled so that as much of its area passes the terrain's alpha test (`GL_GREATER 0.1`), read bilinearly as
//!   the shader does ([`field_coverage`]), as the full-size sprite has: leaves, grass, flowers, glass panes and rails neither vanish nor close
//!   up with distance. (Scaling alpha only moves the alpha test's cut; the cut-out pass does not blend.)
//! - **No dark fringes.** The colour under a fully transparent texel of the base level is filled in from its opaque neighbours
//!   ([`fill_transparent`]), so linear filtering between a texel and a hole does not mix in black. (Nearest filtering up close never shows it.)
//!
//! The pure functions work on ARGB words (the atlas's own); [`Atlas::mipped`] and [`Atlas::sprite_mips`] turn them into the RGBA rectangles
//! the sink uploads.

use crate::atlas::{Atlas, Sprite};

/// The terrain pass's alpha test, `glAlphaFunc(GL_GREATER, 0.1)` (`Minecraft.startGame`): a texel passes when its alpha byte is at least this.
/// (`a / 255 > 0.1` is `a >= 26` for a byte.)
pub const ALPHA_PASS_MIN: u32 = 26;

/// The scale range the coverage search may use.
const MAX_ALPHA_SCALE: f32 = 16.0;

/// A rectangle of one mip level of the atlas, RGBA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MipRegion {
    /// 0 is the base level.
    pub level: u32,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// The most sprites bigger than the tile the shader can be told about (`render_vk::terrain::MAX_BIG_TILES`).
pub const MAX_BIG_TILES: usize = 8;

/// The mips of a whole atlas, as the sink wants them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtlasMips {
    /// The edge of the smallest sprite, which every sprite of that size is aligned to; 0 when the sprites cannot be cut into tiles (the shader
    /// then cannot clamp a lookup to its tile).
    pub tile: u32,
    /// The sprites bigger than the tile (vanilla: the 32 x 32 flowing water and lava): `[x, y, edge]`.
    pub big: Vec<[u32; 3]>,
    /// The base level, RGBA, with the colours under transparent texels filled in.
    pub base: Vec<u8>,
    /// Levels 1 and up, RGBA, `(W >> k) x (H >> k)` each.
    pub levels: Vec<Vec<u8>>,
}

fn argb_to_rgba(c: u32) -> [u8; 4] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8, (c >> 24) as u8]
}

/// Fills the colour of every fully transparent texel (alpha 0) of a tile from the opaque texels around it: each round gives a hole the mean
/// colour of its already filled 8 neighbours, until no hole is left (a tile with no opaque texel at all is left as it is). The alpha stays 0.
pub fn fill_transparent(tile: &[u32], w: usize, h: usize) -> Vec<u32> {
    assert_eq!(tile.len(), w * h);
    let mut out = tile.to_vec();
    let mut known: Vec<bool> = tile.iter().map(|c| c >> 24 != 0).collect();
    if known.iter().all(|k| !k) {
        return out;
    }
    while known.iter().any(|k| !k) {
        let mut next = Vec::new();
        for y in 0..h {
            for x in 0..w {
                if known[y * w + x] {
                    continue;
                }
                let (mut n, mut r, mut g, mut b) = (0u32, 0u32, 0u32, 0u32);
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        if (dx, dy) == (0, 0) || nx < 0 || ny < 0 || nx >= w as i32 || ny >= h as i32 {
                            continue;
                        }
                        let i = ny as usize * w + nx as usize;
                        if known[i] {
                            let c = out[i];
                            n += 1;
                            r += c >> 16 & 255;
                            g += c >> 8 & 255;
                            b += c & 255;
                        }
                    }
                }
                // (the rounded mean of the filled neighbours; none yet: this hole waits for the next round)
                if let (Some(r), Some(g), Some(b)) = ((r + n / 2).checked_div(n), (g + n / 2).checked_div(n), (b + n / 2).checked_div(n)) {
                    next.push((y * w + x, (r << 16) | (g << 8) | b));
                }
            }
        }
        for (i, rgb) in next {
            out[i] = rgb;
            known[i] = true;
        }
    }
    out
}

/// One texel of the chain before it is rounded: alpha-weighted colour sums.
#[derive(Clone, Copy, Default)]
struct Texel {
    /// `r * a`, `g * a`, `b * a` (0..255 scale).
    pr: f32,
    pg: f32,
    pb: f32,
    a: f32,
    /// The plain colour, used where the alpha is 0.
    r: f32,
    g: f32,
    b: f32,
}

impl Texel {
    fn of(c: u32) -> Texel {
        let (a, r, g, b) = ((c >> 24) as f32, (c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32);
        Texel { pr: r * a, pg: g * a, pb: b * a, a, r, g, b }
    }

    fn mean(t: [Texel; 4]) -> Texel {
        let mut m = Texel::default();
        for t in t {
            m.pr += t.pr;
            m.pg += t.pg;
            m.pb += t.pb;
            m.a += t.a;
            m.r += t.r;
            m.g += t.g;
            m.b += t.b;
        }
        Texel { pr: m.pr / 4.0, pg: m.pg / 4.0, pb: m.pb / 4.0, a: m.a / 4.0, r: m.r / 4.0, g: m.g / 4.0, b: m.b / 4.0 }
    }

    /// The colour: the alpha-weighted mean, or the plain mean where nothing is opaque.
    fn rgb(self) -> [f32; 3] {
        if self.a > 0.0 { [self.pr / self.a, self.pg / self.a, self.pb / self.a] } else { [self.r, self.g, self.b] }
    }
}

/// `round(a * s)` limited to a byte.
fn scaled_alpha(a: f32, s: f32) -> u32 {
    (a * s).round().clamp(0.0, 255.0) as u32
}

/// The alpha test in the 0..255 scale of a filtered alpha: `a > 25.5` (`GL_GREATER 0.1`).
const ALPHA_TEST: f32 = 25.5;

/// The share of a level's area that passes the alpha test when its alphas are scaled by `s` and the level is read the way the terrain shader reads
/// it: bilinear between texel centres, a lookup near the edge of the tile moved inside it, which is the same as clamping the texel coordinates to
/// the tile. (Linear filtering makes the passing area larger than the share of passing texels: a texel next to a hole still passes a bit into it.)
/// `alphas` are the `w x h` texels of the level, 0..255; the scaled alphas are rounded to bytes, as they are stored.
pub fn field_coverage(alphas: &[f32], w: usize, h: usize, s: f32) -> f64 {
    assert_eq!(alphas.len(), w * h);
    // samples per texel and axis: fewer for the big tiles of a texture pack (the search below reads the level some 50 times)
    let sub = if w * h <= 1024 { 4 } else if w * h <= 16384 { 2 } else { 1 };
    let texel = |x: isize, y: isize| (alphas[y.clamp(0, h as isize - 1) as usize * w + x.clamp(0, w as isize - 1) as usize] * s).round().min(255.0);
    let mut pass = 0usize;
    for sy in 0..h * sub {
        let ty = (sy as f32 + 0.5) / sub as f32 - 0.5;
        let (y0, fy) = (ty.floor(), ty - ty.floor());
        for sx in 0..w * sub {
            let tx = (sx as f32 + 0.5) / sub as f32 - 0.5;
            let (x0, fx) = (tx.floor(), tx - tx.floor());
            let (xi, yi) = (x0 as isize, y0 as isize);
            let top = texel(xi, yi) * (1.0 - fx) + texel(xi + 1, yi) * fx;
            let bottom = texel(xi, yi + 1) * (1.0 - fx) + texel(xi + 1, yi + 1) * fx;
            if top * (1.0 - fy) + bottom * fy > ALPHA_TEST {
                pass += 1;
            }
        }
    }
    pass as f64 / (w * h * sub * sub) as f64
}

/// The factor for the alphas of a level (`w x h` texels, 0..255) so that the share of its area that passes the alpha test ([`field_coverage`]) is
/// `target`, the share the full-size sprite has: the one nearest to 1 that does it. Coverage only grows with the factor, so the factors that give
/// exactly `target` are an interval; when the coverage jumps over `target` (a 1 x 1 level, texels of equal alpha) the smallest factor that reaches it
/// is taken, so the level has at least what the sprite has (thin foliage does not vanish at the last level), unless the factor below the jump falls
/// short by less than half as much as this one overshoots and still passes something. Capped at [`MAX_ALPHA_SCALE`].
pub fn coverage_scale(alphas: &[f32], w: usize, h: usize, target: f64) -> f32 {
    let cov = |s: f32| field_coverage(alphas, w, h, s);
    // the smallest s that reaches the target
    if cov(MAX_ALPHA_SCALE) < target {
        return MAX_ALPHA_SCALE;
    }
    let (mut lo, mut hi) = (0.0f32, MAX_ALPHA_SCALE);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if cov(mid) >= target { hi = mid } else { lo = mid }
    }
    let reach = hi;
    if cov(reach) > target {
        // the coverage jumps over the target: the factor just below the jump, if it is much nearer (and still passes something)
        let (above, below) = (cov(reach) - target, target - cov(lo));
        return if cov(lo) > 0.0 && below * 2.0 < above { lo } else { reach };
    }
    // exactly the target from `reach` on up to where it grows past it: the s in that interval nearest to 1
    let (mut lo, mut hi) = (reach, MAX_ALPHA_SCALE);
    if cov(hi) <= target {
        return 1f32.clamp(reach, hi);
    }
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if cov(mid) <= target { lo = mid } else { hi = mid }
    }
    1f32.clamp(reach, lo)
}

/// How many texels of the tile pass the alpha test.
pub fn opaque_count(tile: &[u32]) -> usize {
    tile.iter().filter(|c| **c >> 24 >= ALPHA_PASS_MIN).count()
}

/// The mip levels 1..=`levels` of one tile (ARGB words), level `k` being `max(w >> k, 1) x max(h >> k, 1)`: a 2 x 2 box filter of the level
/// above, colours weighted by alpha, then the alpha scaled to the full-size tile's coverage (see the module text). Texels near the border
/// read only the tile's own texels (a dimension of 1 is not halved: the missing partner is the texel itself).
pub fn mip_chain(tile: &[u32], w: usize, h: usize, levels: usize) -> Vec<Vec<u32>> {
    assert_eq!(tile.len(), w * h);
    let coverage = opaque_count(tile) as f64 / (w * h).max(1) as f64;
    let mut cur: Vec<Texel> = tile.iter().map(|c| Texel::of(*c)).collect();
    let (mut cw, mut ch) = (w, h);
    let mut out = Vec::with_capacity(levels);
    for _ in 0..levels {
        let (nw, nh) = ((cw / 2).max(1), (ch / 2).max(1));
        let mut next = Vec::with_capacity(nw * nh);
        for y in 0..nh {
            for x in 0..nw {
                let at = |dx: usize, dy: usize| cur[((y * 2 + dy).min(ch - 1)) * cw + (x * 2 + dx).min(cw - 1)];
                next.push(Texel::mean([at(0, 0), at(1, 0), at(0, 1), at(1, 1)]));
            }
        }
        let alphas: Vec<f32> = next.iter().map(|t| t.a).collect();
        // (a tile that is solid or nothing at all has nothing to keep: water and ice, which pass the test everywhere, stay as they are)
        let s = if coverage > 0.0 && coverage < 1.0 { coverage_scale(&alphas, nw, nh, coverage) } else { 1.0 };
        out.push(
            next.iter()
                .map(|t| {
                    let [r, g, b] = t.rgb();
                    scaled_alpha(t.a, s) << 24 | (r.round() as u32) << 16 | (g.round() as u32) << 8 | b.round() as u32
                })
                .collect(),
        );
        // (the next level comes from the unscaled one: the scaling is only for the alpha test, it must not compound)
        cur = next;
        cw = nw;
        ch = nh;
    }
    out
}

/// A tile as RGBA bytes.
fn rgba_of(tile: &[u32]) -> Vec<u8> {
    tile.iter().flat_map(|c| argb_to_rgba(*c)).collect()
}

/// Copies a tile (RGBA) into an atlas level (RGBA, `level_w` texels wide) at `(x, y)`.
fn blit(level: &mut [u8], level_w: usize, x: usize, y: usize, tile_w: usize, tile_h: usize, rgba: &[u8]) {
    for row in 0..tile_h {
        let dst = ((y + row) * level_w + x) * 4;
        level[dst..dst + tile_w * 4].copy_from_slice(&rgba[row * tile_w * 4..(row + 1) * tile_w * 4]);
    }
}

impl Atlas {
    /// How the shader cuts the atlas into tiles: the edge of the smallest sprite (every sprite of that size sits on a multiple of it) and the
    /// rectangles `[x, y, edge]` of the bigger ones. `(0, [])` when that does not work: a sprite that is not square, a small one off the grid,
    /// or more than [`MAX_BIG_TILES`] bigger ones.
    pub fn mip_tiles(&self) -> (u32, Vec<[u32; 3]>) {
        let t = self.sprites.iter().map(|s| s.width).min().unwrap_or(0);
        if t <= 0 || !self.sprites.iter().all(|s| s.width == s.height && (s.width > t || (s.x % t == 0 && s.y % t == 0))) {
            return (0, Vec::new());
        }
        let big: Vec<[u32; 3]> = self.sprites.iter().filter(|s| s.width > t).map(|s| [s.x as u32, s.y as u32, s.width as u32]).collect();
        if big.len() > MAX_BIG_TILES { (0, Vec::new()) } else { (t as u32, big) }
    }

    /// The number of levels below the base that can be built, at most `wanted`: every sprite's place and size must be a multiple of `2^k`
    /// (so each sprite has its own texels in level `k`) and the atlas must have `2^k` texels each way.
    pub fn mip_level_cap(&self, wanted: u32) -> u32 {
        let mut cap = wanted.min(self.width.min(self.height).max(1).ilog2());
        while cap > 0 {
            let m = 1i32 << cap;
            if self.sprites.iter().all(|s| s.x % m == 0 && s.y % m == 0 && s.width % m == 0 && s.height % m == 0) {
                break;
            }
            cap -= 1;
        }
        cap
    }

    /// The whole atlas with `levels` mip levels (`levels` must be at most [`Atlas::mip_level_cap`]), every sprite at the frame `pick` gives.
    pub fn mipped<'a>(&'a self, pick: impl Fn(&'a Sprite) -> &'a [u32], levels: u32) -> AtlasMips {
        debug_assert!(levels <= self.mip_level_cap(levels), "more levels than the sprites' places allow");
        let (w, h) = (self.width as usize, self.height as usize);
        let mut base = vec![0u8; w * h * 4];
        let mut out: Vec<Vec<u8>> = (1..=levels).map(|k| vec![0u8; (w >> k).max(1) * (h >> k).max(1) * 4]).collect();
        for s in &self.sprites {
            let (sw, sh) = (s.width as usize, s.height as usize);
            let tile = fill_transparent(pick(s), sw, sh);
            blit(&mut base, w, s.x as usize, s.y as usize, sw, sh, &rgba_of(&tile));
            for (i, mip) in mip_chain(pick(s), sw, sh, levels as usize).iter().enumerate() {
                let k = i + 1;
                blit(&mut out[i], (w >> k).max(1), s.x as usize >> k, s.y as usize >> k, (sw >> k).max(1), (sh >> k).max(1), &rgba_of(mip));
            }
        }
        let (tile, big) = self.mip_tiles();
        AtlasMips { tile, big, base, levels: out }
    }

    /// The rectangles of every level (the base included) that change when `sprite` shows `frame` (an animation tick).
    pub fn sprite_mips(&self, sprite: &Sprite, frame: &[u32], levels: u32) -> Vec<MipRegion> {
        let (sw, sh) = (sprite.width as usize, sprite.height as usize);
        let mut regions = vec![MipRegion {
            level: 0,
            x: sprite.x as u32,
            y: sprite.y as u32,
            w: sw as u32,
            h: sh as u32,
            rgba: rgba_of(&fill_transparent(frame, sw, sh)),
        }];
        for (i, mip) in mip_chain(frame, sw, sh, levels as usize).iter().enumerate() {
            let k = i as u32 + 1;
            regions.push(MipRegion {
                level: k,
                x: sprite.x as u32 >> k,
                y: sprite.y as u32 >> k,
                w: ((sw >> k).max(1)) as u32,
                h: ((sh >> k).max(1)) as u32,
                rgba: rgba_of(mip),
            });
        }
        regions
    }
}

/// PERF C2: the mip regions of animated sprites' strip frames, each made once (on first use) and kept. [`Atlas::sprite_mips`] is a pure function of
/// the sprite, one of its frames and the level count, so a frame change only hands the sink the stored regions: the same bytes as making them again.
/// Dropped by [`SpriteMipCache::clear`] (the atlas was fed again: a resource-pack reload, a filter or mip-level change) and, as a second guard, an
/// entry is made again when the frame's pixels no longer sit where it was made from (another atlas).
#[derive(Default)]
pub struct SpriteMipCache {
    levels: u32,
    /// `(sprite, strip frame)` to the identity (address, length) of the frame the regions were made from, and the regions.
    entries: std::collections::HashMap<(usize, usize), (usize, usize, Vec<MipRegion>)>,
    bytes: usize,
}

impl SpriteMipCache {
    /// No more than this is kept (a texture pack with huge strips falls back to making the chain each time).
    const MAX_BYTES: usize = 48 << 20;

    pub fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
    }

    /// The regions of sprite `i` at strip frame `frame` with `levels` levels, made on the first ask.
    pub fn get_or_make<'a>(&'a mut self, atlas: &Atlas, i: usize, frame: usize, levels: u32, scratch: &'a mut Vec<MipRegion>) -> &'a [MipRegion] {
        if levels != self.levels {
            self.clear();
            self.levels = levels;
        }
        let s = &atlas.sprites[i];
        let pixels = &s.frames[frame];
        let id = (pixels.as_ptr() as usize, pixels.len());
        let fresh = matches!(self.entries.get(&(i, frame)), Some(e) if (e.0, e.1) == id);
        if !fresh {
            let regions = atlas.sprite_mips(s, pixels, levels);
            let size: usize = regions.iter().map(|r| r.rgba.len()).sum();
            if self.bytes + size > Self::MAX_BYTES {
                *scratch = regions;
                return scratch;
            }
            if let Some(old) = self.entries.remove(&(i, frame)) {
                self.bytes -= old.2.iter().map(|r| r.rgba.len()).sum::<usize>();
            }
            self.bytes += size;
            self.entries.insert((i, frame), (id.0, id.1, regions));
        }
        &self.entries[&(i, frame)].2
    }

    /// Number of stored `(sprite, frame)` chains.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn argb(a: u32, r: u32, g: u32, b: u32) -> u32 {
        a << 24 | r << 16 | g << 8 | b
    }

    fn solid(n: usize, c: u32) -> Vec<u32> {
        vec![c; n]
    }

    #[test]
    fn the_levels_halve_down_to_one_texel() {
        let tile = solid(16 * 16, argb(255, 10, 20, 30));
        let chain = mip_chain(&tile, 16, 16, 4);
        assert_eq!(chain.iter().map(Vec::len).collect::<Vec<_>>(), [64, 16, 4, 1]);
        // (a flat colour stays flat at every level)
        for level in &chain {
            assert!(level.iter().all(|c| *c == argb(255, 10, 20, 30)));
        }
        // more levels than the tile has: a dimension of 1 is not halved
        let deep = mip_chain(&solid(4, argb(255, 1, 2, 3)), 2, 2, 3);
        assert_eq!(deep.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 1]);
        let wide = mip_chain(&solid(8, argb(255, 1, 2, 3)), 4, 2, 2);
        assert_eq!(wide.iter().map(Vec::len).collect::<Vec<_>>(), [2, 1]);
    }

    #[test]
    fn a_level_is_the_mean_of_its_four_texels() {
        // 2 x 2 opaque texels of different grey: the one texel of level 1 is their mean
        let tile = [argb(255, 0, 0, 0), argb(255, 100, 100, 100), argb(255, 200, 200, 200), argb(255, 40, 40, 40)];
        let chain = mip_chain(&tile, 2, 2, 1);
        assert_eq!(chain[0], vec![argb(255, 85, 85, 85)]);
    }

    #[test]
    fn the_colour_of_a_transparent_texel_does_not_darken_the_mean() {
        // three transparent black texels and one opaque white: the colour stays white (premultiplied weighting), the alpha is the quarter
        let tile = [argb(0, 0, 0, 0), argb(0, 0, 0, 0), argb(0, 0, 0, 0), argb(255, 255, 255, 255)];
        let m = mip_chain(&tile, 2, 2, 1)[0][0];
        assert_eq!(m & 0xFFFFFF, 0xFFFFFF, "white, not grey");
        // the coverage is 1 of 4 texels, so the one texel of level 1 must still pass the alpha test (its mean alpha, 64, is scaled down to
        // just above the cut: a 1 x 1 level is all or nothing, and the sprite had a quarter of it)
        assert_eq!(m >> 24, ALPHA_PASS_MIN);
        // a footprint of nothing opaque keeps the plain mean colour and alpha 0
        let hole = mip_chain(&[argb(0, 8, 8, 8); 4], 2, 2, 1)[0][0];
        assert_eq!((hole >> 24, hole & 0xFFFFFF), (0, 0x080808));
    }

    /// The alphas of a level as the field coverage reads them.
    fn level_alphas(level: &[u32]) -> Vec<f32> {
        level.iter().map(|c| (c >> 24) as f32).collect()
    }

    /// A leaf-like tile: 16 x 16, about 40 % holes scattered by a hash, the rest opaque.
    fn leaf_tile() -> Vec<u32> {
        (0u32..256).map(|i| if (i.wrapping_mul(2_654_435_761) >> 11) % 100 < 40 { 0 } else { argb(255, 30, 120, 30) }).collect()
    }

    #[test]
    fn a_tile_keeps_the_share_of_its_area_that_passes_the_alpha_test() {
        let tile = leaf_tile();
        let target = opaque_count(&tile) as f64 / 256.0;
        assert!((0.4..0.8).contains(&target), "{target}");
        let chain = mip_chain(&tile, 16, 16, 3);
        for (k, level) in chain.iter().enumerate() {
            let side = 8 >> k;
            let got = field_coverage(&level_alphas(level), side, side, 1.0);
            // (never less than the sprite has; texels of equal alpha move together, so the level can be somewhat denser, more so the smaller it is)
            assert!(got + 0.03 >= target && got < target + if side >= 4 { 0.12 } else { 0.4 }, "level {}: {got:.3} of the area passes, the sprite {target:.3}", k + 1);
        }
        // the plain box filter would have let more through: a texel next to a hole passes a bit into it
        let plain: Vec<f32> = mip_chain_unscaled(&tile, 16, 16, 1).remove(0);
        let (scaled, unscaled) = ((field_coverage(&level_alphas(&chain[0]), 8, 8, 1.0) - target).abs(), (field_coverage(&plain, 8, 8, 1.0) - target).abs());
        assert!(unscaled > 0.05 && scaled < unscaled, "the scaled level is nearer the sprite's coverage ({scaled:.3}) than the unscaled one ({unscaled:.3})");
    }

    /// The first `levels` of the chain as alphas, before the coverage scaling.
    fn mip_chain_unscaled(tile: &[u32], w: usize, h: usize, levels: usize) -> Vec<Vec<f32>> {
        let mut cur: Vec<f32> = tile.iter().map(|c| (c >> 24) as f32).collect();
        let (mut cw, mut ch) = (w, h);
        let mut out = Vec::new();
        for _ in 0..levels {
            let (nw, nh) = ((cw / 2).max(1), (ch / 2).max(1));
            let mut next = Vec::new();
            for y in 0..nh {
                for x in 0..nw {
                    let at = |dx: usize, dy: usize| cur[((y * 2 + dy).min(ch - 1)) * cw + (x * 2 + dx).min(cw - 1)];
                    next.push((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4.0);
                }
            }
            out.push(next.clone());
            cur = next;
            cw = nw;
            ch = nh;
        }
        out
    }

    #[test]
    fn a_thin_tile_does_not_vanish_with_distance() {
        // one opaque row of sixteen: 1/16 of the texels
        let tile: Vec<u32> = (0..256).map(|i| if i / 16 == 7 { argb(255, 200, 0, 0) } else { 0 }).collect();
        let chain = mip_chain(&tile, 16, 16, 4);
        for (k, level) in chain.iter().enumerate() {
            assert!(opaque_count(level) >= 1, "level {} lost every opaque texel", k + 1);
        }
        assert_eq!(opaque_count(&chain[3]), 1, "the single texel of level 4 holds the coverage");
        // (the last level is one texel: all or nothing, so it passes just barely)
        assert!(chain[3][0] >> 24 >= ALPHA_PASS_MIN && chain[3][0] >> 24 <= ALPHA_PASS_MIN + 2, "{:#x}", chain[3][0]);
    }

    #[test]
    fn a_solid_or_translucent_tile_is_not_scaled() {
        // water-like: alpha 140 everywhere: all pass at every level, and the alpha must stay what it is
        let tile = solid(16 * 16, argb(140, 40, 60, 200));
        for level in mip_chain(&tile, 16, 16, 4) {
            assert!(level.iter().all(|c| *c == argb(140, 40, 60, 200)));
        }
    }

    #[test]
    fn the_coverage_scale_grows_shrinks_or_leaves_the_alphas() {
        // an 8 x 8 level, left half alpha 255, right half 0: bilinear, a quarter of the area on the boundary passes either way
        let half: Vec<f32> = (0..64).map(|i| if i % 8 < 4 { 255.0 } else { 0.0 }).collect();
        let c1 = field_coverage(&half, 8, 8, 1.0);
        assert!(c1 > 0.5 && c1 < 0.7, "{c1}");
        // already right: the sprite had exactly this much
        assert_eq!(coverage_scale(&half, 8, 8, c1), 1.0);
        // the sprite had less: scale down until the soft edge shrinks back to the target (but not to nothing)
        let down = coverage_scale(&half, 8, 8, 0.5);
        assert!(down < 1.0 && down > 0.05, "{down}");
        assert!((field_coverage(&half, 8, 8, down) - 0.5).abs() < 0.02);
        // faint alphas that mostly miss the test: scale up
        let faint: Vec<f32> = half.iter().map(|a| a * 0.05).collect();
        let up = coverage_scale(&faint, 8, 8, 0.5);
        assert!(up > 1.5, "{up}");
        assert!((field_coverage(&faint, 8, 8, up) - 0.5).abs() < 0.02);
        // alphas that saturate: the stored alpha is a byte, so a bigger factor adds nothing once the opaque texels are at 255
        assert_eq!(field_coverage(&half, 8, 8, 2.0), field_coverage(&half, 8, 8, 16.0));
        // a plateau that ends: alphas of 100 over a hole; the factor is the one nearest to 1 among those that give the sprite's coverage
        let soft: Vec<f32> = (0..64).map(|i| if i % 8 < 4 { 100.0 } else { 0.0 }).collect();
        let target = field_coverage(&soft, 8, 8, 1.0);
        let s = coverage_scale(&soft, 8, 8, target);
        assert_eq!(s, 1.0, "1 is inside the interval of factors that give exactly the coverage");
        // not reachable: more is wanted than there are texels with any alpha: the cap
        assert_eq!(coverage_scale(&[0.0; 4], 2, 2, 0.5), MAX_ALPHA_SCALE);
        // a coverage that jumps over the target (a 1 x 1 level): the smallest s that passes, never less than the target
        let one = coverage_scale(&[100.0], 1, 1, 0.1);
        assert!(one < 0.3 && field_coverage(&[100.0], 1, 1, one) == 1.0, "{one}");
    }

    #[test]
    fn colour_is_filled_under_holes_without_touching_alpha_or_opaque_texels() {
        let mut tile = vec![0u32; 9];
        tile[4] = argb(255, 90, 120, 150);
        let f = fill_transparent(&tile, 3, 3);
        assert_eq!(f[4], tile[4]);
        for (i, c) in f.iter().enumerate().filter(|(i, _)| *i != 4) {
            assert_eq!(*c, argb(0, 90, 120, 150), "texel {i}: colour from the centre, alpha still 0");
        }
        // a tile with nothing opaque is left alone
        assert_eq!(fill_transparent(&[0; 4], 2, 2), vec![0; 4]);
        // the fill reaches across more than one step
        let mut row = vec![0u32; 8];
        row[0] = argb(255, 200, 0, 0);
        let f = fill_transparent(&row, 8, 1);
        assert!(f.iter().all(|c| c & 0xFFFFFF == 0xC80000), "{f:08x?}");
    }

    /// A 4 x 4 atlas of four 2 x 2 sprites: each sprite is a flat colour so the levels show where a texel came from.
    fn tiny_atlas() -> Atlas {
        let names = ["a", "b", "c", "d"];
        let colours = [argb(255, 255, 0, 0), argb(255, 0, 255, 0), argb(255, 0, 0, 255), argb(0, 0, 0, 0)];
        let sprites: Vec<Sprite> = (0..4)
            .map(|i| {
                let mut s = Sprite::test_sprite(names[i], (i as i32 % 2) * 2, (i as i32 / 2) * 2, 2);
                s.frames = vec![vec![colours[i]; 4]];
                s
            })
            .collect();
        Atlas::test_atlas(4, 4, sprites)
    }

    #[test]
    fn a_sprite_keeps_its_own_texels_in_every_level() {
        let atlas = tiny_atlas();
        assert_eq!((atlas.mip_tiles(), atlas.mip_level_cap(4)), ((2, vec![]), 1), "2 x 2 sprites allow one level");
        let m = atlas.mipped(|s| &s.frames[0], 1);
        assert_eq!((m.tile, m.big.len()), (2, 0));
        assert_eq!(m.levels.len(), 1);
        // level 1 is 2 x 2: red, green / blue, nothing - no sprite's colour appears in a neighbour's texel
        let px = |i: usize| &m.levels[0][i * 4..i * 4 + 4];
        assert_eq!(px(0), [255, 0, 0, 255]);
        assert_eq!(px(1), [0, 255, 0, 255]);
        assert_eq!(px(2), [0, 0, 255, 255]);
        assert_eq!(px(3)[3], 0);
        // the base level is the atlas with the transparent sprite's colour filled from nothing (no opaque neighbour in the tile): left as it is
        assert_eq!(&m.base[..4], [255, 0, 0, 255]);
        assert_eq!(m.base.len(), 4 * 4 * 4);
    }

    #[test]
    fn the_level_cap_follows_the_sprites_places_and_the_atlas() {
        let mut atlas = tiny_atlas();
        assert_eq!(atlas.mip_level_cap(0), 0);
        assert_eq!(atlas.mip_level_cap(4), 1);
        // a sprite off the 2 grid, either way: no level at all
        atlas.sprites[1].y = 1;
        assert_eq!(atlas.mip_level_cap(4), 0, "y");
        atlas.sprites[1].y = 0;
        atlas.sprites[1].x = 1;
        assert_eq!(atlas.mip_level_cap(4), 0);
        assert_eq!(atlas.mip_tiles(), (0, vec![]), "and the tile grid is gone too");
    }

    #[test]
    fn bigger_sprites_are_listed_and_too_many_or_odd_ones_switch_the_clamp_off() {
        // two 2 x 2 sprites and one 4 x 4 (the vanilla shape: 16 tiles and the 32 x 32 flowing liquids)
        let mut atlas = Atlas::test_atlas(8, 8, vec![Sprite::test_sprite("a", 0, 0, 2), Sprite::test_sprite("b", 2, 0, 2), Sprite::test_sprite("big", 4, 0, 4), Sprite::test_sprite("m", 0, 2, 2)]);
        assert_eq!(atlas.mip_tiles(), (2, vec![[4, 0, 4]]));
        // a small sprite off the grid cannot be clamped; a bigger one may sit anywhere
        atlas.sprites[3].x = 1;
        assert_eq!(atlas.mip_tiles().0, 0);
        atlas.sprites[3].x = 0;
        atlas.sprites[2].x = 3;
        assert_eq!(atlas.mip_tiles(), (2, vec![[3, 0, 4]]));
        // not square
        atlas.sprites[2].height = 2;
        assert_eq!(atlas.mip_tiles().0, 0);
        // more bigger sprites than the shader has room for
        let mut many: Vec<Sprite> = (0..MAX_BIG_TILES as i32 + 1).map(|i| Sprite::test_sprite(&format!("b{i}"), i * 4, 4, 4)).collect();
        many.push(Sprite::test_sprite("s", 0, 0, 2));
        let atlas = Atlas::test_atlas(64, 8, many);
        assert_eq!(atlas.mip_tiles(), (0, vec![]));
    }

    /// The blocks atlas of the real jar (skipped without it): 16 x 16 sprites on the 16 grid take all four levels, the cut-outs keep their coverage
    /// and no sprite loses its opaque texels with distance.
    #[test]
    fn the_vanilla_atlas_takes_four_levels_and_its_cutouts_keep_their_coverage() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let jar = root.join("vendor-private/1.6.4/client.jar");
        if !jar.exists() {
            eprintln!("no client jar: skipped");
            return;
        }
        let mut res = crate::resources::Resources::open(&jar).expect("resources");
        let atlas = Atlas::stitch(&mut res, 16384);
        let (tile, big) = atlas.mip_tiles();
        assert_eq!((tile, atlas.mip_level_cap(4), atlas.mip_level_cap(9)), (16, 4, 4));
        // (the flowing liquids are 32 x 32)
        assert_eq!(big.len(), 2, "{big:?}");
        let m = atlas.mipped(|s| &s.frames[0], 4);
        assert_eq!(m.levels.iter().map(Vec::len).collect::<Vec<_>>(), (1..=4).map(|k| (atlas.width as usize >> k) * (atlas.height as usize >> k) * 4).collect::<Vec<_>>());
        assert_eq!(m.base.len(), atlas.width as usize * atlas.height as usize * 4);
        let mut cutouts = 0;
        for s in &atlas.sprites {
            for frame in &s.frames {
                let w = s.width as usize;
                let have = opaque_count(frame);
                let chain = mip_chain(frame, w, w, 4);
                if have == 0 || have == w * w {
                    continue;
                }
                cutouts += 1;
                let target = have as f64 / (w * w) as f64;
                for (k, level) in chain.iter().enumerate() {
                    let side = w >> (k + 1);
                    let got = field_coverage(&level_alphas(level), side, side, 1.0);
                    assert!(opaque_count(level) >= 1, "{}: nothing opaque left at level {}", s.name, k + 1);
                    // (never less than the sprite has, and not much more at the sizes that can follow it)
                    assert!(got + 0.25 >= target, "{}: level {} passes {got:.3} of its area, the sprite {target:.3}", s.name, k + 1);
                    if side >= 4 {
                        assert!(got < target + 0.3, "{}: level {} passes {got:.3} of its area, the sprite {target:.3}", s.name, k + 1);
                    }
                }
            }
        }
        assert!(cutouts > 20, "the atlas has a good many cut-out sprites: {cutouts}");
    }

    #[test]
    fn a_sprite_update_gives_the_base_and_every_level_at_the_shifted_place() {
        let atlas = tiny_atlas();
        let s = &atlas.sprites[3];
        let regions = atlas.sprite_mips(s, &[argb(255, 9, 9, 9); 4], 1);
        assert_eq!(regions.len(), 2);
        assert_eq!((regions[0].level, regions[0].x, regions[0].y, regions[0].w, regions[0].h), (0, 2, 2, 2, 2));
        assert_eq!((regions[1].level, regions[1].x, regions[1].y, regions[1].w, regions[1].h), (1, 1, 1, 1, 1));
        assert_eq!(regions[1].rgba, vec![9, 9, 9, 255]);
        assert_eq!(regions[0].rgba.len(), 16);
    }

    /// PERF C2: the stored chain is the chain made again, byte for byte, for every frame of every sprite, at 16 and 32 px and at each level count.
    #[test]
    fn the_cached_chain_equals_the_fresh_chain_for_every_frame() {
        for size in [16usize, 32] {
            let frames = |seed: u32| -> Vec<Vec<u32>> {
                (0..5u32)
                    .map(|f| {
                        (0..size * size)
                            .map(|i| {
                                let h = (i as u32 + 1).wrapping_mul(2654435761).wrapping_add(f * 40503 + seed);
                                let a = if h >> 29 == 0 { 0 } else if h >> 29 == 1 { h >> 8 & 255 } else { 255 };
                                argb(a, h & 255, h >> 8 & 255, h >> 16 & 255)
                            })
                            .collect()
                    })
                    .collect()
            };
            let mut sprites = Vec::new();
            for (n, (x, y)) in [(0, 0), (size as i32, 0), (0, size as i32)].into_iter().enumerate() {
                let mut sp = crate::atlas::Sprite::test_sprite(&format!("anim{n}"), x, y, size as i32);
                sp.frames = frames(n as u32 * 77);
                sprites.push(sp);
            }
            sprites.push(crate::atlas::Sprite::test_sprite("missingno", size as i32, size as i32, size as i32));
            let atlas = Atlas::test_atlas(size as i32 * 2, size as i32 * 2, sprites);
            let mut cache = SpriteMipCache::default();
            let mut scratch = Vec::new();
            for levels in [1u32, 4, 2] {
                for round in 0..2 {
                    for i in 0..3 {
                        for f in 0..5 {
                            let s = &atlas.sprites[i];
                            let fresh = atlas.sprite_mips(s, &s.frames[f], levels);
                            assert_eq!(cache.get_or_make(&atlas, i, f, levels, &mut scratch), fresh.as_slice(), "{size}px sprite {i} frame {f} levels {levels} round {round}");
                        }
                    }
                }
                assert_eq!(cache.len(), 15, "one chain per sprite frame");
            }
        }
    }

    #[test]
    fn the_cache_is_dropped_on_clear_and_when_the_atlas_is_another() {
        let mk = |v: u32| {
            let mut sp = crate::atlas::Sprite::test_sprite("a", 0, 0, 4);
            sp.frames = vec![vec![argb(255, v, v, v); 16], vec![argb(255, v + 1, v, v); 16]];
            Atlas::test_atlas(8, 8, vec![sp, crate::atlas::Sprite::test_sprite("missingno", 4, 4, 4)])
        };
        let (a, b) = (mk(10), mk(200));
        let mut cache = SpriteMipCache::default();
        let mut scratch = Vec::new();
        assert_eq!(cache.get_or_make(&a, 0, 1, 1, &mut scratch)[0].rgba[0], 11);
        assert_eq!(cache.len(), 1);
        // (another atlas without a clear: the second guard makes the entry again)
        assert_eq!(cache.get_or_make(&b, 0, 1, 1, &mut scratch)[0].rgba[0], 201);
        cache.clear();
        assert_eq!(cache.len(), 0);
        assert_eq!(cache.get_or_make(&b, 0, 0, 1, &mut scratch)[0].rgba[0], 200);
        // (a level change drops what was stored)
        assert_eq!(cache.get_or_make(&b, 0, 0, 2, &mut scratch).len(), 3);
        assert_eq!(cache.len(), 1);
    }
}
