//! `MC_ALLOC_COUNT=1` (slice VK-A, not vanilla): a counting global allocator for the allocation audit of the client's hot paths. It
//! exists only in a build with the cargo feature `alloc-count` (`cargo build --release -p client --features alloc-count`); the
//! default build has no allocator wrapper and these functions are empty.
//!
//! With the feature compiled in and `MC_ALLOC_COUNT=1` set, every allocation, free and reallocation is counted on the main thread
//! (the render loop) and, as a total, on all threads (the integrated server, the mesh workers, the sound thread). [`frame`] closes
//! one frame's row (called by `frame_log::end_frame`), [`finish`] prints the report at exit (called by `frame_log::finish`): per
//! frame allocations / frees / bytes / reallocations (mean, median, p90, max) and the top call sites. The call sites come from
//! backtrace sampling: every `MC_ALLOC_SAMPLE`-th main-thread allocation (default 61) after the warm-up captures a backtrace that
//! is symbolized at the report only; when the sample list is full it thins itself to every other sample and doubles the stride, so
//! the sample stays uniform. A site's estimated count is its samples times the stride.
//!
//! Variables: `MC_ALLOC_COUNT` (1 = on), `MC_ALLOC_WARM` (frames ignored at the start, default 20: world load), `MC_ALLOC_EVERY`
//! (print the window's table every N frames, default only at exit), `MC_ALLOC_SAMPLE` (stride, default 61; 0 = no call sites),
//! `MC_ALLOC_TOP` (sites printed, default 25), `MC_ALLOC_OTHER=1` (also sample the other threads: the integrated server, the mesh
//! workers; their sites are printed apart with the thread's name), `MC_ALLOC_BT=from:to` (with `MC_BENCH_SPEC`: only the frames whose path tick is in
//! `from..to` count, instead of the frame warm-up: one phase of the bench). Nothing here changes what is drawn or any game state.

/// The percentile `f` (0..1) of an ascending-sorted slice (the element at index `(len - 1) * f`), 0 for an empty one.
#[cfg_attr(not(feature = "alloc-count"), allow(dead_code))]
fn percentile(sorted: &[u64], f: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[((sorted.len() - 1) as f64 * f) as usize]
}

/// `from:to` (bench path ticks).
#[cfg_attr(not(feature = "alloc-count"), allow(dead_code))]
fn parse_window(v: &str) -> Option<(u64, u64)> {
    let (a, b) = v.split_once(':')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// `tick` is in `from..to`.
#[cfg_attr(not(feature = "alloc-count"), allow(dead_code))]
fn window_has(w: (u64, u64), tick: u64) -> bool {
    tick >= w.0 && tick < w.1
}

/// A backtrace's text (`{}` of `std::backtrace::Backtrace`: `  N: name` lines, each possibly followed by `at file:line`) as
/// `(name, location)` pairs, the `::h<16 hex>` hash of a symbol dropped.
#[cfg_attr(not(feature = "alloc-count"), allow(dead_code))]
fn parse_frames(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some((n, rest)) = t.split_once(": ") {
            if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                out.push((strip_generics(strip_hash(rest.trim())), String::new()));
                continue;
            }
        }
        if let Some(loc) = t.strip_prefix("at ") {
            if let Some(last) = out.last_mut() {
                if last.1.is_empty() {
                    last.1 = short_path(loc.trim());
                }
            }
        }
    }
    out
}

/// A symbol without its generic arguments (`span<tuple$<>,closure_env$2>` as `span`); a `<T as Trait>::f` symbol stays as it is.
#[cfg_attr(not(feature = "alloc-count"), allow(dead_code))]
fn strip_generics(name: &str) -> String {
    if name.starts_with('<') {
        return name.to_string();
    }
    let mut depth = 0usize;
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

#[cfg_attr(not(feature = "alloc-count"), allow(dead_code))]
fn strip_hash(name: &str) -> &str {
    match name.rfind("::h") {
        Some(i) if name.len() - i == 19 && name[i + 3..].bytes().all(|b| b.is_ascii_hexdigit()) => &name[..i],
        _ => name,
    }
}

/// `...\crates\client\src\game.rs:12:5` as `client/src/game.rs:12` (the column dropped).
#[cfg_attr(not(feature = "alloc-count"), allow(dead_code))]
fn short_path(loc: &str) -> String {
    let l = loc.replace('\\', "/");
    let l = match l.find("crates/") {
        Some(i) => l[i + 7..].to_string(),
        None => l,
    };
    // drop `:col`
    let mut parts = l.rsplitn(3, ':');
    let a = parts.next().unwrap_or("");
    let b = parts.next();
    let c = parts.next();
    match (b, c) {
        (Some(line), Some(file)) if a.bytes().all(|x| x.is_ascii_digit()) && line.bytes().all(|x| x.is_ascii_digit()) => format!("{file}:{line}"),
        _ => l,
    }
}

/// Frames that belong to the allocator machinery or to the standard library: a call site is the first frame that is none of them.
#[cfg_attr(not(feature = "alloc-count"), allow(dead_code))]
fn is_noise(name: &str, loc: &str) -> bool {
    const PREFIXES: [&str; 15] = [
        "std::", "alloc::", "core::", "<alloc::", "<core::", "<std::", "__rust", "rust_", "_RNv", "mc_client::alloc_count", "mc_client::_::",
        "mc_client::frame_log::", "backtrace::", "BaseThreadInitThunk", "<unknown>",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p)) || loc.contains("/rustc/") || name.starts_with("RtlUserThreadStart") || name == "main"
}

/// A sample's call site (the first frame outside the standard library with its `file:line`) and its path (the first three such frames).
#[cfg_attr(not(feature = "alloc-count"), allow(dead_code))]
fn site_and_path(frames: &[(String, String)]) -> (String, String) {
    let mut keep = frames.iter().filter(|(n, l)| !is_noise(n, l));
    let first = keep.next();
    let site = match first {
        Some((n, l)) if l.is_empty() => n.clone(),
        Some((n, l)) => format!("{n} ({l})"),
        None => "(no frame outside std)".to_string(),
    };
    let mut path = site.clone();
    for (n, _) in keep.take(2) {
        path.push_str(" <- ");
        path.push_str(n);
    }
    (site, path)
}

#[cfg(feature = "alloc-count")]
pub use imp::{finish, frame, init, untracked, CountingAlloc};
#[cfg(all(feature = "alloc-count", test))]
pub use imp::set_enabled;

/// While alive, this thread's allocations are not counted (the frame log's own bookkeeping is not the game's).
#[cfg(not(feature = "alloc-count"))]
pub struct Untracked;
#[cfg(not(feature = "alloc-count"))]
pub fn untracked() -> Untracked {
    Untracked
}
#[cfg(not(feature = "alloc-count"))]
pub fn init() {}
#[cfg(not(feature = "alloc-count"))]
pub fn frame() {}
#[cfg(not(feature = "alloc-count"))]
pub fn finish() {}

#[cfg(feature = "alloc-count")]
mod imp {
    use super::{parse_frames, parse_window, percentile, site_and_path, window_has};
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::backtrace::Backtrace;
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
    use std::sync::Mutex;

    /// The global allocator of a build with the `alloc-count` feature: counts when [`init`] found `MC_ALLOC_COUNT=1`.
    pub struct CountingAlloc;

    static ON: AtomicBool = AtomicBool::new(false);
    /// Frames are past the warm-up: backtraces are sampled.
    static SAMPLING: AtomicBool = AtomicBool::new(false);
    static ALL_ALLOCS: AtomicU64 = AtomicU64::new(0);
    static ALL_FREES: AtomicU64 = AtomicU64::new(0);
    static ALL_BYTES: AtomicU64 = AtomicU64::new(0);

    thread_local! {
        static MAIN: Cell<bool> = const { Cell::new(false) };
        /// This thread is inside the counter's own bookkeeping (a backtrace capture, a report): its allocations are not counted.
        static BUSY: Cell<bool> = const { Cell::new(false) };
        static ALLOCS: Cell<u64> = const { Cell::new(0) };
        static FREES: Cell<u64> = const { Cell::new(0) };
        static BYTES: Cell<u64> = const { Cell::new(0) };
        static REALLOCS: Cell<u64> = const { Cell::new(0) };
        static TICK: Cell<u64> = const { Cell::new(0) };
    }

    struct Sample {
        bt: Backtrace,
        bytes: usize,
        realloc: bool,
        /// The thread's name (the other threads' samples).
        thread: Option<String>,
    }

    const SAMPLE_CAP: usize = 3000;

    /// A list of sampled backtraces with its stride (every `stride`-th allocation is sampled).
    struct Sampler {
        samples: Mutex<Vec<Sample>>,
        stride: AtomicU64,
    }

    impl Sampler {
        const fn new() -> Self {
            Sampler { samples: Mutex::new(Vec::new()), stride: AtomicU64::new(61) }
        }

        /// Takes the sample for allocation number `n` (counted by the caller) when it is due. The calling thread is `BUSY` already or is
        /// made so here.
        fn maybe(&self, n: u64, size: usize, realloc: bool, other: bool) {
            let stride = self.stride.load(Relaxed);
            if stride == 0 || !n.is_multiple_of(stride) {
                return;
            }
            let _untracked = untracked();
            let bt = Backtrace::force_capture();
            let thread = other.then(|| std::thread::current().name().unwrap_or("(unnamed)").to_string());
            let mut s = self.samples.lock().unwrap_or_else(|e| e.into_inner());
            s.push(Sample { bt, bytes: size, realloc, thread });
            if s.len() >= SAMPLE_CAP {
                // thin out: every other sample stays and the stride doubles, so the sample stays uniform
                let mut i = 0;
                s.retain(|_| {
                    i += 1;
                    i % 2 == 0
                });
                self.stride.store(stride * 2, Relaxed);
            }
        }
    }

    /// The render thread's samples and the other threads' (`MC_ALLOC_OTHER=1`).
    static MAIN_SAMPLES: Sampler = Sampler::new();
    static OTHER_SAMPLES: Sampler = Sampler::new();
    /// The other threads' allocation counter (all threads together) and whether they are sampled.
    static OTHER_TICK: AtomicU64 = AtomicU64::new(0);
    static OTHER_ON: AtomicBool = AtomicBool::new(false);

    /// One frame's row: main-thread allocations, frees, bytes, reallocations, and all threads' allocations.
    type Row = [u64; 5];
    const COLS: [&str; 5] = ["allocs (main)", "frees (main)", "bytes (main)", "reallocs (main)", "allocs (all threads)"];

    struct State {
        warm: u64,
        every: u64,
        top: usize,
        frame_no: u64,
        /// `MC_ALLOC_BT=from:to`: only the frames whose bench path tick is in `from..to` count (the bench's phases).
        window: Option<(u64, u64)>,
        /// The bench tick of the frame in progress.
        cur_bt: u64,
        last: Row,
        rows: Vec<Row>,
        printed: usize,
    }

    static STATE: Mutex<Option<State>> = Mutex::new(None);

    #[inline]
    fn note_alloc(size: usize, realloc: bool) {
        if !ON.load(Relaxed) || BUSY.with(Cell::get) {
            return;
        }
        ALL_ALLOCS.fetch_add(1, Relaxed);
        ALL_BYTES.fetch_add(size as u64, Relaxed);
        if !MAIN.with(Cell::get) {
            if OTHER_ON.load(Relaxed) && SAMPLING.load(Relaxed) {
                OTHER_SAMPLES.maybe(OTHER_TICK.fetch_add(1, Relaxed) + 1, size, realloc, true);
            }
            return;
        }
        ALLOCS.with(|c| c.set(c.get() + 1));
        BYTES.with(|c| c.set(c.get() + size as u64));
        if realloc {
            REALLOCS.with(|c| c.set(c.get() + 1));
        }
        if SAMPLING.load(Relaxed) {
            let n = TICK.with(|c| {
                c.set(c.get() + 1);
                c.get()
            });
            MAIN_SAMPLES.maybe(n, size, realloc, false);
        }
    }

    #[inline]
    fn note_free() {
        if !ON.load(Relaxed) || BUSY.with(Cell::get) {
            return;
        }
        ALL_FREES.fetch_add(1, Relaxed);
        if MAIN.with(Cell::get) {
            FREES.with(|c| c.set(c.get() + 1));
        }
    }

    unsafe impl GlobalAlloc for CountingAlloc {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            note_alloc(l.size(), false);
            unsafe { System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            note_free();
            unsafe { System.dealloc(p, l) }
        }
        unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
            note_alloc(l.size(), false);
            unsafe { System.alloc_zeroed(l) }
        }
        unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
            note_alloc(new, true);
            unsafe { System.realloc(p, l, new) }
        }
    }

    fn env_u64(name: &str, d: u64) -> u64 {
        std::env::var(name).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(d)
    }

    /// While alive, the calling thread's allocations are not counted (nesting restores the earlier state).
    pub struct Untracked(bool);

    impl Drop for Untracked {
        fn drop(&mut self) {
            BUSY.with(|b| b.set(self.0));
        }
    }

    pub fn untracked() -> Untracked {
        Untracked(BUSY.with(|b| b.replace(true)))
    }

    /// Marks the calling thread as the render thread (the tests; `init` does it for the real main thread).
    #[cfg(test)]
    pub fn mark_main_for_test() {
        MAIN.with(|m| m.set(true));
    }

    /// The calling thread's counters: allocations, frees, bytes, reallocations.
    #[cfg(test)]
    pub fn main_counts_for_test() -> (u64, u64, u64, u64) {
        (ALLOCS.with(Cell::get), FREES.with(Cell::get), BYTES.with(Cell::get), REALLOCS.with(Cell::get))
    }

    /// Turns the counting on or off (the tests; `init` reads `MC_ALLOC_COUNT`).
    #[cfg(test)]
    pub fn set_enabled(on: bool) {
        ON.store(on, Relaxed);
    }

    /// Called once on the main thread (`frame_log::init`): marks it as the render thread and reads the variables.
    pub fn init() {
        if !std::env::var_os("MC_ALLOC_COUNT").is_some_and(|v| v != "0") {
            return;
        }
        MAIN.with(|m| m.set(true));
        MAIN_SAMPLES.stride.store(env_u64("MC_ALLOC_SAMPLE", 61), Relaxed);
        OTHER_SAMPLES.stride.store(env_u64("MC_ALLOC_SAMPLE", 61), Relaxed);
        OTHER_ON.store(env_u64("MC_ALLOC_OTHER", 0) != 0, Relaxed);
        let warm = env_u64("MC_ALLOC_WARM", 20);
        let untracked_guard = untracked();
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(State {
            warm,
            every: env_u64("MC_ALLOC_EVERY", 0),
            top: env_u64("MC_ALLOC_TOP", 25) as usize,
            frame_no: 0,
            window: std::env::var("MC_ALLOC_BT").ok().and_then(|v| parse_window(&v)),
            cur_bt: 0,
            last: [0; 5],
            rows: Vec::new(),
            printed: 0,
        });
        drop(untracked_guard);
        SAMPLING.store(warm == 0 && std::env::var_os("MC_ALLOC_BT").is_none(), Relaxed);
        ON.store(true, Relaxed);
        eprintln!("[alloc-count] on: warm-up {warm} frames, call-site sample every {} allocations", MAIN_SAMPLES.stride.load(Relaxed));
    }

    fn totals() -> Row {
        [
            ALLOCS.with(Cell::get),
            FREES.with(Cell::get),
            BYTES.with(Cell::get),
            REALLOCS.with(Cell::get),
            ALL_ALLOCS.load(Relaxed),
        ]
    }

    /// Closes the frame's row (main thread; `frame_log::end_frame`).
    pub fn frame() {
        if !ON.load(Relaxed) || !MAIN.with(Cell::get) {
            return;
        }
        let _untracked = untracked();
        let now = totals();
        let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.as_mut() {
            st.frame_no += 1;
            // the frame just ended is measured when it was inside the window; sampling runs in the next frame when it is
            if st.window.is_some_and(|w| window_has(w, st.cur_bt)) || (st.window.is_none() && st.frame_no > st.warm.max(1)) {
                let mut row = [0u64; 5];
                for (i, r) in row.iter_mut().enumerate() {
                    *r = now[i] - st.last[i];
                }
                st.rows.push(row);
                if st.every > 0 && (st.rows.len() as u64).is_multiple_of(st.every) {
                    let text = table(&st.rows[st.printed..]);
                    st.printed = st.rows.len();
                    eprintln!("[alloc-count] frames {}..{}\n{text}", st.frame_no - st.every + 1, st.frame_no);
                }
            }
            st.cur_bt = crate::bench::tick_index();
            SAMPLING.store(st.window.map_or(st.frame_no >= st.warm, |w| window_has(w, st.cur_bt)), Relaxed);
            st.last = now;
        }
    }

    /// The per-frame table: total, mean, median, p90 and max of each column over `rows`.
    fn table(rows: &[Row]) -> String {
        let mut s = format!("{:<24} {:>12} {:>10} {:>10} {:>10} {:>10}\n", "per frame", "total", "mean", "median", "p90", "max");
        for (i, name) in COLS.iter().enumerate() {
            let mut v: Vec<u64> = rows.iter().map(|r| r[i]).collect();
            v.sort_unstable();
            let total: u64 = v.iter().sum();
            let mean = if v.is_empty() { 0.0 } else { total as f64 / v.len() as f64 };
            s.push_str(&format!(
                "{:<24} {:>12} {:>10.1} {:>10} {:>10} {:>10}\n",
                name,
                total,
                mean,
                percentile(&v, 0.5),
                percentile(&v, 0.9),
                v.last().copied().unwrap_or(0)
            ));
        }
        s
    }

    /// The report at exit (`frame_log::finish`): the table over all measured frames, then the top call sites.
    pub fn finish() {
        if !ON.swap(false, Relaxed) {
            return;
        }
        let _untracked = untracked();
        let st = STATE.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(st) = st else { return };
        let frees = ALL_FREES.load(Relaxed);
        eprintln!(
            "[alloc-count] {} measured frames (after {} warm-up); whole run, all threads: {} allocations, {} frees, {} MB",
            st.rows.len(),
            st.warm,
            ALL_ALLOCS.load(Relaxed),
            frees,
            ALL_BYTES.load(Relaxed) >> 20
        );
        eprint!("{}", table(&st.rows));
        let frames = st.rows.len();
        report_sites("the main thread", &MAIN_SAMPLES, frames, st.top);
        if OTHER_ON.load(Relaxed) {
            report_sites("the other threads", &OTHER_SAMPLES, frames, st.top);
        }
    }

    /// The top call sites of a sampler's backtraces (symbolized here, once).
    fn report_sites(what: &str, sampler: &Sampler, frames: usize, top: usize) {
        let samples = std::mem::take(&mut *sampler.samples.lock().unwrap_or_else(|e| e.into_inner()));
        let stride = sampler.stride.load(Relaxed);
        if samples.is_empty() {
            return;
        }
        // (samples, bytes, reallocs, path)
        let mut by_site: HashMap<String, (u64, u64, u64, String)> = HashMap::new();
        let dump = env_u64("MC_ALLOC_DUMP", 0) as usize;
        for (k, s) in samples.iter().enumerate() {
            let text = format!("{}", s.bt);
            if k < dump {
                eprintln!("[alloc-count] raw sample {k} ({} B):\n{text}", s.bytes);
            }
            let (site, path) = site_and_path(&parse_frames(&text));
            let (site, path) = match &s.thread {
                Some(t) => (format!("[{t}] {site}"), format!("[{t}] {path}")),
                None => (site, path),
            };
            let e = by_site.entry(site).or_insert((0, 0, 0, path));
            e.0 += 1;
            e.1 += s.bytes as u64;
            e.2 += s.realloc as u64;
        }
        let mut sites: Vec<_> = by_site.into_iter().collect();
        sites.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(&b.0)));
        let frames = frames.max(1) as f64;
        eprintln!(
            "[alloc-count] top call sites of {what} ({} samples, one per {stride} allocations; est/frame = samples * stride / frames):",
            samples.len()
        );
        eprintln!("{:>9} {:>8} {:>8} {:>6}  site <- callers", "est/frame", "samples", "avg B", "realloc");
        for (site, (n, bytes, re, path)) in sites.iter().take(top) {
            let callers = path.strip_prefix(site.as_str()).unwrap_or("");
            eprintln!("{:>9.1} {:>8} {:>8} {:>5}%  {site}{callers}", *n as f64 * stride as f64 / frames, n, bytes / n, re * 100 / n);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_sampler_takes_every_stride_th_allocation_and_thins_itself_at_the_cap() {
            let s = Sampler::new();
            s.stride.store(2, Relaxed);
            for n in 1..=3 {
                s.maybe(n, 8, false, false);
            }
            assert_eq!(s.samples.lock().unwrap().len(), 1, "only the second of three");
            let none = Sampler::new();
            none.stride.store(0, Relaxed);
            none.maybe(1, 8, false, false);
            assert_eq!(none.samples.lock().unwrap().len(), 0, "stride 0: no call sites");
            // at the cap the list keeps every second sample and the stride doubles
            let t = Sampler::new();
            t.stride.store(1, Relaxed);
            for n in 1..=SAMPLE_CAP as u64 {
                t.maybe(n, 8, n % 2 == 0, false);
            }
            assert_eq!(t.samples.lock().unwrap().len(), SAMPLE_CAP / 2);
            assert_eq!(t.stride.load(Relaxed), 2);
            assert!(t.samples.lock().unwrap().iter().all(|s| s.realloc), "the kept ones are the second, fourth, ...");
        }

        #[test]
        fn untracked_nests_and_restores_the_state() {
            let busy = || BUSY.with(Cell::get);
            assert!(!busy());
            {
                let _a = untracked();
                assert!(busy());
                {
                    let _b = untracked();
                    assert!(busy());
                }
                assert!(busy(), "the inner drop gives back the outer state");
            }
            assert!(!busy());
        }

        #[test]
        fn the_table_gives_the_statistics_of_each_column() {
            let empty = table(&[]);
            assert!(empty.lines().nth(1).unwrap().contains("         0 "), "{empty}");
            assert!(empty.lines().nth(1).unwrap().contains(" 0.0 "), "{empty}");
            let t = table(&[[1, 2, 3, 4, 5], [3, 4, 5, 6, 9]]);
            let first = t.lines().nth(1).unwrap();
            // total 4, mean 2.0, median (index 0) 1, p90 (index 0) 1, max 3
            let cols: Vec<&str> = first.split_whitespace().collect();
            assert_eq!(&cols[cols.len() - 5..], ["4", "2.0", "1", "1", "3"], "{t}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_half_open_and_must_parse() {
        assert_eq!(parse_window("10:20"), Some((10, 20)));
        assert_eq!(parse_window(" 0 : 5 "), Some((0, 5)));
        assert_eq!(parse_window("10"), None);
        assert_eq!(parse_window("a:5"), None);
        assert!(window_has((10, 20), 10));
        assert!(window_has((10, 20), 19));
        assert!(!window_has((10, 20), 20));
        assert!(!window_has((10, 20), 9));
    }

    #[test]
    fn percentile_picks_the_index_below() {
        assert_eq!(percentile(&[], 0.5), 0);
        assert_eq!(percentile(&[7], 0.9), 7);
        let v: Vec<u64> = (0..=10).collect();
        assert_eq!(percentile(&v, 0.5), 5);
        assert_eq!(percentile(&v, 0.9), 9);
        assert_eq!(percentile(&v, 1.0), 10);
        assert_eq!(percentile(&v, 0.0), 0);
        // (4 - 1) * 0.5 = 1.5 rounds down to index 1
        assert_eq!(percentile(&[1, 2, 3, 4], 0.5), 2);
    }

    #[test]
    fn hash_suffix_is_dropped_only_when_it_is_one() {
        assert_eq!(strip_hash("client::game::tick::h0123456789abcdef"), "client::game::tick");
        assert_eq!(strip_hash("client::game::tick::h0123456789abcdeg"), "client::game::tick::h0123456789abcdeg");
        assert_eq!(strip_hash("client::game::tick::h0123456789abcde"), "client::game::tick::h0123456789abcde");
        assert_eq!(strip_hash("h0123456789abcdef"), "h0123456789abcdef");
    }

    #[test]
    fn generic_arguments_are_dropped_unless_the_symbol_is_a_trait_impl() {
        assert_eq!(strip_generics("a::span<tuple$<>,b::closure_env$2<u8>>"), "a::span");
        assert_eq!(strip_generics("a::f<x<y>>::g<z>"), "a::f::g");
        assert_eq!(strip_generics("<alloc::vec::Vec<T> as X>::f"), "<alloc::vec::Vec<T> as X>::f");
        assert_eq!(strip_generics("plain"), "plain");
        assert_eq!(strip_generics("odd>"), "odd>", "a > outside any <> is kept");
    }

    #[test]
    fn paths_are_shortened_and_lose_the_column() {
        assert_eq!(short_path(r"U:\mc\crates\client\src\game.rs:12:5"), "client/src/game.rs:12");
        assert_eq!(short_path("/rustc/abc/library/alloc/src/vec/mod.rs:3:4"), "/rustc/abc/library/alloc/src/vec/mod.rs:3");
        assert_eq!(short_path("plain"), "plain");
    }

    const BT: &str = "   0: mc_client::alloc_count::imp::note_alloc\n             at .\\crates\\client\\src\\alloc_count.rs:10:1\n   1: <alloc::vec::Vec<T> as alloc::vec::spec_extend::SpecExtend>::spec_extend\n             at /rustc/abc/library/alloc/src/vec/mod.rs:5:5\n   2: client::particles::tick<tuple$<>,closure_env$2<u8>>::h0123456789abcdef\n             at .\\crates\\client\\src\\particles\\mod.rs:77:9\n   3: client::game::tick\n   4: client::app::frame\n   5: client::far::up\n   6: std::rt::lang_start\n";

    #[test]
    fn frames_parse_with_and_without_a_location() {
        let f = parse_frames(BT);
        assert_eq!(f.len(), 7);
        assert_eq!(f[0].0, "mc_client::alloc_count::imp::note_alloc");
        assert_eq!(f[2], ("client::particles::tick".to_string(), "client/src/particles/mod.rs:77".to_string()));
        assert_eq!(f[3], ("client::game::tick".to_string(), String::new()));
    }

    #[test]
    fn the_call_site_is_the_first_frame_outside_std_and_the_counter() {
        let (site, path) = site_and_path(&parse_frames(BT));
        assert_eq!(site, "client::particles::tick (client/src/particles/mod.rs:77)");
        // (the site and two callers)
        assert_eq!(path, "client::particles::tick (client/src/particles/mod.rs:77) <- client::game::tick <- client::app::frame");
        let (site, path) = site_and_path(&parse_frames("   0: std::rt::lang_start\n"));
        assert_eq!(site, "(no frame outside std)");
        assert_eq!(path, site);
    }

    /// The allocator counts what this thread allocates and frees once the thread is the main thread (feature build only).
    #[cfg(feature = "alloc-count")]
    #[test]
    fn counts_allocations_frees_and_reallocations_of_the_main_thread() {
        use super::imp::CountingAlloc;
        use super::set_enabled;
        use std::alloc::{GlobalAlloc, Layout};
        // calls the allocator type directly, so the test does not depend on it being the process allocator
        set_enabled(true);
        super::imp::mark_main_for_test();
        let a = CountingAlloc;
        let l = Layout::from_size_align(64, 8).unwrap();
        let before = super::imp::main_counts_for_test();
        unsafe {
            let p = a.alloc(l);
            let p = a.realloc(p, l, 128);
            a.dealloc(p, Layout::from_size_align(128, 8).unwrap());
            let q = a.alloc_zeroed(l);
            a.dealloc(q, l);
        }
        let after = super::imp::main_counts_for_test();
        // while `untracked` is alive nothing is counted
        {
            let _g = super::untracked();
            unsafe {
                let p = a.alloc(l);
                a.dealloc(p, l);
            }
        }
        let last = super::imp::main_counts_for_test();
        set_enabled(false);
        assert_eq!(after.0 - before.0, 3, "alloc + realloc + alloc_zeroed");
        assert_eq!(after.1 - before.1, 2, "two frees");
        assert_eq!(after.2 - before.2, 64 + 128 + 64, "bytes: the new size of each");
        assert_eq!(after.3 - before.3, 1, "one reallocation");
        assert_eq!(last, after, "untracked allocations and frees are not counted");
    }
}
