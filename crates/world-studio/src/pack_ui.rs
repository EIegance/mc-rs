//! Packs in the Studio (WG-F5): "Export pack ..." writes the draft, its custom biomes and a preview of the 2D map into a `.mcwg` file; "Import
//! pack ..." reads one, shows what it would change (new / remapped biomes, the differences to the draft) and then loads it into the editor as one
//! undoable step. The pack format and its checks are `mc_worldgen_config::pack`; this file is the windows around it.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText};
use mc_worldgen_config::pack::{self, ImportPlan, Pack, PackMeta};
use mc_worldgen_config::{BiomeRegistry, WorldgenConfig};

use crate::map_ui::MapView;

/// The longest side of the preview picture in a pack (px).
pub const PREVIEW_SIDE: usize = 512;

/// What the windows ask the app to do.
pub enum Outcome {
    None,
    /// Show this in the status line (ok, text).
    Message(bool, String),
    /// Put this config (an imported pack, its biome ids mapped) into the editor; the text is for the status line.
    Load(Box<WorldgenConfig>, String),
}

#[derive(Default)]
pub enum PackUi {
    #[default]
    Idle,
    Export(Box<ExportForm>),
    Import(Box<ImportView>),
    /// A pack that was refused: (file, the reason).
    Refused(String, String),
}

pub struct ExportForm {
    pub meta: PackMeta,
    pub with_preview: bool,
    error: Option<String>,
}

pub struct ImportView {
    path: PathBuf,
    pack: Pack,
    plan: ImportPlan,
    lines: Vec<String>,
    preview: Option<egui::TextureHandle>,
    /// The editor holds a world (or a server): "Apply to this world" follows.
    for_world: bool,
}

impl PackUi {
    /// Open the export window; `author` is what was typed last time.
    pub fn start_export(&mut self, cfg: &WorldgenConfig, author: &str) {
        let meta = PackMeta { name: cfg.name.clone(), author: author.to_string(), description: String::new() };
        *self = PackUi::Export(Box::new(ExportForm { meta, with_preview: true, error: None }));
    }

    /// Read `path` and open the summary (or the refusal). `world`: the biome registry of the opened world, if the editor holds one.
    pub fn start_import(&mut self, ctx: &egui::Context, path: &Path, world: Option<BiomeRegistry>, current: &WorldgenConfig) {
        let for_world = world.is_some();
        let registry = world.unwrap_or_else(BiomeRegistry::vanilla);
        let shown = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let result = pack::read_pack_file(path).and_then(|p| plan_with(p, &registry));
        *self = match result {
            Ok((pack, plan)) => {
                let lines = pack::summary_lines(&pack, &plan, Some(current));
                let preview = pack.preview.as_deref().and_then(decode_preview).map(|img| ctx.load_texture("pack-preview", img, egui::TextureOptions::LINEAR));
                PackUi::Import(Box::new(ImportView { path: path.to_path_buf(), pack, plan, lines, preview, for_world }))
            }
            Err(e) => PackUi::Refused(shown, e.to_string()),
        };
    }

    pub fn is_open(&self) -> bool {
        !matches!(self, PackUi::Idle)
    }

    /// The window of the moment. `valid`: the draft has no problems (an export needs that). `map`: the preview's source.
    pub fn show(&mut self, ctx: &egui::Context, cfg: &WorldgenConfig, valid: bool, map: &MapView) -> Outcome {
        let mut close = false;
        let mut outcome = Outcome::None;
        match self {
            PackUi::Idle => {}
            PackUi::Refused(file, reason) => {
                egui::Window::new("Pack not imported").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.set_max_width(520.0);
                    ui.label(RichText::new(format!("{file} was refused:")).strong());
                    egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                        ui.label(reason.as_str());
                    });
                    ui.label(RichText::new("Nothing was changed.").weak());
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            }
            PackUi::Export(form) => {
                let mut export = false;
                egui::Window::new("Export pack").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.set_width(440.0);
                    egui::Grid::new("export-grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                        ui.label("Name");
                        ui.add(egui::TextEdit::singleline(&mut form.meta.name).desired_width(320.0).char_limit(pack::MAX_NAME));
                        ui.end_row();
                        ui.label("Author");
                        ui.add(egui::TextEdit::singleline(&mut form.meta.author).desired_width(320.0).char_limit(pack::MAX_AUTHOR));
                        ui.end_row();
                        ui.label("Description");
                        ui.add(egui::TextEdit::multiline(&mut form.meta.description).desired_width(320.0).desired_rows(3).char_limit(pack::MAX_DESCRIPTION));
                        ui.end_row();
                    });
                    ui.checkbox(&mut form.with_preview, "Include a picture of the map").on_hover_text("The 2D map as it is now, shrunk to 512 px, shown to whoever imports the pack");
                    let biomes = cfg.gen.band_biomes.len();
                    ui.label(RichText::new(format!("The pack holds the config (hash {}) and {biomes} custom biome{}.", cfg.content_hash(), if biomes == 1 { "" } else { "s" })).weak());
                    if !valid {
                        ui.colored_label(ui.visuals().error_fg_color, "The config has problems: fix them first, a pack with problems would not load.");
                    }
                    if let Some(e) = &form.error {
                        ui.colored_label(ui.visuals().error_fg_color, e.as_str());
                    }
                    ui.horizontal(|ui| {
                        if ui.add_enabled(valid, egui::Button::new("Export ...")).clicked() {
                            export = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                });
                if export {
                    let stem: String = form.meta.name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
                    let dialog = rfd::FileDialog::new().set_title("Export the pack").add_filter("World gen pack", &[pack::EXTENSION]).set_file_name(format!("{stem}.{}", pack::EXTENSION));
                    if let Some(path) = dialog.save_file() {
                        let preview = form.with_preview.then(|| map.snapshot_rgba()).flatten().and_then(|(w, h, rgba)| encode_preview(w, h, &rgba, PREVIEW_SIDE));
                        let created_by = format!("World Studio {}", crate::VERSION);
                        match pack::write_pack_file(&path, cfg, &form.meta, &created_by, preview.as_deref()) {
                            Ok(()) => {
                                outcome = Outcome::Message(true, format!("Exported the pack {} (hash {}).", path.display(), cfg.content_hash()));
                                close = true;
                            }
                            Err(e) => form.error = Some(e.to_string()),
                        }
                    }
                }
            }
            PackUi::Import(view) => {
                let mut load = false;
                egui::Window::new("Import pack").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.set_width(560.0);
                    ui.horizontal_top(|ui| {
                        if let Some(tex) = &view.preview {
                            let size = tex.size_vec2();
                            let scale = (150.0 / size.x.max(size.y)).min(1.0);
                            ui.image((tex.id(), size * scale));
                        }
                        ui.vertical(|ui| {
                            egui::ScrollArea::vertical().max_height(420.0).auto_shrink([false, true]).show(ui, |ui| {
                                for (i, line) in view.lines.iter().enumerate() {
                                    if i == 0 {
                                        ui.label(RichText::new(line.as_str()).strong());
                                    } else if line.starts_with("Note:") {
                                        ui.label(RichText::new(line.as_str()).color(ui.visuals().warn_fg_color));
                                    } else {
                                        ui.label(line.as_str());
                                    }
                                }
                            });
                        });
                    });
                    ui.separator();
                    ui.label(
                        RichText::new(if view.for_world {
                            "Loading puts the pack's config into the editor as one step you can undo. Then \"Apply to this world\" makes it a new version of the world (with its usual checks); the new biomes get the ids listed above."
                        } else {
                            "Loading puts the pack's config into the editor as one step you can undo."
                        })
                        .color(Color32::from_gray(150)),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Load into the editor").clicked() {
                            load = true;
                        }
                        if ui.button("Cancel").clicked() {
                            close = true;
                        }
                    });
                });
                if load {
                    let n = view.plan.biomes.len();
                    let text = format!("Imported the pack \"{}\" ({} custom biome{}, hash {}) from {}. Undo brings the draft back.", view.pack.manifest.name, n, if n == 1 { "" } else { "s" }, view.plan.config.content_hash(), view.path.display());
                    outcome = Outcome::Load(Box::new(view.plan.config.clone()), text);
                    close = true;
                }
            }
        }
        if close {
            *self = PackUi::Idle;
        }
        outcome
    }
}

fn plan_with(pack: Pack, registry: &BiomeRegistry) -> Result<(Pack, ImportPlan), pack::PackError> {
    let plan = pack::plan_import(&pack, registry)?;
    Ok((pack, plan))
}

/// The picture shrunk by whole steps so its longer side is at most `max_side`, as PNG bytes (RGBA8). Same input, same bytes.
pub fn encode_preview(w: usize, h: usize, rgba: &[u8], max_side: usize) -> Option<Vec<u8>> {
    if w == 0 || h == 0 || rgba.len() != w * h * 4 {
        return None;
    }
    let step = w.max(h).div_ceil(max_side).max(1);
    let (ow, oh) = (w / step, h / step);
    if ow == 0 || oh == 0 {
        return None;
    }
    // a box average of step x step pixels
    let mut out = Vec::with_capacity(ow * oh * 4);
    for y in 0..oh {
        for x in 0..ow {
            let mut sum = [0u32; 4];
            for dy in 0..step {
                for dx in 0..step {
                    let i = ((y * step + dy) * w + x * step + dx) * 4;
                    for (s, v) in sum.iter_mut().zip(&rgba[i..i + 4]) {
                        *s += *v as u32;
                    }
                }
            }
            let n = (step * step) as u32;
            out.extend(sum.iter().map(|s| (s / n) as u8));
        }
    }
    let mut bytes = Vec::new();
    let mut enc = png::Encoder::new(&mut bytes, ow as u32, oh as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().ok()?;
    writer.write_image_data(&out).ok()?;
    writer.finish().ok()?;
    Some(bytes)
}

/// A pack's preview as an egui image; `None` for anything that is not a plain, small PNG.
fn decode_preview(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16 | png::Transformations::ALPHA);
    let mut reader = dec.read_info().ok()?;
    let size = reader.output_buffer_size()?;
    if size > 8 << 20 {
        return None;
    }
    let mut buf = vec![0; size];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => buf.get(..w * h * 4)?.to_vec(),
        png::ColorType::GrayscaleAlpha => buf.get(..w * h * 2)?.chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return None,
    };
    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_is_shrunk_to_the_side_and_is_deterministic() {
        let (w, h) = (1200, 800);
        let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i % 251) as u8).collect();
        let a = encode_preview(w, h, &rgba, 512).unwrap();
        assert_eq!(a, encode_preview(w, h, &rgba, 512).unwrap());
        let img = decode_preview(&a).unwrap();
        assert_eq!(img.size, [400, 266], "a step of 3");
        // the pack module accepts it as a preview
        let cfg = WorldgenConfig::vanilla();
        let bytes = pack::write_pack(&cfg, &PackMeta { name: "x".into(), ..PackMeta::default() }, "t", Some(&a)).unwrap();
        assert_eq!(pack::read_pack(&bytes).unwrap().preview.as_deref(), Some(a.as_slice()));
    }

    #[test]
    fn a_small_picture_stays_and_bad_input_is_none() {
        let rgba = vec![200u8; 8 * 4 * 4];
        let png = encode_preview(8, 4, &rgba, 512).unwrap();
        assert_eq!(decode_preview(&png).unwrap().size, [8, 4]);
        assert!(encode_preview(0, 4, &[], 512).is_none());
        assert!(encode_preview(8, 4, &rgba[..10], 512).is_none());
        assert!(decode_preview(b"not a png").is_none());
    }

    #[test]
    fn the_import_summary_of_a_pack_file_and_a_refusal() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("t.mcwg");
        let cfg = mc_worldgen_config::preset("tall-mountains").unwrap();
        pack::write_pack_file(&file, &cfg, &PackMeta { name: "Tall".into(), author: "Me".into(), ..PackMeta::default() }, "t", None).unwrap();
        let mut world = BiomeRegistry::vanilla();
        world.ensure("other", 40).unwrap();
        let (p, plan) = pack::read_pack_file(&file).and_then(|p| plan_with(p, &world)).unwrap();
        let text = pack::summary_lines(&p, &plan, Some(&WorldgenConfig::vanilla())).join("\n");
        assert!(text.contains("by Me") && text.contains("id 40 -> 42"), "{text}");
        std::fs::write(dir.path().join("bad.mcwg"), b"junk").unwrap();
        assert!(pack::read_pack_file(&dir.path().join("bad.mcwg")).is_err());
    }
}
