//! "Calibrate HDR..." (`Control::Editor("hdr_calibrate")`, Graphics > Shine, Vulkan only; docs/extensions/hdr/PLAN.md): three test pages that feed the live
//! HDR options, a page at a time:
//!
//! 1. **Max Brightness**: a bright field with a round disc at the luminance of the Max Brightness slider (the pass draws it in absolute nits, see
//!    `render_vk::hdr::Calibration`). The field is far brighter than any display, so the display clips it to its peak; the disc is darker while the display
//!    can show its level and disappears when the slider reaches the clip point. Modelled on the clip-point test of the Windows "HDR Calibration" app
//!    (a pattern that vanishes at the display's limit); the drawing is our own.
//! 2. **Paper White**: a white panel (the colour of the GUI's white, which is paper white) and a vanilla-grey panel beside a sample of game colours and a
//!    grey ramp, to judge the Paper White slider and the SDR gamma against the SDR game.
//! 3. **Shadows**: very dark grey squares on black (the near-black test of the same family of tools): which of them show tells whether the shadows are
//!    lifted (washed out) or crushed; the SDR Gamma button switches the curve.
//!
//! Without an HDR frame (HDR off or no HDR display) the pages still draw, with a note, and the sliders still edit the options.

use crate::gfx_options;
use crate::gui::{self, Button};
use crate::hdr;
use crate::screen::{Action, Base, Screen};
use crate::Ctx;

const SLIDER: i32 = 2001;
const AUTO: i32 = 2002;
const GAMMA: i32 = 2003;
const PREV: i32 = 2010;
const DONE: i32 = 2011;
const NEXT: i32 = 2012;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    MaxBrightness,
    PaperWhite,
    Shadows,
}

const PAGES: [Page; 3] = [Page::MaxBrightness, Page::PaperWhite, Page::Shadows];

impl Page {
    fn index(self) -> usize {
        PAGES.iter().position(|p| *p == self).unwrap_or(0)
    }

    fn title(self) -> &'static str {
        match self {
            Page::MaxBrightness => "Max Brightness",
            Page::PaperWhite => "Paper White",
            Page::Shadows => "Shadows",
        }
    }

    /// The instruction lines under the title.
    fn lines(self) -> [&'static str; 3] {
        match self {
            Page::MaxBrightness => [
                "Raise Max Brightness until the round disc disappears,",
                "then lower it until the disc just shows again.",
                "Leave it there: that is the peak of your display.",
            ],
            Page::PaperWhite => [
                "Set Paper White so the white panel looks like paper in",
                "your room: bright, but not glowing. The colours should",
                "look like the game does on an SDR monitor.",
            ],
            Page::Shadows => [
                "The squares are very dark greys on black. Most of them",
                "should show, the first ones not. Grey, washed-out shadows:",
                "use SDR Gamma 2.2; sRGB lifts the dark colours.",
            ],
        }
    }
}

/// The 8-bit codes of the dark squares of the Shadows page (of 255).
pub const SHADOW_CODES: [u8; 8] = [2, 4, 6, 8, 12, 16, 24, 32];

/// The colours of the Paper White page's sample (grass, dirt, stone, sand, water, sky, snow, red wool).
pub const SAMPLE_COLOURS: [u32; 8] = [0x5D9A3A, 0x8B5A2B, 0x7D7D7D, 0xDBCF9B, 0x3F76E4, 0x78A7FF, 0xF0FBFB, 0xA83232];

/// The Max Brightness slider's range (the registry row's) and the Paper White slider's.
const MAX_RANGE: (u16, u16, u16) = (hdr::MAX_NITS_MIN, hdr::MAX_NITS_MAX, 100);
const WHITE_RANGE: (u16, u16, u16) = (hdr::PAPER_WHITE_MIN, hdr::PAPER_WHITE_MAX, 10);

/// The slider position 0..1 of a value in `(min, max, step)`.
pub fn slider_pos(value: u16, range: (u16, u16, u16)) -> f32 {
    let (lo, hi, _) = range;
    (f32::from(value.clamp(lo, hi) - lo) / f32::from(hi - lo)).clamp(0.0, 1.0)
}

/// The value of a slider position: rounded to the step, inside the range.
pub fn slider_value(pos: f32, range: (u16, u16, u16)) -> u16 {
    let (lo, hi, step) = range;
    let raw = f32::from(lo) + pos.clamp(0.0, 1.0) * f32::from(hi - lo);
    let steps = ((raw - f32::from(lo)) / f32::from(step)).round() as u16;
    (lo + steps * step).clamp(lo, hi)
}

/// The areas of a page for a screen of `w` x `h` GUI units: the pattern area (x1, y1, x2, y2) between the instructions and the controls.
pub fn area(w: i32, h: i32) -> (i32, i32, i32, i32) {
    (20, 52, (w - 20).max(21), (h - 70).max(60))
}

/// The max-brightness field inside the area (x1, y1, x2, y2): centred, about 5:4.
pub fn field(w: i32, h: i32) -> (i32, i32, i32, i32) {
    let (x1, y1, x2, y2) = area(w, h);
    let (aw, ah) = (x2 - x1, y2 - y1);
    let fw = (ah * 5 / 4).min(aw);
    let cx = (x1 + x2) / 2;
    (cx - fw / 2, y1, cx - fw / 2 + fw, y2)
}

/// The window pixels of a rect in GUI units at the GUI scale `scale`.
pub fn pixel_rect(r: (i32, i32, i32, i32), scale: i32) -> [f32; 4] {
    let s = scale.max(1) as f32;
    [r.0 as f32 * s, r.1 as f32 * s, r.2 as f32 * s, r.3 as f32 * s]
}

pub struct HdrCalibrationScreen {
    base: Base,
    page: Page,
}

impl HdrCalibrationScreen {
    pub fn new() -> Self {
        HdrCalibrationScreen { base: Base::default(), page: Page::MaxBrightness }
    }

    fn build(&mut self) {
        let (w, h) = (self.base.width, self.base.height);
        self.base.buttons.clear();
        let y = h - 52;
        match self.page {
            Page::MaxBrightness => {
                self.base.buttons.push(Button::slider(SLIDER, w / 2 - 155, y, "", 0.0));
                self.base.buttons.push(Button::sized(AUTO, w / 2 + 5, y, 150, 20, "Auto"));
            }
            Page::PaperWhite => {
                self.base.buttons.push(Button::slider(SLIDER, w / 2 - 155, y, "", 0.0));
                self.base.buttons.push(Button::sized(GAMMA, w / 2 + 5, y, 150, 20, ""));
            }
            Page::Shadows => self.base.buttons.push(Button::sized(GAMMA, w / 2 - 100, y, 200, 20, "")),
        }
        self.base.buttons.push(Button::sized(PREV, w / 2 - 154, h - 28, 98, 20, "Previous"));
        self.base.buttons.push(Button::sized(DONE, w / 2 - 50, h - 28, 100, 20, "Done"));
        self.base.buttons.push(Button::sized(NEXT, w / 2 + 56, h - 28, 98, 20, "Next"));
        self.base.button(PREV).active = self.page != Page::MaxBrightness;
        self.base.button(NEXT).active = self.page != Page::Shadows;
        self.refresh_labels();
    }

    /// The slider's knob and the texts of the sliders and the gamma button follow the live options.
    fn refresh_labels(&mut self) {
        let o = hdr::live();
        let page = self.page;
        for b in self.base.buttons.iter_mut() {
            match b.id {
                SLIDER if page == Page::MaxBrightness => {
                    let (_, max) = o.nits();
                    b.slider = Some(slider_pos(max as u16, MAX_RANGE));
                    b.message = if o.max_nits == 0 { "Max Brightness: Auto".to_string() } else { format!("Max Brightness: {} nits", o.max_nits) };
                }
                SLIDER => {
                    b.slider = Some(slider_pos(o.paper_white, WHITE_RANGE));
                    b.message = format!("Paper White: {} nits", o.paper_white);
                }
                GAMMA => b.message = format!("SDR Gamma: {}", if o.gamma22 { "2.2" } else { "sRGB" }),
                _ => {}
            }
        }
    }

    /// The slider's position (dragged or clicked) to the option; the text follows.
    fn slider_moved(&mut self) {
        let Some(pos) = self.base.buttons.iter().find(|b| b.id == SLIDER).and_then(|b| b.slider) else { return };
        let o = hdr::live();
        let (key, value, now) = match self.page {
            Page::MaxBrightness => ("hdr_max_nits", slider_value(pos, MAX_RANGE), o.max_nits),
            _ => ("hdr_paper_white", slider_value(pos, WHITE_RANGE), o.paper_white),
        };
        // (the Auto notch shows as 1000; the first move off it sets a value, a slider left alone keeps Auto)
        let unchanged = value == now || (key == "hdr_max_nits" && o.max_nits == 0 && value == hdr::AUTO_MAX_NITS);
        if !unchanged {
            gfx_options::edit_many(&[(key, Some(&value.to_string()))]);
        }
        self.refresh_labels();
    }

    fn toggle_gamma(&mut self) {
        let word = if hdr::live().gamma22 { "srgb" } else { "2.2" };
        gfx_options::edit_many(&[("hdr_gamma", Some(word))]);
        self.refresh_labels();
    }
}

impl Default for HdrCalibrationScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for HdrCalibrationScreen {
    fn drop(&mut self) {
        hdr::clear_calibration();
    }
}

/// Fills the rectangle (x1, y1) to (x2, y2) with an RGB colour.
fn rect(ctx: &mut Ctx, r: (i32, i32, i32, i32), rgb: u32) {
    gui::fill(&mut ctx.tess, r.0, r.1, r.2, r.3, (0xFF00_0000 | rgb) as i32);
}

impl Screen for HdrCalibrationScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.build();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (w, h) = (self.base.width, self.base.height);
        // (a dragged slider follows the pointer before it draws, so its text is the new value's)
        if let Some(b) = self.base.buttons.iter_mut().find(|b| b.id == SLIDER && b.dragging) {
            b.slider = Some(((mouse_x - (b.x + 4)) as f32 / (b.width - 8) as f32).clamp(0.0, 1.0));
            self.slider_moved();
        }
        let page = self.page;
        // the page's own background: black for the shadows, a very dark grey elsewhere (every colour is the SDR frame's, 0..1)
        rect(ctx, (0, 0, w, h), if page == Page::Shadows { 0x000000 } else { 0x101010 });
        gui::draw_centered_string(ctx, &format!("HDR Calibration {}/3: {}", page.index() + 1, page.title()), w / 2, 6, 0xFFFFFF);
        for (i, line) in page.lines().iter().enumerate() {
            gui::draw_centered_string(ctx, line, w / 2, 20 + 11 * i as i32, 0xE0E0E0);
        }
        let a = area(w, h);
        match page {
            Page::MaxBrightness => {
                let f = field(w, h);
                // (black under the pattern: an SDR display, or HDR off, shows this instead of it)
                rect(ctx, f, 0x000000);
                if hdr::active() {
                    let (_, max) = hdr::live().nits();
                    hdr::set_calibration(pixel_rect(f, crate::gui_scale_factor(ctx.display_width, ctx.display_height, ctx.options.gui_scale)), max);
                } else {
                    hdr::clear_calibration();
                }
            }
            Page::PaperWhite => {
                hdr::clear_calibration();
                let mid = (a.0 + a.2) / 2;
                let ph = (a.3 - a.1) / 2;
                // left: white (paper white) over the vanilla panel grey, with its dark text
                rect(ctx, (a.0, a.1, mid - 4, a.1 + ph - 2), 0xFFFFFF);
                gui::draw_centered_string(ctx, "Paper white", (a.0 + mid - 4) / 2, a.1 + ph / 2 - 5, 0x202020);
                rect(ctx, (a.0, a.1 + ph + 2, mid - 4, a.3), 0xC6C6C6);
                rect(ctx, (a.0 + 4, a.1 + ph + 6, mid - 8, a.3 - 4), 0x8B8B8B);
                gui::draw_centered_string(ctx, "Panel grey", (a.0 + mid - 4) / 2, a.1 + ph + 2 + (a.3 - a.1 - ph - 2) / 2 - 4, 0xFFFFFF);
                // right: the sample colours in two rows of four, and a grey ramp of 16 steps
                let (sx1, sx2) = (mid + 4, a.2);
                let cw = (sx2 - sx1) / 4;
                let ch = (ph - 2) / 2;
                for (i, c) in SAMPLE_COLOURS.iter().enumerate() {
                    let (cx, cy) = (sx1 + cw * (i as i32 % 4), a.1 + ch * (i as i32 / 4));
                    rect(ctx, (cx, cy, cx + cw - 2, cy + ch - 2), *c);
                }
                let rw = (sx2 - sx1) / 16;
                for i in 0..16 {
                    let g = (i * 255 / 15) as u32;
                    let x = sx1 + rw * i;
                    rect(ctx, (x, a.1 + ph + 2, x + rw, a.3), g << 16 | g << 8 | g);
                }
            }
            Page::Shadows => {
                hdr::clear_calibration();
                let n = SHADOW_CODES.len() as i32;
                let side = ((a.2 - a.0) / (n + 1)).clamp(10, 40);
                let total = side * n + (side / 2) * (n - 1);
                let (mut x, y) = ((a.0 + a.2) / 2 - total / 2, (a.1 + a.3) / 2 - side / 2);
                for code in SHADOW_CODES {
                    let c = u32::from(code);
                    rect(ctx, (x, y, x + side, y + side), c << 16 | c << 8 | c);
                    gui::draw_centered_string(ctx, &code.to_string(), x + side / 2, y + side + 4, 0x303030);
                    x += side + side / 2;
                }
            }
        }
        if !hdr::active() {
            gui::draw_centered_string(ctx, "HDR is not active: switch HDR on here and in Windows, then restart.", w / 2, h - 64, 0xFFFF55);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        let hit = self.base.clicked(ctx, mouse_x, mouse_y, button);
        match hit.first() {
            Some(&SLIDER) => self.slider_moved(),
            Some(&AUTO) => {
                gfx_options::edit_many(&[("hdr_max_nits", Some("0"))]);
                self.refresh_labels();
            }
            Some(&GAMMA) => self.toggle_gamma(),
            Some(&PREV) | Some(&NEXT) => {
                let i = (self.page.index() as i32 + if hit.first() == Some(&NEXT) { 1 } else { -1 }).clamp(0, 2) as usize;
                self.page = PAGES[i];
                self.build();
            }
            Some(&DONE) => return Action::Back,
            _ => {}
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, button: i32) {
        self.base.released(button);
    }

    fn removed(&mut self) {
        hdr::clear_calibration();
        gfx_options::save_if_dirty();
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            Action::Back
        } else {
            Action::None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_values_round_to_the_step_and_stay_in_range() {
        assert_eq!(slider_value(0.0, MAX_RANGE), 400);
        assert_eq!(slider_value(1.0, MAX_RANGE), 4000);
        assert_eq!(slider_value(0.5, MAX_RANGE), 2200);
        assert_eq!(slider_value(-3.0, WHITE_RANGE), 80);
        assert_eq!(slider_value(7.0, WHITE_RANGE), 400);
        assert_eq!(slider_value(0.5, WHITE_RANGE), 240);
        // every step of both sliders comes back out of its own position
        for v in (400..=4000).step_by(100) {
            assert_eq!(slider_value(slider_pos(v, MAX_RANGE), MAX_RANGE), v);
        }
        for v in (80..=400).step_by(10) {
            assert_eq!(slider_value(slider_pos(v, WHITE_RANGE), WHITE_RANGE), v);
        }
        // Auto (1000) sits on the slider at its value; a value outside the range is clamped
        assert_eq!(slider_value(slider_pos(1000, MAX_RANGE), MAX_RANGE), 1000);
        assert_eq!(slider_pos(10, WHITE_RANGE), 0.0);
        assert_eq!(slider_pos(9000, MAX_RANGE), 1.0);
    }

    #[test]
    fn the_ranges_are_those_of_the_registry_rows() {
        use mc_settings::Control;
        let range = |key: &str| match mc_settings::setting(key).map(|s| s.control) {
            Some(Control::Slider { min, max, step, .. }) => (min as u16, max as u16, step as u16),
            other => panic!("{key}: {other:?}"),
        };
        assert_eq!(range("hdr_paper_white"), WHITE_RANGE);
        assert_eq!(range("hdr_max_nits"), MAX_RANGE);
        assert!(matches!(mc_settings::setting("hdr_calibrate").map(|s| s.control), Some(Control::Editor("hdr_calibrate"))));
    }

    #[test]
    fn the_field_and_the_area_fit_any_window_the_game_allows() {
        for (w, h) in [(320, 240), (427, 240), (640, 360), (960, 540), (400, 100), (50, 50)] {
            let a = area(w, h);
            let f = field(w, h);
            assert!(a.0 < a.2 && a.1 < a.3, "{w}x{h}: {a:?}");
            assert!(f.0 >= a.0 && f.2 <= a.2 && f.1 == a.1 && f.3 == a.3 && f.0 < f.2, "{w}x{h}: {f:?} in {a:?}");
        }
        // (the buttons start below the area: 70 units from the bottom, row A at 52)
        assert!(area(640, 360).3 <= 360 - 52 - 8);
    }

    #[test]
    fn the_pixel_rect_is_the_gui_rect_times_the_scale() {
        assert_eq!(pixel_rect((10, 20, 110, 120), 3), [30.0, 60.0, 330.0, 360.0]);
        assert_eq!(pixel_rect((1, 2, 3, 4), 0), [1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn the_shadow_squares_are_dark_and_in_order() {
        assert!(SHADOW_CODES.windows(2).all(|w| w[0] < w[1]));
        assert!(SHADOW_CODES.iter().all(|c| *c <= 32));
        assert_eq!(SAMPLE_COLOURS.len(), 8);
    }

    #[test]
    fn the_pages_have_titles_and_three_lines() {
        for (i, p) in PAGES.iter().enumerate() {
            assert_eq!(p.index(), i);
            assert!(!p.title().is_empty());
            assert!(p.lines().iter().all(|l| !l.is_empty() && l.len() <= 62), "{p:?}");
        }
    }
}
