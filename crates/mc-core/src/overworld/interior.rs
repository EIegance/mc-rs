//! Interior distance (world gen project, WG-INTERIOR): for every column, how many blocks it lies from the nearest column of a different biome,
//! capped. Custom biomes with an `interior_rise` read it to lift their ground the deeper inside they are.
//!
//! * **Resolution.** The noise-biome grid the density grid already uses (one cell = 4 x 4 blocks): the density columns of a chunk sit exactly on
//!   cell corners, so no interpolation is needed. A cell is a *seed* when a 4-neighbour has another id; the distance of a cell is the exact
//!   Euclidean distance (in cells, times 4) to the nearest seed, so both sides of an edge are 0 and the middle of a round patch of radius R
//!   cells is R * 4.
//! * **Chunk independent.** The field is made per *tile* of 128 x 128 cells (32 x 32 chunks) from the biome ids of the tile plus `cap + 1` cells
//!   on every side. A cell's value only depends on the seeds within `cap` of it (further away it is `cap`), and those are all inside the window,
//!   so any tile alignment, window or generation order gives the same numbers. Tiles are cached (a few at a time); a generator without a rise
//!   never builds an [`Interior`].
//! * **Cost.** One biome-layer window and two linear passes (Felzenszwalb) per tile, over about `(128 + 2 * cap)^2` cells, amortised over 1024
//!   chunks.

use crate::biome_source::BiomeSource;
use crate::gen_config::GenConfig;

/// Cells (of 4 blocks) per side of a tile.
const TILE: i32 = 128;
/// Tiles kept.
const KEEP: usize = 6;

struct Tile {
    tx: i32,
    tz: i32,
    /// Distance in blocks, index `x + z * TILE`.
    d: Box<[f32]>,
}

/// The cached distance field of one generator.
pub(super) struct Interior {
    /// The cap in cells (the largest `full` of the rises, rounded up).
    cap_cells: i32,
    tiles: Vec<Tile>,
    /// WG-SURF2: `Some` = the field measures the distance to the cells whose biome id is in the set (3.2) instead of to the nearest cell of
    /// another biome.
    members: Option<Box<[bool; 256]>>,
}

impl Interior {
    /// `None` unless some custom biome has an `interior_rise`.
    pub(super) fn new(cfg: &GenConfig) -> Option<Self> {
        let cap = Self::cap_blocks_of(cfg)?;
        Some(Self { cap_cells: (cap / 4.0).ceil().max(1.0) as i32, tiles: Vec::new(), members: None })
    }

    /// WG-SURF2: a field of the distance (blocks, capped at `cap_blocks`) to the nearest noise-biome cell whose id is in `members`.
    pub(super) fn to_set(cap_blocks: f32, members: [bool; 256]) -> Self {
        Self { cap_cells: (cap_blocks / 4.0).ceil().max(1.0) as i32, tiles: Vec::new(), members: Some(Box::new(members)) }
    }

    /// Cells of cap (a field made for another cap is another field).
    pub(super) fn cap_cells(&self) -> i32 {
        self.cap_cells
    }

    /// The per-world cap (blocks) of a config: the largest `full` of its rises (`None` without a rise).
    pub(crate) fn cap_blocks_of(cfg: &GenConfig) -> Option<f32> {
        let rises = cfg.band_biomes.iter().filter_map(|b| b.shaping.as_ref()?.interior_rise.as_ref()).map(|r| r.full.clamp(4.0, mc_worldgen_config::MAX_INTERIOR));
        // (WG-T2) a node graph that reads the interior distance brings its own cap
        let graphs = cfg.band_biomes.iter().filter_map(|b| b.terrain_graph()?.interior_cap());
        rises.chain(graphs).fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v))))
    }

    pub(super) fn cap_blocks(&self) -> f32 {
        self.cap_cells as f32 * 4.0
    }

    fn tile_index(&mut self, src: &mut BiomeSource, tx: i32, tz: i32) -> usize {
        if let Some(i) = self.tiles.iter().position(|t| t.tx == tx && t.tz == tz) {
            // (most recent last)
            let t = self.tiles.remove(i);
            self.tiles.push(t);
            return self.tiles.len() - 1;
        }
        let m = self.cap_cells + 1;
        let side = TILE + 2 * m;
        let ids = src.get_noise_biomes(tx.wrapping_mul(TILE).wrapping_sub(m), tz.wrapping_mul(TILE).wrapping_sub(m), side, side);
        let full = match &self.members {
            None => distance_field(&ids, side, side, self.cap_cells),
            Some(m) => distance_to_set(&ids, side, side, self.cap_cells, m),
        };
        let mut d = vec![0f32; (TILE * TILE) as usize].into_boxed_slice();
        for z in 0..TILE {
            let from = ((z + m) * side + m) as usize;
            d[(z * TILE) as usize..][..TILE as usize].copy_from_slice(&full[from..from + TILE as usize]);
        }
        if self.tiles.len() >= KEEP {
            self.tiles.remove(0);
        }
        self.tiles.push(Tile { tx, tz, d });
        self.tiles.len() - 1
    }

    /// The interior distance (blocks) of noise-biome cell `(cx, cz)`.
    pub(super) fn at(&mut self, src: &mut BiomeSource, cx: i32, cz: i32) -> f32 {
        let (tx, tz) = (cx.div_euclid(TILE), cz.div_euclid(TILE));
        let i = self.tile_index(src, tx, tz);
        self.tiles[i].d[(cx.rem_euclid(TILE) + cz.rem_euclid(TILE) * TILE) as usize]
    }

    /// The distances of the 5 x 5 density columns of a chunk (index `i * 5 + j`: cell `chunk * 4 + i`, `chunk * 4 + j`).
    pub(super) fn columns(&mut self, src: &mut BiomeSource, chunk_x: i32, chunk_z: i32) -> [f32; 25] {
        let mut out = [0f32; 25];
        let (x0, z0) = (chunk_x.wrapping_mul(4), chunk_z.wrapping_mul(4));
        for i in 0..5 {
            for j in 0..5 {
                out[(i * 5 + j) as usize] = self.at(src, x0.wrapping_add(i), z0.wrapping_add(j));
            }
        }
        out
    }

    /// WG-SURF2: the distance (blocks) of each of the 256 columns of a chunk (index `x | z << 4`): the cell values bilinearly interpolated
    /// (the cell grid sits on blocks `4 * cell`), 0 for a column whose own biome (`biomes`, same index) is in the set. Pure in world coordinates.
    pub(super) fn block_columns(&mut self, src: &mut BiomeSource, chunk_x: i32, chunk_z: i32, biomes: &[i32]) -> Box<[f32; 256]> {
        let cells = self.columns(src, chunk_x, chunk_z);
        let mut out = Box::new([0f32; 256]);
        for x in 0..16usize {
            for z in 0..16usize {
                let (i, j, tx, tz) = (x >> 2, z >> 2, (x & 3) as f32 / 4.0, (z & 3) as f32 / 4.0);
                let c = |a: usize, b: usize| cells[a * 5 + b];
                let top = c(i, j) + (c(i + 1, j) - c(i, j)) * tx;
                let bottom = c(i, j + 1) + (c(i + 1, j + 1) - c(i, j + 1)) * tx;
                out[x | z << 4] = top + (bottom - top) * tz;
            }
        }
        if let Some(m) = &self.members {
            for (o, &b) in out.iter_mut().zip(biomes.iter()) {
                if (0..256).contains(&b) && m[b as usize] {
                    *o = 0.0;
                }
            }
        }
        out
    }

    /// The distances of a `w * h` window of cells from `(cx, cz)` (index `x + z * w`): the Studio's map overlay.
    pub(super) fn region(&mut self, src: &mut BiomeSource, cx: i32, cz: i32, w: i32, h: i32) -> Vec<f32> {
        let mut out = Vec::with_capacity((w * h).max(0) as usize);
        for z in 0..h {
            for x in 0..w {
                out.push(self.at(src, cx.wrapping_add(x), cz.wrapping_add(z)));
            }
        }
        out
    }
}

/// The interior distance in blocks of every cell of a `w * h` grid of biome ids (index `x + z * w`), capped at `cap_cells * 4`: the exact
/// distance to the nearest cell that has a 4-neighbour of another id (outside the grid counts as the same id). Cells further than
/// `cap_cells` from any such cell get the cap. Big arrays live on the heap.
pub fn distance_field(ids: &[i32], w: i32, h: i32, cap_cells: i32) -> Vec<f32> {
    let (wu, hu) = (w as usize, h as usize);
    assert_eq!(ids.len(), wu * hu);
    let mut f = vec![f32::INFINITY; wu * hu];
    for z in 0..hu {
        for x in 0..wu {
            let id = ids[x + z * wu];
            let diff = (x > 0 && ids[x - 1 + z * wu] != id) || (x + 1 < wu && ids[x + 1 + z * wu] != id) || (z > 0 && ids[x + (z - 1) * wu] != id) || (z + 1 < hu && ids[x + (z + 1) * wu] != id);
            if diff {
                f[x + z * wu] = 0.0;
            }
        }
    }
    edt_finish(f, wu, hu, cap_cells)
}

/// WG-SURF2: the distance in blocks of every cell of a `w * h` grid of biome ids (index `x + z * w`) to the nearest cell whose id is in
/// `members` (0 for those cells), capped at `cap_cells * 4`.
pub fn distance_to_set(ids: &[i32], w: i32, h: i32, cap_cells: i32, members: &[bool; 256]) -> Vec<f32> {
    let (wu, hu) = (w as usize, h as usize);
    assert_eq!(ids.len(), wu * hu);
    let f: Vec<f32> = ids.iter().map(|&id| if (0..256).contains(&id) && members[id as usize] { 0.0 } else { f32::INFINITY }).collect();
    edt_finish(f, wu, hu, cap_cells)
}

/// The two Felzenszwalb passes over a grid of squared distances (seeds 0, the rest infinite), then the root and the cap.
fn edt_finish(mut f: Vec<f32>, wu: usize, hu: usize, cap_cells: i32) -> Vec<f32> {
    let n = wu.max(hu);
    let (mut v, mut zs) = (vec![0usize; n], vec![0f32; n + 1]);
    let (mut line, mut out) = (vec![0f32; n], vec![0f32; n]);
    // columns (along z), then rows (along x)
    for x in 0..wu {
        for z in 0..hu {
            line[z] = f[x + z * wu];
        }
        edt_line(&line[..hu], &mut out[..hu], &mut v, &mut zs);
        for z in 0..hu {
            f[x + z * wu] = out[z];
        }
    }
    for z in 0..hu {
        edt_line(&f[z * wu..(z + 1) * wu], &mut out[..wu], &mut v, &mut zs);
        f[z * wu..(z + 1) * wu].copy_from_slice(&out[..wu]);
    }
    let cap = cap_cells as f32 * 4.0;
    for e in &mut f {
        *e = (e.sqrt() * 4.0).min(cap);
    }
    f
}

/// One line of the squared Euclidean distance transform (Felzenszwalb & Huttenlocher): `d[q] = min over p of f[p] + (q - p)^2`, infinite
/// entries of `f` are skipped.
fn edt_line(f: &[f32], d: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    let mut k: isize = -1;
    for q in 0..n {
        if !f[q].is_finite() {
            continue;
        }
        if k < 0 {
            k = 0;
            v[0] = q;
            z[0] = f32::NEG_INFINITY;
            z[1] = f32::INFINITY;
            continue;
        }
        loop {
            let p = v[k as usize];
            let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * (q as f32 - p as f32));
            if s <= z[k as usize] {
                k -= 1;
                if k < 0 {
                    // (cannot happen: z[0] is -inf)
                    k = 0;
                    v[0] = q;
                    z[0] = f32::NEG_INFINITY;
                    z[1] = f32::INFINITY;
                    break;
                }
            } else {
                k += 1;
                v[k as usize] = q;
                z[k as usize] = s;
                z[k as usize + 1] = f32::INFINITY;
                break;
            }
        }
    }
    if k < 0 {
        d.fill(f32::INFINITY);
        return;
    }
    let mut j = 0usize;
    for (q, e) in d.iter_mut().enumerate() {
        while z[j + 1] < q as f32 {
            j += 1;
        }
        let dq = q as f32 - v[j] as f32;
        *e = dq * dq + f[v[j]];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disc of id 1 (radius `r` cells) in a field of id 0.
    fn disc(w: i32, r: i32) -> Vec<i32> {
        let c = w / 2;
        (0..w * w).map(|i| ((i % w - c).pow(2) + (i / w - c).pow(2) <= r * r) as i32).collect()
    }

    #[test]
    fn edges_are_zero_and_the_middle_of_a_patch_is_its_radius() {
        let (w, r) = (61, 20);
        let ids = disc(w, r);
        let d = distance_field(&ids, w, w, 100);
        let c = w / 2;
        // the middle of the disc: its distance to the ring of seeds is about r cells (the ring's cells are the outermost, radius r)
        let mid = d[(c + c * w) as usize];
        assert!((mid - 4.0 * r as f32).abs() <= 4.0 * 1.5, "{mid}");
        // both sides of the edge are 0
        for x in 0..w - 1 {
            let (a, b) = (ids[(x + c * w) as usize], ids[(x + 1 + c * w) as usize]);
            if a != b {
                assert_eq!((d[(x + c * w) as usize], d[(x + 1 + c * w) as usize]), (0.0, 0.0));
            }
        }
        // a cell two cells in from the edge on the axis is at most 2 cells = 8 blocks from it (a diagonal seed can be nearer)
        let near = d[(c + r - 2 + c * w) as usize];
        assert!((4.0..=8.0).contains(&near), "{near}");
    }

    #[test]
    fn a_straight_wall_gives_the_exact_distance_and_the_cap() {
        // columns 0..39 id 0, 40..79 id 1
        let (w, h) = (80, 7);
        let ids: Vec<i32> = (0..w * h).map(|i| (i % w >= 40) as i32).collect();
        let d = distance_field(&ids, w, h, 10);
        for x in 0..w {
            let want = if x <= 39 { 39 - x } else { x - 40 }.min(10) as f32 * 4.0;
            assert_eq!(d[x as usize + 3 * w as usize], want, "x {x}");
        }
        // no seed at all (one id): everything is the cap
        let d = distance_field(&vec![5; 100], 10, 10, 6);
        assert!(d.iter().all(|&e| e == 24.0));
    }

    #[test]
    fn matches_a_brute_force_distance_on_a_noisy_map() {
        let (w, h) = (37, 29);
        let mut s = 12345u32;
        let ids: Vec<i32> = (0..w * h)
            .map(|_| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                (s >> 28).is_multiple_of(3) as i32
            })
            .collect();
        let seeds: Vec<(i32, i32)> = (0..h)
            .flat_map(|z| (0..w).map(move |x| (x, z)))
            .filter(|&(x, z)| {
                let id = ids[(x + z * w) as usize];
                [(-1, 0), (1, 0), (0, -1), (0, 1)].iter().any(|&(dx, dz)| {
                    let (a, b) = (x + dx, z + dz);
                    a >= 0 && b >= 0 && a < w && b < h && ids[(a + b * w) as usize] != id
                })
            })
            .collect();
        let d = distance_field(&ids, w, h, 8);
        for z in 0..h {
            for x in 0..w {
                let best = seeds.iter().map(|&(a, b)| (((a - x).pow(2) + (b - z).pow(2)) as f32).sqrt() * 4.0).fold(f32::INFINITY, f32::min).min(32.0);
                assert!((d[(x + z * w) as usize] - best).abs() < 1e-3, "({x},{z}) {} vs {best}", d[(x + z * w) as usize]);
            }
        }
    }

    #[test]
    fn distance_to_a_set_matches_a_brute_force_distance_and_is_zero_inside_it() {
        let (w, h) = (41, 33);
        let mut st = 777u32;
        let ids: Vec<i32> = (0..w * h)
            .map(|_| {
                st = st.wrapping_mul(1664525).wrapping_add(1013904223);
                [0, 1, 2, 24][(st >> 28) as usize % 4]
            })
            .collect();
        let mut members = [false; 256];
        members[0] = true;
        members[24] = true;
        let d = distance_to_set(&ids, w, h, 9, &members);
        for z in 0..h {
            for x in 0..w {
                let best = (0..h)
                    .flat_map(|b| (0..w).map(move |a| (a, b)))
                    .filter(|&(a, b)| members[ids[(a + b * w) as usize] as usize])
                    .map(|(a, b)| (((a - x).pow(2) + (b - z).pow(2)) as f32).sqrt() * 4.0)
                    .fold(f32::INFINITY, f32::min)
                    .min(36.0);
                assert!((d[(x + z * w) as usize] - best).abs() < 1e-3, "({x},{z})");
                if members[ids[(x + z * w) as usize] as usize] {
                    assert_eq!(d[(x + z * w) as usize], 0.0);
                }
            }
        }
        // no member at all: the cap everywhere
        assert!(distance_to_set(&vec![5; 64], 8, 8, 3, &members).iter().all(|&e| e == 12.0));
    }
}
