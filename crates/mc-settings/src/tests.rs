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
        let n = launcher_page_settings(p.id).count() + children(p.id).count();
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
    assert!(setting("background_fps").unwrap().accepts("0") && setting("share-skins").unwrap().accepts("true"));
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
    // the rows of the two pages: the sub-page holds the four world rules, Gameplay keeps the rest with its sub-page button under the cap
    assert_eq!(page_settings(PageId::WorldRules).map(|s| s.key).collect::<Vec<_>>(), ["breakable_bedrock", "fix_traveller_position", "spectator_mode", "modern_commands", "modern_trapdoors", "world_gen", "content_packs", "ca_enabled", "server_relight"]);
    let gameplay = page_settings(PageId::Gameplay).count() + children(PageId::Gameplay).count();
    assert_eq!(gameplay, 12, "Gameplay has {gameplay} controls and navs (the update row, the World Rules button and the Voice Chat screen's button among them)");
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
    let rows: Vec<&Setting> = SETTINGS.iter().filter(|s| s.shown == Shown::Launcher).collect();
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
        assert!(backport_pages.contains(&p.id) || launcher_page_settings(p.id).all(|s| s.shown == Shown::Everywhere));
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
            Side::Client => assert!(["bp_witch_sounds", "bp_modern_f3", "bp_beacon_tint", "bp_jukebox_multi"].contains(&s.key), "{} is client-only", s.key),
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
    for page in UI_PAGES.iter().copied().chain([UiPage::Sounds, UiPage::Server]) {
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
    let sounds: Vec<&str> = SETTINGS.iter().filter(|s| s.page == PageId::Sounds && s.has_ui_row()).map(|s| s.key).collect();
    assert!(!sounds.is_empty());
    assert_eq!(window, sounds);
    for page in UI_PAGES {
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
    let tagged = SETTINGS.iter().filter(|s| s.ui == UiPage::Performance && s.cost.is_some()).count();
    assert!(tagged >= 30, "only {tagged} performance rows are tagged");
    assert!(SETTINGS.iter().any(|s| s.cost == Some(Cost::HighCost)) && SETTINGS.iter().any(|s| s.cost == Some(Cost::SavesTime)));
    assert_eq!([Cost::NoCost.label(), Cost::LowCost.label(), Cost::MediumCost.label(), Cost::HighCost.label(), Cost::SavesTime.label()], ["No cost", "Low cost", "Medium cost", "High cost", "Saves time"]);
}

/// The big pages hold every game row exactly once, in the order of their categories, and are not limited to a grid of twelve.
#[test]
fn the_ui_pages_list_every_game_row_once_in_category_order() {
    let mut seen = HashSet::new();
    for page in UI_PAGES.into_iter().chain([UiPage::Sounds]) {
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
    assert!(!seen.contains("render_distance_gl") && !seen.contains("update_auto") && !seen.contains("client_relight"));
    assert_eq!(ui_page_settings(UiPage::Backports).len(), SETTINGS.iter().filter(|s| s.shown == Shown::Launcher).count());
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
