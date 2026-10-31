//! SET-3: the screen tree against the registry, Defaults, the greyed / hidden rules, the hints gate, the controls.

use super::*;
use mc_settings::{page, setting, MAX_CONTROLS, PAGES};

const NO_VULKAN: Env = Env { vulkan_built: false, vulkan_running: false, perf_layer_build: true };
const OPENGL_RUNS: Env = Env { vulkan_built: true, vulkan_running: false, perf_layer_build: true };
const VULKAN_RUNS: Env = Env { vulkan_built: true, vulkan_running: true, perf_layer_build: true };
const ENVS: [Env; 3] = [NO_VULKAN, OPENGL_RUNS, VULKAN_RUNS];

fn row(key: &str) -> &'static Setting {
    setting(key).unwrap_or_else(|| panic!("{key}"))
}

/// Every page the hub reaches by its buttons, with its buttons.
fn walk(env: Env) -> Vec<(PageId, Vec<Item>)> {
    let mut out = Vec::new();
    let mut todo: Vec<(Option<PageId>, &'static Page)> = hub_items(env).into_iter().filter_map(|i| if let Item::Nav(p) = i { Some((None, p)) } else { None }).collect();
    while let Some((parent, p)) = todo.pop() {
        assert_eq!(p.parent, parent, "{} is opened from {parent:?}", p.title);
        let items = page_items(p.id, env);
        for i in &items {
            if let Item::Nav(c) = i {
                todo.push((Some(p.id), c));
            }
        }
        out.push((p.id, items));
    }
    out
}

#[test]
fn the_hub_is_the_eight_categories_in_order() {
    let titles = |env| hub_items(env).iter().map(|i| item_text(i, env, &Values::default())).collect::<Vec<_>>();
    let want = ["Video...", "Frame Rate...", "Performance...", "Low-End...", "Music & Sounds...", "Quality of Life...", "Gameplay...", "Advanced..."];
    for env in ENVS {
        assert_eq!(titles(env), want, "{env:?}");
    }
}

#[test]
fn every_page_is_reachable_and_the_tree_is_the_registrys() {
    for env in ENVS {
        let pages = walk(env);
        let mut buttons = 0;
        for (id, items) in &pages {
            assert!(items.len() <= MAX_CONTROLS, "{} has {} buttons", page(*id).title, items.len());
            assert!(!items.is_empty(), "{} is empty", page(*id).title);
            buttons += items.iter().filter(|i| matches!(i, Item::Setting(_))).count();
        }
        // every page of the registry with a row to show (or a sub-page that has) is reached, once, and no other
        for p in PAGES.iter().filter(|p| !p.dedicated_only) {
            let has_rows = mc_settings::page_settings(p.id).any(|s| visible(s, env));
            let reached = pages.iter().filter(|(id, _)| *id == p.id).count();
            let want = usize::from(has_rows || mc_settings::children(p.id).any(|c| page_visible(c.id, env)));
            assert_eq!(reached, want, "{} in {env:?}", p.title);
        }
        // every button of the registry is on exactly one page
        let want = mc_settings::SETTINGS.iter().filter(|s| s.has_button() && s.side != mc_settings::Side::Dedicated && visible(s, env)).count();
        assert_eq!(buttons, want, "{env:?}");
        for (_, items) in &pages {
            for i in items {
                if let Item::Setting(s) = i {
                    assert!(s.has_button(), "{} is not a button of its own", s.key);
                    assert_ne!(s.shown, Shown::FileOnly);
                }
            }
        }
    }
}

#[test]
fn the_dedicated_servers_page_is_not_in_the_game() {
    for env in ENVS {
        assert!(walk(env).iter().all(|(id, _)| *id != PageId::Server));
        assert!(!hub_items(env).iter().any(|i| matches!(i, Item::Nav(p) if p.id == PageId::Server)));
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
    }
    // the Vulkan page vanishes with its rows, the Performance page stays
    assert!(!page_visible(PageId::Vulkan, NO_VULKAN) && page_visible(PageId::Vulkan, OPENGL_RUNS));
    assert!(page_visible(PageId::Performance, NO_VULKAN));
    assert!(!page_items(PageId::Performance, NO_VULKAN).iter().any(|i| matches!(i, Item::Nav(p) if p.id == PageId::Vulkan)));
    assert!(page_items(PageId::Performance, OPENGL_RUNS).iter().any(|i| matches!(i, Item::Nav(p) if p.id == PageId::Vulkan)));
    // a row for both renderers is never greyed for the renderer
    for key in ["particle_culling", "frame_limiter", "sky", "renderer"] {
        assert!(!wrong_renderer(row(key), OPENGL_RUNS) && !wrong_renderer(row(key), VULKAN_RUNS), "{key}");
    }
    // the renderer choice itself waits for a build that has Vulkan
    assert!(greyed(row("renderer"), NO_VULKAN, &Values::defaults(NO_VULKAN)) && !greyed(row("renderer"), OPENGL_RUNS, &Values::defaults(OPENGL_RUNS)));
}

#[test]
fn a_row_whose_toggle_is_off_is_greyed() {
    let mut v = Values::defaults(VULKAN_RUNS);
    assert!(!greyed(row("fill_order"), VULKAN_RUNS, &v) && !greyed(row("flight_seconds"), VULKAN_RUNS, &v));
    v.apply(row("perf_layer"), &Edit::Set("off".into()), VULKAN_RUNS);
    v.apply(row("flight_recorder"), &Edit::Set("off".into()), VULKAN_RUNS);
    assert!(greyed(row("fill_order"), VULKAN_RUNS, &v) && greyed(row("flight_seconds"), VULKAN_RUNS, &v) && greyed(row("flight_key"), VULKAN_RUNS, &v));
    // (Native Model Walk needs the emulator thread)
    v.apply(row("emu_thread"), &Edit::Set("off".into()), VULKAN_RUNS);
    assert!(greyed(row("vk_native_model_walk"), VULKAN_RUNS, &v));
}

#[test]
fn the_status_line_names_the_renderer_a_greyed_row_needs() {
    let line = "Needs the Vulkan renderer.";
    for p in [PageId::Vulkan, PageId::Advanced, PageId::Video, PageId::LowEnd, PageId::FogSkyClouds, PageId::Details] {
        assert_eq!(status_lines(p, OPENGL_RUNS, &[], &[]).first().map(String::as_str), Some(line), "{p:?} under OpenGL");
        assert!(!status_lines(p, VULKAN_RUNS, &[], &[]).iter().any(|l| l == line), "{p:?} under Vulkan");
        assert!(!status_lines(p, NO_VULKAN, &[], &[]).iter().any(|l| l == line), "{p:?} without Vulkan: the rows are gone, nothing is greyed");
    }
    // pages with no Vulkan row say nothing
    for p in [PageId::Sounds, PageId::Gameplay, PageId::QualityOfLife, PageId::Particles, PageId::Performance, PageId::FrameRate] {
        assert!(status_lines(p, OPENGL_RUNS, &[], &[]).is_empty(), "{p:?}");
    }
}

#[test]
fn restart_and_next_world_lines_name_the_pages_rows_only() {
    let lines = status_lines(PageId::Performance, VULKAN_RUNS, &["renderer", "vk_tier", "sound_music"], &["simulation_distance"]);
    assert_eq!(lines, ["Restart to apply: Renderer"]);
    // (the OpenGL-only No-Error Context row is greyed while Vulkan runs, which the status line names; it is on Optimisations)
    assert_eq!(status_lines(PageId::Optimisations, VULKAN_RUNS, &[], &[]), ["Needs the OpenGL renderer."]);
    let lines = status_lines(PageId::Gameplay, VULKAN_RUNS, &["renderer"], &["simulation_distance", "share_skin", "enchanting_rework"]);
    assert_eq!(lines, ["Applies to the next world: Simulation, Enchanting Rework"]);
    assert!(status_lines(PageId::Gameplay, VULKAN_RUNS, &[], &[]).is_empty());
    // (the pair's button names the running renderer's key)
    assert_eq!(status_lines(PageId::Optimisations, OPENGL_RUNS, &["section_graph_gl"], &[]), ["Restart to apply: Graph Culling"]);
    // (the greyed OpenGL-only No-Error Context row names the renderer it needs, as the Vulkan rows do under OpenGL)
    assert_eq!(status_lines(PageId::Optimisations, VULKAN_RUNS, &["section_graph_gl"], &[]), ["Needs the OpenGL renderer."]);
}

#[test]
fn hints_show_only_with_option_hints_on() {
    let mut v = Values::defaults(VULKAN_RUNS);
    let items: Vec<Item> = ENVS.iter().flat_map(|e| walk(*e)).flat_map(|(_, i)| i).collect();
    let with_hint: Vec<&Item> = items.iter().filter(|i| matches!(i, Item::Setting(s) if !s.hint.is_empty())).collect();
    assert!(with_hint.len() > 50, "the registry has hints");
    assert!(!v.is_on("option_hints"));
    for i in &items {
        assert_eq!(tooltip(i, &v), None, "no tooltip with Option Hints off");
    }
    v.apply(row("option_hints"), &Edit::Set("on".into()), VULKAN_RUNS);
    for i in &with_hint {
        let Item::Setting(s) = i else { unreachable!() };
        assert_eq!(tooltip(i, &v), Some(s.hint));
    }
    for i in items.iter().filter(|i| matches!(i, Item::Nav(_))) {
        assert_eq!(tooltip(i, &v), None, "a navigation button has no hint");
    }
    // the status lines do not depend on the hints
    assert_eq!(status_lines(PageId::Vulkan, OPENGL_RUNS, &["vk_tier"], &[]), ["Needs the Vulkan renderer.", "Restart to apply: Vulkan Tier"]);
    // Option Hints is a row of Quality of Life, off by default
    assert!(page_items(PageId::QualityOfLife, VULKAN_RUNS).iter().any(|i| matches!(i, Item::Setting(s) if s.key == "option_hints")));
    assert_eq!(text(row("option_hints"), VULKAN_RUNS, &Values::defaults(VULKAN_RUNS)), "Option Hints: OFF");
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
        for p in PAGES.iter().filter(|p| !p.dedicated_only && page_visible(p.id, env)) {
            let edits = reset_edits(p.id, env);
            let page_keys: Vec<&str> = edits.iter().map(|(s, _)| s.key).collect();
            // (a page with nothing but "..." buttons, Advanced without Vulkan, has nothing to reset and no Defaults button)
            assert!(!page_keys.is_empty() || !page_items(p.id, env).iter().any(|i| matches!(i, Item::Setting(_))), "{}", p.title);
            let mut v = start.clone();
            for (s, e) in &edits {
                assert_eq!(*e, Edit::Default);
                v.apply(s, e, env);
            }
            let defaults = Values::defaults(env);
            for s in &all {
                if page_keys.contains(&s.key) {
                    assert_eq!(v.get(s.key), defaults.get(s.key), "{} on {} is reset ({env:?})", s.key, p.title);
                } else {
                    assert_eq!(v.get(s.key), start.get(s.key), "{} is not on {} and keeps its value ({env:?})", s.key, p.title);
                }
            }
            // the rows of the page and the keys they stand for: not those of a sub-page
            for c in mc_settings::children(p.id) {
                assert!(mc_settings::SETTINGS.iter().filter(|s| s.page == c.id).all(|s| !page_keys.contains(&s.key)), "{} is a sub-page of {}", c.title, p.title);
            }
        }
    }
}

#[test]
fn defaults_follow_the_running_renderer_and_the_build() {
    // Lazy Animation is on with Vulkan, off with OpenGL; Occlusion Culling follows the build
    for (env, lazy) in [(OPENGL_RUNS, "off"), (VULKAN_RUNS, "on")] {
        let mut v = Values::defaults(env);
        v.apply(row("lazy_animation"), &Edit::Set(if lazy == "on" { "off" } else { "on" }.into()), env);
        for (s, e) in reset_edits(PageId::Optimisations, env) {
            v.apply(s, &e, env);
        }
        assert_eq!(v.get("lazy_animation"), Some(lazy), "{env:?}");
    }
    let faithful = Env { perf_layer_build: false, ..OPENGL_RUNS };
    let mut v = Values::defaults(faithful);
    v.apply(row("occlusion_culling"), &Edit::Set("on".into()), faithful);
    for (s, e) in reset_edits(PageId::Optimisations, faithful) {
        v.apply(s, &e, faithful);
    }
    assert_eq!(v.get("occlusion_culling"), Some("off"));
    // Game Setting keys are removed
    let mut v = Values::defaults(OPENGL_RUNS);
    v.apply(row("fps_limit"), &Edit::Set("80".into()), OPENGL_RUNS);
    for (s, e) in reset_edits(PageId::FrameRate, OPENGL_RUNS) {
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
    let video: Vec<&str> = page_items(PageId::Video, OPENGL_RUNS).iter().filter_map(|i| if let Item::Setting(s) = i { Some(s.key) } else { None }).collect();
    assert_eq!(video.iter().filter(|k| k.starts_with("render_distance")).count(), 1, "one Render Dist. button");
    assert_eq!(video.iter().filter(|k| k.starts_with("section_graph")).count(), 0);
    assert_eq!(page_items(PageId::Optimisations, OPENGL_RUNS).iter().filter(|i| matches!(i, Item::Setting(s) if s.key.starts_with("section_graph"))).count(), 1);
    // the range is the running renderer's: 2 to 32 with Vulkan, 2 to 16 with OpenGL; the left notch removes the key
    let v = Values::defaults(VULKAN_RUNS);
    assert_eq!(text(rd, VULKAN_RUNS, &v), "Render Dist.: Game Setting");
    assert_eq!(slider_edit(rd, VULKAN_RUNS, 1.0).map(|(t, e)| (t.key, e)), Some(("render_distance", Edit::Set("32".into()))));
    let gl = slider_edit(rd, OPENGL_RUNS, 1.0).unwrap();
    assert_eq!((gl.0.key, gl.1), ("render_distance_gl", Edit::Set("16".into())));
    assert_eq!(slider_edit(rd, OPENGL_RUNS, 0.0).unwrap().1, Edit::Remove);
    let mut v = Values::defaults(OPENGL_RUNS);
    v.apply(row("render_distance_gl"), &Edit::Set("10".into()), OPENGL_RUNS);
    v.apply(row("render_distance"), &Edit::Set("20".into()), OPENGL_RUNS);
    assert_eq!(text(rd, OPENGL_RUNS, &v), "Render Dist.: 10");
    assert_eq!(text(rd, VULKAN_RUNS, &v), "Render Dist.: 20");
    // Defaults on Video resets both keys
    let keys: Vec<&str> = reset_edits(PageId::Video, OPENGL_RUNS).iter().map(|(s, _)| s.key).collect();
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
            assert_eq!(seen.len() as i32, n.total(), "{}: every notch reads differently", s.key);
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
    let v = Values::defaults(OPENGL_RUNS);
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
