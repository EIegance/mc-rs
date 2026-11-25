//! Tests of SET-5: the launch command names the file and carries no option, the migration of what the launcher kept before moves every value into
//! `rust-extensions.txt` (format 2), and a value changed in the game shows in the launcher and the other way round.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, SystemTime};

use mc_settings::file::{is_default, parse_file, text_of, write_atomic, FILE_NAME, FORMAT_HEADER, LEGACY_GRAPHICS_FILE};

use super::tests::scratch_layout;
use super::*;
use crate::build_features::BuildFeatures;
use crate::ext_store::{ExtStore, Opened};
use crate::legacy;

/// The sample files of the launcher's and the client's tests (every key, none at the launcher's default).
const GRAPHICS_SAMPLE: &str = include_str!("../../client/testdata/rust-graphics-sample.txt");
const EXTENSIONS_SAMPLE: &str = include_str!("../../client/testdata/rust-extensions-sample.txt");
/// The `launcher.json` of a launcher before SET-5 whose options stand for the same values.
const LAUNCHER_JSON: &str = include_str!("../testdata/launcher-sample.json");
const GAME_MARKER: &str = include_str!("../../client/testdata/game-marker.txt");

/// A build without Vulkan or the performance layer found (nothing read): the conservative case.
fn unknown() -> BuildFeatures {
    BuildFeatures::default()
}

fn sample_map() -> HashMap<String, String> {
    let mut m = parse_file(GRAPHICS_SAMPLE, &mut Vec::new());
    m.extend(parse_file(EXTENSIONS_SAMPLE, &mut Vec::new()));
    m
}

/// What the migration must write for the samples: every key, except the three the samples spell with the game's default (`announce_achievements=off`
/// and `entity_parallel=off`, which are not the launcher's default but are the game's, and `renderer=vulkan`, the default
/// since VULKAN-DEFAULT: a default is not written). `stats_per_world=off` is a chosen value now (the default is on) and stays.
/// The files alone write `stats_survival_only=off` (not the game's default, which is on); a launcher json that lacks it gets the game's on,
/// which is not written (see `launcher_default_on`).
fn expected() -> HashMap<String, String> {
    let mut m = sample_map();
    // (defaults are not written: `server_relight` is on by default since the 0.7.13 playtest, `chunk_fade_in` since the one Fade In switch of 2026-11-25; the samples still say on)
    for k in ["announce_achievements", "chunk_fade_in", "entity_parallel", "renderer", "server_relight"] {
        assert!(m.remove(k).is_some());
    }
    m
}

/// `expected()` for a store migrated from a launcher json with the sample files beside it: the sample's `stats_survival_only=off` is in
/// the files, so it stays (the json alone would give the game's default, which is not written).
fn launcher_default_on() -> HashMap<String, String> {
    expected()
}

/// The keys the `launcher.json` of the launcher before SET-5 carried, as `legacy.rs` reads them (its fields, the nested `graphics` object and
/// the derived ones). FROZEN: the old format never gains a field, so this list never changes. Every other registry key is new (see
/// [`not_in_launcher_json`]), which keeps a new option from editing this file.
const OLD_LAUNCHER_JSON_KEYS: [&str; 105] = [
    "animated_textures", "anisotropic", "announce_achievements", "background_fps", "beacon_beam", "client_relight", "clouds",
    "connected_textures", "ctrl_sprint", "cull_leaves", "depth_fog", "emu_thread", "enchanting_hints", "enchanting_rework",
    "entity_distance", "entity_indirect", "entity_path", "far_block_particles", "fill_order", "flight_key", "flight_recorder",
    "flight_seconds", "fog_curve", "fog_mode", "fog_scale", "fog_start", "fps_limit", "fps_overlay", "frame_limiter", "gpu_culling",
    "gui_path", "instant_travel", "item_path", "lazy_animation", "light_overlay", "light_overlay_hide_safe", "light_overlay_mode",
    "light_overlay_radius", "light_overlay_red", "light_overlay_source", "limiter_point", "mipmap_levels", "modern_stats_screen",
    "name_tags", "occlusion_culling", "particle_amount_block_break", "particle_amount_crit", "particle_amount_explosion",
    "particle_amount_flame", "particle_amount_other", "particle_amount_portal", "particle_amount_potion", "particle_amount_redstone",
    "particle_amount_smoke", "particle_amount_water", "particle_culling", "particle_path", "perf_layer", "potion_particles",
    "render_distance", "render_distance_gl", "render_scale", "renderer", "rod_fix", "section_graph", "section_graph_gl",
    "server_view_distance", "share_skin", "simulation_distance", "skin_transparency", "sky", "sky_path", "slab_shading_fix",
    "sound_ambient", "sound_blocks", "sound_friendly", "sound_hostile", "sound_jukebox", "sound_master", "sound_music", "sound_players",
    "sound_weather", "stars", "stats_per_world", "sun_moon", "terrain_path", "uncapped_fps", "upscaler", "vk_cached_clouds",
    "vk_dry_entities_sink", "vk_gpu_translucent", "vk_native_model_walk", "vk_opaque_front_to_back", "vk_sky_after_opaque", "vk_solid_split", "vk_tier",
    "vk_vertex_palette", "vk_watertight_seams", "weather_opacity", "zoom_amount", "zoom_easing", "zoom_easing_speed", "zoom_hide",
    "zoom_key", "zoom_scroll",
];

/// The client keys the old `launcher.json` never had, derived from the registry: an option added to the registry is covered with no edit here.
fn not_in_launcher_json() -> Vec<&'static str> {
    mc_settings::client_keys().filter(|k| !OLD_LAUNCHER_JSON_KEYS.contains(k)).collect()
}

/// Every frozen key is still a client key of the registry (a rename would otherwise break the migration silently).
#[test]
fn every_old_launcher_json_key_is_still_a_registry_key() {
    for k in OLD_LAUNCHER_JSON_KEYS {
        assert!(mc_settings::setting(k).is_some_and(|s| s.side != mc_settings::Side::Dedicated), "{k} is not a client key of the registry");
    }
}

fn without_new_keys(mut m: HashMap<String, String>) -> HashMap<String, String> {
    for k in not_in_launcher_json() {
        m.remove(k);
    }
    m
}

fn read_map(dir: &Path) -> HashMap<String, String> {
    parse_file(&std::fs::read_to_string(dir.join(FILE_NAME)).unwrap(), &mut Vec::new())
}

fn diff(want: &HashMap<String, String>, got: &HashMap<String, String>) -> String {
    let mut out = Vec::new();
    for (k, v) in want {
        if got.get(k) != Some(v) {
            out.push(format!("{k}: want {v}, got {:?}", got.get(k)));
        }
    }
    for k in got.keys().filter(|k| !want.contains_key(*k)) {
        out.push(format!("{k}: not wanted, got {:?}", got.get(k)));
    }
    out.sort();
    out.join("\n")
}

fn set_mtime(path: &Path, ahead: u64) {
    let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() + Duration::from_secs(ahead)).unwrap();
}

/// What the game's store writes after an edit: the map in the shared text (the game's `Store::save` is `text_of` + `write_atomic`).
fn game_writes(path: &Path, edit: &[(&str, &str)]) {
    let mut m = parse_file(&std::fs::read_to_string(path).unwrap(), &mut Vec::new());
    for (k, v) in edit {
        m.insert((*k).to_string(), (*v).to_string());
    }
    write_atomic(path, &text_of(&m, true, &|s, v, vk| is_default(s, v, vk, true))).unwrap();
}

// ---- the launch command ---------------------------------------------------------------------------------------------------------------

#[test]
fn the_launch_command_names_the_file_and_carries_no_option() {
    let layout = scratch_layout("set5-launch");
    let cmd = layout.client_command(Build::Rust, &Settings::default(), None, None).expect("command");
    let args = args_of(&cmd);
    let at = args.iter().position(|a| a == "--extensions").expect("the flag");
    let path = std::path::PathBuf::from(&args[at + 1]);
    assert_eq!(path, layout.game_dir(Build::Rust, Side::Client).join(FILE_NAME));
    // no option flag (the file is the only way), and no `--graphics`
    for flag in [
        "--graphics",
        "--ctrl-sprint",
        "--vanilla-dimension-screen",
        "--entity-distance",
        "--occlusion-culling",
        "--skin-transparency",
        "--cull-leaves",
        "--render-scale",
        "--upscaler",
        "--stats-per-world",
        "--modern-stats-screen",
        "--no-share-skin",
    ] {
        assert!(!args.iter().any(|a| a == flag), "{flag}");
    }
    // no option variable is set; every one the game knows is removed, so the launcher's own environment never overrides the file
    let set: Vec<_> = cmd.get_envs().filter(|(_, v)| v.is_some()).map(|(k, _)| k.to_string_lossy().into_owned()).collect();
    assert!(set.is_empty(), "variables set: {set:?}");
    for name in mc_settings::file::option_variables().into_iter().chain(["MC_GRAPHICS".to_string()]) {
        assert_eq!(env_of(&cmd, &name), vec![None], "{name}");
    }
    // spot checks of the old names: a performance layer, a background cap, a graphics override
    for name in ["MC_PERF_LAYER", "MC_BG_FPS", "MC_GFX_RENDERER", "MC_GFX_PARTICLE_AMOUNT_SMOKE", "MC_OPT_RENDERER", "MC_CTRL_SPRINT"] {
        assert_eq!(env_of(&cmd, name), vec![None], "{name}");
    }
    // starting writes nothing: neither the old graphics file nor the new one
    assert!(!layout.game_dir(Build::Rust, Side::Client).join(LEGACY_GRAPHICS_FILE).exists());
    assert!(!path.exists());
    // the profile's statistics folder is a path, not an option
    assert!(args.iter().any(|a| a == "--stats-dir"));
    // the Java builds know no such flag
    let java = layout.client_command(Build::Original, &Settings::default(), None, None).expect("java command");
    assert!(!args_of(&java).iter().any(|a| a == "--extensions"));
    let _ = std::fs::remove_dir_all(&layout.root);
}

fn args_of(cmd: &Command) -> Vec<String> {
    cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
}

fn env_of(cmd: &Command, key: &str) -> Vec<Option<std::ffi::OsString>> {
    cmd.get_envs().filter(|(k, _)| *k == key).map(|(_, v)| v.map(|v| v.to_owned())).collect()
}

#[test]
fn an_old_launcher_json_still_loads_and_loses_the_options_at_its_next_save() {
    let s: Settings = serde_json::from_str(LAUNCHER_JSON).unwrap();
    assert_eq!((s.username.as_str(), s.build, s.memory_mb, s.launcher_dark), ("Steve", Build::Rust, 2048, true));
    let back = serde_json::to_value(&s).unwrap();
    for gone in ["graphics", "ctrl_sprint", "perf_layer", "stats_per_world", "render_scale"] {
        assert!(back.get(gone).is_none(), "{gone}");
    }
    // the launcher's own settings of a fresh install
    let fresh: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!((fresh.build, fresh.memory_mb, fresh.server_port), (Build::Named, 1024, 25565));
}

// ---- migration ------------------------------------------------------------------------------------------------------------------------

#[test]
fn the_launcher_written_files_migrate_into_format_2_without_losing_a_value() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(LEGACY_GRAPHICS_FILE), GRAPHICS_SAMPLE).unwrap();
    std::fs::write(dir.path().join(FILE_NAME), EXTENSIONS_SAMPLE).unwrap();
    let (store, opened) = ExtStore::open(dir.path(), None, unknown());
    let Opened::Migrated(kept) = opened else { panic!("not migrated") };
    assert_eq!(kept.len(), 2, "{kept:?}");
    let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
    assert!(text.starts_with(FORMAT_HEADER), "{text}");
    assert_eq!(diff(&expected(), &read_map(dir.path())), "");
    // (renderer=vulkan is the default: not written, and still what the store reports)
    assert_eq!(store.get("renderer"), None);
    assert_eq!(store.effective(mc_settings::setting("renderer").unwrap()).as_deref(), Some("vulkan"));
    // nothing is deleted: the old files are kept as `.old`, the graphics file is renamed
    assert_eq!(std::fs::read_to_string(dir.path().join("rust-extensions.txt.old")).unwrap(), EXTENSIONS_SAMPLE);
    assert_eq!(std::fs::read_to_string(dir.path().join("rust-graphics.txt.old")).unwrap(), GRAPHICS_SAMPLE);
    assert!(!dir.path().join(LEGACY_GRAPHICS_FILE).exists());
    // the second start finds format 2 and changes nothing
    let (again, opened) = ExtStore::open(dir.path(), None, unknown());
    assert_eq!(opened, Opened::Plain);
    assert_eq!(diff(&expected(), &parse_file(&again.text(), &mut Vec::new())), "");
}

#[test]
fn an_old_launcher_json_migrates_into_format_2_without_losing_a_value() {
    let json: serde_json::Value = serde_json::from_str(LAUNCHER_JSON).unwrap();
    // every key of the samples is read out of the json fields (before the defaults are dropped)
    let all = legacy::launcher_json_values(&json);
    assert_eq!(diff(&without_new_keys(sample_map()), &without_new_keys(all.clone())), "");
    let dir = tempfile::tempdir().unwrap();
    let (_, opened) = ExtStore::open(dir.path(), Some(&json), unknown());
    assert!(matches!(opened, Opened::Migrated(_)));
    // (the json's render scale of 75 turns the Non-Native Rendering switch on when the file is read: PT9-NATIVE)
    let mut want = without_new_keys(expected());
    want.insert("non_native_rendering".into(), "on".into());
    // (a key the json does not know gets the game's default, on: not written)
    want.remove("stats_survival_only");
    assert_eq!(diff(&want, &read_map(dir.path())), "");
}

#[test]
fn the_json_and_the_files_together_give_the_same_file() {
    let json: serde_json::Value = serde_json::from_str(LAUNCHER_JSON).unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(LEGACY_GRAPHICS_FILE), GRAPHICS_SAMPLE).unwrap();
    std::fs::write(dir.path().join(FILE_NAME), EXTENSIONS_SAMPLE).unwrap();
    let _ = ExtStore::open(dir.path(), Some(&json), unknown());
    assert_eq!(diff(&launcher_default_on(), &read_map(dir.path())), "");
}

#[test]
fn the_newest_value_wins_the_game_over_the_json_over_the_launcher_files() {
    // fog_mode: launcher-written file preset, launcher.json curve, game-written file vanilla (the default, so it is not written)
    // sky: launcher-written file on, launcher.json off (the player changed it in the launcher after the last start)
    // clouds: only in the game-written file
    let json = serde_json::json!({ "graphics": { "fog": { "mode": "curve" }, "details": { "sky": false } } });
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(LEGACY_GRAPHICS_FILE), "# written by the launcher\nfog_mode=preset\nsky=on\nstars=off\n").unwrap();
    std::fs::write(dir.path().join(FILE_NAME), format!("{}\nfog_mode=vanilla\nclouds=off\n", GAME_MARKER.trim_end())).unwrap();
    let (store, _) = ExtStore::open(dir.path(), Some(&json), unknown());
    assert_eq!(store.get("fog_mode"), None, "the game's vanilla is the default");
    assert_eq!(store.get("sky"), Some("off"), "launcher.json is newer than the launcher's file");
    assert_eq!(store.get("clouds"), Some("off"));
    assert_eq!(store.get("stars"), Some("off"));
    // the unreadable parts of the json are left out, not guessed
    let odd = serde_json::json!({ "graphics": { "renderer": "metal", "fps_limit": 0, "render_distance_gl": null }, "flight_key": "S", "cull_leaves": 9 });
    let v = legacy::launcher_json_values(&odd);
    assert_eq!(v.get("renderer"), None);
    assert_eq!(v.get("fps_limit").map(String::as_str), Some("unlimited"));
    assert_eq!(v.get("render_distance_gl"), None);
    assert_eq!(v.get("flight_key").map(String::as_str), Some("R"), "S is F3 + S in 1.6.4");
    assert_eq!(v.get("cull_leaves").map(String::as_str), Some("4"));
}

#[test]
fn what_the_launcher_passed_at_every_launch_with_its_own_default_stays() {
    // a launcher.json that never named the two keys stands for the launcher's value (it passed it at each launch); stats_per_world is the game's
    // default now, so nothing is written for it
    let json = serde_json::json!({ "username": "Steve" });
    let dir = tempfile::tempdir().unwrap();
    let perf = BuildFeatures { found: true, vulkan: false, perf_layer: true };
    let (store, _) = ExtStore::open(dir.path(), Some(&json), perf);
    assert_eq!(store.get("stats_per_world"), None, "on is the one default now");
    assert_eq!(store.get("render_distance"), Some("12"));
    assert_eq!(store.get("occlusion_culling"), None, "on is the default of a build with the performance layer");
    // the same file for a build the launcher could not read keeps `occlusion_culling=on` (it is not the default of the faithful core)
    let dir2 = tempfile::tempdir().unwrap();
    let (store, _) = ExtStore::open(dir2.path(), Some(&json), unknown());
    assert_eq!(store.get("occlusion_culling"), Some("on"));
}

#[test]
fn nothing_to_migrate_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (store, opened) = ExtStore::open(dir.path(), None, unknown());
    assert_eq!(opened, Opened::Plain);
    assert!(!dir.path().join(FILE_NAME).exists());
    assert_eq!(store.get("sky"), None);
}

// ---- the file -------------------------------------------------------------------------------------------------------------------------

#[test]
fn the_file_lists_only_the_values_that_differ_from_the_defaults_and_keeps_unknown_keys() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ExtStore::new(dir.path().join(FILE_NAME), HashMap::new(), BuildFeatures { found: true, vulkan: true, perf_layer: true });
    store.set("future_key", Some("1"));
    assert!(store.set("clouds", Some("off")));
    assert!(!store.set("stars", Some("on")), "the default is not a change");
    assert!(store.set("zoom_amount", Some("6")));
    let text = std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap();
    assert_eq!(text.lines().next(), Some(FORMAT_HEADER));
    let keys: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
    // registry order (Details before Zoom), the unknown key last
    assert_eq!(keys, ["clouds=off", "zoom_amount=6", "future_key=1"], "{text}");
    assert!(text.contains("# [Fog, Sky & Clouds]\nclouds=off\n") && text.contains("# [Camera]\nzoom_amount=6\n"), "{text}");
    // back to the default: the line goes
    assert!(store.set("clouds", Some("on")));
    assert!(!std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap().contains("clouds"));
    // Render Distance has no default: the Game Setting notch removes the key, any number is kept
    assert!(store.set("render_distance", Some("12")));
    assert_eq!(store.get("render_distance"), Some("12"));
    assert!(store.set("render_distance", None));
    assert_eq!(store.get("render_distance"), None);
}

#[test]
fn the_defaults_that_follow_the_renderer_and_the_build() {
    let dir = tempfile::tempdir().unwrap();
    let vk = BuildFeatures { found: true, vulkan: true, perf_layer: true };
    let mut store = ExtStore::new(dir.path().join(FILE_NAME), HashMap::new(), vk);
    let rod = mc_settings::setting("rod_fix").unwrap();
    let renderer = mc_settings::setting("renderer").unwrap();
    // (VULKAN-DEFAULT: a file that names no renderer has Vulkan)
    assert!(store.vulkan());
    assert_eq!(store.effective(renderer).as_deref(), Some("vulkan"));
    assert_eq!(store.effective(rod).as_deref(), Some("on"));
    // `rod_fix=off` is not the default under Vulkan: it is kept, and an explicit `on` is dropped
    store.set("rod_fix", Some("off"));
    assert_eq!(store.get("rod_fix"), Some("off"));
    store.set("rod_fix", Some("on"));
    assert_eq!(store.get("rod_fix"), None);
    // an explicit gl is not the default: it is written, and OpenGL's defaults follow it
    assert!(store.set("renderer", Some("gl")));
    assert_eq!(store.get("renderer"), Some("gl"));
    assert!(std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap().contains("renderer=gl\n"));
    assert!(!store.vulkan());
    assert_eq!(store.effective(renderer).as_deref(), Some("gl"));
    assert_eq!(store.effective(rod).as_deref(), Some("off"), "OpenGL's default");
    // read again from the disk: still gl
    let (again, _) = ExtStore::open(dir.path(), None, vk);
    assert_eq!(again.get("renderer"), Some("gl"));
    // a build without Vulkan starts OpenGL whatever the file names (and says gl where it names nothing): its `on` is not the default there
    let mut plain = ExtStore::new(dir.path().join("other.txt"), HashMap::new(), BuildFeatures { found: true, vulkan: false, perf_layer: true });
    assert!(!plain.vulkan());
    assert_eq!(plain.effective(renderer).as_deref(), Some("gl"));
    assert_eq!(plain.effective(rod).as_deref(), Some("off"));
    plain.set("renderer", Some("vulkan"));
    plain.set("rod_fix", Some("on"));
    assert_eq!(plain.get("rod_fix"), Some("on"));
    assert!(!plain.vulkan());
    // no client found at all: the registry's default, Vulkan
    let unknown_build = ExtStore::new(dir.path().join("third.txt"), HashMap::new(), unknown());
    assert_eq!(unknown_build.effective(renderer).as_deref(), Some("vulkan"));
}

#[test]
fn defaults_resets_the_keys_of_a_page_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ExtStore::new(dir.path().join(FILE_NAME), HashMap::new(), BuildFeatures { found: true, vulkan: true, perf_layer: true });
    store.set("sky", Some("off"));
    store.set("stars", Some("off"));
    store.set("zoom_amount", Some("6"));
    let details: Vec<&str> = mc_settings::page_settings(mc_settings::PageId::FogSkyClouds).map(|s| s.key).collect();
    assert!(store.reset(&details));
    assert_eq!((store.get("sky"), store.get("stars"), store.get("zoom_amount")), (None, None, Some("6")));
    assert!(!store.reset(&details), "nothing left to reset");
}

#[test]
fn a_value_changed_in_the_game_shows_in_the_launcher_and_the_other_way_round() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE_NAME);
    let mut launcher = ExtStore::new(path.clone(), HashMap::new(), BuildFeatures { found: true, vulkan: true, perf_layer: true });
    launcher.set("sky", Some("off"));
    assert!(!launcher.reload_if_changed(), "its own write is not news");
    // the game edits (its store writes the same format) and the launcher takes it over on its next look
    game_writes(&path, &[("clouds", "off"), ("fog_start", "0.4")]);
    set_mtime(&path, 5);
    assert!(launcher.reload_if_changed());
    assert_eq!((launcher.get("sky"), launcher.get("clouds"), launcher.get("fog_start")), (Some("off"), Some("off"), Some("0.4")));
    assert_eq!(launcher.effective(mc_settings::setting("fog_start").unwrap()).as_deref(), Some("0.4"));
    assert!(!launcher.reload_if_changed());
    // the launcher edits, after the game's edit and without a look in between: the game's edit is not lost
    game_writes(&path, &[("stars", "off")]);
    set_mtime(&path, 10);
    assert!(launcher.set("zoom_scroll", Some("on")));
    let game_reads = parse_file(&std::fs::read_to_string(&path).unwrap(), &mut Vec::new());
    for (k, v) in [("sky", "off"), ("clouds", "off"), ("fog_start", "0.4"), ("stars", "off"), ("zoom_scroll", "on")] {
        assert_eq!(game_reads.get(k).map(String::as_str), Some(v), "{k}");
    }
    // a file that is gone is every default
    std::fs::remove_file(&path).unwrap();
    assert!(launcher.reload_if_changed());
    assert_eq!(launcher.get("sky"), None);
}

#[test]
fn a_new_build_that_knows_the_defaults_trims_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = ExtStore::new(dir.path().join(FILE_NAME), HashMap::new(), unknown());
    store.set("occlusion_culling", Some("on"));
    assert_eq!(store.get("occlusion_culling"), Some("on"), "unknown build: on may not be the default");
    store.set_build(BuildFeatures { found: true, vulkan: false, perf_layer: true });
    assert_eq!(store.get("occlusion_culling"), None);
    assert!(!std::fs::read_to_string(dir.path().join(FILE_NAME)).unwrap().contains("occlusion"));
}

/// 2026-11-14: the launcher's copy of the file gets the same one-time Early-Z reset; the marker is the key the game uses.
#[test]
fn the_early_z_reset_runs_once_in_the_launcher_and_a_later_choice_sticks() {
    let layout = scratch_layout("early-z-reset");
    let dir = layout.root.join("early-z-reset-game");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE_NAME), format!("{FORMAT_HEADER}\nvk_solid_split=off\nsky=off\n")).unwrap();
    let (mut store, _) = ExtStore::open(&dir, None, unknown());
    assert_eq!(store.get("vk_solid_split"), Some("off"));
    assert!(store.migrate_once());
    assert_eq!(store.get("vk_solid_split"), None, "auto is the default and is not listed");
    let m = read_map(&dir);
    assert_eq!((m.get("settings_migration").map(String::as_str), m.get("vk_solid_split"), m.get("sky").map(String::as_str)), (Some("2"), None, Some("off")));
    // a second open changes nothing; a later choice stays
    let (mut again, _) = ExtStore::open(&dir, None, unknown());
    assert!(!again.migrate_once());
    assert!(again.set("vk_solid_split", Some("on")));
    let (mut third, _) = ExtStore::open(&dir, None, unknown());
    assert!(!third.migrate_once());
    assert_eq!(third.get("vk_solid_split"), Some("on"));
    let _ = std::fs::remove_dir_all(&layout.root);
}
