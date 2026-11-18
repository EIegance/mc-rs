//! The zoom key (EXT-ZOOM; **not vanilla**, OptiFine's zoom): while the zoom key is held and no screen is open, the world's field of view
//! is divided by the zoom amount (4 by default) and the mouse turns as many times slower, so the view zooms in and the turns stay as
//! precise. Let go, or with `zoom_key=off` in the Rust graphics file, the picture and the mouse are vanilla's. The key is the last of the
//! controls (`key.zoom` in options.txt, `key_key.zoom:46`, C by default): vanilla's own options loader ignores a key it does not know.
//!
//! EXT-ZOOM2 adds, all in the Rust graphics file and on the in-game Zoom page, applied live:
//! - `zoom_amount=2..10` (default 4): the divisor.
//! - `zoom_easing=on|off` (default off) and `zoom_easing_speed=1..10` (default 5): the divisor glides to its target (the amount while the key is
//!   held, 1 after) instead of jumping. The glide is exponential in the logarithm of the divisor, with the rate taken from real time, so it is
//!   the same at any frame rate ([`ease`] is exactly composable: two steps of `dt / 2` end where one step of `dt` does).
//! - `zoom_scroll=on|off` (default off, which is today's behaviour: the wheel picks the hotbar slot): with it on, the wheel while the key is held
//!   changes the amount of this zoom only ([`ZoomState`] keeps it; letting go forgets it, the next zoom starts at `zoom_amount`) and does not
//!   touch the hotbar.
//! - `zoom_hide=nothing|crosshair|hud|both` (default nothing): what the HUD leaves out while the key is held. `hud` is the hotbar, the status
//!   bars, the experience bar and the held item's name; chat, F3 and the screen overlays stay.
//!
//! The held item (the hand's projection) is not zoomed; the fishing line follows the zoomed world FOV through `rod_fix.rs`. Smooth camera is
//! not part of this (the mouse is not smoothed while zoomed).

use crate::Ctx;

/// The index of the zoom key in `GameOptions::keys` (the fifteenth binding, after `key.command`).
pub const KEY_INDEX: usize = 14;
/// The range of `zoom_amount` and of the amount the wheel sets.
pub const AMOUNT_RANGE: (u8, u8) = (2, 10);
/// The default `zoom_amount` (OptiFine's zoom factor).
pub const AMOUNT_DEFAULT: u8 = 4;
/// The range of `zoom_easing_speed`.
pub const SPEED_RANGE: (u8, u8) = (1, 10);
/// The default `zoom_easing_speed`.
pub const SPEED_DEFAULT: u8 = 5;
/// How fast the glide closes the gap (in e-folds per second) for speed 1; speed `n` is `n` times it.
pub const RATE_PER_SPEED: f64 = 2.0;
/// The zoom steps one wheel notch makes.
pub const SCROLL_STEP: f32 = 1.0;
/// The gap of the glide (in the logarithm of the divisor) under which it has arrived.
const ARRIVED: f64 = 0.002;

/// `zoom_hide`: what the HUD leaves out while zoomed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hide {
    #[default]
    Nothing,
    Crosshair,
    Hud,
    Both,
}

impl Hide {
    pub fn parse(v: &str) -> Option<Hide> {
        match v.trim().to_ascii_lowercase().as_str() {
            "nothing" => Some(Hide::Nothing),
            "crosshair" => Some(Hide::Crosshair),
            "hud" => Some(Hide::Hud),
            "both" => Some(Hide::Both),
            _ => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Hide::Nothing => "nothing",
            Hide::Crosshair => "crosshair",
            Hide::Hud => "hud",
            Hide::Both => "both",
        }
    }

    /// The crosshair is left out.
    pub fn crosshair(self) -> bool {
        matches!(self, Hide::Crosshair | Hide::Both)
    }

    /// The hotbar, the status bars, the experience bar and the held item's name are left out.
    pub fn hud(self) -> bool {
        matches!(self, Hide::Hud | Hide::Both)
    }
}

/// The zoom options as the frame reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub amount: u8,
    pub easing: bool,
    pub speed: u8,
    pub scroll: bool,
    pub hide: Hide,
}

impl Default for Options {
    fn default() -> Self {
        Options { amount: AMOUNT_DEFAULT, easing: false, speed: SPEED_DEFAULT, scroll: false, hide: Hide::Nothing }
    }
}

/// Whether the zoom is asked for now: the option is on and the zoom key is down. The caller checks that no screen is open.
pub fn held(ctx: &Ctx) -> bool {
    // (LOD-V2 V2-0: the shot rig's `MC_BENCH_SPEC` `zoom=1` holds the key; false without a bench spec)
    crate::bench::zoom_held() || crate::gfx_options::zoom_key() && ctx.keys_down.contains(&ctx.options.keys[KEY_INDEX].code)
}

/// `fov` divided by the zoom `divisor`; `fov` itself (the same bits) when the divisor is 1.
pub fn fov(fov: f32, divisor: f32) -> f32 {
    if divisor == 1.0 {
        fov
    } else {
        fov / divisor
    }
}

/// The factor on the mouse look for a zoom `divisor`: `1 / divisor`; exactly `1` for 1.
pub fn mouse_factor(divisor: f32) -> f32 {
    if divisor == 1.0 {
        1.0
    } else {
        1.0 / divisor
    }
}

/// One step of the glide: `current` towards `target` (both divisors, at least 1) over `dt` seconds at easing `speed`. Exponential in the
/// logarithm of the divisor, so a zoom in and a zoom out look alike and the result does not depend on how `dt` is cut into frames.
pub fn ease(current: f32, target: f32, dt: f32, speed: u8) -> f32 {
    let (cur, tgt) = (f64::from(current).ln(), f64::from(target).ln());
    let k = 1.0 - (-RATE_PER_SPEED * f64::from(speed) * f64::from(dt.max(0.0))).exp();
    let next = cur + (tgt - cur) * k;
    if (next - tgt).abs() < ARRIVED {
        target
    } else {
        next.exp() as f32
    }
}

/// The zoom of the game: the divisor now, whether the key is held, and the amount a wheel turn set for this zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomState {
    divisor: f32,
    held: bool,
    scroll: Option<f32>,
}

impl Default for ZoomState {
    fn default() -> Self {
        ZoomState { divisor: 1.0, held: false, scroll: None }
    }
}

impl ZoomState {
    /// The divisor the world's FOV and the mouse use now (1: not zoomed).
    pub fn divisor(&self) -> f32 {
        self.divisor
    }

    /// The key is held and the world is zoomed (or gliding in): what `zoom_hide` hides for.
    pub fn is_held(&self) -> bool {
        self.held
    }

    /// The amount of this zoom: what the wheel set, else the configured `zoom_amount`.
    pub fn amount(&self, configured: u8) -> f32 {
        self.scroll.unwrap_or(f32::from(configured))
    }

    /// The divisor the glide goes to: the amount while the key is held, 1 after (what [`ZoomState::frame`] aims at). LOD L5 plans the distant terrain's
    /// detail for it at once.
    #[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
    pub fn target(&self, o: &Options) -> f32 {
        if self.held {
            self.amount(o.amount)
        } else {
            1.0
        }
    }

    /// One frame: `held` says whether the zoom is asked for (the key down, no screen open), `dt` the real seconds since the last frame.
    /// Letting go forgets the amount a wheel turn set.
    pub fn frame(&mut self, held: bool, o: &Options, dt: f32) {
        self.held = held;
        if !held {
            self.scroll = None;
        }
        let target = if held { self.amount(o.amount) } else { 1.0 };
        self.divisor = if o.easing { ease(self.divisor, target, dt, o.speed) } else { target };
    }

    /// The divisor for the mouse look, between frames: the glide's while easing, else the target at once (the key just pressed turns slowly
    /// from the first movement, as the zoom did before easing existed).
    pub fn mouse_divisor(&self, held: bool, o: &Options) -> f32 {
        if o.easing {
            self.divisor
        } else if held {
            self.amount(o.amount)
        } else {
            1.0
        }
    }

    /// Wheel turns while zoomed: up zooms in, down out, a step each, within the range. Only this zoom remembers the result.
    pub fn scroll(&mut self, events: &[i32], configured: u8) {
        let (lo, hi) = (f32::from(AMOUNT_RANGE.0), f32::from(AMOUNT_RANGE.1));
        for &d in events {
            let step = if d > 0 { SCROLL_STEP } else { -SCROLL_STEP };
            self.scroll = Some((self.amount(configured) + step).clamp(lo, hi));
        }
    }
}

/// Where the wheel turns of a tick go: with the zoom key held and `zoom_scroll` on they set the zoom amount and the hotbar does not hear of
/// them; otherwise they are the hotbar's (vanilla).
pub fn route_wheel(state: &mut ZoomState, held: bool, o: &Options, events: &[i32], hotbar: impl FnOnce(&[i32])) {
    if held && o.scroll {
        state.scroll(events, o.amount);
    } else {
        hotbar(events);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o() -> Options {
        Options::default()
    }

    #[test]
    fn the_fov_is_divided_by_the_divisor_and_untouched_at_one() {
        for fov_in in [30.0f32, 70.0, 110.0] {
            assert_eq!(fov(fov_in, 1.0).to_bits(), fov_in.to_bits());
            assert_eq!(fov(fov_in, 4.0), fov_in / 4.0);
            assert_eq!(fov(fov_in, 10.0), fov_in / 10.0);
        }
        assert_eq!(fov(70.0, 4.0), 17.5);
    }

    #[test]
    fn the_mouse_turns_as_many_times_slower_as_the_divisor() {
        assert_eq!(mouse_factor(1.0).to_bits(), 1.0f32.to_bits());
        assert_eq!(mouse_factor(4.0), 0.25);
        let f = 0.7f32;
        assert_eq!((f * mouse_factor(1.0)).to_bits(), f.to_bits());
        assert_eq!(f * mouse_factor(4.0), 0.175);
    }

    #[test]
    fn the_defaults_are_todays_zoom() {
        let d = Options::default();
        assert_eq!((d.amount, d.easing, d.scroll, d.hide), (4, false, false, Hide::Nothing));
        let mut z = ZoomState::default();
        assert_eq!(z.divisor(), 1.0);
        z.frame(true, &d, 0.016);
        assert_eq!((z.divisor(), fov(70.0, z.divisor())), (4.0, 17.5));
        assert_eq!(z.mouse_divisor(true, &d), 4.0);
        z.frame(false, &d, 0.016);
        assert_eq!(z.divisor().to_bits(), 1.0f32.to_bits());
        assert_eq!(z.mouse_divisor(false, &d), 1.0);
    }

    /// LOD L5 reads the target: the amount from the press on (also while the glide is still under way), 1 from the release on.
    #[test]
    fn the_target_is_where_the_glide_goes() {
        let opt = Options { easing: true, ..o() };
        let mut z = ZoomState::default();
        assert_eq!(z.target(&opt), 1.0);
        z.frame(true, &opt, 1.0 / 60.0);
        assert!(z.divisor() < 4.0);
        assert_eq!(z.target(&opt), 4.0);
        z.scroll(&[1], opt.amount);
        assert_eq!(z.target(&opt), z.amount(opt.amount));
        z.frame(false, &opt, 1.0 / 60.0);
        assert!(z.divisor() > 1.0);
        assert_eq!(z.target(&opt), 1.0);
    }

    #[test]
    fn the_amount_is_the_options_without_easing() {
        let mut z = ZoomState::default();
        for amount in [2u8, 3, 7, 10] {
            let opt = Options { amount, ..o() };
            z.frame(true, &opt, 0.0);
            assert_eq!(z.divisor(), f32::from(amount));
        }
    }

    #[test]
    fn the_glide_rises_monotonically_to_the_target_and_falls_back() {
        let opt = Options { easing: true, ..o() };
        let mut z = ZoomState::default();
        let mut last = 1.0f32;
        let mut frames = 0;
        while z.divisor() != 4.0 {
            z.frame(true, &opt, 1.0 / 60.0);
            assert!(z.divisor() > last && z.divisor() <= 4.0, "{} after {last}", z.divisor());
            last = z.divisor();
            frames += 1;
            assert!(frames < 600, "never arrives");
        }
        // speed 5: a time constant of a tenth of a second, arrived (within 0.2 %) after two thirds of one
        assert!((30..50).contains(&frames), "{frames} frames");
        let mut frames = 0;
        while z.divisor() != 1.0 {
            z.frame(false, &opt, 1.0 / 60.0);
            assert!(z.divisor() < last && z.divisor() >= 1.0);
            last = z.divisor();
            frames += 1;
            assert!(frames < 600);
        }
        assert_eq!(z.divisor().to_bits(), 1.0f32.to_bits());
    }

    #[test]
    fn the_first_frame_of_the_glide_is_between_the_ends() {
        let opt = Options { easing: true, ..o() };
        let mut z = ZoomState::default();
        z.frame(true, &opt, 1.0 / 60.0);
        assert!(z.divisor() > 1.0 && z.divisor() < 4.0, "{}", z.divisor());
        // (no time passed: nothing moved)
        let mut z = ZoomState::default();
        z.frame(true, &opt, 0.0);
        assert_eq!(z.divisor(), 1.0);
    }

    #[test]
    fn the_glide_does_not_depend_on_the_frame_rate() {
        for speed in [1u8, 5, 10] {
            for total in [0.05f32, 0.2, 0.5] {
                let reference = ease(1.0, 4.0, total, speed);
                for frames in [2u32, 5, 30, 144] {
                    let mut d = 1.0f32;
                    for _ in 0..frames {
                        d = ease(d, 4.0, total / frames as f32, speed);
                    }
                    assert!((d - reference).abs() < 1e-3 * reference, "speed {speed} {total}s in {frames}: {d} vs {reference}");
                }
            }
        }
        // out as well
        let reference = ease(4.0, 1.0, 0.2, 5);
        let mut d = 4.0f32;
        for _ in 0..50 {
            d = ease(d, 1.0, 0.2 / 50.0, 5);
        }
        assert!((d - reference).abs() < 1e-3);
    }

    #[test]
    fn a_faster_speed_arrives_sooner_and_a_long_hitch_lands_on_the_target() {
        let mut last = 0.0;
        for speed in SPEED_RANGE.0..=SPEED_RANGE.1 {
            let d = ease(1.0, 4.0, 0.1, speed);
            assert!(d > last, "speed {speed}: {d} after {last}");
            last = d;
        }
        assert_eq!(ease(1.0, 4.0, 10.0, 1), 4.0);
        assert_eq!(ease(4.0, 1.0, 10.0, 1).to_bits(), 1.0f32.to_bits());
        // a negative step (a clock that went back) does not move it
        assert_eq!(ease(2.0, 4.0, -1.0, 5), 2.0);
    }

    #[test]
    fn the_wheel_sets_this_zoom_only_and_the_next_zoom_starts_at_the_option() {
        let opt = Options { scroll: true, ..o() };
        let mut z = ZoomState::default();
        z.frame(true, &opt, 0.016);
        z.scroll(&[120], opt.amount);
        z.frame(true, &opt, 0.016);
        assert_eq!(z.divisor(), 5.0);
        z.scroll(&[120, 120], opt.amount);
        z.frame(true, &opt, 0.016);
        assert_eq!(z.divisor(), 7.0);
        z.scroll(&[-120], opt.amount);
        z.frame(true, &opt, 0.016);
        assert_eq!(z.divisor(), 6.0);
        // let go: forgotten
        z.frame(false, &opt, 0.016);
        assert_eq!((z.divisor(), z.amount(opt.amount)), (1.0, 4.0));
        z.frame(true, &opt, 0.016);
        assert_eq!(z.divisor(), 4.0, "the next zoom starts at the configured amount");
    }

    #[test]
    fn the_wheel_stays_within_the_range() {
        let opt = Options { scroll: true, ..o() };
        let mut z = ZoomState::default();
        z.frame(true, &opt, 0.0);
        z.scroll(&[120; 40], opt.amount);
        z.frame(true, &opt, 0.0);
        assert_eq!(z.divisor(), 10.0);
        z.scroll(&[-120; 40], opt.amount);
        z.frame(true, &opt, 0.0);
        assert_eq!(z.divisor(), 2.0);
    }

    #[test]
    fn the_wheel_with_easing_glides_to_the_new_amount() {
        let opt = Options { scroll: true, easing: true, ..o() };
        let mut z = ZoomState::default();
        for _ in 0..120 {
            z.frame(true, &opt, 1.0 / 60.0);
        }
        assert_eq!(z.divisor(), 4.0);
        z.scroll(&[120], opt.amount);
        z.frame(true, &opt, 1.0 / 60.0);
        assert!(z.divisor() > 4.0 && z.divisor() < 5.0);
        // the mouse follows the picture
        assert_eq!(z.mouse_divisor(true, &opt), z.divisor());
    }

    #[test]
    fn the_hotbar_does_not_hear_the_wheel_while_zoomed_with_scroll_on() {
        let on = Options { scroll: true, ..o() };
        let mut z = ZoomState::default();
        let mut slot_turns = Vec::new();
        route_wheel(&mut z, true, &on, &[120, -120, 120], |e| slot_turns.extend_from_slice(e));
        assert!(slot_turns.is_empty(), "the hotbar got {slot_turns:?}");
        assert_eq!(z.amount(on.amount), 5.0);
        // not zoomed: the hotbar's, and the zoom amount is not touched
        let mut z = ZoomState::default();
        route_wheel(&mut z, false, &on, &[120, -120], |e| slot_turns.extend_from_slice(e));
        assert_eq!(slot_turns, [120, -120]);
        assert_eq!(z.amount(on.amount), 4.0);
        // scroll off (the default): the hotbar's even while zoomed, as before
        let mut z = ZoomState::default();
        slot_turns.clear();
        route_wheel(&mut z, true, &o(), &[120], |e| slot_turns.extend_from_slice(e));
        assert_eq!(slot_turns, [120]);
        assert_eq!(z.amount(4), 4.0);
    }

    #[test]
    fn the_mouse_without_easing_follows_the_key_at_once() {
        let z = ZoomState::default();
        assert_eq!(z.mouse_divisor(true, &o()), 4.0);
        assert_eq!(z.mouse_divisor(false, &o()), 1.0);
        let eased = Options { easing: true, ..o() };
        assert_eq!(z.mouse_divisor(true, &eased), 1.0, "the glide has not started");
    }

    #[test]
    fn zoom_hide_names_and_parts() {
        for (name, h, cross, hud) in [("nothing", Hide::Nothing, false, false), ("crosshair", Hide::Crosshair, true, false), ("hud", Hide::Hud, false, true), ("both", Hide::Both, true, true)] {
            assert_eq!(Hide::parse(name), Some(h));
            assert_eq!(h.key(), name);
            assert_eq!((h.crosshair(), h.hud()), (cross, hud));
        }
        assert_eq!(Hide::parse(" HUD "), Some(Hide::Hud));
        assert_eq!(Hide::parse("all"), None);
    }

    #[test]
    fn the_zoom_key_is_the_fifteenth_binding_and_c_by_default() {
        let dir = std::env::temp_dir().join(format!("mcr-zoom-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let o = crate::options::GameOptions::new(&dir);
        assert_eq!(o.keys.len(), crate::hires_shot::KEY_INDEX + 1);
        assert_eq!((o.keys[KEY_INDEX].name, o.keys[KEY_INDEX].code), ("key.zoom", 46));
    }
}
