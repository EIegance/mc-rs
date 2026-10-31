//! HZ-1: the switches and counters of the revision check that decides whether a mesh made ahead still equals the world (`mesh_ahead.rs`,
//! `client_light.rs`). A column whose revision (`mc_core::chunk::Chunk::rev`, `client_light::LightChunk::rev`) is the one its copy was made at
//! is equal to the copy without a look at its data; only a column whose revision moved is compared.
#![cfg_attr(not(feature = "perf-layer"), allow(dead_code))]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Also compare the columns whose revision says "equal" (`MC_MESH_REV_CHECK=1`; the tests call `MeshInput::matches_with`): a write that skipped the
/// bump is then a refused mesh and a counted violation, never a stale mesh.
static CROSS_CHECK: AtomicBool = AtomicBool::new(false);
/// The shortcut itself (`MC_MESH_REV=0` turns it off for A/B runs: every column is then compared, as before HZ-1).
static USE_REV: AtomicBool = AtomicBool::new(true);
/// Columns (block and light) accepted by their revision, and compared because the revision moved.
static REV_SAME: AtomicU64 = AtomicU64::new(0);
static REV_MOVED: AtomicU64 = AtomicU64::new(0);
/// Columns whose revision was equal and whose data was not (a bug: a write without a bump).
static REV_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn cross_check() -> bool {
    CROSS_CHECK.load(Ordering::Relaxed)
}

pub(crate) fn set_cross_check(on: bool) {
    CROSS_CHECK.store(on, Ordering::Relaxed);
}

/// Whether a column of equal revision may be taken as equal without a look at its data.
pub(crate) fn use_rev() -> bool {
    USE_REV.load(Ordering::Relaxed)
}

pub(crate) fn set_use_rev(on: bool) {
    USE_REV.store(on, Ordering::Relaxed);
}

/// A column was taken by its revision (`true`) or compared because the revision moved (`false`).
pub(crate) fn count_rev(same: bool) {
    (if same { &REV_SAME } else { &REV_MOVED }).fetch_add(1, Ordering::Relaxed);
}

/// A column of equal revision was compared with the data too: they must agree.
pub(crate) fn rev_agrees(same: bool, what: &str) {
    if same {
        REV_SAME.fetch_add(1, Ordering::Relaxed);
    } else {
        REV_VIOLATIONS.fetch_add(1, Ordering::Relaxed);
        #[cfg(test)]
        panic!("HZ-1: a {what} column changed without a new revision");
        #[cfg(not(test))]
        eprintln!("HZ-1: a {what} column changed without a new revision");
    }
}

/// (columns taken by revision, columns compared, violations) so far.
pub fn rev_counts() -> (u64, u64, u64) {
    (REV_SAME.load(Ordering::Relaxed), REV_MOVED.load(Ordering::Relaxed), REV_VIOLATIONS.load(Ordering::Relaxed))
}
