//! `MC_MESH_ORDER_LOG=<file>`: the order in which render chunks are compiled (PERF.md section 15). One line per event,
//! `<ms since the first event> <kind> ...`:
//! - `a x z`: a chunk column's first section became dirty (the chunk arrived),
//! - `c x z`: the camera's chunk column changed,
//! - `f ms`: a frame ended; its wall time,
//! - `h x sy z`: the fill gate took a never-compiled section into its holding area,
//! - `q dirty held`: the queue at the end of a frame's release,
//! - `m x sy z vis`: a section was picked by `compileChunks` (`vis`: 1 when the culling flag was set).
//!
//! Off unless the variable is set. Nothing here changes what is drawn.

use std::io::Write;
use std::sync::{Mutex, OnceLock};

struct Sink {
    out: std::io::BufWriter<std::fs::File>,
    t0: std::time::Instant,
    cam: Option<(i32, i32)>,
    last_frame: Option<std::time::Instant>,
}

fn sink() -> &'static Option<Mutex<Sink>> {
    static S: OnceLock<Option<Mutex<Sink>>> = OnceLock::new();
    S.get_or_init(|| {
        let path = std::env::var_os("MC_MESH_ORDER_LOG")?;
        let f = std::fs::File::create(path).ok()?;
        Some(Mutex::new(Sink { out: std::io::BufWriter::new(f), t0: std::time::Instant::now(), cam: None, last_frame: None }))
    })
}

fn line(text: String) {
    if let Some(s) = sink() {
        let mut s = s.lock().unwrap();
        let t = s.t0.elapsed().as_secs_f64() * 1000.0;
        let _ = writeln!(s.out, "{t:.1} {text}");
        let _ = s.out.flush();
    }
}

/// A column's first dirty section.
pub fn arrived(x: i32, z: i32) {
    if sink().is_some() {
        line(format!("a {x} {z}"));
    }
}

/// The camera's position (logged when its chunk column changes).
pub fn camera(pos: (f64, f64, f64)) {
    if let Some(s) = sink() {
        let c = ((pos.0.floor() as i32) >> 4, (pos.2.floor() as i32) >> 4);
        let changed = {
            let mut s = s.lock().unwrap();
            let ch = s.cam != Some(c);
            s.cam = Some(c);
            ch
        };
        if changed {
            line(format!("c {} {}", c.0, c.1));
        }
    }
}

/// Sections picked by one `compileChunks` call, with their culling flags.
pub fn picked(keys: &[(i32, i32, i32)], vis: impl Fn((i32, i32, i32)) -> bool) {
    if sink().is_some() {
        for &k in keys {
            line(format!("m {} {} {} {}", k.0, k.1, k.2, vis(k) as u8));
        }
    }
}

/// A frame ended (its wall time since the previous one).
pub fn frame() {
    if let Some(s) = sink() {
        let dt = {
            let mut s = s.lock().unwrap();
            let now = std::time::Instant::now();
            s.last_frame.replace(now).map(|t| now.duration_since(t).as_secs_f64() * 1000.0)
        };
        if let Some(dt) = dt {
            line(format!("f {dt:.2}"));
        }
    }
}

/// The fill gate holds a section.
pub fn held(k: (i32, i32, i32)) {
    if sink().is_some() {
        line(format!("h {} {} {}", k.0, k.1, k.2));
    }
}

/// The queue's size once per frame: the dirty sections and the held ones.
pub fn queue(dirty: usize, held: usize) {
    if sink().is_some() {
        line(format!("q {dirty} {held}"));
    }
}
