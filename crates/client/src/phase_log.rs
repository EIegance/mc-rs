//! `MC_PHASE_LOG=<file>`: one row per drawn frame (wall-clock milliseconds since the first row, frame, the screen, the world and the
//! mesh queue), for the side-by-side timing of a dimension change against the original client (P7-1, `tools/scripts/measure_p7_portal.py`).
//! Off unless the variable is set; nothing here changes what is drawn.
//!
//! Row: `t_ms frame screen dim chunks dirty compiled total portal started age x y z`.

use std::cell::RefCell;
use std::io::Write;

thread_local! {
    static LOG: RefCell<Option<(std::io::BufWriter<std::fs::File>, std::time::Instant)>> = const { RefCell::new(None) };
}

/// Whether the variable is set (looked up once).
pub fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_PHASE_LOG").is_some())
}

/// Appends one row (the log opens at the first one; the clock starts there). Every row is flushed: the run ends by killing the process.
pub fn row(frame: u64, screen: &str, state: &str) {
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        if l.is_none() {
            let Some(path) = std::env::var_os("MC_PHASE_LOG") else { return };
            let Ok(f) = std::fs::File::create(path) else { return };
            *l = Some((std::io::BufWriter::new(f), std::time::Instant::now()));
        }
        let (w, t0) = l.as_mut().expect("the log");
        let _ = writeln!(w, "{:.1} {frame} {screen} {state}", t0.elapsed().as_secs_f64() * 1000.0);
        let _ = w.flush();
    });
}
