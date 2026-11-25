//! FADE-IN (not vanilla; Vulkan renderer only): newly loaded terrain sections fade in from see-through to opaque over a short time instead of popping in.
//!
//! Keys (Video > Details; user 2026-11-25: one "Fade In" switch for these sections and for distant terrain, on by default; off, the terrain pass is the one it always was, bit for bit):
//! - `chunk_fade_in=on|off` (default on).
//! - `chunk_fade_time=0.2..2.0` seconds (default 0.6); the opacity is a smoothstep from 0 to 1 (no colour shift: the opaque layers are dithered away in
//!   proportion, the translucent layer's alpha is scaled).
//!
//! The renderer keeps, per terrain section, the time it was first made drawable (`render_vk::terrain` book): a rebuild of a section already there (a block
//! change) keeps that time, so it never fades again; sections made at the same time fade together.

use crate::gfx_options::parse_bool;

/// The keys in the order of the file (the tests pin the file order with it).
#[cfg_attr(not(test), allow(dead_code))]
pub const KEYS: &[&str] = &["chunk_fade_in", "chunk_fade_time"];

/// `chunk_fade_time` in hundredths of a second: the range and the default.
pub const TIME_RANGE_CS: (u16, u16) = (20, 200);
pub const DEFAULT_TIME_CS: u16 = 60;

/// The options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FadeOptions {
    pub on: bool,
    /// Hundredths of a second.
    pub time_cs: u16,
}

impl Default for FadeOptions {
    fn default() -> Self {
        Self { on: true, time_cs: DEFAULT_TIME_CS }
    }
}

// (read by the Vulkan backend only)
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
impl FadeOptions {
    /// The fade time in seconds for the renderer: 0 while the option is off (the renderer's "no fade").
    pub fn seconds(self) -> f32 {
        if self.on { f32::from(self.time_cs) / 100.0 } else { 0.0 }
    }
}

/// `chunk_fade_time` as hundredths of a second: `0.6`, `1`, `2.0`, `0.25` (a trailing `s` is fine).
fn parse_time(v: &str) -> Option<u16> {
    let x: f32 = v.trim().trim_end_matches('s').trim().parse().ok()?;
    if !x.is_finite() {
        return None;
    }
    let cs = (x * 100.0).round();
    (cs >= f32::from(TIME_RANGE_CS.0) && cs <= f32::from(TIME_RANGE_CS.1)).then_some(cs as u16)
}

/// The text of a time: `0.6`, `1.0`, `0.25`.
pub fn time_text(cs: u16) -> String {
    if cs.is_multiple_of(10) { format!("{}.{}", cs / 100, (cs % 100) / 10) } else { format!("{}.{:02}", cs / 100, cs % 100) }
}

/// The options from the file / environment values: a bad value warns once and keeps the default.
pub fn resolve(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> FadeOptions {
    let mut o = FadeOptions::default();
    if let Some(v) = value("chunk_fade_in") {
        match parse_bool(&v) {
            Some(b) => o.on = b,
            None => warnings.push(format!("chunk_fade_in '{v}' is not on or off, using on")),
        }
    }
    if let Some(v) = value("chunk_fade_time") {
        match parse_time(&v) {
            Some(cs) => o.time_cs = cs,
            None => warnings.push(format!("chunk_fade_time '{v}' is not 0.2 to 2.0, using 0.6")),
        }
    }
    o
}

/// The file's text of every key, in the order of [`KEYS`].
pub fn entries(o: &FadeOptions) -> Vec<(String, String)> {
    let onoff = |b: bool| if b { "on" } else { "off" }.to_string();
    vec![
        ("chunk_fade_in".into(), onoff(o.on)),
        ("chunk_fade_time".into(), time_text(o.time_cs)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(lines: &[(&str, &str)]) -> (FadeOptions, Vec<String>) {
        let mut w = Vec::new();
        let o = resolve(&|k| lines.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()), &mut w);
        (o, w)
    }

    #[test]
    fn the_default_is_on_and_off_asks_the_renderer_for_no_fade() {
        let (o, w) = opts(&[]);
        assert_eq!((o, w.len()), (FadeOptions { on: true, time_cs: 60 }, 0));
        assert_eq!(o.seconds(), 0.6);
        // off asks for no fade whatever the time says
        let (o, _) = opts(&[("chunk_fade_in", "off"), ("chunk_fade_time", "2.0")]);
        assert_eq!(o.seconds(), 0.0);
    }

    #[test]
    fn on_gives_the_time_in_seconds() {
        let (o, w) = opts(&[("chunk_fade_in", "on"), ("chunk_fade_time", "1.5")]);
        assert_eq!((o.seconds(), w.len()), (1.5, 0));
    }

    #[test]
    fn a_bad_value_warns_and_keeps_the_default() {
        for bad in ["0.1", "2.5", "fast", "nan", "-1", ""] {
            let (o, w) = opts(&[("chunk_fade_time", bad)]);
            assert_eq!((o.time_cs, w.len()), (60, 1), "{bad:?}");
        }
        let (o, w) = opts(&[("chunk_fade_in", "maybe")]);
        assert_eq!((o.on, w.len()), (true, 1));
        for (good, cs) in [("0.2", 20), ("2", 200), ("2.0s", 200), ("0.25", 25), ("0.6", 60)] {
            assert_eq!(opts(&[("chunk_fade_time", good)]).0.time_cs, cs, "{good}");
        }
    }

    #[test]
    fn the_time_text_round_trips() {
        for cs in [20u16, 25, 60, 100, 150, 200] {
            assert_eq!(parse_time(&time_text(cs)), Some(cs));
        }
        assert_eq!((time_text(60), time_text(100), time_text(25)), ("0.6".to_string(), "1.0".to_string(), "0.25".to_string()));
    }
}
