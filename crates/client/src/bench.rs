//! `MC_BENCH_SPEC=<file>` (not vanilla, perf tests; slice Q19): a scripted camera path for like-for-like frame timing against the original
//! client (`tools/perf/PerfBench.java` reads the same spec file and flies the same path). Off unless the variable is set.
//!
//! The spec is `key=value` lines: `x y z` (the start: the player's eye), `warm` (ticks standing still while the terrain fills), `spin`
//! (ticks of a 360 degree look-around with a pitch swing), `fly` (ticks of flight at `speed` blocks per tick along `flyyaw`, the view
//! swinging; with `back=1` the flight turns round at half of `fly` and returns along the same line, P8-4's out-and-back chunk churn), the rest is the
//! original's side (seed, save, view, width, height). The player flies without collision, pinned to the path
//! at the start of every tick; the frame log (`MC_FRAME_LOG`) gets the bench tick of each frame (`#bt`). When the path is over the
//! client exits.

use std::sync::Mutex;

struct State {
    sx: f64,
    sy: f64,
    sz: f64,
    warm: i32,
    spin: i32,
    fly: i32,
    /// Ticks the path stays at its start after the flight (`tail`; 0: the client leaves at once).
    tail: i32,
    speed: f64,
    fly_yaw: f64,
    /// The look while the path stands (`yaw` / `pitch`, degrees; 0 and 0: the original's).
    look: (f32, f32),
    /// The flight goes out for half of `fly` and comes back.
    back: bool,
    /// GP-1 R1's seam pictures: with `steady` the aim (`yaw` / `pitch`) holds during the flight too (no swing: a pan along a line).
    steady: bool,
    /// LOD-V2 V2-0 (deterministic pictures): the world's day time pinned to this value every tick (`daytime`, default none).
    day_time: Option<i64>,
    /// `clear=1`: no rain, no thunder (the weather values pinned to 0 every tick).
    clear: bool,
    /// `zoom=1`: the zoom key counts as held from path tick `zoom_at` on (the zoom amount is the option's).
    zoom: bool,
    zoom_at: i32,
    /// `zoom_off`: the key is let go at this path tick (0: never), `zoom2_at`: held again from this tick (0: never): the second zoom of the LRU measure.
    zoom_off: i32,
    zoom2_at: i32,
    /// `zoom2_off`: the second hold ends at this tick (0: held to the end).
    zoom2_off: i32,
    /// LOD-SEAM-HOLD (a teleport): from path tick `jump_at` on (0: never) the whole path is shifted by `jump_dx` / `jump_dy` / `jump_dz` blocks
    /// (LOD-VERTICAL-HOLES: `jump_dy`, a vertical teleport).
    jump_at: i32,
    jump: (f64, f64, f64),
    /// LOD-FIX-B (the handover rigs): `vamp` blocks of vertical triangle wave during the flight at `vspeed` blocks a tick (0: level), P19-6's vertical-only move.
    vamp: f64,
    vspeed: f64,
    /// LOD-FIX-B: at path tick `rd_at` (0: never) the render distance is set to `rd_to` chunks (`gfx_options::set_render_distance`), P19-9's drop.
    rd_at: i32,
    rd_to: i32,
    rd_done: bool,
    /// Ticks the player has stood in the world.
    ticks: i32,
    done: bool,
    synced: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// Where the path puts the camera (the eye) in one tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub pitch: f32,
}

/// The ticks counted before the path's tick 0 (the original's `PerfBench` counts the same).
const SETTLE: i32 = 40;

fn parse(text: &str) -> State {
    let get = |k: &str, d: f64| -> f64 {
        text.lines().filter_map(|l| l.split_once('=')).find(|(a, _)| a.trim() == k).and_then(|(_, v)| v.trim().parse().ok()).unwrap_or(d)
    };
    State {
        sx: get("x", 0.5),
        sy: get("y", 100.0),
        sz: get("z", 0.5),
        warm: get("warm", 1200.0) as i32,
        spin: get("spin", 200.0) as i32,
        fly: get("fly", 400.0) as i32,
        tail: get("tail", 0.0) as i32,
        speed: get("speed", 0.5),
        fly_yaw: get("flyyaw", -90.0),
        look: (get("yaw", 0.0) as f32, get("pitch", 0.0) as f32),
        back: get("back", 0.0) != 0.0,
        steady: get("steady", 0.0) != 0.0,
        day_time: Some(get("daytime", -1.0) as i64).filter(|&t| t >= 0),
        clear: get("clear", 0.0) != 0.0,
        zoom: get("zoom", 0.0) != 0.0,
        zoom_at: get("zoom_at", 0.0) as i32,
        zoom_off: get("zoom_off", 0.0) as i32,
        zoom2_at: get("zoom2_at", 0.0) as i32,
        zoom2_off: get("zoom2_off", 0.0) as i32,
        jump_at: get("jump_at", 0.0) as i32,
        jump: (get("jump_dx", 0.0), get("jump_dz", 0.0), get("jump_dy", 0.0)),
        vamp: get("vamp", 0.0),
        vspeed: get("vspeed", 0.5),
        rd_at: get("rd_at", 0.0) as i32,
        rd_to: get("rd_to", 0.0) as i32,
        rd_done: false,
        ticks: 0,
        done: false,
        synced: false,
    }
}

/// Reads `MC_BENCH_SPEC` (once, at start).
pub fn init() {
    let Some(path) = std::env::var_os("MC_BENCH_SPEC") else { return };
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("MC_BENCH_SPEC {}: {e}", path.to_string_lossy()));
    *STATE.lock().unwrap() = Some(parse(&text));
    eprintln!("[bench] path from {}", path.to_string_lossy());
}

fn pose_at(s: &State, bt: i32) -> Pose {
    let (mut x, mut y, mut z) = (s.sx, s.sy, s.sz);
    let (mut yaw, mut pitch) = s.look;
    if bt >= s.warm && bt < s.warm + s.spin {
        let a = (bt - s.warm) as f64 / s.spin as f64;
        yaw = (360.0 * a) as f32;
        pitch = (20.0 * (2.0 * std::f64::consts::PI * a).sin()) as f32;
    } else if bt >= s.warm + s.spin && bt < s.warm + s.spin + s.fly {
        let mut k = (bt - s.warm - s.spin) as f64;
        if s.back && k > s.fly as f64 / 2.0 {
            k = s.fly as f64 - k;
        }
        let rad = s.fly_yaw.to_radians();
        x = s.sx + (-rad.sin()) * s.speed * k;
        z = s.sz + rad.cos() * s.speed * k;
        if s.vamp > 0.0 {
            // (a triangle wave: up `vamp` blocks, back down, at `vspeed` a tick)
            let m = (k * s.vspeed).rem_euclid(2.0 * s.vamp);
            y = s.sy + if m < s.vamp { m } else { 2.0 * s.vamp - m };
        }
        if !s.steady {
            yaw = (s.fly_yaw + 25.0 * (2.0 * std::f64::consts::PI * k / 200.0).sin()) as f32;
            pitch = (5.0 + 8.0 * (2.0 * std::f64::consts::PI * k / 130.0).sin()) as f32;
        }
    }
    if s.jump_at > 0 && bt >= s.jump_at {
        x += s.jump.0;
        z += s.jump.1;
        y += s.jump.2;
    }
    Pose { x, y, z, yaw, pitch }
}

/// One tick with the player in the world: the pose to pin, or None without a bench. The first call also says (second value) that the
/// flight must be announced to the server.
pub fn next_pose() -> Option<(Pose, bool)> {
    let mut g = STATE.lock().unwrap();
    let s = g.as_mut()?;
    s.ticks += 1;
    let bt = s.ticks - SETTLE;
    if bt >= s.warm + s.spin + s.fly + s.tail + 2 {
        s.done = true;
    }
    let first = !s.synced;
    s.synced = true;
    Some((pose_at(s, bt.max(0)), first))
}

/// The path's tick of this frame (0 before the path starts); counted in the frame log.
pub fn tick_index() -> u64 {
    STATE.lock().unwrap().as_ref().map_or(0, |s| (s.ticks - SETTLE).max(0) as u64)
}

/// LOD-FIX-B: the render distance (chunks) the spec sets now, once: from path tick `rd_at` on. None without a bench, before that tick and after it was handed out.
pub fn render_distance_due() -> Option<i32> {
    take_render_distance(STATE.lock().unwrap().as_mut()?)
}

fn take_render_distance(s: &mut State) -> Option<i32> {
    if s.rd_at > 0 && !s.rd_done && s.ticks - SETTLE >= s.rd_at {
        s.rd_done = true;
        return Some(s.rd_to);
    }
    None
}

/// LOD-V2 V2-0: the sky the spec pins (the world's day time and clear weather), None without a bench or when the spec pins neither.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    pub day_time: Option<i64>,
    pub clear: bool,
}

pub fn sky() -> Option<Sky> {
    let g = STATE.lock().unwrap();
    let s = g.as_ref()?;
    (s.day_time.is_some() || s.clear).then_some(Sky { day_time: s.day_time, clear: s.clear })
}

/// LOD-V2 V2-0: whether the spec holds the zoom key now (`zoom=1`, from path tick `zoom_at`). False without a bench.
pub fn zoom_held() -> bool {
    STATE.lock().unwrap().as_ref().is_some_and(|s| {
        let t = s.ticks - SETTLE;
        s.zoom && ((t >= s.zoom_at && (s.zoom_off == 0 || t < s.zoom_off)) || (s.zoom2_at > 0 && t >= s.zoom2_at && (s.zoom2_off == 0 || t < s.zoom2_off)))
    })
}

/// The path is over: the client leaves.
pub fn finished() -> bool {
    STATE.lock().unwrap().as_ref().is_some_and(|s| s.done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> State {
        parse("x=10\ny=100\nz=-4\nwarm=10\nspin=100\nfly=400\nspeed=0.5\nflyyaw=-90\n")
    }

    #[test]
    fn it_stands_then_turns_then_flies_east() {
        let s = spec();
        assert_eq!(pose_at(&s, 0), Pose { x: 10.0, y: 100.0, z: -4.0, yaw: 0.0, pitch: 0.0 });
        let half = pose_at(&s, 10 + 50);
        assert!((half.yaw - 180.0).abs() < 1e-3 && half.x == 10.0);
        let f = pose_at(&s, 10 + 100 + 40);
        assert!((f.x - 30.0).abs() < 1e-9 && (f.z + 4.0).abs() < 1e-9, "{f:?}");
        let end = pose_at(&s, 10 + 100 + 400);
        assert_eq!((end.x, end.yaw), (10.0, 0.0), "the path ends at the start");
    }

    #[test]
    fn a_still_view_and_a_steady_pan_for_the_seam_pictures() {
        // (GP-1 R1) `yaw` / `pitch` aim the standing camera; `steady` keeps the aim through the flight, so a pan is a line of equal pictures a step apart
        let s = parse("x=0
y=90
z=0
warm=10
spin=0
fly=100
speed=1
flyyaw=0
yaw=-90
pitch=3
steady=1
");
        let still = pose_at(&s, 0);
        assert_eq!((still.yaw, still.pitch), (-90.0, 3.0));
        let (a, b) = (pose_at(&s, 10 + 20), pose_at(&s, 10 + 21));
        assert_eq!((a.yaw, a.pitch, b.yaw, b.pitch), (-90.0, 3.0, -90.0, 3.0));
        assert!((b.z - a.z - 1.0).abs() < 1e-9 && b.x == a.x, "one block a tick along flyyaw 0 (+z)");
        // without the keys: the old path (view 0, 0 while standing, the swing in flight)
        let old = spec();
        assert_eq!((pose_at(&old, 3).yaw, pose_at(&old, 3).pitch), (0.0, 0.0));
        assert_ne!(pose_at(&old, 10 + 100 + 40).yaw, -90.0);
    }

    #[test]
    fn the_spec_rises_and_sinks_and_sets_the_render_distance_once() {
        // (LOD-FIX-B) `vamp` / `vspeed`: a vertical-only move; `rd_at` / `rd_to`: the drop of the render distance
        let s = parse("x=0\ny=100\nz=0\nwarm=10\nspin=0\nfly=400\nspeed=0\nvamp=40\nvspeed=0.5\n");
        let at = |k: i32| pose_at(&s, 10 + k);
        assert_eq!((at(0).y, at(0).x, at(0).z), (100.0, 0.0, 0.0));
        assert!((at(40).y - 120.0).abs() < 1e-9, "20 blocks up after 40 ticks");
        assert!((at(80).y - 140.0).abs() < 1e-9 && (at(120).y - 120.0).abs() < 1e-9 && (at(160).y - 100.0).abs() < 1e-9, "up 40 and back down");
        assert_eq!(at(60).x, 0.0, "horizontally still");
        let level = parse("x=0\ny=100\nz=0\nwarm=10\nspin=0\nfly=400\nspeed=0.5\n");
        assert_eq!(pose_at(&level, 10 + 50).y, 100.0, "no vamp: level");
        let mut r = parse("rd_at=30\nrd_to=8\n");
        r.ticks = SETTLE + 29;
        assert_eq!(take_render_distance(&mut r), None, "not yet");
        r.ticks = SETTLE + 30;
        assert_eq!(take_render_distance(&mut r), Some(8));
        assert_eq!(take_render_distance(&mut r), None, "once");
    }

    #[test]
    fn the_spec_pins_the_sky_and_the_zoom_only_when_asked() {
        // (LOD-V2 V2-0) the shot rig's deterministic time, weather and zoom; the old specs pin nothing
        let old = spec();
        assert!(old.day_time.is_none() && !old.clear && !old.zoom);
        let s = parse("daytime=6000\nclear=1\nzoom=1\nzoom_at=50\nzoom_off=90\nzoom2_at=120\nzoom2_off=160\n");
        assert_eq!((s.day_time, s.clear, s.zoom, s.zoom_at), (Some(6000), true, true, 50));
        assert_eq!((s.zoom_off, s.zoom2_at, s.zoom2_off), (90, 120, 160));
        assert_eq!(parse("daytime=0\n").day_time, Some(0), "time 0 is a valid pin");
    }

    #[test]
    fn with_back_the_flight_turns_round_at_half_and_returns_along_the_same_line() {
        let s = parse("x=10
y=100
z=-4
warm=10
spin=100
fly=400
speed=0.5
flyyaw=-90
back=1
");
        let at = |k: i32| pose_at(&s, 10 + 100 + k);
        assert!((at(100).x - 60.0).abs() < 1e-9);
        assert!((at(200).x - 110.0).abs() < 1e-9, "the far end: half of 400 ticks at 0.5");
        assert!((at(300).x - 60.0).abs() < 1e-9, "100 ticks back");
        assert!((at(399).x - 10.5).abs() < 1e-9 && (at(399).z + 4.0).abs() < 1e-9);
    }
}
