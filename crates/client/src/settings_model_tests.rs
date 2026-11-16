//! SET-3 / SET-UI: the big pages against the registry, search, Defaults, the greyed / hidden rules, the descriptions, the controls.

use super::*;
use mc_settings::{setting, PAGES, SEARCH_PAGES};

const NO_VULKAN: Env = Env { vulkan_built: false, vulkan_running: false, perf_layer_build: true };
const OPENGL_RUNS: Env = Env { vulkan_built: true, vulkan_running: false, perf_layer_build: true };
const VULKAN_RUNS: Env = Env { vulkan_built: true, vulkan_running: true, perf_layer_build: true };
const ENVS: [Env; 3] = [NO_VULKAN, OPENGL_RUNS, VULKAN_RUNS];

fn row(key: &str) -> &'static Setting {
    setting(key).unwrap_or_else(|| panic!("{key}"))
}

#[test]
fn the_six_pages_and_the_sound_window_list_every_visible_row_once() {
    for env in ENVS {
        let mut keys = Vec::new();
        for p in SEARCH_PAGES.into_iter().chain([UiPage::Sounds]) {
            let rows = ui_rows(p, env);
            assert!(!rows.is_empty(), "{p:?} is empty in {env:?}");
            for s in rows {
                assert!(s.has_ui_row() && visible(s, env), "{}", s.key);
                assert_ne!(s.shown, Shown::FileOnly);
                keys.push(s.key);
            }
        }
        let want = mc_settings::SETTINGS.iter().filter(|s| s.has_ui_row() && visible(s, env)).count();
        assert_eq!(keys.len(), want, "{env:?}");
        let unique: std::collections::HashSet<_> = keys.iter().collect();
        assert_eq!(unique.len(), keys.len(), "a row is on two pages in {env:?}");
    }
}

#[test]
fn the_dedicated_servers_rows_are_not_in_the_game() {
    for env in ENVS {
        assert!(SEARCH_PAGES.iter().flat_map(|p| ui_rows(*p, env)).all(|s| s.side != mc_settings::Side::Dedicated));
        assert!(search("cap", env).iter().all(|s| s.side != mc_settings::Side::Dedicated));
    }
}

#[test]
fn the_rows_of_the_vulkan_renderer_are_hidden_without_it_and_greyed_while_opengl_runs() {
    let vk_rows: Vec<&Setting> = mc_settings::SETTINGS.iter().filter(|s| s.renderer == Renderer::Vulkan && s.has_button() && partner(s).is_none()).collect();
    assert!(vk_rows.len() > 10);
    for s in &vk_rows {
        assert!(!visible(s, NO_VULKAN), "{} is hidden without Vulkan", s.key);
        assert!(visible(s, OPENGL_RUNS) && visible(s, VULKAN_RUNS));
        let v = Values::defaults(OPENGL_RUNS);
        let v2 = Values::defaults(VULKAN_RUNS);
        // (a row that needs a toggle which is on by default is greyed for the renderer only)
        assert!(greyed(s, OPENGL_RUNS, &v), "{} runs under OpenGL", s.key);
        assert!(!wrong_renderer(s, VULKAN_RUNS));
        assert!(!greyed(s, VULKAN_RUNS, &v2) || s.needs.is_some() || s.key == "renderer", "{} is greyed under Vulkan", s.key);
        // the description says why
        assert!(description(s, OPENGL_RUNS, &v).ends_with("Needs the Vulkan renderer."), "{}", s.key);
        assert!(!description(s, VULKAN_RUNS, &v2).contains("Needs the Vulkan"), "{}", s.key);
    }
    // a page keeps its rows without Vulkan, the Vulkan rows are gone from it
    assert!(ui_rows(UiPage::Performance, NO_VULKAN).len() < ui_rows(UiPage::Performance, OPENGL_RUNS).len());
    assert!(ui_rows(UiPage::Performance, NO_VULKAN).iter().any(|s| s.key == "perf_layer"));
    assert!(!ui_rows(UiPage::PerfAdvanced, NO_VULKAN).iter().any(|s| s.key == "gpu_culling") && ui_rows(UiPage::PerfAdvanced, OPENGL_RUNS).iter().any(|s| s.key == "gpu_culling"));
    // a row for both renderers is never greyed for the renderer
    for key in ["particle_culling", "frame_limiter", "sky", "renderer"] {
        assert!(!wrong_renderer(row(key), OPENGL_RUNS) && !wrong_renderer(row(key), VULKAN_RUNS), "{key}");
    }
    // the OpenGL-only row says so under Vulkan
    assert!(description(row("gl_no_error_context"), VULKAN_RUNS, &Values::defaults(VULKAN_RUNS)).ends_with("Needs the OpenGL renderer."));
    // the renderer choice itself waits for a build that has Vulkan
    assert!(greyed(row("renderer"), NO_VULKAN, &Values::defaults(NO_VULKAN)) && !greyed(row("renderer"), OPENGL_RUNS, &Values::defaults(OPENGL_RUNS)));
}

#[test]
fn a_row_whose_toggle_is_off_is_greyed() {
    let mut v = Values::defaults(VULKAN_RUNS);
    assert!(!greyed(row("fill_order"), VULKAN_RUNS, &v) && !greyed(row("flight_seconds"), VULKAN_RUNS, &v));
    assert_eq!(description(row("flight_seconds"), VULKAN_RUNS, &v), row("flight_seconds").hint);
    v.apply(row("perf_layer"), &Edit::Set("off".into()), VULKAN_RUNS);
    v.apply(row("flight_recorder"), &Edit::Set("off".into()), VULKAN_RUNS);
    assert!(greyed(row("fill_order"), VULKAN_RUNS, &v) && greyed(row("flight_seconds"), VULKAN_RUNS, &v) && greyed(row("flight_key"), VULKAN_RUNS, &v));
    // the description names the switch by its label
    assert!(description(row("fill_order"), VULKAN_RUNS, &v).ends_with("Needs Performance Layer on."));
    assert!(description(row("flight_key"), VULKAN_RUNS, &v).ends_with("Needs Flight Recorder on."));
    // (Native Model Walk needs the emulator thread)
    v.apply(row("emu_thread"), &Edit::Set("off".into()), VULKAN_RUNS);
    assert!(greyed(row("vk_native_model_walk"), VULKAN_RUNS, &v));
    // the Backports switches need the master switch
    assert!(!greyed(row("bp_sponge"), VULKAN_RUNS, &v));
    v.apply(row("backports"), &Edit::Set("off".into()), VULKAN_RUNS);
    assert!(greyed(row("bp_sponge"), VULKAN_RUNS, &v) && !greyed(row("backports"), VULKAN_RUNS, &v));
}

#[test]
fn restart_and_next_world_lines_name_the_rows_shown_only() {
    let perf = ui_rows(UiPage::Performance, VULKAN_RUNS);
    assert_eq!(status_lines(&perf, VULKAN_RUNS, &["renderer", "vk_tier", "sound_music"], &["simulation_distance"]), ["Restart to apply: Renderer, Vulkan Tier"]);
    let play = ui_rows(UiPage::Gameplay, VULKAN_RUNS);
    let world = ui_rows(UiPage::World, VULKAN_RUNS);
    assert_eq!(status_lines(&play, VULKAN_RUNS, &["renderer"], &["simulation_distance", "share_skin", "enchanting_rework"]), ["Applies to the next world: Enchanting Rework, Share My Skin"]);
    assert_eq!(status_lines(&world, VULKAN_RUNS, &[], &["simulation_distance", "share_skin"]), ["Applies to the next world: Simulation"]);
    assert!(status_lines(&play, VULKAN_RUNS, &[], &[]).is_empty());
    // (the pair's button names the running renderer's key)
    let advanced = ui_rows(UiPage::PerfAdvanced, VULKAN_RUNS);
    assert_eq!(status_lines(&advanced, OPENGL_RUNS, &["section_graph_gl"], &[]), ["Restart to apply: Graph Culling"]);
    assert!(status_lines(&advanced, VULKAN_RUNS, &["section_graph_gl"], &[]).is_empty(), "the Vulkan key is not changed");
}

#[test]
fn every_visible_row_has_a_description_a_tag_only_on_graphics_and_performance() {
    for env in ENVS {
        let v = Values::defaults(env);
        for p in SEARCH_PAGES {
            for s in ui_rows(p, env) {
                assert!(!description(s, env, &v).is_empty(), "{}", s.key);
                assert!(s.cost.is_none() || p.has_costs(), "{}", s.key);
            }
        }
    }
    // Option Hints is a row of Interface, off by default
    assert!(ui_rows(UiPage::Interface, VULKAN_RUNS).iter().any(|s| s.key == "option_hints"));
    assert_eq!(text(row("option_hints"), VULKAN_RUNS, &Values::defaults(VULKAN_RUNS)), "Option Hints: OFF");
}

#[test]
fn search_matches_label_and_description_across_the_pages() {
    let keys = |q: &str, env| search(q, env).iter().map(|s| s.key).collect::<Vec<_>>();
    // by label, any case
    assert!(keys("zoom", VULKAN_RUNS).contains(&"zoom_amount"));
    assert!(keys("ZOOM AMOUNT", VULKAN_RUNS).contains(&"zoom_amount"));
    // by description (the hint says "fishing line")
    assert!(keys("fishing line", VULKAN_RUNS).contains(&"rod_fix"));
    // every word must match, in any order
    assert!(keys("line fishing", VULKAN_RUNS).contains(&"rod_fix") && !keys("fishing zoom", VULKAN_RUNS).contains(&"rod_fix"));
    // across the pages, in the order of the pages (Music & Sounds is a window of its own, so "sound" finds the big pages' rows only)
    let hits = search("sound", VULKAN_RUNS);
    assert!(!hits.is_empty() && hits.iter().all(|s| s.ui != UiPage::Sounds) && hits.windows(2).all(|w| SEARCH_PAGES.iter().position(|p| *p == w[0].ui) <= SEARCH_PAGES.iter().position(|p| *p == w[1].ui)));
    // an empty query matches nothing, a query nothing has matches nothing
    assert!(search("", VULKAN_RUNS).is_empty() && search("   ", VULKAN_RUNS).is_empty() && search("qqqzzz", VULKAN_RUNS).is_empty());
    // the Vulkan rows are not found in a build without Vulkan
    assert!(keys("compute shader", NO_VULKAN).is_empty() && keys("compute shader", OPENGL_RUNS).contains(&"gpu_culling"));
    // the partner key of a pair and the file-only keys are not found
    assert!(!keys("opengl renderer draws", OPENGL_RUNS).contains(&"render_distance_gl"));
    assert!(!keys("repairs stale light itself", VULKAN_RUNS).contains(&"client_relight"));
    // the Backports are found too
    assert!(keys("observer", VULKAN_RUNS).contains(&"bp_observer"));
}

#[test]
fn an_old_page_opens_its_big_page_at_its_first_category() {
    assert_eq!(place_of(PageId::Video), Some((UiPage::Graphics, "Rendering")));
    assert_eq!(place_of(PageId::Sounds), Some((UiPage::Sounds, "Sound")));
    assert_eq!(place_of(PageId::FrameRate), Some((UiPage::Performance, "Frame Rate")));
    assert_eq!(place_of(PageId::Zoom), Some((UiPage::Interface, "Camera")));
    assert_eq!(place_of(PageId::Server), None);
    for p in PAGES.iter().filter(|p| !p.dedicated_only) {
        let (page, cat) = place_of(p.id).unwrap_or_else(|| panic!("{}", p.title));
        assert!(page.categories().contains(&cat), "{}", p.title);
    }
}

/// An edit of `s` that leaves a value other than the default.
fn changed(s: &'static Setting, env: Env) -> Edit {
    let def = s.default_value(env.vulkan_running, env.perf_layer_build);
    let cands: Vec<Edit> = match s.control {
        Control::Toggle => vec![Edit::Set(if def == Some("on") { "off" } else { "on" }.into())],
        Control::Choice(list) => list.iter().map(|(w, _)| Edit::Set((*w).into())).collect(),
        Control::Slider { .. } => [0.0, 1.0, 0.5, 0.25].iter().filter_map(|p| slider_edit(s, env, *p).map(|(_, e)| e)).collect(),
        Control::FogCurve => vec![Edit::Set("0.5:0.5,1:1".into())],
        Control::Editor(_) => Vec::new(),
    };
    cands
        .into_iter()
        .find(|e| {
            let mut v = Values::default();
            v.apply(s, e, env);
            v.get(s.key) != def
        })
        .unwrap_or_else(|| panic!("{} has no value but its default", s.key))
}

#[test]
fn defaults_resets_the_rows_of_its_page_and_nothing_else() {
    for env in ENVS {
        let all: Vec<&'static Setting> = mc_settings::SETTINGS.iter().filter(|s| s.side != mc_settings::Side::Dedicated && !matches!(s.control, Control::Editor(_))).collect();
        // every key at a value that is not its default
        let mut start = Values::defaults(env);
        for &s in &all {
            start.apply(s, &changed(s, env), env);
        }
        for p in SEARCH_PAGES {
            let rows = ui_rows(p, env);
            let edits = reset_edits(&rows, env);
            let page_keys: Vec<&str> = edits.iter().map(|(s, _)| s.key).collect();
            assert!(!page_keys.is_empty(), "{p:?}");
            let mut v = start.clone();
            for (s, e) in &edits {
                assert_eq!(*e, Edit::Default);
                v.apply(s, e, env);
            }
            let defaults = Values::defaults(env);
            for s in &all {
                if page_keys.contains(&s.key) {
                    assert_eq!(v.get(s.key), defaults.get(s.key), "{} on {p:?} is reset ({env:?})", s.key);
                } else {
                    assert_eq!(v.get(s.key), start.get(s.key), "{} is not on {p:?} and keeps its value ({env:?})", s.key);
                }
            }
        }
    }
    // the layout editor's button holds no value and is left alone
    assert!(reset_edits(&ui_rows(UiPage::Interface, VULKAN_RUNS), VULKAN_RUNS).iter().all(|(s, _)| s.key != "inv_sort_editor"));
}

#[test]
fn defaults_follow_the_running_renderer_and_the_build() {
    // Lazy Animation is on with Vulkan, off with OpenGL; Occlusion Culling follows the build
    for (env, lazy) in [(OPENGL_RUNS, "off"), (VULKAN_RUNS, "on")] {
        let mut v = Values::defaults(env);
        v.apply(row("lazy_animation"), &Edit::Set(if lazy == "on" { "off" } else { "on" }.into()), env);
        for (s, e) in reset_edits(&ui_rows(UiPage::PerfAdvanced, env), env) {
            v.apply(s, &e, env);
        }
        assert_eq!(v.get("lazy_animation"), Some(lazy), "{env:?}");
    }
    let faithful = Env { perf_layer_build: false, ..OPENGL_RUNS };
    let mut v = Values::defaults(faithful);
    v.apply(row("occlusion_culling"), &Edit::Set("on".into()), faithful);
    for (s, e) in reset_edits(&ui_rows(UiPage::PerfAdvanced, faithful), faithful) {
        v.apply(s, &e, faithful);
    }
    assert_eq!(v.get("occlusion_culling"), Some("off"));
    // Game Setting keys are removed
    let mut v = Values::defaults(OPENGL_RUNS);
    v.apply(row("fps_limit"), &Edit::Set("80".into()), OPENGL_RUNS);
    for (s, e) in reset_edits(&ui_rows(UiPage::Performance, OPENGL_RUNS), OPENGL_RUNS) {
        v.apply(s, &e, OPENGL_RUNS);
    }
    assert_eq!(v.get("fps_limit"), None);
}

#[test]
fn a_pair_of_renderer_keys_is_one_button_that_edits_the_running_renderers_key() {
    let rd = row("render_distance");
    assert_eq!(target(rd, VULKAN_RUNS).key, "render_distance");
    assert_eq!(target(rd, OPENGL_RUNS).key, "render_distance_gl");
    assert_eq!(target(rd, NO_VULKAN).key, "render_distance_gl");
    let graphics: Vec<&str> = ui_rows(UiPage::Graphics, OPENGL_RUNS).iter().map(|s| s.key).collect();
    assert_eq!(graphics.iter().filter(|k| k.starts_with("render_distance")).count(), 1, "one Render Dist. button");
    assert_eq!(graphics.iter().filter(|k| k.starts_with("section_graph")).count(), 0);
    assert_eq!(ui_rows(UiPage::PerfAdvanced, OPENGL_RUNS).iter().filter(|s| s.key.starts_with("section_graph")).count(), 1);
    // the range is the running renderer's: 2 to 80 with Vulkan (32 drawn until Extended View Distance is on), 2 to 16 with OpenGL; the left notch removes the key
    let v = Values::defaults(VULKAN_RUNS);
    assert_eq!(text(rd, VULKAN_RUNS, &v), "Render Dist.: Game Setting");
    assert_eq!(slider_edit(rd, VULKAN_RUNS, 1.0).map(|(t, e)| (t.key, e)), Some(("render_distance", Edit::Set("80".into()))));
    let gl = slider_edit(rd, OPENGL_RUNS, 1.0).unwrap();
    assert_eq!((gl.0.key, gl.1), ("render_distance_gl", Edit::Set("16".into())));
    assert_eq!(slider_edit(rd, OPENGL_RUNS, 0.0).unwrap().1, Edit::Remove);
    let mut v = Values::defaults(OPENGL_RUNS);
    v.apply(row("render_distance_gl"), &Edit::Set("10".into()), OPENGL_RUNS);
    v.apply(row("render_distance"), &Edit::Set("20".into()), OPENGL_RUNS);
    assert_eq!(text(rd, OPENGL_RUNS, &v), "Render Dist.: 10");
    assert_eq!(text(rd, VULKAN_RUNS, &v), "Render Dist.: 20");
    // Defaults on Graphics resets both keys
    let keys: Vec<&str> = reset_edits(&ui_rows(UiPage::Graphics, OPENGL_RUNS), OPENGL_RUNS).iter().map(|(s, _)| s.key).collect();
    assert!(keys.contains(&"render_distance") && keys.contains(&"render_distance_gl"));
    // Graph Culling: the GL key is off by default, the Vulkan one on
    let v = Values::defaults(OPENGL_RUNS);
    assert_eq!(text(row("section_graph"), OPENGL_RUNS, &v), "Graph Culling: OFF");
    assert_eq!(text(row("section_graph"), VULKAN_RUNS, &Values::defaults(VULKAN_RUNS)), "Graph Culling: ON");
}

#[test]
fn every_notch_of_every_slider_reads_back_as_itself() {
    for env in ENVS {
        for s in mc_settings::SETTINGS.iter().filter(|s| is_slider(s) && s.has_button()) {
            let n = notches(target(s, env)).unwrap();
            let mut seen = Vec::new();
            for notch in 0..n.total() {
                let edit = n.edit_of(notch);
                let mut v = Values::defaults(env);
                v.apply(target(s, env), &edit, env);
                assert_eq!(n.notch_of(v.get(target(s, env).key)), notch, "{} notch {notch} ({edit:?})", s.key);
                let t = text(s, env, &v);
                assert!(t.starts_with(&format!("{}: ", s.label)), "{t}");
                seen.push(t);
                // the knob is where the notch is
                let pos = slider_pos(s, env, &v);
                assert_eq!(slider_edit(s, env, pos).map(|e| e.1), Some(edit.clone()), "{} knob at {pos}", s.key);
                if let Edit::Set(w) = &edit {
                    assert!(s.accepts(w), "{} says {w}, which the registry does not accept", s.key);
                }
            }
            seen.dedup();
            // (past 32 the render distance reads as the 32 that is drawn, until Extended View Distance is on: `rd_state::cap_label`)
            let capped = if s.key == "render_distance" { (0..n.total()).filter(|&k| matches!(n.edit_of(k), Edit::Set(w) if w.parse::<i32>().is_ok_and(|c| c > 32))).count() as i32 } else { 0 };
            assert_eq!(seen.len() as i32, n.total() - (capped - 1).max(0), "{}: every notch reads differently", s.key);
        }
    }
}

#[test]
fn the_sliders_with_extra_notches() {
    let v = |key: &str, w: Option<&str>| {
        let mut v = Values::defaults(VULKAN_RUNS);
        match w {
            Some(w) => v.apply(row(key), &Edit::Set(w.into()), VULKAN_RUNS),
            None => v.apply(row(key), &Edit::Remove, VULKAN_RUNS),
        }
        v
    };
    // Max FPS: Game Setting, 10 .. 260 in tens, Unlimited (28 notches)
    let fps = row("fps_limit");
    assert_eq!(text(fps, VULKAN_RUNS, &v("fps_limit", None)), "Max FPS: Game Setting");
    assert_eq!(text(fps, VULKAN_RUNS, &v("fps_limit", Some("unlimited"))), "Max FPS: Unlimited");
    assert_eq!(text(fps, VULKAN_RUNS, &v("fps_limit", Some("80"))), "Max FPS: 80");
    assert_eq!(slider_pos(fps, VULKAN_RUNS, &v("fps_limit", None)), 0.0);
    assert_eq!(slider_pos(fps, VULKAN_RUNS, &v("fps_limit", Some("unlimited"))), 1.0);
    assert_eq!(notches(fps).unwrap().total(), 28);
    assert_eq!(slider_edit(fps, VULKAN_RUNS, 0.0).unwrap().1, Edit::Remove);
    assert_eq!(slider_edit(fps, VULKAN_RUNS, 1.0).unwrap().1, Edit::Set("unlimited".into()));
    assert_eq!(slider_edit(fps, VULKAN_RUNS, 8.0 / 27.0).unwrap().1, Edit::Set("80".into()));
    // Background FPS: Off is "0", then 1 .. 60
    let bg = row("background_fps");
    assert_eq!(text(bg, VULKAN_RUNS, &v("background_fps", Some("0"))), "Background FPS: Off");
    assert_eq!(text(bg, VULKAN_RUNS, &v("background_fps", Some("30"))), "Background FPS: 30 fps");
    assert_eq!(slider_edit(bg, VULKAN_RUNS, 0.0).unwrap().1, Edit::Set("0".into()));
    // Fog Scale shows per cent and the file says the factor
    let fog = row("fog_scale");
    assert_eq!(text(fog, VULKAN_RUNS, &Values::defaults(VULKAN_RUNS)), "Fog Scale: 100%");
    assert_eq!(slider_edit(fog, VULKAN_RUNS, 0.0).unwrap().1, Edit::Set("0.25".into()));
    assert_eq!(slider_edit(fog, VULKAN_RUNS, 1.0).unwrap().1, Edit::Set("4".into()));
    assert_eq!(text(fog, VULKAN_RUNS, &v("fog_scale", Some("0.85"))), "Fog Scale: 85%");
    // a percentage slider: 0 .. 100 in ones
    assert_eq!(slider_edit(row("sound_music"), VULKAN_RUNS, 0.35).unwrap().1, Edit::Set("35".into()));
}

#[test]
fn toggles_and_choices_cycle_and_the_renderer_skips_a_missing_vulkan() {
    let v = Values::defaults(VULKAN_RUNS);
    assert_eq!(click(row("particle_culling"), VULKAN_RUNS, &v).unwrap().1, Edit::Set("off".into()));
    assert_eq!(click(row("zoom_easing"), VULKAN_RUNS, &v).unwrap().1, Edit::Set("on".into()));
    // a choice goes round and comes back
    let s = row("fog_start");
    let mut v = Values::defaults(VULKAN_RUNS);
    let mut seen = vec![v.get("fog_start").unwrap().to_string()];
    for _ in 0..5 {
        let (t, e) = click(s, VULKAN_RUNS, &v).unwrap();
        v.apply(t, &e, VULKAN_RUNS);
        seen.push(v.get("fog_start").unwrap().to_string());
    }
    assert_eq!(seen, ["0.8", "0.6", "0.4", "0.2", "off", "0.8"]);
    // the renderer
    // (Vulkan is the default: from there a click goes to OpenGL; from OpenGL it goes back; a build without Vulkan never offers it)
    let mut v = Values::defaults(OPENGL_RUNS);
    assert_eq!(v.get("renderer"), Some("vulkan"));
    assert_eq!(click(row("renderer"), OPENGL_RUNS, &v).unwrap().1, Edit::Set("gl".into()));
    v.apply(row("renderer"), &Edit::Set("gl".into()), OPENGL_RUNS);
    assert_eq!(click(row("renderer"), OPENGL_RUNS, &v).unwrap().1, Edit::Set("vulkan".into()));
    assert_eq!(click(row("renderer"), NO_VULKAN, &v).unwrap().1, Edit::Set("gl".into()));
    // sliders and the curve editor are not clicks
    assert!(click(row("sound_music"), VULKAN_RUNS, &v).is_none() && click(row("fog_curve"), VULKAN_RUNS, &v).is_none());
    assert_eq!(text(row("fog_curve"), VULKAN_RUNS, &v), "Edit Fog Curve...");
    assert_eq!(next_choice("fog_mode", &v).as_deref(), Some("preset"));
}

#[test]
fn page_names_for_open() {
    for (name, id) in [
        ("video", PageId::Video),
        ("Fog", PageId::FogSkyClouds),
        ("Sky & Clouds", PageId::FogSkyClouds),
        ("Fog, Sky & Clouds", PageId::FogSkyClouds),
        ("performance", PageId::Performance),
        ("frame rate", PageId::FrameRate),
        ("framerate", PageId::FrameRate),
        ("vulkan", PageId::Vulkan),
        ("low-end", PageId::LowEnd),
        ("lowend", PageId::LowEnd),
        ("particles", PageId::Particles),
        ("sounds", PageId::Sounds),
        ("Music & Sounds", PageId::Sounds),
        ("music", PageId::Sounds),
        ("qol", PageId::QualityOfLife),
        ("quality of life", PageId::QualityOfLife),
        ("zoom", PageId::Zoom),
        ("light", PageId::LightOverlay),
        ("gameplay", PageId::Gameplay),
        ("advanced", PageId::Advanced),
        ("flight", PageId::FlightRecorder),
    ] {
        assert_eq!(parse_page(name), Some(id), "{name}");
    }
    assert_eq!(parse_page("server"), None);
    assert_eq!(parse_page("nope"), None);
}

/// PERF-ADVANCED: the Advanced page is `UiPage::PerfAdvanced`: the old Optimisations / Culling / Vulkan pages open it, a search finds its rows, and its
/// Defaults reset its rows only (Parallel Entities back to off, the renderer row untouched).
#[test]
fn the_advanced_page_is_found_by_its_old_names_by_search_and_resets_its_own_rows() {
    assert_eq!(place_of(PageId::PerfAdvanced).map(|(p, _)| p), Some(UiPage::PerfAdvanced));
    for id in [PageId::Optimisations, PageId::PerfCulling, PageId::VulkanOptimisations, PageId::Advanced] {
        assert_eq!(place_of(id).map(|(p, _)| p), Some(UiPage::PerfAdvanced), "{id:?}");
    }
    assert_eq!(place_of(PageId::Performance).map(|(p, _)| p), Some(UiPage::Performance));
    assert_eq!(place_of(PageId::Vulkan).map(|(p, _)| p), Some(UiPage::Performance));
    assert_eq!(parse_page("culling"), Some(PageId::PerfCulling));
    assert_eq!(parse_page("optimisations"), Some(PageId::Optimisations));
    assert_eq!(parse_page("advanced performance"), Some(PageId::PerfAdvanced));
    assert_eq!(parse_page("perfadvanced"), Some(PageId::PerfAdvanced));
    for env in ENVS {
        let hit = search("occlusion", env);
        assert!(hit.iter().any(|s| s.key == "occlusion_culling" && s.ui == UiPage::PerfAdvanced), "{env:?}");
        let rows = ui_rows(UiPage::PerfAdvanced, env);
        assert!(rows.iter().any(|s| s.key == "entity_parallel") && !rows.iter().any(|s| s.key == "renderer"));
        let mut v = Values::defaults(env);
        v.apply(row("entity_parallel"), &Edit::Set("on".into()), env);
        v.apply(row("renderer"), &Edit::Set("gl".into()), env);
        for (s, e) in reset_edits(&rows, env) {
            v.apply(s, &e, env);
        }
        assert_eq!(v.get("entity_parallel"), Some("off"), "stays off by default: it was measured slower");
        assert_eq!(v.get("renderer"), Some("gl"), "the Performance page's row is not reset by the Advanced page");
    }
}

#[test]
fn the_2x2_grid_shift_click_is_greyed_while_the_table_switch_is_off() {
    // (extension switch audit 1115: the inventory-screen switch only acts with the crafting-table one on, so the row says so)
    let mut v = Values::defaults(VULKAN_RUNS);
    assert!(!greyed(row("craft_shift_into_inv_grid"), VULKAN_RUNS, &v));
    v.apply(row("craft_shift_into_grid"), &Edit::Set("off".into()), VULKAN_RUNS);
    assert!(greyed(row("craft_shift_into_inv_grid"), VULKAN_RUNS, &v));
    assert!(description(row("craft_shift_into_inv_grid"), VULKAN_RUNS, &v).ends_with("Needs Shift-Click to Grid on."));
}
