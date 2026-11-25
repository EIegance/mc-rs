//! FADE-IN (not vanilla; Vulkan renderer only): distant (LOD) terrain pieces fade in instead of popping in.
//!
//! User 2026-11-25 (verbatim): "the dithering should be exclusively for LOD terrian not native terrain, cause it seems like random chunk updates make the game
//! redeitehr and load in random chuncks that typically would just insta refresh with no visisasble change". So the switch drives ONLY the LOD birth fade
//! (`lod_cfg`: `fade_in`, `lod_draw` -> `set_birth_fade`); real (native) chunks never dither or fade: not on a remesh, not on first load.
//!
//! Keys (Video > Details):
//! - `chunk_fade_in=on|off` (default on): the LOD birth fade. Read by `lod_cfg`, kept in this file's key list for the file order.
//! - `chunk_fade_time`: no longer used (it timed the real-chunk fade, removed); still parsed and written so an old file keeps its line.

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
    /// The fade seconds the native (real chunk) terrain gets: always 0, whatever the options say (user 2026-11-25: the Fade In switch is for LOD terrain only;
    /// the terrain pass of real chunks is the one it always was, bit for bit).
    pub fn native_seconds(self) -> f32 {
        0.0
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
        // real chunks never fade (on or off, any time): the switch is the LOD birth fade's
        assert_eq!(o.native_seconds(), 0.0);
        let (o, _) = opts(&[("chunk_fade_in", "on"), ("chunk_fade_time", "2.0")]);
        assert_eq!(o.native_seconds(), 0.0);
        let (o, _) = opts(&[("chunk_fade_in", "off"), ("chunk_fade_time", "2.0")]);
        assert_eq!(o.native_seconds(), 0.0);
    }

    #[test]
    fn the_time_is_kept_for_the_file_but_gives_real_chunks_no_fade() {
        let (o, w) = opts(&[("chunk_fade_in", "on"), ("chunk_fade_time", "1.5")]);
        assert_eq!((o.time_cs, o.native_seconds(), w.len()), (150, 0.0, 0));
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

    /// User 2026-11-25 (screenshot of the bug): a remesh of a section with leaves (the opaque / cut-out layer) and water (the translucent layer, colour and
    /// depth-only passes) must not dither or fade, and neither must a section's first load; the Fade In switch is the LOD's. Every real-terrain pass block
    /// stays the plain one (the shader's fade lanes are off), and the fade a section would get from any `first_drawn` is 1 (fully opaque).
    #[cfg(feature = "vulkan")]
    #[test]
    fn a_remesh_or_first_load_of_a_chunk_with_water_and_leaves_never_dithers_or_fades() {
        use render_vk::terrain::book::{Book, LayerShape};
        use render_vk::terrain::pass::{fade_amount, set_fade_lanes, uniform_bytes, Fog, FogMode, PassParams};
        const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        for on in ["on", "off"] {
            let (o, _) = opts(&[("chunk_fade_in", on)]);
            let secs = o.native_seconds();
            assert_eq!(secs, 0.0);
            // first load at t = 10, a remesh (block / light update) at t = 500, a section made new at t = 900: none of them is see-through
            let mut book = Book::new();
            let key = (1, 2, 3);
            let counts = [Some(8), Some(8)]; // leaves + water: both layers
            let first = book.insert(key, 0, counts, [LayerShape::default(); 2], book.first_drawn_for(key, 10.0), 1);
            let remesh = book.insert(key, 0, counts, [LayerShape::default(); 2], book.first_drawn_for(key, 500.0), 2);
            let fresh = book.insert((9, 9, 9), 0, counts, [LayerShape::default(); 2], book.first_drawn_for((9, 9, 9), 900.0), 3);
            for (slot, now) in [(first.slot, 10.0), (remesh.slot, 500.0), (fresh.slot, 900.0)] {
                let fd = book.section(slot).unwrap().first_drawn;
                for dt in [0.0, 0.05, 0.3] {
                    assert_eq!(fade_amount(now + dt, fd, secs), 1.0, "{on}: no fade at {now} + {dt}");
                }
            }
            // every pass of the real terrain: opaque / cut-out, the depth-only translucent pass, the blended translucent pass
            for (layer, depth_only) in [(0, false), (1, true), (1, false)] {
                let p = PassParams {
                    layer,
                    depth_only,
                    cam: (0.0, 0.0, 0.0),
                    proj: IDENTITY,
                    model_view: IDENTITY,
                    fog: Fog { mode: FogMode::Off, start: 0.0, end: 0.0, density: 0.0, color: [0.0; 3], radial: false },
                    alpha_ref: 0.1,
                    lightmap: [0; 256],
                };
                let plain = uniform_bytes(&p);
                let mut block = plain;
                set_fade_lanes(&mut block, secs, 500.0, layer == 1 && !depth_only);
                assert_eq!(block, plain, "{on}: layer {layer} depth_only {depth_only} keeps the plain pass block");
            }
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
