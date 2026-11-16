//! Tests of the options file editing (VK-UI): the store, the written file, the sample file the launcher's tests share.

use super::*;
use crate::settings_store::{self, Store, FORMAT_HEADER};

/// The sample file of the launcher's and the client's tests (every key, none at its default).
const SAMPLE: &str = include_str!("../testdata/rust-graphics-sample.txt");

fn sample_map() -> HashMap<String, String> {
    parse_file(SAMPLE, &mut Vec::new())
}

fn no_env(_: &str) -> Option<String> {
    None
}

/// The lines of a file after its header.
fn body(text: &str) -> Vec<&str> {
    text.lines().skip(1).collect()
}

#[test]
fn the_sample_file_sets_every_key_off_its_default() {
    let o = resolve(&sample_map(), &no_env, &mut Vec::new());
    assert_eq!(o.renderer, if cfg!(feature = "vulkan") { "vulkan" } else { "gl" });
    assert_eq!((o.particle_culling, o.client_relight, o.gpu_culling, o.rod_fix, o.slab_shading_fix), (false, true, false, false, true));
    assert!(!o.lazy_animation);
    assert_eq!(o.vk_gpu_translucent, !VK_GPU_TRANSLUCENT_DEFAULT);
    assert_eq!(o.vk_opaque_front_to_back, !VK_OPAQUE_FRONT_TO_BACK_DEFAULT);
    assert_eq!(o.vk_solid_split, SolidSplit::On);
    assert_eq!(o.vk_gpu_occlusion, !VK_GPU_OCCLUSION_DEFAULT);
    assert_eq!(o.emu_thread, !EMU_THREAD_DEFAULT);
    assert_eq!((o.section_graph, o.section_graph_gl, o.vk_watertight_seams), (!SECTION_GRAPH_DEFAULT, true, !VK_WATERTIGHT_DEFAULT));
    assert_eq!(o.region_cull, !REGION_CULL_DEFAULT);
    assert_eq!(o.cull_faces, !CULL_FACES_DEFAULT);
    assert_eq!(o.draw_lists, !DRAW_LISTS_DEFAULT);
    assert_eq!(o.entity_graph_cull, !ENTITY_GRAPH_CULL_DEFAULT);
    assert_eq!(o.dynamic_lights, crate::dyn_lights::Mode::Fancy);
    assert_eq!(o.vk_vertex_palette, !VK_VERTEX_PALETTE_DEFAULT);
    assert_eq!(o.entity_indirect, !ENTITY_INDIRECT_DEFAULT);
    assert_eq!(o.vk_dry_entities_sink, !VK_DRY_ENTITIES_SINK_DEFAULT);
    assert_eq!(o.vk_native_model_walk, !VK_NATIVE_MODEL_WALK_DEFAULT);
    assert_eq!(o.vk_gpu_pose, !VK_GPU_POSE_DEFAULT);
    assert_eq!(o.vk_cached_clouds, !VK_CACHED_CLOUDS_DEFAULT);
    assert_eq!(o.vk_sky_after_opaque, !VK_SKY_AFTER_OPAQUE_DEFAULT);
    assert_eq!(o.vk_early_alpha, !VK_EARLY_ALPHA_DEFAULT);
    assert_eq!(o.be_cheap_culling, !BE_CHEAP_CULLING_DEFAULT);
    assert_eq!(o.chunk_audit, ChunkAudit::Off);
    assert_eq!(o.vk_pipeline_cache, !VK_PIPELINE_CACHE_DEFAULT);
    assert_eq!(o.fps_limit, Some(FpsLimit::Fps(140)));
    assert_eq!((o.frame_limiter, o.limiter_point), (LimiterKind::Vanilla, LimiterPoint::AfterPresent));
    assert_eq!((o.vk_tier, o.terrain_path, o.particle_path, o.entity_path), (VkTier::Baseline, DrawPath::Emulated, DrawPath::Emulated, DrawPath::Emulated));
    assert_eq!((o.render_distance, o.render_distance_gl), (Some(24), Some(12)));
    assert_eq!(o.particles.amounts, [50, 0, 10, 20, 30, 40, 60, 70, 80, 90]);
    assert!(!o.particles.potion_particles && !o.particles.far_block_particles);
    assert_eq!(o.details.fog_scale, 1.5);
    assert_eq!(o.sound_levels, [90, 80, 70, 60, 50, 40, 30, 20, 10, 5]);
    assert_eq!((o.zoom_amount, o.zoom_easing, o.zoom_easing_speed, o.zoom_scroll, o.zoom_hide, o.depth_fog), (7, true, 8, true, crate::zoom::Hide::Both, 30));
    assert_eq!(o.hud, crate::hud_fade::HudOptions { link: true, hotbar: 80, status: 70, crosshair: 60, chat: 50, fade: true, delay: 30, fade_time: 4 });
    assert_eq!(o.details.flags, [false, false, false, false, false, false, false, true, false]);
    assert_eq!(o.clouds_far, crate::clouds_far::CloudsFar { on: true, distance: 48, fade: 40, height: 192 });
    assert_eq!(o.dynamic_lights_strength, 65);
    assert_eq!(o.chunk_fade, crate::chunk_fade::FadeOptions { on: true, time_cs: 150 });
    assert_eq!(o.shine, crate::shine::ShineOptions { emissive: true, glow: 60, tint: true, bloom: true });
    assert_eq!((o.fog.mode, o.fog.start), (crate::fog_options::FogMode::Curve, crate::fog_options::FogStart::P02));
    assert_eq!(o.fog.curve.to_string(), "0:0.1,0.3:0.2,0.6:0.5,1:1");
    assert_eq!((o.mip.levels, o.mip.anisotropic, o.mip.effective_anisotropy()), (3, 8, 8));
    assert_eq!(o.aa, crate::aa_options::AaOption::Msaa4);
    assert_eq!(o.light_overlay, crate::light_overlay::OverlayOptions { on: true, mode: crate::light_overlay::Mode::Number, radius: 24, red_max: 3, source: crate::light_overlay::Source::BlockAndSky, hide_safe: true });
    assert_eq!(o.atmos, crate::atmos_client::AtmosOptions { on: true, particles: crate::atmos_client::ParticleSetting::High });
}

#[test]
fn the_options_write_the_sample_file_back_line_for_line() {
    let o = resolve(&sample_map(), &no_env, &mut Vec::new());
    let mut lines: Vec<String> = entries(&o).into_iter().map(|(k, v)| format!("{k}={v}")).collect();
    if !cfg!(feature = "vulkan") {
        lines[0] = "renderer=vulkan".to_string();
    }
    assert_eq!(lines, body(SAMPLE));
}

#[test]
fn the_stores_file_is_format_2_in_registry_order_with_only_what_differs_from_the_default() {
    let store = Store::new(sample_map(), None);
    let text = store.text();
    assert!(text.starts_with(FORMAT_HEADER), "{text}");
    let written: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
    // the sample's keys that are not at their default, in the registry's order (the sample is in the launcher's order, which the registry keeps)
    let want: Vec<String> = mc_settings::SETTINGS
        .iter()
        .filter(|s| s.side != mc_settings::Side::Dedicated)
        .filter_map(|s| sample_map().get(s.key).map(|v| (s, v.clone())))
        .filter(|(s, v)| !settings_store::is_default(s, v, true) || !settings_store::is_default(s, v, cfg!(feature = "vulkan")))
        .map(|(s, v)| format!("{}={v}", s.key))
        .collect();
    assert_eq!(written, want);
    // a shuffled map writes the same order
    let mut shuffled: Vec<(String, String)> = sample_map().into_iter().collect();
    shuffled.reverse();
    assert_eq!(Store::new(shuffled.into_iter().collect(), None).text(), text);
    // and reading it back gives the options the sample gives
    let back = resolve(&parse_file(&text, &mut Vec::new()), &no_env, &mut Vec::new());
    assert_eq!(entries(&back), entries(&resolve(&sample_map(), &no_env, &mut Vec::new())));
}

#[test]
fn the_defaults_list_only_keys_the_file_knows() {
    let order = file_order();
    for (k, _) in entries(&GfxOptions::default()) {
        assert!(order.contains(&k), "{k}");
    }
    let unique: std::collections::HashSet<&String> = order.iter().collect();
    assert_eq!(unique.len(), order.len());
    // (no fps_limit by default, and no render_distance: the game's own options decide)
    let default_keys: Vec<String> = entries(&GfxOptions::default()).into_iter().map(|(k, _)| k).collect();
    assert!(!default_keys.contains(&"fps_limit".to_string()) && !default_keys.contains(&"render_distance".to_string()));
}

#[test]
fn an_edit_changes_the_options_once_and_marks_the_file() {
    let mut store = Store::new(HashMap::new(), None);
    assert!(!store.dirty());
    assert!(store.set("sky", Some("off")));
    assert!(store.dirty());
    assert!(!resolve_store(&store, &no_env, false).details.flags[0]);
    // the same value again changes nothing
    assert!(!store.set("sky", Some("off")));
    // keys are not case sensitive
    assert!(store.set(" SKY ", Some("on")));
    assert!(resolve_store(&store, &no_env, false).details.flags[0]);
    // None removes the key: the default is back
    assert!(store.set("fps_limit", Some("60")));
    assert_eq!(resolve_store(&store, &no_env, false).fps_limit, Some(FpsLimit::Fps(60)));
    assert!(store.set("fps_limit", None));
    assert_eq!(resolve_store(&store, &no_env, false).fps_limit, None);
}

#[test]
fn an_edit_wins_over_an_environment_variable_of_its_key_and_only_of_its_key() {
    let env = |name: &str| match name {
        "MC_GFX_SKY" => Some("on".to_string()),
        "MC_GFX_STARS" => Some("off".to_string()),
        _ => None,
    };
    let mut store = Store::new(parse_file("sky=on", &mut Vec::new()), None);
    let o = resolve_store(&store, &env, false);
    assert!(o.details.flags[0] && !o.details.flags[1]);
    // the file already says on, the environment says on: an edit to off wins
    assert!(store.set("sky", Some("off")));
    let o = resolve_store(&store, &env, false);
    assert!(!o.details.flags[0], "the edit is newer than the environment");
    assert!(!o.details.flags[1], "the variable of the other key still applies");
    // an edit to a value the file already holds still frees the key from its variable
    let mut store = Store::new(parse_file("stars=on", &mut Vec::new()), None);
    assert!(!resolve_store(&store, &env, false).details.flags[1]);
    assert!(store.set("stars", Some("on")), "the options change although the file does not");
    assert!(resolve_store(&store, &env, false).details.flags[1]);
    assert!(!store.dirty(), "the file is the same as on disk");
}

#[test]
fn keys_the_game_does_not_know_survive_a_save_and_come_last() {
    let mut store = Store::new(parse_file("zzz_future=1\nsky=off\naaa_future=2\n", &mut Vec::new()), None);
    store.set("clouds", Some("off"));
    let lines = store.text().lines().filter(|l| !l.starts_with('#')).map(str::to_string).collect::<Vec<_>>();
    assert_eq!(lines, ["sky=off", "clouds=off", "aaa_future=2", "zzz_future=1"]);
}

#[test]
fn the_renderer_of_a_file_is_kept_as_written_even_if_this_build_cannot_draw_it() {
    // (VULKAN-DEFAULT: an explicit gl is not the default, so it is written and stays gl; vulkan is the default and is not listed)
    let mut store = Store::new(parse_file("renderer=gl\n", &mut Vec::new()), None);
    store.set("sky", Some("off"));
    assert!(store.text().contains("renderer=gl\n"));
    let mut vk = Store::new(parse_file("renderer=vulkan\n", &mut Vec::new()), None);
    vk.set("sky", Some("off"));
    assert!(!vk.text().contains("renderer"), "{}", vk.text());
}

#[test]
fn save_writes_when_the_map_changed_and_a_path_is_there_and_only_then() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rust-graphics.txt");
    std::fs::write(&path, "# launcher\nsky=on\n").unwrap();
    let mut store = Store::new(parse_file("sky=on", &mut Vec::new()), Some(path.clone()));
    // nothing changed: the launcher's file is left alone
    assert!(!store.save().unwrap());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# launcher\nsky=on\n");
    store.set("sky", Some("off"));
    assert!(store.save().unwrap());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with(FORMAT_HEADER) && text.contains("\nsky=off\n"), "{text}");
    // written once
    std::fs::remove_file(&path).unwrap();
    assert!(!store.save().unwrap());
    assert!(!path.exists());
    // no path: edits last for the session
    let mut nowhere = Store::new(HashMap::new(), None);
    nowhere.set("sky", Some("off"));
    assert!(!nowhere.save().unwrap());
    assert!(nowhere.dirty());
}

#[test]
fn what_the_game_wrote_loads_back_as_the_options_it_had() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rust-graphics.txt");
    let mut store = Store::new(sample_map(), Some(path.clone()));
    for (k, v) in [("fog_curve", "0:0,0.5:0.25,1:1"), ("render_distance", "9"), ("particle_amount_smoke", "75"), ("fps_limit", "unlimited")] {
        store.set(k, Some(v));
    }
    store.set("clouds", Some("on"));
    assert!(store.save().unwrap());
    let (reopened, opened) = settings_store::open(&path, &[]);
    assert_eq!(opened, settings_store::Opened::Plain, "a format-2 file is read as it is");
    let loaded = resolve_store(&reopened, &no_env, false);
    let map = reopened.map().clone();
    assert_eq!(loaded.render_distance, Some(9));
    assert_eq!(loaded.fps_limit, Some(FpsLimit::Unlimited));
    assert_eq!(loaded.fog.curve.to_string(), "0:0,0.5:0.25,1:1");
    assert!(loaded.details.flags[3], "clouds on again");
    assert_eq!(loaded.particles.amounts[2], 75);
    assert_eq!(map.get("particle_amount_smoke").map(String::as_str), Some("75"));
    // (what a second run edits and writes is the same file again)
    assert_eq!(reopened.text(), store.text());
}

#[test]
fn the_gl_fallback_forces_the_renderer_over_the_file_and_the_environment() {
    let store = Store::new(parse_file("renderer=vulkan\nrod_fix=on\n", &mut Vec::new()), None);
    let env = |name: &str| (name == "MC_GFX_RENDERER").then(|| "vulkan".to_string());
    assert_eq!(resolve_store(&store, &env, true).renderer, "gl");
    assert!(resolve_store(&store, &env, true).rod_fix, "an explicit key stays");
}

#[test]
fn a_restart_is_asked_for_exactly_the_keys_read_at_the_start() {
    let start = GfxOptions::default();
    assert!(restart_keys(&start, &start).is_empty());
    let mut now = start.clone();
    // (a renderer other than the build's default: the shipped build starts on Vulkan, the default build on GL)
    now.renderer = if start.renderer == "vulkan" { "gl" } else { "vulkan" }.into();
    now.vk_tier = VkTier::Modern;
    now.client_relight = true;
    now.slab_shading_fix = true;
    now.frame_limiter = LimiterKind::Vanilla;
    now.limiter_point = LimiterPoint::BeforeInput;
    now.mip.levels = 2;
    now.mip.anisotropic = 16;
    assert_eq!(
        restart_keys(&start, &now),
        ["renderer", "vk_tier"]
    );
    // what applies at once asks for nothing
    let mut live = start.clone();
    live.particle_culling = false;
    live.terrain_path = DrawPath::Emulated;
    live.particle_path = DrawPath::Emulated;
    live.entity_path = DrawPath::Emulated;
    live.gui_path = DrawPath::Emulated;
    live.sky_path = DrawPath::Emulated;
    live.item_path = DrawPath::Emulated;
    live.gpu_culling = !start.gpu_culling;
    live.vk_gpu_translucent = !start.vk_gpu_translucent;
    live.vk_opaque_front_to_back = !start.vk_opaque_front_to_back;
    live.vk_solid_split = if start.vk_solid_split == SolidSplit::On { SolidSplit::Off } else { SolidSplit::On };
    live.vk_gpu_occlusion = !start.vk_gpu_occlusion;
    live.region_cull = !start.region_cull;
    live.cull_faces = !start.cull_faces;
    live.draw_lists = !start.draw_lists;
    live.entity_graph_cull = !start.entity_graph_cull;
    live.emu_thread = !start.emu_thread;
    live.entity_indirect = !start.entity_indirect;
    live.vk_dry_entities_sink = !start.vk_dry_entities_sink;
    live.vk_native_model_walk = !start.vk_native_model_walk;
    live.vk_gpu_pose = !start.vk_gpu_pose;
    live.vk_cached_clouds = !start.vk_cached_clouds;
    live.vk_sky_after_opaque = !start.vk_sky_after_opaque;
    live.vk_early_alpha = !start.vk_early_alpha;
    live.be_cheap_culling = !start.be_cheap_culling;
    live.chunk_audit = ChunkAudit::Full;
    live.vk_pipeline_cache = !start.vk_pipeline_cache;
    live.client_relight = true;
    live.slab_shading_fix = true;
    live.frame_limiter = LimiterKind::Vanilla;
    live.limiter_point = LimiterPoint::BeforeInput;
    live.mip.levels = 2;
    live.mip.anisotropic = 16;
    live.rod_fix = true;
    live.fps_limit = Some(FpsLimit::Fps(60));
    live.render_distance = Some(20);
    live.details.fog_scale = 2.0;
    live.details.flags[0] = false;
    live.particles.amounts[0] = 10;
    live.fog.mode = crate::fog_options::FogMode::Curve;
    assert!(restart_keys(&start, &live).is_empty());
}

#[test]
fn switching_relight_or_slab_moves_the_generations_the_game_follows() {
    // (the options are process-wide; the test binary runs each test in its own process under testpar, and no other test here edits them)
    let (r, s) = (relight_generation(), slab_generation());
    edit_many(&[("slab_shading_fix", Some("on"))]);
    assert_eq!((relight_generation(), slab_generation()), (r, s + 1));
    assert!(slab_shading_fix() && !client_relight());
    // the same value again changes nothing
    edit_many(&[("slab_shading_fix", Some("on"))]);
    assert_eq!(slab_generation(), s + 1);
    edit_many(&[("client_relight", Some("on")), ("slab_shading_fix", Some("off"))]);
    assert_eq!((relight_generation(), slab_generation()), (r + 1, s + 2));
    assert!(client_relight() && !slab_shading_fix());
    // an edit of something else moves neither
    edit_many(&[("rod_fix", Some("off"))]);
    assert_eq!((relight_generation(), slab_generation()), (r + 1, s + 2));
    // neither of them, nor the mip options, nor the limiter, asks for a restart
    edit_many(&[("mipmap_levels", Some("3")), ("anisotropic", Some("8")), ("frame_limiter", Some("vanilla")), ("terrain_path", Some("emulated")), ("emu_thread", Some("on")), ("entity_indirect", Some("off")), ("vk_dry_entities_sink", Some("off")), ("vk_native_model_walk", Some("off")), ("vk_cached_clouds", Some("off"))]);
    assert!(pending_restart().is_empty(), "{:?}", pending_restart());
    assert_eq!(current().mip.levels, 3);
    edit_many(&[("vk_tier", Some("modern"))]);
    assert_eq!(pending_restart(), ["vk_tier"]);
}

#[test]
fn the_fog_scale_text_has_at_most_two_places() {
    for (scale, text) in [(1.0, "1"), (0.25, "0.25"), (0.85, "0.85"), (2.5, "2.5"), (4.0, "4"), (1.05, "1.05"), (3.15, "3.15")] {
        assert_eq!(fog_scale_text(scale), text);
    }
}

#[test]
fn the_slider_at_a_preset_distance_is_that_preset_and_in_between_the_nearest() {
    for (chunks, preset) in [(16, 0), (8, 1), (4, 2), (2, 3)] {
        assert_eq!(nearest_preset(chunks), preset);
        assert!(is_preset_chunks(chunks));
        assert_eq!(preset_chunks(preset), chunks);
    }
    // every other number goes to the nearest preset, halfway to the farther one
    for (chunks, preset) in [(3, 2), (5, 2), (6, 1), (7, 1), (9, 1), (11, 1), (12, 0), (13, 0), (15, 0), (24, 0), (32, 0)] {
        assert_eq!(nearest_preset(chunks), preset, "{chunks}");
        assert!(!is_preset_chunks(chunks) || [16, 8, 4, 2].contains(&chunks), "{chunks}");
    }
    assert!(!is_preset_chunks(3) && !is_preset_chunks(12) && !is_preset_chunks(32));
}

#[test]
fn the_slider_writes_render_distance_with_vulkan_and_render_distance_gl_with_opengl() {
    // Vulkan: 2 to 32, every value kept (also a preset's number)
    assert_eq!(render_distance_edit(20, true, false), (20, "render_distance", Some("20".to_string())));
    assert_eq!(render_distance_edit(16, true, false), (16, "render_distance", Some("16".to_string())));
    assert_eq!(render_distance_edit(99, true, false), (80, "render_distance", Some("80".to_string())), "the slider always reaches 80");
    assert_eq!(render_distance_edit(0, true, false), (2, "render_distance", Some("2".to_string())));
    // Extended View Distance on: the same slider goes to 80
    assert_eq!(render_distance_edit(64, true, true), (64, "render_distance", Some("64".to_string())));
    assert_eq!(render_distance_edit(99, true, true), (80, "render_distance", Some("80".to_string())));
    assert_eq!(render_distance_edit(64, true, false).0, 64, "off: the slider says 64, the game draws limit_render_distance (32)");
    // OpenGL: 2 to 16; a preset's distance removes the key (options.txt has the preset), the others keep it
    assert_eq!(render_distance_edit(12, false, false), (12, "render_distance_gl", Some("12".to_string())));
    assert_eq!(render_distance_edit(3, false, false), (3, "render_distance_gl", Some("3".to_string())));
    for c in [16, 8, 4, 2] {
        assert_eq!(render_distance_edit(c, false, false), (c, "render_distance_gl", None), "{c}");
    }
    assert_eq!(render_distance_edit(30, false, false), (16, "render_distance_gl", None), "limited to Far");
    assert_eq!(render_distance_edit(60, false, true).0, 16, "OpenGL never goes past Far");
    assert_eq!(range_for(true, false), (2, 80));
    assert_eq!(range_for(true, true), (2, 80));
    assert_eq!(range_for(false, false), (2, 16));
    assert_eq!(range_for(false, true), (2, 16));
    // a value above 32 in the file stands only with the option on
    assert_eq!((limit_render_distance(64, false), limit_render_distance(64, true), limit_render_distance(80, true), limit_render_distance(12, false)), (32, 64, 80, 12));
}

#[test]
fn render_distance_gl_is_limited_to_2_to_16_and_only_a_distance_not_the_vulkan_key() {
    let (o, w) = options_of("render_distance_gl=12\nrender_distance=24\n");
    assert_eq!((o.render_distance_gl, o.render_distance, w.len()), (Some(12), Some(24), 0));
    let (o, w) = options_of("render_distance_gl=40\n");
    assert_eq!((o.render_distance_gl, w.len()), (Some(16), 1));
    assert!(w[0].contains("render_distance_gl") && w[0].contains("using 16"), "{w:?}");
    let (o, w) = options_of("render_distance_gl=1\n");
    assert_eq!((o.render_distance_gl, w.len()), (Some(2), 1));
    let (o, w) = options_of("render_distance_gl=far\n");
    assert_eq!((o.render_distance_gl, w.len()), (None, 1));
    assert_eq!(options_of("").0.render_distance_gl, None);
}

fn options_of(file: &str) -> (GfxOptions, Vec<String>) {
    let mut warnings = Vec::new();
    let map = parse_file(file, &mut warnings);
    let o = resolve(&map, &no_env, &mut warnings);
    (o, warnings)
}

#[test]
fn the_games_header_is_the_one_the_launcher_looks_for() {
    // (the launcher's own tests pin its copy of the text to the same file: a change of one without the other cannot pass)
    assert_eq!(settings_store::GAME_MARKER, include_str!("../testdata/game-marker.txt").trim_end());
}

#[test]
fn the_sound_levels_default_to_100_and_a_bad_value_warns() {
    let o = resolve(&HashMap::new(), &no_env, &mut Vec::new());
    assert_eq!(o.sound_levels, crate::sound_category::VANILLA);
    let mut warnings = Vec::new();
    let file = parse_file("sound_weather=30\nsound_blocks=loud\nsound_hostile=101\nsound_master=0", &mut Vec::new());
    let o = resolve(&file, &no_env, &mut warnings);
    assert_eq!(o.sound_levels[0], 0);
    assert_eq!(o.sound_levels[3], 30);
    assert_eq!((o.sound_levels[4], o.sound_levels[5]), (100, 100), "a bad value keeps 100");
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    // the environment wins over the file
    let o = resolve(&file, &|k| (k == "MC_GFX_SOUND_WEATHER").then(|| "5".to_string()), &mut Vec::new());
    assert_eq!(o.sound_levels[3], 5);
}
