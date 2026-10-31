//! Cave surface rules (WG-CAVES2): after all carvers ran, the blocks next to the cells a carver made get the carver's rules - gravel or obsidian
//! floors, glowstone ceilings, mossy walls, cobwebs in the air. See [`CaveRule`].
//!
//! For every cell the carver made (and that is still open: air, or a liquid it filled), the block under it is a *floor* candidate, the block over it a
//! *ceiling* candidate and the four blocks beside it *wall* candidates (not across the chunk's border: a wall block in the next chunk is that
//! chunk's, and the cell it belongs to is not known there). A candidate is a solid block (not air, water, lava or bedrock); one block can be several
//! faces at once (a pillar's top is a floor and its sides are walls). The first rule, in list order, whose face, row range, patch noise and chance all
//! say yes replaces the candidate. A rule with `inside` instead puts its block in the air cell next to the candidate (cobwebs); those run after the
//! replacing rules. Everything is a function of the block position and the carved cells of the chunk, so the result does not depend on the order
//! chunks are made in.

use super::noise;
use super::{hash, mix64, unit, Sink};
use crate::biome::block;
use crate::gen_config::{CaveFace, CaveRule, ExtraCarver};

const SALT_RULE: u64 = 0x59f1_11f1_b605_d019;

const FLOOR: u8 = 1;
const CEILING: u8 = 2;
const WALL: u8 = 4;

const fn solid_of(b: u8) -> bool {
    !matches!(b, block::AIR | block::WATER | block::FLOWING_WATER | block::LAVA | block::FLOWING_LAVA | block::BEDROCK)
}

/// [`solid_of`] of every block id.
static SOLID: [bool; 256] = {
    let mut t = [false; 256];
    let mut i = 0;
    while i < 256 {
        t[i] = solid_of(i as u8);
        i += 1;
    }
    t
};

#[inline(always)]
fn solid(b: u8) -> bool {
    SOLID[b as usize]
}

/// The face bits a rule is for.
#[inline]
fn mask(f: CaveFace) -> u8 {
    match f {
        CaveFace::Floor => FLOOR,
        CaveFace::Ceiling => CEILING,
        CaveFace::Wall => WALL,
        CaveFace::Any => FLOOR | CEILING | WALL,
    }
}

/// The six neighbours of a cell: (face of the neighbour, dx, dz, drow).
const SIDES: [(u8, i32, i32, i32); 6] = [(FLOOR, 0, 0, -1), (CEILING, 0, 0, 1), (WALL, -1, 0, 0), (WALL, 1, 0, 0), (WALL, 0, -1, 0), (WALL, 0, 1, 0)];

/// Block index to (column `x * 16 + z`, row), by shifts when the column height is a power of two.
struct Split {
    h: usize,
    shift: Option<u32>,
}

impl Split {
    fn new(h: usize) -> Split {
        Split { h, shift: h.is_power_of_two().then(|| h.trailing_zeros()) }
    }

    #[inline]
    fn of(&self, i: usize) -> (usize, usize) {
        match self.shift {
            Some(s) => (i >> s, i & (self.h - 1)),
            None => (i / self.h, i % self.h),
        }
    }
}

/// Calls `f` with the index of every non-zero byte of `v`, ascending (eight bytes at a time skip the zeros).
fn for_nonzero(v: &[u8], mut f: impl FnMut(usize)) {
    let mut chunks = v.chunks_exact(8);
    let mut base = 0;
    for c in &mut chunks {
        if u64::from_ne_bytes(c.try_into().expect("8 bytes")) != 0 {
            for (k, &b) in c.iter().enumerate() {
                if b != 0 {
                    f(base + k);
                }
            }
        }
        base += 8;
    }
    for (k, &b) in chunks.remainder().iter().enumerate() {
        if b != 0 {
            f(base + k);
        }
    }
}

/// Whether the rule passes its patch noise and its chance at the place (`wx`, `row`, `wz`). `h0` is `mix64(seed ^ SALT_RULE)` of the rule's
/// chance hash (`hash(seed ^ (idx << 8 | ri), SALT_RULE, wx, row, wz)` without its first round). The two tests are independent, so the cheaper
/// one (the chance) goes first.
#[inline]
fn passes(r: &CaveRule, h0: u64, noise_seed: u64, (wx, row, wz): (i32, i32, i32)) -> bool {
    if !(r.chance >= 1.0) {
        let h = mix64(mix64(mix64(h0.wrapping_add(wx as u32 as u64)).wrapping_add((row as u32 as u64) << 1 | 1)).wrapping_add((wz as u32 as u64) << 2 | 3));
        if !(unit(h) < r.chance) {
            return false;
        }
    }
    if r.threshold > 0.0 {
        let k = 1.0 / r.scale.max(2.0);
        if (noise::value(noise_seed, wx as f64 * k, row as f64 * k, wz as f64 * k) as f64) < r.threshold {
            return false;
        }
    }
    true
}

/// Applies the rules of carver `idx` to the cells it made in the chunk.
pub(super) fn apply(seed: u64, idx: usize, e: &ExtraCarver, sink: &mut Sink) {
    let marks = match sink.carved.get_mut(idx) {
        Some(c) => std::mem::take(c),
        None => return,
    };
    if marks.is_empty() || e.rules.is_empty() {
        return;
    }
    let col_h = sink.col_h as usize;
    let ids: Vec<u8> = e.rules.iter().map(|r| r.block.clamp(0, 255) as u8).collect();
    let noise_seeds: Vec<u64> = (0..e.rules.len()).map(|ri| hash(seed, SALT_RULE, idx as i32, ri as i32, 0)).collect();
    let chance_h0: Vec<u64> = (0..e.rules.len()).map(|ri| mix64(seed ^ ((idx as u64) << 8 | ri as u64) ^ SALT_RULE)).collect();
    // the open cells (ascending) and their solid neighbours: per block index the faces it is for the carver's cells
    let split = Split::new(col_h);
    let mut open = Vec::new();
    let mut faces_of = vec![0u8; sink.blocks.len()];
    for_nonzero(&marks, |ci| {
        if solid(sink.blocks[ci]) {
            // (another carver's shell, or something else, has since filled the cell)
            return;
        }
        open.push(ci);
        let (xz, row) = split.of(ci);
        let (x, z) = ((xz >> 4) as i32, (xz & 15) as i32);
        for (face, dx, dz, dr) in SIDES {
            let (tx, tz, tr) = (x + dx, z + dz, row as i32 + dr);
            if !(0..16).contains(&tx) || !(0..16).contains(&tz) || tr < 0 || tr >= sink.col_h {
                continue;
            }
            let ti = (tx as usize * 16 + tz as usize) * col_h + tr as usize;
            if solid(sink.blocks[ti]) {
                faces_of[ti] |= face;
            }
        }
    });
    // 1. rules that replace the surface block: once per block, with all its faces
    for_nonzero(&faces_of, |ti| {
        let faces = faces_of[ti];
        let (xz, tr) = split.of(ti);
        let (wx, wz) = (((xz >> 4) as i32).wrapping_add(sink.base_x), ((xz & 15) as i32).wrapping_add(sink.base_z));
        let tr = tr as i32;
        for (ri, r) in e.rules.iter().enumerate() {
            if r.inside || mask(r.surface) & faces == 0 || tr < r.min_y || tr > r.max_y {
                continue;
            }
            if passes(r, chance_h0[ri], noise_seeds[ri], (wx, tr, wz)) {
                sink.blocks[ti] = ids[ri];
                break;
            }
        }
    });
    // 2. rules that put their block in the air next to the surface
    if e.rules.iter().any(|r| r.inside) {
        for ci in open {
            if sink.blocks[ci] != block::AIR {
                continue;
            }
            let (xz, row) = split.of(ci);
            let row = row as i32;
            let (x, z) = ((xz >> 4) as i32, (xz & 15) as i32);
            let (wx, wz) = (x.wrapping_add(sink.base_x), z.wrapping_add(sink.base_z));
            'sides: for (face, dx, dz, dr) in SIDES {
                let (tx, tz, tr) = (x + dx, z + dz, row + dr);
                if !(0..16).contains(&tx) || !(0..16).contains(&tz) || tr < 0 || tr >= sink.col_h {
                    continue;
                }
                if !solid(sink.blocks[(tx as usize * 16 + tz as usize) * col_h + tr as usize]) {
                    continue;
                }
                for (ri, r) in e.rules.iter().enumerate() {
                    if !r.inside || mask(r.surface) & face == 0 || tr < r.min_y || tr > r.max_y {
                        continue;
                    }
                    if passes(r, chance_h0[ri], noise_seeds[ri], (wx, row, wz)) {
                        sink.blocks[ci] = ids[ri];
                        break 'sides;
                    }
                }
            }
        }
    }
}
