//! Tests of the graphics file read-back (VK-UI): what the game's Rust Graphics screens write comes back as the launcher's settings.

use super::tests::scratch_layout;
use super::*;

/// The sample file of the launcher's and the client's tests (every key, none at its default): the client's own tests pin the same text.
const SAMPLE: &str = include_str!("../../client/testdata/rust-graphics-sample.txt");

fn body(text: &str) -> Vec<&str> {
    text.lines().skip(1).collect()
}

/// The settings the sample file stands for.
fn sample_settings() -> GraphicsSettings {
    GraphicsSettings {
        renderer: "vulkan".into(),
        particle_culling: false,
        client_relight: true,
        rod_fix: false,
        lazy_animation: false,
        slab_shading_fix: true,
        fps_limit: Some(140),
        frame_limiter: FrameLimiter::Vanilla,
        limiter_point: LimiterPoint::AfterPresent,
        gpu_culling: false,
        vk_gpu_translucent: !VK_GPU_TRANSLUCENT_DEFAULT,
        vk_opaque_front_to_back: !VK_OPAQUE_FRONT_TO_BACK_DEFAULT,
        vk_solid_split: !VK_SOLID_SPLIT_DEFAULT,
        section_graph: !SECTION_GRAPH_DEFAULT,
        section_graph_gl: true,
        vk_watertight_seams: !VK_WATERTIGHT_DEFAULT,
        vk_vertex_palette: !VK_VERTEX_PALETTE_DEFAULT,
        emu_thread: false,
        entity_indirect: !ENTITY_INDIRECT_DEFAULT,
        vk_dry_entities_sink: !VK_DRY_ENTITIES_SINK_DEFAULT,
        vk_native_model_walk: !VK_NATIVE_MODEL_WALK_DEFAULT,
        vk_cached_clouds: !VK_CACHED_CLOUDS_DEFAULT,
        render_distance: 24,
        render_distance_gl: Some(12),
        vk_tier: VkTier::Baseline,
        terrain_path: DrawPath::Emulated,
        particle_path: DrawPath::Emulated,
        entity_path: DrawPath::Emulated,
        gui_path: DrawPath::Emulated,
        sky_path: DrawPath::Emulated,
        item_path: DrawPath::Emulated,
        particle_amounts: [50, 0, 10, 20, 30, 40, 60, 70, 80, 90],
        potion_particles: false,
        far_block_particles: false,
        weather_opacity: 40,
        sound_levels: [90, 80, 70, 60, 50, 40, 30, 20, 10],
        zoom_key: false,
        zoom_amount: 7,
        zoom_easing: true,
        zoom_easing_speed: 8,
        zoom_scroll: true,
        zoom_hide: "both".into(),
        depth_fog: 30,
        connected_textures: ConnectedTextures::GlassPanes,
        details: DetailSettings {
            fog_scale_percent: 150,
            sky: false,
            stars: false,
            sun_moon: false,
            clouds: false,
            animated_textures: false,
            name_tags: false,
            beacon_beam: false,
            fps_overlay: true,
        },
        fog: FogSettings { mode: "curve".into(), start: "0.2".into(), curve: "0:0.1,0.3:0.2,0.6:0.5,1:1".into() },
        mip: MipSettings { levels: "3".into(), anisotropic: "8".into() },
        light_overlay: LightOverlaySettings { on: true, mode: "number".into(), radius: 24, red_max: 3, source: "both".into(), hide_safe: true },
    }
}

#[test]
fn the_launcher_writes_the_sample_file_line_for_line() {
    let text = sample_settings().file_text();
    assert_eq!(body(&text), body(SAMPLE));
    assert!(text.starts_with("# written by the launcher"));
}

#[test]
fn the_launcher_reads_the_sample_file_back_as_the_settings_it_stands_for() {
    assert_eq!(GraphicsSettings::from_file_text(SAMPLE), sample_settings());
}

#[test]
fn what_the_launcher_writes_it_reads_back() {
    let mut settings = vec![GraphicsSettings::default(), sample_settings()];
    for fps in [None, Some(0), Some(10), Some(60), Some(260)] {
        settings.push(GraphicsSettings { fps_limit: fps, ..GraphicsSettings::default() });
    }
    for tier in [VkTier::Auto, VkTier::Baseline, VkTier::Modern] {
        for point in [LimiterPoint::BeforeInput, LimiterPoint::AfterPresent, LimiterPoint::BeforePresent] {
            settings.push(GraphicsSettings { renderer: "vulkan".into(), vk_tier: tier, limiter_point: point, ..GraphicsSettings::default() });
        }
    }
    for rod in [true, false] {
        for renderer in ["gl", "vulkan"] {
            settings.push(GraphicsSettings { renderer: renderer.into(), rod_fix: rod, ..GraphicsSettings::default() });
        }
    }
    for mode in FOG_MODES {
        for start in FOG_STARTS {
            settings.push(GraphicsSettings { fog: FogSettings { mode: mode.0.into(), start: start.0.into(), curve: "0:0,0.25:0,1:1".into() }, ..GraphicsSettings::default() });
        }
    }
    for pct in [25, 100, 250, 400] {
        settings.push(GraphicsSettings { details: DetailSettings { fog_scale_percent: pct, ..DetailSettings::default() }, ..GraphicsSettings::default() });
    }
    for rd in [2, 12, 32] {
        settings.push(GraphicsSettings { render_distance: rd, ..GraphicsSettings::default() });
    }
    for gl in [None, Some(2), Some(12), Some(16)] {
        settings.push(GraphicsSettings { render_distance_gl: gl, ..GraphicsSettings::default() });
    }
    for (i, s) in settings.iter().enumerate() {
        assert_eq!(&GraphicsSettings::from_file_text(&s.file_text()), s, "#{i}");
    }
}

#[test]
fn a_missing_key_or_a_value_the_launcher_does_not_know_keeps_its_default() {
    let d = GraphicsSettings::default();
    assert_eq!(GraphicsSettings::from_file_text(""), d);
    assert_eq!(GraphicsSettings::from_file_text("# nothing\nsome_future_key=1\nnot a line\n"), d);
    let bad = "renderer=metal\nparticle_culling=maybe\nfps_limit=fast\nframe_limiter=x\nlimiter_point=y\nrender_distance=many\nvk_tier=z\nterrain_path=w\n\
               particle_amount_smoke=200\nfog_scale=big\nsky=2\nfog_mode=thick\nfog_start=0.5\nfog_curve=1:1,0:0\n";
    assert_eq!(GraphicsSettings::from_file_text(bad), d);
    // a value out of range is limited, as the client does
    let g = GraphicsSettings::from_file_text("render_distance=99\nfog_scale=9\nfps_limit=1000\nrender_distance_gl=40\n");
    assert_eq!((g.render_distance, g.details.fog_scale_percent, g.fps_limit, g.render_distance_gl), (32, 400, Some(260), Some(16)));
    let g = GraphicsSettings::from_file_text("render_distance=-3\nfog_scale=0.01\nfps_limit=3\nrender_distance_gl=1\n");
    assert_eq!((g.render_distance, g.details.fog_scale_percent, g.fps_limit, g.render_distance_gl), (2, 25, Some(10), Some(2)));
}

#[test]
fn the_files_words_are_the_clients_words() {
    let g = GraphicsSettings::from_file_text(" Renderer = VULKAN \nsky = No\nclouds=TRUE\nstars=0\nfps_limit=Unlimited\nparticle_amount_smoke=35 %\n");
    assert_eq!(g.renderer, "vulkan");
    assert!(!g.details.sky && g.details.clouds && !g.details.stars);
    assert_eq!(g.fps_limit, Some(0));
    assert_eq!(g.particle_amounts[2], 35);
    // the default of rod_fix follows the renderer the file names
    assert!(GraphicsSettings::from_file_text("renderer=vulkan\n").rod_fix);
    assert!(!GraphicsSettings::from_file_text("renderer=gl\n").rod_fix);
    assert!(!GraphicsSettings::from_file_text("renderer=vulkan\nrod_fix=off\n").rod_fix);
    // a bare number off the slider's steps is limited to a step
    assert_eq!(GraphicsSettings::from_file_text("fps_limit=144\n").fps_limit, Some(144));
    assert!(GraphicsSettings::from_file_text("fps_limit=144\n").file_text().contains("fps_limit=140\n"));
}

#[test]
fn the_launcher_takes_over_a_file_the_game_wrote_and_writes_its_own_header_back() {
    let layout = scratch_layout("adopt");
    let path = layout.graphics_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut settings = Settings::default();
    // no file: nothing to take over
    assert!(!layout.adopt_game_graphics(&mut settings));
    assert_eq!(settings.graphics, GraphicsSettings::default());
    // the launcher's own file is not taken over (the launcher's settings are the truth)
    std::fs::write(&path, sample_settings().file_text()).unwrap();
    assert!(!layout.adopt_game_graphics(&mut settings));
    assert_eq!(settings.graphics, GraphicsSettings::default());
    // the game's is
    let game_file = format!("{GAME_MARKER} (Options > Video Settings > Rust Graphics...)\n{}", body(SAMPLE).join("\n"));
    std::fs::write(&path, &game_file).unwrap();
    assert!(layout.adopt_game_graphics(&mut settings));
    assert_eq!(settings.graphics, sample_settings());
    // the file is the launcher's again, with the same values
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# written by the launcher") && !text.starts_with(GAME_MARKER), "{text}");
    assert_eq!(GraphicsSettings::from_file_text(&text), sample_settings());
    // so a second look finds nothing, and a launcher edit after it stays
    assert!(!layout.adopt_game_graphics(&mut settings));
    settings.graphics.client_relight = false;
    assert!(!layout.adopt_game_graphics(&mut settings));
    assert!(!settings.graphics.client_relight);
    // a game file with the values the launcher already has changes nothing
    std::fs::write(&path, format!("{GAME_MARKER}\n{}", body(&settings.graphics.file_text()).join("\n"))).unwrap();
    assert!(!layout.adopt_game_graphics(&mut settings));
    let _ = std::fs::remove_dir_all(&layout.root);
}

#[test]
fn a_launch_after_the_game_saved_starts_it_with_the_games_values() {
    let layout = scratch_layout("adopt-launch");
    let path = layout.graphics_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // the game (a first session) saved the sky off and a curve
    std::fs::write(&path, format!("{GAME_MARKER}\nsky=off\nfog_mode=curve\nfog_curve=0:0,0.5:0.3,1:1\n")).unwrap();
    let mut settings = Settings::default();
    layout.adopt_game_graphics(&mut settings);
    let cmd = layout.client_command(Build::Rust, &settings, None, None).expect("command");
    assert!(cmd.get_args().any(|a| a == "--graphics"));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.lines().any(|l| l == "sky=off") && text.lines().any(|l| l == "fog_curve=0:0,0.5:0.3,1:1") && text.lines().any(|l| l == "fog_mode=curve"), "{text}");
    let _ = std::fs::remove_dir_all(&layout.root);
}

#[test]
fn the_vulkan_paths_default_to_native_survive_the_settings_file_and_have_no_environment_override() {
    let d = GraphicsSettings::default();
    assert_eq!((d.terrain_path, d.particle_path, d.entity_path), (DrawPath::Native, DrawPath::Native, DrawPath::Native));
    let old: Settings = serde_json::from_str(r#"{"graphics":{"particle_culling":false}}"#).unwrap();
    assert_eq!(old.graphics.terrain_path, DrawPath::Native);
    let s = Settings { graphics: sample_settings(), ..Settings::default() };
    let back: Settings = serde_json::from_str(&serde_json::to_string_pretty(&s).unwrap()).unwrap();
    assert_eq!(back.graphics, sample_settings());
    let layout = scratch_layout("paths-env");
    let cmd = layout.client_command(Build::Rust, &s, None, None).expect("command");
    for key in ["MC_GFX_TERRAIN_PATH", "MC_GFX_PARTICLE_PATH", "MC_GFX_ENTITY_PATH", "MC_GFX_RENDER_DISTANCE_GL"] {
        assert!(cmd.get_envs().any(|(k, v)| k == key && v.is_none()), "{key}");
    }
    let _ = std::fs::remove_dir_all(&layout.root);
}

#[test]
fn the_games_header_is_the_one_the_client_writes() {
    // (the client's own tests pin its copy of the text to the same file: a change of one without the other cannot pass)
    assert_eq!(GAME_MARKER, include_str!("../../client/testdata/game-marker.txt").trim_end());
}
