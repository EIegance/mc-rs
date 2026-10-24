//! Tests of the batched model walk (`walk.rs`): the state a batch leaves is the state the queued ops leave.

use super::walk::*;
use crate::emu::matrix::Mat4;
use crate::emu::Emu;
use crate::entities::mstack::{PartMatrices, RegionOp};
use std::sync::Mutex;

/// The switch and the counters are the process's: the tests that touch them run one at a time.
static LOCK: Mutex<()> = Mutex::new(());

/// Deterministic ops of a model walk: balanced pushes, transforms, parts drawn (a mesh the emulator does not hold: the draw returns at once).
fn script(seed: u64, len: usize) -> Vec<RegionOp> {
    let mut s = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let f = |v: u64| ((v >> 11) % 2001) as f32 / 100.0 - 10.0;
    let mut out = vec![RegionOp::Begin];
    let mut open = 0;
    for _ in 0..len {
        let r = next();
        match r % 9 {
            0 => {
                out.push(RegionOp::Push);
                open += 1;
            }
            1 if open > 0 => {
                out.push(RegionOp::Pop);
                open -= 1;
            }
            2 | 3 => out.push(RegionOp::Translate(f(next()), f(next()), f(next()))),
            4 | 5 => out.push(RegionOp::Rotate(f(next()) * 9.0, f(next()), f(next()), f(next()))),
            6 => out.push(RegionOp::Scale(f(next()) / 5.0, f(next()) / 5.0, f(next()) / 5.0)),
            7 => out.push(RegionOp::Draw(3)),
            // a region inside the region (the model's, then each part's)
            8 => out.extend([RegionOp::Begin, RegionOp::Translate(f(next()), f(next()), f(next())), RegionOp::Begin, RegionOp::Rotate(f(next()), 1.0, 0.0, 0.0), RegionOp::End, RegionOp::End]),
            _ => {}
        }
    }
    out.extend(std::iter::repeat_n(RegionOp::Pop, open));
    out.push(RegionOp::End);
    out
}

type Left = ([u32; 16], [u32; 4], u64, (u64, u64));

/// What the emulator holds after the scripts with a command that is not a region op after each: the modelview, the current colour, the epoch, and
/// the ops and batches counted.
fn run(regions: &[Vec<RegionOp>], on: bool) -> Left {
    set_enabled(on);
    let before = counts();
    let e = Emu::detached_with(true);
    for (k, ops) in regions.iter().enumerate() {
        for (n, op) in ops.iter().enumerate() {
            // (the tag changes now and then: a batch ends there)
            e.region(*op, if k % 5 == 4 && n > 7 { 6 } else { 10 });
        }
        // a command between regions
        e.post_pure(|| 0, move |i| i.c_color4f(k as f32 / 10.0, 0.5, 0.25, 1.0));
    }
    let r = e.run_pure(|| 0, |i| (i.st.modelview.top().0.map(f32::to_bits), i.st.color.map(f32::to_bits), i.epoch));
    let after = counts();
    (r.0, r.1, r.2, (after.0 - before.0, after.1 - before.1))
}

#[test]
fn batched_ops_leave_what_queued_ops_leave() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    for seed in 0..40u64 {
        let regions: Vec<Vec<RegionOp>> = (0..6).map(|k| script(seed * 7 + k, 5 + (seed as usize * 13 + k as usize * 29) % 90)).collect();
        let queued = run(&regions, false);
        let batched = run(&regions, true);
        assert_eq!((queued.0, queued.1, queued.2), (batched.0, batched.1, batched.2), "seed {seed}");
        assert_eq!(queued.3, (0, 0), "nothing batched with the switch off");
        // every op travelled in a batch, but the regions inside the first: the pairs that only the worker's depth counts
        let ops: usize = regions
            .iter()
            .map(|r| {
                let mut depth = 0;
                r.iter()
                    .filter(|op| match op {
                        RegionOp::Begin => {
                            depth += 1;
                            depth == 1
                        }
                        RegionOp::End => {
                            depth -= 1;
                            depth == 0
                        }
                        _ => true,
                    })
                    .count()
            })
            .sum();
        assert_eq!(batched.3 .0 as usize, ops, "every op but the inner regions' travelled in a batch (seed {seed})");
        // one batch per region (a command follows each), and one more where the tag changes inside it (the regions 4, 9, ... from their ninth op on)
        let changes = regions.iter().enumerate().filter(|(k, r)| k % 5 == 4 && r.len() > 8).count();
        assert_eq!(batched.3 .1 as usize, regions.len() + changes, "seed {seed}");
    }
    set_enabled(false);
}

#[test]
fn the_ops_waiting_run_before_a_sync_point_reads_the_matrix() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_enabled(true);
    let e = Emu::detached_with(true);
    for op in [RegionOp::Begin, RegionOp::Translate(1.0, 2.0, 3.0), RegionOp::Rotate(30.0, 0.0, 1.0, 0.0), RegionOp::End] {
        e.region(op, 0);
    }
    assert!(pending(&e));
    let mv = e.run_pure(|| 0, |i| *i.st.modelview.top());
    assert!(!pending(&e));
    let mut m = PartMatrices::new();
    m.enter(Mat4::IDENTITY);
    m.translate(1.0, 2.0, 3.0);
    m.rotate(30.0, 0.0, 1.0, 0.0);
    let want = m.leave().expect("changed");
    assert_eq!(mv.0.map(f32::to_bits), want.0.map(f32::to_bits));
    set_enabled(false);
}

#[test]
fn a_region_keeps_the_mode_it_began_with() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Emu::detached_with(true);
    // begun with the switch off: the ops after it are queued even when the switch goes on inside the region
    set_enabled(false);
    e.region(RegionOp::Begin, 0);
    set_enabled(true);
    e.region(RegionOp::Translate(1.0, 0.0, 0.0), 0);
    assert!(!pending(&e));
    e.region(RegionOp::End, 0);
    assert!(!pending(&e));
    // begun with it on: the ops after it are batched even when it goes off inside
    e.region(RegionOp::Begin, 0);
    set_enabled(false);
    e.region(RegionOp::Translate(1.0, 0.0, 0.0), 0);
    assert!(pending(&e));
    e.region(RegionOp::End, 0);
    e.finish();
    assert!(!pending(&e));
    // a draw outside any region is queued (after what waits)
    set_enabled(true);
    e.region(RegionOp::Begin, 0);
    e.region(RegionOp::End, 0);
    assert!(pending(&e));
    e.region(RegionOp::Draw(0), 0);
    assert!(!pending(&e));
    set_enabled(false);
}

#[test]
fn a_long_walk_goes_in_several_batches() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_enabled(true);
    let before = counts();
    let e = Emu::detached_with(true);
    e.region(RegionOp::Begin, 0);
    for k in 0..2000 {
        e.region(RegionOp::Rotate(k as f32, 0.0, 1.0, 0.0), 0);
    }
    e.region(RegionOp::End, 0);
    let mv = e.run_pure(|| 0, |i| *i.st.modelview.top());
    let after = counts();
    assert_eq!(after.0 - before.0, 2002);
    assert!(after.1 - before.1 >= 3, "{:?}", (after.0 - before.0, after.1 - before.1));
    let mut m = PartMatrices::new();
    m.enter(Mat4::IDENTITY);
    for k in 0..2000 {
        m.rotate(k as f32, 0.0, 1.0, 0.0);
    }
    assert_eq!(mv.0.map(f32::to_bits), m.leave().expect("changed").0.map(f32::to_bits));
    set_enabled(false);
}
