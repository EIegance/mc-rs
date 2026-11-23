//! SET-UI: the layout of the screen at the narrow and the usual width, the sections of the list, the button ids, the names that open it, and the
//! snapshot of the options against the registry.

use super::*;
use crate::options::Opt;
use mc_settings::{Control, SETTINGS};

const ENVS: [Env; 3] = [
    Env { vulkan_built: false, vulkan_running: false, perf_layer_build: true },
    Env { vulkan_built: true, vulkan_running: false, perf_layer_build: true },
    Env { vulkan_built: true, vulkan_running: true, perf_layer_build: true },
];

/// The windows a screen gets: 320 px is vanilla's least width; 427 x 240 is 854 x 480 at GUI scale 2; 341 x 256 is 1024 x 768 at scale 3; the
/// last two are GUI scale 1 at 1280 x 720 and 1920 x 1080.
const SIZES: [(i32, i32); 5] = [(320, 240), (427, 240), (341, 256), (1280, 720), (1920, 1080)];

/// Six pixels a character, the vanilla font's widest digits and letters; the real font is narrower, so a layout that fits this fits the game.
fn measure(t: &str) -> i32 {
    t.chars().count() as i32 * 6
}

#[test]
fn the_parts_of_the_screen_fit_every_window_and_do_not_overlap() {
    for (w, h) in SIZES {
        let g = layout::geometry(w, h);
        assert_eq!((g.width, g.height), (w, h));
        // the tabs are in a row, inside the window, apart
        let n = UI_PAGES.len();
        let mut right = 0;
        for (i, page) in UI_PAGES.iter().enumerate() {
            let (x, y, tw, th) = g.tab(i, n);
            assert!(x >= right && x >= 0 && x + tw <= w && tw >= 40 && y + th <= g.search.1, "{w}x{h} tab {i}: ({x},{y},{tw},{th})");
            right = x + tw;
            // the label fits (the short form when the title does not)
            let label = tab_label(*page, tw, &measure);
            assert!(measure(label) <= tw - 6 || label == page.short(), "{w}x{h}: {label}");
        }
        // the search box is under the tabs and above the list
        let (sx, sy, sw, sh) = g.search;
        assert!(sx >= 0 && sx + sw <= w && sy >= g.tabs_y + g.tabs_h && sy + sh <= g.list_top, "{w}x{h}: search {:?}", g.search);
        // the list has room for a few rows, the controls and descriptions are inside the window, side by side
        assert!(g.view_h() >= 80, "{w}x{h}: the list shows {} px", g.view_h());
        assert!(g.ctrl_x >= 0 && g.ctrl_x + g.ctrl_w <= g.desc_x && g.desc_x + g.desc_w <= g.bar_x, "{w}x{h}: {g:?}");
        assert!(g.ctrl_w >= 110 && g.ctrl_w <= layout::CONTROL_W && g.desc_w >= 90, "{w}x{h}: {g:?}");
        assert!(g.bar_x + 6 <= w);
        // the bottom row: Defaults left of Done, both inside, under the status lines
        for with_defaults in [true, false] {
            let (defaults, done) = g.bottom_row(with_defaults);
            let boxes: Vec<_> = defaults.into_iter().chain([done]).collect();
            for &(x, y, bw) in &boxes {
                assert!(x >= 0 && x + bw <= w && y >= g.list_bottom + 20 && y + 20 <= h, "{w}x{h}: ({x},{y}) {bw}");
            }
            if let Some(d) = defaults {
                assert!(d.0 + d.2 < done.0 && d.1 == done.1);
            } else {
                assert_eq!(done.0 + done.2 / 2, w / 2);
            }
        }
    }
}

#[test]
fn the_control_is_about_forty_per_cent_of_the_content_at_the_usual_widths() {
    let g = layout::geometry(427, 240);
    assert_eq!(g.ctrl_w, 150);
    // a wide window keeps the 150 px button and gives the rest to the description
    let wide = layout::geometry(1920, 1080);
    assert_eq!(wide.ctrl_w, 150);
    assert!(wide.desc_w > 300);
    // a narrow one shrinks the control but never below 110 px
    assert!(layout::geometry(320, 240).ctrl_w >= 110);
}

#[test]
fn tab_labels_use_the_short_form_only_when_the_title_does_not_fit() {
    assert_eq!(tab_label(UiPage::Performance, 80, &measure), "Performance");
    assert_eq!(tab_label(UiPage::Performance, 50, &measure), "Perf.");
    assert_eq!(tab_label(UiPage::Graphics, 60, &measure), "Graphics");
    assert_eq!(tab_label(UiPage::World, 30, &measure), "World");
    for p in UI_PAGES {
        assert!(!p.short().is_empty() && p.short().len() <= p.title().len());
    }
}

#[test]
fn the_sections_follow_the_categories_and_a_search_names_the_page() {
    for env in ENVS {
        let v = Values::defaults(env);
        for p in mc_settings::SEARCH_PAGES {
            let rows = model::ui_rows(p, env);
            let sections = sections_of(&rows, false, env, &v);
            let headers: Vec<&str> = sections.iter().map(|s| s.header.as_str()).collect();
            // the headers are the page's categories that have a visible row, once each, in order
            let want: Vec<&str> = p.categories().iter().copied().filter(|c| rows.iter().any(|s| s.category == *c)).collect();
            assert_eq!(headers, want, "{p:?} in {env:?}");
            assert_eq!(sections.iter().map(|s| s.rows.len()).sum::<usize>(), rows.len());
            // a tag exactly where the row has a cost
            for (s, row) in rows.iter().zip(sections.iter().flat_map(|s| s.rows.iter())) {
                assert_eq!(row.tag, s.cost.map(Cost::label), "{}", s.key);
                assert!(row.desc.starts_with(s.hint));
            }
        }
        let found = model::search("zoom", env);
        let sections = sections_of(&found, true, env, &v);
        assert!(sections.iter().any(|s| s.header.starts_with("Interface: ")), "{:?}", sections.iter().map(|s| &s.header).collect::<Vec<_>>());
        assert!(sections.iter().all(|s| s.header.contains(": ")));
    }
}

#[test]
fn every_page_lays_out_in_rows_that_fit_their_text_and_scrolls_to_its_end() {
    for env in ENVS {
        let v = Values::defaults(env);
        for (w, h) in SIZES {
            let g = layout::geometry(w, h);
            for p in mc_settings::SEARCH_PAGES {
                let rows = model::ui_rows(p, env);
                let l = layout::build(&g, &sections_of(&rows, false, env, &v), &measure);
                // every row once, in order, below each other without a gap or overlap
                let mut y = 0;
                let mut next_row = 0;
                for e in &l.entries {
                    assert_eq!(e.y, y, "{p:?} {w}x{h}: entries are stacked");
                    y += e.h;
                    match &e.kind {
                        Kind::Header(_) => assert_eq!(e.h, layout::HEADER_H),
                        Kind::Row(k) => {
                            assert_eq!(*k, next_row);
                            next_row += 1;
                            // the lines fit the description column (the tag takes room from the first)
                            assert!(!e.lines.is_empty());
                            for (n, line) in e.lines.iter().enumerate() {
                                let room = g.desc_w - if n == 0 { e.tag_w } else { 0 };
                                assert!(measure(line) <= room || !line.contains(' '), "{p:?} {w}x{h}: {line:?} is wider than {room}");
                            }
                            // the row is as tall as its text, at least a button, and holds both
                            assert!(e.h >= layout::CONTROL_H + layout::ROW_GAP && e.h >= e.lines.len() as i32 * layout::LINE_H + layout::ROW_GAP);
                            assert!(e.control_y() >= e.y && e.control_y() + layout::CONTROL_H <= e.y + e.h);
                            assert!(e.text_y() >= e.y && e.text_y() + e.lines.len() as i32 * layout::LINE_H <= e.y + e.h + 1);
                        }
                    }
                }
                assert_eq!(next_row, rows.len());
                assert_eq!(l.content_h, y);
                // the scroll reaches the last row's bottom and no further
                let max = layout::max_scroll(l.content_h, g.view_h());
                assert_eq!(max, (l.content_h - g.view_h()).max(0));
                assert_eq!(layout::clamp_scroll(1e9, l.content_h, g.view_h()), max as f32);
                assert_eq!(layout::clamp_scroll(-5.0, l.content_h, g.view_h()), 0.0);
                if max > 0 {
                    let last = l.entries.last().unwrap();
                    assert!(last.y + last.h - max <= g.view_h(), "the end of the list is in view at the last scroll");
                }
            }
        }
    }
}

#[test]
fn a_page_needs_scrolling_in_a_small_window_and_the_big_ones_are_long() {
    let env = ENVS[2];
    let v = Values::defaults(env);
    let g = layout::geometry(427, 240);
    for p in [UiPage::Graphics, UiPage::Performance] {
        let l = layout::build(&g, &sections_of(&model::ui_rows(p, env), false, env, &v), &measure);
        assert!(l.content_h > 3 * g.view_h(), "{p:?}: {} px", l.content_h);
    }
}

#[test]
fn a_header_is_found_by_name_for_the_jump() {
    let env = ENVS[2];
    let v = Values::defaults(env);
    let g = layout::geometry(427, 240);
    let l = layout::build(&g, &sections_of(&model::ui_rows(UiPage::Interface, env), false, env, &v), &measure);
    let (hud, last) = (l.header_y("HUD").unwrap(), l.header_y("Inventory Sorting").unwrap());
    assert_eq!(hud, 0);
    assert!(last > hud && l.header_y("Nope").is_none());
    // the jump clamps to the end of the list
    assert!(layout::clamp_scroll(last as f32, l.content_h, g.view_h()) <= layout::max_scroll(l.content_h, g.view_h()) as f32);
    // the control of a row of the section sits under its header
    let first_row = l.entries.iter().find(|e| e.y > last && matches!(e.kind, Kind::Row(_))).unwrap();
    assert_eq!(first_row.y, last + layout::HEADER_H);
}

#[test]
fn the_cost_tags_are_green_yellow_and_red() {
    assert_eq!(cost_color(Cost::NoCost), cost_color(Cost::LowCost));
    assert_eq!(cost_color(Cost::SavesTime), cost_color(Cost::LowCost));
    assert_eq!(cost_color(Cost::MediumCost), 16777045);
    assert_eq!(cost_color(Cost::HighCost), 16733525);
    assert_ne!(cost_color(Cost::LowCost), cost_color(Cost::HighCost));
}

#[test]
fn the_ids_do_not_clash_with_the_games_options_or_each_other() {
    for id in [DONE, DEFAULTS, ADVANCED, TAB_ID, TAB_ID + 5, ITEM_ID, ITEM_ID + SETTINGS.len() as i32] {
        assert!(Opt::by_id(id).is_none(), "{id} is an option's id");
    }
    const { assert!(DONE != DEFAULTS && DEFAULTS < TAB_ID && ADVANCED > DEFAULTS && ADVANCED < TAB_ID && TAB_ID + 6 <= ITEM_ID) };
    // (a list of every setting still ends before the id of the reset question)
    assert!(ITEM_ID + (SETTINGS.len() as i32) < RESET_ID);
}

#[test]
fn the_snapshot_has_a_word_the_registry_accepts_for_every_row() {
    let v = snapshot_of(&gfx_options::GfxOptions::default(), &ext_options::ExtOptions::default(), false);
    for s in SETTINGS.iter().filter(|s| s.side != mc_settings::Side::Dedicated && !matches!(s.control, Control::FogCurve | Control::Editor(_))) {
        match (v.get(s.key), s.default) {
            (None, mc_settings::DefaultValue::Absent) => {}
            (None, _) => panic!("{} has no word in the snapshot", s.key),
            (Some(w), _) => assert!(s.accepts(w), "{}: the snapshot says {w:?}", s.key),
        }
    }
    // the fog curve is a curve text
    assert!(SETTINGS.iter().find(|s| s.key == "fog_curve").unwrap().accepts(v.get("fog_curve").unwrap()));
    // the game's defaults are the registry's (SET-1 pins it for the typed options; here for the words the screens read), the Backports switches
    // included: on when the file says nothing
    // (the renderer a file with no key gets: Vulkan where the build has it)
    let env = Env { vulkan_built: true, vulkan_running: gfx_options::default_renderer() == "vulkan", perf_layer_build: cfg!(feature = "perf-layer") };
    for s in SETTINGS.iter().filter(|s| s.side != mc_settings::Side::Dedicated && s.key != "option_hints" && s.key != "renderer") {
        assert_eq!(v.get(s.key), s.default_value(env.vulkan_running, env.perf_layer_build), "default of {}", s.key);
    }
}

#[test]
fn every_screen_can_be_opened_by_name() {
    assert!(SettingsScreen::named("").is_some() && SettingsScreen::named("hub").is_some() && SettingsScreen::named("curve").is_some());
    // the six pages by title, any case, and the Advanced page of Performance
    for p in mc_settings::SEARCH_PAGES {
        assert!(SettingsScreen::named(p.title()).is_some(), "{}", p.title());
        assert!(SettingsScreen::named(&p.title().to_ascii_uppercase()).is_some());
    }
    // the old pages of the tree still open (scenes and scripts name them)
    for p in mc_settings::PAGES.iter().filter(|p| !p.dedicated_only) {
        assert!(SettingsScreen::named(p.title).is_some(), "{}", p.title);
    }
    assert!(SettingsScreen::named("search:zoom").is_some());
    assert!(SettingsScreen::named("nope").is_none() && SettingsScreen::named("server").is_none());
}

#[test]
fn a_named_page_is_the_page_and_the_jump_the_old_pages_category() {
    let s = SettingsScreen::at(UiPage::Interface, "Camera");
    assert_eq!((s.page, s.jump), (UiPage::Interface, Some("Camera")));
    let hub = SettingsScreen::page(UiPage::Gameplay);
    assert_eq!((hub.page, hub.jump), (UiPage::Gameplay, None));
    assert!(!hub.searching());
}

/// PERF-ADVANCED: the bottom row of the Performance page and of its Advanced page is three buttons (Defaults, Advanced... / Performance, Done) that fit the
/// 310 px of the row of two and do not overlap, in every window.
#[test]
fn the_row_of_three_of_the_performance_pages_fits_where_the_row_of_two_does() {
    for (w, h) in SIZES {
        let g = layout::geometry(w, h);
        let row = g.bottom_row3();
        let (d, done) = g.bottom_row(true);
        let (d, done) = (d.unwrap(), done);
        assert_eq!((row[0].0, row[2].0 + row[2].2), (d.0, done.0 + done.2), "{w}x{h}: the same width as the row of two");
        for i in 0..3 {
            let (x, y, bw) = row[i];
            assert!(x >= 0 && x + bw <= w && y == g.bottom_y && bw >= 100, "{w}x{h}: {row:?}");
            if i > 0 {
                assert!(row[i - 1].0 + row[i - 1].2 < x, "{w}x{h}: {row:?} overlap");
            }
        }
    }
    // the Advanced page opens by name and by its old pages' names, on the Performance tab
    assert_eq!(SettingsScreen::page(UiPage::PerfAdvanced).page.tab(), UiPage::Performance);
    for name in ["advanced performance", "advanced", "culling", "optimisations", "vulkan optimisations"] {
        assert!(SettingsScreen::named(name).is_some(), "{name}");
    }
    assert_eq!(super::page_index(UiPage::PerfAdvanced), super::page_index(UiPage::Performance));
}

/// SETTINGS-A: an edit of a row reaches the part of the client its `view` names, and a row that waits for the next world or a restart is listed
/// by `pending()` whichever part holds it (Dry Nether and End, the Backports switches, the update switches).
#[test]
fn an_edit_of_every_stored_row_reads_back_and_the_waiting_ones_are_pending() {
    use mc_settings::{Apply, View};
    let env = Env { vulkan_built: true, vulkan_running: true, perf_layer_build: cfg!(feature = "perf-layer") };
    let mut waiting = Vec::new();
    for s in SETTINGS.iter().filter(|s| matches!(s.view, View::Ext | View::Store) && s.has_ui_row()) {
        let before = snapshot();
        let current = before.get(s.key).unwrap_or_else(|| panic!("{}: no word in the snapshot", s.key)).to_string();
        let new = match s.control {
            Control::Toggle => if current == "on" { "off" } else { "on" },
            Control::Choice(list) => match list.iter().map(|(v, _)| *v).find(|v| *v != current) {
                Some(v) => v,
                None => continue,
            },
            _ => continue,
        };
        if s.view == View::Ext {
            // (a row whose change is put into another module at once is left to that module's tests: the statics are process-wide)
            let (now, mut probe) = (ext_options::current(), ext_options::current());
            probe.set(s.key, new);
            if !ext_options::live_changes(Some(&now), &probe).is_empty() {
                continue;
            }
        }
        apply_edits(&mut |_| {}, &[(s, Edit::Set(new.to_string()))], env);
        assert_eq!(snapshot().get(s.key), Some(new), "{} ({:?}): the edit did not reach its view", s.key, s.view);
        let (restart, world) = pending();
        assert_eq!(restart.contains(&s.key), s.apply == Apply::Restart, "{}: restart line", s.key);
        assert_eq!(world.contains(&s.key), s.apply == Apply::NextWorld, "{}: next-world line", s.key);
        if s.apply != Apply::Live {
            waiting.push(s.key);
        }
        // a world that opened after the edit applied it: the next-world line no longer lists it (a restart row still waits for the restart)
        let (restart, world) = super::pending_since(Some(super::world_base_now()));
        assert!(!world.contains(&s.key), "{}: still on the next-world line after a world opened", s.key);
        assert_eq!(restart.contains(&s.key), s.apply == Apply::Restart, "{}: restart line after a world opened", s.key);
        // (back to the start: the next row sees only its own edit)
        apply_edits(&mut |_| {}, &[(s, Edit::Set(current.clone()))], env);
        let (restart, world) = pending();
        assert!(!restart.contains(&s.key) && !world.contains(&s.key), "{}: an edit back to the start's word is no longer pending", s.key);
    }
    for key in ["dry_nether_end", "bp_ghast_aim", "backports"] {
        assert!(waiting.contains(&key), "{key} was not checked");
    }
}

/// VOX one switch (user 2026-11-18): the Gameplay list has the Villager Overhaul switch and the row that opens the Customize window, not the nine parts;
/// a search still finds a part, and Defaults reaches the parts through their parent.
#[test]
fn the_gameplay_list_has_one_villager_switch_and_the_parts_are_in_their_own_window() {
    for env in ENVS {
        let mut s = SettingsScreen::page(UiPage::Gameplay);
        s.env = env;
        let keys: Vec<&str> = s.pick_rows().iter().map(|r| r.key).collect();
        assert!(keys.contains(&"villager_overhaul") && keys.contains(&"villager_editor"), "{env:?}");
        assert!(!keys.iter().any(|k| mc_settings::setting(k).is_some_and(|s| s.is_sub_option())), "{env:?}: {keys:?}");
        // the old villager rows are still rows of the page for the model (search, Defaults)
        assert!(model::ui_rows(UiPage::Gameplay, env).iter().filter(|r| r.is_sub_option()).count() == 10);
        // a search names a part
        assert!(model::search("patrol", env).iter().any(|r| r.key == "vox_patrols"));
    }
    // the editor row opens the window, which lists the switch and its nine parts
    assert!(matches!(mc_settings::setting("villager_editor").unwrap().control, Control::Editor("villagers")));
    let _ = editor("villagers");
}
