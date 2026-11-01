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

/// A block (`kind` 1) or light (`kind` 2) change of the world marked the sections round a position: `k <kind> <x> <y> <z>`.
pub fn changed(kind: u8, x: i32, y: i32, z: i32) {
    if sink().is_some() {
        line(format!("k {kind} {x} {y} {z}"));
    }
}

/// A settling section was released (`why`: 0 within 16 blocks, 1 waited the most, 2 the ring is complete, 3 quiet), after `waited` ms and
/// with `marks` marks merged: `r <why> <waited> <x> <sy> <z> <cause> <visible>`.
pub fn settled(why: u8, waited_ms: u128, key: (i32, i32, i32), cause: u8, visible: bool) {
    if sink().is_some() {
        line(format!("r {why} {waited_ms} {} {} {} {cause} {}", key.0, key.1, key.2, visible as u8));
    }
}

/// A chunk notice reached the queue: `N <cx> <cz>` (arrived), `U` (left), `B` (biomes).
pub fn notice(kind: char, cx: i32, cz: i32) {
    if sink().is_some() {
        line(format!("N {kind} {cx} {cz}"));
    }
}

/// Radius (chunks) of the `D` map.
pub const MAP_RADIUS: i32 = 12;

/// Whether the log is on.
pub fn enabled() -> bool {
    sink().is_some()
}

/// One frame's picture: the columns round the camera's chunk that hold a mesh, and the ones that are loaded, as hex bitmaps
/// (row-major, z from -R, x from -R; four cells a digit, first cell the high bit): `D <tick> <cx> <cz> <R> <meshed> <loaded> <drawn>` (drawn: some section of the column flagged visible).
pub fn map(tick: i32, cam: (f64, f64, f64), meshed: impl Fn(i32, i32) -> bool, loaded: impl Fn(i32, i32) -> bool, drawn: impl Fn(i32, i32) -> bool) {
    if sink().is_none() {
        return;
    }
    let (cx, cz) = ((cam.0.floor() as i32) >> 4, (cam.2.floor() as i32) >> 4);
    let r = MAP_RADIUS;
    let hex = |f: &dyn Fn(i32, i32) -> bool| -> String {
        let mut out = String::new();
        let mut acc = 0u32;
        let mut n = 0;
        for z in cz - r..=cz + r {
            for x in cx - r..=cx + r {
                acc = acc << 1 | f(x, z) as u32;
                n += 1;
                if n == 4 {
                    out.push(char::from_digit(acc, 16).unwrap());
                    acc = 0;
                    n = 0;
                }
            }
        }
        if n > 0 {
            out.push(char::from_digit(acc << (4 - n), 16).unwrap());
        }
        out
    };
    line(format!("D {tick} {cx} {cz} {r} {} {} {}", hex(&meshed), hex(&loaded), hex(&drawn)));
}

/// A loaded, visible column without a mesh (every 100th tick): `X <x> <z> <dirty> <held> <compiled> <empty> <in window>` (section bit masks, hex).
pub fn hole(x: i32, z: i32, f: [u64; 4], in_window: bool) {
    if sink().is_some() {
        line(format!("X {x} {z} {:04x} {:04x} {:04x} {:04x} {}", f[0], f[1], f[2], f[3], in_window as u8));
    }
}
