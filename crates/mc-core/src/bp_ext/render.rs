//! The backports the mesher and the client's crafting prediction read where no [`World`](crate::world::World) is at hand (BP-2): a process-wide set,
//! like the mushroom subtype switch. A client sets it from the `MCRS|Ext` v2 announcement of its server (the integrated one too) and clears it when it joins a server
//! over the network; the server side never touches it. A world's own `backports` stays what its game logic
//! reads; this only mirrors it for the pane post model, the floor button shapes and the re-dye recipe the client predicts.

use mc_backports::{Backports, Feature};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

static BITS: AtomicU64 = AtomicU64::new(0);
/// Counts the changes of [`set`]: the client meshes its sections again when it differs from what it last saw (a server's announcement comes after
/// the first chunks of a join; the sections meshed before it were drawn with the switches of no server).
static GENERATION: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// The world has floor / ceiling buttons ([`mc_backports::mounts_used`]): they stay flat plates with `bp_floor_buttons` off.
static MOUNTS_USED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    /// A test's own [`mounts_used`] for its thread.
    static SCOPED_MOUNTS: Cell<Option<bool>> = const { Cell::new(None) };

    /// A test's own set for its thread (the tests of one process run in parallel and must not see each other's).
    static SCOPED: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Sets the process-wide set the mesher reads.
pub fn set(b: Backports) {
    if BITS.swap(b.bits(), Ordering::Relaxed) != b.bits() {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Sets whether the world has floor buttons (the server's announcement); a change makes the client mesh again.
pub fn set_mounts_used(used: bool) {
    if MOUNTS_USED.swap(used, Ordering::Relaxed) != used {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

/// Whether floor and ceiling buttons are drawn flat: `bp_floor_buttons` is on, or the world has had one placed (it keeps working with the switch off).
pub fn floor_buttons_kept() -> bool {
    is(Feature::FloorButtons) || SCOPED_MOUNTS.with(Cell::get).unwrap_or_else(|| MOUNTS_USED.load(Ordering::Relaxed))
}

/// Runs `f` with `used` as this thread's [`floor_buttons_kept`] mounts flag (tests).
pub fn scoped_mounts_used<R>(used: bool, f: impl FnOnce() -> R) -> R {
    let old = SCOPED_MOUNTS.with(|s| s.replace(Some(used)));
    let r = f();
    SCOPED_MOUNTS.with(|s| s.set(old));
    r
}

/// How many times [`set`] changed the process-wide set.
pub fn generation() -> u32 {
    GENERATION.load(Ordering::Relaxed)
}

/// The set in force for this thread: its scoped set, else the process-wide one.
pub fn current() -> Backports {
    Backports::from_bits(SCOPED.with(Cell::get).unwrap_or_else(|| BITS.load(Ordering::Relaxed)))
}

/// Whether the backport is in force (see [`current`]).
pub fn is(f: Feature) -> bool {
    current().is(f)
}

/// Runs `f` with `b` as this thread's set (tests of the model code; nothing else sees it).
pub fn scoped<R>(b: Backports, f: impl FnOnce() -> R) -> R {
    let old = SCOPED.with(|s| s.replace(Some(b.bits())));
    let r = f();
    SCOPED.with(|s| s.set(old));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scoped_set_wins_on_its_thread_only_and_nests() {
        scoped(Backports::none().with(Feature::PanePost, true), || {
            assert!(is(Feature::PanePost) && !is(Feature::FloorButtons));
            scoped(Backports::none(), || assert!(!is(Feature::PanePost)));
            assert!(is(Feature::PanePost));
            std::thread::spawn(|| assert!(SCOPED.with(Cell::get).is_none())).join().unwrap();
        });
        assert!(SCOPED.with(Cell::get).is_none());
    }
}
