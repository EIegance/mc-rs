//! SET-3: the layout of every screen at the narrow and the usual width, the button ids, and the snapshot of the options against the registry.

use super::*;
use crate::options::Opt;
use mc_settings::{Control, PAGES, SETTINGS};

const ENVS: [Env; 3] = [
    Env { vulkan_built: false, vulkan_running: false, perf_layer_build: true },
    Env { vulkan_built: true, vulkan_running: false, perf_layer_build: true },
    Env { vulkan_built: true, vulkan_running: true, perf_layer_build: true },
];

/// The screens a window gives: 320 px is vanilla's least width; 427 x 240 is 854 x 480 at GUI scale 2; 341 x 256 is 1024 x 768 at scale 3.
const SIZES: [(i32, i32); 3] = [(320, 240), (427, 240), (341, 256)];

/// All the screens: the hub (no page) and every page, with their buttons.
fn screens(env: Env) -> Vec<(Option<PageId>, usize)> {
    let mut v = vec![(None, model::hub_items(env).len())];
    for p in PAGES.iter().filter(|p| !p.dedicated_only && model::page_visible(p.id, env)) {
        v.push((Some(p.id), model::page_items(p.id, env).len()));
    }
    v
}

#[test]
fn the_buttons_of_every_screen_fit_the_window_and_leave_room_for_the_status_lines() {
    for env in ENVS {
        for (page, n) in screens(env) {
            for (w, h) in SIZES {
                let mut boxes = Vec::new();
                for k in 0..n {
                    let (x, y) = slot(w, h, k);
                    boxes.push((x, y, 150));
                }
                let (defaults, done) = bottom_row(w, h, page.is_some());
                boxes.extend(defaults);
                boxes.push(done);
                for &(x, y, bw) in &boxes {
                    assert!(x >= 0 && x + bw <= w && y >= 0 && y + 20 <= h, "{page:?} {w}x{h}: ({x},{y}) {bw}");
                }
                // no two buttons overlap
                for (i, a) in boxes.iter().enumerate() {
                    for b in &boxes[i + 1..] {
                        assert!(a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0 || a.1 + 20 <= b.1 || b.1 + 20 <= a.1, "{page:?} {w}x{h}: {a:?} on {b:?}");
                    }
                }
                // the grid ends above the three status lines (10 px each) that end 4 px above the bottom row
                if n > 0 {
                    let last = slot(w, h, n - 1).1 + 20;
                    assert!(last <= done.1 - 4 - 30, "{page:?} {w}x{h}: the grid ends at {last}, the bottom row starts at {}", done.1);
                }
            }
        }
    }
}

#[test]
fn the_ids_do_not_clash_with_the_games_options_or_each_other() {
    for id in [DONE, DEFAULTS, ITEM_ID, ITEM_ID + 11] {
        assert!(Opt::by_id(id).is_none(), "{id} is an option's id");
    }
    const { assert!(DONE != DEFAULTS && DEFAULTS < ITEM_ID) };
    const { assert!(mc_settings::MAX_CONTROLS as i32 + ITEM_ID < RESET_ID) };
}

#[test]
fn defaults_sits_left_of_done_on_a_page_and_the_hub_has_only_done() {
    let (defaults, done) = bottom_row(427, 240, true);
    let defaults = defaults.expect("a page has Defaults");
    assert!(defaults.0 + defaults.2 < done.0 && defaults.1 == done.1);
    let (none, done) = bottom_row(427, 240, false);
    assert!(none.is_none() && done.0 + done.2 / 2 == 427 / 2 && done.2 == 200);
}

#[test]
fn the_grid_is_vanillas_two_columns() {
    assert_eq!(slot(427, 240, 0), (427 / 2 - 155, 240 / 6 - 12));
    assert_eq!(slot(427, 240, 1).0 - slot(427, 240, 0).0, 160);
    assert_eq!(slot(427, 240, 2).1 - slot(427, 240, 0).1, 24);
}

#[test]
fn the_snapshot_has_a_word_the_registry_accepts_for_every_button() {
    let v = snapshot_of(&gfx_options::GfxOptions::default(), &ext_options::ExtOptions::default(), false);
    for s in SETTINGS.iter().filter(|s| s.side != mc_settings::Side::Dedicated && s.shown != mc_settings::Shown::Launcher && !matches!(s.control, Control::FogCurve | Control::Editor(_))) {
        match (v.get(s.key), s.default) {
            (None, mc_settings::DefaultValue::Absent) => {}
            (None, _) => panic!("{} has no word in the snapshot", s.key),
            (Some(w), _) => assert!(s.accepts(w), "{}: the snapshot says {w:?}", s.key),
        }
    }
    // the fog curve is a curve text
    assert!(SETTINGS.iter().find(|s| s.key == "fog_curve").unwrap().accepts(v.get("fog_curve").unwrap()));
    // the game's defaults are the registry's (SET-1 pins it for the typed options; here for the words the screens read)
    let env = Env { vulkan_built: true, vulkan_running: false, perf_layer_build: cfg!(feature = "perf-layer") };
    for s in SETTINGS.iter().filter(|s| s.side != mc_settings::Side::Dedicated && s.shown != mc_settings::Shown::Launcher && s.key != "option_hints") {
        assert_eq!(v.get(s.key), s.default_value(env.vulkan_running, env.perf_layer_build), "default of {}", s.key);
    }
}

#[test]
fn every_screen_can_be_opened_by_name() {
    assert!(SettingsScreen::named("").is_some() && SettingsScreen::named("hub").is_some() && SettingsScreen::named("curve").is_some());
    for p in PAGES.iter().filter(|p| !p.dedicated_only) {
        assert!(SettingsScreen::named(p.title).is_some(), "{}", p.title);
    }
    assert!(SettingsScreen::named("nope").is_none() && SettingsScreen::named("server").is_none());
}
