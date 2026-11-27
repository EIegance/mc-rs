//! RM-7: the Worlds tab of a remote server (plan sections 3 and 4): the host's worlds (back up now, duplicate, delete, use a new one), its backups
//! (download as a resumable zip, delete). Everything runs on the host's agent (`worlds.*`, `backup.*`, `fs.read` of the backups root); this page only
//! asks and shows. Restore (RM-8, `backup.restore`) works like the local Worlds tab: the world folder of that name is kept as `<name>.before-restore-<time>`;
//! a running server is stopped first (the confirmation says so) and started again afterwards.
//!
//! The state (the last answers, the open confirmation, the running downloads) lives in a thread-local of the UI thread, per (host, server).

use crate::profiles::human;
use crate::remote::jobs::{self, Fetch, Job, Tasks};
use crate::remote::link::HostLink;
use crate::{ERR, OK, WARN};
use eframe::egui::{self, Color32, RichText};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const REFRESH: Duration = Duration::from_secs(5);

enum Confirm {
    DeleteWorld(String),
    DeleteBackup(String),
    /// The backup's file name and the date shown for it.
    Restore(String, String),
}

#[derive(Default)]
struct WorldsUi {
    worlds: Fetch,
    backups: Fetch,
    new_name: String,
    confirm: Option<Confirm>,
    jobs: Vec<Job>,
    tasks: Tasks,
}

thread_local! {
    static STATES: RefCell<HashMap<(u32, String), WorldsUi>> = RefCell::new(HashMap::new());
}

/// The Worlds tab of `server` on `link`.
pub fn page(ui: &mut egui::Ui, link: &Arc<HostLink>, server: &str) {
    STATES.with(|s| {
        let mut all = s.borrow_mut();
        let st = all.entry((link.entry.id, server.to_string())).or_default();
        show(ui, link, server, st);
    });
}

fn poll_tasks(link: &Arc<HostLink>, st: &mut WorldsUi) {
    for (what, v) in st.tasks.poll(link) {
        if what.starts_with("restore") {
            link.note(true, restored_text(&v));
        } else {
            let extra = v["file"].as_str().map(|f| format!(" ({f})")).unwrap_or_default();
            link.note(true, format!("Done: {what}{extra}."));
        }
        st.worlds.invalidate();
        st.backups.invalidate();
    }
}

/// The status line after `backup.restore` (the local Worlds tab says "Restored the world '<w>'.").
fn restored_text(v: &Value) -> String {
    let world = v["world"].as_str().unwrap_or("the world");
    let mut t = format!("Restored the world '{world}'.");
    if let Some(k) = v["kept"].as_str() {
        t.push_str(&format!(" The world that was there is kept as '{k}' (delete it on this page when you do not need it)."));
    }
    if v["started"] == true {
        t.push_str(" The server is starting again.");
    }
    t
}

/// The confirmation text of a restore (the local one: "Restore <file> into the server '<name>'? A world folder with the same name is kept as ...").
fn restore_text(file: &str, date: &str, server: &str, host: &str, running: bool) -> String {
    let mut t = format!("Restore {file} (made {date}) into the server '{server}' on {host}? A world folder with the same name is kept as <name>.before-restore-<time>.");
    if running {
        t.push_str("\n\nThe server is running: it is stopped first (players are disconnected, the world is saved) and started again when the restore is done.");
    }
    t
}

/// A backup file name from the host's list: a bare `*.zip` name (it becomes the save dialog's default and a request argument).
fn plain_backup_file(file: &str) -> bool {
    file.len() > 4 && file.ends_with(".zip") && !file.contains(['/', '\\', '\0', ':']) && !file.starts_with("..")
}

/// `level-name` of the mirrored `server.properties` (the host gets the change through the config mirror within a second).
fn set_level_name(link: &HostLink, server: &str, name: &str) -> Result<(), String> {
    let path = link.cache_dir(server).ok_or("not a plain server name")?.join("server.properties");
    let mut p = match mc_host::props::PropsFile::load(&path) {
        Ok(p) => p,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => mc_host::props::PropsFile::default(),
        Err(e) => return Err(format!("server.properties: {e}")),
    };
    p.set("level-name", name);
    p.save(&path).map_err(|e| e.to_string())
}

fn show(ui: &mut egui::Ui, link: &Arc<HostLink>, server: &str, st: &mut WorldsUi) {
    st.worlds.poll(link, "worlds.list", json!({"server": server}), REFRESH);
    st.backups.poll(link, "backup.list", json!({"server": server}), REFRESH);
    poll_tasks(link, st);
    let running = link.server(server).is_some_and(|s| s.status().alive());
    let online = link.connected();
    let level = st.worlds.get("level_name").as_str().unwrap_or("world").to_string();
    if !online {
        ui.colored_label(WARN, format!("Reconnecting to {}... what is shown is from the last time it answered.", link.entry.name));
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading("Worlds");
            if ui.button("Refresh").clicked() {
                st.worlds.invalidate();
                st.backups.invalidate();
            }
        });
        ui.label(format!("The server runs the world named by level-name: \"{level}\"."));
        if running {
            ui.weak("The server is running: a backup saves first (save-off, save-all) and switches saving on again afterwards. Duplicate and delete need it stopped.");
        }
        if let Some(e) = &st.worlds.error {
            ui.colored_label(ERR, e);
        }
        let worlds: Vec<Value> = st.worlds.get("worlds").as_array().cloned().unwrap_or_default();
        if worlds.is_empty() && st.worlds.value.is_some() {
            ui.weak("No world folder yet (a folder with level.dat). The server makes one at its first start.");
        }
        let mut action: Option<(String, &'static str, Value)> = None;
        egui::Grid::new("remote-worlds").num_columns(6).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
            ui.strong("Folder");
            ui.strong("Size");
            ui.strong("Dimensions");
            ui.strong("");
            ui.strong("");
            ui.strong("");
            ui.end_row();
            for w in &worlds {
                let name = w["name"].as_str().unwrap_or("").to_string();
                ui.horizontal(|ui| {
                    ui.label(&name);
                    if name == level {
                        ui.label(RichText::new("(current)").color(OK));
                    }
                });
                ui.label(format!("{} in {} files", human(w["size"].as_u64().unwrap_or(0)), w["files"].as_u64().unwrap_or(0)));
                let dims: Vec<&str> = w["dims"].as_array().map(|d| d.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
                ui.label(if dims.is_empty() { "overworld".to_string() } else { format!("overworld, {}", dims.join(", ")) });
                if ui.add_enabled(online && !st.tasks.busy_with("back up"), egui::Button::new("Back up now")).on_hover_text("Writes backups/<server>/<world>-<time>.zip on the host (the oldest ones beyond the Host tab's \"keep\" are deleted).").clicked() {
                    action = Some((format!("back up '{name}'"), "backup.now", json!({"server": server, "world": name})));
                }
                if ui.add_enabled(online && !running, egui::Button::new("Duplicate")).on_hover_text("Copies the world folder to \"<name> copy\" on the host.").clicked() {
                    action = Some((format!("duplicate '{name}'"), "worlds.copy", json!({"server": server, "world": name, "new_name": format!("{name} copy")})));
                }
                if ui.add_enabled(online && !running, egui::Button::new("Delete...")).clicked() {
                    st.confirm = Some(Confirm::DeleteWorld(name.clone()));
                }
                ui.end_row();
            }
        });
        if let Some((what, op, args)) = action {
            st.tasks.start(link, &what, op, args);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("New world:");
            ui.add(egui::TextEdit::singleline(&mut st.new_name).hint_text("folder name").desired_width(160.0));
            let name = st.new_name.trim().to_string();
            let valid = mc_host::profiles::valid_world_folder(&name).is_ok();
            if ui
                .add_enabled(valid && name != level, egui::Button::new("Use it from the next start"))
                .on_hover_text("Sets level-name: the server generates a new world of that name at its next start. The old world stays in its folder.")
                .clicked()
            {
                match set_level_name(link, server, &name) {
                    Ok(()) => {
                        link.note(true, format!("level-name is \"{name}\": the host makes that world at its next server start."));
                        st.new_name.clear();
                        st.worlds.invalidate();
                    }
                    Err(e) => link.note(false, format!("Could not set level-name: {e}")),
                }
            }
        });

        ui.add_space(12.0);
        ui.heading("Backups");
        ui.weak(format!("Kept on {} in backups/{server}. The schedule is on the Host tab.", link.entry.name));
        if let Some(e) = &st.backups.error {
            ui.colored_label(ERR, e);
        }
        let backups: Vec<Value> = st.backups.get("backups").as_array().cloned().unwrap_or_default();
        if backups.is_empty() && st.backups.value.is_some() {
            ui.weak("No backups yet.");
        }
        let mut download: Option<(String, u64)> = None;
        egui::Grid::new("remote-backups").num_columns(6).spacing([14.0, 6.0]).striped(true).show(ui, |ui| {
            for b in &backups {
                let file = b["file"].as_str().unwrap_or("").to_string();
                if !plain_backup_file(&file) {
                    continue;
                }
                let size = b["size"].as_u64().unwrap_or(0);
                ui.label(&file);
                ui.label(human(size));
                let date = mc_settings::logtime::LogStamp::from_unix_local(b["mtime"].as_i64().unwrap_or(0)).full();
                ui.label(&date);
                let restore_tip = if running { "Puts this backup's world back. The server is stopped first and started again afterwards." } else { "Puts this backup's world back; the world folder of the same name is kept as <name>.before-restore-<time>." };
                if ui.add_enabled(online && !st.tasks.busy_with("restore"), egui::Button::new("Restore...")).on_hover_text(restore_tip).clicked() {
                    st.confirm = Some(Confirm::Restore(file.clone(), date.clone()));
                }
                if ui.add_enabled(online, egui::Button::new("Download...")).on_hover_text("Saves the zip on this PC. An interrupted download continues from the part that is saved.").clicked() {
                    download = Some((file.clone(), size));
                }
                if ui.add_enabled(online, egui::Button::new("Delete...")).clicked() {
                    st.confirm = Some(Confirm::DeleteBackup(file.clone()));
                }
                ui.end_row();
            }
        });
        if let Some((file, size)) = download {
            if let Some(dest) = crate::ctl::pick().or_else(|| rfd::FileDialog::new().set_title("Save the backup").set_file_name(&file).add_filter("Zip", &["zip"]).save_file()) {
                st.jobs.push(jobs::start_download(link, server, &file, dest, size));
            }
        }

        if !st.jobs.is_empty() {
            ui.add_space(8.0);
            ui.strong("Downloads");
            let mut clear: Option<usize> = None;
            for (i, j) in st.jobs.iter().enumerate() {
                let s = j.state();
                ui.horizontal(|ui| {
                    ui.label(&j.label);
                    match &s.finished {
                        None => {
                            let f = if s.total_bytes == 0 { 0.0 } else { (s.done_bytes as f32 / s.total_bytes as f32).clamp(0.0, 1.0) };
                            ui.add(egui::ProgressBar::new(f).desired_width(180.0).text(format!("{} / {}", human(s.done_bytes), human(s.total_bytes))));
                            if ui.small_button("Cancel").clicked() {
                                j.cancel();
                            }
                        }
                        Some((ok, text)) => {
                            ui.colored_label(if *ok { OK } else { ERR }, text);
                            if ui.small_button("Clear").clicked() {
                                clear = Some(i);
                            }
                        }
                    }
                });
            }
            if let Some(i) = clear {
                st.jobs.remove(i);
            }
        }
        ui.add_space(8.0);
        if !st.tasks.is_empty() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(st.tasks.labels());
            });
        }
    });

    // the confirmations
    if let Some(c) = &st.confirm {
        let (title, text) = match c {
            Confirm::DeleteWorld(w) => ("Delete the world?", format!("Delete the world folder \"{w}\" on {}? It cannot be undone (make a backup first).", link.entry.name)),
            Confirm::DeleteBackup(f) => ("Delete the backup?", format!("Delete {f} on {}?", link.entry.name)),
            Confirm::Restore(f, date) => ("Restore the backup?", restore_text(f, date, server, &link.entry.name, running)),
        };
        let yes_label = if matches!(c, Confirm::Restore(..)) { "Restore" } else { "Delete" };
        let mut decision: Option<bool> = None;
        egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ui.ctx(), |ui| {
            ui.label(text);
            ui.horizontal(|ui| {
                if ui.button(RichText::new(yes_label).color(Color32::LIGHT_RED)).clicked() {
                    decision = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    decision = Some(false);
                }
            });
        });
        if let Some(yes) = decision {
            let c = st.confirm.take();
            if let (true, Some(c)) = (yes, c) {
                match c {
                    Confirm::DeleteWorld(w) => st.tasks.start(link, &format!("delete the world '{w}'"), "worlds.delete", json!({"server": server, "world": w})),
                    Confirm::DeleteBackup(f) => st.tasks.start(link, &format!("delete the backup {f}"), "backup.delete", json!({"server": server, "file": f})),
                    Confirm::Restore(f, _) => {
                        // (read again now: the server may have started or stopped while the question was open)
                        let was_running = link.server(server).is_some_and(|s| s.status().alive());
                        let args = json!({"server": server, "file": f, "stop_first": was_running, "start_after": was_running});
                        st.tasks.start(link, &format!("restore the backup {f}"), "backup.restore", args)
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn backup_file_names_from_the_host_are_bare_zip_names() {
        assert!(super::plain_backup_file("world-20261126-120000.zip"));
        for bad in ["..\\x.zip", "../x.zip", "a/b.zip", "C:x.zip", "x.txt", ".zip", "", "a\0.zip"] {
            assert!(!super::plain_backup_file(bad), "{bad:?}");
        }
    }
}
