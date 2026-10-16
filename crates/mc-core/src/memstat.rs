//! Memory counters for the leak hunt (slice M1): `MC_MEMSTAT=1` prints, every 600 ticks of the client and of the integrated
//! server, the live heap bytes (the counting allocator, built in with the client's `memstat` feature) and the sizes of the
//! collections that could grow (`World::mem_counts`, the client's renderer / mesh queue). Not vanilla; nothing here changes a game.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static LIVE: AtomicUsize = AtomicUsize::new(0);

/// A global allocator that counts the live bytes (`#[global_allocator]` in the client with the `memstat` feature).
pub struct CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            LIVE.fetch_add(l.size(), Ordering::Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        LIVE.fetch_sub(l.size(), Ordering::Relaxed);
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            LIVE.fetch_add(l.size(), Ordering::Relaxed);
        }
        p
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, new) };
        if !q.is_null() {
            LIVE.fetch_add(new, Ordering::Relaxed);
            LIVE.fetch_sub(l.size(), Ordering::Relaxed);
        }
        q
    }
}

/// The live heap bytes (0 when the counting allocator is not installed).
pub fn live_bytes() -> usize {
    LIVE.load(Ordering::Relaxed)
}

/// `MC_MEMSTAT` is set.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_MEMSTAT").is_some_and(|v| v != "0"))
}

/// Prints one line: the tag, the live heap, the counters.
pub fn report(tag: &str, counts: &[(&'static str, usize)]) {
    let mut s = format!("[memstat] {tag} heap={}MB", live_bytes() >> 20);
    for (k, v) in counts {
        s.push_str(&format!(" {k}={v}"));
    }
    eprintln!("{s}");
}
