//! SET-1: the `mc-settings` registry against the code's own key lists, defaults, ranges, choices and apply times. A new option that is added to
//! `gfx_options::file_order()` or `ext_options::KEYS` without a registry row fails here; so does a row whose default or range drifted from the code.

use crate::ext_options::{self as ext, ExtOptions};
use crate::gfx_options::{self as gfx, GfxOptions};
use mc_settings::{setting, Control, End, Setting, Shown, Side, SETTINGS};

/// The notches of the Max FPS slider before Unlimited: Game Setting, 10 to 260 in tens, Unlimited (the index of Unlimited).
const FPS_NOTCHES: i32 = 27;

/// The keys the registry does not take from the code: the Option Hints switch is new in the registry (SET-3 reads it); the inventory sorting
/// keys have no typed view either (`inv_sort/mod.rs` reads them from the store).
const REGISTRY_ONLY: &[&str] = &["option_hints", "tab_ping_number", "f3_day_counter", "bp_modern_f3", "orbit_cam", "orbit_min_distance", "orbit_max_distance", "orbit_fov", "update_from_servers", "update_auto", "inv_sort", "inv_sort_chest", "inv_sort_inventory", "inv_sort_speed", "inv_sort_buttons", "inv_sort_middle", "inv_sort_editor", "mouse_tweaks", "mt_collect", "mt_shift_drag", "mt_wheel", "voice_editor", "gpu_bench_screen", "screenshot_scale"];

/// Whether the code has no typed view of the row: the keys above, and the launcher-only rows (the Backports switches, which the features read
/// from the store when they are wired, BP-1 onwards).
fn registry_only(s: &Setting) -> bool {
    REGISTRY_ONLY.contains(&s.key) || crate::voice::KEYS.contains(&s.key) || crate::lod_cfg::KEYS.contains(&s.key) || s.shown == Shown::Launcher
}

fn code_keys() -> Vec<String> {
    let mut keys = gfx::file_order();
    keys.extend(ext::KEYS.iter().map(|k| k.to_string()));
    keys
}

fn slider(key: &str) -> (i32, i32, i32, Option<End>, Option<End>) {
    match setting(key).unwrap_or_else(|| panic!("{key}")).control {
        Control::Slider { min, max, step, low, high, .. } => (min, max, step, low, high),
        _ => panic!("{key} is not a slider"),
    }
}

#[test]
fn every_key_of_the_code_is_in_the_registry_once() {
    let keys = code_keys();
    let mut seen = std::collections::HashSet::new();
    for k in &keys {
        assert!(seen.insert(k.clone()), "{k} is in two of the code's key lists");
        let n = SETTINGS.iter().filter(|s| s.key == k).count();
        assert_eq!(n, 1, "{k}: the key is in the code's list but {n} times in mc-settings (add a row to crates/mc-settings/src/registry.rs)");
    }
    // ... and the registry invents no client key
    for s in SETTINGS.iter().filter(|s| s.side != Side::Dedicated) {
        assert!(seen.contains(s.key) || registry_only(s), "{} is in the registry but in no key list of the code", s.key);
    }
}

#[test]
fn the_registry_keeps_the_games_defaults() {
    let (g, e) = (GfxOptions::default(), ExtOptions::default());
    for s in SETTINGS.iter().filter(|s| s.side != Side::Dedicated && !registry_only(s)) {
        let in_code = if ext::KEYS.contains(&s.key) { e.get(s.key) } else { gfx::entry(&g, s.key) };
        let want = s.default_value(gfx::default_renderer() == "vulkan", cfg!(feature = "perf-layer")).map(str::to_string);
        if s.key == "renderer" {
            // (VULKAN-DEFAULT: the registry's default is Vulkan; a build without the feature starts gl)
            assert_eq!(want.as_deref(), Some("vulkan"));
            assert_eq!(in_code.as_deref(), Some(gfx::default_renderer()));
            continue;
        }
        assert_eq!(in_code, want, "default of {}", s.key);
    }
    // the defaults that follow the renderer
    for (key, f) in [("rod_fix", gfx::default_rod_fix as fn(&str) -> bool), ("lazy_animation", gfx::default_lazy_animation)] {
        let s = setting(key).unwrap();
        for vulkan in [false, true] {
            let on = f(if vulkan { "vulkan" } else { "gl" });
            assert_eq!(s.default_value(vulkan, true), Some(if on { "on" } else { "off" }), "{key} vulkan={vulkan}");
        }
    }
}

#[test]
fn ranges_choices_and_apply_times_are_the_codes() {
    assert_eq!(slider("render_distance").0..=slider("render_distance").1, gfx::RENDER_DISTANCE_RANGE.0..=gfx::RENDER_DISTANCE_RANGE.1);
    assert_eq!(slider("render_distance_gl").0..=slider("render_distance_gl").1, gfx::GL_RENDER_DISTANCE_RANGE.0..=gfx::GL_RENDER_DISTANCE_RANGE.1);
    assert_eq!((slider("entity_distance").0, slider("entity_distance").1), (ext::ENTITY_DISTANCE_RANGE.0 as i32, ext::ENTITY_DISTANCE_RANGE.1 as i32));
    assert_eq!((slider("simulation_distance").0, slider("simulation_distance").1), (ext::SIMULATION_DISTANCE_RANGE.0 as i32, ext::SIMULATION_DISTANCE_RANGE.1 as i32));
    assert_eq!((slider("server_view_distance").0, slider("server_view_distance").1), (ext::SERVER_VIEW_DISTANCE_RANGE.0 as i32, ext::SERVER_VIEW_DISTANCE_RANGE.1 as i32));
    assert_eq!((slider("flight_seconds").0, slider("flight_seconds").1), (ext::FLIGHT_SECONDS_RANGE.0 as i32, ext::FLIGHT_SECONDS_RANGE.1 as i32));
    // (Background FPS: 0 is the Off notch, the numbers start at 1)
    assert_eq!((slider("background_fps").0, slider("background_fps").1, slider("background_fps").3), (1, ext::BACKGROUND_FPS_MAX as i32, Some(End::Off)));
    let (lo, hi) = gfx::FOG_SCALE_RANGE;
    assert_eq!((slider("fog_scale").0, slider("fog_scale").1), ((lo * 100.0).round() as i32, (hi * 100.0).round() as i32));
    // (Max FPS: 10 to 260 in tens, Game Setting at the left, Unlimited at the right; FPS_NOTCHES is the index of Unlimited)
    let (min, max, step, low, high) = slider("fps_limit");
    assert_eq!(((max - min) / step + 2, low, high), (FPS_NOTCHES, Some(End::GameSetting), Some(End::Unlimited)));
    for g in gfx::PARTICLE_GROUPS {
        assert_eq!(slider(&format!("particle_amount_{g}")).0..=slider(&format!("particle_amount_{g}")).1, 0..=100);
    }
}

#[test]
fn the_old_environment_names_are_in_the_code() {
    let source = [include_str!("gfx_options.rs"), include_str!("ext_options.rs")].concat();
    for s in SETTINGS.iter().filter(|s| s.side != Side::Dedicated) {
        for e in s.env_aliases {
            if let Some(k) = e.strip_prefix("MC_GFX_") {
                assert_eq!(k.to_ascii_lowercase(), s.key);
            } else {
                assert!(source.contains(&format!("\"{e}\"")), "{e} (alias of {}) is read nowhere in gfx_options.rs / ext_options.rs", s.key);
            }
        }
    }
    // every graphics key reads MC_GFX_<KEY> today
    for k in gfx::file_order() {
        let s: &Setting = setting(&k).unwrap();
        assert!(s.env_aliases.contains(&format!("MC_GFX_{}", k.to_ascii_uppercase()).as_str()), "{k}");
    }
}

#[test]
fn the_capture_key_offers_the_letters_f3_does_not_use() {
    let Control::Choice(list) = setting("flight_key").unwrap().control else { panic!("Capture Key is a choice") };
    let letters: String = list.iter().map(|(v, _)| *v).collect();
    for c in 'A'..='Z' {
        assert_eq!(letters.contains(c), !ext::FLIGHT_KEYS_TAKEN.contains(c), "{c}");
    }
    for (v, l) in list {
        assert_eq!(*l, format!("F3 + {v}"));
        assert!(crate::flight::letter_code(v.chars().next().unwrap()).is_some(), "{v}");
    }
}

/// SETTINGS-C (user 2026-11-16): who decides what. Shift-Click to Grid is the player's own choice everywhere (a client row, live, no server key: the
/// single-player server always serves the button and a server's announcement only says it can). Illumination and Smooth Mob Movement are the WORLD's:
/// the single-player switch rules the player's own worlds, and on a server the server's own key decides (the client always lists `MCRS|Prec` and
/// takes the helmet cones from the `MCRS|Ext` announcement). Server View is the live cap of the single-player server, not greyed out.
#[test]
fn the_client_choice_and_the_worlds_choice_are_routed_apart() {
    let grid = setting("craft_shift_into_grid").unwrap();
    assert_eq!((grid.side, grid.apply), (Side::Client, mc_settings::Apply::Live));
    assert!(!mc_settings::server_keys().contains(&"craft-shift-into-grid"), "no server switch for the player's own click");
    assert!(crate::ext_options::ExtOptions::default().craft_shift_into_grid, "on by default");
    for (key, server_key) in [("illumination_enchant", "illumination-enchant"), ("entity_net_smooth", "entity-net-smooth")] {
        assert_eq!(setting(key).unwrap().side, Side::Integrated { server_key }, "{key}: the single-player switch plus the server's own key");
    }
    let view = setting("server_view_distance").unwrap();
    assert_eq!((view.apply, view.side), (mc_settings::Apply::Live, Side::Integrated { server_key: "view-distance" }));
    assert_eq!(view.default_value(true, true), Some("20"), "the single-player cap is 20, a server keeps vanilla's 10 (SERVER_DIFFERENCES)");
    assert!(mc_settings::SERVER_DIFFERENCES.iter().any(|d| d.0 == "server_view_distance" && d.1 == "10"));
}
