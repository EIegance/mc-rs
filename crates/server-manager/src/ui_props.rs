//! The Properties tab (every `server.properties` key with its type and default) and the Extensions tab.

use crate::ext_groups;
use crate::prop_tree::{self, PropRow};
use crate::props::{self, Kind, KeyDef, PropsFile};
use crate::ui_misc::Action;
use crate::view::{PackChoice, ProfileView};
use eframe::egui::{self, Color32};

const WARN: Color32 = Color32::from_rgb(230, 180, 60);
/// A row (or group) that differs from its default.
const CHANGED: Color32 = Color32::from_rgb(110, 190, 240);

/// Edits one key in place with the widget its kind needs. Returns true when the value changed. A key that is not in the file shows
/// its default; the first edit adds the line.
/// The World Gen preset (WG-F5 for servers): the built-in presets, then the packs of the server folder's `packs/` and of the manager's
/// library. A library pack is copied into the server's `packs/` when it is chosen, so the server finds it by its file name. Returns a line
/// for the user when that copy failed (the preset is then not changed).
fn preset_picker(ui: &mut egui::Ui, view: &mut ProfileView, def: &KeyDef) -> Option<String> {
    let Kind::Choice(list) = def.kind else { return None };
    let shown = view.props.get(def.key).map(str::to_string).unwrap_or_else(|| def.default.to_string());
    let packs = view.packs.clone();
    let label = match (list.iter().find(|(v, _)| *v == shown), packs.iter().find(|p| p.file == shown)) {
        (Some((v, l)), _) => format!("{l} ({v})"),
        (None, Some(p)) => format!("{} ({})", p.title, p.file),
        _ => shown.clone(),
    };
    let mut pick: Option<(String, Option<PackChoice>)> = None;
    egui::ComboBox::from_id_salt(def.key).selected_text(label).show_ui(ui, |ui| {
        for (v, l) in list {
            if ui.selectable_label(*v == shown, format!("{l} ({v})")).clicked() {
                pick = Some((v.to_string(), None));
            }
        }
        if !packs.is_empty() {
            ui.separator();
        }
        for p in &packs {
            let hint = if p.copy_from.is_some() { "A pack of the manager's library: copied into the server's packs/ folder when chosen" } else { "A pack in the server's packs/ folder" };
            if ui.selectable_label(p.file == shown, format!("{} ({})", p.title, p.file)).on_hover_text(hint).clicked() {
                pick = Some((p.file.clone(), Some(p.clone())));
            }
        }
    });
    let (value, choice) = pick?;
    if let Some(src) = choice.and_then(|c| c.copy_from) {
        let folder = view.dir.join(mc_content::library::FOLDER);
        if let Some(r) = view.remote.clone() {
            // (RM-8) a host's server finds the pack in its own packs/ folder: the file goes up to the host, not into this PC's cache
            crate::ui_content_remote::upload_library_pack(&r, &src, &value);
        } else if !folder.join(&value).is_file() {
            if let Err(e) = std::fs::create_dir_all(&folder).and_then(|_| std::fs::copy(&src, folder.join(&value)).map(|_| ())) {
                return Some(format!("Could not copy {value} into the server's packs/ folder: {e}"));
            }
        }
    }
    view.props.set(def.key, &value);
    None
}

pub fn edit_value(ui: &mut egui::Ui, def: &KeyDef, file: &mut PropsFile) -> bool {
    let current = file.get(def.key).map(str::to_string);
    let shown = current.clone().unwrap_or_else(|| def.default.to_string());
    let mut new = shown.clone();
    match def.kind {
        Kind::Bool => {
            let mut on = shown.eq_ignore_ascii_case("true");
            if ui.checkbox(&mut on, "").changed() {
                new = on.to_string();
            }
        }
        Kind::Int(lo, hi) => {
            let mut v: i32 = shown.parse().unwrap_or_else(|_| def.default.parse().unwrap_or(lo));
            let speed = ((hi - lo) as f64 / 400.0).clamp(0.1, 16.0);
            if ui.add(egui::DragValue::new(&mut v).range(lo..=hi).speed(speed)).changed() {
                new = v.to_string();
            }
        }
        Kind::Text => {
            ui.add(egui::TextEdit::singleline(&mut new).desired_width(280.0));
        }
        Kind::Secret => {
            ui.add(egui::TextEdit::singleline(&mut new).password(true).desired_width(280.0));
        }
        Kind::Choice(list) => {
            let label = list.iter().find(|(v, _)| *v == shown).map(|(v, l)| format!("{l} ({v})")).unwrap_or_else(|| shown.clone());
            egui::ComboBox::from_id_salt(def.key).selected_text(label).show_ui(ui, |ui| {
                for (v, l) in list {
                    ui.selectable_value(&mut new, v.to_string(), format!("{l} ({v})"));
                }
            });
        }
    }
    if new != shown {
        file.set(def.key, &new);
        true
    } else {
        false
    }
}

fn status_note(ui: &mut egui::Ui, def: &KeyDef, file: &PropsFile) {
    match file.get(def.key) {
        None => {
            ui.weak(format!("default: {}", if def.default.is_empty() { "(empty)" } else { def.default }));
        }
        Some(v) => {
            if let Some(problem) = props::check(def, v) {
                ui.colored_label(WARN, problem);
            } else if v != def.default {
                ui.weak(format!("default: {}", if def.default.is_empty() { "(empty)" } else { def.default }));
            }
        }
    }
}

/// The Save / Revert row shared by both tabs.
fn save_row(ui: &mut egui::Ui, view: &mut ProfileView, running: bool) {
    let dirty = view.props_dirty();
    ui.horizontal(|ui| {
        if ui.add_enabled(dirty, egui::Button::new("Save server.properties")).clicked() {
            view.save_props();
        }
        if ui.add_enabled(dirty, egui::Button::new("Revert")).clicked() {
            view.reload_props();
        }
        if dirty {
            ui.colored_label(WARN, "unsaved changes");
        }
        if let Some(e) = &view.props_error {
            ui.colored_label(Color32::LIGHT_RED, e);
        }
    });
    if running {
        ui.weak("The server is running: changes apply at its next start (it reads server.properties only at start).");
    }
}

/// A grid of rows: the label (a vanilla key is its own label; an extension row shows the registry's label and, weak, its key) with the hint
/// as tooltip, the editor, and the default / problem note. Nothing here changes which keys are written or their values.
fn rows_grid(ui: &mut egui::Ui, view: &mut ProfileView, salt: &str, rows: &[PropRow]) {
    egui::Grid::new(("props-rows", salt)).num_columns(3).spacing([14.0, 5.0]).striped(true).show(ui, |ui| {
        for row in rows {
            let def = &row.def;
            ui.horizontal(|ui| {
                ui.label(row.label).on_hover_text(def.help);
                if !row.vanilla {
                    ui.weak(def.key).on_hover_text(def.help);
                }
            });
            edit_value(ui, def, &mut view.props);
            status_note(ui, def, &view.props);
            ui.end_row();
        }
    });
}

/// "Other keys in the file": the keys the table does not know, kept as they are; `filter` limits them to the ones whose name contains it.
fn other_keys(ui: &mut egui::Ui, view: &mut ProfileView, filter: &str) {
    let f = filter.trim().to_lowercase();
    let unknown: Vec<String> = view.props.unknown_keys().into_iter().filter(|k| f.is_empty() || k.to_lowercase().contains(&f)).collect();
    if f.is_empty() || !unknown.is_empty() {
        ui.add_space(8.0);
        ui.strong("Other keys in the file");
        ui.weak("Keys the table does not know (a newer extension, your own notes): kept as they are. Edit, remove or add one here.");
    }
    egui::Grid::new("other-keys").num_columns(3).spacing([14.0, 5.0]).show(ui, |ui| {
        for key in &unknown {
            ui.label(key);
            let mut v = view.props.get(key).unwrap_or("").to_string();
            if ui.add(egui::TextEdit::singleline(&mut v).desired_width(280.0)).changed() {
                view.props.set(key, &v);
            }
            if ui.button("Remove").clicked() {
                view.props.remove(key);
            }
            ui.end_row();
        }
    });
    if !f.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut view.new_key).hint_text("key").desired_width(160.0));
        ui.label("=");
        ui.add(egui::TextEdit::singleline(&mut view.new_value).hint_text("value").desired_width(200.0));
        let ok = !view.new_key.trim().is_empty() && !view.new_key.contains(['=', ' ']);
        if ui.add_enabled(ok, egui::Button::new("Add")).clicked() {
            let (k, v) = (view.new_key.trim().to_string(), view.new_value.clone());
            view.props.set(&k, &v);
            view.new_key.clear();
            view.new_value.clear();
        }
    });
}

/// The selected category's id (what was remembered, else the first).
fn selected_category(view: &ProfileView) -> &'static str {
    prop_tree::find_node(&view.settings.props_category).map_or(prop_tree::DEFAULT_CATEGORY, |n| n.id)
}

/// The sidebar: the category tree. Parents with sub-groups fold (the folded ones are remembered in `manager.json`); while a search is
/// typed each entry shows how many rows match. Clicking an entry selects it and ends the search.
fn tree_ui(ui: &mut egui::Ui, view: &mut ProfileView) {
    let query = view.props_search.trim().to_string();
    let counts: Vec<(&str, usize)> = if query.is_empty() { Vec::new() } else { prop_tree::search(&query).into_iter().map(|(id, r)| (id, r.len())).collect() };
    let selected = selected_category(view);
    let mut pick: Option<&'static str> = None;
    let mut toggle: Option<&'static str> = None;
    for n in prop_tree::tree() {
        let folded = view.settings.props_collapsed.iter().any(|c| c == n.id);
        let mut entries = vec![(&n, 0)];
        if !folded {
            entries.extend(n.children.iter().map(|c| (c, 1)));
        }
        for (node, depth) in entries {
            ui.horizontal(|ui| {
                ui.add_space(14.0 * depth as f32);
                if !node.children.is_empty() {
                    if ui.small_button(if folded { "+" } else { "-" }).on_hover_text("Fold / unfold the sub-groups").clicked() {
                        toggle = Some(node.id);
                    }
                } else if depth == 0 {
                    ui.add_space(22.0);
                }
                let mut text = egui::RichText::new(node.title);
                if !query.is_empty() {
                    match counts.iter().find(|c| c.0 == node.id) {
                        Some((_, n)) => text = egui::RichText::new(format!("{} ({n})", node.title)).strong(),
                        None => text = text.weak(),
                    }
                }
                if ui.selectable_label(node.id == selected && query.is_empty(), text).clicked() {
                    pick = Some(node.id);
                }
            });
        }
    }
    if let Some(id) = toggle {
        let c = &mut view.settings.props_collapsed;
        if let Some(i) = c.iter().position(|x| x == id) {
            c.remove(i);
        } else {
            c.push(id.to_string());
        }
    }
    if let Some(id) = pick {
        view.settings.props_category = id.to_string();
        view.props_search.clear();
    }
}

/// The rows of the selected category.
fn category_ui(ui: &mut egui::Ui, view: &mut ProfileView) {
    let id = selected_category(view);
    let Some(node) = prop_tree::find_node(id) else { return };
    ui.strong(prop_tree::path_of(id));
    if id == "backports" {
        ui.weak("The master switch for the Backports (modern features in 1.6.4). The groups under it hold the single switches; they apply when a world loads.");
    }
    let rows = prop_tree::rows_of(id);
    if rows.is_empty() && node.children.is_empty() {
        ui.weak("Nothing to set here.");
    }
    rows_grid(ui, view, id, &rows);
    if !node.children.is_empty() {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Groups:");
            for c in &node.children {
                if ui.button(c.title).clicked() {
                    view.settings.props_category = c.id.to_string();
                }
            }
        });
    }
    if id == "advanced" {
        other_keys(ui, view, "");
    }
}

/// The search results: every category with matching rows, then the matching "other keys".
fn search_ui(ui: &mut egui::Ui, view: &mut ProfileView) {
    let query = view.props_search.trim().to_string();
    let hits = prop_tree::search(&query);
    let mut open: Option<&'static str> = None;
    for (id, rows) in &hits {
        ui.horizontal(|ui| {
            ui.strong(prop_tree::path_of(id));
            if ui.small_button("Open").clicked() {
                open = Some(*id);
            }
        });
        rows_grid(ui, view, id, rows);
        ui.add_space(8.0);
    }
    let f = query.to_lowercase();
    if view.props.unknown_keys().iter().any(|k| k.to_lowercase().contains(&f)) {
        other_keys(ui, view, &query);
    } else if hits.is_empty() {
        ui.weak(format!("No setting matches \"{query}\" (labels and keys are searched)."));
    }
    if let Some(id) = open {
        view.settings.props_category = id.to_string();
        view.props_search.clear();
    }
}

pub fn properties_tab(ui: &mut egui::Ui, view: &mut ProfileView, running: bool) {
    save_row(ui, view, running);
    ui.separator();
    ui.horizontal(|ui| {
        ui.label("Search");
        ui.add(egui::TextEdit::singleline(&mut view.props_search).hint_text("label or key, in all categories").desired_width(300.0));
        if !view.props_search.is_empty() && ui.button("Clear").clicked() {
            view.props_search.clear();
        }
    });
    ui.separator();
    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(200.0);
            egui::ScrollArea::vertical().id_salt("props-tree").max_height(height).auto_shrink([false, false]).show(ui, |ui| tree_ui(ui, view));
        });
        ui.separator();
        ui.vertical(|ui| {
            egui::ScrollArea::vertical().id_salt("props-body").max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                if view.props_search.trim().is_empty() {
                    category_ui(ui, view);
                } else {
                    search_ui(ui, view);
                }
            });
        });
    });
}

/// One drop-down group: its header (fold button, title and count, "N changed", "Reset group to defaults") and, when open, its rows. While a search is
/// typed the groups with a hit are open and the others are left out.
fn grouped_rows(ui: &mut egui::Ui, view: &mut ProfileView, running: bool, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.label("Search");
        ui.add(egui::TextEdit::singleline(&mut view.ext_search).hint_text("label, key or words of the description").desired_width(300.0));
        if ui.add_enabled(!view.ext_search.is_empty(), egui::Button::new("Clear")).clicked() {
            view.ext_search.clear();
        }
        let n = props::extension_rows().iter().filter(|r| ext_groups::changed(&r.def, &view.props)).count();
        if n > 0 {
            ui.colored_label(CHANGED, format!("{n} changed from the default"));
        }
    });
    let query = view.ext_search.trim().to_string();
    let mut any = false;
    for g in ext_groups::GROUPS {
        let rows: Vec<_> = ext_groups::top_rows_of(g.id, &query).into_iter().filter(|r| row_shown(view, r.def.key)).collect();
        if rows.is_empty() {
            continue;
        }
        any = true;
        let all = ext_groups::top_rows_of(g.id, "").len();
        let changed = ext_groups::changed_count(g.id, &view.props);
        let open = !query.is_empty() || ext_groups::is_open(&view.settings.ext_open, g.id);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let count = if rows.len() == all { format!("{all}") } else { format!("{} of {all}", rows.len()) };
            let text = egui::RichText::new(format!("{} {} ({count})", if open { "-" } else { "+" }, g.title)).strong();
            if ui.add(egui::Button::new(text).frame(false)).on_hover_text(g.blurb).clicked() && query.is_empty() {
                ext_groups::set_open(&mut view.settings.ext_open, g.id, !open);
            }
            if changed > 0 {
                ui.colored_label(CHANGED, format!("{changed} changed"));
                if ui.small_button("Reset group to defaults").on_hover_text("Puts every changed row of this group back to its default (Save writes it).").clicked() {
                    ext_groups::reset_group(g.id, &mut view.props);
                }
            }
        });
        if open {
            ui.indent(("ext-group", g.id), |ui| {
                for row in &rows {
                    switch_row(ui, view, row, running, actions);
                    sub_options(ui, view, row, &query, running, actions);
                }
            });
        }
        ui.separator();
    }
    if !any {
        ui.weak("No extension matches the search.");
    }
}

/// The sub-options of a switch (VOX one switch: the Villager Overhaul's nine parts) in a fold-out under it, greyed while the switch is off. A search
/// that hits one of them opens the fold-out.
fn sub_options(ui: &mut egui::Ui, view: &mut ProfileView, parent: &props::ExtensionRow, query: &str, running: bool, actions: &mut Vec<Action>) {
    let subs = ext_groups::sub_rows_of(parent.def.key);
    if subs.is_empty() {
        return;
    }
    let on = view.props.get(parent.def.key).map_or(parent.def.default == "true", |v| v.eq_ignore_ascii_case("true"));
    let hit = !query.is_empty() && subs.iter().any(|r| ext_groups::matches(r, query));
    let changed = subs.iter().filter(|r| ext_groups::changed(&r.def, &view.props)).count();
    let title = if changed > 0 { format!("Customize ({changed} changed)") } else { "Customize".to_string() };
    let mut header = egui::CollapsingHeader::new(title).id_salt(("ext-sub", parent.def.key));
    if hit {
        header = header.open(Some(true));
    }
    header.show(ui, |ui| {
        ui.add_enabled_ui(on, |ui| {
            for row in &subs {
                switch_row(ui, view, row, running, actions);
            }
        });
    });
}

/// The world gen preset and height are offered only with the extension on.
fn row_shown(view: &ProfileView, key: &str) -> bool {
    !((key == "worldgen-preset" || key == "worldgen-height") && !view.props.get("worldgen").is_some_and(|v| v.eq_ignore_ascii_case("true")))
}

/// One row: the editor, the label (hover: the registry's one-line description; a changed row is marked), the key, the default note and the
/// row's own extras (World Studio, the view distance warning).
fn switch_row(ui: &mut egui::Ui, view: &mut ProfileView, row: &props::ExtensionRow, running: bool, actions: &mut Vec<Action>) {
    let def = &row.def;
    let changed = ext_groups::changed(def, &view.props);
    ui.horizontal(|ui| {
        if def.key == "worldgen-preset" {
            if let Some(e) = preset_picker(ui, view, def) {
                ui.colored_label(Color32::RED, e);
            }
        } else {
            edit_value(ui, def, &mut view.props);
        }
        if changed {
            ui.colored_label(CHANGED, format!("* {}", row.label)).on_hover_text(format!("{}

Changed from the default.", def.help));
        } else {
            ui.label(row.label).on_hover_text(def.help);
        }
        ui.weak(def.key).on_hover_text(def.help);
        status_note(ui, def, &view.props);
        if changed && ui.small_button("Reset").on_hover_text("Back to the default.").clicked() {
            view.props.set(def.key, def.default);
        }
    });
    if def.key == "worldgen-preset" {
        // the live mode of the World Studio app: it connects to the running server's admin socket
        ui.horizontal(|ui| {
            let tip = "Opens the World Studio app connected to this server: look at the world, publish a world generation config and make it the active one for the chunks the server makes from then on. Needs the server running with worldgen=true.";
            // (RM-8: the Studio app connects to a server on this PC; a host's server is reached through its console and the Content tab)
            let remote = view.remote.is_some();
            let off = if remote { "World Studio connects to a server on this PC. For a server on a Linux host use its Console (/worldgen ...) and the Content tab." } else { "Start the server first: World Studio connects to the running server." };
            if ui.add_enabled(running && !remote, egui::Button::new("World Studio")).on_hover_text(tip).on_disabled_hover_text(off).clicked() {
                actions.push(Action::OpenWorldStudio);
            }
            // WG-UPG: an old world becomes a deep & tall one (offline; a running server has /worldgen upgrade in its console)
            let world = view.level_name();
            let upgraded = view.dir.join(&world).join("worldgen").join("bounds.txt").is_file();
            let exists = view.dir.join(&world).join("level.dat").is_file();
            let tip = format!("Makes '{world}' a deep & tall world (y -128 to 512). One way: a backup of the world folder is made first (a .zip next to the world folder). The server must be stopped; a running server can do it with /worldgen upgrade in its console.");
            let enabled = !running && exists && !upgraded && view.remote.is_none();
            let off = if view.remote.is_some() {
                "On a Linux host: stop the server and type /worldgen upgrade in its Console (the upgrade runs inside the server)."
            } else if running {
                "Stop the server first (or type /worldgen upgrade in its console)."
            } else if upgraded {
                "This world is a deep & tall world already."
            } else {
                "The world does not exist yet: start the server once."
            };
            if ui.add_enabled(enabled, egui::Button::new("Upgrade to deep & tall world...")).on_hover_text(tip).on_disabled_hover_text(off).clicked() {
                actions.push(Action::Ask(crate::ui_misc::Confirm::UpgradeWorld(world)));
            }
        });
    }
}

pub fn extensions_tab(ui: &mut egui::Ui, view: &mut ProfileView, running: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    crate::ui_ext::picker(ui, view);
    ui.separator();
    if view.ext_pages.iter().any(|p| p.file == view.ext_selected) {
        crate::ui_ext::page(ui, view, running);
        return actions;
    }
    save_row(ui, view, running);
    ui.separator();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.label("Built-in extensions of this port's server. Vanilla clients keep working with all of them; vanilla 1.6.4 servers do not know the keys.");
        ui.weak("The numbers of an extension that has a parameter file (Enchanting Rework, ...) are on its own page above, with an explanation for each.");
        ui.add_space(6.0);
        grouped_rows(ui, view, running, &mut actions);
        ui.add_space(6.0);
        ui.strong("Remote access");
        for key in ["enable-rcon", "enable-query"] {
            let def = props::find(key).expect("a known key");
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    edit_value(ui, &def, &mut view.props);
                    ui.strong(def.key);
                });
                ui.label(def.help);
            });
        }
        ui.add_space(6.0);
        ui.strong("World spawn");
        ui.group(|ui| {
            ui.label("Moves the overworld's spawn point of the running server (its console: setworldspawn x y z); saved with the world. Y is 0 to 256.");
            let id = egui::Id::new("world-spawn-xyz");
            let mut xyz: [String; 3] = ui.data_mut(|d| d.get_temp_mut_or_default::<[String; 3]>(id).clone());
            ui.horizontal(|ui| {
                for (i, axis) in ["x", "y", "z"].iter().enumerate() {
                    ui.label(*axis);
                    ui.add(egui::TextEdit::singleline(&mut xyz[i]).desired_width(70.0));
                }
                let valid = parse_spawn(&xyz);
                let set = ui.add_enabled(running && valid.is_some(), egui::Button::new("Set world spawn"));
                if set.clicked() {
                    if let Some((x, y, z)) = valid {
                        actions.push(Action::Send(format!("setworldspawn {x} {y} {z}")));
                    }
                }
            });
            if !running {
                ui.weak("The server must be running.");
            } else if parse_spawn(&xyz).is_none() {
                ui.colored_label(WARN, "Three whole numbers: x and z between -30000000 and 30000000, y between 0 and 256.");
            }
            ui.data_mut(|d| d.insert_temp(id, xyz.clone()));
        });
        ui.weak("Ports and the RCON password are on the Properties tab. Other keys of newer extensions appear there under \"Other keys\".");
        ui.add_space(10.0);
        ui.strong("Manager settings of this server");
        ui.group(|ui| {
            egui::Grid::new("manager-settings").num_columns(2).spacing([14.0, 6.0]).show(ui, |ui| {
                ui.label("Listen address (--host)").on_hover_text("0.0.0.0: other computers can join (the Windows Firewall may ask). 127.0.0.1: only this computer.");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut view.settings.host).desired_width(140.0));
                    if ui.small_button("All addresses").clicked() {
                        view.settings.host = "0.0.0.0".into();
                    }
                    if ui.small_button("This computer only").clicked() {
                        view.settings.host = "127.0.0.1".into();
                    }
                });
                ui.end_row();
                ui.label("Performance layer");
                ui.checkbox(&mut view.settings.perf_layer, "multithreaded, same game behaviour (off: MC_PERF_LAYER=0)");
                ui.end_row();
                ui.label("More arguments");
                ui.add(egui::TextEdit::singleline(&mut view.settings.extra_args).hint_text("--op Name --view 12").desired_width(280.0));
                ui.end_row();
            });
            ui.weak("These are read when the server starts.");
        });
    });
    actions
}

/// The spawn point the console command takes: `parseInt` each, x and z within the world border of `setworldspawn`, y 0..=256.
fn parse_spawn(xyz: &[String; 3]) -> Option<(i32, i32, i32)> {
    let x: i32 = xyz[0].trim().parse().ok()?;
    let y: i32 = xyz[1].trim().parse().ok()?;
    let z: i32 = xyz[2].trim().parse().ok()?;
    let big = 30_000_000;
    ((-big..=big).contains(&x) && (0..=256).contains(&y) && (-big..=big).contains(&z)).then_some((x, y, z))
}
