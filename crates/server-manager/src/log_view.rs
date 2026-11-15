//! The console's time display (LOG-TIMES, docs/extensions/server-manager/LOG-TIMES.md): times are hidden by default, hovering a line shows
//! its time, and a small clock button shows or hides a dim `HH:MM:SS` column for all lines. The choice is remembered for the user
//! (`console-view.json` next to the manager, not in a server's folder).

use crate::console::Line;
use eframe::egui::{self, Color32, Sense, Stroke};
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE: &str = "console-view.json";

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[serde(default)]
pub struct LogView {
    /// The `HH:MM:SS` column is shown for every line.
    pub show_times: bool,
}

impl LogView {
    pub fn load(app_dir: &Path) -> Self {
        std::fs::read_to_string(app_dir.join(FILE)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, app_dir: &Path) {
        if let Ok(t) = serde_json::to_string_pretty(self) {
            let _ = std::fs::create_dir_all(app_dir);
            let _ = std::fs::write(app_dir.join(FILE), t);
        }
    }

    pub fn toggle(&mut self) {
        self.show_times = !self.show_times;
    }

    /// The text of the dim time column of a line: `16:24:05`, or nothing while the column is hidden. A line whose time is only the receive
    /// time shows `~16:24:05`.
    pub fn column(&self, line: &Line) -> Option<String> {
        self.show_times.then(|| format!("{}{}", if line.time.approx { "~" } else { "" }, line.time.stamp.hms()))
    }

    /// The tooltip of a line: its date and time; a line the server gave no time for says its time is approximate.
    pub fn tooltip(line: &Line) -> String {
        if line.time.approx {
            format!("About {} (the server gave no time: this is when the manager received the line)", line.time.stamp.full())
        } else {
            line.time.stamp.full()
        }
    }
}

/// The clock toggle button: a small painted clock (no font glyph needed), lit while the column is shown. True when clicked.
pub fn clock_button(ui: &mut egui::Ui, on: bool) -> bool {
    let size = egui::vec2(22.0, 18.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let visuals = ui.style().interact_selectable(&resp, on);
    if on || resp.hovered() {
        ui.painter().rect(rect, 3.0, visuals.weak_bg_fill, visuals.bg_stroke, egui::StrokeKind::Inside);
    }
    let c = rect.center();
    let r = 6.5;
    let stroke = Stroke::new(1.3, if on { visuals.fg_stroke.color } else { ui.visuals().text_color() });
    ui.painter().circle_stroke(c, r, stroke);
    ui.painter().line_segment([c, c + egui::vec2(0.0, -r * 0.62)], stroke);
    ui.painter().line_segment([c, c + egui::vec2(r * 0.48, r * 0.2)], stroke);
    resp.on_hover_text(if on { "Hide the time of each line (hover a line to see it)" } else { "Show the time of each line" }).clicked()
}

/// The text of "Copy all": one line each, with its full date and time in front (`~` for a receive time), whether the clock column is shown or not.
pub fn copy_text<'a>(lines: impl Iterator<Item = &'a Line>) -> String {
    lines
        .map(|l| format!("{}{} {}", if l.time.approx { "~" } else { "" }, l.time.stamp.full(), l.text))
        .collect::<Vec<_>>()
        .join("\n")
}

/// One console row: the dim time column when it is on, then the message; the tooltip of both is the line's date and time.
pub fn row(ui: &mut egui::Ui, view: &LogView, line: &Line, color: Color32) {
    let tip = LogView::tooltip(line);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if let Some(t) = view.column(line) {
            ui.add(egui::Label::new(egui::RichText::new(t).monospace().color(ui.visuals().weak_text_color())).selectable(false)).on_hover_text(&tip);
        }
        ui.add(egui::Label::new(egui::RichText::new(&line.text).monospace().color(color)).wrap_mode(egui::TextWrapMode::Extend)).on_hover_text(&tip);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::{Console, Level};
    use mc_settings::logtime::LogStamp;

    const NOW: LogStamp = LogStamp { year: 2026, month: 11, day: 13, hour: 9, minute: 0, second: 1 };

    fn lines() -> Vec<Line> {
        let mut c = Console::default();
        c.push_at("2026-11-13 16:24:05 [INFO] Done. Listening on 0.0.0.0:25565", None, NOW);
        c.push_at("old server line", None, NOW);
        c.push_at("> list", Some(Level::Echo), NOW);
        c.lines.into_iter().collect()
    }

    #[test]
    fn times_are_hidden_by_default() {
        let v = LogView::default();
        assert!(!v.show_times);
        for l in lines() {
            assert_eq!(v.column(&l), None);
        }
    }

    #[test]
    fn the_toggle_shows_hh_mm_ss_for_all_lines_and_hides_them_again() {
        let mut v = LogView::default();
        v.toggle();
        let cols: Vec<Option<String>> = lines().iter().map(|l| v.column(l)).collect();
        assert_eq!(cols, [Some("16:24:05".to_string()), Some("~09:00:01".to_string()), Some("09:00:01".to_string())]);
        v.toggle();
        assert!(lines().iter().all(|l| v.column(l).is_none()));
    }

    #[test]
    fn copy_all_carries_the_time_of_every_line() {
        let ls = lines();
        let t = copy_text(ls.iter());
        let rows: Vec<&str> = t.lines().collect();
        assert_eq!(rows[0], "2026-11-13 16:24:05 Done. Listening on 0.0.0.0:25565");
        assert_eq!(rows[1], "~2026-11-13 09:00:01 old server line");
        assert_eq!(rows.len(), 3);
        assert_eq!(copy_text(std::iter::empty()), "");
    }

    #[test]
    fn hovering_a_line_gives_its_full_time_and_flags_an_approximate_one() {
        let ls = lines();
        assert_eq!(LogView::tooltip(&ls[0]), "2026-11-13 16:24:05");
        let t = LogView::tooltip(&ls[1]);
        assert!(t.starts_with("About 2026-11-13 09:00:01") && t.contains("received"), "{t}");
        assert_eq!(LogView::tooltip(&ls[2]), "2026-11-13 09:00:01");
    }

    #[test]
    fn the_choice_is_remembered_per_user() {
        let dir = std::env::temp_dir().join(format!("logview-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!LogView::load(&dir).show_times, "no file: hidden");
        let mut v = LogView::default();
        v.toggle();
        v.save(&dir);
        assert!(LogView::load(&dir).show_times);
        std::fs::write(dir.join(FILE), "not json").unwrap();
        assert!(!LogView::load(&dir).show_times, "a broken file: hidden");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
