//! Tests of the Extensions tab: the page list and the rows come from the registry, in the game's order; the Vulkan rows follow the build list; the
//! controls turn into words of the file and back.

use super::*;
use mc_settings::{Control, Renderer, PAGES};

fn vulkan_build() -> BuildFeatures {
    BuildFeatures { found: true, vulkan: true, perf_layer: true }
}

fn gl_build() -> BuildFeatures {
    BuildFeatures { found: true, vulkan: false, perf_layer: true }
}

#[test]
fn the_page_list_is_the_registry_tree_with_the_sub_pages_after_their_parent() {
    let list = page_list(&vulkan_build());
    let want: Vec<(PageId, usize)> = {
        fn walk(v: &mut Vec<(PageId, usize)>, id: PageId, level: usize) {
            v.push((id, level));
            for c in PAGES.iter().filter(|c| c.parent == Some(id)) {
                walk(v, c.id, level + 1);
            }
        }
        let mut v = Vec::new();
        for top in PAGES.iter().filter(|p| p.parent.is_none() && !p.dedicated_only) {
            walk(&mut v, top.id, 0);
        }
        v
    };
    assert_eq!(list, want);
    // every page of the game is there (the dedicated server's page is the Server Manager's)
    for p in PAGES.iter().filter(|p| !p.dedicated_only) {
        assert!(list.iter().any(|(id, _)| *id == p.id), "{}", p.title);
    }
    assert!(!list.iter().any(|(id, _)| *id == PageId::Server));
    let titles: Vec<&str> = list.iter().map(|(id, _)| mc_settings::page(*id).title).collect();
    assert_eq!(titles[..3], ["Video", "Fog, Sky & Clouds", "Details"]);
}

#[test]
fn every_page_shows_its_rows_in_the_order_of_the_games_screen() {
    for (id, _) in page_list(&vulkan_build()) {
        let shown: Vec<&str> = page_rows(id, &vulkan_build()).iter().map(|s| s.label).collect();
        let game: Vec<&str> = mc_settings::launcher_page_settings(id).map(|s| s.label).collect();
        assert_eq!(shown, game, "{id:?}");
        // (the parts of the villager overhaul fold out under their switch)
        let top = page_rows(id, &vulkan_build()).iter().filter(|s| !s.is_sub_option()).count();
        assert!(top <= mc_settings::MAX_CONTROLS, "{id:?}");
    }
    // the first page, label by label
    let video: Vec<&str> = page_rows(PageId::Video, &vulkan_build()).iter().map(|s| s.label).collect();
    assert_eq!(video[0], "Render Dist.");
    assert!(video.contains(&"Entity Distance") && video.contains(&"Mipmaps"));
}

#[test]
fn the_vulkan_rows_are_hidden_when_no_vulkan_client_is_in_the_build_list() {
    let with = page_list(&vulkan_build());
    let without = page_list(&gl_build());
    assert!(with.iter().any(|(id, _)| *id == PageId::Vulkan));
    assert!(!without.iter().any(|(id, _)| *id == PageId::Vulkan), "a page whose rows are all hidden loses its entry");
    // Advanced has only Vulkan rows of its own (and Client Relight, which is no Vulkan row), but its sub-page stays
    assert!(page_rows(PageId::Advanced, &gl_build()).iter().all(|s| s.key == "client_relight"));
    assert!(without.iter().any(|(id, _)| *id == PageId::Advanced) && without.iter().any(|(id, _)| *id == PageId::FlightRecorder));
    for (id, _) in &without {
        assert!(page_rows(*id, &gl_build()).iter().all(|s| s.renderer != Renderer::Vulkan || has_partner(s)), "{id:?}");
    }
    // Render Distance and Graph Culling keep their row (one key per renderer)
    assert!(page_rows(PageId::Video, &gl_build()).iter().any(|s| s.label == "Render Dist."));
    assert!(page_rows(PageId::PerfCulling, &gl_build()).iter().any(|s| s.label == "Graph Culling"));
    // no client found at all: no Vulkan client either
    assert!(!page_list(&BuildFeatures::default()).iter().any(|(id, _)| *id == PageId::Vulkan));
}

#[test]
fn the_rows_of_the_renderer_that_is_not_selected_are_greyed() {
    let tier = mc_settings::setting("vk_tier").unwrap();
    assert!(row_greyed(tier, false) && !row_greyed(tier, true));
    let rod = mc_settings::setting("rod_fix").unwrap();
    assert!(!row_greyed(rod, false) && !row_greyed(rod, true), "both renderers");
    // the one button of Render Distance edits the key of the selected renderer
    let rd = mc_settings::setting("render_distance").unwrap();
    assert!(!row_greyed(rd, false) && !row_greyed(rd, true));
    assert_eq!(target(rd, true).key, "render_distance");
    assert_eq!(target(rd, false).key, "render_distance_gl");
    assert_eq!(target(tier, false).key, "vk_tier");
}

#[test]
fn a_slider_notch_is_a_word_of_the_file_and_back() {
    for s in SETTINGS.iter().filter(|s| s.side != mc_settings::Side::Dedicated && matches!(s.control, Control::Slider { .. })) {
        let Control::Slider { min, max, step, low, high, file_div, .. } = s.control else { unreachable!() };
        let (lo, hi) = notch_range(min, max, step, low, high);
        let mut n = min;
        while n <= max {
            let word = word_of(n, s).unwrap();
            assert!(s.accepts(&word), "{}: {word}", s.key);
            assert_eq!(notch_of(Some(&word), s), n, "{} {word}", s.key);
            n += step;
        }
        // the extra notches
        if let Some(e) = low {
            assert_eq!(word_of(lo, s), e.file_value().map(str::to_string), "{}", s.key);
            assert_eq!(notch_of(e.file_value(), s), lo, "{}", s.key);
            assert_eq!(notch_text(lo, s), e.label());
        }
        if let Some(e) = high {
            assert_eq!(word_of(hi, s), e.file_value().map(str::to_string), "{}", s.key);
            assert_eq!(notch_of(e.file_value(), s), hi, "{}", s.key);
        }
        // no key: the low notch (Game Setting), else the default
        if s.default_value(false, true).is_none() {
            assert_eq!(notch_of(None, s), lo, "{}", s.key);
        }
        let _ = file_div;
    }
    let scale = mc_settings::setting("fog_scale").unwrap();
    assert_eq!((word_of(175, scale).as_deref(), word_of(100, scale).as_deref(), word_of(25, scale).as_deref()), (Some("1.75"), Some("1"), Some("0.25")));
    assert_eq!(notch_text(175, scale), "175%");
    assert_eq!(notch_of(Some("0.85"), scale), 85);
    let fps = mc_settings::setting("fps_limit").unwrap();
    assert_eq!((notch_text(0, fps).as_str(), notch_text(60, fps).as_str(), notch_text(270, fps).as_str()), ("Game Setting", "60", "Unlimited"));
    assert_eq!(parse_notch("unlimited", fps), Some(270.0));
    assert_eq!(parse_notch("90", fps), Some(90.0));
}

#[test]
fn the_fog_curve_check_names_each_fault() {
    assert_eq!(fog_curve_error("0.25:0,1:1"), None);
    assert_eq!(fog_curve_error("0:0.1,0.3:0.2,0.6:0.5,1:1"), None);
    assert!(fog_curve_error("0.5").unwrap().contains("not x:y"));
    assert!(fog_curve_error("a:b,1:1").unwrap().contains("not a number"));
    assert!(fog_curve_error("0:0,2:1").unwrap().contains("not from 0 to 1"));
    assert!(fog_curve_error("0.5:0,0.5:1").unwrap().contains("after the previous x"));
    assert!(fog_curve_error("0.5:0").unwrap().contains("at least 2"));
    let many: Vec<String> = (0..17).map(|i| format!("{}:0.5", f64::from(i) / 20.0)).collect();
    assert!(fog_curve_error(&many.join(",")).unwrap().contains("at most 16"));
}

/// Draws every page, with every combination of the renderer and the build, to see that nothing panics and that the tab changes the store only
/// through its controls.
#[test]
fn every_page_draws() {
    for (build, renderer) in [(vulkan_build(), "vulkan"), (vulkan_build(), "gl"), (gl_build(), "gl"), (BuildFeatures::default(), "gl")] {
        let dir = tempfile::tempdir().unwrap();
        let mut map = std::collections::HashMap::new();
        map.insert("renderer".to_string(), renderer.to_string());
        map.insert("option_hints".to_string(), "on".to_string());
        map.insert("fog_mode".to_string(), "curve".to_string());
        let mut store = ExtStore::new(dir.path().join("rust-extensions.txt"), map, build);
        let before = store.text();
        let mut tab = ExtensionsTab::default();
        let ctx = egui::Context::default();
        for (id, _) in page_list(&build) {
            tab.select(id);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                tab.show(ui, theme::palette(false), &mut store, Build::Rust, None, Some(dir.path()));
            });
            out.textures_delta.clear();
        }
        assert_eq!(store.text(), before, "drawing changes nothing");
        assert!(!dir.path().join("rust-extensions.txt").exists(), "and writes nothing");
    }
}

/// VOX one switch (user 2026-11-18): the Villagers page lists the overhaul once; its ten parts fold out under it.
#[test]
fn the_villagers_page_lists_one_switch_and_the_parts_fold_out_under_it() {
    let rows = page_rows(PageId::Villagers, &vulkan_build());
    let listed: Vec<&str> = rows.iter().filter(|s| listed_on_page(s)).map(|s| s.key).collect();
    // (Villager Looks folds out under the overhaul with the ten parts, user 2026-11-22)
    assert_eq!(listed, ["villager_overhaul"]);
    assert_eq!(rows.iter().filter(|s| s.parent == Some("villager_overhaul")).count(), 11);
    assert!(rows.iter().any(|s| s.key == "vox_looks" && s.parent == Some("villager_overhaul")));
    // no other page loses a row
    for (id, _) in page_list(&vulkan_build()).into_iter().filter(|(id, _)| *id != PageId::Villagers) {
        assert!(page_rows(id, &vulkan_build()).iter().all(|s| listed_on_page(s)), "{id:?}");
    }
}
