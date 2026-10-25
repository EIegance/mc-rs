//! The Extensions area's pages (SET-6b): the page picker and one page per extension parameter file. The model is `ext_pages.rs`.
//! Every key is a row: its name (hover: the explanation from the file's comment), a control for its kind, and a note (the default, or what is
//! wrong with the value). Sections fold; the search box filters by key, section and explanation.

use crate::ext_pages::{self, Control, ExtPage};
use crate::view::ProfileView;
use eframe::egui::{self, Color32, RichText};
use mc_settings::ext::{ExtKey, ExtKind};

const WARN: Color32 = Color32::from_rgb(230, 180, 60);

/// The row of page buttons: the switches of `server.properties`, then one button per parameter file.
pub fn picker(ui: &mut egui::Ui, view: &mut ProfileView) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut view.ext_selected, String::new(), "Switches").on_hover_text("The extensions' on/off keys of server.properties and the server's other extra settings.");
        for p in &view.ext_pages {
            let label = if p.dirty() { format!("{} *", p.title) } else { p.title.clone() };
            let tip = if p.exists() { format!("{} (the file in the server folder)", p.file) } else { format!("{}: not in the server folder yet; Save creates it", p.file) };
            ui.selectable_value(&mut view.ext_selected, p.file.clone(), label).on_hover_text(tip);
        }
    });
}

/// One value's control. Returns the new value text when the user changed it.
fn edit(ui: &mut egui::Ui, id: &str, key: &ExtKey, current: &str, tip: &str) -> Option<String> {
    match (ext_pages::control_of(key), &key.kind) {
        (Control::Check, _) => {
            let mut on = current.eq_ignore_ascii_case("true");
            ui.checkbox(&mut on, "").on_hover_text(tip).changed().then(|| on.to_string())
        }
        (Control::Whole, ExtKind::Int { min, max }) => match current.parse::<i64>() {
            Ok(mut v) if (*min..=*max).contains(&v) => {
                let speed = ((*max - *min) as f64 / 400.0).clamp(0.05, 50.0);
                ui.add(egui::DragValue::new(&mut v).range(*min..=*max).speed(speed)).on_hover_text(tip).changed().then(|| v.to_string())
            }
            _ => text(ui, current, tip, 110.0),
        },
        (Control::Decimal, ExtKind::Float { min, max, min_exclusive }) => match current.parse::<f64>() {
            Ok(mut v) if v.is_finite() && v >= *min && v <= *max && !(*min_exclusive && v == *min) => {
                let speed = ((*max - *min) / 400.0).clamp(0.001, 2000.0);
                let lo = if *min_exclusive { *min + 1.0e-6 } else { *min };
                let changed = ui.add(egui::DragValue::new(&mut v).range(lo..=*max).speed(speed).max_decimals(6)).on_hover_text(tip).changed();
                changed.then(|| format!("{:?}", (v * 1.0e6).round() / 1.0e6))
            }
            _ => text(ui, current, tip, 110.0),
        },
        (Control::Choose, ExtKind::Choice(list)) => {
            let mut new = current.to_string();
            egui::ComboBox::from_id_salt(id).selected_text(current).show_ui(ui, |ui| {
                for w in list {
                    ui.selectable_value(&mut new, w.clone(), w);
                }
            })
            .response
            .on_hover_text(tip);
            (new != current).then_some(new)
        }
        (Control::Pick, ExtKind::Set(list)) => {
            let chosen: Vec<&str> = current.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
            let mut next: Vec<bool> = list.iter().map(|w| chosen.contains(&w.as_str())).collect();
            let before = next.clone();
            let summary = format!("{} of {} selected", next.iter().filter(|b| **b).count(), list.len());
            egui::CollapsingHeader::new(summary).id_salt(id).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, w) in list.iter().enumerate() {
                        ui.checkbox(&mut next[i], w);
                    }
                });
            })
            .header_response
            .on_hover_text(tip);
            (next != before).then(|| list.iter().zip(&next).filter(|(_, on)| **on).map(|(w, _)| w.as_str()).collect::<Vec<_>>().join(","))
        }
        _ => text(ui, current, tip, 280.0),
    }
}

fn text(ui: &mut egui::Ui, current: &str, tip: &str, width: f32) -> Option<String> {
    let mut s = current.to_string();
    ui.add(egui::TextEdit::singleline(&mut s).desired_width(width)).on_hover_text(tip).changed().then_some(s)
}

/// The selected parameter-file page (`view.ext_selected` is its file name).
pub fn page(ui: &mut egui::Ui, view: &mut ProfileView, running: bool) {
    let Some(i) = view.ext_pages.iter().position(|p| p.file == view.ext_selected) else { return };
    let props_dirty = view.props_dirty();
    let hover_key = std::env::var("MC_MANAGER_HOVER").ok();
    let props = &mut view.props;
    let page: &mut ExtPage = &mut view.ext_pages[i];

    ui.horizontal_wrapped(|ui| {
        ui.heading(&page.title);
        ui.weak(&page.file).on_hover_text(page.path().display().to_string());
    });
    if !page.blurb.is_empty() {
        ui.label(&page.blurb);
    }
    if let Some(key) = page.enable_key {
        let mut on = props.get(key).is_some_and(|v| v.eq_ignore_ascii_case("true"));
        ui.horizontal(|ui| {
            if ui.checkbox(&mut on, format!("On ({key}=true in server.properties)")).on_hover_text("The server reads this file only while the extension is on. Saved with server.properties (Properties tab or Switches page).").changed() {
                props.set(key, &on.to_string());
            }
            if props_dirty {
                ui.colored_label(WARN, "server.properties has unsaved changes");
            }
        });
        if !on {
            ui.weak("Off: the server ignores this file; you can still edit it here.");
        }
    }
    let problems = page.problems();
    ui.horizontal_wrapped(|ui| {
        let dirty = page.dirty();
        if ui.add_enabled(dirty || !page.exists(), egui::Button::new(format!("Save {}", page.file))).on_hover_text("Writes the file; comments and the lines you did not change stay as they are. Refused while a value is out of range.").clicked() {
            let _ = page.save();
        }
        if ui.add_enabled(dirty, egui::Button::new("Revert")).on_hover_text("Throws the unsaved changes away.").clicked() {
            page.revert();
        }
        let defaults = ui.add_enabled(page.has_defaults, egui::Button::new("Defaults"));
        let defaults = if page.has_defaults {
            defaults.on_hover_text("Sets every value on this page back to its default (Save writes it).")
        } else {
            defaults.on_disabled_hover_text("This file's defaults are not known to the manager (it has no schema yet); Revert goes back to the saved file.")
        };
        if defaults.clicked() {
            page.reset_all();
        }
        if dirty {
            ui.colored_label(WARN, "unsaved changes");
        }
        if !page.exists() {
            ui.weak("The file is not in the server folder yet: the values shown are the defaults; Save creates it.");
        }
    });
    if let Some(e) = &page.error {
        ui.colored_label(Color32::LIGHT_RED, e);
    }
    if !problems.is_empty() {
        ui.colored_label(Color32::LIGHT_RED, format!("{} value(s) the server would refuse; Save is blocked until they are fixed.", problems.len()));
    }
    if running {
        ui.weak("The server is running: it reads this file at its next start.");
    }
    ui.horizontal(|ui| {
        ui.label("Search");
        ui.add(egui::TextEdit::singleline(&mut page.filter).hint_text("key, section or words of the explanation").desired_width(260.0));
        if ui.add_enabled(!page.filter.is_empty(), egui::Button::new("Clear")).clicked() {
            page.filter.clear();
        }
    });
    ui.separator();

    let query = page.filter.clone();
    let sections = page.visible(&query);
    let shown: usize = sections.iter().map(|(_, v)| v.len()).sum();
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        if shown == 0 {
            ui.weak("No key matches the search.");
        }
        for (section, keys) in sections {
            let mut header = egui::CollapsingHeader::new(RichText::new(format!("{section} ({})", keys.len())).strong()).id_salt((page.file.clone(), section.clone())).default_open(keys.len() <= 12);
            if !query.trim().is_empty() {
                header = header.open(Some(true));
            }
            header.show(ui, |ui| {
                egui::Grid::new((page.file.clone(), section.clone(), "grid")).num_columns(3).spacing([14.0, 5.0]).striped(true).show(ui, |ui| {
                    for k in &keys {
                        let tip = ext_pages::hover_text(k);
                        let label = ui.label(&k.key).on_hover_text(&tip);
                        if hover_key.as_deref() == Some(k.key.as_str()) {
                            label.show_tooltip_text(tip.clone()); // (the screenshot hook)
                        }
                        let current = page.value(k);
                        let id = format!("{}:{}", page.file, k.key);
                        if let Some(new) = edit(ui, &id, k, &current, &tip) {
                            page.set(&k.key, &new);
                        }
                        let problem = problems.iter().find(|(pk, _)| *pk == k.key).map(|(_, m)| m.clone());
                        ui.horizontal(|ui| {
                            if let Some(m) = problem {
                                ui.colored_label(Color32::LIGHT_RED, m);
                            }
                            if page.has_defaults && !page.is_default(k) {
                                ui.weak(format!("default: {}", if k.default.is_empty() { "(empty)" } else { &k.default }));
                                if ui.small_button("Reset").on_hover_text("Back to the default.").clicked() {
                                    page.reset_key(&k.key);
                                }
                            }
                        });
                        ui.end_row();
                    }
                });
            });
        }
        let others = page.other_keys();
        if !others.is_empty() {
            ui.add_space(6.0);
            egui::CollapsingHeader::new(format!("Other keys in the file ({})", others.len())).show(ui, |ui| {
                ui.weak("Keys this page does not know (a newer version, your own notes): kept as they are.");
                egui::Grid::new((page.file.clone(), "others")).num_columns(2).spacing([14.0, 5.0]).show(ui, |ui| {
                    for (k, v) in others {
                        ui.label(&k);
                        let mut s = v.clone();
                        if ui.add(egui::TextEdit::singleline(&mut s).desired_width(280.0)).changed() {
                            page.doc.set(&k, &s);
                        }
                        ui.end_row();
                    }
                });
            });
        }
    });
}
