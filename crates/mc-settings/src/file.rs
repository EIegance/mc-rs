//! The format of the one settings file, `<game dir>/rust-extensions.txt` (format 2), shared by the game's store (`crates/client/src/settings_store.rs`)
//! and the launcher's (`crates/launcher/src/ext_store.rs`), so the two cannot drift apart: the words, the rule for what is a default, the text a
//! file is written as, and the atomic write. Standard library only.
//!
//! The file: the header [`FORMAT_HEADER`], `# [Page]` comment lines, the keys of the registry in registry order, **only the keys whose value
//! differs from the default** (so a default that changes later reaches a player who never touched the key), and the keys this build does not
//! know at the end.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{Setting, Side, SETTINGS};

/// The file in the game folder.
pub const FILE_NAME: &str = "rust-extensions.txt";
/// The graphics file of format 1 (the launcher's and the game's).
pub const LEGACY_GRAPHICS_FILE: &str = "rust-graphics.txt";
/// The first line of a format-2 file.
pub const FORMAT_HEADER: &str = "# Rust client extensions (format 2)";
/// The first line of a format-1 file the game wrote: such a file holds the newest values.
pub const GAME_MARKER: &str = "# written by the game";

/// A boolean value: `on` / `off`, `true` / `false`, `1` / `0`, `yes` / `no`, any case.
pub fn parse_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "1" | "yes" => Some(true),
        "off" | "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

/// The switch that lets the render scale and the upscaler apply (PT9-NATIVE).
pub const NON_NATIVE_KEY: &str = "non_native_rendering";

/// Whether the file's render scale or upscaler asks for non-native rendering: a scale under 100 or the temporal upscaler. Before the switch existed
/// those keys alone did it, so a file that has one of them and no switch gets the switch on (see [`parse_file`]).
pub fn implies_non_native(file: &HashMap<String, String>) -> bool {
    let scale = file.get("render_scale").and_then(|v| number(v)).is_some_and(|n| n < 100.0);
    let taau = file.get("upscaler").is_some_and(|v| v.trim().eq_ignore_ascii_case("taau"));
    scale || taau
}

/// The `key=value` lines of a file: keys lower-cased, values trimmed, blank lines and `#` comments skipped, the last duplicate wins. A line
/// without `=` is reported (as a warning). A file of a build before the Non-Native Rendering switch that sets a render scale under 100 or the
/// temporal upscaler gets `non_native_rendering=on` (the keys used to apply on their own); [`text_of`] writes an explicit `off` back where that
/// would otherwise happen again.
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
    // `connected_textures` was a choice (off, pack, glass, glass+panes); it is a switch now: off stays off, any other old word is on
    if let Some(v) = map.get_mut("connected_textures") {
        if !matches!(v.to_ascii_lowercase().as_str(), "off" | "false" | "no" | "0" | "on" | "true" | "yes" | "1") && !v.is_empty() {
            *v = "on".to_string();
        }
    }
    if !map.contains_key(NON_NATIVE_KEY) && implies_non_native(&map) {
        map.insert(NON_NATIVE_KEY.to_string(), "on".to_string());
    }
    map
}

/// Whether `text` is a format-2 file (its first non-blank line is the header).
pub fn is_format2(text: &str) -> bool {
    text.lines().map(str::trim).find(|l| !l.is_empty()).is_some_and(|l| l.starts_with(FORMAT_HEADER))
}

/// The number a slider value stands for (`50`, `50%`, `4x`, `1.50`).
fn number(v: &str) -> Option<f64> {
    v.trim().trim_end_matches(['%', 'x']).trim().parse().ok()
}

/// Whether two words of `setting`'s file are the same value (`on` and `true`, `1.0` and `1`).
pub fn same_value(setting: &Setting, a: &str, b: &str) -> bool {
    use crate::Control;
    let words = a.trim().eq_ignore_ascii_case(b.trim());
    match setting.control {
        Control::Toggle => matches!((parse_bool(a), parse_bool(b)), (Some(x), Some(y)) if x == y) || words,
        Control::Slider { .. } => matches!((number(a), number(b)), (Some(x), Some(y)) if x == y) || words,
        Control::Choice(_) | Control::FogCurve | Control::Editor(_) => words,
    }
}

/// Whether `value` is the default of the registry row `setting` for a start with the Vulkan renderer (or not) in a build with the performance
/// layer (or not).
pub fn is_default(setting: &Setting, value: &str, vulkan: bool, perf_layer_build: bool) -> bool {
    setting.default_value(vulkan, perf_layer_build).is_some_and(|d| same_value(setting, value, d))
}

/// Whether the file's renderer is Vulkan (the defaults of `rod_fix` and `lazy_animation` follow the renderer), and whether the build that reads it
/// runs it (`vulkan_build`: a build without the Vulkan renderer starts `gl` whatever the file says). A file that never named a renderer has the
/// registry's default (Vulkan since 2026-11-09); an explicit `gl` is not the default, so the store writes it.
pub fn renderers(file: &HashMap<String, String>, vulkan_build: bool) -> (bool, bool) {
    let named = match file.get("renderer") {
        Some(v) => v.trim().eq_ignore_ascii_case("vulkan"),
        None => crate::setting("renderer").and_then(|s| s.default_value(false, false)) == Some("vulkan"),
    };
    (named, named && vulkan_build)
}

/// Keys this build no longer has (`(key, why)`). A file that still names one loads without a warning and the key is no setting; the saved file
/// drops it, so a removed key does not stay in every file (a later setting may reuse the name). Add a row when a setting is removed.
pub const REMOVED_KEYS: &[(&str, &str)] = &[
    ("vk_table_cull", "Table Culling, removed"),
    ("surface_ruins", "moved to the world gen config (World Studio)"),
    ("deep_ruins", "moved to the world gen config (World Studio)"),
    ("smooth_skies", "always on, user 2026-11-19"),
];

/// The text of the file for the `key=value` map `file`: the header, the keys of the registry that differ from their default in registry order (a
/// `# [Page]` line where the page changes), then the keys the registry does not know, sorted. `is_default(setting, value, vulkan)` says whether
/// a value is a default for a start with that renderer; a value is dropped only if it is one for the renderer the file names AND for the one the
/// reading build runs (a file that names Vulkan keeps its `rod_fix=on` in a build without Vulkan, where the same word is not the default).
pub fn text_of(file: &HashMap<String, String>, vulkan_build: bool, is_default: &dyn Fn(&Setting, &str, bool) -> bool) -> String {
    let (named, runs) = renderers(file, vulkan_build);
    let mut out = format!("{FORMAT_HEADER}\n# only the values that differ from the defaults are listed; a key left out has its default\n");
    let mut page = None;
    let mut known: HashSet<&str> = HashSet::new();
    for s in SETTINGS.iter().filter(|s| s.side != Side::Dedicated) {
        known.insert(s.key);
        let Some(v) = file.get(s.key) else { continue };
        // (an `off` is kept where the scale or the upscaler would turn the switch on again when the file is read)
        let keep_off = s.key == NON_NATIVE_KEY && implies_non_native(file);
        if is_default(s, v, named) && (named == runs || is_default(s, v, runs)) && !keep_off {
            continue;
        }
        if page != Some(s.page) {
            page = Some(s.page);
            out.push_str(&format!("# [{}]\n", crate::page(s.page).title));
        }
        out.push_str(&format!("{}={v}\n", s.key));
    }
    let mut rest: Vec<&String> = file.keys().filter(|k| !known.contains(k.as_str())).collect();
    rest.sort();
    for k in rest.into_iter().filter(|k| !REMOVED_KEYS.iter().any(|(r, _)| *r == k.as_str())) {
        out.push_str(&format!("{k}={}\n", file[k]));
    }
    out
}

/// The key that records how many one-time migrations of the values ran in this file (not a setting: a key this build does not list, so it
/// stays at the end of the file; a file without it has run none).
pub const MIGRATION_KEY: &str = "settings_migration";
/// The number of one-time migrations [`migrate`] knows. 1: `vk_solid_split` back to `auto` (user 2026-11-14). 2: the duplicate switches the user dropped
/// (2026-11-25: `potion_particles`, `far_block_particles`, `clouds`, `uncapped_fps`, `lod_fade`).
pub const MIGRATION_LEVEL: u32 = 2;

/// Runs the one-time value migrations this file has not had yet and records that in [`MIGRATION_KEY`]. True when the map changed (the caller
/// writes the file). After a run the player's own later choices stay: the marker is what keeps a migration from running again.
/// 1: Early-Z Terrain (`vk_solid_split`) is set to `auto` whatever it was, so everybody gets what the auto test picks; a later `on` / `off` sticks.
pub fn migrate(map: &mut HashMap<String, String>) -> bool {
    let level = map.get(MIGRATION_KEY).and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
    if level >= MIGRATION_LEVEL {
        return false;
    }
    if level < 1 {
        map.insert("vk_solid_split".to_string(), "auto".to_string());
    }
    if level < 2 {
        migrate_duplicates(map);
    }
    map.insert(MIGRATION_KEY.to_string(), MIGRATION_LEVEL.to_string());
    true
}

/// Migration 2 (user 2026-11-25, one switch per effect): each retired switch is folded into the one that stays, an explicit choice of the staying one winning.
/// - `potion_particles=off` / `far_block_particles=off` become `particle_amount_potion=0` / `particle_amount_block_break=0` (the sliders do the same job);
/// - `clouds=off` is dropped (vanilla's Clouds option in Video Settings decides);
/// - `uncapped_fps=on` becomes `fps_limit=unlimited`;
/// - the two fade-in switches become `chunk_fade_in`, now on by default: on when either old one was on (`lod_fade` was on by default, `chunk_fade_in` off), so
///   `chunk_fade_in=off` is written only when both were off.
///
/// The retired keys are removed; the typed views still parse them, so a file that is edited back by hand loads.
fn migrate_duplicates(map: &mut HashMap<String, String>) {
    let is_on = |v: Option<String>, default: bool| v.map_or(default, |v| matches!(v.trim().to_ascii_lowercase().as_str(), "on" | "true" | "yes" | "1"));
    let is_off = |v: &Option<String>| v.as_ref().is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "false" | "no" | "0"));
    for (old, slider) in [("potion_particles", "particle_amount_potion"), ("far_block_particles", "particle_amount_block_break")] {
        let was = map.remove(old);
        if is_off(&was) {
            map.entry(slider.to_string()).or_insert_with(|| "0".to_string());
        }
    }
    map.remove("clouds");
    if is_on(map.remove("uncapped_fps"), false) {
        map.entry("fps_limit".to_string()).or_insert_with(|| "unlimited".to_string());
    }
    let chunk = is_on(map.remove("chunk_fade_in"), false);
    let lod = is_on(map.remove("lod_fade"), true);
    if !chunk && !lod {
        map.insert("chunk_fade_in".to_string(), "off".to_string());
    }
}

/// The name of the override variable of a key: `MC_OPT_CTRL_SPRINT`.
pub fn opt_var(key: &str) -> String {
    format!("MC_OPT_{}", key.to_ascii_uppercase())
}

/// Every environment variable that sets a client option: `MC_OPT_<KEY>` and the old names of the registry (`env_aliases`), for each client key.
/// The launcher removes them from the game it starts, so the file is the only say.
pub fn option_variables() -> Vec<String> {
    let mut v: Vec<String> = SETTINGS.iter().filter(|s| s.side != Side::Dedicated).flat_map(|s| std::iter::once(opt_var(s.key)).chain(s.env_aliases.iter().map(|a| (*a).to_string()))).collect();
    v.sort();
    v.dedup();
    v
}

/// `<path>.old`
pub fn old_name(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".old");
    PathBuf::from(s)
}

/// The modification time of a file.
pub fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Writes `text` to `path` through a temporary file and a rename, so a reader never sees half a file.
pub fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// [`write_atomic`] for any bytes, with `<file name>.tmp` as the temporary file (an existing extension is kept): the launcher's and the Server
/// Manager's own files (`profiles.json`, `manager.json`, `server.properties`) are never left truncated by a crash or a power loss.
pub fn write_atomic_bytes(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".tmp");
    let tmp = path.with_file_name(name);
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_atomic_bytes_replaces_the_file_and_leaves_no_temporary() {
        let dir = std::env::temp_dir().join(format!("mc-wab-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("profiles.json");
        write_atomic_bytes(&p, b"one").unwrap();
        write_atomic_bytes(&p, b"two").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"two");
        assert!(!dir.join("profiles.json.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn map(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect()
    }

    fn rule(s: &Setting, v: &str, vulkan: bool) -> bool {
        is_default(s, v, vulkan, true)
    }

    /// `connected_textures` was a choice (off, pack, glass, glass+panes) and is a switch now: off stays off, any other old word reads as on.
    #[test]
    fn the_old_connected_textures_words_become_a_switch() {
        let read = |v: &str| parse_file(&format!("connected_textures={v}"), &mut Vec::new()).get("connected_textures").cloned();
        assert_eq!(read("off").as_deref(), Some("off"));
        for old in ["pack", "glass", "glass+panes", "Glass+Panes", "on"] {
            assert_eq!(read(old).as_deref(), Some("on"), "{old}");
        }
        // (on is the default: an old file's `pack` is not listed when written back, an `off` is)
        let s = crate::SETTINGS.iter().find(|s| s.key == "connected_textures").unwrap();
        assert!(s.accepts("on") && s.accepts("off") && !s.accepts("pack"));
        assert!(is_default(s, "on", true, true) && !is_default(s, "off", true, true));
    }

    /// PT9-NATIVE: a file from before the switch that has a render scale under 100 or TAAU gets the switch on when read; an explicit `off` stays in
    /// the written file (the default would be dropped, and the next read would turn it on again).
    #[test]
    fn a_non_native_scale_in_an_old_file_turns_the_switch_on_and_an_explicit_off_survives() {
        for old in ["render_scale=50", "render_scale = 75%", "upscaler=taau", "render_scale=50\nupscaler=fsr"] {
            let m = parse_file(old, &mut Vec::new());
            assert_eq!(m.get(NON_NATIVE_KEY).map(String::as_str), Some("on"), "{old}");
        }
        for plain in ["", "render_scale=100", "upscaler=fsr", "upscaler=nearest", "sky=off"] {
            assert!(!parse_file(plain, &mut Vec::new()).contains_key(NON_NATIVE_KEY), "{plain}");
        }
        // the player's own choice is never overridden
        let m = parse_file("render_scale=50\nnon_native_rendering=off", &mut Vec::new());
        assert_eq!(m.get(NON_NATIVE_KEY).map(String::as_str), Some("off"));
        // written back: the on is listed; the off is listed too while the scale is non-native, and dropped (a default) when it is not
        let text = text_of(&m, true, &rule);
        assert!(text.contains("non_native_rendering=off\n") && text.contains("render_scale=50\n"), "{text}");
        assert_eq!(parse_file(&text, &mut Vec::new()), m, "reads back the same: no second migration");
        let native = parse_file("render_scale=100\nnon_native_rendering=off", &mut Vec::new());
        assert!(!text_of(&native, true, &rule).contains("non_native_rendering"));
        let on = parse_file("render_scale=50", &mut Vec::new());
        assert!(text_of(&on, true, &rule).contains("non_native_rendering=on\n"));
    }

    /// The one-time Early-Z reset: on / off become auto once, the marker is written and survives the file's text, a later choice sticks, a fresh
    /// file only gets the marker.
    #[test]
    fn the_one_time_migration_resets_early_z_to_auto_once_and_a_later_choice_sticks() {
        for old in ["on", "off", "auto"] {
            let mut m = map(&[("vk_solid_split", old), ("sky", "off")]);
            assert!(migrate(&mut m), "{old}");
            assert_eq!(m.get("vk_solid_split").map(String::as_str), Some("auto"));
            assert_eq!(m.get(MIGRATION_KEY).map(String::as_str), Some("2"));
            assert_eq!(m.get("sky").map(String::as_str), Some("off"), "other keys are untouched");
            // (through the written text: the default is dropped, the marker stays, and the second launch changes nothing)
            let text = text_of(&m, true, &rule);
            assert!(text.contains("settings_migration=2\n") && !text.contains("vk_solid_split"), "{text}");
            let mut again = parse_file(&text, &mut Vec::new());
            assert!(!migrate(&mut again));
            // the player picks off afterwards: it sticks
            again.insert("vk_solid_split".to_string(), "off".to_string());
            let mut third = parse_file(&text_of(&again, true, &rule), &mut Vec::new());
            assert!(!migrate(&mut third));
            assert_eq!(third.get("vk_solid_split").map(String::as_str), Some("off"));
        }
        // a fresh install: nothing set, the marker is recorded (so its first choice sticks), the key stays at its default
        let mut fresh = HashMap::new();
        assert!(migrate(&mut fresh));
        assert!(!text_of(&fresh, true, &rule).contains("vk_solid_split"));
        assert!(!migrate(&mut fresh));
        // a marker that is not a number counts as none
        let mut bad = map(&[(MIGRATION_KEY, "x"), ("vk_solid_split", "on")]);
        assert!(migrate(&mut bad) && bad["vk_solid_split"] == "auto");
    }

    #[test]
    fn the_text_lists_only_what_differs_from_the_default_in_registry_order_with_unknown_keys_last() {
        let m = map(&[("zoom_amount", "6"), ("sky", "on"), ("clouds", "off"), ("stars", "TRUE"), ("zzz", "1"), ("aaa", "2")]);
        let text = text_of(&m, true, &rule);
        assert_eq!(text.lines().next(), Some(FORMAT_HEADER));
        let body: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(body, ["clouds=off", "zoom_amount=6", "aaa=2", "zzz=1"], "{text}");
        assert!(is_format2(&text));
        assert_eq!(parse_file(&text, &mut Vec::new()), map(&[("zoom_amount", "6"), ("clouds", "off"), ("zzz", "1"), ("aaa", "2")]));
    }

    #[test]
    fn a_default_that_follows_the_renderer_is_dropped_only_where_the_reading_build_agrees() {
        let m = map(&[("renderer", "vulkan"), ("rod_fix", "on")]);
        // (Vulkan is the default renderer: not listed; an explicit gl is)
        assert!(!text_of(&m, true, &rule).contains("renderer") && !text_of(&m, true, &rule).contains("rod_fix"));
        assert!(text_of(&map(&[("renderer", "gl")]), true, &rule).contains("renderer=gl\n"));
        // a build without Vulkan starts OpenGL, where `on` is not the default
        assert!(text_of(&m, false, &rule).contains("rod_fix=on"));
        assert_eq!(renderers(&m, true), (true, true));
        assert_eq!(renderers(&m, false), (true, false));
    }

    #[test]
    fn the_same_value_in_other_words_is_a_default() {
        let sky = crate::setting("sky").unwrap();
        assert!(same_value(sky, "TRUE", "on") && same_value(sky, "1", "yes") && !same_value(sky, "off", "on"));
        let fog = crate::setting("fog_scale").unwrap();
        assert!(same_value(fog, "1.00", "1") && same_value(fog, "100%", "100") && !same_value(fog, "1.5", "1"));
        assert_eq!(parse_bool(" Off "), Some(false));
        assert_eq!(parse_bool("maybe"), None);
    }

    #[test]
    fn every_old_variable_name_and_the_override_of_each_client_key_is_listed() {
        let v = option_variables();
        for name in ["MC_OPT_SKY", "MC_GFX_SKY", "MC_PERF_LAYER", "MC_BG_FPS", "MC_CTRL_SPRINT", "MC_LAZY_ANIMATION", "MC_OPT_SHARE_SKIN"] {
            assert!(v.iter().any(|n| n == name), "{name}");
        }
        assert!(!v.iter().any(|n| n.contains("MAX_LOD_RENDER")), "the dedicated server's keys are not the client's");
        let mut sorted = v.clone();
        sorted.dedup();
        assert_eq!(sorted, v);
    }

    /// User 2026-11-25, one switch per effect: the retired duplicates are folded into the switch that stays, once, and a later choice sticks.
    #[test]
    fn the_duplicate_switches_are_folded_into_the_one_that_stays() {
        // the two particle toggles: an old `off` is 0% of that group; `on` is the default and just goes
        let mut m = map(&[("potion_particles", "off"), ("far_block_particles", "on"), ("sky", "off")]);
        assert!(migrate(&mut m));
        assert_eq!((m.get("particle_amount_potion").map(String::as_str), m.get("potion_particles"), m.get("far_block_particles")), (Some("0"), None, None));
        assert!(!m.contains_key("particle_amount_block_break") && m.get("sky").map(String::as_str) == Some("off"));
        // an explicit slider wins over the old toggle
        let mut m = map(&[("far_block_particles", "off"), ("particle_amount_block_break", "40")]);
        migrate(&mut m);
        assert_eq!(m.get("particle_amount_block_break").map(String::as_str), Some("40"));
        // clouds: dropped (vanilla's Clouds option decides); uncapped: Max FPS Unlimited, unless a cap was chosen
        let mut m = map(&[("clouds", "off"), ("uncapped_fps", "on")]);
        migrate(&mut m);
        assert_eq!((m.get("clouds"), m.get("uncapped_fps"), m.get("fps_limit").map(String::as_str)), (None, None, Some("unlimited")));
        let mut m = map(&[("uncapped_fps", "on"), ("fps_limit", "90")]);
        migrate(&mut m);
        assert_eq!(m.get("fps_limit").map(String::as_str), Some("90"));
        let mut m = map(&[("uncapped_fps", "off")]);
        migrate(&mut m);
        assert!(!m.contains_key("fps_limit") && !m.contains_key("uncapped_fps"));
        // the fade-in switches: either on is on (nothing to write, on is the default); both off stays off
        for (pairs, off) in [
            (vec![], false),
            (vec![("chunk_fade_in", "on")], false),
            (vec![("chunk_fade_in", "on"), ("lod_fade", "off")], false),
            (vec![("lod_fade", "off")], true),
            (vec![("lod_fade", "off"), ("chunk_fade_in", "off")], true),
            (vec![("lod_fade", "on"), ("chunk_fade_in", "off")], false),
        ] {
            let mut m = map(&pairs);
            migrate(&mut m);
            assert_eq!(m.get("chunk_fade_in").map(String::as_str), off.then_some("off"), "{pairs:?}");
            assert!(!m.contains_key("lod_fade"), "{pairs:?}");
        }
        // it runs once: a file at level 2 keeps what the player sets afterwards, and a level 1 file gets only this migration
        let mut again = map(&[(MIGRATION_KEY, "2"), ("potion_particles", "off"), ("lod_fade", "off")]);
        assert!(!migrate(&mut again));
        assert_eq!(again.get("potion_particles").map(String::as_str), Some("off"));
        let mut one = map(&[(MIGRATION_KEY, "1"), ("vk_solid_split", "on"), ("potion_particles", "off")]);
        assert!(migrate(&mut one));
        assert_eq!((one.get("vk_solid_split").map(String::as_str), one.get("particle_amount_potion").map(String::as_str)), (Some("on"), Some("0")), "level 1 does not run again");
    }

    #[test]
    fn writing_is_atomic_and_old_files_get_a_suffix() {
        let dir = std::env::temp_dir().join(format!("mc-settings-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        write_atomic(&path, "a=1\n").unwrap();
        write_atomic(&path, "a=2\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a=2\n");
        assert!(!dir.join("rust-extensions.txt.tmp").exists() && modified(&path).is_some());
        assert_eq!(old_name(&path).file_name().unwrap(), "rust-extensions.txt.old");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
