//! The windows of part export and import (`.mcpart`, `parts.rs`): "Export parts ..." (a tree of everything the pack holds, with what each pick
//! needs ticked for you), "Import parts ..." (what the file holds, what would happen to it, the pieces to tick) and the result of an import with its
//! Undo. The editors ask for an export with [`request`] (`Export ...` next to an item); the app polls [`take_request`] once a frame.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use egui::{self, RichText};
use serde_json::Value;

use crate::parts::{self, Entry, ExportMeta, ItemRef, Kind, Names, Part, Plan, Target};

/// What the buttons around the app ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// The export window, with these items ticked.
    Export(Vec<ItemRef>),
    /// Pick a file and open the import window.
    Import,
    /// Open this file in the import window (a file dropped on the window).
    ImportFile(PathBuf),
}

const KEY: &str = "studio-parts-request";

/// Asks the app for a part window (any page, any frame).
pub fn request(ctx: &egui::Context, r: Request) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(KEY), r));
    ctx.request_repaint();
}

/// The request of the moment, once.
pub fn take_request(ctx: &egui::Context) -> Option<Request> {
    let id = egui::Id::new(KEY);
    ctx.data_mut(|d| {
        let r = d.get_temp::<Request>(id);
        if r.is_some() {
            d.remove_temp::<Request>(id);
        }
        r
    })
}

/// An "Export ..." button for one item of an editor (a biome, a formation, a structure ...): opens the export window with it ticked.
pub fn export_button(ui: &mut egui::Ui, kind: Kind, name: &str) {
    if ui.button("Export ...").on_hover_text(format!("Write this {} (and what it needs) into a .mcpart file to import into another pack", kind.singular())).clicked() {
        request(ui.ctx(), Request::Export(vec![ItemRef::new(kind, name)]));
    }
}

/// What the windows read of the open pack each frame.
pub struct Env<'a> {
    pub doc: &'a Value,
    pub hash: &'a str,
    pub reg: &'a [(String, i32)],
    pub pack_id: &'a str,
    pub names: Names,
    pub read_only: bool,
}

/// What a window asks the app to do.
pub enum Outcome {
    None,
    Message(bool, String),
    /// Apply this plan (the part's name for the messages).
    Apply(Box<Plan>, String),
    /// Take the last import back.
    Undo,
}

#[derive(Default)]
pub struct PartsUi {
    state: State,
    /// The last import: its summary (shown until closed) and whether it can still be undone.
    pub done: Option<Done>,
    /// What the last import added, for "Undo this import".
    pub undo: Option<UndoInfo>,
    /// What the last import left out or found wrong (the Problems list shows them).
    pub problems: Vec<String>,
}

/// What an import added to the pages, so one button takes it all back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UndoInfo {
    /// The editor's undo steps before the import, and whether the import made one.
    pub steps_before: usize,
    pub doc_step: bool,
    pub entities: Vec<String>,
    pub textures: Vec<String>,
    pub structures: Vec<String>,
    pub loot: Vec<String>,
    pub rules: usize,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    Export(Box<ExportView>),
    Import(Box<ImportView>),
    Refused(String, String),
}

/// The summary window of an import.
pub struct Done {
    pub part: String,
    pub lines: Vec<String>,
    pub problems: Vec<String>,
    pub undoable: bool,
}

struct ExportView {
    cat: Vec<Entry>,
    picked: BTreeSet<ItemRef>,
    /// Needs the person unticked: they stay out of the file.
    excluded: BTreeSet<ItemRef>,
    meta: ExportMeta,
    error: Option<String>,
}

struct ImportView {
    path: PathBuf,
    part: Part,
    ticked: BTreeSet<ItemRef>,
    tree_biome: Option<String>,
    plan: Option<(Vec<ItemRef>, Option<String>, String, Plan)>,
}

impl PartsUi {
    pub fn is_open(&self) -> bool {
        !matches!(self.state, State::Idle) || self.done.is_some()
    }

    /// Opens the export window over a catalogue of the open pack, `picked` ticked.
    pub fn start_export(&mut self, cat: Vec<Entry>, picked: &[ItemRef], name: &str, author: &str) {
        let picked: BTreeSet<ItemRef> = picked.iter().filter(|p| cat.iter().any(|e| e.item.kind == p.kind && e.item.name == p.name)).cloned().collect();
        let name = match picked.iter().next().and_then(|p| cat.iter().find(|e| e.item.item_ref() == *p)) {
            Some(e) if picked.len() == 1 => e.item.label.split(" (").next().unwrap_or(name).to_string(),
            _ => name.to_string(),
        };
        let meta = ExportMeta { name, author: author.to_string(), description: String::new(), studio: format!("World Studio {}", crate::VERSION), rows: true };
        self.state = State::Export(Box::new(ExportView { cat, picked, excluded: BTreeSet::new(), meta, error: None }));
    }

    /// Reads `path` and opens the import window (or the refusal).
    pub fn start_import(&mut self, path: &Path) {
        let shown = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let result = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display())).and_then(|m| {
            if m.len() > parts::MAX_PART_BYTES {
                Err(format!("the file is {} bytes (the limit is {})", m.len(), parts::MAX_PART_BYTES))
            } else {
                std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
            }
        });
        self.state = match result.and_then(|b| parts::read(&b).map_err(|e| e.to_string())) {
            Ok(part) => {
                let ticked = part.items.iter().filter(|i| !part.items.iter().any(|o| o.needs.contains(&i.item_ref()))).map(|i| i.item_ref()).collect();
                State::Import(Box::new(ImportView { path: path.to_path_buf(), part, ticked, tree_biome: None, plan: None }))
            }
            Err(e) => State::Refused(shown, e),
        };
    }

    /// The import window with a part that is already read (tests, and a file given on the command line).
    pub fn start_import_part(&mut self, path: &Path, part: Part) {
        let ticked = part.items.iter().map(|i| i.item_ref()).collect();
        self.state = State::Import(Box::new(ImportView { path: path.to_path_buf(), part, ticked, tree_biome: None, plan: None }));
    }

    /// The windows of the moment.
    pub fn show(&mut self, ctx: &egui::Context, env: &Env) -> Outcome {
        let mut close = false;
        let mut outcome = Outcome::None;
        match &mut self.state {
            State::Idle => {}
            State::Refused(file, reason) => {
                egui::Window::new("Part not imported").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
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
            State::Export(v) => {
                let mut export = false;
                egui::Window::new("Export parts").collapsible(false).resizable(true).default_width(540.0).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    export_form(ui, v, &mut export, &mut close);
                });
                if export {
                    match export_to_file(v) {
                        Ok(Some(text)) => {
                            outcome = Outcome::Message(true, text);
                            close = true;
                        }
                        Ok(None) => {}
                        Err(e) => v.error = Some(e),
                    }
                }
            }
            State::Import(v) => {
                let mut run = false;
                egui::Window::new("Import parts").collapsible(false).resizable(true).default_width(580.0).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    import_form(ui, v, env, &mut run, &mut close);
                });
                if run {
                    if let Some((_, _, _, plan)) = v.plan.take() {
                        outcome = Outcome::Apply(Box::new(plan), if v.part.name.is_empty() { v.path.file_stem().map_or_else(|| "part".into(), |s| s.to_string_lossy().into_owned()) } else { v.part.name.clone() });
                        close = true;
                    }
                }
            }
        }
        if close {
            self.state = State::Idle;
        }
        if let Some(d) = &self.done {
            let mut dismiss = false;
            let mut undo = false;
            egui::Window::new("Parts imported").collapsible(false).resizable(true).default_width(480.0).anchor(egui::Align2::RIGHT_BOTTOM, [-12.0, -40.0]).show(ctx, |ui| {
                ui.label(RichText::new(format!("From \"{}\":", d.part)).strong());
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    for l in &d.lines {
                        ui.label(l.as_str());
                    }
                    for p in &d.problems {
                        ui.colored_label(ui.visuals().warn_fg_color, p.as_str());
                    }
                });
                if !d.problems.is_empty() {
                    ui.label(RichText::new("What is wrong is also listed in Problems.").weak());
                }
                ui.horizontal(|ui| {
                    if ui.add_enabled(d.undoable && !env.read_only, egui::Button::new("Undo this import")).on_hover_text("Takes the world gen edit back as one step and removes the entities, structures and loot tables it added").clicked() {
                        undo = true;
                    }
                    if ui.button("Close").clicked() {
                        dismiss = true;
                    }
                });
            });
            if undo {
                outcome = Outcome::Undo;
            }
            if dismiss {
                self.done = None;
            }
        }
        outcome
    }
}

fn kinds_present<'a>(kinds: impl Iterator<Item = Kind> + 'a) -> Vec<Kind> {
    let set: BTreeSet<Kind> = kinds.collect();
    Kind::ALL.into_iter().filter(|k| set.contains(k)).collect()
}

fn export_form(ui: &mut egui::Ui, v: &mut ExportView, export: &mut bool, close: &mut bool) {
    egui::Grid::new("part-export-meta").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
        ui.label("Name");
        ui.add(egui::TextEdit::singleline(&mut v.meta.name).desired_width(340.0).char_limit(64));
        ui.end_row();
        ui.label("Author");
        ui.add(egui::TextEdit::singleline(&mut v.meta.author).desired_width(340.0).char_limit(64));
        ui.end_row();
        ui.label("Description");
        ui.add(egui::TextEdit::multiline(&mut v.meta.description).desired_width(340.0).desired_rows(2).char_limit(2000));
        ui.end_row();
    });
    ui.separator();
    ui.label(RichText::new("Pick what to export").strong());
    if v.cat.is_empty() {
        ui.weak("This pack has nothing a part can carry yet: make a biome, a formation, a custom feature, a structure ...");
    }
    let picked: Vec<ItemRef> = v.picked.iter().cloned().collect();
    let deps = parts::dependencies(&v.cat, &picked);
    egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
        for kind in kinds_present(v.cat.iter().map(|e| e.item.kind)) {
            let n = v.cat.iter().filter(|e| e.item.kind == kind).count();
            egui::CollapsingHeader::new(format!("{} ({n})", kind.plural())).default_open(v.picked.iter().any(|p| p.kind == kind) || n <= 6).show(ui, |ui| {
                for e in v.cat.iter().filter(|e| e.item.kind == kind) {
                    let r = e.item.item_ref();
                    let is_dep = deps.contains(&r);
                    let mut on = v.picked.contains(&r) || (is_dep && !v.excluded.contains(&r));
                    let label = if is_dep { format!("{}  (needed)", e.item.label) } else { e.item.label.clone() };
                    if ui.checkbox(&mut on, label).changed() {
                        if is_dep {
                            // (a dependency can be left out: the import then reports what is missing)
                            if on {
                                v.excluded.remove(&r);
                            } else {
                                v.excluded.insert(r);
                            }
                        } else if on {
                            v.picked.insert(r.clone());
                            v.excluded.remove(&r);
                        } else {
                            v.picked.remove(&r);
                        }
                    }
                }
            });
        }
    });
    let any_biome = v.picked.iter().chain(deps.iter()).any(|r| r.kind == Kind::Biome);
    if any_biome {
        ui.checkbox(&mut v.meta.rows, "Include the rows that place the biomes").on_hover_text("The weighted pick rows, rare variants, sub-biome rules, size and river settings and band rules that name a biome, so it shows up in the other pack at once");
    }
    let total = parts::closure(&v.cat, &picked).into_iter().filter(|r| !v.excluded.contains(r) || v.picked.contains(r)).count();
    ui.label(RichText::new(format!("{total} piece{} in the file ({} picked, {} needed).", if total == 1 { "" } else { "s" }, v.picked.len(), deps.iter().filter(|d| !v.excluded.contains(d)).count())).weak());
    let missing: Vec<&ItemRef> = deps.iter().filter(|d| v.excluded.contains(d)).collect();
    if !missing.is_empty() {
        ui.colored_label(ui.visuals().warn_fg_color, format!("Left out on purpose: {}. The import will say they are missing.", missing.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ")));
    }
    if let Some(e) = &v.error {
        ui.colored_label(ui.visuals().error_fg_color, e.as_str());
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(!v.picked.is_empty(), egui::Button::new("Export ...")).clicked() {
            *export = true;
        }
        if ui.button("Cancel").clicked() {
            *close = true;
        }
    });
}

/// The items the file will hold: the picks and the needs that stayed ticked.
fn items_to_export(v: &ExportView) -> Vec<ItemRef> {
    let picked: Vec<ItemRef> = v.picked.iter().cloned().collect();
    parts::closure(&v.cat, &picked).into_iter().filter(|r| v.picked.contains(r) || !v.excluded.contains(r)).collect()
}

/// Asks where, writes the file. `Ok(None)`: the person cancelled the dialog.
fn export_to_file(v: &ExportView) -> Result<Option<String>, String> {
    let items = items_to_export(v);
    let part = parts::build_part(&v.cat, &items, &v.meta).map_err(|e| e.to_string())?;
    let bytes = parts::write(&part).map_err(|e| e.to_string())?;
    let stem: String = v.meta.name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let dialog = rfd::FileDialog::new().set_title("Export the parts").add_filter("World Studio part", &[parts::EXTENSION]).set_file_name(format!("{}.{}", if stem.is_empty() { "part" } else { &stem }, parts::EXTENSION));
    let Some(path) = dialog.save_file() else { return Ok(None) };
    write_atomic(&path, &bytes)?;
    Ok(Some(format!("Exported {} piece{} to {}.", part.items.len(), if part.items.len() == 1 { "" } else { "s" }, path.display())))
}

/// Writes next to the name, then renames into place.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension(format!("{}.tmp", parts::EXTENSION));
    std::fs::write(&tmp, bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })
}

fn import_form(ui: &mut egui::Ui, v: &mut ImportView, env: &Env, run: &mut bool, close: &mut bool) {
    let file = v.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    ui.label(RichText::new(if v.part.name.is_empty() { file.clone() } else { format!("{} ({file})", v.part.name) }).strong());
    if !v.part.author.is_empty() {
        ui.label(format!("by {}", v.part.author));
    }
    if !v.part.description.is_empty() {
        ui.label(RichText::new(v.part.description.as_str()).weak());
    }
    if !v.part.studio.is_empty() {
        ui.label(RichText::new(format!("made with {}", v.part.studio)).weak());
    }
    for w in &v.part.warnings {
        ui.colored_label(ui.visuals().warn_fg_color, w.as_str());
    }
    ui.separator();
    ui.label(RichText::new("Tick what to import").strong());
    let ticked: Vec<ItemRef> = v.ticked.iter().cloned().collect();
    let (closure, _) = parts::part_closure(&v.part, &ticked);
    let needed: BTreeSet<ItemRef> = closure.iter().filter(|r| !v.ticked.contains(r)).cloned().collect();
    egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
        for kind in kinds_present(v.part.items.iter().map(|i| i.kind)) {
            let n = v.part.items.iter().filter(|i| i.kind == kind).count();
            egui::CollapsingHeader::new(format!("{} ({n})", kind.plural())).default_open(true).show(ui, |ui| {
                for i in v.part.items.iter().filter(|i| i.kind == kind) {
                    let r = i.item_ref();
                    let is_needed = needed.contains(&r);
                    let mut on = v.ticked.contains(&r) || is_needed;
                    let rows = if i.rows.is_empty() { String::new() } else { format!(", {} placement row{}", i.rows.len(), if i.rows.len() == 1 { "" } else { "s" }) };
                    let label = format!("{}{rows}{}", i.label, if is_needed { "  (needed)" } else { "" });
                    if ui.add_enabled(!is_needed, egui::Checkbox::new(&mut on, label)).changed() {
                        if on {
                            v.ticked.insert(r);
                        } else {
                            v.ticked.remove(&r);
                        }
                    }
                }
            });
        }
    });
    // trees need a biome when their own does not come along
    let has_tree = closure.iter().any(|r| r.kind == Kind::Tree);
    let names: Vec<String> = crate::vertical::arr(env.doc, "band_biomes").iter().filter_map(|b| b.get("name").and_then(Value::as_str).map(str::to_string)).collect();
    if has_tree {
        if v.tree_biome.as_ref().is_none_or(|b| !names.contains(b)) {
            v.tree_biome = names.first().cloned();
        }
        ui.horizontal(|ui| {
            ui.label("Trees go into the biome");
            egui::ComboBox::from_id_salt("part-tree-biome").selected_text(v.tree_biome.clone().unwrap_or_else(|| "(none)".into())).show_ui(ui, |ui| {
                for n in &names {
                    ui.selectable_value(&mut v.tree_biome, Some(n.clone()), n);
                }
            });
        })
        .response
        .on_hover_text("A tree whose own biome is imported with it goes into that one");
    }
    // the plan, recomputed when the picks, the tree's biome or the document change
    let stale = v.plan.as_ref().is_none_or(|(t, b, h, _)| *t != ticked || *b != v.tree_biome || h != env.hash);
    if stale {
        let target = Target { doc: env.doc, reg: env.reg, pack_id: env.pack_id, names: env.names.clone(), tree_biome: v.tree_biome.as_deref() };
        let plan = parts::plan_import(&v.part, &ticked, &target);
        v.plan = Some((ticked.clone(), v.tree_biome.clone(), env.hash.to_string(), plan));
    }
    let plan = &v.plan.as_ref().expect("planned").3;
    ui.separator();
    egui::ScrollArea::vertical().id_salt("part-plan").max_height(150.0).auto_shrink([false, true]).show(ui, |ui| {
        for (i, l) in parts::summary(plan).iter().enumerate() {
            if i == 0 {
                ui.label(RichText::new(l.as_str()).strong());
            } else {
                ui.label(l.as_str());
            }
        }
        for p in &plan.problems {
            ui.colored_label(ui.visuals().warn_fg_color, p.as_str());
        }
    });
    if env.read_only {
        ui.colored_label(ui.visuals().error_fg_color, "The game has this world open: read-only. Nothing can be imported.");
    }
    ui.label(RichText::new("Importing adds the pieces to this pack. The world gen edit is one undo step; the window afterwards can take the whole import back.").weak());
    ui.horizontal(|ui| {
        if ui.add_enabled(plan.added > 0 && !env.read_only, egui::Button::new("Import")).clicked() {
            *run = true;
        }
        if ui.button("Cancel").clicked() {
            *close = true;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn env<'a>(doc: &'a Value, reg: &'a [(String, i32)]) -> Env<'a> {
        Env { doc, hash: "h", reg, pack_id: "mine", names: Names::default(), read_only: false }
    }

    fn one_ore_part() -> Part {
        Part {
            name: "Ores".into(),
            version: parts::FORMAT,
            items: vec![parts::PartItem {
                kind: Kind::Ore,
                name: "ore_1".into(),
                label: "Ore of block 14".into(),
                data: json!({"block": 14, "size": 9, "count": 2.0, "min_y": 0, "max_y": 40, "dist": "linear"}),
                needs: Vec::new(),
                rows: Vec::new(),
                from: String::new(),
            }],
            ..Part::default()
        }
    }

    #[test]
    fn requests_are_taken_once() {
        let ctx = egui::Context::default();
        assert_eq!(take_request(&ctx), None);
        request(&ctx, Request::Import);
        assert_eq!(take_request(&ctx), Some(Request::Import));
        assert_eq!(take_request(&ctx), None);
    }

    #[test]
    fn the_windows_draw_empty_with_a_catalogue_and_with_a_part() {
        let ctx = egui::Context::default();
        let doc = crate::model::Editor::new(mc_worldgen_config::WorldgenConfig::vanilla()).doc().clone();
        let mut ui_state = PartsUi::default();
        // an export window over an empty pack
        ui_state.start_export(Vec::new(), &[], "pack", "me");
        for _ in 0..2 {
            crate::ui_pages::test_frame(&ctx, |ui| {
                let _ = ui_state.show(ui.ctx(), &env(&doc, &[]));
            });
        }
        assert!(ui_state.is_open());
        // an import window over a part with an ore, then the import is asked for
        ui_state.start_import_part(Path::new("ores.mcpart"), one_ore_part());
        let mut applied = None;
        for _ in 0..3 {
            crate::ui_pages::test_frame(&ctx, |ui| {
                if let Outcome::Apply(plan, name) = ui_state.show(ui.ctx(), &env(&doc, &[])) {
                    applied = Some((plan, name));
                }
            });
        }
        assert!(applied.is_none(), "nothing is imported until the button is pressed");
        if let State::Import(v) = &ui_state.state {
            let plan = &v.plan.as_ref().unwrap().3;
            assert_eq!(plan.added, 1, "{:?}", plan.problems);
        } else {
            panic!("the import window is open");
        }
        // a refused file shows the reason
        ui_state.state = State::Refused("x.mcpart".into(), "not a zip".into());
        crate::ui_pages::test_frame(&ctx, |ui| {
            let _ = ui_state.show(ui.ctx(), &env(&doc, &[]));
        });
    }

    #[test]
    fn a_file_that_is_not_a_part_is_refused_in_the_window() {
        let dir = std::env::temp_dir().join(format!("studio-parts-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("bad.mcpart");
        std::fs::write(&bad, b"this is not a zip").unwrap();
        let mut ui_state = PartsUi::default();
        ui_state.start_import(&bad);
        assert!(matches!(&ui_state.state, State::Refused(f, why) if f == "bad.mcpart" && why.contains("zip")));
        ui_state.start_import(&dir.join("missing.mcpart"));
        assert!(matches!(ui_state.state, State::Refused(..)));
        // a good one opens the import window
        let bytes = parts::write(&one_ore_part()).unwrap();
        let good = dir.join("good.mcpart");
        write_atomic(&good, &bytes).unwrap();
        ui_state.start_import(&good);
        assert!(matches!(ui_state.state, State::Import(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
