//! Memory counters for the leak hunt (slice M1): `MC_MEMSTAT=1` prints, every 600 ticks of the client and of the integrated
//! server, the live heap bytes (the counting allocator, built in with the client's `memstat` feature) and the sizes of the
//! collections that could grow (`World::mem_counts`, the client's renderer / mesh queue). Not vanilla; nothing here changes a game.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

static LIVE: AtomicUsize = AtomicUsize::new(0);
/// The live bytes by the allocation's size class (`floor(log2(size))`): which kind of block a growth is made of (LOD-FLY-LEAK).
static BY_CLASS: [AtomicUsize; 48] = [const { AtomicUsize::new(0) }; 48];

#[inline]
fn class(size: usize) -> usize {
    (usize::BITS - 1 - size.max(1).leading_zeros()).min(47) as usize
}

#[inline]
fn add(size: usize) {
    LIVE.fetch_add(size, Ordering::Relaxed);
    BY_CLASS[class(size)].fetch_add(size, Ordering::Relaxed);
    if size >= BIG {
        big(size);
    }
}

/// An allocation this big prints where it came from (`MC_MEMSTAT` builds: the owner of a growing buffer).
const BIG: usize = 48 << 20;

thread_local! {
    static IN_BIG: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cold]
fn big(size: usize) {
    if IN_BIG.with(|f| f.replace(true)) {
        return;
    }
    let bt = std::backtrace::Backtrace::force_capture();
    eprintln!("[memstat] big allocation of {} MB on {:?}:
{bt}", size >> 20, std::thread::current().name());
    IN_BIG.with(|f| f.set(false));
}

#[inline]
fn sub(size: usize) {
    LIVE.fetch_sub(size, Ordering::Relaxed);
    BY_CLASS[class(size)].fetch_sub(size, Ordering::Relaxed);
}

/// A global allocator that counts the live bytes (`#[global_allocator]` in the client with the `memstat` feature).
pub struct CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            add(l.size());
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        sub(l.size());
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            add(l.size());
        }
        p
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, new) };
        if !q.is_null() {
            add(new);
            sub(l.size());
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
    // (the size classes holding 8 MB or more: `c12=40MB` = blocks of 4-8 KB)
    if live_bytes() > 0 {
        for (i, c) in BY_CLASS.iter().enumerate() {
            let b = c.load(Ordering::Relaxed);
            if b >= 8 << 20 {
                s.push_str(&format!(" c{i}={}MB", b >> 20));
            }
        }
    }
    for (k, v) in counts {
        s.push_str(&format!(" {k}={v}"));
    }
    eprintln!("{s}");
}
