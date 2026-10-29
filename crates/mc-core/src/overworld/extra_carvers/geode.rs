//! Crystal rooms (WG-CAVES2): a rounded hollow inside a shell of a chosen block (obsidian, glass, glowstone ...), lined on the inside with a
//! second block here and there. Starts like the caverns: a start chunk draws its rooms from a `Random` seeded by (seed, carver, start chunk)
//! and every chunk within reach carves its part.
//!
//! The shell and the hollow replace anything but bedrock inside the carver's rows (the room is sealed even where it cuts a cave or a lake).

use super::noise;
use super::{hash, unit, Rule, Sink};
use crate::gen_config::ExtraCarver;
use crate::math_helper::floor_d;
use mc_jvm::JavaRandom;

const SALT_GEODE: u64 = 0x923f_82a4_af19_4f9b;

/// Crystal rooms started in chunk `start`, clipped to the sink's chunk.
pub(super) fn geodes(seed: u64, idx: usize, e: &ExtraCarver, start: (i32, i32), sink: &mut Sink) {
    let r = JavaRandom::new(hash(seed, SALT_GEODE, idx as i32, start.0, start.1) as i64);
    let rule = Rule::of(e, idx);
    let (lo, hi) = (e.min_y.max(1), e.max_y.min(sink.col_h - 2));
    for _ in 0..crate::gen_draw::count(&r, e.frequency) {
        let x = start.0.wrapping_mul(16).wrapping_add(r.next_int_bounded(16)) as f64 + 0.5;
        let z = start.1.wrapping_mul(16).wrapping_add(r.next_int_bounded(16)) as f64 + 0.5;
        let y = e.min_y + r.next_int_bounded((e.max_y - e.min_y + 1).max(1));
        let big = e.size * (0.8 + 0.4 * r.next_double());
        let squash = 0.75 + 0.2 * r.next_double();
        let shape = hash(r.next_long() as u64, SALT_GEODE, idx as i32, 1, 0);
        if lo <= hi {
            room(sink, &rule, e, shape, [x, y as f64 + 0.5, z], big, squash, (lo, hi));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn room(sink: &mut Sink, rule: &Rule, e: &ExtraCarver, shape: u64, c: [f64; 3], big: f64, squash: f64, (lo, hi): (i32, i32)) {
    let thick = e.shell_thickness.clamp(1.0, 4.0);
    let inner = (big - thick).max(1.5);
    let reach = big * 1.14;
    let x0 = (floor_d(c[0] - reach).wrapping_sub(sink.base_x)).max(0);
    let x1 = (floor_d(c[0] + reach).wrapping_sub(sink.base_x)).min(15);
    let z0 = (floor_d(c[2] - reach).wrapping_sub(sink.base_z)).max(0);
    let z1 = (floor_d(c[2] + reach).wrapping_sub(sink.base_z)).min(15);
    let y0 = floor_d(c[1] - reach * squash).max(lo);
    let y1 = floor_d(c[1] + reach * squash).min(hi);
    if x0 > x1 || z0 > z1 || y0 > y1 {
        return;
    }
    let shell = e.shell_block.clamp(0, 255) as u8;
    let crystal = e.crystal_block.clamp(0, 255) as u8;
    let crystal_seed = shape ^ 0xC5;
    for x in x0..=x1 {
        let wx = x.wrapping_add(sink.base_x);
        let dx = wx as f64 + 0.5 - c[0];
        for z in z0..=z1 {
            let wz = z.wrapping_add(sink.base_z);
            let dz = wz as f64 + 0.5 - c[2];
            for row in y0..=y1 {
                let dy = (row as f64 + 0.5 - c[1]) / squash;
                let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                if dist >= reach {
                    continue;
                }
                // the wall wobbles by up to 12 %
                let wobble = 1.0 + 0.24 * (noise::value(shape, wx as f64 / 7.0, row as f64 / 7.0, wz as f64 / 7.0) as f64 - 0.5);
                let d = dist / wobble;
                if d < inner {
                    sink.clear(rule, x, z, row);
                    if crystal != 0 && d > inner - 1.2 && unit(hash(crystal_seed, 1, wx, row, wz)) < e.crystal_chance {
                        sink.put(rule, x, z, row, crystal);
                    }
                } else if d < big && shell != 0 {
                    sink.put(rule, x, z, row, shell);
                }
            }
        }
    }
}
