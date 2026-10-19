//! The Rust client's graphics options file (client performance / Vulkan track, decision D6; **not vanilla**, an extension).
//!
//! The launcher writes `<game dir>/rust-graphics.txt` (`key=value` lines, `#` starts a comment) before each Rust launch and passes
//! `--graphics <path>` (or sets `MC_GRAPHICS`). Every key can be overridden by the environment variable `MC_GFX_<KEY>` (upper case),
//! which wins over the file: for tests and benches. A missing file or key takes the default; an unknown key or an unusable value gets
//! one warning on stderr. The options are read once, at the first use (`init_from_args` at start-up).
//!
//! Keys (the defaults keep the vanilla look):
//! - `renderer=gl`: the only renderer there is; anything else warns and falls back to `gl`.
//! - `particle_culling=on`: a particle whose billboard lies wholly outside the view frustum is not built (changes no pixel).
//! - `rod_fix`: the fishing line leaves the rod's tip as drawn, not vanilla's approximate place (`rod_fix.rs`). Default `off` with the `gl` renderer
//!   (exactly vanilla), `on` with `vulkan` ([`default_rod_fix`]).
//! - `fog_scale=1`, `sky`, `stars`, `sun_moon`, `clouds`, `animated_textures`, `name_tags`, `beacon_beam`, `fps_overlay` (VK-D, the "Details" block at
//!   the end of this file): detail toggles, all vanilla by default except the Rust-only `fps_overlay` (off).
//!
//! The boolean keys can also be switched while the client runs ([`set_bool`]): `MC_GFX_DIFF` / `MC_GFX_BENCH` draw a frame with a key
//! off and on and compare them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;

/// The boolean keys, in the order of [`LIVE`]. The second field is the default.
pub const BOOL_KEYS: [(&str, bool); 2] = [("particle_culling", true), ("rod_fix", false)];

/// Every key the file knows (the booleans and `renderer`).
const KNOWN_KEYS: [&str; 3] = ["renderer", "particle_culling", "rod_fix"];

/// The parsed options, as read at start-up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GfxOptions {
    /// `renderer`: always `gl` for now.
    pub renderer: String,
    /// `particle_culling`.
    pub particle_culling: bool,
    /// `rod_fix` (the default follows `renderer`).
    pub rod_fix: bool,
    /// The "Details" toggles (VK-D).
    pub details: Details,
}

impl Default for GfxOptions {
    fn default() -> Self {
        Self { renderer: "gl".into(), particle_culling: true, rod_fix: default_rod_fix("gl"), details: Details::default() }
    }
}

/// The default of `rod_fix` for a renderer: off in the vanilla-exact GL renderer, on in the Vulkan one (decision Q2 of the track).
pub fn default_rod_fix(renderer: &str) -> bool {
    renderer == "vulkan"
}

/// The live values of the boolean keys (what the render code reads); seeded from the parsed options, changed by [`set_bool`].
static LIVE: [AtomicBool; BOOL_KEYS.len()] = [const { AtomicBool::new(true) }, const { AtomicBool::new(false) }];
static OPTIONS: OnceLock<GfxOptions> = OnceLock::new();

/// A boolean value: `on` / `off`, `true` / `false`, `1` / `0`, `yes` / `no`, any case.
pub fn parse_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Some(true),
        "off" | "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

/// The `key=value` lines of an options file: keys lower-cased, values trimmed, blank lines and `#` comments skipped, the last
/// duplicate wins. A line without `=` is reported (as a warning).
pub fn parse_file(text: &str, warnings: &mut Vec<String>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_once('=') {
            Some((k, v)) => {
                map.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
            None => warnings.push(format!("the line '{line}' is not key=value")),
        }
    }
    map
}

/// The options of a file's `key=value` map with `env` (the `MC_GFX_<KEY>` variables) over it. Warnings (an unknown key, a bad value)
/// are appended to `warnings`, one per cause.
pub fn resolve(file: &HashMap<String, String>, env: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> GfxOptions {
    let mut keys: Vec<&String> = file.keys().collect();
    keys.sort();
    for k in keys {
        if !KNOWN_KEYS.contains(&k.as_str()) && !is_detail_key(k) {
            warnings.push(format!("unknown key '{k}' in the options file"));
        }
    }
    // (the environment wins over the file)
    let value = |key: &str| env(&format!("MC_GFX_{}", key.to_ascii_uppercase())).or_else(|| file.get(key).cloned());
    let mut o = GfxOptions::default();
    if let Some(v) = value("renderer") {
        let v = v.trim().to_ascii_lowercase();
        if v == "gl" {
            o.renderer = v;
        } else {
            warnings.push(format!("renderer '{v}' is not available, using gl"));
        }
    }
    if let Some(v) = value("particle_culling") {
        match parse_bool(&v) {
            Some(b) => o.particle_culling = b,
            None => warnings.push(format!("particle_culling '{v}' is not on or off, using on")),
        }
    }
    // (the default of `rod_fix` follows the renderer chosen above)
    o.rod_fix = default_rod_fix(&o.renderer);
    if let Some(v) = value("rod_fix") {
        match parse_bool(&v) {
            Some(b) => o.rod_fix = b,
            None => warnings.push(format!("rod_fix '{v}' is not on or off, using {}", if o.rod_fix { "on" } else { "off" })),
        }
    }
    o.details = resolve_details(&value, warnings);
    o
}

/// Reads the options from `path` (`None` or an unreadable file: no file) and the real environment.
pub fn load(path: Option<&std::path::Path>) -> GfxOptions {
    let mut warnings = Vec::new();
    let text = match path {
        Some(p) => match std::fs::read_to_string(p) {
            Ok(t) => t,
            Err(e) => {
                if p.exists() {
                    warnings.push(format!("{}: {e}", p.display()));
                }
                String::new()
            }
        },
        None => String::new(),
    };
    let file = parse_file(&text, &mut warnings);
    let o = resolve(&file, &|name| std::env::var(name).ok(), &mut warnings);
    for w in warnings {
        eprintln!("[client] graphics options: {w}");
    }
    o
}

/// The options file named by `--graphics <path>` or `MC_GRAPHICS` (the flag wins).
pub fn path_from(args: &[String], env: Option<&str>) -> Option<std::path::PathBuf> {
    let flag = args.iter().position(|a| a == "--graphics").and_then(|i| args.get(i + 1));
    flag.map(std::path::PathBuf::from).or_else(|| env.filter(|v| !v.is_empty()).map(std::path::PathBuf::from))
}

/// The live values of the boolean keys take the options'.
fn seed_live(o: &GfxOptions) {
    LIVE[0].store(o.particle_culling, Ordering::Relaxed);
    LIVE[1].store(o.rod_fix, Ordering::Relaxed);
    seed_details(&o.details);
}

fn install(o: GfxOptions) -> &'static GfxOptions {
    OPTIONS.get_or_init(|| {
        seed_live(&o);
        o
    })
}

/// Reads the options once, at start-up, from the command line and the environment.
pub fn init_from_args(args: &[String]) -> &'static GfxOptions {
    let path = path_from(args, std::env::var("MC_GRAPHICS").ok().as_deref());
    install(load(path.as_deref()))
}

/// The options as read at start-up (the file named by `MC_GRAPHICS` if `init_from_args` was not called).
pub fn get() -> &'static GfxOptions {
    OPTIONS.get().unwrap_or_else(|| {
        let path = path_from(&[], std::env::var("MC_GRAPHICS").ok().as_deref());
        install(load(path.as_deref()))
    })
}

/// Whether particle frustum culling is on (the live value).
pub fn particle_culling() -> bool {
    get();
    LIVE[0].load(Ordering::Relaxed)
}

/// Whether the fishing-line fix is on (the live value).
pub fn rod_fix() -> bool {
    get();
    LIVE[1].load(Ordering::Relaxed)
}

/// The index of a boolean key.
fn bool_index(key: &str) -> Option<usize> {
    BOOL_KEYS.iter().position(|(k, _)| *k == key)
}

/// Sets a boolean key while the client runs (the diff / bench harness). Returns false for a key that is not a boolean key.
pub fn set_bool(key: &str, value: bool) -> bool {
    get();
    match bool_index(key) {
        Some(i) => {
            LIVE[i].store(value, Ordering::Relaxed);
            true
        }
        None => set_detail(key, value),
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// VK-D: the "Details" toggles (a separate block; docs/decisions/pending/vk-d-details.md). Client-side drawing only: a switched-off feature
// is skipped (its work too), no Random stream and no game state depends on any of them. The defaults draw vanilla's frame.
// ---------------------------------------------------------------------------------------------------------------------------------------

/// The Details booleans, in the order of [`DETAIL_LIVE`] and [`Details::flags`]; the second field is the default.
pub const DETAIL_BOOL_KEYS: [(&str, bool); 8] = [
    ("sky", true),
    ("stars", true),
    ("sun_moon", true),
    ("clouds", true),
    ("animated_textures", true),
    ("name_tags", true),
    ("beacon_beam", true),
    ("fps_overlay", false),
];

/// `fog_scale`: the factor on the fog's start and end (1.0 = vanilla); the accepted range.
pub const FOG_SCALE_RANGE: (f32, f32) = (0.25, 4.0);

/// The Details options as parsed.
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    /// `fog_scale`: multiplies the linear fog's start and end (the render-distance fog; the liquid and blindness fogs are the game's, untouched).
    pub fog_scale: f32,
    /// The booleans in [`DETAIL_BOOL_KEYS`] order: `sky` (the sky planes, the horizon's dark disc and the sunrise glow), `stars`, `sun_moon`,
    /// `clouds`, `animated_textures` (off: the water / lava / fire / portal / compass / clock sprites keep frame 0), `name_tags`, `beacon_beam`,
    /// `fps_overlay` (the small counter, Rust-only).
    pub flags: [bool; DETAIL_BOOL_KEYS.len()],
}

// (`fog_scale` is always finite: the parser refuses anything else)
impl Eq for Details {}

impl Default for Details {
    fn default() -> Self {
        let mut flags = [false; DETAIL_BOOL_KEYS.len()];
        for (f, (_, d)) in flags.iter_mut().zip(DETAIL_BOOL_KEYS) {
            *f = d;
        }
        Self { fog_scale: 1.0, flags }
    }
}

/// Whether `key` is one of the Details keys (so the options file does not warn about it).
fn is_detail_key(key: &str) -> bool {
    key == "fog_scale" || DETAIL_BOOL_KEYS.iter().any(|(k, _)| *k == key)
}

/// The Details options from the file / environment values: a bad value warns once and keeps the default.
fn resolve_details(value: &dyn Fn(&str) -> Option<String>, warnings: &mut Vec<String>) -> Details {
    let mut d = Details::default();
    for (i, (key, default)) in DETAIL_BOOL_KEYS.iter().enumerate() {
        if let Some(v) = value(key) {
            match parse_bool(&v) {
                Some(b) => d.flags[i] = b,
                None => warnings.push(format!("{key} '{v}' is not on or off, using {}", if *default { "on" } else { "off" })),
            }
        }
    }
    if let Some(v) = value("fog_scale") {
        match v.trim().parse::<f32>() {
            Ok(x) if x.is_finite() => {
                let (lo, hi) = FOG_SCALE_RANGE;
                if x < lo || x > hi {
                    warnings.push(format!("fog_scale '{v}' is outside {lo} to {hi}, using {}", x.clamp(lo, hi)));
                }
                d.fog_scale = x.clamp(lo, hi);
            }
            _ => warnings.push(format!("fog_scale '{v}' is not a number, using 1")),
        }
    }
    d
}

/// The live values of the Details booleans (what the render code reads), seeded from the options, changed by [`set_bool`].
static DETAIL_LIVE: [AtomicBool; DETAIL_BOOL_KEYS.len()] = [
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(true) },
    const { AtomicBool::new(false) },
];
/// The live `fog_scale` (the bits of an `f32`).
static FOG_SCALE_BITS: AtomicU32 = AtomicU32::new(0x3F80_0000);

fn seed_details(d: &Details) {
    for (live, on) in DETAIL_LIVE.iter().zip(d.flags) {
        live.store(on, Ordering::Relaxed);
    }
    FOG_SCALE_BITS.store(d.fog_scale.to_bits(), Ordering::Relaxed);
}

fn set_detail(key: &str, value: bool) -> bool {
    match DETAIL_BOOL_KEYS.iter().position(|(k, _)| *k == key) {
        Some(i) => {
            DETAIL_LIVE[i].store(value, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

fn detail(i: usize) -> bool {
    get();
    DETAIL_LIVE[i].load(Ordering::Relaxed)
}

/// `fog_scale`: the factor on the fog's start and end (1.0 = vanilla).
pub fn fog_scale() -> f32 {
    get();
    f32::from_bits(FOG_SCALE_BITS.load(Ordering::Relaxed))
}

/// The fog distance `distance` (the render distance, or what darkness shortens it to) times `scale`; 1.0 returns it untouched, bit for bit.
pub fn scaled_fog(distance: f32, scale: f32) -> f32 {
    if scale == 1.0 {
        distance
    } else {
        distance * scale
    }
}

/// The sky planes, the horizon's dark disc and the sunrise glow are drawn.
pub fn sky() -> bool {
    detail(0)
}
/// The stars are drawn.
pub fn stars() -> bool {
    detail(1)
}
/// The sun and the moon are drawn.
pub fn sun_moon() -> bool {
    detail(2)
}
/// The clouds are drawn.
pub fn clouds() -> bool {
    detail(3)
}
/// The block atlas's animated sprites and the compass and clock tick.
pub fn animated_textures() -> bool {
    detail(4)
}
/// Name tags are drawn.
pub fn name_tags() -> bool {
    detail(5)
}
/// The beacon's beam is drawn.
pub fn beacon_beam() -> bool {
    detail(6)
}
/// The FPS counter is drawn.
pub fn fps_overlay() -> bool {
    detail(7)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_of<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| pairs.iter().find(|(k, _)| *k == name).map(|(_, v)| v.to_string())
    }

    fn options(file: &str, env: &[(&str, &str)]) -> (GfxOptions, Vec<String>) {
        let mut warnings = Vec::new();
        let map = parse_file(file, &mut warnings);
        let o = resolve(&map, &env_of(env), &mut warnings);
        (o, warnings)
    }

    #[test]
    fn no_file_gives_the_defaults() {
        let (o, w) = options("", &[]);
        assert_eq!(o, GfxOptions::default());
        assert_eq!((o.renderer.as_str(), o.particle_culling), ("gl", true));
        assert!(w.is_empty());
    }

    #[test]
    fn a_file_sets_the_keys() {
        let (o, w) = options("# written by the launcher\nrenderer = gl\n\nParticle_Culling=off\n", &[]);
        assert!(!o.particle_culling);
        assert_eq!(o.renderer, "gl");
        assert!(w.is_empty());
        for (text, want) in [("on", true), ("TRUE", true), ("1", true), ("yes", true), ("off", false), ("False", false), ("0", false), ("no", false)] {
            assert_eq!(options(&format!("particle_culling={text}"), &[]).0.particle_culling, want, "{text}");
        }
    }

    #[test]
    fn the_last_duplicate_wins() {
        assert!(!options("particle_culling=on\nparticle_culling=off", &[]).0.particle_culling);
        assert!(options("particle_culling=off\nparticle_culling=on", &[]).0.particle_culling);
    }

    #[test]
    fn the_environment_wins_over_the_file() {
        assert!(!options("particle_culling=on", &[("MC_GFX_PARTICLE_CULLING", "0")]).0.particle_culling);
        assert!(options("particle_culling=off", &[("MC_GFX_PARTICLE_CULLING", "1")]).0.particle_culling);
        assert!(!options("", &[("MC_GFX_PARTICLE_CULLING", "off")]).0.particle_culling);
        // (another key's variable does not matter)
        assert!(options("particle_culling=on", &[("MC_GFX_RENDERER", "gl")]).0.particle_culling);
    }

    #[test]
    fn an_unknown_key_warns_once_and_changes_nothing() {
        let (o, w) = options("shadows=off\nshadows=on\nbogus = 3\nparticle_culling=off", &[]);
        assert!(!o.particle_culling);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].contains("'bogus'") && w[1].contains("'shadows'"), "{w:?}");
    }

    #[test]
    fn a_bad_value_warns_and_keeps_the_default() {
        let (o, w) = options("particle_culling=maybe", &[]);
        assert!(o.particle_culling);
        assert_eq!(w.len(), 1);
        let (o, w) = options("renderer=vulkan", &[]);
        assert_eq!(o.renderer, "gl");
        assert!(w[0].contains("'vulkan'"), "{w:?}");
        let (o, w) = options("renderer=gl", &[("MC_GFX_RENDERER", "metal")]);
        assert_eq!(o.renderer, "gl");
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn rod_fix_is_off_for_gl_and_follows_the_key() {
        assert!(!default_rod_fix("gl") && default_rod_fix("vulkan"));
        assert!(!options("", &[]).0.rod_fix);
        assert!(options("rod_fix=on", &[]).0.rod_fix);
        assert!(!options("rod_fix=off", &[]).0.rod_fix);
        assert!(options("rod_fix=off", &[("MC_GFX_ROD_FIX", "yes")]).0.rod_fix);
        assert!(!options("rod_fix=on", &[("MC_GFX_ROD_FIX", "0")]).0.rod_fix);
        // (the key is known: no warning; a bad value warns and keeps the renderer's default)
        let (o, w) = options("rod_fix=on", &[]);
        assert!(o.rod_fix && w.is_empty(), "{w:?}");
        let (o, w) = options("rod_fix=sometimes", &[]);
        assert!(!o.rod_fix && w.len() == 1 && w[0].contains("rod_fix"), "{w:?}");
        // (the other keys leave it alone)
        assert!(!options("particle_culling=off", &[]).0.rod_fix);
        assert!(options("rod_fix=on\nparticle_culling=off", &[]).0.rod_fix);
    }

    #[test]
    fn a_line_without_an_equals_sign_is_reported() {
        let (o, w) = options("particle_culling\n", &[]);
        assert!(o.particle_culling);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn the_path_comes_from_the_flag_or_the_environment() {
        let args: Vec<String> = ["--jar", "x", "--graphics", "a.txt"].iter().map(|s| s.to_string()).collect();
        assert_eq!(path_from(&args, Some("b.txt")), Some("a.txt".into()));
        assert_eq!(path_from(&[], Some("b.txt")), Some("b.txt".into()));
        assert_eq!(path_from(&[], Some("")), None);
        assert_eq!(path_from(&[], None), None);
        // (a trailing flag has no value)
        assert_eq!(path_from(&["--graphics".to_string()], None), None);
    }

    #[test]
    fn a_missing_file_is_the_defaults() {
        let o = load(Some(std::path::Path::new("definitely/not/here/rust-graphics.txt")));
        assert!(o.renderer == "gl");
    }

    #[test]
    fn the_boolean_keys_are_switchable_at_run_time() {
        assert!(!set_bool("nope", false) && !set_bool("renderer", false));
        let before = particle_culling();
        assert!(set_bool("particle_culling", !before));
        assert_eq!(particle_culling(), !before);
        assert!(set_bool("particle_culling", before));
        assert_eq!(particle_culling(), before);
        // the options seed the live values (one test: the live values are shared by the process)
        seed_live(&GfxOptions { particle_culling: false, ..GfxOptions::default() });
        assert!(!particle_culling());
        seed_live(&GfxOptions::default());
        assert!(particle_culling());
        set_bool("particle_culling", before);
        // the second boolean key is `rod_fix`; the two do not share a slot
        let rod = rod_fix();
        assert!(set_bool("rod_fix", !rod));
        assert_eq!((rod_fix(), particle_culling()), (!rod, before));
        seed_live(&GfxOptions { rod_fix: true, ..GfxOptions::default() });
        assert!(rod_fix());
        seed_live(&GfxOptions::default());
        assert!(!rod_fix());
        set_bool("rod_fix", rod);
        // the Details keys: switchable one by one, they do not share a slot with the others, and the options seed them
        // (the same test: the live values are shared by the process)
        let all = || [sky(), stars(), sun_moon(), clouds(), animated_textures(), name_tags(), beacon_beam(), fps_overlay()];
        let before_details = all();
        for (i, (key, _)) in DETAIL_BOOL_KEYS.iter().enumerate() {
            assert!(set_bool(key, !before_details[i]), "{key}");
            for (j, v) in all().iter().enumerate() {
                assert_eq!(*v, if j == i { !before_details[j] } else { before_details[j] }, "{key} changed slot {j}");
            }
            assert!(set_bool(key, before_details[i]));
        }
        assert_eq!((rod_fix(), particle_culling()), (rod, before));
        let d = Details { flags: [false, false, false, false, false, false, false, true], fog_scale: 0.5 };
        seed_live(&GfxOptions { details: d, ..GfxOptions::default() });
        assert_eq!(all(), [false, false, false, false, false, false, false, true]);
        assert_eq!(fog_scale(), 0.5);
        seed_live(&GfxOptions::default());
        assert_eq!(all(), [true, true, true, true, true, true, true, false]);
        assert_eq!(fog_scale(), 1.0);
    }

    #[test]
    fn the_details_default_to_vanilla_and_the_fps_overlay_is_off() {
        let (o, w) = options("", &[]);
        assert!(w.is_empty());
        assert_eq!(o.details, Details::default());
        assert_eq!(o.details.fog_scale, 1.0);
        assert_eq!(o.details.flags, [true, true, true, true, true, true, true, false]);
        assert_eq!(DETAIL_BOOL_KEYS.map(|(k, _)| k), ["sky", "stars", "sun_moon", "clouds", "animated_textures", "name_tags", "beacon_beam", "fps_overlay"]);
    }

    #[test]
    fn a_file_and_the_environment_set_the_details() {
        let file = "# details\nSky = off\nstars=no\nsun_moon=0\nclouds=false\nanimated_textures=off\nname_tags=off\nbeacon_beam=off\nfps_overlay=on\nfog_scale=0.5\n";
        let (o, w) = options(file, &[]);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(o.details.flags, [false, false, false, false, false, false, false, true]);
        assert_eq!(o.details.fog_scale, 0.5);
        // each key alone moves only its own slot
        for (i, (key, default)) in DETAIL_BOOL_KEYS.iter().enumerate() {
            let (o, w) = options(&format!("{key}={}", if *default { "off" } else { "on" }), &[]);
            assert!(w.is_empty());
            let mut want = Details::default().flags;
            want[i] = !default;
            assert_eq!(o.details.flags, want, "{key}");
        }
        // the environment wins over the file
        let (o, _) = options(file, &[("MC_GFX_SKY", "on"), ("MC_GFX_FPS_OVERLAY", "0"), ("MC_GFX_FOG_SCALE", "2")]);
        assert!(o.details.flags[0] && !o.details.flags[7]);
        assert_eq!(o.details.fog_scale, 2.0);
        // (the other keys are untouched by the details)
        assert!(o.particle_culling && !o.rod_fix);
    }

    #[test]
    fn a_bad_detail_value_warns_once_and_keeps_the_default() {
        let (o, w) = options("sky=maybe\nfps_overlay=2\nfog_scale=thick\nstars=off", &[]);
        assert_eq!(o.details.flags, [true, false, true, true, true, true, true, false]);
        assert_eq!(o.details.fog_scale, 1.0);
        assert_eq!(w.len(), 3, "{w:?}");
        assert!(w.iter().any(|m| m.contains("sky 'maybe'") && m.contains("using on")));
        assert!(w.iter().any(|m| m.contains("fps_overlay '2'") && m.contains("using off")));
        assert!(w.iter().any(|m| m.contains("fog_scale 'thick'")));
        // infinity and NaN are not scales
        for bad in ["inf", "NaN", "-inf"] {
            let (o, w) = options(&format!("fog_scale={bad}"), &[]);
            assert_eq!((o.details.fog_scale, w.len()), (1.0, 1), "{bad}");
        }
    }

    #[test]
    fn the_fog_scale_multiplies_the_distance_and_one_leaves_it_alone() {
        for d in [5.0f32, 12.5, 32.0, 100.0 * 0.37, 128.0, 256.0, f32::MIN_POSITIVE] {
            assert_eq!(scaled_fog(d, 1.0).to_bits(), d.to_bits());
        }
        assert_eq!(scaled_fog(128.0, 0.5), 64.0);
        assert_eq!(scaled_fog(128.0, 2.0), 256.0);
        assert_eq!(scaled_fog(100.0, 0.25), 25.0);
        // (the multiplication is f32, as the fog's own arithmetic)
        assert_eq!(scaled_fog(100.0 * 0.37f32, 0.3).to_bits(), (100.0f32 * 0.37 * 0.3).to_bits());
    }

    #[test]
    fn fog_scale_is_clamped_to_its_range() {
        for (text, want, warns) in [("1", 1.0, 0), ("0.25", 0.25, 0), ("4", 4.0, 0), ("4.0", 4.0, 0), ("0.1", 0.25, 1), ("0", 0.25, 1), ("-2", 0.25, 1), ("9", 4.0, 1), (" 1.5 ", 1.5, 0)] {
            let (o, w) = options(&format!("fog_scale={text}"), &[]);
            assert_eq!((o.details.fog_scale, w.len()), (want, warns), "{text}");
        }
    }
}
