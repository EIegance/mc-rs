//! Gameplay > Villagers > "Customize Villagers..." (VOX one switch, user 2026-11-18; **not vanilla**, an extension of the client): the window of the
//! parts of the villager overhaul. The overhaul's own switch takes the top row, full width; the parts (the registry rows that name it as their
//! `parent`) sit below it in two columns and are greyed while the overhaul is off. Done returns to the settings. A button's text is `Label: ON`; its
//! description (the registry's hint) shows as a tooltip while the pointer rests on it. A click applies at once and is written as on the other screens.

use mc_settings::Setting;

use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::settings_model::{self as model, Env, Values};
use crate::settings_screens::{self, draw_tooltip};
use crate::{ext_options, gfx_options, Ctx};

/// The overhaul's switch, the master of the window.
pub const MASTER: &str = "villager_overhaul";
/// Done.
const DONE: i32 = 200;
/// The rows are `ROW_ID + index` (clear of the ids of the other screens).
const ROW_ID: i32 = 1000;
const TITLE_Y: i32 = 15;
const TOP: i32 = 40;
const STEP: i32 = 24;
const COLUMN: i32 = 150;
const GAP: i32 = 10;

/// `(x, y, width)` of the row `index` in a window `width` GUI pixels wide: the master (index 0) full width under the title, the parts in two columns
/// below it, the left one first.
pub fn place(width: i32, index: usize) -> (i32, i32, i32) {
    let full = 2 * COLUMN + GAP;
    let left = width / 2 - full / 2;
    if index == 0 {
        return (left, TOP, full);
    }
    let j = index as i32 - 1;
    (left + (j % 2) * (COLUMN + GAP), TOP + STEP * (1 + j / 2), COLUMN)
}

/// The rows of the window, in order: the overhaul's switch, then its parts that are visible.
pub fn window_rows(env: Env) -> Vec<&'static Setting> {
    let mut rows: Vec<&'static Setting> = mc_settings::setting(MASTER).into_iter().collect();
    rows.extend(mc_settings::sub_options(MASTER).filter(|s| model::visible(s, env)));
    rows
}

/// The Customize Villagers window.
pub struct VillagerScreen {
    base: Base,
    env: Env,
    rows: Vec<&'static Setting>,
    values: Values,
    /// The options' epochs the buttons were made from.
    seen: (u64, u64),
}

impl VillagerScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), env: settings_screens::env(), rows: Vec::new(), values: Values::default(), seen: (0, 0) }
    }

    /// Texts and states from the options now.
    fn refresh(&mut self) {
        self.values = settings_screens::snapshot();
        self.seen = (gfx_options::epoch(), ext_options::epoch());
        for (i, &s) in self.rows.iter().enumerate() {
            let b = self.base.button(ROW_ID + i as i32);
            b.message = model::text(s, self.env, &self.values);
            b.active = !model::greyed(s, self.env, &self.values);
        }
    }

    fn row_clicked(&mut self, ctx: &mut Ctx, i: usize) {
        let s = self.rows[i];
        if let Some((t, edit)) = model::click(s, self.env, &self.values) {
            settings_screens::apply(ctx, &[(t, edit)], self.env);
            ctx.options.save();
            self.refresh();
        }
    }
}

impl Default for VillagerScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen for VillagerScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.env = settings_screens::env();
        self.rows = window_rows(self.env);
        for i in 0..self.rows.len() {
            let (x, y, w) = place(width, i);
            self.base.buttons.push(Button::sized(ROW_ID + i as i32, x, y, w, 20, ""));
        }
        self.base.buttons.push(Button::sized(DONE, width / 2 - 100, height - 28, 200, 20, &ctx.lang.translate("gui.done")));
        self.refresh();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        if self.seen != (gfx_options::epoch(), ext_options::epoch()) {
            self.refresh();
        }
        render_background(ctx, self.base.width, self.base.height);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        gui::draw_centered_string(ctx, "Villager Overhaul", self.base.width / 2, TITLE_Y, 16777215);
        // the description of the button under the pointer
        let hovered = self.base.buttons.iter().find(|b| b.id >= ROW_ID && b.clicked(mouse_x, mouse_y)).map(|b| b.id);
        if let Some(hint) = hovered.map(|id| self.rows[(id - ROW_ID) as usize].hint).filter(|h| !h.is_empty()) {
            draw_tooltip(ctx, hint, mouse_x, mouse_y, self.base.width, self.base.height);
        }
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                DONE => {
                    ctx.options.save();
                    return settings_screens::done_action();
                }
                id if id >= ROW_ID => self.row_clicked(ctx, (id - ROW_ID) as usize),
                _ => {}
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, button: i32) {
        self.base.released(button);
    }

    fn removed(&mut self) {
        gfx_options::save_if_dirty();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_model::Env;

    const ENV: Env = Env { vulkan_built: true, vulkan_running: true, perf_layer_build: true };

    #[test]
    fn the_window_lists_the_overhaul_then_its_ten_parts() {
        let rows = window_rows(ENV);
        assert_eq!(rows[0].key, MASTER);
        // (the nine server parts and Villager Looks, the client's part)
        assert_eq!(rows.len(), 11);
        assert!(rows.iter().any(|s| s.key == "vox_looks"));
        assert!(rows[1..].iter().all(|s| s.parent == Some(MASTER)));
    }

    #[test]
    fn the_parts_are_greyed_while_the_overhaul_is_off() {
        let mut v = Values::defaults(ENV);
        let rows = window_rows(ENV);
        assert!(rows.iter().all(|s| !model::greyed(s, ENV, &v)), "all on by default");
        v.apply(rows[0], &model::Edit::Set("off".into()), ENV);
        assert!(!model::greyed(rows[0], ENV, &v));
        // (Villager Looks is the client's, it works without the overhaul)
        let wrong: Vec<_> = rows[1..].iter().filter(|s| model::greyed(s, ENV, &v) != (s.key != "vox_looks")).map(|s| s.key).collect();
        assert!(wrong.is_empty(), "not greyed as expected: {wrong:?}");
    }

    #[test]
    fn the_places_do_not_overlap_and_stay_in_a_small_window() {
        let n = window_rows(ENV).len();
        let rects: Vec<_> = (0..n).map(|i| place(320, i)).collect();
        for (i, a) in rects.iter().enumerate() {
            assert!(a.0 >= 0 && a.0 + a.2 <= 320, "row {i} leaves the window");
            for b in &rects[i + 1..] {
                let apart = a.1 + 20 <= b.1 || b.1 + 20 <= a.1 || a.0 + a.2 <= b.0 || b.0 + b.2 <= a.0;
                assert!(apart);
            }
        }
        assert!(rects[n - 1].1 + 20 <= 240 - 28, "the last row clears Done in a 240 px window");
    }
}
