//! LOD (`docs/extensions/lod/PLAN.md` section 7; **not vanilla**, an extension; Vulkan only): the client's settings words. These keys have no typed
//! view in `ExtOptions`; the store holds their words, like the orbit camera's. L1 only reads them (the data model and the cache live in `mc-lod`);
//! the voxelizer (L2) and the renderer (L3, L4) take their numbers from [`params`]. With `lod` off nothing LOD runs.

// (nothing reads the numbers until L2; the module is the settings' one door)
#![allow(dead_code)]

use crate::settings_store;

/// The registry keys of the LOD settings: the store holds their words.
pub const KEYS: &[&str] =
    &["lod", "lod_distance", "lod_quality", "chunk_fade_in", "lod_fog", "lod_haze", "lod_cache_mb", "lod_ring", "lod_ring_chunks", "lod_seed", "lod_seed_threads", "lod_plants", "lod_seed_populate", "lod_fade_band"];

/// How small a far voxel may get on screen before a finer level is drawn (PLAN section 5: Fast 4 px, Balanced 2 px, Fine 1 px at 1080p).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Fast,
    Balanced,
    Fine,
}

impl Quality {
    pub fn pixels(self) -> f32 {
        match self {
            Quality::Fast => 4.0,
            Quality::Balanced => 2.0,
            Quality::Fine => 1.0,
        }
    }
}

/// Where the fog starts when distant terrain is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fog {
    /// Linear from 75 % to 100 % of the LOD distance.
    Far,
    /// Vanilla's fog scaled out to the LOD distance.
    Scaled,
    Off,
}

/// The linear fog range (start, end) of the real chunks' fog while the distant terrain is drawn: `far` is the distance the fog ends at (the land's
/// extent), `ease` 0..1 how far the fog has moved out to it. Far starts at 75 % of it, Scaled at a quarter (vanilla's ratio), Off pushes both
/// out of the world as `ease` reaches 1 (no fog on the distant terrain).
pub fn fog_range(fog: Fog, far: f32, ease: f32) -> (f32, f32) {
    match fog {
        Fog::Far => (far * (0.25 + 0.5 * ease), far),
        Fog::Scaled => (far * 0.25, far),
        Fog::Off => {
            let k = 1.0 / (1.0 - ease.clamp(0.0, 1.0)).max(1.0e-4);
            (far * 0.25 * k, far * k)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub enabled: bool,
    /// Chunks; the server's `max-lod-render-distance` caps it ([`Params::distance_for`]).
    pub distance_chunks: u32,
    pub quality: Quality,
    pub fade: bool,
    pub fog: Fog,
    pub cache_mb: u32,
    /// GP-1 R1: real chunk meshes only out to `ring_chunks` chunks, the distant terrain's finest level beyond (needs `enabled`).
    pub ring: bool,
    pub ring_chunks: u32,
    /// SEEDGEN-LOD: the client makes the terrain it has no data for from the seed (needs `enabled`), and the worker threads it may use (0 = Auto).
    pub seed: bool,
    pub seed_threads: u32,
    /// LOD-LOOK LK-6: the plants of the finest level are drawn as crossed cards (needs `enabled`).
    pub plants: bool,
    /// LOD-FIX-D: a node group that becomes ready fades in instead of appearing at once (needs `enabled`).
    pub fade_in: bool,
    /// LOD-HAZE: the aerial-perspective haze beyond the real chunks (`lod_haze`, live, default off).
    pub haze: bool,
    /// V2-6: the level crossfade's strength, percent (`lod_fade_band`; 0 = the hard switch).
    pub fade_band: u32,
    /// V2-7: the near seed land from the world's own population (`lod_seed_populate`, live; off = trees placed by statistics).
    pub seed_populate: bool,
}

impl Params {
    /// From a function that answers the word of a key (`None`: the default); a word the registry row does not accept is the default.
    pub fn from_words(get: &dyn Fn(&str) -> Option<String>) -> Params {
        let word = |key: &str| -> String {
            let row = mc_settings::setting(key).expect("a registry row");
            get(key).filter(|w| row.accepts(w)).unwrap_or_else(|| row.default_value(true, false).unwrap_or("").to_string())
        };
        let on = |key: &str| word(key) == "on";
        Params {
            enabled: on("lod"),
            distance_chunks: word("lod_distance").parse().unwrap_or(80),
            quality: match word("lod_quality").as_str() {
                "fast" => Quality::Fast,
                "fine" => Quality::Fine,
                _ => Quality::Balanced,
            },
            fade: on("chunk_fade_in"),
            fog: match word("lod_fog").as_str() {
                "scaled" => Fog::Scaled,
                "off" => Fog::Off,
                _ => Fog::Far,
            },
            cache_mb: word("lod_cache_mb").parse().unwrap_or(2048),
            ring: on("lod") && on("lod_ring"),
            ring_chunks: word("lod_ring_chunks").parse().unwrap_or(8),
            seed: on("lod") && on("lod_seed"),
            seed_threads: word("lod_seed_threads").parse().unwrap_or(0),
            seed_populate: on("lod_seed_populate"),
            plants: on("lod") && on("lod_plants"),
            fade_in: on("lod"),
            haze: on("lod") && on("lod_haze"),
            fade_band: if on("lod") { word("lod_fade_band").parse().unwrap_or(10) } else { 0 },
        }
    }

    /// The distance in chunks that applies on a server: the smaller of this client's setting and the server's cap (`None`: no server in the way,
    /// the single-player server; `Some(0)`: the owner has not enabled LOD, so none).
    pub fn distance_for(&self, server_max: Option<u32>) -> u32 {
        if !self.enabled {
            return 0;
        }
        match server_max {
            None => self.distance_chunks,
            Some(max) => self.distance_chunks.min(max),
        }
    }

    pub fn cache_bytes(&self) -> u64 {
        self.cache_mb as u64 * 1024 * 1024
    }
}

/// The settings now (the store's words, live). CLI-CPU-SMALL: the words are read again only after the settings store changed ([`settings_store::generation`]):
/// the game asks twice a tick, and each ask was 11 store lookups with a `format!` and an environment read apiece. (The environment variables are
/// fixed for the process, and an edit of a key puts its file word over its variable anyway.) The cache is per thread, so the tests' per-thread stores
/// do not see each other.
pub fn params() -> Params {
    thread_local! {
        static CACHE: std::cell::Cell<Option<(u64, Params)>> = const { std::cell::Cell::new(None) };
    }
    // (the generation is read before the words: an edit between the two only makes the next call read again)
    let generation = settings_store::generation();
    if let Some((g, p)) = CACHE.get() {
        if g == generation {
            return p;
        }
    }
    let p = read_params();
    CACHE.set(Some((generation, p)));
    p
}

/// [`params`] without the cache: every key looked up in the store now.
fn read_params() -> Params {
    let words: Vec<(&str, Option<String>)> = KEYS.iter().map(|&k| (k, settings_store::with(|s| s.effective(k, &|name| std::env::var(name).ok())))).collect();
    Params::from_words(&|k| words.iter().find(|(n, _)| *n == k).and_then(|(_, w)| w.clone()))
}

/// `(key, word)` of every key as the settings screens show it: the store's word, else the default.
pub fn words() -> Vec<(String, String)> {
    KEYS.iter()
        .map(|&k| {
            let row = mc_settings::setting(k).expect("a registry row");
            let word = settings_store::with(|s| s.effective(k, &|name| std::env::var(name).ok()));
            let word = word.filter(|w| row.accepts(w)).unwrap_or_else(|| row.default_value(true, false).unwrap_or("off").to_string());
            (k.to_string(), word)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_settings::{setting, Control};

    /// AUDIT-0721 (1): Distant Fog does what its row says. Far = the shipped look (75 % start, ends at the extent), Scaled starts at vanilla's quarter,
    /// Off pushes the fog out of the world once the ease is done and never fogs the range (each ease step stays finite and ordered).
    #[test]
    fn distant_fog_ranges_follow_the_option() {
        assert_eq!(fog_range(Fog::Far, 400.0, 0.0), (100.0, 400.0));
        assert_eq!(fog_range(Fog::Far, 400.0, 1.0), (300.0, 400.0));
        assert_eq!(fog_range(Fog::Scaled, 400.0, 0.0), (100.0, 400.0));
        assert_eq!(fog_range(Fog::Scaled, 400.0, 1.0), (100.0, 400.0), "vanilla's quarter, moved out to the extent");
        assert_eq!(fog_range(Fog::Off, 400.0, 0.0), (100.0, 400.0), "before the distant terrain comes in: vanilla's fog");
        let (s, e) = fog_range(Fog::Off, 400.0, 1.0);
        assert!(s > 1.0e5 && e > s, "after: beyond any view ({s}, {e})");
        let mut last = 400.0;
        for i in 1..=10 {
            let (s, e) = fog_range(Fog::Off, 400.0, i as f32 / 10.0);
            assert!(e.is_finite() && e > s && e >= last);
            last = e;
        }
    }

    /// The row's words reach `Params::fog`.
    #[test]
    fn distant_fog_words_read() {
        for (w, f) in [("far", Fog::Far), ("scaled", Fog::Scaled), ("off", Fog::Off)] {
            let p = Params::from_words(&|k| (k == "lod_fog").then(|| w.to_string()));
            assert_eq!(p.fog, f);
        }
    }

    /// CLI-CPU-SMALL: the cached `params()` is the uncached read, before and after every kind of change of the store.
    #[test]
    fn the_params_cache_follows_every_edit_of_the_store() {
        settings_store::install(settings_store::Store::new(Default::default(), None));
        assert_eq!(params(), read_params());
        assert!(!params().enabled);
        assert_eq!(params(), params(), "a second call is the same value");
        settings_store::with(|s| s.set("lod", Some("on")));
        assert!(params().enabled, "an edit shows at once");
        assert_eq!(params(), read_params());
        settings_store::with(|s| {
            s.set("lod_quality", Some("fine"));
            s.set("lod_distance", Some("64"));
        });
        let p = params();
        assert_eq!((p.quality, p.distance_chunks), (Quality::Fine, 64));
        assert_eq!(p, read_params());
        settings_store::with(|s| s.set("lod", None));
        assert!(!params().enabled, "a removed key is the default again");
        // another store put in its place
        let mut file = std::collections::HashMap::new();
        file.insert("lod".to_string(), "on".to_string());
        file.insert("lod_fog".to_string(), "off".to_string());
        settings_store::install(settings_store::Store::new(file, None));
        let p = params();
        assert!(p.enabled && p.fog == Fog::Off);
        assert_eq!(p, read_params());
    }

    #[test]
    fn params_follow_the_store_through_the_cache_after_installs_and_removals() {
        // the memo must give exactly what a fresh read gives, before and after an edit, a re-install and a file take-over
        let same = || assert_eq!(params(), read_params());
        same();
        settings_store::with(|s| s.set("lod", Some("on")));
        same();
        assert!(params().enabled);
        settings_store::with(|s| s.set("lod_distance", Some("96")));
        same();
        assert_eq!(params().distance_chunks, 96);
        settings_store::with(|s| s.set("lod", None));
        same();
        assert!(!params().enabled);
        settings_store::install(settings_store::Store::new(std::collections::HashMap::from([("lod".to_string(), "on".to_string())]), None));
        same();
        assert!(params().enabled);
        settings_store::install(settings_store::Store::new(std::collections::HashMap::new(), None));
        same();
        assert!(!params().enabled);
    }

    #[test]
    fn defaults_are_the_users_answers() {
        // user 2026-11-04: LOD off by default (it overrides the 2026-11-03 answer); distance 80
        let p = Params::from_words(&|_| None);
        assert!(!p.enabled && p.fade);
        assert_eq!((p.distance_chunks, p.quality, p.fog, p.cache_mb), (80, Quality::Balanced, Fog::Far, 2048));
        // GP-1 R1 (user 2026-11-06): the ring is off until the seam pictures are accepted
        assert!(!p.ring);
        assert_eq!(p.ring_chunks, 8);
        // slice 5 (user 2026-11-15): Distant Plants default on
        assert!(p.plants || !p.enabled);
        assert_eq!(mc_settings::setting("lod_plants").unwrap().default_value(true, false), Some("on"));
        // LOD-FADE-ONE (user 2026-11-25): the one Fade In switch (`chunk_fade_in`) is on by default and follows `lod`; it is the LOD birth fade's alone (real chunks never fade, `chunk_fade.rs`)
        assert!(mc_settings::setting("lod_fade").is_none());
        assert_eq!(mc_settings::setting("chunk_fade_in").unwrap().default_value(true, false), Some("on"));
        assert!(p.fade_in || !p.enabled);
        // (user 2026-11-25: nothing fades in; the key is hidden and ignored: the level swaps follow Level Blend)
        let off = Params::from_words(&|k| (k == "chunk_fade_in").then(|| "off".to_string()));
        assert!(off.fade_in == p.fade_in && off.plants == p.plants);
        let no_lod = Params::from_words(&|k| (k == "lod").then(|| "off".to_string()));
        assert!(!no_lod.fade_in);
        // LOD-HAZE (user 2026-11-24): off by default, follows `lod`
        assert_eq!(mc_settings::setting("lod_haze").unwrap().default_value(true, false), Some("off"));
        assert!(!p.haze);
        assert!(Params::from_words(&|k| matches!(k, "lod" | "lod_haze").then(|| "on".to_string())).haze);
        assert!(!Params::from_words(&|k| matches!(k, "lod_haze" | "lod").then(|| if k == "lod" { "off" } else { "on" }.to_string())).haze);
        // V2-6 (user 2026-11-24: "Have a slider"): Level Blend, default 10 % (e 1.1), 0 = the hard switch
        assert_eq!(mc_settings::setting("lod_fade_band").unwrap().default_value(true, false), Some("10"));
        assert!(p.fade_band == 10 || !p.enabled);
        let band = |v: &'static str| Params::from_words(&move |k| match k {
            "lod" => Some("on".to_string()),
            "lod_fade_band" => Some(v.to_string()),
            _ => None,
        });
        assert_eq!(band("0").fade_band, 0);
        assert_eq!(band("25").fade_band, 25);
        assert_eq!(no_lod.fade_band, 0);
        // V2-7: Accurate Near Trees, coordinator default on (user to confirm)
        assert_eq!(mc_settings::setting("lod_seed_populate").unwrap().default_value(true, false), Some("on"));
        assert!(p.seed_populate);
        assert!(!Params::from_words(&|k| (k == "lod_seed_populate").then(|| "off".to_string())).seed_populate);
        assert_eq!(p.quality.pixels(), 2.0);
        assert_eq!(p.cache_bytes(), 2048 * 1024 * 1024);
    }

    #[test]
    fn words_are_read_and_bad_ones_fall_back() {
        let get = |k: &str| match k {
            "lod" => Some("off".to_string()),
            "lod_distance" => Some("256".to_string()),
            "lod_quality" => Some("fine".to_string()),
            "lod_fog" => Some("nonsense".to_string()),
            "lod_cache_mb" => Some("99999999".to_string()),
            _ => None,
        };
        let p = Params::from_words(&get);
        assert!(!p.enabled);
        assert_eq!((p.distance_chunks, p.quality, p.fog, p.cache_mb), (256, Quality::Fine, Fog::Far, 2048));
    }

    #[test]
    fn the_ring_needs_lod_and_its_own_switch() {
        let get = |lod: &'static str, ring: &'static str| move |k: &str| match k {
            "lod" => Some(lod.to_string()),
            "lod_ring" => Some(ring.to_string()),
            "lod_ring_chunks" => Some("12".to_string()),
            _ => None,
        };
        assert!(!Params::from_words(&get("on", "off")).ring);
        assert!(!Params::from_words(&get("off", "on")).ring, "no distant terrain, no ring");
        let p = Params::from_words(&get("on", "on"));
        assert!(p.ring);
        assert_eq!(p.ring_chunks, 12);
        // a value outside the slider is the default
        let bad = Params::from_words(&|k| (k == "lod_ring_chunks").then(|| "99".to_string()));
        assert_eq!(bad.ring_chunks, 8);
    }

    #[test]
    fn seed_terrain_follows_lod_and_its_threads_default_to_auto() {
        // SEEDGEN-LOD: on by default (it only runs once `lod` is on); the thread count is Auto (0) until the player picks one
        let p = Params::from_words(&|k| (k == "lod").then(|| "on".to_string()));
        assert!(p.seed);
        assert_eq!(p.seed_threads, 0);
        assert!(!Params::from_words(&|_| None).seed, "no distant terrain, no seed terrain");
        assert!(!Params::from_words(&|k| match k {
            "lod" => Some("on".to_string()),
            "lod_seed" => Some("off".to_string()),
            _ => None,
        })
        .seed);
        let p = Params::from_words(&|k| match k {
            "lod" => Some("on".to_string()),
            "lod_seed_threads" => Some("3".to_string()),
            _ => None,
        });
        assert_eq!(p.seed_threads, 3);
        assert_eq!(setting("lod_seed_threads").unwrap().default_value(true, false), Some("0"));
    }

    #[test]
    fn the_server_caps_the_distance() {
        let on = Params::from_words(&|k| (k == "lod").then(|| "on".to_string()));
        assert_eq!(on.distance_for(None), 80, "the single-player server has no cap");
        assert_eq!(on.distance_for(Some(48)), 48);
        assert_eq!(on.distance_for(Some(200)), 80);
        assert_eq!(on.distance_for(Some(0)), 0, "the owner has not enabled LOD (server default 0)");
        let off = Params::from_words(&|_| None);
        assert_eq!(off.distance_for(None), 0, "off by default");
    }

    #[test]
    fn rows_match_the_ranges_the_plan_builds_for() {
        for k in KEYS {
            assert!(setting(k).is_some(), "{k}");
        }
        let Control::Slider { min, max, .. } = setting("lod_distance").unwrap().control else { panic!() };
        assert_eq!((min, max), (16, 256), "built for up to 256 chunks");
        assert_eq!(setting("lod_distance").unwrap().default_value(true, false), Some("80"));
        assert_eq!(setting("lod").unwrap().default_value(true, false), Some("off"));
    }
}
