//! Structure of the table: unique keys, page sizes, labels that fit a button, valid defaults. The link to the code's own key lists is tested where
//! those lists live (`crates/client` for `gfx_options::file_order()`, `ext_options::KEYS` and the defaults, `crates/server-manager` for the
//! `server.properties` extension keys), so a new option cannot be forgotten.

use super::*;
use std::collections::HashSet;

/// The advance width in GUI pixels of the characters 32 to 126 in 1.6.4's `textures/font/ascii.png` (including the pixel after the glyph; a
/// space is 4), measured from the jar's sheet with `TextRenderer.init()`'s rule (the rightmost non-empty column + 1, plus the spacing). The
/// client's own `font.rs` needs a GL context for its texture, so this crate's test carries the table (it has no dependency to reach it by).
const ASCII_WIDTHS: [i32; 95] = [
    4, 2, 5, 6, 6, 6, 6, 3, 5, 5, 5, 6, 2, 6, 2, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 2, 2, 5, 6, 5, 6, 7, 6, 6, 6, 6, 6, 6, 6, 6, 4, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6,
    6, 6, 6, 6, 6, 6, 6, 4, 6, 4, 6, 6, 3, 6, 6, 6, 6, 6, 5, 6, 6, 2, 6, 5, 3, 6, 6, 6, 6, 6, 6, 6, 4, 6, 6, 6, 6, 6, 6, 5, 2, 5, 7,
];

fn width(text: &str) -> i32 {
    text.chars()
        .map(|c| {
            let code = c as usize;
            assert!((32..=126).contains(&code), "{text:?} has a character outside the ASCII sheet: {c:?}");
            ASCII_WIDTHS[code - 32]
        })
        .sum()
}

#[test]
fn width_table_is_the_vanilla_one() {
    // (spot checks of well-known 1.6.4 widths: i 2, l 3, t 4, f and k 5, a 6, space 4)
    assert_eq!([width("i"), width("l"), width("t"), width("f"), width("k"), width("a"), width(" ")], [2, 3, 4, 5, 5, 6, 4]);
    assert_eq!(width("Done"), 6 + 6 + 6 + 6);
}

#[test]
fn keys_are_unique() {
    let mut seen = HashSet::new();
    for s in SETTINGS {
        assert!(seen.insert(s.key), "key {} twice", s.key);
    }
    let mut ids = HashSet::new();
    for p in PAGES {
        assert!(ids.insert(p.id), "page {:?} twice", p.id);
    }
    assert!(SETTINGS.len() > 85, "the table lost rows: {}", SETTINGS.len());
}

#[test]
fn every_page_exists_and_the_tree_is_reachable_from_the_hub() {
    for s in SETTINGS {
        assert!(PAGES.iter().any(|p| p.id == s.page), "{} is on a page that is not in PAGES", s.key);
    }
    for p in PAGES {
        // the parent chain ends at a hub page (no cycle, no missing parent)
        let mut at = p;
        for _ in 0..PAGES.len() {
            match at.parent {
                None => break,
                Some(parent) => at = page(parent),
            }
        }
        assert!(at.parent.is_none(), "{:?} is not reachable from the hub", p.id);
        assert!(top_pages().any(|t| t.id == at.id));
        // every page has something on it
        assert!(launcher_page_settings(p.id).next().is_some() || children(p.id).next().is_some(), "{:?} is empty", p.id);
        // a dedicated-only page holds exactly the dedicated server's keys, and no other page holds one
        for s in SETTINGS.iter().filter(|s| s.page == p.id) {
            assert_eq!(p.dedicated_only, s.side == Side::Dedicated, "{} on {:?}", s.key, p.id);
        }
    }
}

#[test]
fn a_tree_page_has_at_most_twelve_controls_and_navs() {
    // (the launcher's and the Server Manager's pages; the game's big pages of SET-UI scroll and have no limit)
    for p in PAGES {
        // (the parts of the villager overhaul fold out under their switch: they are no controls of the page)
        let n = launcher_page_settings(p.id).filter(|s| !s.is_sub_option()).count() + children(p.id).count();
        assert!(n <= MAX_CONTROLS, "{:?} has {n} controls and navs (at most {MAX_CONTROLS})", p.id);
    }
}

#[test]
fn labels_are_unique_on_a_page_and_not_empty() {
    for p in PAGES {
        let mut seen = HashSet::new();
        for s in launcher_page_settings(p.id) {
            assert!(!s.label.is_empty(), "{}", s.key);
            assert!(seen.insert(s.label), "label {:?} twice on {:?}", s.label, p.id);
        }
        for c in children(p.id) {
            assert!(seen.insert(c.nav), "nav {:?} clashes on {:?}", c.nav, p.id);
        }
    }
    // the partner key of a two-renderer row says the same as its button
    for s in SETTINGS {
        if let Shown::With(other) = s.shown {
            let o = setting(other).unwrap_or_else(|| panic!("{} is shown with {other}, which is not a key", s.key));
            assert_eq!((o.page, o.label, o.apply), (s.page, s.label, s.apply), "{} and {other} share a button", s.key);
            assert!(o.shown == Shown::Everywhere && o.renderer != s.renderer);
        }
    }
}

#[test]
fn labels_fit_a_button_with_every_value() {
    for s in SETTINGS.iter().filter(|s| s.has_launcher_button()) {
        let texts = s.value_texts();
        if texts.is_empty() {
            assert!(width(s.label) <= BUTTON_TEXT_WIDTH, "{} ({})", s.label, s.key);
        }
        for v in texts {
            let t = format!("{}: {v}", s.label);
            assert!(width(&t) <= BUTTON_TEXT_WIDTH, "{t:?} is {} px (key {}), the button has {BUTTON_TEXT_WIDTH}", width(&t), s.key);
        }
    }
    for p in PAGES {
        assert!(width(p.nav) <= BUTTON_TEXT_WIDTH, "{:?}", p.nav);
        assert!(p.nav.starts_with(p.title) && p.nav.ends_with("..."), "{:?} for {:?}", p.nav, p.title);
    }
}

#[test]
fn defaults_are_valid_values() {
    for s in SETTINGS {
        match s.default {
            DefaultValue::Absent => {
                // (a button that opens a screen has no value at all)
                if matches!(s.control, Control::Editor(_)) {
                    continue;
                }
                let Control::Slider { low: Some(End::GameSetting), .. } = s.control else { panic!("{} is absent by default but has no Game Setting notch", s.key) };
            }
            _ => {
                for v in s.default_values() {
                    assert!(s.accepts(v), "default {v:?} of {} is not a value of its control", s.key);
                }
            }
        }
        if let Control::Slider { min, max, step, file_div, .. } = s.control {
            assert!(min < max && step > 0 && file_div > 0 && (max - min) % step == 0, "{}", s.key);
        }
        if let Control::Choice(list) = s.control {
            let values: HashSet<_> = list.iter().map(|(v, _)| *v).collect();
            let labels: HashSet<_> = list.iter().map(|(_, l)| *l).collect();
            assert!(values.len() == list.len() && labels.len() == list.len() && list.len() >= 2, "{}", s.key);
        }
    }
    // a value outside the control is refused
    assert!(!setting("sky").unwrap().accepts("maybe") && !setting("sound_master").unwrap().accepts("101"));
    assert!(setting("fps_limit").unwrap().accepts("unlimited") && setting("fps_limit").unwrap().accepts("130") && !setting("fps_limit").unwrap().accepts("135"));
    assert!(setting("fog_scale").unwrap().accepts("0.85") && !setting("fog_scale").unwrap().accepts("4.5"));
    assert!(setting("background_fps").unwrap().accepts("0") && setting("share_skins").unwrap().accepts("on") && !setting("share_skins").unwrap().accepts("true"));
}

#[test]
fn a_renderer_dependent_default_differs_between_the_renderers() {
    for s in SETTINGS {
        if let DefaultValue::ByRenderer { gl, vk } = s.default {
            assert_ne!(gl, vk, "{}", s.key);
        }
        if let DefaultValue::ByBuild { perf_layer, faithful } = s.default {
            assert_ne!(perf_layer, faithful, "{}", s.key);
        }
    }
    assert_eq!(setting("rod_fix").unwrap().default_value(false, true), Some("off"));
    assert_eq!(setting("rod_fix").unwrap().default_value(true, true), Some("on"));
    assert_eq!(setting("fps_limit").unwrap().default_value(true, true), None);
}

#[test]
fn hints_are_one_short_sentence() {
    for s in SETTINGS {
        let h = s.hint;
        assert!(!h.is_empty(), "{} has no hint", s.key);
        assert!(h.ends_with('.') && !h.trim_end_matches('.').contains(". ") && !h.contains('\n'), "{}: {h:?} is not one sentence", s.key);
        assert!(h.len() <= 125, "{}: the hint is {} characters, keep it short", s.key, h.len());
    }
}

#[test]
fn environment_aliases_are_well_formed() {
    let mut seen = HashSet::new();
    for s in SETTINGS {
        for e in s.env_aliases {
            assert!(e.starts_with("MC_") && e.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'), "{e}");
            assert!(seen.insert(*e), "{e} names two keys");
            // the generic scheme is MC_GFX_<KEY>
            if let Some(k) = e.strip_prefix("MC_GFX_") {
                assert_eq!(k.to_ascii_lowercase(), s.key, "{e} on {}", s.key);
            }
        }
        // a dedicated server key is edited in server.properties: no variable
        if s.side == Side::Dedicated {
            assert!(s.env_aliases.is_empty(), "{}", s.key);
        }
    }
}

#[test]
fn dependencies_and_server_keys_are_consistent() {
    for s in SETTINGS {
        if let Some(need) = s.needs {
            let n = setting(need).unwrap_or_else(|| panic!("{} needs {need}, which is not a key", s.key));
            // (on the same page, or on a page above it: the Backports switches need the master switch of the Backports page)
            let mut above = Some(s.page);
            while above.is_some_and(|a| a != n.page) {
                above = page(above.unwrap()).parent;
            }
            assert!(matches!(n.control, Control::Toggle) && above.is_some(), "{} needs {need}", s.key);
        }
    }
    let servers = server_keys();
    let unique: HashSet<_> = servers.iter().collect();
    assert_eq!(unique.len(), servers.len(), "{servers:?}");
    for k in &servers {
        // a server key is not also a client key
        assert!(setting(k).is_none_or(|s| s.side == Side::Dedicated), "{k}");
    }
    for (key, launcher, why) in LAUNCHER_DIFFERENCES {
        let s = setting(key).unwrap_or_else(|| panic!("{key}"));
        // (occlusion_culling: the launcher's `on` is the game's default in a build with the performance layer, so it differs only in the faithful core)
        let differs = matches!(s.default, DefaultValue::ByBuild { .. }) || !s.default_values().contains(launcher);
        assert!(!why.is_empty() && differs, "{key}: the launcher's default is the game's");
    }
}

/// The dedicated server's own defaults (SERVER_DIFFERENCES): a row of the server side, its value a valid one, and the registry keeps the core default.
#[test]
fn the_server_defaults_are_server_rows_and_the_registry_keeps_the_core_default() {
    for (key, server, why) in SERVER_DIFFERENCES {
        let s = setting(key).unwrap_or_else(|| panic!("{key}"));
        assert!(s.side != Side::Client, "{key} is a server default but a client row");
        assert!(s.accepts(server), "{key}: {server} is not a value of the row");
        assert!(!why.is_empty() && !s.default_values().contains(server), "{key}: the server's default is the registry's, or it says nothing why");
    }
    // (the game, the launcher and a dedicated server all default to on; the core's Net default stays off for the parity tests)
    assert_eq!(setting("stats_survival_only").unwrap().default_value(false, true), Some("on"));
    assert_eq!(setting("fix_traveller_position").unwrap().default_value(false, true), Some("on"));
    assert_eq!(setting("spectator_mode").unwrap().default_value(false, true), Some("on"));
}

/// BEDROCK-TNT's switch: an in-game button on Gameplay > World Rules (Gameplay itself is full at 12 controls and navs), on by default, and the
/// server's default is the same (the registry's, so no SERVER_DIFFERENCES row); the core default is in `World` (None), not here.
#[test]
fn the_bedrock_switch_is_a_button_on_the_world_rules_page_under_gameplay() {
    let s = setting("breakable_bedrock").unwrap();
    assert!(s.has_button() && s.has_launcher_button(), "breakable_bedrock has no button");
    assert_eq!(s.default_value(false, true), Some("on"));
    assert_eq!(s.page, PageId::WorldRules);
    assert_eq!(page(PageId::WorldRules).parent, Some(PageId::Gameplay));
    assert!(children(PageId::Gameplay).any(|c| c.id == PageId::WorldRules));
    assert!(!SERVER_DIFFERENCES.iter().any(|d| d.0 == "breakable_bedrock"), "the registry's default is the server's");
    // the rows of the two pages: the sub-page holds the world rules, Gameplay keeps the rest with its sub-page button under the cap
    assert_eq!(page_settings(PageId::WorldRules).map(|s| s.key).collect::<Vec<_>>(), ["breakable_bedrock", "fix_traveller_position", "dry_nether_end", "announce_sleep", "spectator_mode", "server_hardening", "modern_commands", "modern_trapdoors", "world_newer_warning", "ca_enabled"]);
    assert_eq!(page_settings(PageId::Structures).map(|s| s.key).collect::<Vec<_>>(), ["world_gen", "content_packs"]);
    assert_eq!(page(PageId::Structures).parent, Some(PageId::WorldRules));
    let gameplay = page_settings(PageId::Gameplay).count() + children(PageId::Gameplay).count();
    assert_eq!(gameplay, 11, "Gameplay has {gameplay} controls and navs (the update row, the World Rules button and the Voice Chat screen's button among them)");
    assert!(page_settings(PageId::WorldRules).count() + children(PageId::WorldRules).count() <= MAX_CONTROLS);
}

#[test]
fn the_flight_letters_are_the_ones_f3_does_not_use() {
    let Control::Choice(list) = setting("flight_key").unwrap().control else { panic!() };
    for (v, _) in list {
        assert!(v.len() == 1 && !"STFAHBPCD".contains(v), "{v}");
    }
}

/// The Backports switches (BP-0): launcher only, on by default, every one behind the master switch, on pages the game's hub does not show.
#[test]
fn the_backports_rows_are_launcher_only_on_by_default_and_need_the_master_switch() {
    let backport_pages = [PageId::Backports, PageId::BackportFixes, PageId::BackportBuilding, PageId::BackportGameplay, PageId::NewBlocks];
    // (a launcher-only extension that is no Backports switch, `dry_nether_end`, lives on its own page and is not one of these rows)
    let rows: Vec<&Setting> = SETTINGS.iter().filter(|s| s.shown == Shown::Launcher && (s.key == "backports" || s.key.starts_with("bp_"))).collect();
    assert!(rows.len() >= 30, "{} launcher rows", rows.len());
    for s in &rows {
        assert!(backport_pages.contains(&s.page), "{} is launcher-only but not on a Backports page", s.key);
        assert!(!s.has_button() && s.has_launcher_button(), "{}", s.key);
        assert!(matches!(s.control, Control::Toggle) && s.default == DefaultValue::Fixed("on"), "{} is a switch that is on by default", s.key);
        assert!(s.key == "backports" || s.key.starts_with("bp_"), "{}", s.key);
        assert_eq!(s.needs, (s.key != "backports").then_some("backports"), "{}", s.key);
        assert!(s.env_aliases.is_empty(), "{}", s.key);
    }
    // every row of a Backports page is such a row, and no other page holds one
    for s in SETTINGS.iter().filter(|s| backport_pages.contains(&s.page)) {
        assert_eq!(s.shown, Shown::Launcher, "{}", s.key);
    }
    // the game's lists skip them: no button on any page, the launcher's lists have them all
    for p in PAGES {
        assert!(page_settings(p.id).all(|s| s.shown == Shown::Everywhere));
        assert!(backport_pages.contains(&p.id) || launcher_page_settings(p.id).all(|s| s.shown == Shown::Everywhere || s.key == "dry_nether_end"));
    }
    for id in backport_pages {
        assert_eq!(page_settings(id).count(), 0, "{id:?} has a button in the game");
        assert!(launcher_page_settings(id).count() > 0 || children(id).count() > 0, "{id:?}");
    }
    assert_eq!(rows.iter().filter(|s| launcher_page_settings(s.page).any(|t| t.key == s.key)).count(), rows.len());
    // the master switch is on the Backports page and its four sub-pages hang off it
    assert_eq!(setting("backports").unwrap().page, PageId::Backports);
    assert_eq!(children(PageId::Backports).map(|c| c.title).collect::<Vec<_>>(), ["Backport Fixes", "Backport Building", "Backport Gameplay", "New Blocks"]);
    assert!(top_pages().any(|p| p.id == PageId::Backports));
    // a launcher row of the game's (Everywhere) kind keeps its button
    assert!(setting("sky").unwrap().has_button() && setting("sky").unwrap().has_launcher_button());
    // the server keys of the Backports rows are `bp-<name>`, and the master is `bp-master` (a server key never equals a client key)
    for s in &rows {
        match s.side {
            Side::Integrated { server_key } if s.key == "backports" => assert_eq!(server_key, "bp-master"),
            Side::Integrated { server_key } => assert_eq!(server_key, s.key.replace('_', "-"), "{}", s.key),
            Side::Client => assert!(["bp_witch_sounds", "bp_modern_f3", "bp_beacon_tint", "bp_beacon_tall_beam", "bp_jukebox_multi"].contains(&s.key), "{} is client-only", s.key),
            Side::Dedicated => panic!("{}", s.key),
        }
    }
}

// ---- SET-UI: the game's big pages ------------------------------------------------------------------------------------------------------

/// Every row has a big page and a category of that page; the dedicated server's keys are on the page no game screen shows, and only those.
#[test]
fn every_row_has_a_ui_page_and_a_category_of_that_page() {
    for s in SETTINGS {
        assert!(!s.category.is_empty(), "{} has no category", s.key);
        assert!(s.ui.categories().contains(&s.category), "{}: {:?} is not a category of {:?}", s.key, s.category, s.ui);
        assert_eq!(s.ui == UiPage::Server, s.side == Side::Dedicated, "{} is on {:?}", s.key, s.ui);
    }
    assert!(UI_PAGES.iter().all(|p| p.in_game()) && !UiPage::Server.in_game());
    // no header without a row, no category twice
    for page in SEARCH_PAGES.iter().copied().chain([UiPage::Sounds, UiPage::Server]) {
        let cats = page.categories();
        let unique: HashSet<_> = cats.iter().collect();
        assert_eq!(unique.len(), cats.len(), "{page:?} lists a category twice");
        for c in cats {
            assert!(SETTINGS.iter().any(|s| s.ui == page && s.category == *c), "{page:?} / {c} has no row");
        }
    }
}

/// Music & Sounds is its own window (SET-UI follow-up): `ui_page_settings(UiPage::Sounds)` lists exactly the rows of the `Sounds` page, in
/// their order, and no big page of the game lists one of them.
#[test]
fn music_and_sounds_is_its_own_window_with_only_its_page_rows() {
    let window: Vec<&str> = ui_page_settings(UiPage::Sounds).iter().map(|s| s.key).collect();
    // (the Villager Sounds page's rows (VOX-SND) are listed on the window after the others: its second category)
    let sounds: Vec<&str> =
        [PageId::Sounds, PageId::VillagerSounds].into_iter().flat_map(|p| SETTINGS.iter().filter(move |s| s.page == p && s.has_ui_row())).map(|s| s.key).collect();
    assert!(!sounds.is_empty());
    assert_eq!(window, sounds);
    for page in SEARCH_PAGES {
        assert!(ui_page_settings(page).iter().all(|s| !window.contains(&s.key)), "{page:?} lists a sound row");
    }
}

/// Cost tags are on graphics and performance rows only; every graphics row has one.
#[test]
fn cost_tags_are_on_graphics_and_performance_rows_only() {
    for s in SETTINGS {
        if s.cost.is_some() {
            assert!(s.ui.has_costs(), "{} has a cost tag on {:?}", s.key, s.ui);
        }
        if s.ui == UiPage::Graphics {
            assert!(s.cost.is_some(), "{} is a graphics row without a cost tag", s.key);
        }
    }
    let tagged = SETTINGS.iter().filter(|s| matches!(s.ui, UiPage::Performance | UiPage::PerfAdvanced) && s.cost.is_some()).count();
    assert!(tagged >= 30, "only {tagged} performance rows are tagged");
    assert!(SETTINGS.iter().any(|s| s.cost == Some(Cost::HighCost)) && SETTINGS.iter().any(|s| s.cost == Some(Cost::SavesTime)));
    assert_eq!([Cost::NoCost.label(), Cost::LowCost.label(), Cost::MediumCost.label(), Cost::HighCost.label(), Cost::SavesTime.label()], ["No cost", "Low cost", "Medium cost", "High cost", "Saves time"]);
}

/// The big pages hold every game row exactly once, in the order of their categories, and are not limited to a grid of twelve.
#[test]
fn the_ui_pages_list_every_game_row_once_in_category_order() {
    let mut seen = HashSet::new();
    for page in SEARCH_PAGES.into_iter().chain([UiPage::Sounds]) {
        let rows = ui_page_settings(page);
        assert!(!rows.is_empty(), "{page:?} is empty");
        let cats = page.categories();
        let mut last = 0;
        for s in &rows {
            assert!(seen.insert(s.key), "{} is on two pages", s.key);
            let at = cats.iter().position(|c| *c == s.category).unwrap();
            assert!(at >= last, "{}: {} comes after a later category", s.key, s.category);
            last = at;
        }
        // (a label means one row on a page, so a search result is told apart)
        let mut labels = HashSet::new();
        for s in &rows {
            assert!(labels.insert(s.label), "label {:?} twice on {page:?}", s.label);
        }
    }
    let all: Vec<_> = SETTINGS.iter().filter(|s| s.has_ui_row()).map(|s| s.key).collect();
    assert_eq!(seen.len(), all.len(), "a game row is on no page");
    assert!(all.iter().all(|k| seen.contains(k)));
    // the limit of twelve is gone on these pages
    assert!(ui_page_settings(UiPage::Graphics).len() > MAX_CONTROLS && ui_page_settings(UiPage::Performance).len() > MAX_CONTROLS);
    // the Backports switches and the master are rows of the game now; the partner key of a pair and the file-only keys are not
    assert!(ui_page_settings(UiPage::Backports).iter().any(|s| s.key == "backports"));
    assert!(!seen.contains("render_distance_gl") && seen.contains("update_auto") && seen.contains("client_relight"));
    assert_eq!(ui_page_settings(UiPage::Backports).len(), SETTINGS.iter().filter(|s| s.shown == Shown::Launcher && s.key != "dry_nether_end").count());
}

/// A row that needs a toggle is on the same big page as the toggle (so the greyed row sits near its switch), the Backports excepted by their master.
#[test]
fn a_needed_toggle_is_on_the_same_ui_page() {
    for s in SETTINGS {
        if let Some(need) = s.needs {
            let n = setting(need).unwrap();
            assert_eq!(n.ui, s.ui, "{} needs {need}", s.key);
        }
    }
}

// ---- PERF-ADVANCED (user 2026-11-09): the same-picture options are behind Performance > Advanced ----------------------------------------------------

/// The keys that leave the picture as it is: they are on the Advanced page of the game, none on the Performance page.
const SAME_PICTURE: &[&str] = &[
    "net_decode_thread", "toroidal_window", "chunk_prep_thread", "local_chunks_raw", "mesh_inline_cap", "chunk_apply_cap", "hud_cache", "gl_no_error_context",
    "lazy_animation", "draw_lists", "entity_parallel", "frame_limiter", "limiter_point", "occlusion_culling", "particle_culling", "region_cull", "cull_faces",
    "entity_graph_cull", "section_graph", "section_graph_gl", "gpu_culling", "vk_gpu_occlusion", "be_cheap_culling", "vk_gpu_translucent",
    "vk_opaque_front_to_back", "vk_solid_split", "vk_vertex_palette", "entity_indirect", "emu_thread", "vk_native_model_walk", "vk_gpu_pose", "vk_dry_entities_sink",
    "vk_cached_clouds", "vk_sky_after_opaque", "vk_early_alpha", "vk_pipeline_cache", "terrain_path", "particle_path", "entity_path", "gui_path", "sky_path", "item_path",
];

/// What stays on the Performance page: the rows that trade quality or looks for speed (and the renderer and the diagnostics).
const TRADE_OFFS: &[&str] = &[
    "renderer", "perf_layer", "vk_tier", "chunk_audit", "fill_order", "chunk_send_rate", "far_chunks", "lod_cache_mb", "fps_limit", "background_fps", "uncapped_fps",
    "cull_leaves", "fog_cull", "non_native_rendering", "render_scale", "upscaler", "upscale_sharpness", "taau_sharpness", "far_block_particles", "potion_particles",
    "rain_radius", "flight_recorder", "flight_seconds", "flight_key",
];

#[test]
fn the_same_picture_rows_are_on_the_advanced_page_and_the_trade_offs_on_the_performance_page() {
    for key in SAME_PICTURE {
        let s = setting(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(s.ui, UiPage::PerfAdvanced, "{key} is a same-picture row");
        assert!(s.cost.is_some() || key.ends_with("_path") || key.starts_with("limiter_") || key.starts_with("frame_limiter"), "{key}: a tag says what it saves (the render paths and the limiter rows carry none)");
    }
    for key in TRADE_OFFS {
        assert_eq!(setting(key).unwrap().ui, UiPage::Performance, "{key} trades quality for speed");
    }
    // every row of the Advanced page is in the list above (a new row has to be sorted on purpose), and every particle amount stays on the main page
    for s in ui_page_settings(UiPage::PerfAdvanced) {
        assert!(SAME_PICTURE.contains(&s.key), "{} is on the Advanced page but not in the list", s.key);
    }
    assert!(ui_page_settings(UiPage::Performance).iter().all(|s| !SAME_PICTURE.contains(&s.key)));
    assert!(SETTINGS.iter().filter(|s| s.key.starts_with("particle_amount_")).all(|s| s.ui == UiPage::Performance));
    // (Parallel Entities stays off: it was measured slower; nothing else changed its default here)
    assert_eq!(setting("entity_parallel").unwrap().default_value(true, true), Some("off"));
}

/// The Advanced branch of the launcher's tree: Performance > Advanced Performance > Optimisations, Culling and Vulkan Optimisations, each page within the
/// limit, every same-picture row on a page that can be reached from the hub.
#[test]
fn the_advanced_branch_of_the_tree_holds_every_same_picture_row_within_the_limit() {
    assert_eq!(page(PageId::PerfAdvanced).parent, Some(PageId::Performance));
    for id in [PageId::Optimisations, PageId::PerfCulling, PageId::VulkanOptimisations] {
        assert_eq!(page(id).parent, Some(PageId::PerfAdvanced), "{id:?}");
    }
    for id in [PageId::Performance, PageId::PerfAdvanced, PageId::Optimisations, PageId::PerfCulling, PageId::VulkanOptimisations, PageId::Vulkan, PageId::FrameRate] {
        let n = launcher_page_settings(id).count() + children(id).count();
        assert!(n <= MAX_CONTROLS, "{id:?} has {n}");
    }
    // the same-picture rows of the tree are under Advanced Performance (the render paths keep the hub's page Advanced, which is the game's Advanced page too)
    let under_advanced = |mut id: PageId| loop {
        if id == PageId::PerfAdvanced {
            return true;
        }
        match page(id).parent {
            Some(p) => id = p,
            None => return false,
        }
    };
    for key in SAME_PICTURE {
        let s = setting(key).unwrap();
        assert!(under_advanced(s.page) || s.page == PageId::Advanced, "{key} is on {:?}", s.page);
    }
    // and the rows of the main pages are not
    for key in TRADE_OFFS.iter().filter(|k| !k.starts_with("flight")) {
        assert!(!under_advanced(setting(key).unwrap().page), "{key}");
    }
}

/// The search finds a row of the Advanced page, listed after the Performance page, and the Advanced page has no tab of its own (the Performance one).
#[test]
fn the_advanced_page_is_searched_and_has_no_tab_of_its_own() {
    assert!(!UI_PAGES.contains(&UiPage::PerfAdvanced));
    assert_eq!(UiPage::PerfAdvanced.tab(), UiPage::Performance);
    assert_eq!(UiPage::Performance.tab(), UiPage::Performance);
    assert!(UiPage::PerfAdvanced.in_game() && UiPage::PerfAdvanced.has_costs());
    let at = |p: UiPage| SEARCH_PAGES.iter().position(|q| *q == p).unwrap();
    assert_eq!(at(UiPage::PerfAdvanced), at(UiPage::Performance) + 1);
    assert_eq!(SEARCH_PAGES.len(), UI_PAGES.len() + 1);
    assert!(UI_PAGES.iter().all(|p| SEARCH_PAGES.contains(p)));
}

/// A settings file written before the change keeps its values: the keys and their words are the same, and a value that is not the default is
/// still written.
#[test]
fn a_file_written_before_the_advanced_page_keeps_its_values() {
    let old = "# Rust client extensions (format 2)\n# [Optimisations]\nocclusion_culling=off\nhud_cache=off\n# [Frame Rate]\nentity_parallel=on\nframe_limiter=vanilla\n# [Vulkan]\nvk_solid_split=on\nbe_cheap_culling=off\n# [Performance]\nrenderer=vulkan\n";
    let map = file::parse_file(old, &mut Vec::new());
    assert_eq!(map.len(), 7);
    let text = file::text_of(&map, true, &|s, v, vk| file::is_default(s, v, vk, true));
    let back = file::parse_file(&text, &mut Vec::new());
    for key in ["occlusion_culling", "hud_cache", "entity_parallel", "frame_limiter", "vk_solid_split", "be_cheap_culling"] {
        assert_eq!(back.get(key), map.get(key), "{key}");
    }
    // (renderer=vulkan is the default now, so it is no longer listed; it reads the same)
    assert!(!back.contains_key("renderer") && file::renderers(&back, true) == (true, true));
}

/// The removed Table Culling key (`vk_table_cull`) is no longer a setting: a file that still names it loads without a warning, the other keys
/// read as before; saving drops the key (`REMOVED_KEYS`).
#[test]
fn a_file_with_the_removed_table_culling_key_still_loads() {
    let old = "# Rust client extensions (format 2)\n# [Vulkan]\nvk_table_cull=on\nbe_cheap_culling=off\n";
    let mut warnings = Vec::new();
    let map = file::parse_file(old, &mut warnings);
    assert!(warnings.is_empty());
    assert_eq!(map.get("be_cheap_culling").map(String::as_str), Some("off"));
    let text = file::text_of(&map, true, &|s, v, vk| file::is_default(s, v, vk, true));
    assert!(text.contains("be_cheap_culling=off") && !text.contains("vk_table_cull"), "a removed key is dropped from the saved file");
}

/// Every removed key (`REMOVED_KEYS`) is no setting, and a file with it loads without a warning, the other keys read as before, and saving drops it.
#[test]
fn every_removed_key_loads_and_is_dropped_when_saved() {
    for (key, why) in file::REMOVED_KEYS {
        assert!(!why.is_empty() && setting(key).is_none(), "{key}: removed, but still a setting or no reason");
        let old = format!("# Rust client extensions (format 2)
{key}=on
be_cheap_culling=off
");
        let mut warnings = Vec::new();
        let map = file::parse_file(&old, &mut warnings);
        assert!(warnings.is_empty(), "{key}: {warnings:?}");
        assert_eq!(map.get("be_cheap_culling").map(String::as_str), Some("off"), "{key}");
        let text = file::text_of(&map, true, &|s, v, vk| file::is_default(s, v, vk, true));
        assert!(!text.contains(key) && text.contains("be_cheap_culling=off"), "{key}: {text}");
    }
}

/// The ruins moved from settings to the world gen config (World Studio, 2026-11-15): the keys are no setting, a file that still has them loads
/// without a warning and the other keys read as before.
#[test]
fn a_file_with_the_removed_ruins_keys_still_loads() {
    assert!(setting("surface_ruins").is_none() && setting("deep_ruins").is_none());
    let old = "# Rust client extensions (format 2)\nsurface_ruins=on\ndeep_ruins=off\nbe_cheap_culling=off\n";
    let mut warnings = Vec::new();
    let map = file::parse_file(old, &mut warnings);
    assert!(warnings.is_empty());
    assert_eq!(map.get("be_cheap_culling").map(String::as_str), Some("off"));
}

/// VULKAN-DEFAULT: the registry's renderer default is Vulkan; a file that never named one has it, an explicit `gl` is written and stays gl across a
/// save and a read, and a build without Vulkan runs gl whatever the file says.
#[test]
fn the_default_renderer_is_vulkan_and_an_explicit_gl_is_written_and_kept() {
    let s = setting("renderer").unwrap();
    assert_eq!(s.default_values(), ["vulkan"]);
    assert!(file::is_default(s, "vulkan", true, true) && !file::is_default(s, "gl", true, true) && !file::is_default(s, "gl", false, false));
    let none = file::parse_file("", &mut Vec::new());
    assert_eq!(file::renderers(&none, true), (true, true));
    assert_eq!(file::renderers(&none, false), (true, false), "a build without Vulkan runs gl");
    let rule = |s: &Setting, v: &str, vk: bool| file::is_default(s, v, vk, true);
    let gl: std::collections::HashMap<String, String> = [("renderer".to_string(), "gl".to_string())].into();
    for vulkan_build in [true, false] {
        let text = file::text_of(&gl, vulkan_build, &rule);
        assert!(text.contains("renderer=gl\n"), "{text}");
        let back = file::parse_file(&text, &mut Vec::new());
        assert_eq!(back, gl);
        assert_eq!(file::renderers(&back, vulkan_build), (false, false));
        // (what follows the renderer follows the explicit gl: rod_fix off is the default there and is not written)
        let mut m = back.clone();
        m.insert("rod_fix".into(), "off".into());
        assert!(!file::text_of(&m, vulkan_build, &rule).contains("rod_fix"));
    }
    // a file that names no renderer: rod_fix on is the Vulkan default, dropped in a Vulkan build, kept where the build runs gl
    let m: std::collections::HashMap<String, String> = [("rod_fix".to_string(), "on".to_string())].into();
    assert!(!file::text_of(&m, true, &rule).contains("rod_fix"));
    assert!(file::text_of(&m, false, &rule).contains("rod_fix=on"));
    // the default is spelled out nowhere else: no ByRenderer / ByBuild row is the renderer
    assert!(matches!(s.default, DefaultValue::Fixed("vulkan")));
}

// ---- VOX one switch (user 2026-11-18): one Villager Overhaul switch, the nine parts are its sub-options ------------------------------------------

/// The Villagers page has ONE top-level switch (plus the editor row that opens the game's Customize window) and ten sub-options that name it as their
/// parent, need it, keep their keys and defaults (all on), and have a server key each; Villager Looks is the client's eleventh part (no `needs`).
#[test]
fn the_villager_overhaul_is_one_switch_with_ten_sub_options() {
    let top: Vec<&str> = SETTINGS.iter().filter(|s| s.page == PageId::Villagers && s.parent.is_none()).map(|s| s.key).collect();
    // (Villager Looks is a client part inside the Customize Villagers window, user 2026-11-22: it is no top-level row any more)
    assert_eq!(top, ["villager_overhaul", "villager_editor"]);
    let subs: Vec<&str> = sub_options("villager_overhaul").map(|s| s.key).filter(|k| *k != "vox_looks").collect();
    assert_eq!(subs, ["vox_levels", "vox_economy", "vox_happiness", "vox_guards", "vox_patrols", "vox_cleric_magic", "vox_cleric_summon", "vox_village_life", "vox_hostile", "vox_village_work"]);
    for k in &subs {
        let s = setting(k).unwrap();
        assert!(s.is_sub_option() && s.needs.is_some() && s.page == PageId::Villagers && s.ui == UiPage::Gameplay);
        assert_eq!(s.default_value(true, true), Some("on"), "{k}");
        assert!(matches!(s.side, Side::Integrated { .. }), "{k}");
    }
    // (the patrols also need the guards)
    assert_eq!(setting("vox_patrols").unwrap().needs, Some("vox_guards"));
    assert!(subs.iter().filter(|k| **k != "vox_patrols").all(|k| setting(k).unwrap().needs == Some("villager_overhaul")));
    // Villager Looks: reachable from Customize Villagers (a part of the overhaul), same key, default on, live, no `needs`, a client row
    let looks = setting("vox_looks").unwrap();
    assert_eq!(looks.parent, Some("villager_overhaul"));
    assert!(looks.is_sub_option() && looks.needs.is_none() && looks.page == PageId::Villagers && looks.ui == UiPage::Gameplay);
    assert_eq!(looks.default_value(true, true), Some("on"));
    assert!(matches!(looks.apply, Apply::Live) && matches!(looks.side, Side::Client));
    assert!(sub_options("villager_overhaul").any(|s| s.key == "vox_looks"));
    // every parent is a toggle, and no sub-option has a sub-option of its own
    for s in SETTINGS.iter().filter(|s| s.parent.is_some()) {
        let p = setting(s.parent.unwrap()).unwrap();
        assert!(matches!(p.control, Control::Toggle) && p.parent.is_none(), "{}", s.key);
    }
}

/// SETTINGS-AUDIT (the decision note settings-audit-fixes): the findings of the registry audit that are about the table itself.
#[test]
fn the_unbuilt_shine_rows_are_in_no_list_but_still_parse() {
    // Coloured Light and Glow Bloom: nothing draws them (`shine.rs`), so no screen, no launcher page and no search lists them until their slice lands; the keys stay
    // rows (an old file that names them still loads and is written back)
    for key in ["shine_tint", "shine_bloom"] {
        let s = setting(key).unwrap();
        assert!(!s.has_button() && !s.has_ui_row() && !s.has_launcher_button(), "{key} is listed");
        assert!(s.accepts("on") && s.accepts("off"), "{key} no longer parses");
        assert!(!launcher_page_settings(PageId::Shine).any(|r| r.key == key) && !ui_page_settings(UiPage::Graphics).iter().any(|r| r.key == key), "{key}");
    }
    assert!(page_settings(PageId::Shine).map(|s| s.key).eq(["shine_emissive", "shine_glow", "hdr", "hdr_paper_white", "hdr_max_nits", "hdr_gamma", "hdr_calibrate"]));
}

#[test]
fn every_extension_row_is_on_a_screen_of_the_game_except_the_unbuilt_and_the_launcher_only_backports() {
    for s in SETTINGS {
        if s.shown == Shown::FileOnly {
            // (the two unbuilt Shine rows; the duplicates the user dropped on 2026-11-25, which still parse; Sonar Block until SN-3; Fade In, which has no job left since the user's 2026-11-25 decision)
            assert!(matches!(s.key, "shine_tint" | "shine_bloom" | "potion_particles" | "far_block_particles" | "clouds" | "uncapped_fps" | "sonar_block" | "chunk_fade_time" | "chunk_fade_in"), "{} is on no screen", s.key);
        }
        if s.shown == Shown::Launcher {
            // (the Backports switches: the user's decision, docs/extensions/backports/PLAN.md; the master switch and the `bp_*` rows)
            assert!(s.key == "backports" || s.key.starts_with("bp_"), "{} is launcher-only", s.key);
        }
    }
    for key in ["update_auto", "client_relight", "dry_nether_end"] {
        assert!(setting(key).unwrap().has_ui_row(), "{key} has no row in the game");
    }
}

#[test]
fn the_dedicated_servers_keys_have_a_single_player_row_where_the_audit_found_a_gap() {
    for (key, server_key, default) in [
        ("craft_shift_into_grid", "craft-shift-into-grid", "on"),
        ("voice_range", "voice-range", "48"),
        ("voice_shout_range", "voice-shout-range", "112"),
        ("voice_max_bitrate", "voice-max-bitrate", "48"),
        ("voice_groups", "voice-groups", "on"),
        ("voice_group_cross_dimension", "voice-group-cross-dimension", "off"),
        ("share_skins", "share-skins", "on"),
        ("lod_share_worldgen", "lod-share-worldgen", "on"),
        ("ca_uploads", "ca-uploads", "everyone"),
        ("ca_max_paintings", "ca-max-paintings", "100"),
        ("ca_paintings_mb", "ca-paintings-mb", "32"),
        ("ca_max_discs", "ca-max-discs", "20"),
        ("ca_discs_mb", "ca-discs-mb", "128"),
        ("ca_total_mb", "ca-total-mb", "2048"),
        ("ca_ops_unlimited", "ca-ops-unlimited", "on"),
        ("ca_trash_days", "ca-trash-days", "30"),
        ("ca_rate_kbps", "ca-rate-kbps", "512"),
        ("ca_max_px", "ca-max-px", "64"),
        ("ca_max_disc_secs", "ca-max-disc-secs", "360"),
        ("ca_fetch_timeout", "ca-fetch-timeout", "20"),
        ("ca_fallback_painting", "ca-fallback-painting", "canvas"),
        ("ca_fallback_disc", "ca-fallback-disc", "silent"),
    ] {
        let s = setting(key).unwrap_or_else(|| panic!("{key} has no row"));
        assert_eq!(s.side, Side::Integrated { server_key }, "{key}");
        assert!(s.has_ui_row() && s.has_launcher_button(), "{key} is on no screen");
        assert!(server_keys().contains(&server_key), "{server_key}");
        assert!(setting(server_key).is_none(), "{server_key} is still a dedicated-only row");
        assert_eq!(s.default_value(false, true), Some(default), "{key}: the single-player default is the server's");
        assert!(!page(s.page).dedicated_only, "{key}");
    }
}

#[test]
fn live_rows_and_restart_rows_say_so() {
    // chunk delivery of the single-player server is live (a request through the pipe, `Tuning`)
    for key in ["chunk_send_rate", "local_chunks_raw"] {
        assert_eq!(setting(key).unwrap().apply, Apply::Live, "{key}");
    }
    // what cannot be live says what it needs in its hint
    for key in ["renderer", "gl_no_error_context", "vk_tier", "perf_layer"] {
        let s = setting(key).unwrap();
        assert_eq!(s.apply, Apply::Restart, "{key}");
        assert!(s.hint.contains("needs a restart"), "{key}: {}", s.hint);
    }
    for key in ["far_chunks", "fill_order", "net_decode_thread"] {
        let s = setting(key).unwrap();
        assert_eq!(s.apply, Apply::NextWorld, "{key}");
        assert!(s.hint.contains("applies when a world opens"), "{key}: {}", s.hint);
    }
}

#[test]
fn a_row_sits_on_the_launcher_page_that_matches_its_header_in_the_game() {
    for (key, page_id, category) in [
        ("tick_limit_to_view", PageId::Simulation, "Simulation"),
        ("drop_unloaded_ticks", PageId::Simulation, "Simulation"),
        ("server_relight", PageId::Simulation, "Simulation"),
        ("network_io_threads", PageId::Simulation, "Simulation"),
        ("entity_net_smooth", PageId::Multiplayer, "Multiplayer"),
        ("update_from_servers", PageId::Multiplayer, "Multiplayer"),
        ("update_auto", PageId::Multiplayer, "Multiplayer"),
        ("sort_assist", PageId::InventorySorting, "Inventory Sorting"),
        ("craft_shift_into_grid", PageId::Controls, "Controls"),
        ("craft_shift_into_inv_grid", PageId::Controls, "Controls"),
    ] {
        let s = setting(key).unwrap();
        assert_eq!((s.page, s.category), (page_id, category), "{key}");
    }
}

#[test]
fn every_particle_slider_has_its_own_hint() {
    let rows: Vec<&Setting> = SETTINGS.iter().filter(|s| s.key.starts_with("particle_amount_")).collect();
    assert_eq!(rows.len(), 10);
    let hints: HashSet<&str> = rows.iter().map(|s| s.hint).collect();
    assert_eq!(hints.len(), rows.len());
}

/// User 2026-11-25: one switch per effect. The retired duplicates are on no screen, the one that stays is a row with the merged default, and `lod_fade` is gone.
#[test]
fn the_dropped_duplicates_are_off_every_screen_and_one_fade_in_switch_remains() {
    for key in ["potion_particles", "far_block_particles", "clouds", "uncapped_fps", "sonar_block"] {
        let s = setting(key).unwrap();
        assert!(!s.has_button() && !s.has_ui_row() && !s.has_launcher_button(), "{key} is listed");
    }
    assert!(setting("particle_amount_potion").unwrap().has_ui_row() && setting("particle_amount_block_break").unwrap().has_ui_row());
    assert!(setting("fps_limit").unwrap().has_ui_row());
    assert!(setting("lod_fade").is_none());
    let fade = setting("chunk_fade_in").unwrap();
    assert_eq!((fade.label, fade.default_value(true, false), fade.apply), ("Fade In", Some("on"), Apply::Live));
    assert!(!fade.has_ui_row() && !fade.has_button() && !fade.has_launcher_button(), "no job left (user 2026-11-25): hidden from every screen, the file key still parses");
    // the file migration knows every retired key
    const { assert!(crate::file::MIGRATION_LEVEL >= 2) };
}
