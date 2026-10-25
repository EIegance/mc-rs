//! EXT-SORT-6: the layout of the editor at the windows a player has, the slots where the chest texture has them, a click-through of the editor's buttons
//! on the model to the file and back, and the scripted steps.

use super::*;
use crate::inv_sort::edit::Editor;
use crate::settings_model as model;
use mc_core::inv_sort::rules::parse_slot_name;
use mc_core::inv_sort::{preset, Prefer, SortingFile, ToolType};
use mc_settings::PageId;

/// 320 x 240 is vanilla's least window at GUI scale 2 (640 x 480); 427 x 240 is 854 x 480 at scale 2; 341 x 256 is 1024 x 768 at scale 3; the others are
/// larger windows.
const SIZES: [(i32, i32); 6] = [(320, 240), (427, 240), (341, 256), (400, 300), (480, 270), (640, 360)];

fn overlap(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

#[test]
fn every_button_fits_every_window_and_none_overlaps() {
    for (w, h) in SIZES {
        let g = geo(w, h);
        let all = rects(&g);
        for (id, r) in &all {
            assert!(r.x >= 0 && r.y >= 0 && r.x + r.w <= w && r.y + r.h <= h, "{w}x{h}: button {id} at {r:?}");
            assert!(r.w >= 20, "{w}x{h}: button {id} is {} wide", r.w);
        }
        for (i, (a, ra)) in all.iter().enumerate() {
            for (b, rb) in &all[i + 1..] {
                assert!(!overlap(ra, rb), "{w}x{h}: buttons {a} and {b} overlap: {ra:?} {rb:?}");
            }
        }
        // the picture is on the screen and Kept sits under it, clear of the bottom row
        assert!(g.left >= 0 && g.left + g.total <= w, "{w}x{h}: {g:?}");
        assert!(g.pic.1 + PIC_H <= g.bottom_y, "{w}x{h}: the picture reaches the bottom row");
        let kept = all.iter().find(|(id, _)| *id == KEPT).unwrap().1;
        assert!(kept.y + kept.h <= g.bottom_y - 2 && kept.y >= g.pic.1 + PIC_H, "{w}x{h}: Kept at {kept:?}");
        // the panel ends above the status line and the bottom row
        let panel_end = all.iter().filter(|(id, _)| [EMPTY, LOCKED].contains(id)).map(|(_, r)| r.y + r.h).max().unwrap();
        assert!(panel_end <= g.bottom_y - 12, "{w}x{h}: the panel ends at {panel_end}, the status line is at {}", g.bottom_y - 11);
        // the panel is right of the picture
        assert!(g.panel_x >= g.left + PIC_W, "{w}x{h}");
        // the top row is clear of the title (a line of 8 px at y = 6)
        assert!(g.top_y >= 15);
    }
}

#[test]
fn the_panel_is_as_wide_as_the_window_allows() {
    let narrow = geo(320, 240);
    let usual = geo(427, 240);
    assert_eq!((narrow.panel_w, usual.panel_w), (132, 190));
    assert!(narrow.left >= 2 && usual.left >= 24);
}

#[test]
fn the_slots_are_where_the_chest_texture_has_them() {
    let g = geo(427, 240);
    let (px, py) = g.pic;
    assert_eq!(slot_origin(&g, parse_slot_name("m1").unwrap()), (px + 8, py + 15));
    assert_eq!(slot_origin(&g, parse_slot_name("m10").unwrap()), (px + 8, py + 33));
    assert_eq!(slot_origin(&g, parse_slot_name("m27").unwrap()), (px + 8 + 8 * 18, py + 15 + 2 * 18));
    assert_eq!(slot_origin(&g, parse_slot_name("h1").unwrap()), (px + 8, py + 73));
    assert_eq!(slot_origin(&g, parse_slot_name("h9").unwrap()), (px + 8 + 8 * 18, py + 73));
    // the hotbar is 4 px below the last row of the main inventory
    assert_eq!(slot_origin(&g, 0).1 - (slot_origin(&g, 9 + 18).1 + 18), 4);
    // every slot is found at its own square and nowhere else, and all lie inside the 176 x 96 picture
    for s in 0..SLOTS {
        let (x, y) = slot_origin(&g, s);
        assert!(x >= px && x + 16 <= px + PIC_W && y >= py && y + 16 <= py + PIC_H, "slot {s}");
        for (dx, dy) in [(0, 0), (15, 15), (-1, -1), (16, 16)] {
            assert_eq!(slot_at(&g, x + dx, y + dy), Some(s));
        }
    }
    assert_eq!(slot_at(&g, 0, 0), None);
}

#[test]
fn the_scripted_rule_words() {
    assert_eq!(parse_rule("tool:pickaxe"), Some(Rule::tool(ToolType::Pickaxe)));
    assert_eq!(parse_rule("tool:fishing_rod"), Some(Rule::tool(ToolType::FishingRod)));
    assert_eq!(parse_rule("item:50:0"), Some(Rule::Item { id: 50, meta: 0 }));
    assert_eq!(parse_rule("item:351:15"), Some(Rule::Item { id: 351, meta: 15 }));
    assert_eq!(parse_rule("type:35"), Some(Rule::ItemType { id: 35 }));
    assert_eq!(parse_rule("category:food"), Rule::group("food"));
    assert!(matches!(parse_rule("category:building: stone/cobblestone"), Some(Rule::Category { subgroup: Some(_), .. })));
    assert_eq!(parse_rule("food"), Some(Rule::Food));
    assert_eq!(parse_rule("block"), Some(Rule::BuildingBlock));
    assert_eq!(parse_rule("tool:spoon"), None);
    assert_eq!(parse_rule("category:nothing"), None);
}

/// The button at a point (the rects in order, as a click finds them).
fn button_at(g: &Geo, x: i32, y: i32) -> Option<i32> {
    rects(g).into_iter().find(|(_, r)| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h).map(|(id, _)| id)
}

fn centre(g: &Geo, id: i32) -> (i32, i32) {
    let r = rects(g).into_iter().find(|(i, _)| *i == id).unwrap().1;
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// A click on the slot at the middle of its square: what the screen does for a left click.
fn click_slot(g: &Geo, ed: &mut Editor, slot: &str) {
    let s = parse_slot_name(slot).unwrap();
    let (x, y) = slot_origin(g, s);
    ed.select(slot_at(g, x + 8, y + 8).unwrap());
}

fn click_button(g: &Geo, ed: &mut Editor, id: i32) -> Route {
    let (x, y) = centre(g, id);
    assert_eq!(button_at(g, x, y), Some(id));
    route(ed, id)
}

#[test]
fn clicking_through_the_editor_sets_rules_saves_and_loads_them_back() {
    for (w, h) in [(320, 240), (427, 240)] {
        let g = geo(w, h);
        let dir = std::env::temp_dir().join(format!("mc-sort-editor-{}-{w}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = crate::inv_sort::store::path(&dir);
        let mut ed = Editor::open(SortingFile::default(), "Steve", Some("world-test"));

        // a slot, then Tool... (the list sets the rule), then Pick and Prefer
        click_slot(&g, &mut ed, "h1");
        assert_eq!(click_button(&g, &mut ed, TOOL), Route::Tool);
        assert!(ed.set_rule(Rule::tool(ToolType::Pickaxe)));
        click_button(&g, &mut ed, PREFER);
        click_button(&g, &mut ed, PREFER);
        assert_eq!(ed.tool(), Some((ToolType::Pickaxe, mc_core::inv_sort::Pick::Best, Prefer::Fortune)));
        // a fallback: the row after the last, then Item... (a click on an item sets the rule)
        click_button(&g, &mut ed, ROW + 1);
        assert_eq!(click_button(&g, &mut ed, ITEM), Route::Item);
        assert!(ed.set_rule(Rule::Item { id: 50, meta: 0 }));
        assert_eq!(ed.rules().len(), 2);
        // Keep Empty on another slot, Kept on a third, Locked on a fourth
        click_slot(&g, &mut ed, "m27");
        click_button(&g, &mut ed, EMPTY);
        click_slot(&g, &mut ed, "h9");
        assert_eq!(click_button(&g, &mut ed, CATEGORY), Route::Category);
        assert!(ed.set_rule(Rule::group("food").unwrap()));
        click_button(&g, &mut ed, KEPT);
        click_slot(&g, &mut ed, "m1");
        click_button(&g, &mut ed, LOCKED);
        // a rule row's x removes the rule, Q does the same for the selected row
        click_slot(&g, &mut ed, "h2");
        ed.set_rule(Rule::Food);
        click_button(&g, &mut ed, REMOVE);
        assert!(ed.spec_of(1).is_unruled());
        // the layout is used here, then Done
        click_button(&g, &mut ed, USED);
        assert_eq!(click_button(&g, &mut ed, DONE), Route::Done);
        let entry = ed.commit();
        crate::inv_sort::store::save_player(&path, &entry).unwrap();

        // reloaded: the same layout is the one this world uses, with everything on it
        let loaded = crate::inv_sort::store::load(&path);
        assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
        let back = Editor::open(loaded.file, "Steve", Some("world-test"));
        assert_eq!(back.layout, ed.layout);
        let l = &back.layout;
        assert_eq!(l.slots[0].rules(), &[Rule::tool_preferring(ToolType::Pickaxe, Prefer::Fortune), Rule::Item { id: 50, meta: 0 }]);
        assert_eq!(l.slots[parse_slot_name("m27").unwrap()].state, SlotState::KeepEmpty);
        assert!(l.slots[8].kept && l.slots[8].rules() == [Rule::group("food").unwrap()]);
        assert_eq!(l.slots[parse_slot_name("m1").unwrap()].state, SlotState::Locked);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_reset_and_preset_routes_change_nothing_until_confirmed() {
    let g = geo(427, 240);
    let mut ed = Editor::fresh("Steve");
    ed.load_preset("Miner");
    let before = ed.layout.clone();
    assert_eq!(click_button(&g, &mut ed, RESET), Route::Reset);
    assert_eq!(click_button(&g, &mut ed, PRESETS), Route::Presets);
    assert_eq!(ed.layout, before);
    // Yes to the preset question loads it
    assert!(ed.load_preset("Farmer"));
    assert_eq!(ed.layout, preset("Farmer").unwrap());
}

#[test]
fn a_scene_applies_a_preset_the_kept_slots_and_the_selection() {
    let spec = SceneSpec { preset: "Miner".into(), selected: parse_slot_name("h2"), row: 0, kept: vec![8, 9] };
    let s = InvSortScreen::scene(&spec);
    let m = s.model();
    let m = m.borrow();
    assert_eq!(m.selected, 1);
    assert_eq!(m.layout.slots[0].rules(), preset("Miner").unwrap().slots[0].rules());
    assert!(m.is_kept(8) && m.is_kept(9) && !m.is_kept(0));
    assert!(s.detached, "a scene never touches the file");
}

#[test]
fn the_named_screens_exist() {
    for n in ["sorteditor:miner:h2:h1+h9", "sorteditor", "sortitems:pick", "sortcategories:wood", "sorttools", "sortpresets", "sortlayouts"] {
        assert!(named(n).is_some(), "{n}");
    }
    assert!(named("sorting").is_none(), "the page of the settings is not one of ours");
    assert!(crate::settings_screens::SettingsScreen::named("sorting").is_some());
    assert!(crate::settings_screens::SettingsScreen::named("sorteditor:builder:h4").is_some());
}

#[test]
fn the_settings_page_lists_the_editor_row_and_defaults_leave_it_alone() {
    let env = crate::settings_screens::env();
    let items = model::page_items(PageId::InventorySorting, env);
    let has = items.iter().any(|i| matches!(i, model::Item::Setting(s) if s.key == "inv_sort_editor" && matches!(s.control, mc_settings::Control::Editor("inv_sort"))));
    assert!(has, "the Sorting page has the Edit Layouts row");
    assert!(model::reset_edits(PageId::InventorySorting, env).iter().all(|(s, _)| s.key != "inv_sort_editor"));
    let s = mc_settings::setting("inv_sort_editor").unwrap();
    assert_eq!(model::text(s, env, &crate::settings_screens::snapshot()), "Edit Layouts...");
    // the editor opens the editor, an unknown one is a bug
    assert_eq!(crate::settings_screens::editor("inv_sort").type_name(), "InvSortScreen");
}

#[test]
fn the_hints_are_one_sentence_and_the_buttons_have_them() {
    for (id, _) in rects(&geo(427, 240)) {
        let h = hint(id).unwrap_or_else(|| panic!("button {id} has no hint"));
        assert!(h.ends_with('.') && h.len() <= 70 && !h.trim_end_matches('.').contains(". "), "{id}: {h:?}");
    }
}
