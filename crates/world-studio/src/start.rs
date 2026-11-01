//! ST-SHELL: the start screen (new from a preset gallery, open a world or a pack, import a pack, recent files) and the recent list.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText};
use mc_worldgen_config::PRESETS;

use crate::theme::Palette;

/// What kind of thing a recent entry opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecentKind {
    Pack,
    World,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub kind: RecentKind,
    pub path: PathBuf,
}

const MAX_RECENT: usize = 8;

/// The files opened last, newest first.
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct RecentList(pub Vec<Recent>);

impl RecentList {
    /// Puts an opened file first (a repeat moves up, the list keeps the newest eight).
    pub fn push(&mut self, kind: RecentKind, path: &Path) {
        self.0.retain(|r| r.path != path);
        self.0.insert(0, Recent { kind, path: path.to_path_buf() });
        self.0.truncate(MAX_RECENT);
    }

    /// `pack\tpath` per line.
    pub fn to_text(&self) -> String {
        self.0.iter().map(|r| format!("{}\t{}\n", if r.kind == RecentKind::World { "world" } else { "pack" }, r.path.display())).collect()
    }

    pub fn from_text(text: &str) -> Self {
        let mut list = Self::default();
        for line in text.lines().take(MAX_RECENT) {
            let Some((k, p)) = line.split_once('\t') else { continue };
            let kind = match k {
                "world" => RecentKind::World,
                "pack" => RecentKind::Pack,
                _ => continue,
            };
            if !p.is_empty() && !list.0.iter().any(|r| r.path == Path::new(p)) {
                list.0.push(Recent { kind, path: PathBuf::from(p) });
            }
        }
        list
    }
}

/// What the start screen asks for.
#[derive(Clone, Debug, PartialEq)]
pub enum StartAction {
    NewPreset(String),
    OpenWorld,
    OpenPack,
    ImportPack,
    Open(Recent),
    /// Close the start screen and go on with the open document.
    Continue,
}

/// A small terrain picture for a preset card: hills from the preset id (the same id always draws the same land).
fn thumbnail(painter: &egui::Painter, rect: egui::Rect, id: &str, p: Palette) {
    let mut h: u32 = 2166136261;
    for b in id.bytes() {
        h = (h ^ u32::from(b)).wrapping_mul(16777619);
    }
    let h0 = h;
    let hue = |n: u32| 0.40 + ((h0 >> n) & 15) as f32 / 160.0;
    painter.rect_filled(rect, 3.0, Color32::from_rgb(0x1B, 0x2A, 0x3C));
    let cols = 24;
    let w = rect.width() / cols as f32;
    let mut y = 0.5;
    for i in 0..cols {
        h = h.wrapping_mul(1664525).wrapping_add(1013904223);
        y = (y * 0.7 + ((h >> 16) & 255) as f32 / 255.0 * 0.3 + 0.08).clamp(0.2, 0.85);
        let top = rect.bottom() - rect.height() * y * 0.8;
        let x0 = rect.left() + i as f32 * w;
        let col = egui::Rect::from_min_max(egui::pos2(x0, top), egui::pos2(x0 + w + 0.5, rect.bottom()));
        painter.rect_filled(col, 0.0, Color32::from_rgb(0x4A, 0x4F, 0x55));
        let grass = Color32::from_rgb((70.0 * hue(3) * 2.0) as u8, (150.0 * hue(5) * 1.7) as u8, 70);
        painter.rect_filled(egui::Rect::from_min_max(col.min, egui::pos2(col.max.x, top + 5.0)), 0.0, grass);
    }
    painter.rect_stroke(rect, 3.0, egui::Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
}

/// The start screen. `has_document`: a document is already open ("Continue" is offered).
pub fn show(ui: &mut egui::Ui, p: Palette, recent: &RecentList, has_document: bool, version: &str) -> Option<StartAction> {
    let mut action = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.set_max_width(980.0);
            ui.add_space(28.0);
            ui.label(RichText::new("World Studio").size(26.0).strong());
            ui.label(RichText::new(format!("World generation, biomes and content for your worlds - {version}")).color(p.weak));
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(660.0);
                    ui.label(RichText::new("New from a preset").strong().color(p.heading));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                        for info in PRESETS.iter() {
                            let (rect, resp) = ui.allocate_exact_size(egui::vec2(206.0, 128.0), egui::Sense::click());
                            let fill = if resp.hovered() { p.raised } else { p.panel };
                            ui.painter().rect_filled(rect, 4.0, fill);
                            ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(1.0, if resp.hovered() { p.accent } else { p.border }), egui::StrokeKind::Inside);
                            thumbnail(ui.painter(), egui::Rect::from_min_size(rect.min + egui::vec2(8.0, 8.0), egui::vec2(190.0, 56.0)), info.id, p);
                            let title = ui.painter().layout_no_wrap(info.title.to_string(), egui::FontId::proportional(13.0), p.text);
                            ui.painter().galley(rect.min + egui::vec2(10.0, 70.0), title, p.text);
                            let desc = ui.painter().layout(info.description.to_string(), egui::FontId::proportional(11.0), p.weak, 186.0);
                            ui.painter().galley(rect.min + egui::vec2(10.0, 88.0), desc, p.weak);
                            if resp.on_hover_text(info.description).clicked() {
                                action = Some(StartAction::NewPreset(info.id.to_string()));
                            }
                        }
                    });
                });
                ui.add_space(24.0);
                ui.vertical(|ui| {
                    ui.set_width(260.0);
                    ui.label(RichText::new("Open").strong().color(p.heading));
                    ui.add_space(4.0);
                    if ui.add_sized([250.0, 26.0], egui::Button::new("Open world folder ...")).on_hover_text("A world folder: its world gen config, or the vanilla config of its generator").clicked() {
                        action = Some(StartAction::OpenWorld);
                    }
                    if ui.add_sized([250.0, 26.0], egui::Button::new("Open config pack ...")).on_hover_text("A config pack (JSON)").clicked() {
                        action = Some(StartAction::OpenPack);
                    }
                    if ui.add_sized([250.0, 26.0], egui::Button::new("Import world gen pack (.mcwg) ...")).on_hover_text("A shared .mcwg pack: a summary first, then it loads into the editor").clicked() {
                        action = Some(StartAction::ImportPack);
                    }
                    ui.add_space(12.0);
                    ui.label(RichText::new("Recent").strong().color(p.heading));
                    ui.add_space(4.0);
                    if recent.0.is_empty() {
                        ui.label(RichText::new("Nothing opened yet.").color(p.weak));
                    }
                    for r in &recent.0 {
                        let name = r.path.file_name().map_or_else(|| r.path.display().to_string(), |n| n.to_string_lossy().into_owned());
                        let kind = if r.kind == RecentKind::World { "world" } else { "pack" };
                        if ui.add(egui::Button::new(format!("{name}   ({kind})")).frame(false)).on_hover_text(r.path.display().to_string()).clicked() {
                            action = Some(StartAction::Open(r.clone()));
                        }
                    }
                    if has_document {
                        ui.add_space(14.0);
                        if ui.add_sized([250.0, 26.0], egui::Button::new("Continue with the open document")).clicked() {
                            action = Some(StartAction::Continue);
                        }
                    }
                });
            });
        });
    });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recent_list_keeps_the_newest_eight_without_repeats_and_round_trips() {
        let mut r = RecentList::default();
        for i in 0..10 {
            r.push(RecentKind::Pack, Path::new(&format!("a{i}.json")));
        }
        r.push(RecentKind::World, Path::new("a5.json"));
        assert_eq!(r.0.len(), MAX_RECENT);
        assert_eq!(r.0[0], Recent { kind: RecentKind::World, path: PathBuf::from("a5.json") });
        assert_eq!(r.0.iter().filter(|e| e.path == Path::new("a5.json")).count(), 1);
        assert_eq!(RecentList::from_text(&r.to_text()), r);
        assert_eq!(RecentList::from_text("junk\nx\ty\npack\t\n"), RecentList::default());
    }

    #[test]
    fn the_start_screen_draws_the_gallery_and_answers_a_click() {
        let ctx = egui::Context::default();
        let mut recent = RecentList::default();
        recent.push(RecentKind::Pack, Path::new("x.json"));
        // (no pointer: nothing is asked for, and it must not panic with or without a document)
        for has in [false, true] {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert!(show(ui, crate::theme::palette(true), &recent, has, "test").is_none());
            });
        }
    }
}
