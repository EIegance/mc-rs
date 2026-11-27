//! LOD v2 forests on seed-built land (`docs/extensions/lod/FORESTS.md`; **not vanilla**, an extension): the trees of the distant terrain that no real chunk
//! has replaced yet. One list of trees per chunk, a pure function of (seed, chunk, the biome at the chunk's middle): the biome decorator's count
//! (`BiomeDecorator.treesPerChunk` plus its one-in-ten extra tree) and the 1.6.4 tree generators' shapes and height ranges, at hashed places. "The right
//! forest, not the same trees": the real population (the same trees the world will grow) is slice V2-7 and replaces level 0 / 1 of this.
//!
//! - **Levels 0 and 1** ([`super::Sampler::column_with`]): the trees are written into the raw chunk as logs and leaves before the freeze (snow falls on the
//!   canopies), so the voxelizer's light, the level-1 mip rule (leaves over trunk, the fill quartile) and the mesher see real tree shapes.
//! - **Levels 2 and 3**: the *same* list is rasterized into the coarse voxels: a voxel holds leaves where a canopy crosses it, with the LK-3 fill quartile
//!   of the leaf blocks counted in it. The far forest is the integral of the near one by construction (same places, same heights, same cover).
//! - **Levels 4 and up** (a voxel column is a chunk or more): statistics only ([`stats`]): a voxel column carries a leaf voxel over its ground with the
//!   probability that a tree stands in it, filled by the expected leaf blocks.
//!
//! A tree never leaves its chunk (its trunk keeps the canopy's radius from the chunk's edge; canopies still reach the edge, so no grid shows from above):
//! a chunk's trees need no neighbour, and a far node only walks the chunks it covers.

pub const LOG: u8 = 17;
pub const LEAVES: u8 = 18;
/// The wood / leaf types (the low two metadata bits of logs and leaves).
pub const OAK: u8 = 0;
pub const SPRUCE: u8 = 1;
pub const BIRCH: u8 = 2;
pub const JUNGLE: u8 = 3;
/// No tree's top leaf is higher than this over its base.
pub const MAX_TOP: i32 = 32;

/// SplitMix64 over (seed, two coordinates, a salt): the one source of the forests' randomness (no `Random`, no state).
pub fn mix(seed: i64, a: i32, b: i32, salt: u32) -> u64 {
    let mut z = (seed as u64) ^ (a as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (b as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ ((salt as u64) << 32 | 0x5851_F42D);
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The top 24 bits of a hash as a number in `[0, 1)`.
pub fn u01(h: u64) -> f32 {
    (h >> 40) as f32 / (1u64 << 24) as f32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// `WorldGenTrees`: four leaf layers at the top, the lower two of radius `r`, the upper two of `r - 1`, corners thinned (r 2: oak, birch, jungle tree;
    /// r 3 stands in for the big oak, the swamp oak and the huge jungle tree).
    Round { r: i32 },
    /// `WorldGenTaiga2` / `WorldGenTaiga1`: one leaf on top, then layers of radius 1, 2, 1, 2 ... down to `bare` blocks over the base.
    Cone { bare: i32 },
    /// `WorldGenShrub`: one log and a dome of leaves of radius 2, 1, 0.
    Shrub,
    /// `WorldGenBigTree` (the big oak): a trunk and a round crown of radius `r` ending `height` over the base, a little thinned at its rim.
    Ball { r: i32 },
    /// `WorldGenHugeTrees` (the huge jungle tree): a 2 x 2 trunk, a parasol of three discs (radius 5, 4, 3) on top and discs of radius 3, 2, 1 on branch
    /// ends four blocks out, every two to five blocks down the upper half.
    Huge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tree {
    /// The trunk's place in its chunk.
    pub x: u8,
    pub z: u8,
    /// Logs: `base .. base + height`.
    pub height: i32,
    pub wood: u8,
    pub leaf: u8,
    pub shape: Shape,
    pub hash: u64,
}

impl Tree {
    /// The widest leaf layer's reach from the trunk.
    pub fn radius(&self) -> i32 {
        match self.shape {
            Shape::Round { r } => r,
            Shape::Cone { .. } | Shape::Shrub => 2,
            Shape::Ball { r } => r,
            Shape::Huge => 5,
        }
    }

    /// The farthest a leaf is from the trunk's place along an axis (the huge tree's branch ends: 4 + 3 + the 2 x 2 trunk's second cell).
    pub fn reach(&self) -> i32 {
        match self.shape {
            Shape::Huge => 8,
            _ => self.radius() + 1,
        }
    }

    /// The jungle trees hang vines (on the trunk and the canopy's edge) that the clear-space check of a later tree near them refuses.
    pub fn has_vines(&self) -> bool {
        self.wood == JUNGLE && !matches!(self.shape, Shape::Shrub)
    }

    /// The trunk's cells from its place: one, or the 2 x 2 of the huge tree.
    pub fn trunk(&self) -> &'static [(i32, i32)] {
        match self.shape {
            Shape::Huge => &[(0, 0), (1, 0), (0, 1), (1, 1)],
            _ => &[(0, 0)],
        }
    }

    /// A number in `0..n` from the tree's hash and a counter (the huge tree's branch draws).
    fn draw(&self, k: u32, n: u32) -> u32 {
        (mix(self.hash as i64, k as i32, 0x7A, 0xB7) >> 20) as u32 % n
    }

    /// The highest leaf, in blocks over the base (the base is the block over the ground).
    pub fn top(&self) -> i32 {
        match self.shape {
            Shape::Round { .. } | Shape::Cone { .. } | Shape::Ball { .. } | Shape::Huge => self.height,
            Shape::Shrub => 2,
        }
    }

    fn corner_kept(&self, dx: i32, dy: i32, dz: i32) -> bool {
        (self.hash >> (((dx + 4) + (dz + 4) * 9 + dy * 81) % 61)) & 1 == 1
    }

    /// Every leaf block as `(dx, dy, dz)` from the trunk's base (the trunk's own cells inside the canopy included: the log is written after).
    pub fn for_each_leaf(&self, mut f: impl FnMut(i32, i32, i32)) {
        let mut layer = |dy: i32, rad: i32, cut_all: bool, t: &Tree| {
            for dx in -rad..=rad {
                for dz in -rad..=rad {
                    let corner = rad > 0 && dx.abs() == rad && dz.abs() == rad;
                    if corner && (cut_all || !t.corner_kept(dx, dy, dz)) {
                        continue;
                    }
                    f(dx, dy, dz);
                }
            }
        };
        match self.shape {
            Shape::Round { r } => {
                for d in -3..=0 {
                    // (WorldGenTrees: radius 1 - d / 2; the top layer never has corners, the others lose each with one chance in two)
                    layer(self.height + d, r - 1 + i32::from(d <= -2), d == 0, self);
                }
            }
            Shape::Cone { bare } => {
                layer(self.height, 0, true, self);
                let mut rad = 1;
                let mut dy = self.height - 1;
                while dy >= bare.max(1) {
                    layer(dy, rad, true, self);
                    rad = if rad == 1 { 2 } else { 1 };
                    dy -= 1;
                }
            }
            Shape::Shrub => {
                for dy in 0..=2 {
                    layer(dy, 2 - dy, false, self);
                }
            }
            Shape::Ball { r } => {
                // (a squashed sphere: its middle `r` under the top; the rim keeps one leaf in three of what is outside 0.6 of the radius)
                let mid = self.height - r;
                for dy in (self.height - 2 * r).max(0)..=self.height {
                    let up = dy - mid;
                    let rad2 = r * r - up * up + r;
                    for dx in -r..=r {
                        for dz in -r..=r {
                            let d2 = dx * dx + dz * dz;
                            if d2 > rad2 || (d2 * 5 > rad2 * 3 && !self.corner_kept(dx, dy, dz) && self.corner_kept(dz, dy, dx + 1)) {
                                continue;
                            }
                            f(dx, dy, dz);
                        }
                    }
                }
            }
            Shape::Huge => {
                // WorldGenHugeTrees.placeLeavesRing: a disc round the 2 x 2 trunk's corner, a quarter of its rim cells missing
                let mut ring = |cx: i32, cz: i32, layer: i32, r: i32, t: &Tree| {
                    for dx in cx - r..=cx + r + 1 {
                        for dz in cz - r..=cz + r + 1 {
                            let (ox, oz) = (dx - cx, dz - cz);
                            let d2 = ox * ox + oz * oz;
                            let in_ring = (ox >= 0 || oz >= 0 || d2 <= r * r) && (ox <= 0 && oz <= 0 || d2 <= (r + 1) * (r + 1));
                            let hole = d2 > (r - 1) * (r - 1) && (t.hash >> ((dx * 7 + dz * 13 + layer * 3).rem_euclid(30) * 2)) & 3 == 0;
                            if in_ring && !hole {
                                f(dx, layer, dz);
                            }
                        }
                    }
                };
                let h = self.height;
                for layer in h - 2..=h {
                    ring(0, 0, layer, 2 + 1 - (layer - h), self);
                }
                let mut yy = h - 2 - self.draw(0, 4) as i32;
                let mut k = 1;
                while yy > h / 2 {
                    let angle = self.draw(k, 3600) as f32 * (std::f32::consts::TAU / 3600.0);
                    let (bx, bz) = ((0.5 + angle.cos() * 4.0) as i32, (0.5 + angle.sin() * 4.0) as i32);
                    for layer in yy - 2..=yy {
                        ring(bx, bz, layer, 1 - (layer - yy), self);
                    }
                    yy -= 2 + self.draw(k + 1, 4) as i32;
                    k += 2;
                }
            }
        }
    }

    /// The number of leaf blocks.
    pub fn leaf_blocks(&self) -> u32 {
        let mut n = 0;
        self.for_each_leaf(|_, _, _| n += 1);
        n
    }
}

/// The forests of a biome: its trees a chunk (the decorator's count; the fraction is a chance) and which tree a hash picks.
#[derive(Clone, Copy)]
pub struct Forest {
    pub per_chunk: f32,
    pick: fn(u64) -> (Shape, i32, u8, u8),
}

fn oak(h: u64) -> (Shape, i32, u8, u8) {
    if (h >> 16).is_multiple_of(10) {
        (Shape::Ball { r: 4 }, 8 + ((h >> 24) % 6) as i32, OAK, OAK)
    } else {
        (Shape::Round { r: 2 }, 4 + ((h >> 24) % 3) as i32, OAK, OAK)
    }
}

fn forest(h: u64) -> (Shape, i32, u8, u8) {
    // BiomeGenForest: one in five a birch, else one in ten a big oak, else an oak
    if (h >> 32).is_multiple_of(5) {
        (Shape::Round { r: 2 }, 5 + ((h >> 24) % 3) as i32, BIRCH, BIRCH)
    } else {
        oak(h)
    }
}

fn taiga(h: u64) -> (Shape, i32, u8, u8) {
    // BiomeGenTaiga: one in three the pine (leaves at the top only), else the spruce
    if (h >> 16).is_multiple_of(3) {
        let height = 7 + ((h >> 24) % 5) as i32;
        (Shape::Cone { bare: height - 4 }, height, SPRUCE, SPRUCE)
    } else {
        (Shape::Cone { bare: 1 + ((h >> 32) % 2) as i32 }, 6 + ((h >> 24) % 4) as i32, SPRUCE, SPRUCE)
    }
}

fn swamp(h: u64) -> (Shape, i32, u8, u8) {
    (Shape::Round { r: 3 }, 5 + ((h >> 24) % 4) as i32, OAK, OAK)
}

fn jungle(h: u64) -> (Shape, i32, u8, u8) {
    // BiomeGenJungle: one in ten a big oak, else one in two a shrub, else one in three the huge tree, else the jungle tree (WorldGenTrees: 4 + rand(7) + rand(3))
    match (h >> 16) % 1000 {
        0..=99 => (Shape::Ball { r: 4 }, 8 + ((h >> 24) % 6) as i32, OAK, OAK),
        100..=549 => (Shape::Shrub, 1, JUNGLE, OAK),
        550..=699 => (Shape::Huge, 10 + ((h >> 28) % 20) as i32 + ((h >> 40) % 3) as i32, JUNGLE, JUNGLE),
        _ => (Shape::Round { r: 2 }, 4 + ((h >> 24) % 7) as i32 + ((h >> 40) % 3) as i32, JUNGLE, JUNGLE),
    }
}

/// The forests of the 1.6.4 biome `id` (`None`: no trees: plains, deserts, beaches, mushroom islands, the Beta band biomes and ids this table does not know).
pub fn forest_of(biome: u8) -> Option<Forest> {
    Some(match biome {
        4 | 18 => Forest { per_chunk: 10.0, pick: forest },
        5 | 19 => Forest { per_chunk: 10.0, pick: taiga },
        6 => Forest { per_chunk: 2.0, pick: swamp },
        21 | 22 => Forest { per_chunk: 50.0, pick: jungle },
        // (treesPerChunk 0: the decorator's one extra tree in ten chunks)
        3 | 7 | 11 | 12 | 13 | 20 => Forest { per_chunk: 0.1, pick: oak },
        _ => return None,
    })
}

/// The trees of chunk `(cx, cz)` whose middle column's biome is `biome`, in a fixed order. Where each stands on the ground (or does not: water, sand,
/// stone) is the caller's: a tree is only a place, a height and a shape here. The decorator's count is the number of *tries*: as in vanilla (a try
/// lands on the height map, and leaves are no soil), a try under the canopy of an earlier tree of the list grows nothing. The rule is the list's own, so
/// every level drops the same trees.
pub fn trees_of_chunk(seed: i64, cx: i32, cz: i32, biome: u8) -> Vec<Tree> {
    let Some(f) = forest_of(biome) else { return Vec::new() };
    let n = f.per_chunk.floor() as u32 + u32::from(u01(mix(seed, cx, cz, 0)) < f.per_chunk.fract());
    let mut out: Vec<Tree> = Vec::with_capacity(n as usize);
    for i in 0..n {
        let hash = mix(seed, cx, cz, i + 1);
        let (shape, height, wood, leaf) = (f.pick)(hash);
        let mut t = Tree { x: 0, z: 0, height, wood, leaf, shape, hash };
        // (anywhere in the chunk: a canopy reaches over the chunk's edge, and the chunks it reaches into take it in: [`trees_near`])
        t.x = ((hash & 0xFF) % 16) as u8;
        t.z = (((hash >> 8) & 0xFF) % 16) as u8;
        let dist = |o: &Tree| (o.x as i32 - t.x as i32).abs().max((o.z as i32 - t.z as i32).abs());
        // (a try under an earlier canopy grows nothing; and the generators' clear-space checks: the spruce and the pine take only air and leaves in their crown's
        // radius, so no trunk stands within 3; the jungle trees and the huge tree refuse the vines the earlier jungle trees hang: within 3, the huge one 5)
        let blocked = out.iter().any(|o| {
            let d = dist(o);
            d <= o.radius()
                || (matches!(t.shape, Shape::Cone { .. }) && d <= 3)
                || (o.has_vines() && match t.shape {
                    Shape::Huge => d <= 5,
                    Shape::Round { .. } => t.wood == JUNGLE && d <= 3,
                    Shape::Ball { .. } => d <= 3,
                    _ => false,
                })
        });
        // (and the terrain: the conifers and the huge tree take no block but air and leaves in their crown's radius, so a rise beside the trunk stops them: one
        // in four conifers and one in three huge trees stand on a slope that does)
        let slope = (hash >> 50) % 12;
        let on_slope = match t.shape {
            Shape::Cone { .. } => slope < 3,
            Shape::Huge => slope < 4,
            _ => false,
        };
        if !blocked && !on_slope {
            out.push(t);
        }
    }
    out
}

/// The trees whose canopies reach into chunk `(cx, cz)`: the trees of its eight neighbours and its own as `(x, z, tree)`, the trunk's place in blocks from the
/// chunk's corner (-16..32). `biome_of(cx, cz)` is a chunk's forest biome (the biome of its middle column). A tree is a place and a shape: the ground it
/// stands on is the caller's, and a tree whose trunk is in a neighbour is drawn on the ground at the nearest column of this chunk.
pub fn trees_near(seed: i64, cx: i32, cz: i32, mut biome_of: impl FnMut(i32, i32) -> u8) -> Vec<(i32, i32, Tree)> {
    let mut out = Vec::new();
    for dz in -1..=1 {
        for dx in -1..=1 {
            for t in trees_of_chunk(seed, cx + dx, cz + dz, biome_of(cx + dx, cz + dz)) {
                let (x, z) = (dx * 16 + t.x as i32, dz * 16 + t.z as i32);
                let reach = t.reach();
                if x + reach >= 0 && x - reach < 16 && z + reach >= 0 && z - reach < 16 {
                    out.push((x, z, t));
                }
            }
        }
    }
    out
}

/// What a biome's forest is on average (levels 4 and up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    /// Trees that grow in a chunk (the tries that are not blocked).
    pub per_chunk: f32,
    /// Leaf blocks of one tree.
    pub leaf_blocks: f32,
    /// The most common leaf type.
    pub leaf: u8,
    /// The fraction of the ground columns whose top is a leaf (from above, the canopy's cover).
    pub cover: f32,
    /// The canopy's height over the ground (the top leaf's row + 1) at 32 evenly spaced quantiles of the covered columns, ascending.
    pub tops: [u8; 32],
}

static STATS: [std::sync::OnceLock<Option<Stats>>; 256] = [const { std::sync::OnceLock::new() }; 256];

/// The averages of the biome's tree list over a fixed sample of chunks (seed-independent, so a node's statistics do not depend on where it is; made once).
pub fn stats(biome: u8) -> Option<Stats> {
    *STATS[biome as usize].get_or_init(|| compute_stats(biome))
}

fn compute_stats(biome: u8) -> Option<Stats> {
    forest_of(biome)?;
    let (mut trees, mut blocks, mut kinds) = (0u32, 0u64, [0u32; 4]);
    let mut i = 0;
    while trees < 1024 && i < 16384 {
        for t in trees_of_chunk(0x5EED, i, -i, biome) {
            trees += 1;
            blocks += t.leaf_blocks() as u64;
            kinds[(t.leaf & 3) as usize] += 1;
        }
        i += 1;
    }
    if trees == 0 {
        return None;
    }
    let leaf = (0..4u8).max_by_key(|&k| (kinds[k as usize], 3 - k)).unwrap_or(OAK);
    // the canopy seen from above: per ground column the highest leaf row + 1, over a sample of 192 chunks (a tree's own chunk and its neighbours' reaching in)
    let (mut covered, mut cols) = (0u64, 0u64);
    let mut hist = [0u64; MAX_TOP as usize + 2];
    for k in 0..192 {
        let (cx, cz) = (k * 7 + 3, 100 - k * 3);
        let mut top = [0u8; 256];
        for (x, z, t) in trees_near(0x5EED, cx, cz, |_, _| biome) {
            t.for_each_leaf(|dx, dy, dz| {
                let (lx, lz) = (x + dx, z + dz);
                if (0..16).contains(&lx) && (0..16).contains(&lz) {
                    let c = (lz * 16 + lx) as usize;
                    top[c] = top[c].max((dy + 1) as u8);
                }
            });
        }
        for &h in &top {
            cols += 1;
            if h > 0 {
                covered += 1;
                hist[(h as usize).min(MAX_TOP as usize + 1)] += 1;
            }
        }
    }
    let mut tops = [1u8; 32];
    let mut acc = 0u64;
    let mut h = 0usize;
    for (q, t) in tops.iter_mut().enumerate() {
        let want = (covered as f64 * (q as f64 + 0.5) / 32.0) as u64;
        while acc <= want && h < hist.len() {
            acc += hist[h];
            h += 1;
        }
        *t = h.saturating_sub(1).clamp(1, MAX_TOP as usize + 1) as u8;
    }
    Some(Stats { per_chunk: trees as f32 / i as f32, leaf_blocks: blocks as f32 / trees as f32, leaf, cover: covered as f32 / cols.max(1) as f32, tops })
}

/// The leaf blocks counted in the voxels of a far node (levels 2 and up): `blocks[((vy - vy0) * 32 + vz) * 32 + vx]`.
pub struct Canopy {
    pub vy0: i64,
    pub ny: usize,
    pub blocks: Vec<f32>,
    pub leaf: Vec<u8>,
    /// The highest voxel row that holds leaves (`vy0 - 1`: none).
    pub top_vy: i64,
    /// Levels 4 and up: the voxel columns (`vz * 32 + vx`) whose canopy lies inside their ground voxel: it is the leaves' voxel instead (the row holding the ground's top).
    pub ground: Vec<bool>,
    /// F2: per voxel column (`vz * 32 + vx`) the surface of the highest leaf block in blocks (the block's y + 1), 0 = none: the column plane's leaf top, exact where the
    /// voxels only know the row.
    pub tops: Vec<i32>,
    /// F2: per voxel column the underside of the lowest leaf block (`i32::MAX` = none).
    pub bottoms: Vec<i32>,
}

impl Canopy {
    pub fn new(vy0: i64, ny: usize) -> Canopy {
        Canopy { vy0, ny, blocks: vec![0.0; ny * 1024], leaf: vec![0; ny * 1024], top_vy: vy0 - 1, ground: vec![false; 1024], tops: vec![0; 1024], bottoms: vec![i32::MAX; 1024] }
    }

    /// F2: leaf blocks over voxel column (`vx`, `vz`) spanning `bottom..top` blocks.
    pub fn note_span(&mut self, vx: usize, vz: usize, bottom: i64, top: i64) {
        if vx < 32 && vz < 32 {
            let i = vz * 32 + vx;
            self.tops[i] = self.tops[i].max(top as i32);
            self.bottoms[i] = self.bottoms[i].min(bottom as i32);
        }
    }

    pub fn add(&mut self, vx: usize, vy: i64, vz: usize, blocks: f32, leaf: u8) {
        if vy < self.vy0 || vy >= self.vy0 + self.ny as i64 || vx >= 32 || vz >= 32 {
            return;
        }
        let i = ((vy - self.vy0) as usize * 32 + vz) * 32 + vx;
        self.blocks[i] += blocks;
        self.leaf[i] = leaf;
        self.top_vy = self.top_vy.max(vy);
    }

    /// The leaf blocks and the leaf type of voxel `(vx, vy, vz)` (`vy`: the voxel row counted from y 0), if it holds leaves.
    pub fn get(&self, vx: usize, vy: i64, vz: usize) -> Option<(f32, u8)> {
        if vy < self.vy0 || vy >= self.vy0 + self.ny as i64 {
            return None;
        }
        let i = ((vy - self.vy0) as usize * 32 + vz) * 32 + vx;
        if self.blocks[i] > 0.0 {
            Some((self.blocks[i], self.leaf[i]))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chunks_trees_are_a_pure_function_and_stay_within_reach() {
        for biome in [3u8, 4, 5, 6, 21] {
            for (cx, cz) in [(0, 0), (-7, 3), (100_000, -100_000)] {
                let a = trees_of_chunk(42, cx, cz, biome);
                assert_eq!(a, trees_of_chunk(42, cx, cz, biome), "biome {biome}: the same call, the same trees");
                for t in &a {
                    assert!(t.x < 16 && t.z < 16, "biome {biome}: the trunk is in its chunk");
                    assert!(t.top() <= MAX_TOP && t.height >= 1);
                    let mut n = 0;
                    t.for_each_leaf(|dx, dy, dz| {
                        n += 1;
                        assert!(dx.abs() <= t.reach() && dz.abs() <= t.reach(), "biome {biome}: a leaf {dx} {dz} out of the reach {}", t.reach());
                        assert!((0..=t.top()).contains(&dy), "biome {biome}: leaf row {dy} of a tree {} high", t.top());
                    });
                    assert!(n >= 5, "biome {biome}: a tree of {n} leaves");
                }
            }
        }
        assert_ne!(trees_of_chunk(42, 0, 0, 4), trees_of_chunk(43, 0, 0, 4), "the seed moves the trees");
        assert_ne!(trees_of_chunk(42, 0, 0, 4), trees_of_chunk(42, 1, 0, 4), "the chunk moves the trees");
    }

    #[test]
    fn the_trees_near_a_chunk_are_the_ones_that_reach_it() {
        let near = trees_near(7, 3, -2, |_, _| 21);
        let own = trees_of_chunk(7, 3, -2, 21);
        assert!(own.iter().all(|t| near.iter().any(|(x, z, n)| n == t && *x == t.x as i32 && *z == t.z as i32)), "its own trees are all there");
        assert!(near.len() > own.len(), "a jungle's canopies reach over the edges");
        for (x, z, t) in &near {
            assert!(x + t.reach() >= 0 && x - t.reach() < 16 && z + t.reach() >= 0 && z - t.reach() < 16);
        }
        assert!(trees_near(7, 3, -2, |_, _| 1).is_empty(), "plains have none");
    }

    #[test]
    fn the_huge_jungle_tree_has_a_parasol_and_a_two_by_two_trunk() {
        let t = Tree { x: 8, z: 8, height: 20, wood: JUNGLE, leaf: JUNGLE, shape: Shape::Huge, hash: 0x1234_5678_9ABC_DEF0 };
        assert_eq!(t.trunk().len(), 4);
        let (mut top_rows, mut widest) = ([0u32; 3], 0);
        t.for_each_leaf(|dx, dy, dz| {
            if dy >= 18 {
                top_rows[(dy - 18) as usize] += 1;
            }
            widest = widest.max(dx.abs()).max(dz.abs());
            assert!((0..=20).contains(&dy));
        });
        assert!(top_rows.iter().all(|&n| n > 15), "the three discs of the parasol: {top_rows:?}");
        assert!(top_rows[0] > top_rows[2], "wider at the bottom: {top_rows:?}");
        assert!((5..=8).contains(&widest), "reach {widest}");
    }

    #[test]
    fn the_counts_are_the_decorators() {
        // (the count is the tries: a try under an earlier canopy grows nothing, so a chunk holds fewer, and no trunk stands under another tree's canopy square)
        for (biome, tries, least) in [(4u8, 10usize, 4usize), (19, 10, 4), (6, 2, 1), (22, 50, 5)] {
            let t = trees_of_chunk(1, 5, 5, biome);
            assert!((least..=tries).contains(&t.len()), "biome {biome}: {} trees of {tries} tries", t.len());
            for (k, a) in t.iter().enumerate() {
                for b in &t[..k] {
                    assert!((a.x as i32 - b.x as i32).abs().max((a.z as i32 - b.z as i32).abs()) > b.radius(), "biome {biome}: a trunk under an earlier canopy");
                }
            }
        }
        assert!(stats(4).unwrap().per_chunk > 4.0 && stats(4).unwrap().per_chunk <= 10.0);
        for none in [1u8, 2, 14, 16, 17, 40, 50, 255] {
            assert!(trees_of_chunk(1, 5, 5, none).is_empty(), "biome {none} has no trees");
        }
        // (the default biomes: one tree in ten chunks, within sampling noise)
        let n: usize = (0..4000).map(|i| trees_of_chunk(9, i, 7 - i, 3).len()).sum();
        assert!((290..500).contains(&n), "{n} trees in 4000 extreme hills chunks");
    }

    #[test]
    fn the_oak_is_vanillas_shape() {
        // an oak 5 high: leaves on rows 2..=5, radius 2, 2, 1, 1; the 3 x 3 top has no corners; between 62 - 12 and 62 leaves
        let t = Tree { x: 8, z: 8, height: 5, wood: OAK, leaf: OAK, shape: Shape::Round { r: 2 }, hash: 0 };
        let mut rows = [0u32; 6];
        t.for_each_leaf(|dx, dy, dz| {
            rows[dy as usize] += 1;
            assert!(dx.abs() <= if dy <= 3 { 2 } else { 1 } && dz.abs() <= if dy <= 3 { 2 } else { 1 });
        });
        // (hash 0: every thinned corner is cut)
        assert_eq!(rows, [0, 0, 21, 21, 5, 5]);
        let full = Tree { hash: u64::MAX, ..t };
        assert_eq!(full.leaf_blocks(), 25 + 25 + 9 + 5);
    }

    #[test]
    fn the_statistics_are_the_lists_averages() {
        for biome in [4u8, 5, 6, 21, 3] {
            let s = stats(biome).expect("a forest");
            assert_eq!(s, stats(biome).unwrap(), "the same numbers every time");
            // measured on another seed: within 10 % (V2-7's test line "canopy stats per biome within 10 % of measured")
            let (mut n, mut b) = (0u32, 0u64);
            for i in 0..3000 {
                for t in trees_of_chunk(777, i, i * 3, biome) {
                    n += 1;
                    b += t.leaf_blocks() as u64;
                }
            }
            let mean = b as f32 / n as f32;
            assert!((s.leaf_blocks - mean).abs() <= mean * 0.1, "biome {biome}: {} leaf blocks a tree, measured {mean}", s.leaf_blocks);
        }
        assert_eq!(stats(4).unwrap().leaf, OAK);
        assert_eq!(stats(5).unwrap().leaf, SPRUCE);
        assert!(stats(1).is_none());
    }

    #[test]
    fn the_canopy_grid_counts_and_refuses_what_is_outside() {
        let mut c = Canopy::new(4, 3);
        c.add(1, 5, 2, 3.0, BIRCH);
        c.add(1, 5, 2, 2.0, BIRCH);
        c.add(0, 3, 0, 1.0, OAK);
        c.add(0, 7, 0, 1.0, OAK);
        assert_eq!(c.get(1, 5, 2), Some((5.0, BIRCH)));
        assert_eq!(c.get(0, 3, 0), None);
        assert_eq!(c.get(0, 7, 0), None);
        assert_eq!(c.get(0, 4, 0), None);
        assert_eq!(c.top_vy, 5);
    }
}
