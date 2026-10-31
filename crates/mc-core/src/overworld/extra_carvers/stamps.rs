//! Sculpted cave stamps (WG-T3, `ExtraKind::Stamps`): volumes and tube paths from the stamp library, scattered on a lattice. Like the noise
//! fields this is a function of the block position alone: a chunk lists the placements near it (a pure hash of the lattice cell, see
//! `mc_worldgen_config::stamps`) and carves every block of the chunk whose signed distance to a stamp is negative. Two chunks agree on a stamp
//! that crosses their border, and the Studio's preview calls the same function.

use super::{Rule, Sink};
use crate::gen_config::ExtraCarver;
use mc_worldgen_config::stamps::{ScatterSet, Want};

/// The owner id of the placements of carver `idx` (kept apart from biome ids and graph nodes).
pub(super) fn owner(idx: usize) -> u64 {
    0x1_0000 + idx as u64
}

pub(super) fn carve(seed: u64, idx: usize, e: &ExtraCarver, sink: &mut Sink) {
    let Some(set) = ScatterSet::new(seed, owner(idx), 0, &e.stamps, Want::Cave) else { return };
    let (lo, hi) = (e.min_y.max(1), e.max_y.min(sink.col_h - 2));
    if lo > hi {
        return;
    }
    let (bx, bz) = (sink.base_x as f64, sink.base_z as f64);
    let list = set.cave_placements(e.min_y, e.max_y, [bx, bz, bx + 15.0, bz + 15.0]);
    let rule = Rule::of(e, idx);
    for cp in &list {
        if !cp.reaches(bx, bz, bx + 15.0, bz + 15.0, lo as f64, hi as f64) {
            continue;
        }
        let r0 = ((cp.y - cp.reach_y).floor() as i32).max(lo);
        let r1 = ((cp.y + cp.reach_y).ceil() as i32).min(hi);
        for x in 0..16 {
            let wx = bx + x as f64 + 0.5;
            if (wx - cp.p.x).abs() > cp.reach_xz {
                continue;
            }
            for z in 0..16 {
                let wz = bz + z as f64 + 0.5;
                if (wz - cp.p.z).abs() > cp.reach_xz {
                    continue;
                }
                for row in r0..=r1 {
                    if cp.sd(wx, row as f64 + 0.5, wz) < 0.0 {
                        sink.carve(&rule, x, z, row);
                    }
                }
            }
        }
    }
}
