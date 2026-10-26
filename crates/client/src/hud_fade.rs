//! HUD-FADE (not vanilla; OLED burn-in): separate opacity for the hotbar, the status bars, the crosshair and the chat, and an optional idle fade
//! that lets the hotbar, the status bars and the crosshair fade out when nothing about them changes.
//!
//! Keys (all at their vanilla value by default: 100 %, no fade; then `render_hud` takes its vanilla path, no GL call differs):
//! - `hud_opacity_hotbar`, `hud_opacity_status` (hearts, food, armour, air, the experience bar and its level), `hud_opacity_crosshair`,
//!   `hud_opacity_chat` = `0..100` (per cent). `hud_opacity_link=on` moves the four together (the edit of one sets the others, see
//!   [`linked_edits`]).
//! - `hud_fade=on|off` (default off), `hud_fade_delay=1..60` (seconds a part stays unchanged before it starts to fade, default 10),
//!   `hud_fade_time=1..10` (seconds the fade takes, default 2).
//!
//! A part's *fingerprint* is what it shows (the hotbar: the nine stacks and the selected slot; the status bars: health, blink, food, armour,
//! air while under water, experience, the effects that colour them, a mount's health; the crosshair: the block it is on and the swing of the
//! arm). A part whose fingerprint changed is fully back at once and its timer restarts. The chat keeps its vanilla timing (vanilla fades
//! it by itself); only its opacity slider acts on it.

use crate::gfx_options::{parse_bool, parse_percent, parse_ranged};

/// The keys in the order of the file (the tests pin the file order with it).
#[cfg_attr(not(test), allow(dead_code))]
pub const KEYS: [&str; 8] = [
    "hud_opacity_link",
    "hud_opacity_hotbar",
    "hud_opacity_status",
    "hud_opacity_crosshair",
    "hud_opacity_chat",
    "hud_fade",
    "hud_fade_delay",
    "hud_fade_time",
];

/// The four opacity keys a link moves together.
pub const OPACITY_KEYS: [&str; 4] = ["hud_opacity_hotbar", "hud_opacity_status", "hud_opacity_crosshair", "hud_opacity_chat"];

/// `hud_fade_delay` in seconds: the range and the default.
pub const DELAY_RANGE: (u8, u8) = (1, 60);
pub const DEFAULT_DELAY: u8 = 10;
/// `hud_fade_time` in seconds: the range and the default.
pub const FADE_RANGE: (u8, u8) = (1, 10);
pub const DEFAULT_FADE: u8 = 2;

/// The options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HudOptions {
    pub link: bool,
    pub hotbar: u8,
    pub status: u8,
    pub crosshair: u8,
    pub chat: u8,
    pub fade: bool,
    pub delay: u8,
    pub fade_time: u8,
}

impl Default for HudOptions {
    fn default() -> Self {
        Self { link: false, hotbar: 100, status: 100, crosshair: 100, chat: 100, fade: false, delay: DEFAULT_DELAY, fade_time: DEFAULT_FADE }
    }
}

impl HudOptions {
    /// Every opacity is 100 % and the fade is off: the HUD is vanilla's, nothing is changed.
    pub fn is_vanilla(&self) -> bool {
        !self.fade && self.hotbar == 100 && self.status == 100 && self.crosshair == 100
    }

    fn opacity(&self, part: Part) -> f32 {
        let pct = match part {
            Part::Hotbar => self.hotbar,
            Part::Status => self.status,
            Part::Crosshair => self.crosshair,
        };
        pct as f32 / 100.0
    }
}

/// The options from the file / environment values: a bad value warns once and keeps the default.
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> HudOptions {
    let mut o = HudOptions::default();
    for (key, slot) in [("hud_opacity_link", &mut o.link), ("hud_fade", &mut o.fade)] {
        if let Some(v) = value(key) {
            match parse_bool(&v) {
                Some(b) => *slot = b,
                None => warnings.push(format!("{key} '{v}' is not on or off, using off")),
            }
        }
    }
    for (key, slot) in OPACITY_KEYS.iter().zip([&mut o.hotbar, &mut o.status, &mut o.crosshair, &mut o.chat]) {
        if let Some(v) = value(key) {
            match parse_percent(&v) {
                Some(p) => *slot = p,
                None => warnings.push(format!("{key} '{v}' is not 0 to 100, using 100")),
            }
        }
    }
    if let Some(v) = value("hud_fade_delay") {
        match parse_ranged(&v, DELAY_RANGE.0, DELAY_RANGE.1, 's') {
            Some(n) => o.delay = n,
            None => warnings.push(format!("hud_fade_delay '{v}' is not {} to {}, using {DEFAULT_DELAY}", DELAY_RANGE.0, DELAY_RANGE.1)),
        }
    }
    if let Some(v) = value("hud_fade_time") {
        match parse_ranged(&v, FADE_RANGE.0, FADE_RANGE.1, 's') {
            Some(n) => o.fade_time = n,
            None => warnings.push(format!("hud_fade_time '{v}' is not {} to {}, using {DEFAULT_FADE}", FADE_RANGE.0, FADE_RANGE.1)),
        }
    }
    o
}

/// The file's text of every key, in the order of [`KEYS`].
pub fn entries(o: &HudOptions) -> Vec<(String, String)> {
    let onoff = |b: bool| if b { "on" } else { "off" }.to_string();
    vec![
        ("hud_opacity_link".into(), onoff(o.link)),
        ("hud_opacity_hotbar".into(), o.hotbar.to_string()),
        ("hud_opacity_status".into(), o.status.to_string()),
        ("hud_opacity_crosshair".into(), o.crosshair.to_string()),
        ("hud_opacity_chat".into(), o.chat.to_string()),
        ("hud_fade".into(), onoff(o.fade)),
        ("hud_fade_delay".into(), o.delay.to_string()),
        ("hud_fade_time".into(), o.fade_time.to_string()),
    ]
}

/// The edits an edit of `key` makes with the link on: an opacity key moves the other three to the same word. Empty for any other key or with
/// the link off.
pub fn linked_edits(link: bool, key: &str, value: Option<&str>) -> Vec<(&'static str, Option<String>)> {
    if !link || !OPACITY_KEYS.contains(&key) {
        return Vec::new();
    }
    OPACITY_KEYS.iter().filter(|k| **k != key).map(|k| (*k, value.map(str::to_string))).collect()
}

// ---- the idle fade -----------------------------------------------------------------------------------------------------------------------

/// The parts that fade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Hotbar,
    Status,
    Crosshair,
}

const PARTS: [Part; 3] = [Part::Hotbar, Part::Status, Part::Crosshair];

/// What each part shows now, as three numbers: two frames with the same fingerprint show the same part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fingerprints {
    pub hotbar: u64,
    pub status: u64,
    pub crosshair: u64,
}

/// An FNV-style fold of whole numbers into a fingerprint.
#[derive(Clone, Copy, Debug)]
pub struct Fp(u64);

impl Default for Fp {
    fn default() -> Self {
        Fp(0xcbf2_9ce4_8422_2325)
    }
}

impl Fp {
    pub fn mix(mut self, v: i64) -> Fp {
        for b in v.to_le_bytes() {
            self.0 = (self.0 ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        self
    }

    pub fn mix_f32(self, v: f32) -> Fp {
        self.mix(v.to_bits() as i64)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

/// The timers of the three parts. The time is the client's tick counter (`gui_ticks`), so a paused game does not fade and a time that goes
/// back (a new world, a reconnect) starts over with everything shown.
#[derive(Clone, Debug, Default)]
pub struct Fade {
    last: Option<Fingerprints>,
    changed: [i32; 3],
    seen: i32,
}

impl Fade {
    /// Everything shown again, as if just seen. (`observe` does the same by itself when the tick counter goes back: a new world, a reconnect.)
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn reset(&mut self) {
        *self = Fade::default();
    }

    /// One frame: the parts whose fingerprint differs from the last frame's restart their timers at `tick`.
    pub fn observe(&mut self, now: Fingerprints, tick: i32) {
        if tick < self.seen {
            self.last = None;
        }
        self.seen = tick;
        match self.last {
            None => self.changed = [tick; 3],
            Some(prev) => {
                for (i, (a, b)) in [(prev.hotbar, now.hotbar), (prev.status, now.status), (prev.crosshair, now.crosshair)].into_iter().enumerate() {
                    if a != b {
                        self.changed[i] = tick;
                    }
                }
            }
        }
        self.last = Some(now);
    }

    /// Pins every timer so the parts have been idle for `idle` ticks (a `hudstate=idle:<ticks>` scene).
    pub fn pin_idle(&mut self, tick: i32, idle: i32) {
        self.changed = [tick - idle; 3];
    }

    /// How visible the idle fade leaves a part: 1 while it changed less than `delay` seconds ago, then falling linearly to 0 over `fade_time`
    /// seconds (`partial` is the tick fraction of the frame, so the fade is smooth).
    pub fn factor(&self, part: Part, tick: i32, partial: f32, o: &HudOptions) -> f32 {
        if !o.fade {
            return 1.0;
        }
        let since = (tick - self.changed[part as usize]).max(0) as f32 + partial.clamp(0.0, 1.0);
        let (delay, span) = (o.delay as f32 * 20.0, o.fade_time as f32 * 20.0);
        if since <= delay {
            1.0
        } else {
            (1.0 - (since - delay) / span).clamp(0.0, 1.0)
        }
    }

    /// The alpha a part is drawn with: its opacity option times the idle fade. Exactly 1.0 with the vanilla options.
    pub fn alpha(&self, part: Part, tick: i32, partial: f32, o: &HudOptions) -> f32 {
        o.opacity(part) * self.factor(part, tick, partial, o)
    }

    /// The alphas of the hotbar, the status bars and the crosshair.
    pub fn alphas(&self, tick: i32, partial: f32, o: &HudOptions) -> [f32; 3] {
        PARTS.map(|p| self.alpha(p, tick, partial, o))
    }
}

/// The chat's opacity (`ChatGui.render`'s `opacity`) scaled by the HUD page's chat slider; `base` itself at 100 %, so the vanilla chat is untouched.
pub fn chat_opacity(base: f32, pct: u8) -> f32 {
    if pct < 100 {
        base * (pct as f32 / 100.0)
    } else {
        base
    }
}

/// An alpha as the 0..255 byte the font and the tesselator take.
pub fn alpha_byte(a: f32) -> i32 {
    (a.clamp(0.0, 1.0) * 255.0 + 0.5) as i32
}

/// Below this alpha (a byte of 3 or less) the font would draw the text opaque or nothing: a part that faint is left out.
pub fn is_invisible(a: f32) -> bool {
    alpha_byte(a) < 4
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fp(h: u64, s: u64, c: u64) -> Fingerprints {
        Fingerprints { hotbar: h, status: s, crosshair: c }
    }

    fn fading(delay: u8, time: u8) -> HudOptions {
        HudOptions { fade: true, delay, fade_time: time, ..HudOptions::default() }
    }

    fn value<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| pairs.iter().find(|(key, _)| *key == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn the_defaults_are_vanilla_and_the_alpha_is_exactly_one() {
        let o = HudOptions::default();
        assert!(o.is_vanilla());
        let mut f = Fade::default();
        f.observe(fp(1, 2, 3), 0);
        // however long nothing changes, the vanilla options leave every alpha at 1.0
        assert_eq!(f.alphas(100_000, 0.5, &o), [1.0, 1.0, 1.0]);
        assert!(!HudOptions { fade: true, ..o }.is_vanilla());
        assert!(!HudOptions { hotbar: 99, ..o }.is_vanilla());
        // the chat slider alone is not a change of these three parts (the chat draws itself)
        assert!(HudOptions { chat: 40, ..o }.is_vanilla());
    }

    #[test]
    fn a_part_is_full_for_the_delay_then_fades_linearly() {
        let o = fading(5, 2);
        let mut f = Fade::default();
        f.observe(fp(1, 1, 1), 0);
        assert_eq!(f.factor(Part::Hotbar, 99, 0.0, &o), 1.0);
        assert_eq!(f.factor(Part::Hotbar, 100, 0.0, &o), 1.0, "the delay itself is still full");
        // half of the 40 fade ticks after the 100 delay ticks
        assert!((f.factor(Part::Hotbar, 120, 0.0, &o) - 0.5).abs() < 1e-6);
        assert!((f.factor(Part::Hotbar, 110, 0.5, &o) - 0.7375).abs() < 1e-6, "the partial tick makes it smooth");
        assert_eq!(f.factor(Part::Hotbar, 140, 0.0, &o), 0.0);
        assert_eq!(f.factor(Part::Hotbar, 5000, 0.9, &o), 0.0, "it stays gone");
    }

    #[test]
    fn a_change_brings_only_that_part_back_at_once() {
        let o = fading(1, 1);
        let mut f = Fade::default();
        f.observe(fp(1, 1, 1), 0);
        f.observe(fp(1, 1, 1), 100);
        assert_eq!(f.alphas(100, 0.0, &o), [0.0, 0.0, 0.0]);
        // the health changed: the status bars are back at full, the others stay faded
        f.observe(fp(1, 2, 1), 101);
        assert_eq!(f.alphas(101, 0.0, &o), [0.0, 1.0, 0.0]);
        // ... and it fades again after its own delay
        assert_eq!(f.factor(Part::Status, 121, 0.0, &o), 1.0);
        assert!((f.factor(Part::Status, 131, 0.0, &o) - 0.5).abs() < 1e-6);
        f.observe(fp(7, 2, 9), 150);
        assert_eq!(f.alphas(150, 0.0, &o), [1.0, 0.0, 1.0]);
    }

    #[test]
    fn the_opacity_multiplies_the_fade() {
        let o = HudOptions { hotbar: 50, status: 80, fade: true, delay: 1, fade_time: 2, ..HudOptions::default() };
        let mut f = Fade::default();
        f.observe(fp(1, 1, 1), 0);
        assert_eq!(f.alphas(10, 0.0, &o), [0.5, 0.8, 1.0]);
        // 20 delay ticks + 20 of the 40 fade ticks
        let a = f.alphas(40, 0.0, &o);
        assert!((a[0] - 0.25).abs() < 1e-6 && (a[1] - 0.4).abs() < 1e-6 && (a[2] - 0.5).abs() < 1e-6, "{a:?}");
        // without the fade only the opacity acts
        let o = HudOptions { fade: false, ..o };
        assert_eq!(f.alphas(10_000, 0.0, &o), [0.5, 0.8, 1.0]);
    }

    #[test]
    fn time_going_back_shows_everything_again() {
        let o = fading(1, 1);
        let mut f = Fade::default();
        f.observe(fp(1, 1, 1), 500);
        f.observe(fp(1, 1, 1), 900);
        assert_eq!(f.alphas(900, 0.0, &o), [0.0, 0.0, 0.0]);
        // a new world: the tick counter starts again
        f.observe(fp(1, 1, 1), 3);
        assert_eq!(f.alphas(3, 0.0, &o), [1.0, 1.0, 1.0]);
        // a reset (dimension change, disconnect) does the same
        f.observe(fp(1, 1, 1), 400);
        assert_eq!(f.alphas(400, 0.0, &o), [0.0, 0.0, 0.0]);
        f.reset();
        f.observe(fp(1, 1, 1), 401);
        assert_eq!(f.alphas(401, 0.0, &o), [1.0, 1.0, 1.0]);
    }

    #[test]
    fn nothing_observed_yet_is_shown_and_a_pinned_idle_time_is_exact() {
        let o = fading(2, 2);
        let f = Fade::default();
        assert_eq!(f.alphas(0, 0.0, &o), [1.0, 1.0, 1.0]);
        let mut f = Fade::default();
        f.observe(fp(1, 1, 1), 100);
        f.pin_idle(100, 60);
        // 60 ticks idle, a delay of 40 and a fade of 40: halfway
        assert!((f.factor(Part::Crosshair, 100, 0.0, &o) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn fingerprints_tell_stacks_and_numbers_apart() {
        let a = Fp::default().mix(1).mix(2).get();
        assert_ne!(a, Fp::default().mix(2).mix(1).get());
        assert_ne!(a, Fp::default().mix(1).get());
        assert_eq!(a, Fp::default().mix(1).mix(2).get());
        assert_ne!(Fp::default().mix_f32(0.5).get(), Fp::default().mix_f32(0.25).get());
    }

    #[test]
    fn the_keys_parse_with_a_warning_for_a_bad_value() {
        let mut w = Vec::new();
        let o = resolve(&value(&[("hud_opacity_hotbar", "40"), ("hud_opacity_chat", "25%"), ("hud_fade", "on"), ("hud_fade_delay", "30s"), ("hud_fade_time", "4"), ("hud_opacity_link", "yes")]), &mut w);
        assert_eq!(o, HudOptions { link: true, hotbar: 40, chat: 25, fade: true, delay: 30, fade_time: 4, ..HudOptions::default() });
        assert!(w.is_empty(), "{w:?}");
        for (k, bad) in [("hud_opacity_status", "101"), ("hud_opacity_crosshair", "x"), ("hud_fade", "maybe"), ("hud_fade_delay", "0"), ("hud_fade_delay", "61"), ("hud_fade_time", "11"), ("hud_opacity_link", "2")] {
            let mut w = Vec::new();
            let o = resolve(&value(&[(k, bad)]), &mut w);
            assert_eq!((o, w.len()), (HudOptions::default(), 1), "{k}={bad}");
            assert!(w[0].contains(k), "{w:?}");
        }
    }

    #[test]
    fn the_entries_follow_the_keys() {
        let e = entries(&HudOptions::default());
        assert_eq!(e.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), KEYS);
        assert_eq!(e[1].1, "100");
        let back = resolve(&|k| e.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()), &mut Vec::new());
        assert_eq!(back, HudOptions::default());
    }

    #[test]
    fn the_link_moves_the_other_three_and_only_with_the_link_on() {
        let edits = linked_edits(true, "hud_opacity_status", Some("35"));
        assert_eq!(edits.len(), 3);
        assert!(edits.iter().all(|(k, v)| *k != "hud_opacity_status" && v.as_deref() == Some("35")));
        assert!(linked_edits(false, "hud_opacity_status", Some("35")).is_empty());
        assert!(linked_edits(true, "hud_fade", Some("on")).is_empty());
        assert!(linked_edits(true, "hud_opacity_link", Some("on")).is_empty());
    }

    #[test]
    fn the_chat_slider_scales_the_chat_alpha_and_leaves_its_timing_alone() {
        assert_eq!(chat_opacity(0.55, 100), 0.55);
        assert_eq!(chat_opacity(1.0, 50), 0.5);
        assert_eq!(chat_opacity(1.0, 0), 0.0);
        // a new line (age 0) at slider 50 % is half as opaque; the vanilla timing (full for 180 ticks, gone at 200) is the same
        use crate::chat::line_alpha;
        assert_eq!(line_alpha(0, false, chat_opacity(1.0, 50)), Some(127));
        assert_eq!(line_alpha(179, false, chat_opacity(1.0, 50)), Some(127));
        assert_eq!(line_alpha(200, false, chat_opacity(1.0, 50)), None);
        assert_eq!(line_alpha(0, true, chat_opacity(1.0, 50)), Some(127), "the open chat is scaled too");
    }

    #[test]
    fn faint_parts_are_left_out_and_the_byte_rounds() {
        assert_eq!((alpha_byte(1.0), alpha_byte(0.5), alpha_byte(0.0), alpha_byte(2.0)), (255, 128, 0, 255));
        assert!(is_invisible(0.0) && is_invisible(0.01) && !is_invisible(0.5));
    }
}
