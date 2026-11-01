//! ST-SHELL: the inspector (right panel): the selected node of the document tree as plain-language rows, all of them generated from the
//! schema (`schema::SPECS`: label, unit, tooltip, range). This module is the thin layer around `ui_pages::show_page`: the breadcrumb of
//! the node, how many of its fields differ from vanilla, and the map from every schema field to the node that shows it.

use eframe::egui::{self, RichText};

use crate::schema::{self, Page, Spec};
use crate::shell::{Dest, COMING, GROUPS};
use crate::theme::Palette;
use crate::ui_pages::{self, Cx};

/// Every schema field the inspector shows for a page (the rows `show_page` draws from the same specs).
pub fn fields(page: Page) -> Vec<&'static Spec> {
    schema::SPECS.iter().filter(|s| schema::locate(s.pat).is_some_and(|(p, _)| p == page)).collect()
}

/// The title of the document-tree group a node sits in.
pub fn group_title(dest: Dest) -> Option<&'static str> {
    GROUPS.iter().find(|g| g.entries.contains(&dest)).map(|g| g.title)
}

pub fn node_title(dest: Dest) -> &'static str {
    match dest {
        Dest::Page(p) => p.title(),
        Dest::Coming(i) => COMING[i].title,
    }
}

/// `World gen  >  Terrain`
pub fn breadcrumb(dest: Dest) -> String {
    match group_title(dest) {
        Some(g) => format!("{g}  >  {}", node_title(dest)),
        None => node_title(dest).to_string(),
    }
}

/// The strip on top of the inspector: where the node is in the tree, and its field counts.
pub fn header(ui: &mut egui::Ui, p: Palette, dest: Dest, cx: &Cx) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(breadcrumb(dest)).color(p.weak));
        if let Dest::Page(page) = dest {
            let (changed, problems) = ui_pages::page_stats(page, cx);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if problems > 0 {
                    ui.label(RichText::new(format!("{problems} problem{}", if problems == 1 { "" } else { "s" })).color(p.error));
                }
                ui.label(RichText::new(format!("{} fields, {changed} changed", fields(page).len())).small().color(p.weak));
            });
        }
    });
    ui.separator();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn the_inspector_covers_every_schema_field_once_through_the_tree() {
        let mut seen = BTreeSet::new();
        for page in Page::ALL {
            // the node is in the tree exactly once
            let dest = Dest::Page(page);
            assert_eq!(GROUPS.iter().filter(|g| g.entries.contains(&dest)).count(), 1, "{} is not on exactly one tree node", page.title());
            assert!(breadcrumb(dest).ends_with(page.title()));
            for s in fields(page) {
                assert!(seen.insert(s.pat), "{} shown by two pages", s.pat);
                // plain label, unit and tip on every row
                assert!(!s.label.is_empty() && !schema::unit_of(s).is_empty() && s.tip.len() >= 8, "{}", s.pat);
            }
        }
        for s in schema::SPECS {
            assert!(seen.contains(s.pat), "{} is shown by no inspector page", s.pat);
        }
    }

    #[test]
    fn the_breadcrumb_names_group_and_node() {
        assert_eq!(breadcrumb(Dest::Page(Page::Terrain)), "World gen  >  Terrain");
        assert!(breadcrumb(Dest::Coming(5)).starts_with("Pack"));
    }
}
