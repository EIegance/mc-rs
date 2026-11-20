//! Options > "Music & Sounds..." (EXT-SND; **not vanilla**, an extension of the client): a window of its own, as modern Minecraft has it.
//! The master slider takes the top row, full width; the eight category sliders below it sit in two columns, in the order of the registry's
//! `Sounds` page. Done returns to Options. A slider's text is `Label: Value`; its description (the registry's hint) shows as a tooltip while
//! the pointer rests on it. A move applies at once and is written as on the other screens (`settings_screens::apply`).

use mc_settings::{Setting, UiPage};

use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, Screen};
use crate::settings_model::{self as model, Edit, Env, Values};
use crate::settings_screens::{self, draw_tooltip};
use crate::{ext_options, gfx_options, Ctx};

/// Done.
const DONE: i32 = 200;
/// "Voice Chat...", the Voice Chat screen (VOICE V3), under the sliders.
const VOICE: i32 = 202;
/// "Villager Sounds...", the screen of the sliders for the villagers' sounds (VOX-SND), beside "Voice Chat...".
const VILLAGERS: i32 = 203;
/// The category of the registry rows the Villager Sounds screen lists (the others are this window's).
const VILLAGER_CATEGORY: &str = "Villager Sounds";
/// The sliders are `ROW_ID + index` (clear of the ids of Options and of the other screens).
const ROW_ID: i32 = 1000;
/// The title's height, and the top of the master slider; the rows below are 24 px apart (vanilla's spacing).
const TITLE_Y: i32 = 15;
const TOP: i32 = 40;
const STEP: i32 = 24;
/// A column is a vanilla option button (150 px) and the gap between the columns is 10 px; two columns are the master's 310 px.
const COLUMN: i32 = 150;
const GAP: i32 = 10;

/// `(x, y, width)` of the slider `index` in a window `width` GUI pixels wide: the master (index 0) full width under the title, the others in two
/// columns below it, the left one first.
fn place(width: i32, index: usize) -> (i32, i32, i32) {
    let full = 2 * COLUMN + GAP;
    let left = width / 2 - full / 2;
    if index == 0 {
        return (left, TOP, full);
    }
    let j = index as i32 - 1;
    (left + (j % 2) * (COLUMN + GAP), TOP + STEP * (1 + j / 2), COLUMN)
}

/// `(x, y, width)` of the slider `index` on the Villager Sounds screen: every slider in two columns under the title, the left one first.
fn place_villagers(width: i32, index: usize) -> (i32, i32, i32) {
    let left = width / 2 - (2 * COLUMN + GAP) / 2;
    let j = index as i32;
    (left + (j % 2) * (COLUMN + GAP), TOP + STEP * (j / 2), COLUMN)
}

/// The Music & Sounds window.
pub struct SoundScreen {
    base: Base,
    /// The Villager Sounds screen (VOX-SND): the same window with the sliders of the villagers' sounds.
    villagers: bool,
    env: Env,
    /// The rows of the `Sounds` page that are visible, in order (the master first).
    rows: Vec<&'static Setting>,
    values: Values,
    /// The edit the slider being dragged made last (so a held knob does not apply the same notch every frame).
    last_edit: Option<(usize, Edit)>,
    /// The options' epochs the buttons were made from.
    seen: (u64, u64),
}

impl SoundScreen {
    /// The window (Options > "Music & Sounds...", and the scene name `sounds`).
    pub fn open() -> Self {
        Self { base: Base::default(), villagers: false, env: settings_screens::env(), rows: Vec::new(), values: Values::default(), last_edit: None, seen: (0, 0) }
    }

    /// Music & Sounds > "Villager Sounds..." (and the scene name `villagersounds`).
    pub fn villagers() -> Self {
        Self { villagers: true, ..Self::open() }
    }

    /// Texts and knobs from the options now.
    fn refresh(&mut self) {
        self.values = settings_screens::snapshot();
        self.seen = (gfx_options::epoch(), ext_options::epoch());
        for (i, &s) in self.rows.iter().enumerate() {
            let b = self.base.button(ROW_ID + i as i32);
            b.message = model::text(s, self.env, &self.values);
            if b.slider.is_some() && !b.dragging {
                b.slider = Some(model::slider_pos(s, self.env, &self.values));
            }
        }
    }

    /// A slider's knob moved or was clicked: its notch is set (once per notch).
    fn slider_moved(&mut self, ctx: &mut Ctx, i: usize) {
        let s = self.rows[i];
        let Some(pos) = self.base.button(ROW_ID + i as i32).slider else { return };
        let Some((t, edit)) = model::slider_edit(s, self.env, pos) else { return };
        let now = self.values.get(t.key);
        let same = match &edit {
            Edit::Set(w) => now == Some(w.as_str()),
            Edit::Remove => now.is_none(),
            Edit::Default => false,
        };
        if same || self.last_edit.as_ref() == Some(&(i, edit.clone())) {
            return;
        }
        settings_screens::apply(ctx, &[(t, edit.clone())], self.env);
        self.last_edit = Some((i, edit));
        self.refresh();
    }

    /// A click on row `i`: a slider takes the knob, a toggle flips (and is written at once, as a slider let go is).
    fn row_clicked(&mut self, ctx: &mut Ctx, i: usize) {
        let s = self.rows[i];
        if model::is_slider(s) {
            self.slider_moved(ctx, i);
        } else if let Some((t, edit)) = model::click(s, self.env, &self.values) {
            settings_screens::apply(ctx, &[(t, edit)], self.env);
            ctx.options.save();
            self.refresh();
        }
    }

    /// The sliders being dragged follow the pointer (before they draw, so their text is the new value's).
    fn drive_sliders(&mut self, ctx: &mut Ctx, mouse_x: i32) {
        for i in 0..self.rows.len() {
            let b = self.base.button(ROW_ID + i as i32);
            if b.slider.is_some() && b.dragging {
                b.slider = Some(((mouse_x - (b.x + 4)) as f32 / (b.width - 8) as f32).clamp(0.0, 1.0));
                self.slider_moved(ctx, i);
            }
        }
    }
}

impl Screen for SoundScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.env = settings_screens::env();
        self.rows = model::ui_rows(UiPage::Sounds, self.env).into_iter().filter(|s| (s.category == VILLAGER_CATEGORY) == self.villagers).collect();
        for i in 0..self.rows.len() {
            let (x, y, w) = if self.villagers { place_villagers(width, i) } else { place(width, i) };
            // (a row that is not a slider is a plain button: DIRECTIONAL-MUSIC's toggle)
            let mut b = if model::is_slider(self.rows[i]) { Button::slider(ROW_ID + i as i32, x, y, "", 0.0) } else { Button::sized(ROW_ID + i as i32, x, y, w, 20, "") };
            b.width = w;
            self.base.buttons.push(b);
        }
        if !self.villagers {
            // (the Voice slider stays here; the microphone, the meter and the players are on the screen this opens; the villagers' sliders are on theirs,
            // the two buttons side by side under the sliders in their columns)
            let below = place(width, self.rows.len().saturating_sub(1)).1 + STEP;
            let (y, left) = (below.min(height - 28 - 24), width / 2 - (2 * COLUMN + GAP) / 2);
            self.base.buttons.push(Button::sized(VOICE, left, y, COLUMN, 20, "Voice Chat..."));
            self.base.buttons.push(Button::sized(VILLAGERS, left + COLUMN + GAP, y, COLUMN, 20, "Villager Sounds..."));
        }
        self.base.buttons.push(Button::sized(DONE, width / 2 - 100, height - 28, 200, 20, &ctx.lang.translate("gui.done")));
        self.last_edit = None;
        self.refresh();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        if self.seen != (gfx_options::epoch(), ext_options::epoch()) {
            self.refresh();
        }
        render_background(ctx, self.base.width, self.base.height);
        self.drive_sliders(ctx, mouse_x);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
        gui::draw_centered_string(ctx, if self.villagers { "Villager Sounds" } else { "Music & Sounds" }, self.base.width / 2, TITLE_Y, 16777215);
        // the description of the slider under the pointer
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
                VOICE => {
                    ctx.options.save();
                    return Action::Open(Box::new(crate::voice::screen::VoiceScreen::new()));
                }
                VILLAGERS => {
                    ctx.options.save();
                    return Action::Open(Box::new(SoundScreen::villagers()));
                }
                id if id >= ROW_ID => self.row_clicked(ctx, (id - ROW_ID) as usize),
                _ => {}
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, button: i32) {
        self.base.released(button);
        if self.last_edit.take().is_some() {
            // (a slider let go saves, as the other screens do)
            ctx.options.save();
        }
    }

    fn removed(&mut self) {
        gfx_options::save_if_dirty();
    }
}

