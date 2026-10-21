//! The client flight recorder (not vanilla): an always-on, fixed-size, in-memory record of the last seconds of the client's life, saved
//! on a key (F3 + R, see [`key`]) or when the program panics, for the bugs nobody can reproduce on demand.
//!
//! What it keeps (each in a ring buffer of fixed-width text lines, filled without any allocation; the rings are allocated once at start):
//! - one line per client tick: the body's feet, motion, flags, angles, held item, input keys, the prediction / dig state, health;
//! - every packet in and out: id, size, and a short decoded summary (not for the big ones, e.g. chunk data);
//! - events: health changes with their source, hurt-shake triggers, the client's own block placements and digs, sounds, input events,
//!   port diagnostics and panics;
//! - the frame times (microseconds per frame);
//! - for the last ~2 seconds, every entity draw: id, type, position, yaw, the lightmap coordinates it was drawn with, the draw order in
//!   the frame and the GL state (lighting, normal rescale, texture, colour) at that moment.
//!
//! A capture writes `<game dir>/flight-recorder/flight-<date>.txt` and, from the key, a screenshot of the frame beside it
//! (`flight-<date>.png`). `MC_FLIGHT_RECORDER=0` turns it off (the hooks then cost one relaxed atomic load), `MC_FLIGHT_SECONDS` sets the
//! length (default 30, 5 to 120) and `MC_FLIGHT_KEY` the letter of the key combination (default `R`). The launcher's Extensions page sets them.

use std::fmt::{Arguments, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Instant;

/// LWJGL key code of the letter R (the default second key; F3 is the first).
pub const DEFAULT_KEY: i32 = 19;
/// The seconds of history the entity draws keep.
const ENTITY_SECONDS: u32 = 2;
/// Entity draws recorded per frame (the first ones in draw order), so a crowded scene cannot flood the ring.
const ENTITIES_PER_FRAME: u32 = 64;
/// Packets bigger than this get no decoded summary (chunk data, big inventories).
const SUMMARY_MAX_SIZE: usize = 400;

static ENABLED: AtomicBool = AtomicBool::new(false);
static KEY: AtomicI32 = AtomicI32::new(DEFAULT_KEY);
static CAPTURE: AtomicBool = AtomicBool::new(false);
static SECONDS: AtomicU32 = AtomicU32::new(30);
/// The health the last tick line saw (f32 bits), to name a change that no event explained.
static LAST_HEALTH: AtomicU32 = AtomicU32::new(0);
/// Draw order in the current frame (reset by [`frame_begin`]); read without the lock so a skipped entity costs nothing.
static ENTITY_ORDER: AtomicU32 = AtomicU32::new(0);

/// One recorded line: a time, the tick, a global sequence number (the merge order) and up to `W` bytes of text.
#[derive(Clone, Copy)]
struct Line<const W: usize> {
    seq: u64,
    ms: u32,
    tick: i32,
    len: u16,
    bytes: [u8; W],
}

impl<const W: usize> Line<W> {
    const EMPTY: Self = Self { seq: 0, ms: 0, tick: 0, len: 0, bytes: [0; W] };
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes[..self.len as usize]).into_owned()
    }
}

/// A `fmt::Write` into a fixed byte array: what does not fit is cut (at a byte; the reader repairs a cut character).
struct Fixed<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl std::fmt::Write for Fixed<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let room = self.bytes.len() - self.len;
        let n = s.len().min(room);
        self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

struct Ring<const W: usize> {
    lines: Vec<Line<W>>,
    head: usize,
    count: usize,
}

impl<const W: usize> Ring<W> {
    fn new(capacity: usize) -> Self {
        Self { lines: vec![Line::EMPTY; capacity.max(1)], head: 0, count: 0 }
    }

    fn push(&mut self, seq: u64, ms: u32, tick: i32, args: Arguments) {
        let cap = self.lines.len();
        let slot = &mut self.lines[self.head];
        slot.seq = seq;
        slot.ms = ms;
        slot.tick = tick;
        let mut w = Fixed { bytes: &mut slot.bytes, len: 0 };
        let _ = w.write_fmt(args);
        slot.len = w.len as u16;
        self.head = (self.head + 1) % cap;
        self.count = (self.count + 1).min(cap);
    }

    /// The kept lines, oldest first.
    fn iter(&self) -> impl Iterator<Item = &Line<W>> {
        let cap = self.lines.len();
        let start = (self.head + cap - self.count) % cap;
        (0..self.count).map(move |i| &self.lines[(start + i) % cap])
    }
}

struct Flight {
    start: Instant,
    tick: i32,
    frame: u32,
    seq: u64,
    ticks: Ring<320>,
    packets: Ring<192>,
    events: Ring<200>,
    entities: Ring<176>,
    /// (ms since start, frame time in microseconds)
    frames: Vec<(u32, u32)>,
    frame_head: usize,
    frame_count: usize,
    /// When the last automatic dump (a panic) was written, and how many were.
    last_auto: Option<Instant>,
    autos: u32,
    game_dir: PathBuf,
}

static FLIGHT: Mutex<Option<Box<Flight>>> = Mutex::new(None);

/// Starts the recorder (once, at program start). `game_dir` is where `flight-recorder/` goes.
pub fn init(game_dir: &Path) {
    let enabled = !matches!(std::env::var("MC_FLIGHT_RECORDER").ok().as_deref(), Some("0") | Some("off") | Some("false"));
    let seconds = std::env::var("MC_FLIGHT_SECONDS").ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(30).clamp(5, 120);
    if let Some(c) = std::env::var("MC_FLIGHT_KEY").ok().and_then(|s| s.trim().chars().next()) {
        if let Some(code) = letter_code(c) {
            KEY.store(code, Ordering::Relaxed);
        }
    }
    SECONDS.store(seconds, Ordering::Relaxed);
    if !enabled {
        return;
    }
    let s = seconds as usize;
    let f = Flight {
        start: Instant::now(),
        tick: 0,
        frame: 0,
        seq: 0,
        ticks: Ring::new(s * 20 + 40),
        packets: Ring::new(s * 300),
        events: Ring::new(s * 200),
        entities: Ring::new(ENTITY_SECONDS as usize * 60 * ENTITIES_PER_FRAME as usize / 2),
        frames: vec![(0, 0); s * 240],
        frame_head: 0,
        frame_count: 0,
        last_auto: None,
        autos: 0,
        game_dir: game_dir.to_path_buf(),
    };
    *FLIGHT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(f));
    ENABLED.store(true, Ordering::Relaxed);
}

/// The LWJGL key code of a letter (`Keyboard.KEY_A` ...), for the letters of the main block of the keyboard.
pub fn letter_code(c: char) -> Option<i32> {
    // (QWERTY rows: q=16 .. p=25, a=30 .. l=38, z=44 .. m=50)
    let c = c.to_ascii_lowercase();
    let row = |s: &str, first: i32| s.find(c).map(|i| first + i as i32);
    row("qwertyuiop", 16).or_else(|| row("asdfghjkl", 30)).or_else(|| row("zxcvbnm", 44))
}

#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The second key of the capture combination (F3 + this).
pub fn key() -> i32 {
    KEY.load(Ordering::Relaxed)
}

/// Asks for a capture at the end of this frame (the screenshot needs the frame).
pub fn request_capture() {
    if enabled() {
        CAPTURE.store(true, Ordering::Relaxed);
    }
}

/// True once after [`request_capture`].
pub fn take_capture_request() -> bool {
    CAPTURE.swap(false, Ordering::Relaxed)
}

fn with<R>(f: impl FnOnce(&mut Flight) -> R) -> Option<R> {
    if !enabled() {
        return None;
    }
    let mut g = FLIGHT.try_lock().ok()?;
    g.as_mut().map(|fl| f(fl))
}

impl Flight {
    fn ms(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }
    fn next(&mut self) -> (u64, u32, i32) {
        self.seq += 1;
        (self.seq, self.ms(), self.tick)
    }
}

/// The game's tick counter (so every line says which tick it belongs to).
pub fn set_tick(tick: i32) {
    with(|f| f.tick = tick);
}

/// One line per client tick.
pub fn tick_line(args: Arguments) {
    with(|f| {
        let (s, ms, t) = f.next();
        f.ticks.push(s, ms, t, args);
    });
}

/// A packet: `dir` is `>` (sent) or `<` (received); `summary` is only called for packets of at most [`SUMMARY_MAX_SIZE`] bytes.
pub fn packet(dir: char, id: u8, size: usize, summary: impl FnOnce() -> String) {
    if !enabled() {
        return;
    }
    let text = if size <= SUMMARY_MAX_SIZE && !matches!(id, 51 | 56) { humanize(&summary()) } else { String::from("(not decoded)") };
    with(|f| {
        let (s, ms, t) = f.next();
        f.packets.push(s, ms, t, format_args!("{dir} id={id} size={size} {text}"));
    });
}

/// An event with a tag (`health`, `place`, `dig`, `sound`, `input`, `warn`, `panic`, `hurt` ...).
pub fn event(tag: &str, args: Arguments) {
    with(|f| {
        let (s, ms, t) = f.next();
        f.events.push(s, ms, t, format_args!("{tag}: {args}"));
    });
}

/// Records the health of this tick or a packet; returns the previous value when it differs.
pub fn health_seen(now: f32) -> Option<f32> {
    if !enabled() {
        return None;
    }
    let old = f32::from_bits(LAST_HEALTH.swap(now.to_bits(), Ordering::Relaxed));
    (old != now).then_some(old)
}

/// A new frame starts: the entity draw order restarts.
pub fn frame_begin() {
    if !enabled() {
        return;
    }
    ENTITY_ORDER.store(0, Ordering::Relaxed);
    with(|f| f.frame = f.frame.wrapping_add(1));
}

/// A frame ended after `micros` microseconds of work.
pub fn frame_end(micros: u64) {
    with(|f| {
        let ms = f.ms();
        let cap = f.frames.len();
        f.frames[f.frame_head] = (ms, micros.min(u32::MAX as u64) as u32);
        f.frame_head = (f.frame_head + 1) % cap;
        f.frame_count = (f.frame_count + 1).min(cap);
    });
}

/// Whether the next entity draw is still within the frame's budget; the order number it gets (call [`entity_draw`] with it).
pub fn entity_slot() -> Option<u32> {
    if !enabled() {
        return None;
    }
    let n = ENTITY_ORDER.fetch_add(1, Ordering::Relaxed);
    (n < ENTITIES_PER_FRAME).then_some(n)
}

/// One entity draw: `what` is the entity (id, type, position, yaw ... as the caller formats it), `gl` the GL state at that moment.
pub fn entity_draw(order: u32, args: Arguments) {
    with(|f| {
        let (s, ms, t) = f.next();
        let frame = f.frame;
        f.entities.push(s, ms, t, format_args!("f{frame} #{order} {args}"));
    });
}

/// A packet's field dump (`name=value;`, the oracle's reflection format) with the typed values read back: `s<hex>` is a string in
/// UTF-16 code units, `d<hex>` a double's and `f<hex>` a float's bits, `z0` / `z1` a boolean.
pub fn humanize(dump: &str) -> String {
    let b = dump.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(dump.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        out.push(c);
        i += 1;
        // (a value follows `=`, `[` or `,`)
        if matches!(c, b'=' | b'[' | b',') && i < b.len() && matches!(b[i], b's' | b'd' | b'f' | b'z') {
            let kind = b[i];
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_hexdigit() && !b[j].is_ascii_uppercase() {
                j += 1;
            }
            let ends = j >= b.len() || matches!(b[j], b';' | b',' | b']' | b'}');
            let hex = &dump[i + 1..j];
            let decoded = match kind {
                b'z' if ends && (hex == "0" || hex == "1") => Some((hex == "1").to_string()),
                b'd' if ends && !hex.is_empty() && hex.len() <= 16 => u64::from_str_radix(hex, 16).ok().map(|v| format!("{}", f64::from_bits(v))),
                b'f' if ends && !hex.is_empty() && hex.len() <= 8 => u32::from_str_radix(hex, 16).ok().map(|v| format!("{}", f32::from_bits(v))),
                b's' if ends && hex.len().is_multiple_of(4) => {
                    let units: Vec<u16> = (0..hex.len() / 4).filter_map(|k| u16::from_str_radix(&hex[k * 4..k * 4 + 4], 16).ok()).collect();
                    (units.len() == hex.len() / 4).then(|| format!("{:?}", String::from_utf16_lossy(&units)))
                }
                _ => None,
            };
            if let Some(d) = decoded {
                out.extend_from_slice(d.as_bytes());
                i = j;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn stamp() -> String {
    let now = crate::time::now_ms();
    let local = now + crate::time::local_offset_minutes() * 60_000;
    let (y, m, d, h, min) = crate::time::civil(local);
    let s = local.div_euclid(1000).rem_euclid(60);
    format!("{y:04}-{m:02}-{d:02}_{h:02}.{min:02}.{s:02}")
}

/// The folder the captures go to.
pub fn folder(game_dir: &Path) -> PathBuf {
    game_dir.join("flight-recorder")
}

/// A free `flight-<date>[_N]` path stem (no extension) in the folder, created.
pub fn next_stem(game_dir: &Path, suffix: &str) -> PathBuf {
    let dir = folder(game_dir);
    let _ = std::fs::create_dir_all(&dir);
    let base = format!("flight-{}{suffix}", stamp());
    let mut n = 1;
    loop {
        let name = if n == 1 { base.clone() } else { format!("{base}_{n}") };
        let stem = dir.join(name);
        if !stem.with_extension("txt").exists() {
            return stem;
        }
        n += 1;
    }
}

/// Writes the capture to `<stem>.txt`. `context` is what the caller knows (renderer, options, screens ...); `reason` says why.
pub fn write(stem: &Path, reason: &str, context: &str) -> std::io::Result<PathBuf> {
    let path = stem.with_extension("txt");
    let text = render(reason, context).unwrap_or_else(|| "the flight recorder is off\n".to_string());
    std::fs::write(&path, text)?;
    Ok(path)
}

fn render(reason: &str, context: &str) -> Option<String> {
    // (a try-lock: a panic hook that fires while this thread holds the lock must not deadlock)
    let g = FLIGHT.try_lock().ok()?;
    let f = g.as_ref()?;
    let now = f.ms();
    let keep_ms = SECONDS.load(Ordering::Relaxed) * 1000;
    let from = now.saturating_sub(keep_ms);
    let mut out = String::with_capacity(256 * 1024);
    let _ = writeln!(out, "mc164 Rust client flight recorder v{}", env!("MC_VERSION"));
    let _ = writeln!(out, "saved: {} ({reason})", stamp());
    let _ = writeln!(out, "kept: the last {} s; times are milliseconds since the program started (now = {now}), t = client tick", SECONDS.load(Ordering::Relaxed));
    let _ = writeln!(out, "\n== context ==\n{}", context.trim_end());

    // frame times
    let mut times: Vec<(u32, u32)> = {
        let cap = f.frames.len();
        let start = (f.frame_head + cap - f.frame_count) % cap;
        (0..f.frame_count).map(|i| f.frames[(start + i) % cap]).filter(|(ms, _)| *ms >= from).collect()
    };
    let _ = writeln!(out, "\n== frame times (microseconds of work per frame) ==");
    if times.is_empty() {
        let _ = writeln!(out, "(no frames)");
    } else {
        let mut sorted: Vec<u32> = times.iter().map(|t| t.1).collect();
        sorted.sort_unstable();
        let avg = sorted.iter().map(|&v| v as u64).sum::<u64>() / sorted.len() as u64;
        let _ = writeln!(
            out,
            "{} frames: avg {avg} us, median {}, p99 {}, max {}; frames over 50 ms: {}",
            sorted.len(),
            sorted[sorted.len() / 2],
            sorted[(sorted.len() * 99 / 100).min(sorted.len() - 1)],
            sorted[sorted.len() - 1],
            sorted.iter().filter(|&&v| v > 50_000).count()
        );
        let _ = writeln!(out, "the last 200 frames (ms at the end of the frame: microseconds):");
        let skip = times.len().saturating_sub(200);
        times.drain(..skip);
        for chunk in times.chunks(10) {
            let row: Vec<String> = chunk.iter().map(|(ms, us)| format!("{ms}:{us}")).collect();
            let _ = writeln!(out, "  {}", row.join(" "));
        }
    }

    // the timeline: ticks, packets and events merged by sequence number
    let mut lines: Vec<(u64, String)> = Vec::new();
    let mut add = |kind: &str, seq: u64, ms: u32, tick: i32, text: String| {
        if ms >= from {
            lines.push((seq, format!("[{ms:>8} t={tick:<6} {kind}] {text}")));
        }
    };
    for l in f.ticks.iter() {
        add("TICK", l.seq, l.ms, l.tick, l.text());
    }
    for l in f.packets.iter() {
        add("PKT ", l.seq, l.ms, l.tick, l.text());
    }
    for l in f.events.iter() {
        add("EVT ", l.seq, l.ms, l.tick, l.text());
    }
    lines.sort_by_key(|(s, _)| *s);
    let _ = writeln!(out, "\n== timeline: ticks, packets (> sent, < received) and events ({} lines) ==", lines.len());
    for (_, l) in &lines {
        let _ = writeln!(out, "{l}");
    }

    // entity draws of the last ~2 s
    let ent_from = now.saturating_sub(ENTITY_SECONDS * 1000);
    let ents: Vec<&Line<176>> = f.entities.iter().filter(|l| l.ms >= ent_from).collect();
    let _ = writeln!(out, "\n== entity draws of the last {ENTITY_SECONDS} s ({} lines; f = frame, # = draw order in the frame, at most {ENTITIES_PER_FRAME} per frame) ==", ents.len());
    for l in ents {
        let _ = writeln!(out, "[{:>8} t={:<6}] {}", l.ms, l.tick, l.text());
    }
    Some(out)
}

/// A panic happened (the hook calls this on any thread): the message is kept as an event, and the recorder is written to
/// `flight-<date>-panic.txt` - at most five times a session and not twice within five seconds (a panic caught on a path that
/// keeps going can repeat every tick).
pub fn on_panic(message: &str, location: &str) {
    if !enabled() {
        return;
    }
    event("panic", format_args!("{message} at {location}"));
    let Some(dir) = with(|f| {
        let due = f.last_auto.is_none_or(|t| t.elapsed().as_secs() >= 5) && f.autos < 5;
        if due {
            f.last_auto = Some(Instant::now());
            f.autos += 1;
            Some(f.game_dir.clone())
        } else {
            None
        }
    })
    .flatten() else {
        return;
    };
    let stem = next_stem(&dir, "-panic");
    match write(&stem, &format!("automatic: panic: {message} at {location}"), "(panic: the context of a capture by key is not available here)") {
        Ok(p) => eprintln!("[client] flight recorder saved on a panic: {}", p.display()),
        Err(e) => eprintln!("[client] flight recorder could not be saved: {e}"),
    }
}

/// The program ends with a crash: the last dump, whatever the rate limit says.
pub fn on_crash(game_dir: &Path, message: &str) {
    if !enabled() {
        return;
    }
    let stem = next_stem(game_dir, "-crash");
    if let Ok(p) = write(&stem, &format!("automatic: the client crashed: {message}"), "(crash)") {
        eprintln!("[client] flight recorder saved on the crash: {}", p.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_keeps_the_newest_lines_in_order() {
        let mut r: Ring<32> = Ring::new(3);
        for i in 0..5u64 {
            r.push(i, i as u32, 0, format_args!("line {i}"));
        }
        let got: Vec<String> = r.iter().map(|l| l.text()).collect();
        assert_eq!(got, ["line 2", "line 3", "line 4"]);
    }

    #[test]
    fn a_long_line_is_cut_not_overflowed() {
        let mut r: Ring<8> = Ring::new(2);
        r.push(1, 0, 0, format_args!("0123456789"));
        assert_eq!(r.iter().next().unwrap().text(), "01234567");
    }

    #[test]
    fn a_packet_dump_is_read_back_into_values() {
        let d = "x=d406ed00000000000;yaw=f00000000;onGround=z1;channel=s004d0043007c004200720061006e0064;size=7;pitch=f42b40000;e=[d0,d3ff0000000000000];";
        assert_eq!(humanize(d), "x=246.5;yaw=0;onGround=true;channel=\"MC|Brand\";size=7;pitch=90;e=[0,1];");
    }

    #[test]
    fn letters_map_to_the_lwjgl_codes_and_back() {
        assert_eq!(letter_code('r'), Some(19));
        assert_eq!(letter_code('Q'), Some(16));
        assert_eq!(letter_code('m'), Some(50));
        assert_eq!(letter_code('1'), None);
        assert_eq!(DEFAULT_KEY, letter_code('R').unwrap());
    }
}
