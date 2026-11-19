//! The "Profiles" tab: offline profiles with their skin and cape, and the texture packs.

use std::collections::HashMap;
use std::path::Path;

use eframe::egui::{self, ColorImage, RichText, TextureHandle, TextureOptions};

use crate::game::Settings;
use crate::packs::{self, PackInfo};
use crate::profiles::{self, Asset, ProfileStore};
use crate::theme;


/// Scale of the skin figure and of the cape sheet in the previews.
const SKIN_SCALE: f32 = 6.0;
const CAPE_SCALE: f32 = 4.0;

struct Preview {
    tex: TextureHandle,
    /// The size to draw at (texels times the scale).
    size: egui::Vec2,
}

#[derive(Default)]
pub struct ProfilesTab {
    new_name: String,
    rename_to: String,
    message: Option<Result<String, String>>,
    /// Two-step buttons: the first click arms, the second acts.
    confirm_delete_profile: bool,
    confirm_remove_pack: Option<String>,
    /// The profile the previews show, and whether they must be read again.
    view_for: Option<String>,
    skin_view: Option<Preview>,
    cape_view: Option<Preview>,
    /// The installed packs (read when the tab opens and after each change).
    packs: Option<Vec<Result<PackInfo, String>>>,
    icons: HashMap<String, TextureHandle>,
    /// The profile's combined statistics, read when asked (and the profile they are for).
    stats: Option<(String, Result<crate::profile_stats::View, String>)>,
    /// The terrain cache folders (read when the section first shows and after each change), and the armed "delete all".
    cache: Option<Vec<mc_core::lod_cache_admin::CacheEntry>>,
    confirm_delete_cache: bool,
}

impl ProfilesTab {
    /// Draws the tab. Selecting a profile or a pack changes `settings`; the app saves them.
    pub fn show(&mut self, ui: &mut egui::Ui, run: &Path, store: &mut ProfileStore, settings: &mut Settings, client_running: bool) {
        let ctx = ui.ctx().clone();
        if self.packs.is_none() {
            self.reload_packs(run);
        }
        if self.view_for.as_deref() != Some(settings.profile.as_str()) {
            self.reload_previews(&ctx, run, &settings.profile);
        }

        theme::heading(ui, "Profiles");
        ui.label(
            "Offline profiles: the name is the identity. A skin is a 64x32 PNG; a cape is a 64x32 or 22x17 PNG. \
             Skins and capes show in the Rust port only: the Java builds get skins from Mojang's skin server, which \
             this launcher never contacts.",
        );
        if let Some(m) = &self.message {
            match m {
                Ok(s) => ui.colored_label(theme::ok(ui), s),
                Err(e) => ui.colored_label(theme::err(ui), e),
            };
        }
        ui.add_space(4.0);

        // Profile list and new profile.
        ui.horizontal(|ui| {
            ui.label("New profile");
            ui.add(egui::TextEdit::singleline(&mut self.new_name).hint_text("3-16 letters, digits or _").desired_width(180.0));
            if ui.button("Create").clicked() {
                let name = self.new_name.trim().to_string();
                self.message = Some(match store.create(run, &name) {
                    Ok(()) => {
                        select(settings, &name);
                        self.new_name.clear();
                        Ok(format!("Created {name}"))
                    }
                    Err(e) => Err(e),
                });
            }
        });
        ui.add_space(4.0);
        if store.profiles.is_empty() {
            ui.colored_label(theme::warn(ui), "There are no profiles. Create one to play.");
        }
        let names: Vec<String> = store.profiles.iter().map(|p| p.name.clone()).collect();
        ui.horizontal_wrapped(|ui| {
            for name in &names {
                if ui.selectable_label(settings.profile == *name, name.as_str()).clicked() {
                    select(settings, name);
                    self.confirm_delete_profile = false;
                }
            }
        });

        let Some(current) = store.find(&settings.profile).cloned() else {
            ui.add_space(8.0);
            self.show_packs(ui, run, settings);
            return;
        };

        ui.separator();
        ui.heading(&current.name);
        // Rename.
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.rename_to).hint_text("new name").desired_width(180.0));
            if ui.add_enabled(!self.rename_to.trim().is_empty(), egui::Button::new("Rename")).clicked() {
                let new = self.rename_to.trim().to_string();
                self.message = Some(match store.rename(run, &current.name, &new) {
                    Ok(()) => {
                        select(settings, &new);
                        self.rename_to.clear();
                        Ok(format!("Renamed to {new}"))
                    }
                    Err(e) => Err(e),
                });
                self.view_for = None;
            }
        });

        ui.add_space(6.0);
        ui.columns(2, |cols| {
            // Skin.
            let ui = &mut cols[0];
            ui.strong("Skin");
            match &self.skin_view {
                Some(p) => {
                    ui.add(egui::Image::new(&p.tex).fit_to_exact_size(p.size));
                }
                None => {
                    ui.weak("No skin: the default (Steve) is used.");
                }
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Choose skin PNG…").clicked() {
                    if let Some(file) = rfd::FileDialog::new().add_filter("PNG image", &["png"]).pick_file() {
                        self.message = Some(
                            std::fs::read(&file)
                                .map_err(|e| e.to_string())
                                .and_then(|b| store.set_asset(run, &current.name, Asset::Skin, &b))
                                .map(|_| "Skin set.".to_string()),
                        );
                        self.view_for = None;
                    }
                }
                if current.skin && ui.button("Remove skin").clicked() {
                    self.message = Some(store.clear_asset(run, &current.name, Asset::Skin).map(|_| "Skin removed.".to_string()));
                    self.view_for = None;
                }
            });

            // Cape.
            let ui = &mut cols[1];
            ui.strong("Cape");
            match &self.cape_view {
                Some(p) => {
                    ui.add(egui::Image::new(&p.tex).fit_to_exact_size(p.size));
                }
                None => {
                    ui.weak("No cape.");
                }
            }
            ui.horizontal_wrapped(|ui| {
                if ui.button("Choose cape PNG…").clicked() {
                    if let Some(file) = rfd::FileDialog::new().add_filter("PNG image", &["png"]).pick_file() {
                        self.message = Some(
                            std::fs::read(&file)
                                .map_err(|e| e.to_string())
                                .and_then(|b| store.set_asset(run, &current.name, Asset::Cape, &b))
                                .map(|_| "Cape set.".to_string()),
                        );
                        self.view_for = None;
                    }
                }
                if current.cape && ui.button("Remove cape").clicked() {
                    self.message = Some(store.clear_asset(run, &current.name, Asset::Cape).map(|_| "Cape removed.".to_string()));
                    self.view_for = None;
                }
            });
        });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let label = if self.confirm_delete_profile { format!("Really delete {}?", current.name) } else { "Delete profile…".into() };
            if ui.button(RichText::new(label).color(theme::err(ui))).clicked() {
                if self.confirm_delete_profile {
                    self.confirm_delete_profile = false;
                    self.message = Some(store.delete(run, &current.name).map(|_| format!("Deleted {}", current.name)));
                    if let Some(first) = store.profiles.first().map(|p| p.name.clone()) {
                        select(settings, &first);
                    }
                    self.view_for = None;
                } else {
                    self.confirm_delete_profile = true;
                }
            }
            ui.weak("Removes the profile and the launcher's copies of its images.");
        });

        self.show_stats(ui, run, &current.name);
        self.show_packs(ui, run, settings);
        self.show_cache(ui, run, settings, client_running);
    }

    /// The terrain cache the Rust client keeps on disk (`<game folder>/lodcache/<server>/<world>`): sizes, delete one or all, and the age after which the launcher
    /// deletes the ones not opened any more when it starts.
    /// While the Rust client runs the delete buttons are greyed (deleting the open cache leaves holes in the distant terrain until the next join).
    fn show_cache(&mut self, ui: &mut egui::Ui, run: &Path, settings: &mut Settings, client_running: bool) {
        use mc_core::lod_cache_admin as cache;
        let root = cache::cache_root(&run.join("client-rust"));
        theme::heading(ui, "Terrain cache");
        ui.label("The distant terrain the game keeps on disk for each single-player world and server. It is built again when it is needed.");
        if self.cache.is_none() {
            self.cache = Some(cache::list(&root));
        }
        let entries = self.cache.clone().unwrap_or_default();
        let now = std::time::SystemTime::now();
        let mut deleted: Option<Result<String, String>> = None;
        egui::Grid::new("terrain-cache").striped(true).show(ui, |ui| {
            for e in &entries {
                ui.label(if e.server == "local" { "Single player" } else { e.server.as_str() });
                ui.label(&e.world);
                ui.label(cache::human(e.bytes));
                ui.label(ago(now, e.used));
                if ui.add_enabled(!client_running, egui::Button::new("Delete")).on_disabled_hover_text("Close the game first").clicked() {
                    deleted = Some(cache::delete_entry(&root, e).map(|_| format!("Deleted {}", e.world)).map_err(|err| err.to_string()));
                }
                ui.end_row();
            }
        });
        if entries.is_empty() {
            ui.weak("Nothing is cached.");
        }
        ui.horizontal(|ui| {
            ui.label(format!("Total: {}", cache::human(entries.iter().map(|e| e.bytes).sum())));
            let label = if self.confirm_delete_cache { "Really delete all?" } else { "Delete all" };
            if ui.add_enabled(!entries.is_empty() && !client_running, egui::Button::new(RichText::new(label).color(theme::err(ui)))).on_disabled_hover_text(if client_running { "Close the game first" } else { "Nothing is cached." }).clicked() {
                if self.confirm_delete_cache {
                    self.confirm_delete_cache = false;
                    deleted = Some(cache::delete_all(&root).map(|n| format!("Deleted {n} cached worlds")).map_err(|err| err.to_string()));
                } else {
                    self.confirm_delete_cache = true;
                }
            }
            if ui.button("Refresh").clicked() {
                self.cache = None;
            }
        });
        ui.horizontal(|ui| {
            ui.label("Delete cache not used for");
            ui.add(egui::DragValue::new(&mut settings.lod_cache_prune_days).range(0..=3650).custom_formatter(|v, _| if v == 0.0 { "never".to_string() } else { format!("{v:.0} days") }));
            ui.label("when the launcher starts");
        });
        if let Some(r) = deleted {
            self.message = Some(r);
            self.cache = None;
        }
    }

    /// The profile's statistics over every world and server, creative mode left out.
    fn show_stats(&mut self, ui: &mut egui::Ui, run: &Path, profile: &str) {
        theme::heading(ui, "Statistics");
        ui.label(
            "What this profile did in the Rust client across all worlds and servers, play time included, with everything done in creative \
             mode left out. (The game's own Statistics screen shows the world or server you are in, as in vanilla.)",
        );
        let shown = self.stats.as_ref().is_some_and(|(p, _)| p == profile);
        if ui.button(if shown { "Refresh" } else { "Show statistics" }).clicked() {
            let layout = crate::game::Layout { root: run.parent().unwrap_or(run).to_path_buf() };
            self.stats = Some((profile.to_string(), crate::profile_stats::load(&layout, profile)));
        }
        let Some((p, view)) = &self.stats else { return };
        if p != profile {
            return;
        }
        match view {
            Err(e) => {
                ui.colored_label(theme::warn(ui), e);
            }
            Ok(v) => {
                if v.files == 0 {
                    ui.weak("Nothing recorded yet: play the Rust client with this profile.");
                }
                egui::CollapsingHeader::new("General").default_open(true).show(ui, |ui| {
                    egui::Grid::new("profile-stats-general").striped(true).show(ui, |ui| {
                        for r in &v.general {
                            ui.label(&r.label);
                            ui.label(&r.value);
                            ui.end_row();
                        }
                    });
                });
                let taken = v.achievements.iter().filter(|a| a.1).count();
                egui::CollapsingHeader::new(format!("Achievements ({taken} of {})", v.achievements.len())).show(ui, |ui| {
                    for (name, got) in &v.achievements {
                        ui.label(if *got { RichText::new(format!("\u{2714} {name}")).color(theme::ok(ui)) } else { RichText::new(format!("   {name}")).weak() });
                    }
                });
                for (title, rows) in [("Blocks mined", &v.blocks), ("Items used", &v.items)] {
                    egui::CollapsingHeader::new(format!("{title} ({})", rows.len())).show(ui, |ui| {
                        egui::Grid::new(title).striped(true).show(ui, |ui| {
                            for r in rows.iter().take(40) {
                                ui.label(&r.label);
                                ui.label(&r.value);
                                ui.end_row();
                            }
                        });
                    });
                }
            }
        }
    }

    fn show_packs(&mut self, ui: &mut egui::Ui, run: &Path, settings: &mut Settings) {
        theme::heading(ui, "Texture packs");
        ui.label(
            "1.6.4 resource packs: a .zip or a folder with pack.mcmeta and assets/. Old 1.5 texture packs are refused. \
             The launcher keeps a copy; the Rust port reads it, the Java builds get it copied into their resourcepacks/ folder.",
        );
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            if ui.button("Add pack .zip…").clicked() {
                if let Some(file) = rfd::FileDialog::new().add_filter("Resource pack", &["zip"]).pick_file() {
                    self.add_pack(run, &file);
                }
            }
            if ui.button("Add pack folder…").clicked() {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.add_pack(run, &dir);
                }
            }
        });

        let none_selected = settings.texture_pack.is_none();
        if ui.radio(none_selected, "None (default textures)").clicked() {
            settings.texture_pack = None;
        }
        let packs = self.packs.clone().unwrap_or_default();
        for entry in &packs {
            match entry {
                Ok(info) => {
                    ui.horizontal(|ui| {
                        if let Some(tex) = self.icon(&ctx, info) {
                            ui.add(egui::Image::new(&tex).fit_to_exact_size(egui::vec2(32.0, 32.0)));
                        } else {
                            ui.add_space(36.0);
                        }
                        let selected = settings.texture_pack.as_deref() == Some(info.name.as_str());
                        if ui.radio(selected, &info.name).clicked() {
                            settings.texture_pack = Some(info.name.clone());
                        }
                        ui.weak(&info.description);
                        let confirming = self.confirm_remove_pack.as_deref() == Some(info.name.as_str());
                        let label = if confirming { "Really remove?" } else { "Remove" };
                        if ui.small_button(label).clicked() {
                            if confirming {
                                self.confirm_remove_pack = None;
                                match packs::remove(run, &info.name) {
                                    Ok(()) => {
                                        if selected {
                                            settings.texture_pack = None;
                                        }
                                        self.message = Some(Ok(format!("Removed {}", info.name)));
                                        self.reload_packs(run);
                                    }
                                    Err(e) => self.message = Some(Err(e)),
                                }
                            } else {
                                self.confirm_remove_pack = Some(info.name.clone());
                            }
                        }
                    });
                }
                Err(e) => {
                    ui.colored_label(theme::warn(ui), e);
                }
            }
        }
        if packs.is_empty() {
            ui.weak("No texture packs installed.");
        }
    }

    fn add_pack(&mut self, run: &Path, src: &Path) {
        self.message = Some(packs::import(run, src).map(|name| format!("Added {name}")));
        self.reload_packs(run);
    }

    fn reload_packs(&mut self, run: &Path) {
        self.packs = Some(packs::list(run).into_iter().collect());
        self.icons.clear();
    }

    /// The icon of a pack as a texture (decoded once, kept).
    fn icon(&mut self, ctx: &egui::Context, info: &PackInfo) -> Option<TextureHandle> {
        if let Some(t) = self.icons.get(&info.name) {
            return Some(t.clone());
        }
        let bytes = info.icon.as_ref()?;
        let (w, h, rgba) = profiles::png_rgba(bytes).ok()?;
        let img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        let tex = ctx.load_texture(format!("pack-icon:{}", info.name), img, TextureOptions::NEAREST);
        self.icons.insert(info.name.clone(), tex.clone());
        Some(tex)
    }

    fn reload_previews(&mut self, ctx: &egui::Context, run: &Path, name: &str) {
        self.view_for = Some(name.to_string());
        self.skin_view = profiles::asset_path(run, name, Asset::Skin).and_then(|p| std::fs::read(p).ok()).and_then(|bytes| {
            let (w, _h, rgba) = profiles::png_rgba(&bytes).ok()?;
            let front = profiles::skin_front(w, &rgba);
            let img = ColorImage::from_rgba_unmultiplied([16, 32], &front);
            let tex = ctx.load_texture(format!("skin:{name}"), img, TextureOptions::NEAREST);
            Some(Preview { tex, size: egui::vec2(16.0 * SKIN_SCALE, 32.0 * SKIN_SCALE) })
        });
        self.cape_view = profiles::asset_path(run, name, Asset::Cape).and_then(|p| std::fs::read(p).ok()).and_then(|bytes| {
            let (w, _h, rgba) = profiles::png_rgba(&bytes).ok()?;
            // The cape box's UV area is the top-left 22x17 of the sheet, in either size.
            let mut sheet = vec![0u8; 22 * 17 * 4];
            for y in 0..17usize {
                for x in 0..22usize {
                    let si = (y * w as usize + x) * 4;
                    let di = (y * 22 + x) * 4;
                    if si + 4 <= rgba.len() {
                        sheet[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                    }
                }
            }
            let img = ColorImage::from_rgba_unmultiplied([22, 17], &sheet);
            let tex = ctx.load_texture(format!("cape:{name}"), img, TextureOptions::NEAREST);
            Some(Preview { tex, size: egui::vec2(22.0 * CAPE_SCALE, 17.0 * CAPE_SCALE) })
        });
    }
}

/// Makes `name` the selected profile: the username is the profile's name.
fn select(settings: &mut Settings, name: &str) {
    settings.profile = name.to_string();
    settings.username = name.to_string();
}

/// "today", "1 day ago", "12 days ago".
fn ago(now: std::time::SystemTime, then: std::time::SystemTime) -> String {
    let days = now.duration_since(then).map_or(0, |d| d.as_secs() / 86_400);
    match days {
        0 => "today".to_string(),
        1 => "1 day ago".to_string(),
        n => format!("{n} days ago"),
    }
}
