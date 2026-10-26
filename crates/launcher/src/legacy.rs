//! Migration (SET-ORG 3d, the launcher's side, steps 1, 2 and 5): everything the launcher kept before `rust-extensions.txt` format 2 moves into that
//! file, and no value is lost.
//!
//! The sources, lowest first (a later one wins): the files the launcher wrote (`rust-graphics.txt`, the old `rust-extensions.txt`; they hold what
//! the player had at the last launch), the copy in `run/launcher.json` (the launcher's own settings, possibly newer), then the files the game wrote
//! (`# written by the game`: the newest values, step 1 adopts them first). The launcher passed some keys at every launch although its default is
//! not the game's ([`mc_settings::LAUNCHER_DIFFERENCES`]): a `launcher.json` that lacks them stands for the launcher's value. Values equal to the
//! default are dropped when the file is written (4). The old files are renamed `.old`, never deleted (5); `launcher.json` loses the fields at its
//! next save (`Settings` has none of them any more; serde ignores them), which `ext_store::open` makes immediate.

use std::collections::HashMap;

use mc_settings::{setting, Control, Setting};
use serde_json::Value;

/// The letters F3 + letter does something else with in 1.6.4 (the old launcher offered no others as the flight recorder's capture key).
const FLIGHT_KEYS_TAKEN: &str = "STFAHBPCD";

/// `(launcher.json field, key)` of the booleans of `Settings` (`on` / `off` in the file).
const TOP_BOOLS: [(&str, &str); 13] = [
    ("perf_layer", "perf_layer"),
    ("uncapped_fps", "uncapped_fps"),
    ("ctrl_sprint", "ctrl_sprint"),
    ("instant_dimension_travel", "instant_travel"),
    ("occlusion_culling", "occlusion_culling"),
    ("flight_recorder", "flight_recorder"),
    ("skin_transparency", "skin_transparency"),
    ("announce_achievements", "announce_achievements"),
    ("enchanting_rework", "enchanting_rework"),
    ("enchanting_hints", "enchanting_hints"),
    ("share_skin", "share_skin"),
    ("stats_per_world", "stats_per_world"),
    ("modern_stats_screen", "modern_stats_screen"),
];

/// `(field, key)` of the whole numbers of `Settings`.
const TOP_NUMBERS: [(&str, &str); 6] = [
    ("background_fps", "background_fps"),
    ("entity_distance_percent", "entity_distance"),
    ("flight_seconds", "flight_seconds"),
    ("render_scale", "render_scale"),
    ("simulation_distance", "simulation_distance"),
    ("server_view_distance", "server_view_distance"),
];

/// The booleans of the nested `graphics` object, whose field is the key.
const GRAPHICS_BOOLS: [&str; 24] = [
    "particle_culling",
    "client_relight",
    "rod_fix",
    "lazy_animation",
    "slab_shading_fix",
    "gpu_culling",
    "vk_gpu_translucent",
    "section_graph",
    "section_graph_gl",
    "vk_opaque_front_to_back",
    "vk_solid_split",
    "vk_watertight_seams",
    "vk_vertex_palette",
    "emu_thread",
    "entity_indirect",
    "vk_dry_entities_sink",
    "vk_native_model_walk",
    "vk_cached_clouds",
    "vk_sky_after_opaque",
    "vk_early_alpha",
    "potion_particles",
    "far_block_particles",
    "zoom_key",
    "zoom_easing",
    "zoom_scroll",
];

/// The whole numbers of `graphics`, whose field is the key.
const GRAPHICS_NUMBERS: [&str; 5] = ["render_distance", "weather_opacity", "zoom_amount", "zoom_easing_speed", "depth_fog"];

/// The words of `graphics` (renderer, the enum variants serde wrote in lower case, `zoom_hide`), whose field is the key.
const GRAPHICS_WORDS: [&str; 12] = [
    "renderer",
    "frame_limiter",
    "limiter_point",
    "vk_tier",
    "terrain_path",
    "particle_path",
    "entity_path",
    "gui_path",
    "sky_path",
    "item_path",
    "connected_textures",
    "zoom_hide",
];

/// `particle_amounts` of `graphics`, in the order of the array.
const PARTICLE_KEYS: [&str; 10] = [
    "particle_amount_block_break",
    "particle_amount_explosion",
    "particle_amount_smoke",
    "particle_amount_water",
    "particle_amount_potion",
    "particle_amount_crit",
    "particle_amount_portal",
    "particle_amount_redstone",
    "particle_amount_flame",
    "particle_amount_other",
];

/// `sound_levels` of `graphics`, in the order of the array.
const SOUND_KEYS: [&str; 9] = ["sound_master", "sound_music", "sound_jukebox", "sound_weather", "sound_blocks", "sound_hostile", "sound_friendly", "sound_players", "sound_ambient"];

/// `(object, field, key)` of the nested objects of `graphics` (`details`, `fog`, `mip`, `light_overlay`).
const NESTED: [(&str, &str, &str); 20] = [
    ("details", "sky", "sky"),
    ("details", "stars", "stars"),
    ("details", "sun_moon", "sun_moon"),
    ("details", "clouds", "clouds"),
    ("details", "animated_textures", "animated_textures"),
    ("details", "name_tags", "name_tags"),
    ("details", "beacon_beam", "beacon_beam"),
    ("details", "fps_overlay", "fps_overlay"),
    ("fog", "mode", "fog_mode"),
    ("fog", "start", "fog_start"),
    ("fog", "curve", "fog_curve"),
    ("mip", "levels", "mipmap_levels"),
    ("mip", "anisotropic", "anisotropic"),
    ("light_overlay", "on", "light_overlay"),
    ("light_overlay", "mode", "light_overlay_mode"),
    ("light_overlay", "radius", "light_overlay_radius"),
    ("light_overlay", "red_max", "light_overlay_red"),
    ("light_overlay", "source", "light_overlay_source"),
    ("light_overlay", "hide_safe", "light_overlay_hide_safe"),
    ("details", "fog_scale_percent", "fog_scale"),
];

fn on_off(b: bool) -> String {
    if b { "on" } else { "off" }.to_string()
}

/// A slider's value brought into its range and onto its step grid (the old launcher clamped as well), as the file word. `None`: not a number.
fn slider_word(s: &Setting, n: f64) -> Option<String> {
    let Control::Slider { min, max, step, file_div, .. } = s.control else { return None };
    let shown = (n.round() as i64).clamp(i64::from(min), i64::from(max));
    let on_grid = i64::from(min) + ((shown - i64::from(min)) as f64 / f64::from(step)).round() as i64 * i64::from(step);
    let shown = on_grid.clamp(i64::from(min), i64::from(max)) as i32;
    Some(if file_div == 1 { shown.to_string() } else { format!("{}.{:02}", shown / file_div, shown % file_div).trim_end_matches('0').trim_end_matches('.').to_string() })
}

/// The letter of the flight recorder's capture key from the setting's text: its first letter if that is a free letter, else R (the old rule).
fn flight_key_letter(text: &str) -> String {
    text.trim().chars().next().map(|c| c.to_ascii_uppercase()).filter(|c| c.is_ascii_uppercase() && !FLIGHT_KEYS_TAKEN.contains(*c)).unwrap_or('R').to_string()
}

/// The `key=value` words of the copy of the extension options in a `launcher.json`. A field the file lacks stands for the launcher's own default,
/// which is the game's except for [`mc_settings::LAUNCHER_DIFFERENCES`] (those three are filled in). A value the registry does not accept is dropped.
pub fn launcher_json_values(json: &Value) -> HashMap<String, String> {
    let mut out: HashMap<String, String> = HashMap::new();
    let mut put = |key: &str, word: Option<String>| {
        if let (Some(s), Some(w)) = (setting(key), word) {
            if s.accepts(&w) {
                out.insert(key.to_string(), w);
            }
        }
    };
    let number = |v: &Value| v.as_f64();
    for (field, key) in TOP_BOOLS {
        put(key, json.get(field).and_then(Value::as_bool).map(on_off));
    }
    for (field, key) in TOP_NUMBERS {
        put(key, json.get(field).and_then(number).and_then(|n| setting(key).and_then(|s| slider_word(s, n))));
    }
    put("fill_order", json.get("fast_chunk_fill").and_then(Value::as_bool).map(|b| if b { "fast" } else { "vanilla" }.to_string()));
    put("flight_key", json.get("flight_key").and_then(Value::as_str).map(flight_key_letter));
    put("upscaler", json.get("upscaler").and_then(Value::as_str).map(|u| if u.trim().eq_ignore_ascii_case("nearest") { "nearest" } else { "bilinear" }.to_string()));
    put("cull_leaves", json.get("cull_leaves").and_then(Value::as_u64).map(|d| if d == 0 { "off".to_string() } else { d.min(4).to_string() }));
    if let Some(g) = json.get("graphics").filter(|g| g.is_object()) {
        for key in GRAPHICS_BOOLS {
            put(key, g.get(key).and_then(Value::as_bool).map(on_off));
        }
        for key in GRAPHICS_NUMBERS {
            put(key, g.get(key).and_then(number).and_then(|n| setting(key).and_then(|s| slider_word(s, n))));
        }
        for key in GRAPHICS_WORDS {
            put(key, g.get(key).and_then(Value::as_str).map(str::to_string));
        }
        // (none: the game's own Render Distance / Performance option decides, the key is absent; 0 is Unlimited)
        put("render_distance_gl", g.get("render_distance_gl").and_then(number).and_then(|n| setting("render_distance_gl").and_then(|s| slider_word(s, n))));
        put("fps_limit", g.get("fps_limit").and_then(number).and_then(|n| if n == 0.0 { Some("unlimited".to_string()) } else { setting("fps_limit").and_then(|s| slider_word(s, n)) }));
        for (i, key) in PARTICLE_KEYS.iter().enumerate() {
            put(key, g.get("particle_amounts").and_then(|a| a.get(i)).and_then(number).and_then(|n| setting(key).and_then(|s| slider_word(s, n))));
        }
        for (i, key) in SOUND_KEYS.iter().enumerate() {
            put(key, g.get("sound_levels").and_then(|a| a.get(i)).and_then(number).and_then(|n| setting(key).and_then(|s| slider_word(s, n))));
        }
        for (object, field, key) in NESTED {
            let Some(v) = g.get(object).and_then(|o| o.get(field)) else { continue };
            let word = match (key, v) {
                ("fog_scale", v) => v.as_f64().and_then(|n| setting(key).and_then(|s| slider_word(s, n))),
                (_, Value::Bool(b)) => Some(on_off(*b)),
                (_, Value::Number(n)) => n.as_f64().and_then(|n| setting(key).and_then(|s| slider_word(s, n))),
                (_, Value::String(w)) => Some(w.clone()),
                _ => None,
            };
            put(key, word);
        }
    }
    // (the launcher passed these at every launch with its own default; a launcher.json that never named them stands for that)
    for (key, launcher_default, _) in mc_settings::LAUNCHER_DIFFERENCES {
        out.entry((*key).to_string()).or_insert_with(|| (*launcher_default).to_string());
    }
    out
}

/// A file's text is a format-1 file the game wrote (the first non-blank line is [`mc_settings::file::GAME_MARKER`]).
pub fn is_game_written(text: &str) -> bool {
    text.lines().map(str::trim).find(|l| !l.is_empty()).is_some_and(|l| l.starts_with(mc_settings::file::GAME_MARKER))
}
