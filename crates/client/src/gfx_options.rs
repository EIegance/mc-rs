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
//! - `client_relight=off`: draw with light recomputed from the blocks (`client_light.rs`: vanilla's light rule, stale values gone)
//!   instead of the light the world holds. Server games only; the world's own light and the server are untouched.
//!
//! - `fps_limit` (VK-F): `10`..`1000` frames per second (the launcher's slider: 10 to 260 in steps of 10) or `unlimited`. Absent: the target comes
//!   from the game's own Performance option (Max FPS: none, Balanced: 120, Power saver: 35).
//! - `frame_limiter=smooth` (default) | `vanilla`: the limiter that holds the limit (`frame_limiter.rs`); `smooth` changes no pixel.
//! - `limiter_point=before_present` (default) | `before_input` | `after_present`: where the smooth limiter waits.
//!
//! The boolean keys can also be switched while the client runs ([`set_bool`]): `MC_GFX_DIFF` / `MC_GFX_BENCH` draw a frame with a key
//! off and on and compare them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use crate::frame_limiter::{FpsLimit, Kind as LimiterKind, Point as LimiterPoint};

/// The boolean keys, in the order of [`LIVE`]. The second field is the default.
pub const BOOL_KEYS: [(&str, bool); 3] = [("particle_culling", true), ("rod_fix", false), ("client_relight", false)];

/// Every key the file knows (the booleans and `renderer`).
const KNOWN_KEYS: [&str; 7] = ["renderer", "particle_culling", "rod_fix", "client_relight", "fps_limit", "frame_limiter", "limiter_point"];

/// The parsed options, as read at start-up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GfxOptions {
    /// `renderer`: always `gl` for now.
    pub renderer: String,
    /// `particle_culling`.
    pub particle_culling: bool,
    /// `rod_fix` (the default follows `renderer`).
    pub rod_fix: bool,
    /// `client_relight`.
    pub client_relight: bool,
    /// `fps_limit` (VK-F): none when the key is absent (the game's Performance option decides).
    pub fps_limit: Option<FpsLimit>,
    /// `frame_limiter` (VK-F).
    pub frame_limiter: LimiterKind,
    /// `limiter_point` (VK-F).
    pub limiter_point: LimiterPoint,
}

impl Default for GfxOptions {
    fn default() -> Self {
        Self {
            renderer: "gl".into(),
            particle_culling: true,
            rod_fix: default_rod_fix("gl"),
            client_relight: false,
            fps_limit: None,
            frame_limiter: LimiterKind::Smooth,
            limiter_point: LimiterPoint::BeforePresent,
        }
    }
}

/// The default of `rod_fix` for a renderer: off in the vanilla-exact GL renderer, on in the Vulkan one (decision Q2 of the track).
pub fn default_rod_fix(renderer: &str) -> bool {
    renderer == "vulkan"
}

/// The live values of the boolean keys (what the render code reads); seeded from the parsed options, changed by [`set_bool`].
static LIVE: [AtomicBool; BOOL_KEYS.len()] = [const { AtomicBool::new(true) }, const { AtomicBool::new(false) }, const { AtomicBool::new(false) }];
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
        if !KNOWN_KEYS.contains(&k.as_str()) {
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
    if let Some(v) = value("client_relight") {
        match parse_bool(&v) {
            Some(b) => o.client_relight = b,
            None => warnings.push(format!("client_relight '{v}' is not on or off, using off")),
        }
    }
    resolve_frame_limiter(&value, &mut o, warnings);
    o
}

/// The frame limiter keys (VK-F).
fn resolve_frame_limiter(value: &dyn Fn(&str) -> Option<String>, o: &mut GfxOptions, warnings: &mut Vec<String>) {
    if let Some(v) = value("fps_limit") {
        match FpsLimit::parse(&v) {
            Some(l) => o.fps_limit = Some(l),
            None => warnings.push(format!("fps_limit '{v}' is not unlimited or a number from 10 to 1000, using the game's Performance option")),
        }
    }
    if let Some(v) = value("frame_limiter") {
        match LimiterKind::parse(&v) {
            Some(k) => o.frame_limiter = k,
            None => warnings.push(format!("frame_limiter '{v}' is not smooth or vanilla, using smooth")),
        }
    }
    if let Some(v) = value("limiter_point") {
        match LimiterPoint::parse(&v) {
            Some(p) => o.limiter_point = p,
            None => warnings.push(format!("limiter_point '{v}' is not before_present, before_input or after_present, using before_present")),
        }
    }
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
    LIVE[2].store(o.client_relight, Ordering::Relaxed);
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

/// Whether the client relight is on (the live value): drawing reads the overlay light of `client_light.rs`.
pub fn client_relight() -> bool {
    get();
    LIVE[2].load(Ordering::Relaxed)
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
        None => false,
    }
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
        assert_eq!((o.renderer.as_str(), o.particle_culling, o.client_relight), ("gl", true, false));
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
    fn client_relight_is_off_unless_asked_for_and_has_its_own_switch() {
        assert!(!options("", &[]).0.client_relight);
        assert!(options("client_relight=on", &[]).0.client_relight);
        assert!(!options("client_relight=on", &[("MC_GFX_CLIENT_RELIGHT", "0")]).0.client_relight);
        assert!(options("", &[("MC_GFX_CLIENT_RELIGHT", "yes")]).0.client_relight);
        let (o, w) = options("client_relight=sometimes", &[]);
        assert!(!o.client_relight && w.len() == 1, "{w:?}");
        // (the file's other keys do not touch it)
        assert!(!options("particle_culling=off", &[]).0.client_relight);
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
        let (o, w) = options("sky=off\nsky=on\nbogus = 3\nparticle_culling=off", &[]);
        assert!(!o.particle_culling);
        assert_eq!(w.len(), 2, "{w:?}");
        assert!(w[0].contains("'bogus'") && w[1].contains("'sky'"), "{w:?}");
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
    fn the_frame_limiter_keys_default_to_smooth_before_present_and_no_limit() {
        let o = options("", &[]).0;
        assert_eq!((o.fps_limit, o.frame_limiter, o.limiter_point), (None, LimiterKind::Smooth, LimiterPoint::BeforePresent));
    }

    #[test]
    fn the_frame_limiter_keys_parse() {
        let (o, w) = options("fps_limit=144\nframe_limiter=vanilla\nlimiter_point=after_present\n", &[]);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(o.fps_limit, Some(FpsLimit::Fps(144)));
        assert_eq!((o.frame_limiter, o.limiter_point), (LimiterKind::Vanilla, LimiterPoint::AfterPresent));
        assert_eq!(options("fps_limit=Unlimited", &[]).0.fps_limit, Some(FpsLimit::Unlimited));
        // the environment wins over the file
        let (o, _) = options("fps_limit=60\nframe_limiter=smooth", &[("MC_GFX_FPS_LIMIT", "120"), ("MC_GFX_FRAME_LIMITER", "vanilla"), ("MC_GFX_LIMITER_POINT", "after_present")]);
        assert_eq!(o.fps_limit, Some(FpsLimit::Fps(120)));
        assert_eq!((o.frame_limiter, o.limiter_point), (LimiterKind::Vanilla, LimiterPoint::AfterPresent));
        // the other keys leave them alone
        assert_eq!(options("rod_fix=on\nparticle_culling=off", &[]).0.fps_limit, None);
    }

    #[test]
    fn a_bad_frame_limiter_value_warns_once_and_keeps_the_default() {
        for (text, what) in [("fps_limit=fast", "fps_limit"), ("fps_limit=5", "fps_limit"), ("frame_limiter=rtss", "frame_limiter"), ("limiter_point=middle", "limiter_point")] {
            let (o, w) = options(text, &[]);
            assert_eq!(o, GfxOptions::default(), "{text}");
            assert!(w.len() == 1 && w[0].contains(what), "{text}: {w:?}");
        }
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
        // (the relight's own live value)
        seed_live(&GfxOptions { client_relight: true, ..GfxOptions::default() });
        assert!(client_relight() && particle_culling());
        seed_live(&GfxOptions::default());
        assert!(!client_relight());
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
    }
}
