//! CUSTOM-ART: the Disc Lathe's screen (window type 14, `MenuKind::DiscLathe`). Its own vanilla-style panel (the vanilla container texture, the recessed slot
//! frames, the vanilla buttons, text field and font; ART-UI-VANILLA: the player's inventory and hotbar are vanilla's own, `super::art_panel`), top to bottom:
//!
//! - the disc to write on at (9, 17), the title field between, the written disc at the right;
//! - "Choose...", "Preview" and "Write" (y 38): the system's file picker (a sound or a video file; its sound is read on a worker thread, `crate::custom_disc`;
//!   while that runs the button says "Cancel"), the chosen range played locally, and the write (the range is cut on this PC, converted, made smaller when it is
//!   over the server's size limit, and uploaded);
//! - the waveform of the file (y 58): the selected range lit, the rest dim; the two handles are dragged, and the lit window itself slides when it is dragged
//!   by its middle (LATHE-VIDEO: a file longer than the longest disc shows its whole length and the window of the allowed length); the range never
//!   exceeds the server's longest disc (`mc_disc_audio::move_start` / `move_end` / `move_window`); under it one text line (the range and its length, or what the
//!   lathe is doing, or "Compressed to fit");
//! - the disc colour builder (y 96): the twelve vanilla record labels as small discs (`crate::disc_texture`, each drawn in the chosen colours, the chosen one
//!   framed in white), and the two colours A and B from the sixteen dyes; the Custom Disc item is drawn with them everywhere.
//!
//! The panel is 256 x 240: the 240 is the shortest GUI height the game ever scales to (vanilla's largest panel, the double chest, is 222). The top 144 rows are
//! the lathe's, the bottom 96 vanilla's inventory part.

use crate::container::ContainerState;
use crate::custom_disc;
use crate::disc_texture;
use crate::gui::Button;
use crate::player::SharedPlayer;
use crate::widgets::TextField;
use crate::Ctx;
use mc_core::custom_art::tag::{DiscLook, DISC_PATTERNS, DYE_NAMES, DYE_RGB};
use render_gl::gl;

pub const WIDTH: i32 = 256;
pub const HEIGHT: i32 = 240;

const CHOOSE: i32 = 1;
const WRITE: i32 = 2;
const PREVIEW: i32 = 3;
const MY_ART: i32 = 4;

/// The waveform box (outer, with its border) and the part inside it that maps to time.
pub const WAVE: (i32, i32, i32, i32) = (8, 58, 240, 24);
const WAVE_X: i32 = WAVE.0 + 1;
const WAVE_W: i32 = WAVE.2 - 2;

/// The input (9, 17), the output at the right, then the player's inventory (2-28) and hotbar (29-37).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (9, 17),
        1 => (WIDTH - 25, 17),
        _ => super::art_panel::player_slot(WIDTH, HEIGHT, (i - 2) as i32),
    }
}

/// The pattern cells: 18 x 18 (the 16 x 16 disc in a 1 px frame) at x = 8 + 19 i, y = 96.
const CELL_Y: i32 = 96;
const CELL: i32 = 18;
const CELL_PITCH: i32 = 19;
/// The colour rows: swatches 10 x 11 at x = 20 + 11 i, rows at y = 118 (A) and 131 (B); the pattern's name right of them.
const SWATCH_X: i32 = 20;
const ROW_Y: [i32; 2] = [118, 131];
const NAME_AT: (i32, i32) = (204, 121);
/// The text line under the waveform.
const TEXT_Y: i32 = 86;

/// The pattern cell under the panel point `(x, y)`.
pub fn pattern_at(x: i32, y: i32) -> Option<u8> {
    let i = (x - 8).div_euclid(CELL_PITCH);
    ((0..DISC_PATTERNS as i32).contains(&i) && (x - 8).rem_euclid(CELL_PITCH) < CELL && (CELL_Y..CELL_Y + CELL).contains(&y)).then_some(i as u8)
}

/// The colour swatch under the panel point `(x, y)`: (row 0 = A / 1 = B, dye 0..=15).
pub fn swatch_at(x: i32, y: i32) -> Option<(usize, u8)> {
    let i = (x - SWATCH_X).div_euclid(11);
    if !(0..16).contains(&i) || (x - SWATCH_X).rem_euclid(11) >= 10 {
        return None;
    }
    (0..2).find(|r| (ROW_Y[*r]..ROW_Y[*r] + 11).contains(&y)).map(|r| (r, i as u8))
}

/// The time (seconds) at the panel x `x` of a file `length` seconds long: the waveform spans its whole width.
pub fn time_at(x: i32, length: f64) -> f64 {
    ((x - WAVE_X) as f64 / WAVE_W as f64 * length).clamp(0.0, length.max(0.0))
}

/// The panel x of the time `t`.
pub fn x_of(t: f64, length: f64) -> i32 {
    if length <= 0.0 {
        return WAVE_X;
    }
    WAVE_X + (t / length * WAVE_W as f64).round() as i32
}

/// Which handle a press at panel x `x` takes: the nearer one (the start on a tie while both are at the same place and the press is left of it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Start,
    End,
    /// The lit window between the handles: dragging it slides both.
    Body,
}

/// How near an edge (px) a press still takes that handle and not the window.
const EDGE_GRIP: i32 = 4;

/// What a press at panel x `x` takes: the window when it is inside it and clear of both edges, else the nearer handle.
pub fn grab(range: (f64, f64), x: i32, length: f64) -> Handle {
    let (a, b) = (x_of(range.0, length), x_of(range.1, length));
    if x > a + EDGE_GRIP && x < b - EDGE_GRIP {
        Handle::Body
    } else {
        nearest_handle(range, x, length)
    }
}

pub fn nearest_handle(range: (f64, f64), x: i32, length: f64) -> Handle {
    let (a, b) = (x_of(range.0, length), x_of(range.1, length));
    if (x - a).abs() < (x - b).abs() || ((x - a).abs() == (x - b).abs() && x < a) {
        Handle::Start
    } else {
        Handle::End
    }
}

/// The screen's own state.
pub struct State {
    pub field: TextField,
    choose: Button,
    preview: Button,
    write: Button,
    /// The panel's origin on the screen.
    origin: (i32, i32),
    /// The file name the title was last taken from (a new file gives its name to an untouched field).
    titled_from: String,
    /// The disc colour builder's choice.
    pub look: DiscLook,
    /// The handle being dragged.
    drag: Option<Handle>,
    /// While the window is dragged: how far into it (seconds) the press was.
    grab_offset: f64,
    /// The "My Art" button (ART-MANAGE M3) and whether it was pressed (the container screen opens the list).
    my_art: Button,
    open_my_art: bool,
    /// The waveform's columns and the file (its `source_id`) they were made for.
    cols: Vec<f32>,
    cols_for: u64,
}

impl State {
    pub fn new(ctx: &Ctx, st: &ContainerState, old: Option<State>) -> Self {
        let mut field = TextField::new(st.x + 36, st.y + 21, 186, 12);
        field.editable_color = -1;
        field.uneditable_color = -1;
        field.has_border = false;
        field.set_max_length(mc_core::custom_art::tag::TEXT_MAX);
        let (mut titled_from, mut look) = (String::new(), DiscLook::default());
        if let Some(o) = old {
            field.set_text(&ctx.font, &o.field.text());
            titled_from = o.titled_from;
            look = o.look;
        }
        field.set_focused(false);
        let (x, y) = (st.x, st.y);
        Self {
            field,
            choose: Button::sized(CHOOSE, x + 8, y + 38, 78, 16, "Choose..."),
            preview: Button::sized(PREVIEW, x + 90, y + 38, 78, 16, "Preview"),
            write: Button::sized(WRITE, x + 172, y + 38, 76, 16, "Write"),
            origin: (x, y),
            titled_from,
            look,
            drag: None,
            grab_offset: 0.0,
            my_art: Button::sized(MY_ART, x + WIDTH - 62, y + 3, 54, 12, "My Art"),
            open_my_art: false,
            cols: Vec::new(),
            cols_for: 0,
        }
    }

    /// Whether "My Art" was pressed since the last call.
    pub fn take_open_my_art(&mut self) -> bool {
        std::mem::take(&mut self.open_my_art)
    }

    /// Each frame / tick: the buttons follow the lathe, a new file names the title, the output tells whether the write happened, the waveform follows the file.
    pub fn poll(&mut self, ctx: &Ctx, player: &SharedPlayer) {
        let (input_ok, output) = {
            let p = player.borrow();
            (p.open_slot(0).is_some_and(|s| mc_core::custom_art::lathe_accepts(&s)), p.open_slot(1))
        };
        custom_disc::lathe_output(output.as_ref());
        custom_disc::preview_tick();
        let (can_pick, working, loaded, previewing, file, source_id) = custom_disc::lathe(|l| (l.can_pick(), l.working(), l.source.is_some(), l.preview, l.file_name.clone(), l.source_id));
        self.choose.active = can_pick || working;
        self.choose.message = if working { "Cancel".into() } else { "Choose...".into() };
        self.preview.active = loaded && (can_pick || previewing);
        self.preview.message = if previewing { "Stop".into() } else { "Preview".into() };
        self.write.active = loaded && can_pick && input_ok && output.is_none();
        if !file.is_empty() && file != self.titled_from {
            let suggested = custom_disc::title_of(&self.titled_from);
            if self.field.text().is_empty() || self.field.text() == suggested {
                self.field.set_text(&ctx.font, &custom_disc::title_of(&file));
            }
            self.titled_from = file;
        }
        if source_id != self.cols_for {
            self.cols = custom_disc::lathe(|l| l.source.as_ref().map(|s| s.wave.columns(0.0, s.wave.length, WAVE_W as usize)).unwrap_or_default());
            self.cols_for = source_id;
        }
    }

    /// A left click: the buttons (true when one took it), the waveform, the builder, then the field.
    pub fn click(&mut self, ctx: &mut Ctx, player: &SharedPlayer, mouse_x: i32, mouse_y: i32) -> bool {
        if self.my_art.mouse_clicked(ctx, mouse_x, mouse_y) {
            crate::sound::click();
            self.open_my_art = true;
            return true;
        }
        if self.choose.mouse_clicked(ctx, mouse_x, mouse_y) {
            crate::sound::click();
            // (while the file is read or the disc made, the button stops that)
            if custom_disc::lathe(|l| l.working()) {
                custom_disc::lathe(|l| l.cancel());
            } else {
                custom_disc::pick_file();
            }
            return true;
        }
        if self.preview.mouse_clicked(ctx, mouse_x, mouse_y) {
            crate::sound::click();
            custom_disc::toggle_preview();
            return true;
        }
        if self.write.mouse_clicked(ctx, mouse_x, mouse_y) {
            crate::sound::click();
            let window = player.borrow().open.as_ref().map_or(0, |o| o.network_id);
            custom_disc::request_write(window as u8, mc_core::custom_art::tag::SIGNAL_DEFAULT as u8, self.look, &self.field.text());
            return true;
        }
        let (px, py) = (mouse_x - self.origin.0, mouse_y - self.origin.1);
        // the waveform: the nearer handle follows the press
        if (WAVE.0..WAVE.0 + WAVE.2).contains(&px) && (WAVE.1..WAVE.1 + WAVE.3).contains(&py) {
            let grabbed = custom_disc::lathe(|l| {
                let s = l.source.as_ref()?;
                if !l.can_pick() {
                    return None;
                }
                let h = grab(l.range, px, s.wave.length);
                Some((h, time_at(px, s.wave.length) - l.range.0))
            });
            if let Some((h, offset)) = grabbed {
                self.drag = Some(h);
                self.grab_offset = offset;
                self.dragged(mouse_x);
            }
            return true;
        }
        if let Some(p) = pattern_at(px, py) {
            crate::sound::click();
            self.look.pattern = p;
            return true;
        }
        if let Some((row, dye)) = swatch_at(px, py) {
            crate::sound::click();
            if row == 0 {
                self.look.color_a = dye;
            } else {
                self.look.color_b = dye;
            }
            return true;
        }
        self.field.mouse_clicked(ctx, mouse_x, mouse_y, 0);
        false
    }

    /// The mouse moved with the button held: a handle follows it.
    pub fn dragged(&mut self, mouse_x: i32) {
        let Some(h) = self.drag else { return };
        let px = mouse_x - self.origin.0;
        let offset = self.grab_offset;
        custom_disc::lathe(|l| {
            let Some(length) = l.source.as_ref().map(|s| s.wave.length) else { return };
            let t = time_at(px, length);
            match h {
                Handle::Start => l.set_start(t),
                Handle::End => l.set_end(t),
                Handle::Body => l.set_window(t - offset),
            }
        });
    }

    /// The button went up.
    pub fn released(&mut self) {
        self.drag = None;
    }

    pub fn render_buttons(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        self.choose.render(ctx, mouse_x, mouse_y);
        self.preview.render(ctx, mouse_x, mouse_y);
        self.write.render(ctx, mouse_x, mouse_y);
        self.my_art.render(ctx, mouse_x, mouse_y);
    }

    /// The name of what the mouse is over in the builder (it replaces the text line while the mouse is there).
    fn hovered(&self, mouse_x: i32, mouse_y: i32) -> Option<String> {
        let (px, py) = (mouse_x - self.origin.0, mouse_y - self.origin.1);
        if let Some(p) = pattern_at(px, py) {
            return Some(format!("Pattern: {}", disc_texture::NAMES[p as usize]));
        }
        swatch_at(px, py).map(|(row, dye)| format!("Colour {}: {}", if row == 0 { 'A' } else { 'B' }, DYE_NAMES[dye as usize]))
    }
}

/// A recessed slot frame around the item origin (sx, sy).
fn slot_frame(ctx: &mut Ctx, sx: i32, sy: i32) {
    crate::gui::fill(&mut ctx.tess, sx, sy, sx + 18, sy + 18, 0xFFFFFFFFu32 as i32);
    crate::gui::fill(&mut ctx.tess, sx - 1, sy - 1, sx + 17, sy + 17, 0xFF373737u32 as i32);
    crate::gui::fill(&mut ctx.tess, sx, sy, sx + 16, sy + 16, 0xFF8B8B8Bu32 as i32);
}

fn fill(ctx: &mut Ctx, x1: i32, y1: i32, x2: i32, y2: i32, c: u32) {
    crate::gui::fill(&mut ctx.tess, x1, y1, x2, y2, c as i32);
}

/// A disc picture (16 x 16 ARGB) at `(x, y)` scaled `scale` times; runs of equal pixels in a row are one rectangle.
fn draw_disc(ctx: &mut Ctx, x: i32, y: i32, scale: i32, px: &[u32; 256]) {
    for row in 0..16usize {
        let mut col = 0usize;
        while col < 16 {
            let c = px[row * 16 + col];
            let mut end = col + 1;
            while end < 16 && px[row * 16 + end] == c {
                end += 1;
            }
            if c >> 24 != 0 {
                fill(ctx, x + col as i32 * scale, y + row as i32 * scale, x + end as i32 * scale, y + (row as i32 + 1) * scale, c);
            }
            col = end;
        }
    }
}

/// The panel, the slots, the title field's backdrop, the waveform, the colour builder.
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, state: Option<&State>) {
    let (x, y) = (st.x, st.y);
    super::art_panel::render_panel(ctx, st, WIDTH, HEIGHT);
    for i in 0..2 {
        let (sx, sy) = slot_pos(i);
        slot_frame(ctx, x + sx, y + sy);
    }
    // the arrows from the disc to the title and from the title to the written disc are the field's ends; the field's backdrop (as the anvil's)
    fill(ctx, x + 32, y + 17, x + WIDTH - 30, y + 33, 0xFFA0A0A0);
    fill(ctx, x + 33, y + 18, x + WIDTH - 31, y + 32, 0xFF000000);
    // the waveform
    let (wx, wy, ww, wh) = (x + WAVE.0, y + WAVE.1, WAVE.2, WAVE.3);
    fill(ctx, wx - 1, wy - 1, wx + ww + 1, wy + wh + 1, 0xFF373737);
    fill(ctx, wx, wy, wx + ww, wy + wh, 0xFF101010);
    let (range, length, loaded) = custom_disc::lathe(|l| (l.range, l.source.as_ref().map_or(0.0, |s| s.wave.length), l.source.is_some()));
    let mid = wy + wh / 2;
    if loaded {
        let state_cols = state.map(|s| s.cols.as_slice()).unwrap_or(&[]);
        let (a, b) = (x_of(range.0, length), x_of(range.1, length));
        // the selected part is lit
        fill(ctx, x + a, wy, x + b, wy + wh, 0xFF1C2A1C);
        for (i, c) in state_cols.iter().enumerate() {
            let px = x + WAVE_X + i as i32;
            let half = ((c.clamp(0.0, 1.0) * (wh / 2 - 2) as f32).ceil() as i32).max(if *c > 0.0 { 1 } else { 0 });
            let lit = px >= x + a && px < x + b;
            if half > 0 {
                fill(ctx, px, mid - half, px + 1, mid + half, if lit { 0xFF55DD55 } else { 0xFF5A5A5A });
            }
        }
        fill(ctx, wx, mid, wx + ww, mid + 1, 0xFF303030);
        // the handles: a bar with a grip at both ends
        for px in [x + a, x + b] {
            fill(ctx, px - 1, wy, px + 1, wy + wh, 0xFFFFFF55);
            fill(ctx, px - 3, wy, px + 3, wy + 4, 0xFFFFFF55);
            fill(ctx, px - 3, wy + wh - 4, px + 3, wy + wh, 0xFFFFFF55);
        }
    }
    // the colour builder: the twelve labels (each disc in the chosen colours), the two rows of dyes
    if let Some(s) = state {
        for p in 0..DISC_PATTERNS {
            let cx = x + 8 + p as i32 * CELL_PITCH;
            let selected = s.look.pattern == p;
            fill(ctx, cx, y + CELL_Y, cx + CELL, y + CELL_Y + CELL, if selected { 0xFFFFFFFF } else { 0xFF373737 });
            fill(ctx, cx + 1, y + CELL_Y + 1, cx + CELL - 1, y + CELL_Y + CELL - 1, 0xFF8B8B8B);
            let px = disc_texture::composite(DiscLook { pattern: p, ..s.look });
            draw_disc(ctx, cx + 1, y + CELL_Y + 1, 1, &px);
        }
        for (row, row_y) in ROW_Y.iter().enumerate() {
            let chosen = if row == 0 { s.look.color_a } else { s.look.color_b };
            for dye in 0..16u8 {
                let sx = x + SWATCH_X + dye as i32 * 11;
                let sy = y + row_y;
                if dye == chosen {
                    fill(ctx, sx - 1, sy - 1, sx + 11, sy + 12, 0xFFFFFFFF);
                    fill(ctx, sx, sy, sx + 10, sy + 11, 0xFF000000);
                    fill(ctx, sx + 1, sy + 1, sx + 9, sy + 10, 0xFF000000 | DYE_RGB[dye as usize]);
                } else {
                    fill(ctx, sx, sy, sx + 10, sy + 11, 0xFF373737);
                    fill(ctx, sx + 1, sy + 1, sx + 9, sy + 10, 0xFF000000 | DYE_RGB[dye as usize]);
                }
            }
        }
    }
}

/// "Disc Lathe", the title field's hint, the text line under the waveform, the pattern's name and the colour rows' letters.
pub fn render_labels(ctx: &mut Ctx, title: &str, state: Option<&State>, mouse_x: i32, mouse_y: i32) {
    unsafe { gl::Disable(gl::LIGHTING) };
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, title, 8, 5, 4210752, false);
    if state.is_some_and(|s| s.field.text().is_empty() && !s.field.is_focused()) {
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, "Title", 37, 23, 0x707070, false);
    }
    let (range, loaded, max, ready, line, error, note, hint) = custom_disc::lathe(|l| {
        let (line, error) = l.line();
        (l.range, l.source.is_some(), l.options().max_secs, matches!(l.status, custom_disc::Status::Ready), line, error, l.compressed_note(), l.hint_section)
    });
    let right_edge = WAVE.0 + WAVE.2;
    let hovered = state.and_then(|s| s.hovered(mouse_x, mouse_y));
    if let (Some(h), true) = (hovered.as_ref(), !error) {
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, h, 8, TEXT_Y, 4210752, false);
    } else if loaded && ready {
        // the range and its length against the longest disc (or: the disc was made smaller to fit; or: the file is longer than a disc, drag the window)
        let left = match (note, hint) {
            (Some(n), _) => n,
            (None, true) => "Drag to choose a part".to_string(),
            _ => format!("{} - {}", mc_disc_audio::mmss_tenths(range.0), mc_disc_audio::mmss_tenths(range.1)),
        };
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &left, 8, TEXT_Y, 4210752, false);
        let right = format!("{} / {}", mc_disc_audio::mmss_tenths(range.1 - range.0), mc_disc_audio::mmss(max));
        let w = ctx.font.width(&right);
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &right, right_edge - w, TEXT_Y, 4210752, false);
    } else {
        // what the lathe is doing (or the error), cut to the width
        let mut line = line;
        while !line.is_empty() && ctx.font.width(&line) > WAVE.2 {
            line.pop();
        }
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &line, 8, TEXT_Y, if error { 0xA02020 } else { 4210752 }, false);
    }
    if let Some(s) = state {
        let name = disc_texture::NAMES[s.look.pattern.min(DISC_PATTERNS - 1) as usize];
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, name, NAME_AT.0, NAME_AT.1, 4210752, false);
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, "A", 9, ROW_Y[0] + 2, 4210752, false);
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, "B", 9, ROW_Y[1] + 2, 4210752, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waveform_maps_time_to_x_and_back() {
        let len = 200.0;
        assert_eq!(x_of(0.0, len), WAVE_X);
        assert_eq!(x_of(len, len), WAVE_X + WAVE_W);
        assert_eq!(time_at(WAVE_X, len), 0.0);
        assert!((time_at(WAVE_X + WAVE_W / 2, len) - 100.0).abs() < 1e-9);
        // outside the box: clamped to the file
        assert_eq!(time_at(-50, len), 0.0);
        assert_eq!(time_at(5000, len), len);
        assert_eq!(x_of(1.0, 0.0), WAVE_X, "an empty file");
        // a round trip lands within a pixel's share of the file
        for t in [0.0, 12.5, 99.9, 200.0] {
            assert!((time_at(x_of(t, len), len) - t).abs() <= len / WAVE_W as f64, "{t}");
        }
    }

    #[test]
    fn a_press_takes_the_nearer_handle() {
        let len = 200.0;
        let range = (50.0, 150.0);
        let (a, b) = (x_of(50.0, len), x_of(150.0, len));
        assert_eq!(nearest_handle(range, a - 30, len), Handle::Start);
        assert_eq!(nearest_handle(range, a + 3, len), Handle::Start);
        assert_eq!(nearest_handle(range, b - 3, len), Handle::End);
        assert_eq!(nearest_handle(range, b + 40, len), Handle::End);
        assert_eq!(nearest_handle(range, (a + b) / 2 + 2, len), Handle::End);
        // both handles at one place: a press left of them takes the start, right of them the end
        let same = (60.0, 60.0);
        let x = x_of(60.0, len);
        assert_eq!(nearest_handle(same, x - 4, len), Handle::Start);
        assert_eq!(nearest_handle(same, x + 4, len), Handle::End);
    }

    #[test]
    fn a_press_in_the_middle_of_the_window_slides_it_and_one_at_an_edge_takes_the_handle() {
        let len = 1000.0;
        let range = (100.0, 460.0);
        let (a, b) = (x_of(100.0, len), x_of(460.0, len));
        assert_eq!(grab(range, (a + b) / 2, len), Handle::Body);
        assert_eq!(grab(range, a + EDGE_GRIP + 1, len), Handle::Body);
        assert_eq!(grab(range, b - EDGE_GRIP - 1, len), Handle::Body);
        assert_eq!(grab(range, a + EDGE_GRIP, len), Handle::Start);
        assert_eq!(grab(range, a + 1, len), Handle::Start);
        assert_eq!(grab(range, a - 20, len), Handle::Start);
        assert_eq!(grab(range, b - EDGE_GRIP, len), Handle::End);
        assert_eq!(grab(range, b + 20, len), Handle::End);
        // a window narrower than the two grips has no middle
        let thin = (500.0, 502.0);
        let x = x_of(501.0, len);
        assert_ne!(grab(thin, x, len), Handle::Body);
    }

    #[test]
    fn the_builder_cells_and_swatches_are_found() {
        for p in 0..DISC_PATTERNS {
            assert_eq!(pattern_at(8 + p as i32 * CELL_PITCH + 9, CELL_Y + 9), Some(p));
            assert_eq!(pattern_at(8 + p as i32 * CELL_PITCH, CELL_Y), Some(p), "the cell's corner");
            assert_eq!(pattern_at(8 + p as i32 * CELL_PITCH + CELL - 1, CELL_Y + CELL - 1), Some(p), "the cell's far corner");
        }
        assert_eq!(pattern_at(8 + CELL, CELL_Y + 9), None, "the gap between cells");
        assert_eq!(pattern_at(8 + DISC_PATTERNS as i32 * CELL_PITCH, CELL_Y + 9), None, "right of the last");
        assert_eq!(pattern_at(7, CELL_Y + 9), None, "left of the first");
        assert_eq!(pattern_at(10, CELL_Y - 1), None);
        assert_eq!(pattern_at(10, CELL_Y + CELL), None);
        // twelve cells fit the panel
        const { assert!(8 + DISC_PATTERNS as i32 * CELL_PITCH <= WIDTH - 8) };
        for (row, row_y) in ROW_Y.iter().enumerate() {
            for dye in 0..16u8 {
                assert_eq!(swatch_at(SWATCH_X + dye as i32 * 11 + 5, row_y + 5), Some((row, dye)));
            }
        }
        assert_eq!(swatch_at(SWATCH_X + 16 * 11, ROW_Y[0] + 5), None);
        assert_eq!(swatch_at(SWATCH_X - 1, ROW_Y[0] + 5), None);
        assert_eq!(swatch_at(SWATCH_X + 10, ROW_Y[0] + 5), None, "the gap between swatches");
        assert_eq!(swatch_at(SWATCH_X + 5, ROW_Y[0] + 12), None);
    }

    #[test]
    fn every_slot_is_inside_the_panel_and_clear_of_the_other_rows() {
        for i in 0..38 {
            let (sx, sy) = slot_pos(i);
            assert!(sx >= 1 && sx + 16 <= WIDTH - 3 && sy >= 1 && sy + 16 <= HEIGHT - 3, "slot {i} at {sx},{sy}");
        }
        // the inventory is vanilla's (centred, 18 apart, the hotbar 58 below), and the panel is no taller than the shortest GUI (240)
        assert_eq!(slot_pos(2), (40 + 8, HEIGHT - 82));
        assert_eq!(slot_pos(2 + 27), (40 + 8, HEIGHT - 24));
        assert_eq!(slot_pos(2 + 9), (40 + 8, HEIGHT - 82 + 18));
        const { assert!(HEIGHT <= 240) };
        // the lathe's own part ends above the vanilla part (its first rows, where vanilla draws the "Inventory" label)
        let top = HEIGHT - super::super::art_panel::STRIP;
        assert!(ROW_Y[1] + 12 <= top && CELL_Y + CELL < ROW_Y[0]);
        // the waveform and the builder do not overlap
        assert!(WAVE.1 + WAVE.3 < TEXT_Y && TEXT_Y + 8 < CELL_Y);
        assert!(NAME_AT.0 > SWATCH_X + 16 * 11 && NAME_AT.0 + 7 * 6 < WIDTH - 3, "the pattern's name is right of the colour rows");
    }
}
