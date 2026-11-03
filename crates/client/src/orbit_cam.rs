//! ORBIT-CAM (**not vanilla**; client only): a key (V by default) swings the view out to a distant third person view of yourself, for
//! checking a build from every side. Press it again to go back. Off (`orbit_cam=off`), or with no key press, nothing here runs.
//!
//! While it is on:
//! - the wheel zooms between `orbit_min_distance` and `orbit_max_distance` blocks (the distance eases into its stops);
//! - the mouse pans the view a little (soft limits: the pan slows down towards its stops and never passes them);
//! - the middle button held orbits: free yaw round the player, the pitch limited to [`PITCH_RANGE`] (eased the same way);
//! - the camera is clipped by the walls exactly as the F5 camera is (`Game::camera_clip_distance`, the eight rays of `transformCamera`), so
//!   nothing behind a wall shows that F5 would not show;
//! - the player stands still (no movement, jump, attack or use input; it stays in the world and can be hurt), the crosshair, the block
//!   outline and the hand are hidden, the body is drawn as in the F5 views.
//!
//! This module holds the camera maths and the settings; `game/orbit.rs` is the game's side (the state, the frame step, the inputs).

use crate::settings_store;

/// The index of the key in `GameOptions::keys` (the seventeenth binding, after the light overlay key), its name in options.txt and the LWJGL
/// code of V. Inventory Sorting's Deposit key is V too: it acts only with a container open, this one only with no screen open, so they never
/// meet (the Controls screen does not mark the pair as a clash).
pub const KEY_INDEX: usize = 16;
pub const KEY_NAME: &str = "key.orbitcam";
pub const DEFAULT_KEY: i32 = 47;

/// The registry keys of the extension: they have no typed view, the store holds their words.
pub const KEYS: [&str; 4] = ["orbit_cam", "orbit_min_distance", "orbit_max_distance", "orbit_fov"];

/// The view starts along the player's own look (the same yaw and pitch as the F5 back view, no offset): the camera zooms straight out
/// from where you look. The distance the view settles on when it starts (limited to the settings' range) and the one it glides out from.
pub const START_DISTANCE: f32 = 8.0;
const ENTRY_DISTANCE: f32 = 1.5;
/// The limits of the pitch of the orbit, in degrees (positive looks down), and the width of the band where it slows down.
pub const PITCH_RANGE: (f32, f32) = (-10.0, 85.0);
const PITCH_BAND: f32 = 15.0;
/// The limits of the pan in degrees: left/right, up (negative pitch) and down, and the bands where it slows down.
pub const PAN_YAW: f32 = 12.0;
pub const PAN_UP: f32 = 12.0;
pub const PAN_DOWN: f32 = 8.0;
const PAN_BAND: f32 = 6.0;
/// How far past a soft limit the raw mouse sum may run (in bands): the soft limit maps it to within a few per cent of the band of the stop.
const OVERRUN_BANDS: f32 = 2.0;
/// The distance one wheel notch (120) multiplies the distance by.
pub const ZOOM_FACTOR: f32 = 0.88;
/// Smoothing times (seconds to arrive) of the springs.
const ORBIT_TIME: f32 = 0.14;
const PAN_TIME: f32 = 0.20;
const ZOOM_TIME: f32 = 0.18;
const FOV_TIME: f32 = 0.30;
/// How fast a camera that the walls pushed in comes back out (1 / seconds); going in is at once, as the F5 camera does.
const CLIP_RELEASE: f32 = 10.0;

/// The ranges of the sliders (the registry's rows say the same; a test keeps them equal).
pub const MIN_DISTANCE_RANGE: (i32, i32) = (2, 8);
pub const MAX_DISTANCE_RANGE: (i32, i32) = (8, 32);
pub const FOV_RANGE: (i32, i32) = (50, 100);

/// The settings as the frame reads them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub enabled: bool,
    pub min_distance: f32,
    pub max_distance: f32,
    /// The share of the field of view kept while the view is on (1.0: unchanged).
    pub fov: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params { enabled: true, min_distance: 4.0, max_distance: 24.0, fov: 1.0 }
    }
}

impl Params {
    /// From the words of the keys; `get` returns the stored word of a key (None: the default).
    pub fn from_words(get: &dyn Fn(&str) -> Option<String>) -> Params {
        let d = Params::default();
        let on = get("orbit_cam").map_or(d.enabled, |w| !matches!(w.trim().to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no"));
        let num = |k: &str, range: (i32, i32), default: f32| get(k).and_then(|w| w.trim().trim_end_matches('%').parse::<i32>().ok()).map_or(default, |n| n.clamp(range.0, range.1) as f32);
        let min_distance = num("orbit_min_distance", MIN_DISTANCE_RANGE, d.min_distance);
        let max_distance = num("orbit_max_distance", MAX_DISTANCE_RANGE, d.max_distance).max(min_distance + 1.0);
        let fov = num("orbit_fov", FOV_RANGE, 100.0) / 100.0;
        Params { enabled: on, min_distance, max_distance, fov }
    }
}

/// Whether a key press toggles the view: it is the orbit key, no screen is open (`screens_open` false) and the extension is on (`on`: the
/// setting, and not the parity mode that has no extension keys). With a screen open the press belongs to the screen.
pub fn key_acts(code: i32, orbit_key: i32, no_screen: bool, on: bool) -> bool {
    on && no_screen && code == orbit_key
}

/// Whether two bindings may hold the same key without the Controls screen marking a clash: the orbit key and Inventory Sorting's Deposit key
/// are both V by default, and never act together (one in the world with no screen open, the other with a container open).
pub fn share_a_key(a: &str, b: &str) -> bool {
    // (the voice chat key, V as well, holds to talk: V1 has no voice session in the world, so nothing meets yet; see docs/decisions/pending/voice-v1.md)
    let family = [KEY_NAME, crate::inv_sort::DEPOSIT_KEY_NAME, crate::voice::KEY_NAME];
    a != b && family.contains(&a) && family.contains(&b)
}

/// The settings now (the store's words, live).
pub fn params() -> Params {
    let words: Vec<(&str, Option<String>)> = KEYS.iter().map(|&k| (k, settings_store::with(|s| s.effective(k, &|name| std::env::var(name).ok())))).collect();
    Params::from_words(&|k| words.iter().find(|(n, _)| *n == k).and_then(|(_, w)| w.clone()))
}

/// `(key, word)` of every key as the settings screens show it: the store's word, else the default.
pub fn words() -> Vec<(String, String)> {
    KEYS.iter()
        .map(|&k| {
            let row = mc_settings::setting(k).expect("a registry row");
            let word = settings_store::with(|s| s.effective(k, &|name| std::env::var(name).ok()));
            let word = word.filter(|w| row.accepts(w)).unwrap_or_else(|| row.default_value(false, false).unwrap_or("off").to_string());
            (k.to_string(), word)
        })
        .collect()
}

// ---- the maths ---------------------------------------------------------------------------------------------------------------------------

/// `x` limited to `lo..=hi` with the last `band` before each end bent smoothly (`tanh`) so that the value slows down towards the stop and
/// never reaches it: the slope is 1 up to the band and falls to 0 at the stop. `hi - lo` must be at least `2 * band`.
pub fn soft_limit(x: f32, lo: f32, hi: f32, band: f32) -> f32 {
    let (a, b) = (lo + band, hi - band);
    let y = if x < a {
        a - band * ((a - x) / band).tanh()
    } else if x > b {
        b + band * ((x - b) / band).tanh()
    } else {
        x
    };
    y.clamp(lo, hi)
}

/// A critically damped spring (the discrete form of Unity's `SmoothDamp`, which `smooth_time` seconds bring to the target). It never
/// passes its target, and `lo..=hi` are hard limits it never leaves, whatever the target and the frame time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
}

impl Spring {
    pub fn new(x: f32) -> Self {
        Spring { x, v: 0.0 }
    }

    pub fn step(&mut self, target: f32, dt: f32, smooth_time: f32, lo: f32, hi: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let target = target.clamp(lo, hi);
        let omega = 2.0 / smooth_time.max(1e-4);
        let x = omega * dt;
        let decay = 1.0 / (1.0 + x + 0.48 * x * x + 0.235 * x * x * x);
        let change = self.x - target;
        let temp = (self.v + omega * change) * dt;
        let mut v = (self.v - omega * temp) * decay;
        let mut out = target + (change + temp) * decay;
        // (no overshoot: a step that would pass the target lands on it)
        if (target - self.x > 0.0) == (out > target) {
            out = target;
            v = 0.0;
        }
        if out < lo || out > hi {
            out = out.clamp(lo, hi);
            v = 0.0;
        }
        self.x = out;
        self.v = v;
    }

    /// Arrived: at the target and at rest.
    #[cfg(test)]
    pub fn settled(&self, target: f32) -> bool {
        (self.x - target).abs() < 1e-3 && self.v.abs() < 1e-3
    }
}

/// The distance the camera is drawn at: the wanted `free` distance cut by the walls (`clip`, the nearest hit of the camera's rays; the
/// F5 camera's rule). A shorter distance is taken at once, so a wall is never seen through; a longer one eases back out from `prev`.
pub fn settle_distance(prev: f32, free: f32, clip: f32, dt: f32) -> f32 {
    let want = free.min(clip).max(0.0);
    if want <= prev {
        want
    } else {
        prev + (want - prev) * (1.0 - (-dt.max(0.0) * CLIP_RELEASE).exp())
    }
}

/// The camera's state: the springs and the targets the mouse and the wheel move.
#[derive(Clone, Debug)]
pub struct Orbit {
    /// The player's facing when the view started (the yaw of the orbit is counted from it).
    pub base_yaw: f32,
    pub yaw: Spring,
    pub yaw_target: f32,
    pub pitch: Spring,
    pitch_raw: f32,
    pub dist: Spring,
    pub dist_target: f32,
    pan_yaw: Spring,
    pan_yaw_raw: f32,
    pan_pitch: Spring,
    pan_pitch_raw: f32,
    /// 0 at the start, 1 once the view is in (the narrowing of the FOV follows it).
    fov_mix: Spring,
    /// The distance last drawn, after the walls (None before the first frame).
    pub shown: Option<f32>,
}

impl Orbit {
    /// The view starting from the player's own: the yaw and the pitch it looks along, a short distance out.
    /// The pitch is limited to [`PITCH_RANGE`] like the orbit's (looking further up than that starts at its stop).
    pub fn start(facing_yaw: f32, facing_pitch: f32, p: &Params) -> Orbit {
        let dist_target = START_DISTANCE.clamp(p.min_distance, p.max_distance);
        let pitch = facing_pitch.clamp(PITCH_RANGE.0, PITCH_RANGE.1);
        Orbit {
            base_yaw: facing_yaw,
            yaw: Spring::new(0.0),
            yaw_target: 0.0,
            pitch: Spring::new(pitch),
            pitch_raw: pitch,
            dist: Spring::new(ENTRY_DISTANCE.min(dist_target)),
            dist_target,
            pan_yaw: Spring::new(0.0),
            pan_yaw_raw: 0.0,
            pan_pitch: Spring::new(0.0),
            pan_pitch_raw: 0.0,
            fov_mix: Spring::new(0.0),
            shown: None,
        }
    }

    /// The mouse moved by `turn` degrees to the right and `tilt` degrees down. With the middle button held it orbits; otherwise it pans.
    pub fn mouse(&mut self, turn: f32, tilt: f32, orbiting: bool) {
        if !(turn.is_finite() && tilt.is_finite()) {
            return;
        }
        if orbiting {
            self.yaw_target += turn;
            let (lo, hi) = (PITCH_RANGE.0 - OVERRUN_BANDS * PITCH_BAND, PITCH_RANGE.1 + OVERRUN_BANDS * PITCH_BAND);
            self.pitch_raw = (self.pitch_raw + tilt).clamp(lo, hi);
        } else {
            let o = OVERRUN_BANDS * PAN_BAND;
            self.pan_yaw_raw = (self.pan_yaw_raw + turn).clamp(-PAN_YAW - o, PAN_YAW + o);
            self.pan_pitch_raw = (self.pan_pitch_raw + tilt).clamp(-PAN_UP - o, PAN_DOWN + o);
        }
    }

    /// Wheel notches (`events`: +-120 each, positive away from the user = in).
    pub fn zoom(&mut self, events: &[i32], p: &Params) {
        for &d in events {
            self.dist_target *= ZOOM_FACTOR.powf(d as f32 / 120.0);
        }
        self.dist_target = self.dist_target.clamp(p.min_distance, p.max_distance);
    }

    /// The target of the pitch spring: the raw mouse sum through the soft limit.
    pub fn pitch_target(&self) -> f32 {
        soft_limit(self.pitch_raw, PITCH_RANGE.0, PITCH_RANGE.1, PITCH_BAND)
    }

    fn pan_yaw_target(&self) -> f32 {
        soft_limit(self.pan_yaw_raw, -PAN_YAW, PAN_YAW, PAN_BAND)
    }

    fn pan_pitch_target(&self) -> f32 {
        soft_limit(self.pan_pitch_raw, -PAN_UP, PAN_DOWN, PAN_BAND)
    }

    /// One frame of `dt` seconds: the springs move towards their targets; the settings may have changed the distance limits.
    pub fn step(&mut self, dt: f32, p: &Params) {
        self.dist_target = self.dist_target.clamp(p.min_distance, p.max_distance);
        self.yaw.step(self.yaw_target, dt, ORBIT_TIME, f32::MIN, f32::MAX);
        self.pitch.step(self.pitch_target(), dt, ORBIT_TIME, PITCH_RANGE.0, PITCH_RANGE.1);
        self.dist.step(self.dist_target, dt, ZOOM_TIME, 0.0, p.max_distance);
        self.pan_yaw.step(self.pan_yaw_target(), dt, PAN_TIME, -PAN_YAW, PAN_YAW);
        self.pan_pitch.step(self.pan_pitch_target(), dt, PAN_TIME, -PAN_UP, PAN_DOWN);
        self.fov_mix.step(1.0, dt, FOV_TIME, 0.0, 1.0);
    }

    /// The yaw and the pitch the camera sits along (the walls' rays and the camera's offset use these).
    pub fn angles(&self) -> (f32, f32) {
        (self.base_yaw + self.yaw.x, self.pitch.x)
    }

    /// The view's turn about the camera: the pan, `(yaw, pitch)` in degrees.
    pub fn pan(&self) -> (f32, f32) {
        (self.pan_yaw.x, self.pan_pitch.x)
    }

    /// The angles the view looks along (what the sprites and the sun's glare face): the orbit's with the pan.
    pub fn view_angles(&self) -> (f32, f32) {
        let (y, p) = self.angles();
        (y + self.pan_yaw.x, p + self.pan_pitch.x)
    }

    /// The multiplier of the field of view.
    pub fn fov_multiplier(&self, p: &Params) -> f32 {
        1.0 + (p.fov - 1.0) * self.fov_mix.x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Params = Params { enabled: true, min_distance: 4.0, max_distance: 16.0, fov: 0.8 };

    fn run(o: &mut Orbit, seconds: f32, fps: f32) {
        let n = (seconds * fps) as usize;
        for _ in 0..n {
            o.step(1.0 / fps, &P);
        }
    }

    #[test]
    fn the_soft_limit_is_the_identity_inside_and_never_reaches_the_stops() {
        for x in [5.0f32, 20.0, 30.0, 70.0] {
            assert_eq!(soft_limit(x, -10.0, 85.0, 15.0), x);
        }
        let mut last = f32::MIN;
        for i in -300..=300 {
            let y = soft_limit(i as f32, -10.0, 85.0, 15.0);
            assert!((-10.0..=85.0).contains(&y), "{i} -> {y}");
            assert!(y >= last, "monotonic at {i}");
            last = y;
        }
        // slows down: the last degrees of raw input move the value less and less
        let a = soft_limit(70.0, -10.0, 85.0, 15.0);
        let b = soft_limit(80.0, -10.0, 85.0, 15.0);
        let c = soft_limit(90.0, -10.0, 85.0, 15.0);
        assert!(b - a < 10.0 && c - b < b - a, "{a} {b} {c}");
    }

    #[test]
    fn a_spring_converges_without_passing_its_target_at_any_frame_rate() {
        for dt in [1.0 / 240.0, 1.0 / 60.0, 1.0 / 20.0, 0.5, 5.0] {
            let mut s = Spring::new(0.0);
            let mut last = 0.0;
            for _ in 0..((6.0 / dt) as usize + 2) {
                s.step(10.0, dt, 0.2, -100.0, 100.0);
                assert!((last - 1e-4..=10.0 + 1e-4).contains(&s.x), "dt {dt}: {} after {last}", s.x);
                last = s.x;
            }
            assert!(s.settled(10.0) || (s.x - 10.0).abs() < 0.01, "dt {dt}: {}", s.x);
        }
        // a spring with speed towards a target it is already past stops at it
        let mut s = Spring { x: 9.9, v: 500.0 };
        s.step(10.0, 0.1, 0.2, 0.0, 100.0);
        assert!(s.x <= 10.0);
    }

    #[test]
    fn a_spring_never_leaves_its_hard_limits_even_with_a_target_beyond_them() {
        let mut s = Spring::new(5.0);
        for i in 0..400 {
            s.step(if i % 2 == 0 { 1e6 } else { -1e6 }, 0.016, 0.1, 4.0, 16.0);
            assert!((4.0..=16.0).contains(&s.x), "{}", s.x);
        }
        // nonsense frame times change nothing
        let before = s;
        s.step(10.0, f32::NAN, 0.1, 4.0, 16.0);
        s.step(10.0, -1.0, 0.1, 4.0, 16.0);
        assert_eq!(s, before);
    }

    #[test]
    fn the_zoom_stays_between_the_settings_limits_and_eases_into_them() {
        let mut o = Orbit::start(0.0, 0.0, &P);
        run(&mut o, 2.0, 60.0);
        assert!((o.dist.x - 8.0).abs() < 0.05, "{}", o.dist.x);
        // far more notches out than the range holds
        o.zoom(&[-120; 50], &P);
        let mut last = o.dist.x;
        for _ in 0..240 {
            o.step(1.0 / 60.0, &P);
            assert!((last - 1e-4..=16.0).contains(&o.dist.x), "{} after {last}", o.dist.x);
            last = o.dist.x;
        }
        assert!((o.dist.x - 16.0).abs() < 0.05);
        o.zoom(&[120; 80], &P);
        run(&mut o, 4.0, 60.0);
        assert!((o.dist.x - 4.0).abs() < 0.05, "{}", o.dist.x);
        // the limits move with the settings
        let wide = Params { min_distance: 6.0, ..P };
        o.step(1.0 / 60.0, &wide);
        assert!(o.dist_target >= 6.0);
        // one notch in is a step, not a jump to the stop
        let mut o = Orbit::start(0.0, 0.0, &P);
        o.zoom(&[120], &P);
        assert!((o.dist_target - 8.0 * ZOOM_FACTOR).abs() < 1e-4);
    }

    #[test]
    fn the_pan_is_limited_and_slows_down_near_its_stops() {
        let mut o = Orbit::start(0.0, 0.0, &P);
        // a long drag to the right and down
        for _ in 0..300 {
            o.mouse(5.0, 5.0, false);
            o.step(1.0 / 60.0, &P);
            let (y, p) = o.pan();
            assert!(y.abs() <= PAN_YAW && (-PAN_UP..=PAN_DOWN).contains(&p), "{y} {p}");
        }
        run(&mut o, 2.0, 60.0);
        let (y, p) = o.pan();
        assert!(y > PAN_YAW - 1.0 && y <= PAN_YAW, "{y}");
        assert!(p > PAN_DOWN - 1.0 && p <= PAN_DOWN, "{p}");
        // and back to the other stops
        for _ in 0..600 {
            o.mouse(-5.0, -5.0, false);
            o.step(1.0 / 60.0, &P);
        }
        run(&mut o, 2.0, 60.0);
        let (y, p) = o.pan();
        assert!((-PAN_YAW..-PAN_YAW + 1.0).contains(&y), "{y}");
        assert!((-PAN_UP..-PAN_UP + 1.0).contains(&p), "{p}");
        // the speed near a stop is lower than in the middle for the same mouse speed
        let mut mid = Orbit::start(0.0, 0.0, &P);
        let mut edge = Orbit::start(0.0, 0.0, &P);
        edge.mouse(PAN_YAW - 1.0, 0.0, false);
        run(&mut edge, 2.0, 60.0);
        let (m0, e0) = (mid.pan().0, edge.pan().0);
        mid.mouse(2.0, 0.0, false);
        edge.mouse(2.0, 0.0, false);
        run(&mut mid, 2.0, 60.0);
        run(&mut edge, 2.0, 60.0);
        assert!(edge.pan().0 - e0 < mid.pan().0 - m0, "{} vs {}", edge.pan().0 - e0, mid.pan().0 - m0);
    }

    #[test]
    fn the_orbit_pitch_is_clamped_and_the_yaw_is_free() {
        let mut o = Orbit::start(90.0, 20.0, &P);
        run(&mut o, 3.0, 60.0);
        assert!((o.pitch.x - 20.0).abs() < 0.1 && (o.angles().0 - 90.0).abs() < 0.1, "{:?}", o.angles());
        for _ in 0..400 {
            o.mouse(7.0, 3.0, true);
            o.step(1.0 / 60.0, &P);
            assert!((PITCH_RANGE.0..=PITCH_RANGE.1).contains(&o.pitch.x), "{}", o.pitch.x);
        }
        run(&mut o, 2.0, 60.0);
        assert!(o.pitch.x > PITCH_RANGE.1 - 3.0 && o.pitch.x <= PITCH_RANGE.1, "{}", o.pitch.x);
        // more than a full turn round the player
        assert!(o.angles().0 > 90.0 + 360.0, "{}", o.angles().0);
        for _ in 0..800 {
            o.mouse(0.0, -3.0, true);
            o.step(1.0 / 60.0, &P);
        }
        run(&mut o, 2.0, 60.0);
        assert!((PITCH_RANGE.0..PITCH_RANGE.0 + 3.0).contains(&o.pitch.x), "{}", o.pitch.x);
        // the mouse without the middle button does not orbit
        let yaw = o.yaw_target;
        o.mouse(30.0, 30.0, false);
        assert_eq!(o.yaw_target, yaw);
    }

    #[test]
    fn the_key_acts_only_with_no_screen_open_and_the_extension_on() {
        assert!(key_acts(47, 47, true, true));
        assert!(!key_acts(47, 47, false, true), "a screen is open: the press is the screen's");
        assert!(!key_acts(47, 47, true, false), "the setting is off or the parity mode is on");
        assert!(!key_acts(48, 47, true, true));
    }

    #[test]
    fn the_orbit_key_and_the_deposit_key_never_collide() {
        let dir = std::env::temp_dir().join(format!("mcr-orbit-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let o = crate::options::GameOptions::new(&dir);
        let orbit = &o.keys[KEY_INDEX];
        let deposit = &o.keys[crate::inv_sort::DEPOSIT_KEY_INDEX];
        assert_eq!((orbit.name, orbit.code), (KEY_NAME, 47));
        assert_eq!(deposit.name, crate::inv_sort::DEPOSIT_KEY_NAME);
        // both V: allowed only because the Controls screen knows the pair acts in different places
        assert_eq!(orbit.code, deposit.code);
        assert!(share_a_key(orbit.name, deposit.name) && share_a_key(deposit.name, orbit.name));
        // ... and no other pair of default bindings shares a key with either, nor with each other
        for (i, a) in o.keys.iter().enumerate() {
            for (j, b) in o.keys.iter().enumerate() {
                if i < j && a.code == b.code {
                    assert!(share_a_key(a.name, b.name), "{} and {} are both key {}", a.name, b.name, a.code);
                }
            }
        }
        // the orbit key sits right after the light overlay key and before the sorting keys
        assert_eq!(KEY_INDEX, crate::light_overlay::KEY_INDEX + 1);
        assert_eq!(crate::voice::KEY_INDEX, KEY_INDEX + 1);
    }

    #[test]
    fn nonsense_mouse_input_is_ignored() {
        let mut o = Orbit::start(0.0, 0.0, &P);
        let (t, r) = (o.pitch_target(), o.yaw_target);
        o.mouse(f32::NAN, 1.0, true);
        o.mouse(1.0, f32::INFINITY, false);
        assert_eq!((o.pitch_target(), o.yaw_target), (t, r));
    }

    #[test]
    fn the_walls_shorten_the_distance_at_once_and_it_eases_back_out() {
        // a wall 2 blocks behind: the camera is at 2 from the first frame on
        assert_eq!(settle_distance(8.0, 8.0, 2.0, 0.016), 2.0);
        // the wall is gone: not a jump out, and never past what was asked
        let mut d = 2.0;
        for _ in 0..600 {
            let next = settle_distance(d, 8.0, f32::INFINITY, 0.016);
            assert!((d..=8.0).contains(&next));
            d = next;
        }
        assert!((d - 8.0).abs() < 0.01);
        let one = settle_distance(2.0, 8.0, f32::INFINITY, 0.016);
        assert!(one > 2.0 && one < 3.0, "{one}");
        // a camera inside a block is pulled to the player
        assert_eq!(settle_distance(5.0, 8.0, 0.0, 0.016), 0.0);
    }

    #[test]
    fn the_fov_narrows_with_the_setting_and_unchanged_means_one() {
        let mut o = Orbit::start(0.0, 0.0, &P);
        assert_eq!(o.fov_multiplier(&P), 1.0);
        run(&mut o, 3.0, 60.0);
        assert!((o.fov_multiplier(&P) - 0.8).abs() < 0.01);
        assert_eq!(o.fov_multiplier(&Params { fov: 1.0, ..P }), 1.0);
    }

    #[test]
    fn the_view_starts_straight_back_along_the_facing_and_glides_out() {
        let o = Orbit::start(30.0, 10.0, &P);
        assert_eq!(o.angles(), (30.0, 10.0));
        assert_eq!(o.dist.x, ENTRY_DISTANCE);
        let mut o = o;
        run(&mut o, 3.0, 60.0);
        // the same yaw and pitch as the player's look: no offset, no tilt, only the distance grows
        let (y, p) = o.angles();
        assert!((y - 30.0).abs() < 0.1 && (p - 10.0).abs() < 0.1 && (o.dist.x - 8.0).abs() < 0.05, "{y} {p} {}", o.dist.x);
        assert_eq!(o.view_angles(), (30.0, 10.0));
        // a look further up than the orbit's pitch limit starts at the limit
        assert_eq!(Orbit::start(0.0, -30.0, &P).angles().1, PITCH_RANGE.0);
        // a setting that makes the start distance out of range limits it
        let far = Params { min_distance: 8.0, max_distance: 9.0, ..P };
        assert_eq!(Orbit::start(0.0, 0.0, &far).dist_target, 8.0);
        let near = Params { min_distance: 2.0, max_distance: 6.0, ..P };
        assert_eq!(Orbit::start(0.0, 0.0, &near).dist_target, 6.0);
    }

    #[test]
    fn the_settings_parse_with_limits_and_defaults() {
        let none = |_: &str| None;
        assert_eq!(Params::from_words(&none), Params::default());
        let get = |k: &str| match k {
            "orbit_cam" => Some("off".to_string()),
            "orbit_min_distance" => Some("99".to_string()),
            "orbit_max_distance" => Some("3".to_string()),
            "orbit_fov" => Some("60%".to_string()),
            _ => None,
        };
        let p = Params::from_words(&get);
        // (the minimum limited to 8, the maximum to 8 and then kept above the minimum)
        assert_eq!((p.enabled, p.min_distance, p.max_distance, p.fov), (false, 8.0, 9.0, 0.6));
        let junk = |_: &str| Some("banana".to_string());
        let p = Params::from_words(&junk);
        assert_eq!((p.min_distance, p.max_distance, p.fov), (4.0, 24.0, 1.0));
        // the far end of the range is 32 blocks
        let far = |k: &str| (k == "orbit_max_distance").then(|| "40".to_string());
        assert_eq!(Params::from_words(&far).max_distance, 32.0);
    }

    #[test]
    fn the_registry_rows_say_the_same_ranges_and_defaults() {
        use mc_settings::{setting, Control};
        let slider = |k: &str| match setting(k).unwrap().control {
            Control::Slider { min, max, .. } => (min, max),
            _ => panic!("{k}"),
        };
        assert_eq!(slider("orbit_min_distance"), MIN_DISTANCE_RANGE);
        assert_eq!(slider("orbit_max_distance"), MAX_DISTANCE_RANGE);
        assert_eq!(slider("orbit_fov"), FOV_RANGE);
        let get = |k: &str| setting(k).unwrap().default_value(false, false).map(str::to_string);
        assert_eq!(Params::from_words(&get), Params::default());
        assert_eq!(setting("orbit_cam").unwrap().default_value(false, false), Some("on"));
        for k in KEYS {
            assert!(setting(k).is_some(), "{k}");
        }
    }
}
