//! The Players, Worlds and Files tabs.

use crate::lists::{self, ListKind};
use crate::profiles::human;
use crate::view::ProfileView;
use eframe::egui::{self, Color32, RichText};
use std::path::PathBuf;

const WARN: Color32 = Color32::from_rgb(230, 180, 60);

/// Something to ask before it is done. The app pairs it with the profile it was asked for (the selection may change while the question is open).
#[derive(Clone)]
pub enum Confirm {
    DeleteProfile(String),
    DeleteWorld(String),
    DeleteBackup(PathBuf),
    Restore(PathBuf),
    /// WG-UPG: upgrade the world folder to the deep & tall range (`mc_serve --upgrade-world`; a backup is made first).
    UpgradeWorld(String),
}

/// What a tab asks the app to do.
pub enum Action {
    /// A console command for the running server.
    Send(String),
    BackupWorld(String),
    DuplicateWorld(String),
    Ask(Confirm),
    /// Show a folder in Explorer.
    Explorer(PathBuf),
    /// Start the World Studio app connected to the selected profile's running server.
    OpenWorldStudio,
    /// Switch to the Properties tab (the Uploads page links to the ca-* rows).
    OpenProperties,
    /// ART-MANAGE M5: scan the stopped world (the folder name) for the places that use each art file (`mc_serve --art-scan`).
    ArtScan(String),
}

// ------------------------------------------------------------------------------------------------ players

/// `online` is `None` while the server is stopped.
pub fn players_tab(ui: &mut egui::Ui, view: &mut ProfileView, online: Option<(Vec<String>, Option<u32>)>, console: Option<std::sync::Arc<std::sync::Mutex<crate::console::Console>>>, now: f64) -> Vec<Action> {
    let mut actions = Vec::new();
    let running = online.is_some();
    // while the server runs it rewrites the files itself: look again every two seconds
    if now - view.lists_read > 2.0 {
        view.reload_lists(now);
    }
    // ART-MANAGE M4: "Players | Uploads"
    ui.horizontal(|ui| {
        ui.selectable_value(&mut view.uploads_page, false, "Players");
        ui.selectable_value(&mut view.uploads_page, true, "Uploads").on_hover_text("The art players uploaded to this world (Custom Art): their files, limits and bans, and the fallbacks.");
    });
    ui.separator();
    if view.uploads_page {
        let names: Vec<String> = online.as_ref().map(|(n, _)| n.clone()).unwrap_or_default();
        return crate::ui_art::uploads_page(ui, view, if running { console } else { None }, &names, now);
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.heading("Players online");
        match &online {
            None => {
                ui.weak("The server is not running.");
            }
            Some((names, max)) => {
                ui.horizontal(|ui| {
                    ui.label(match max {
                        Some(m) => format!("{} of {m}", names.len()),
                        None => format!("{}", names.len()),
                    });
                    if ui.button("Refresh (list)").on_hover_text("Sends the list command; the answer is also in the console.").clicked() {
                        actions.push(Action::Send("list".into()));
                    }
                });
                if names.is_empty() {
                    ui.weak("Nobody (the list follows the server's log: joins and leaves).");
                }
                for n in names {
                    ui.horizontal(|ui| {
                        ui.monospace(n);
                        if ui.small_button("Op").clicked() {
                            actions.push(Action::Send(format!("op {n}")));
                        }
                        if ui.small_button("Whitelist").clicked() {
                            actions.push(Action::Send(format!("whitelist add {n}")));
                        }
                        if ui.small_button("Kick").clicked() {
                            actions.push(Action::Send(format!("kick {n}")));
                        }
                        if ui.small_button("Ban").clicked() {
                            actions.push(Action::Send(format!("ban {n}")));
                        }
                    });
                }
            }
        }
        ui.add_space(10.0);
        ui.heading("Lists");
        if running {
            ui.weak("The server is running: changes go through its commands (op, whitelist, ban ...) and it writes the files.");
        } else {
            ui.weak("The server is stopped: operators and the white list are edited in their files. Bans are added from the console while it runs (a ban entry has a date and a reason).");
        }
        let mut reload = false;
        for (i, kind) in ListKind::ALL.iter().enumerate() {
            let entries = view.lists.iter().find(|(k, _)| k == kind).map(|(_, e)| e.clone()).unwrap_or_default();
            ui.add_space(6.0);
            ui.group(|ui| {
                ui.strong(format!("{} ({})", kind.title(), kind.file()));
                if *kind == ListKind::Whitelist {
                    let on = view.props.get("white-list").is_some_and(|v| v.eq_ignore_ascii_case("true"));
                    ui.label(if on { "The white list is on (white-list=true)." } else { "The white list is off (white-list=false): the names below are not enforced." });
                }
                if entries.is_empty() {
                    ui.weak("(empty)");
                }
                for e in &entries {
                    ui.horizontal(|ui| {
                        if ui.small_button("Remove").clicked() {
                            if running {
                                actions.push(Action::Send(kind.remove_command(&e.name)));
                            } else if let Err(err) = lists::remove_from_file(&view.dir.join(kind.file()), &e.name) {
                                view.props_error = Some(format!("{}: {err}", kind.file()));
                            }
                            reload = true;
                        }
                        if e.line == e.name {
                            ui.monospace(&e.name);
                        } else {
                            ui.monospace(&e.name).on_hover_text(&e.line);
                            ui.weak(e.line.split_once('|').map(|(_, r)| r).unwrap_or(""));
                        }
                    });
                }
                let can_add = running || !kind.is_ban();
                ui.horizontal(|ui| {
                    let input = &mut view.list_inputs[i];
                    let r = ui.add_enabled(can_add, egui::TextEdit::singleline(input).hint_text(if kind.is_ban() { "name or address" } else { "player name" }).desired_width(180.0));
                    let go = ui.add_enabled(can_add && lists::valid_entry(input.trim()), egui::Button::new("Add")).clicked()
                        || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && lists::valid_entry(input.trim()) && can_add);
                    if go {
                        let name = input.trim().to_string();
                        input.clear();
                        if running {
                            actions.push(Action::Send(kind.add_command(&name)));
                        } else if let Err(err) = lists::add_to_file(&view.dir.join(kind.file()), &name) {
                            view.props_error = Some(format!("{}: {err}", kind.file()));
                        }
                        reload = true;
                    }
                });
            });
        }
        if reload {
            // (a command takes a moment to reach the file: the two-second look catches it)
            view.reload_lists(if running { now - 1.5 } else { now });
        }
        if let Some(e) = &view.props_error {
            ui.colored_label(Color32::LIGHT_RED, e);
        }
    });
    actions
}

// ------------------------------------------------------------------------------------------------ worlds

pub fn worlds_tab(ui: &mut egui::Ui, view: &mut ProfileView, running: bool, busy: bool) -> Vec<Action> {
    let mut actions = Vec::new();
    let level = view.level_name();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading("Worlds");
            if ui.button("Refresh").clicked() {
                view.reload_worlds();
            }
            if ui.button("Open profile folder").clicked() {
                actions.push(Action::Explorer(view.dir.clone()));
            }
        });
        ui.label(format!("The server runs the world named by level-name: \"{level}\"."));
        if running {
            ui.weak("The server is running: a backup saves first (save-off, save-all) and switches saving on again afterwards. Restore and delete need it stopped.");
        }
        if view.worlds.is_empty() {
            ui.weak("No world folder yet (a folder with level.dat). The server makes one at its first start.");
        }
        egui::Grid::new("worlds").num_columns(6).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
            ui.strong("Folder");
            ui.strong("Size");
            ui.strong("Dimensions");
            ui.strong("");
            ui.strong("");
            ui.strong("");
            ui.end_row();
            for w in &view.worlds {
                ui.horizontal(|ui| {
                    ui.label(&w.name);
                    if w.name == level {
                        ui.label(RichText::new("(current)").color(Color32::from_rgb(110, 200, 110)));
                    }
                });
                if w.sized {
                    ui.label(format!("{} in {} files", human(w.size), w.files));
                } else {
                    ui.weak("measuring ...");
                }
                ui.label(if w.dims.is_empty() { "overworld".to_string() } else { format!("overworld, {}", w.dims.join(", ")) });
                if ui.add_enabled(!busy, egui::Button::new("Backup to zip")).clicked() {
                    actions.push(Action::BackupWorld(w.name.clone()));
                }
                if ui.add_enabled(!running && !busy, egui::Button::new("Duplicate")).on_hover_text("Copies the world folder to \"<name> copy\".").clicked() {
                    actions.push(Action::DuplicateWorld(w.name.clone()));
                }
                if ui.add_enabled(!running, egui::Button::new("Delete...")).clicked() {
                    actions.push(Action::Ask(Confirm::DeleteWorld(w.name.clone())));
                }
                ui.end_row();
            }
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.heading("Backups");
            if ui.button("Open backups folder").clicked() {
                let _ = std::fs::create_dir_all(&view.backups_dir);
                actions.push(Action::Explorer(view.backups_dir.clone()));
            }
        });
        ui.weak(format!("Kept in {}", view.backups_dir.display()));
        if view.backups.is_empty() {
            ui.weak("No backups yet.");
        }
        egui::Grid::new("backups").num_columns(4).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
            for (path, size) in &view.backups {
                ui.label(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                ui.label(human(*size));
                if ui.add_enabled(!running && !busy, egui::Button::new("Restore...")).clicked() {
                    actions.push(Action::Ask(Confirm::Restore(path.clone())));
                }
                if ui.button("Delete...").clicked() {
                    actions.push(Action::Ask(Confirm::DeleteBackup(path.clone())));
                }
                ui.end_row();
            }
        });
        ui.add_space(12.0);
        ui.colored_label(WARN, "Restore puts the world back as it was; a world folder with the same name is kept as <name>.before-restore-<time> (delete it here when you do not need it).");
    });
    actions
}

// ------------------------------------------------------------------------------------------------ files

/// Reads a text file for the viewer: the end of it when it is big; None for a binary file.
pub fn read_text(path: &std::path::Path) -> Result<String, String> {
    use std::io::{Read, Seek, SeekFrom};
    const LIMIT: u64 = 256 * 1024;
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut bytes = Vec::new();
    if len > LIMIT {
        f.seek(SeekFrom::Start(len - LIMIT)).map_err(|e| e.to_string())?;
    }
    f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.contains(&0) {
        return Err("A binary file: not shown.".to_string());
    }
    let text = String::from_utf8_lossy(&bytes).to_string();
    Ok(if len > LIMIT { format!("... (the last {} of {})\n{text}", human(LIMIT), human(len)) } else { text })
}

/// SRV-UPDATE: a signed client update (.mcu) for the server to offer to clients that are too old for it (the override of the install's own bundle).
fn add_client_update_button(ui: &mut egui::Ui, view: &mut ProfileView) {
    if ui
        .button("Add client update...")
        .on_hover_text("Copies a signed client update (.mcu, made by the packaging script) into this server's updates folder. It replaces the update that came with this install when it is the same version or newer.")
        .clicked()
    {
        if let Some(path) = rfd::FileDialog::new().set_title("Pick a client update").add_filter("Client update", &["mcu"]).pick_file() {
            view.files.update_note = Some(crate::client_update::add_client_update(&view.dir, &path, mc_update::embedded_pubkey().as_ref()));
            view.reload_files();
            view.invalidate_update_card();
        }
    }
}

/// SRV-UPDATE: the one line on the main page: what the server offers to clients that are too old, the switch, the override.
pub fn client_update_card(ui: &mut egui::Ui, view: &mut ProfileView) {
    let text = crate::client_update::card_text(&view.update_card);
    let keyed = view.update_card.keyed;
    let mut on = view.serving_updates();
    ui.horizontal_wrapped(|ui| {
        let color = if !keyed || !on || view.update_card.offer.is_none() { Color32::GRAY } else { ui.visuals().text_color() };
        ui.label(RichText::new(text).color(color));
        if ui
            .add_enabled(keyed, egui::Checkbox::new(&mut on, "Offer it"))
            .on_hover_text("serve-client-updates: Rust clients too old for this server download the update from it when they join. Takes effect at the next server start.")
            .changed()
        {
            view.set_serving_updates(on);
        }
        add_client_update_button(ui, view);
    });
    match &view.files.update_note {
        Some(Ok(m)) => {
            ui.weak(m);
        }
        Some(Err(e)) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        None => {}
    }
}

pub fn files_tab(ui: &mut egui::Ui, view: &mut ProfileView) -> Vec<Action> {
    let mut actions = Vec::new();
    let here = view.dir.join(&view.files.rel);
    ui.horizontal(|ui| {
        if ui.button("Open in Explorer").clicked() {
            actions.push(Action::Explorer(here.clone()));
        }
        if ui.button("Refresh").clicked() {
            view.reload_files();
        }
        add_client_update_button(ui, view);
        let shown = if view.files.rel.as_os_str().is_empty() { "/".to_string() } else { format!("/{}", view.files.rel.display()) };
        ui.monospace(shown);
    });
    if let Some(note) = &view.files.update_note {
        match note {
            Ok(m) => ui.label(m),
            Err(e) => ui.colored_label(ui.visuals().error_fg_color, e),
        };
    }
    ui.separator();
    ui.columns(2, |cols| {
        egui::ScrollArea::vertical().id_salt("files-list").auto_shrink([false, false]).show(&mut cols[0], |ui| {
            if !view.files.rel.as_os_str().is_empty() && ui.selectable_label(false, "..  (up)").clicked() {
                view.files.rel.pop();
                view.files.open = None;
                view.reload_files();
            }
            let mut go: Option<(String, bool)> = None;
            for (name, is_dir, size) in &view.files.entries {
                let selected = view.files.open.as_ref().is_some_and(|(p, _)| p.file_name().is_some_and(|n| n.to_string_lossy() == *name));
                let label = if *is_dir { format!("{name}/") } else { format!("{name}   ({})", human(*size)) };
                if ui.selectable_label(selected, label).clicked() {
                    go = Some((name.clone(), *is_dir));
                }
            }
            if let Some((name, is_dir)) = go {
                if is_dir {
                    view.files.rel.push(&name);
                    view.files.open = None;
                    view.reload_files();
                } else {
                    let path = view.dir.join(&view.files.rel).join(&name);
                    let text = read_text(&path).unwrap_or_else(|e| e);
                    view.files.open = Some((path, text));
                }
            }
        });
        egui::ScrollArea::both().id_salt("files-text").auto_shrink([false, false]).stick_to_bottom(true).show(&mut cols[1], |ui| match &view.files.open {
            None => {
                ui.weak("Pick a text file to read it.");
            }
            Some((path, text)) => {
                ui.strong(path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                ui.add(egui::TextEdit::multiline(&mut text.as_str()).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY));
            }
        });
    });
    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_files_are_read_and_the_tail_of_big_ones() {
        let dir = tempfile::tempdir().unwrap();
        let small = dir.path().join("a.txt");
        std::fs::write(&small, "hello\nworld\n").unwrap();
        assert_eq!(read_text(&small).unwrap(), "hello\nworld\n");
        let bin = dir.path().join("b.dat");
        std::fs::write(&bin, [1u8, 0, 2]).unwrap();
        assert!(read_text(&bin).is_err());
        let big = dir.path().join("server.log");
        std::fs::write(&big, "x".repeat(300 * 1024) + "END").unwrap();
        let t = read_text(&big).unwrap();
        assert!(t.starts_with("... (the last 256.0 KB of 300.0 KB)") && t.ends_with("END"));
    }
}
