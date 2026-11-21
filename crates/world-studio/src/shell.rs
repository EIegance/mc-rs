//! ST-1: the shell around the pages: the sidebar's groups (with placeholders for the pages later slices bring), the search over every
//! field, the undo history window, the shortcut list and the help overlay. State that is only about how the window looks lives in
//! [`Shell`]; the document and the previews stay in the app.

use egui::{self, Color32, RichText};
use serde_json::Value;

use crate::model::{get, Editor, Step};
use crate::schema::{self, Page};
use crate::ui_pages::{self, Cx};

/// Where the sidebar points: a page of the studio, or a page a later slice brings (an empty placeholder).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    Page(Page),
    Coming(usize),
}

/// A page that is not there yet: shown as an entry marked "coming", with what it will hold.
pub struct Coming {
    pub title: &'static str,
    pub slice: &'static str,
    pub blurb: &'static str,
}

/// The sidebar entry that is the Pack page (ST-3): not a placeholder any more.
pub const PACK_ENTRY: usize = 5;

/// The sidebar entry that is the Structures page (ST-4).
pub const STRUCTURES_ENTRY: usize = 2;

/// The sidebar entry that is the Loot page (ST-6).
pub const LOOT_ENTRY: usize = 3;

/// The sidebar entries that are the Entities, Spawns and Textures pages (ST-5).
pub const ENTITIES_ENTRY: usize = 0;
pub const SPAWNS_ENTRY: usize = 1;
pub const TEXTURES_ENTRY: usize = 4;

/// The sidebar entry that is the Stamps page (WG-T3).
pub const STAMPS_ENTRY: usize = 6;

/// The sidebar entry that is the Atmosphere page (ATM-5).
pub const ATMOSPHERE_ENTRY: usize = 7;

/// Whether the placeholder entry `i` is a real page now.
pub fn is_page(i: usize) -> bool {
    matches!(i, PACK_ENTRY | STRUCTURES_ENTRY | ENTITIES_ENTRY | SPAWNS_ENTRY | TEXTURES_ENTRY | LOOT_ENTRY | STAMPS_ENTRY | ATMOSPHERE_ENTRY)
}

pub const COMING: [Coming; 8] = [
    Coming { title: "Entities", slice: "ST-5", blurb: "Variants of the existing mobs: a texture, a size, attributes, drops and sounds, based on a vanilla mob and kept in a pack." },
    Coming { title: "Spawns", slice: "ST-5", blurb: "Where and how often each variant spawns, per biome, light, height and time of day, next to the biome mob modifiers." },
    Coming { title: "Structures", slice: "ST-4", blurb: "Your own village pieces and structures from schematic files, with a test bed and a village preview." },
    Coming { title: "Loot", slice: "ST-6", blurb: "Loot tables of chests, mobs and fishing: the vanilla tables as defaults, a simulator for the odds." },
    Coming { title: "Textures", slice: "ST-5", blurb: "The texture sheets of the pack's entity variants: import, replace and remove." },
    Coming { title: "Pack", slice: "ST-3", blurb: "The content pack of this world: what it holds, export, apply to a world, publish to a server." },
    Coming { title: "Stamps", slice: "WG-T3", blurb: "Landforms and cave rooms you sculpt once and the generator scatters: craters, volcanoes, mesas, halls and tunnels. Sculpt in 3D or import a height map." },
    Coming { title: "Atmosphere", slice: "ATM-5", blurb: "Particles and haze for the biomes of the world: emitters with your own sprites, profiles that attach them to biomes or regions, presets, and a live preview with time, weather and a biome border to cross." },
];

pub struct Group {
    pub title: &'static str,
    pub entries: &'static [Dest],
}

/// The information architecture of PLAN section 3.
pub const GROUPS: [Group; 4] = [
    Group {
        title: "World gen",
        entries: &[
            Dest::Page(Page::Biomes),
            Dest::Page(Page::Terrain),
            Dest::Page(Page::SeaLevel),
            Dest::Page(Page::Caves),
            Dest::Page(Page::Ores),
            Dest::Page(Page::Decoration),
            Dest::Page(Page::Lakes),
            Dest::Page(Page::Structures),
            Dest::Page(Page::Deep),
            Dest::Page(Page::Vertical),
        ],
    },
    Group { title: "Biome builder", entries: &[Dest::Page(Page::Surface), Dest::Coming(6)] },
    Group { title: "Content", entries: &[Dest::Coming(0), Dest::Coming(1), Dest::Coming(2), Dest::Coming(3), Dest::Coming(4), Dest::Coming(7)] },
    Group { title: "Pack", entries: &[Dest::Coming(5)] },
];

/// The page a name (as `MC_STUDIO_PAGE` or an old script gives it) stands for: the current title, or the title before ST-1.
pub fn page_by_name(name: &str) -> Option<Page> {
    let old = match name.to_ascii_lowercase().as_str() {
        "structures" => Some(Page::Structures),
        "vertical biomes" => Some(Page::Vertical),
        _ => None,
    };
    Page::ALL.into_iter().find(|p| p.title().eq_ignore_ascii_case(name)).or(old)
}

/// One search result.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub page: Page,
    pub section: &'static str,
    pub label: &'static str,
    pub pattern: &'static str,
    /// The current value, or the number of entries for a field of a list.
    pub value: String,
}

/// Every field whose label, tooltip, path, page or section contains all the words of `query`; the label matches first.
pub fn find(query: &str, doc: &Value) -> Vec<Hit> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(bool, Hit)> = Vec::new();
    for spec in schema::SPECS {
        let Some((page, sec)) = schema::locate(spec.pat) else { continue };
        let section = page.sections()[sec].title();
        let label = spec.label.to_lowercase();
        let hay = format!("{label} {} {} {} {section}", spec.tip.to_lowercase(), spec.pat.to_lowercase(), page.title().to_lowercase());
        if !words.iter().all(|w| hay.contains(w.as_str())) {
            continue;
        }
        let value = match spec.pat.find("[]") {
            Some(i) => {
                let root = &spec.pat[..i];
                format!("{} entries", get(doc, root).and_then(Value::as_array).map_or(0, Vec::len))
            }
            None => get(doc, spec.pat).map(|v| schema::show_value(Some(spec), v)).unwrap_or_default(),
        };
        let in_label = words.iter().all(|w| label.contains(w.as_str()));
        hits.push((in_label, Hit { page, section, label: spec.label, pattern: spec.pat, value }));
    }
    hits.sort_by_key(|(in_label, _)| !*in_label);
    hits.into_iter().map(|(_, h)| h).take(80).collect()
}

/// How a step of the undo history reads.
pub fn step_text(step: &Step) -> String {
    let key = step.key.as_str();
    if key == "\u{0}name" {
        return "Renamed the config".into();
    }
    if key == "\u{0}pack" {
        return "Loaded a pack".into();
    }
    if let Some(title) = key.strip_prefix("page:") {
        return format!("Reset the page {title} to vanilla");
    }
    if let Some(field) = key.strip_prefix("all-biomes:") {
        return format!("Set {field} in every biome");
    }
    let pattern = schema::pattern_of(key);
    let mut text = match schema::spec_for(&pattern) {
        Some(spec) => {
            let idx: Vec<String> = key.split('[').skip(1).filter_map(|p| p.split(']').next()).map(str::to_string).collect();
            if idx.is_empty() {
                spec.label.to_string()
            } else {
                format!("{} [{}]", spec.label, idx.join("]["))
            }
        }
        None => key.to_string(),
    };
    if let Some((old, new)) = &step.change {
        let spec = schema::spec_for(&pattern);
        let short = |v: &Value| {
            let t = schema::show_value(spec, v);
            if t.chars().count() > 24 {
                format!("{}...", t.chars().take(24).collect::<String>())
            } else {
                t
            }
        };
        text.push_str(&format!(": {} -> {}", short(old), short(new)));
    }
    text
}

/// The 3D look as `key=value,key=value` (the keys the screenshot hook's spec uses), to keep it between sessions.
pub fn look_spec(l: &crate::vk3d::ViewLook) -> String {
    use crate::vk3d::{Aa, Outline};
    let b = |v: bool| u8::from(v);
    let aa = match l.aa {
        Aa::Off => "off",
        Aa::Fxaa => "fxaa",
        Aa::Taa => "taa",
    };
    let outline = match l.outline {
        Outline::Off => "off",
        Outline::Iso => "iso",
        Outline::Always => "always",
    };
    format!("aa={aa},mips={},aniso={},fog={},sky={},sun={},grade={},outline={outline},ghost={},xray={},far={},lod={}", b(l.mips), l.aniso, b(l.fog), b(l.sky), b(l.sun), b(l.grade), b(l.ore_ghost), b(l.xray), l.far, b(l.far_lod))
}

/// The version of the saved look. 2 (2026-11-16): the far terrain switch (`lod=`) is off by default; a look saved before had the old
/// default (on) written into it, so its `lod=` is not the user's own choice.
pub const LOOK_VERSION: u32 = 2;

/// Applies a saved look of `version`: from version 2 on `lod=` is the user's choice; an older one starts with the far terrain off.
pub fn restore_look(l: &mut crate::vk3d::ViewLook, spec: &str, version: u32) {
    apply_look_spec(l, spec);
    if version < LOOK_VERSION {
        l.far_lod = false;
    }
}

/// Applies a [`look_spec`] on top of `l`.
pub fn apply_look_spec(l: &mut crate::vk3d::ViewLook, spec: &str) {
    for kv in spec.split(',') {
        if let Some((k, v)) = kv.split_once('=') {
            l.apply_kv(k, v);
        }
    }
}

/// (keys, what it does) for the help overlay.
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+N", "The start screen: new from a preset, open, recent files"),
    ("Ctrl+S / Ctrl+Shift+S", "Save the pack / save as ..."),
    ("Ctrl+Z / Ctrl+Y", "Undo / redo (Ctrl+Shift+Z also redoes)"),
    ("Ctrl+H", "Undo history in the bottom panel: click a step to go back to it"),
    ("Ctrl+F", "Search every field of every page"),
    ("Ctrl+D", "Show only the rows that differ from vanilla"),
    ("Ctrl+E", "Export a world gen pack ..."),
    ("Ctrl+1 .. Ctrl+4", "Jump to the document group (World gen, Biome builder, Content, Pack)"),
    ("Ctrl+Alt+1 .. Ctrl+Alt+4", "Workspace: Essentials, Terrain, Caves, Content"),
    ("Ctrl+P", "Hide / show the inspector (big viewport)"),
    ("Tab", "Hide / show all panels"),
    ("Ctrl+Tab", "Next viewport (seed map, 3D view, side view, biome builder, structures)"),
    ("M / V / X / B / T", "Tools: seed map / 3D view / side cut / biome builder / structures"),
    ("I / P / L", "Click tools for the map and the 3D view: Probe (what is here?), Place (drop a region to look at), Ruler (distance and height). Press again or Esc to stop"),
    ("1 / 2 / 3", "3D view: surface / caves x-ray / ores"),
    ("C", "3D view: next camera mode (orbit, fly, isometric)"),
    ("R", "3D view: frame the whole area again"),
    ("F1", "This list"),
    ("Esc", "Close this list, the start screen and the search"),
];

/// The window state that is only about looks.
#[derive(Default)]
pub struct Shell {
    pub query: String,
    pub focus_search: bool,
    pub changed_only: bool,
    /// The spec pattern a search hit asked to flash, and when the flash ends (egui time).
    pub flash: Option<(String, f64)>,
    pub show_stats: bool,
    pub show_help: bool,
    /// A placeholder page is open.
    pub coming: Option<usize>,
    /// ST-SHELL: the docked panels, the workspaces, the start screen and the recent files.
    pub dock: crate::dock::Dock,
    pub start_open: bool,
    pub recent: crate::start::RecentList,
    /// The "Save workspace as" box: the name being typed.
    pub ws_dialog: Option<String>,
}

pub const SEARCH_ID: &str = "studio-search";

impl Shell {
    /// Shows the bottom panel on `tab`; the same tab again closes the panel.
    pub fn open_bottom(&mut self, tab: crate::dock::BottomTab) {
        let l = &mut self.dock.layout;
        if l.bottom && l.bottom_tab == tab {
            l.bottom = false;
        } else {
            l.bottom = true;
            l.bottom_tab = tab;
        }
    }

    pub fn publish_flags(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        if self.flash.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.flash = None;
        }
        ui_pages::publish_flags(ctx, ui_pages::UiFlags { changed_only: self.changed_only, flash: self.flash.clone() });
    }

    /// The sidebar: search box, the "changed only" switch, the groups. Returns the entry picked.
    pub fn sidebar(&mut self, ui: &mut egui::Ui, current: Dest, cx: &Cx) -> Option<Dest> {
        let mut picked = None;
        let accent = crate::theme::palette(ui.visuals().dark_mode).heading;
        let id = egui::Id::new(SEARCH_ID);
        let edit = egui::TextEdit::singleline(&mut self.query).id(id).hint_text("Search fields (Ctrl+F)").desired_width(ui.available_width());
        let resp = ui.add(edit).on_hover_text("Search the label, tooltip and path of every field on every page. Click a result to open its page and flash the row.");
        if self.focus_search {
            self.focus_search = false;
            resp.request_focus();
        }
        ui.checkbox(&mut self.changed_only, "Changed only").on_hover_text("Hide the rows that equal vanilla (Ctrl+D)");
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("sidebar").auto_shrink([false, false]).show(ui, |ui| {
            for (g, group) in GROUPS.iter().enumerate() {
                let (mut changed, mut problems) = (0, 0);
                for d in group.entries {
                    if let Dest::Page(p) = d {
                        let (c, pr) = ui_pages::page_stats(*p, cx);
                        changed += c;
                        problems += pr;
                    }
                }
                let mut title = RichText::new(group.title).strong();
                if problems > 0 {
                    title = title.color(ui.visuals().error_fg_color);
                } else if changed > 0 {
                    title = title.color(accent);
                }
                egui::CollapsingHeader::new(title).id_salt(("nav-group", g)).default_open(true).show(ui, |ui| {
                    for dest in group.entries {
                        let selected = *dest == current;
                        match dest {
                            Dest::Page(page) => {
                                let (c, pr) = ui_pages::page_stats(*page, cx);
                                let mut text = RichText::new(page.title());
                                if !selected {
                                    if pr > 0 {
                                        text = text.color(ui.visuals().error_fg_color);
                                    } else if c > 0 {
                                        text = text.color(accent);
                                    }
                                }
                                ui.horizontal(|ui| {
                                    if ui.selectable_label(selected, text).on_hover_text(page.intro()).clicked() {
                                        picked = Some(*dest);
                                    }
                                    let badge = match (c, pr) {
                                        (0, 0) => String::new(),
                                        (c, 0) => format!("{c}"),
                                        (0, p) => format!("{p} !"),
                                        (c, p) => format!("{c}, {p} !"),
                                    };
                                    if !badge.is_empty() {
                                        ui.weak(RichText::new(badge).small());
                                    }
                                });
                            }
                            Dest::Coming(i) => {
                                let c = &COMING[*i];
                                if is_page(*i) {
                                    if ui.selectable_label(selected, c.title).on_hover_text(c.blurb).clicked() {
                                        picked = Some(*dest);
                                    }
                                    continue;
                                }
                                ui.horizontal(|ui| {
                                    let text = RichText::new(c.title).color(ui.visuals().weak_text_color());
                                    if ui.selectable_label(selected, text).on_hover_text(format!("Coming ({}): {}", c.slice, c.blurb)).clicked() {
                                        picked = Some(*dest);
                                    }
                                    ui.weak(RichText::new("coming").small().italics());
                                });
                            }
                        }
                    }
                });
            }
        });
        picked
    }

    /// The page for a placeholder entry.
    pub fn coming_page(ui: &mut egui::Ui, i: usize) {
        let c = &COMING[i];
        crate::theme::heading(ui, c.title);
        ui.label(c.blurb);
        ui.add_space(8.0);
        ui.weak(format!("Coming in the slice {} of the Studio plan (docs/extensions/studio/PLAN.md). Nothing to edit here yet.", c.slice));
    }

    /// The search results in place of the page. Returns the hit clicked.
    pub fn results(&self, ui: &mut egui::Ui, doc: &Value) -> Option<Hit> {
        let mut picked = None;
        crate::theme::heading(ui, "Search");
        let hits = find(&self.query, doc);
        if hits.is_empty() {
            ui.label(format!("No field matches '{}'.", self.query.trim()));
            return None;
        }
        ui.weak(format!("{} field{} match '{}'. Click one to open it.", hits.len(), if hits.len() == 1 { "" } else { "s" }, self.query.trim()));
        egui::Grid::new("search-hits").num_columns(3).spacing([12.0, 4.0]).show(ui, |ui| {
            for h in hits {
                if ui.link(h.label).on_hover_text(format!("{} > {}", h.page.title(), h.section)).clicked() {
                    picked = Some(h);
                    continue;
                }
                ui.weak(format!("{} > {}", h.page.title(), h.section));
                ui.label(RichText::new(&h.value).color(Color32::from_gray(170)));
                ui.end_row();
            }
        });
        picked
    }
}

/// The undo history (bottom panel): newest step on top, "now" marked, the steps that were undone greyed above. A click returns the
/// document to the state right after that step: the answer is (redo?, steps) for [`apply_history`].
pub fn history_ui(ui: &mut egui::Ui, editor: &Editor, read_only: bool) -> Option<(bool, usize)> {
    let mut go: Option<(bool, usize)> = None;
    let undo: Vec<String> = editor.undo_steps().iter().map(step_text).collect();
    let redo: Vec<String> = editor.redo_steps().map(step_text).collect();
    if undo.is_empty() && redo.is_empty() {
        ui.weak("Nothing edited yet.");
        return None;
    }
    ui.weak("Click a step to go back (or forward) to the document right after it.");
    egui::ScrollArea::vertical().id_salt("history").auto_shrink([false, false]).show(ui, |ui| {
        // (the steps Redo would bring back, the furthest first)
        for (j, text) in redo.iter().enumerate().rev() {
            if ui.add_enabled(!read_only, egui::Button::new(RichText::new(text).weak()).frame(false)).on_hover_text("Undone: click to redo up to here").clicked() {
                go = Some((true, j + 1));
            }
        }
        ui.label(RichText::new("-- now --").strong());
        for (k, text) in undo.iter().enumerate().rev() {
            if ui.add_enabled(!read_only, egui::Button::new(text).frame(false)).clicked() {
                go = Some((false, undo.len() - 1 - k));
            }
        }
        if ui.add_enabled(!read_only, egui::Button::new(RichText::new("(as opened)").weak()).frame(false)).clicked() {
            go = Some((false, undo.len()));
        }
    });
    go
}

/// Runs the answer of [`history_ui`].
pub fn apply_history(editor: &mut Editor, go: (bool, usize)) {
    match go {
        (true, n) => editor.redo_n(n),
        (false, n) => editor.undo_n(n),
    }
}

/// The help overlay: the shortcut list.
pub fn help_window(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("Keyboard shortcuts").open(open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        egui::Grid::new("shortcuts").num_columns(2).spacing([18.0, 5.0]).show(ui, |ui| {
            for (keys, what) in SHORTCUTS {
                ui.label(RichText::new(*keys).strong().monospace());
                ui.label(*what);
                ui.end_row();
            }
        });
        ui.add_space(6.0);
        ui.weak("Hover any row for what it does, its vanilla value, range and unit. The reset arrow puts a row back to vanilla.");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::gen_value;
    use mc_worldgen_config::GenConfig;
    use serde_json::json;

    #[test]
    fn the_groups_hold_every_page_once() {
        for page in Page::ALL {
            let n = GROUPS.iter().flat_map(|g| g.entries.iter()).filter(|d| **d == Dest::Page(page)).count();
            assert_eq!(n, 1, "{}", page.title());
        }
        for (i, c) in COMING.iter().enumerate() {
            assert_eq!(GROUPS.iter().flat_map(|g| g.entries.iter()).filter(|d| **d == Dest::Coming(i)).count(), 1, "{}", c.title);
        }
        assert_eq!(page_by_name("Vertical biomes"), Some(Page::Vertical));
        assert_eq!(page_by_name("sea level"), Some(Page::SeaLevel));
        assert_eq!(page_by_name("nope"), None);
    }

    #[test]
    fn search_finds_fields_by_label_tip_and_page() {
        let doc = gen_value(&GenConfig::default());
        assert!(find("", &doc).is_empty());
        let hits = find("sea level", &doc);
        assert!(hits.iter().any(|h| h.pattern == "terrain.sea_level" && h.value == "63"), "{hits:?}");
        assert!(find("lava lake", &doc).iter().all(|h| !h.label.is_empty()));
        assert!(find("diamond zzzz", &doc).is_empty());
        // a list field reports its entries; a page name finds its fields
        let ore = find("vein size", &doc);
        assert!(ore.iter().any(|h| h.pattern == "ores[].size" && h.value.ends_with("entries")));
        assert!(find("ravines", &doc).iter().any(|h| h.page == Page::Caves));
    }

    #[test]
    fn history_steps_read_and_jump() {
        let mut e = Editor::new(mc_worldgen_config::WorldgenConfig::vanilla());
        e.set("terrain.sea_level", json!(70), 0.0).unwrap();
        e.set("terrain.sea_level", json!(72), 0.5).unwrap();
        e.set("carvers.range", json!(6), 10.0).unwrap();
        let text: Vec<String> = e.undo_steps().iter().map(step_text).collect();
        assert_eq!(text.len(), 2, "a run of edits of one value is one step: {text:?}");
        assert!(text[0].contains("63 -> 72"), "{text:?}");
        assert!(text[1].starts_with("Reach"), "{text:?}");
        e.undo_n(2);
        assert_eq!(e.cfg().gen.terrain.sea_level, 63);
        assert_eq!(e.redo_steps().count(), 2);
        e.redo_n(1);
        assert_eq!(e.cfg().gen.terrain.sea_level, 72);
        assert_eq!(e.cfg().gen.carvers.range, 8);
        e.undo_n(99);
        assert!(!e.can_undo());
    }

    #[test]
    fn the_look_survives_a_session() {
        use crate::vk3d::{Aa, Outline, ViewLook};
        let l = ViewLook { aa: Aa::Taa, fog: false, outline: Outline::Always, aniso: 4.0, xray: true, far: 2, far_lod: true, ..ViewLook::default() };
        let text = look_spec(&l);
        let mut back = ViewLook::off();
        apply_look_spec(&mut back, &text);
        assert_eq!(back, l, "{text}");
        let mut def = ViewLook::default();
        apply_look_spec(&mut def, "garbage;aa=off");
        assert_eq!(def, ViewLook::default());
    }

    #[test]
    fn an_old_saved_look_starts_with_the_far_terrain_off() {
        use crate::vk3d::ViewLook;
        assert!(!ViewLook::default().far_lod);
        let saved = "aa=taa,fog=0,lod=1,far=3";
        // saved before the switch was off by default: its lod=1 was the old default, not a choice
        let mut old = ViewLook::default();
        restore_look(&mut old, saved, 0);
        assert!(!old.far_lod && old.far == 3 && old.aa == crate::vk3d::Aa::Taa, "the rest of the look is kept");
        // saved since: lod= is the user's own
        let mut now = ViewLook::default();
        restore_look(&mut now, saved, LOOK_VERSION);
        assert!(now.far_lod);
        restore_look(&mut now, "lod=0", LOOK_VERSION);
        assert!(!now.far_lod);
    }

    #[test]
    fn the_bottom_panel_toggles_by_tab() {
        use crate::dock::BottomTab;
        let mut s = Shell::default();
        assert!(!s.dock.layout.bottom);
        s.open_bottom(BottomTab::History);
        assert!(s.dock.layout.bottom && s.dock.layout.bottom_tab == BottomTab::History);
        s.open_bottom(BottomTab::Problems);
        assert!(s.dock.layout.bottom && s.dock.layout.bottom_tab == BottomTab::Problems);
        s.open_bottom(BottomTab::Problems);
        assert!(!s.dock.layout.bottom);
    }
}
