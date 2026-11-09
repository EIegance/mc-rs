//! CUSTOM-ART: the Easel's screen (window type 13, `MenuKind::Easel`; the top part is plain panels drawn with fills; the panel and the player's inventory and
//! hotbar are vanilla's own, `super::art_panel`).
//! The left is the live preview of the painting as it will be stored (the picture made to the chosen size, 16 pixels per block by default); the right
//! is five buttons that cycle through the choices (size, detail, crop / fit / stretch, the look, the canvas colour) and "Choose Image..." (the system's file
//! picker; the picture is read and rendered on a worker thread, `crate::custom_painting`); under them the title field, the Painting and dye slots, "Paint"
//! (enabled with a painting rendered, the materials in and the output empty; a creative player needs no materials) and the written painting's slot.
//!
//! **Crop mode** (EASEL-SHAPES; the "Crop" shape, the default): a drag on the preview pans the picture under the painting's window, the mouse wheel over it zooms
//! around the cursor, and the preview follows (`custom_painting::view_changed`). **Transparent canvas**: the Canvas button's third choice; the preview then has no
//! frame and a checkerboard behind the cutout picture.

use crate::container::ContainerState;
use crate::custom_painting;
use crate::gui::Button;
use crate::player::SharedPlayer;
use crate::widgets::TextField;
use crate::Ctx;
use mc_art_image::{Background, Filter, Fit, Palette};
use mc_core::custom_art::{self, SIZES};
use render_gl::gl;

pub const WIDTH: i32 = 200;
/// (the top part is 144 tall, then vanilla's 96 rows of inventory)
pub const HEIGHT: i32 = 240;

const CHOOSE: i32 = 1;
const PAINT: i32 = 2;
const SIZE: i32 = 3;
const DETAIL: i32 = 4;
const FIT: i32 = 5;
const LOOK: i32 = 6;
const CANVAS: i32 = 7;
const MY_ART: i32 = 8;

/// The preview's box.
const PREVIEW: (i32, i32, i32, i32) = (8, 16, 88, 56);

/// The Painting slot (9, 114), the dye (31, 114), the written painting (173, 114), then the player's inventory (3-29) and hotbar (30-38).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (9, 114),
        1 => (31, 114),
        2 => (173, 114),
        _ => {
            super::art_panel::player_slot(WIDTH, HEIGHT, (i - 3) as i32)
        }
    }
}

/// The screen's own state.
pub struct State {
    pub field: TextField,
    choose: Button,
    paint: Button,
    size: Button,
    detail: Button,
    fit: Button,
    look: Button,
    canvas: Button,
    /// The file name the title was last taken from (a new file gives its name to an untouched field).
    titled_from: String,
    /// What is missing for "Paint" (shown under the slots), if anything.
    hint: Option<String>,
    /// The texture key of the preview last drawn (the one before it is dropped).
    shown: Option<String>,
    /// The window's corner (the buttons and the preview are placed from it).
    origin: (i32, i32),
    /// A drag of the picture in the preview is running: the cursor's position at the last frame.
    drag: Option<(i32, i32)>,
    /// The "My Art" button (ART-MANAGE M3) and whether it was pressed (the container screen opens the list).
    my_art: Button,
    open_my_art: bool,
}

/// The canvas choices, in the Canvas button's order.
const CANVASES: [Background; 3] = [Background::White, Background::Black, Background::Clear];

fn canvas_name(b: Background) -> &'static str {
    match b {
        Background::White => "White",
        Background::Black => "Black",
        Background::Clear => "Clear",
    }
}

/// The picture's box in the preview (x, y, width, height from the window's corner): as large as fits the preview area, in the painting's shape, centred.
pub fn picture_box(iw: i32, ih: i32) -> (i32, i32, i32, i32) {
    let (bx, by, bw, bh) = PREVIEW;
    let scale = (bw as f32 / iw.max(1) as f32).min(bh as f32 / ih.max(1) as f32);
    let (dw, dh) = (((iw as f32 * scale) as i32).max(1), ((ih as f32 * scale) as i32).max(1));
    (bx + (bw - dw) / 2, by + (bh - dh) / 2, dw, dh)
}

/// Whether the point (from the window's corner) is in the preview area, where the wheel zooms.
pub fn in_preview(rx: i32, ry: i32) -> bool {
    rx >= PREVIEW.0 && rx < PREVIEW.0 + PREVIEW.2 && ry >= PREVIEW.1 && ry < PREVIEW.1 + PREVIEW.3
}

/// A drag of the cursor by `dx` / `dy` GUI pixels over a picture box of `bw` x `bh`, as the fractions of the picture the crop pans by.
pub fn drag_fractions(dx: i32, dy: i32, bw: i32, bh: i32) -> (f64, f64) {
    (dx as f64 / bw.max(1) as f64, dy as f64 / bh.max(1) as f64)
}

/// The zoom of one wheel event (120 per notch, positive = away from the player = in): 12 % a notch.
pub fn wheel_factor(delta: i32) -> f64 {
    1.12f64.powf(delta as f64 / 120.0)
}

/// Draws a checkerboard of 4 pixel squares in the box (behind a transparent painting).
fn checkerboard(ctx: &mut Ctx, x: i32, y: i32, w: i32, h: i32) {
    crate::gui::fill(&mut ctx.tess, x, y, x + w, y + h, 0xFFB8B8B8u32 as i32);
    let mut cy = 0;
    while cy < h {
        let mut cx = if (cy / 4) % 2 == 0 { 4 } else { 0 };
        while cx < w {
            crate::gui::fill(&mut ctx.tess, x + cx, y + cy, x + (cx + 4).min(w), y + (cy + 4).min(h), 0xFF8E8E8Eu32 as i32);
            cx += 8;
        }
        cy += 4;
    }
}

fn cycle<T: Copy + PartialEq>(list: &[T], now: T) -> T {
    let i = list.iter().position(|v| *v == now).map_or(0, |i| (i + 1) % list.len());
    list[i]
}

/// The look choices: (filter, palette) and their names.
const LOOKS: [(Filter, Palette, &str); 4] =
    [(Filter::Box, Palette::Off, "Smooth"), (Filter::Nearest, Palette::Off, "Crisp"), (Filter::Box, Palette::Map, "Map colours"), (Filter::Box, Palette::MapDither, "Map dither")];

impl State {
    pub fn new(ctx: &Ctx, st: &ContainerState, old: Option<State>) -> Self {
        let mut field = TextField::new(st.x + 11, st.y + 97, 178, 12);
        field.editable_color = -1;
        field.uneditable_color = -1;
        field.has_border = false;
        field.set_max_length(custom_art::tag::TEXT_MAX);
        let (mut titled_from, mut shown) = (String::new(), None);
        if let Some(o) = old {
            field.set_text(&ctx.font, &o.field.text());
            titled_from = o.titled_from;
            shown = o.shown;
        }
        field.set_focused(false);
        let (x, y) = (st.x, st.y);
        let (px, w) = (x + 102, 90);
        Self {
            field,
            choose: Button::sized(CHOOSE, x + 8, y + 76, 88, 14, "Choose Image..."),
            paint: Button::sized(PAINT, x + 56, y + 114, 112, 18, "Paint"),
            size: Button::sized(SIZE, px, y + 16, w, 14, ""),
            detail: Button::sized(DETAIL, px, y + 31, w, 14, ""),
            fit: Button::sized(FIT, px, y + 46, w, 14, ""),
            look: Button::sized(LOOK, px, y + 61, w, 14, ""),
            canvas: Button::sized(CANVAS, px, y + 76, w, 14, ""),
            titled_from,
            hint: None,
            shown,
            origin: (x, y),
            drag: None,
            my_art: Button::sized(MY_ART, x + WIDTH - 62, y + 2, 54, 12, "My Art"),
            open_my_art: false,
        }
    }

    /// Whether "My Art" was pressed since the last call.
    pub fn take_open_my_art(&mut self) -> bool {
        std::mem::take(&mut self.open_my_art)
    }

    /// Each frame / tick: the buttons follow the Easel, a new file names the title, the output tells whether the paint happened.
    pub fn poll(&mut self, ctx: &mut Ctx, player: &SharedPlayer) {
        let (size_now, creative, materials, output) = {
            let p = player.borrow();
            let size_now = custom_painting::easel(|e| e.size);
            let cost = custom_art::dye_cost(size_now.0, size_now.1);
            let painting = p.open_slot(0).is_some_and(|s| s.id == custom_art::PAINTING_ITEM && s.size >= 1);
            let dye = p.open_slot(1).is_some_and(|s| s.id == custom_art::DYE_ITEM && s.size >= cost);
            (size_now, p.creative, (painting, dye), p.open_slot(2))
        };
        custom_painting::easel_output(output.as_ref());
        let cost = custom_art::dye_cost(size_now.0, size_now.1);
        let (can_pick, can_paint, file, opts) = custom_painting::easel(|e| (e.can_pick(), e.can_paint(), e.file_name.clone(), e.opts));
        let have_materials = creative || (materials.0 && materials.1);
        self.choose.active = can_pick;
        self.paint.active = can_paint && have_materials && output.is_none();
        for b in [&mut self.size, &mut self.detail, &mut self.fit, &mut self.look, &mut self.canvas] {
            b.active = can_pick;
        }
        self.hint = if can_paint && !have_materials {
            Some(match (materials.0, materials.1) {
                (false, false) => format!("Needs a Painting and {cost} dye"),
                (false, true) => "Needs a Painting".to_string(),
                _ => format!("Needs {cost} dye"),
            })
        } else if can_paint && output.is_some() {
            Some("Take the painting first".to_string())
        } else {
            None
        };
        self.size.message = format!("Size: {} x {}", size_now.0, size_now.1);
        self.detail.message = format!("Detail: {} px", opts.px);
        self.fit.message = format!("Shape: {}", match opts.fit {
            Fit::Fill => "Crop",
            Fit::Letterbox => "Fit",
            Fit::Stretch => "Stretch",
        });
        let look = LOOKS.iter().find(|(f, p, _)| *f == opts.filter && *p == opts.palette).map_or(LOOKS[0].2, |l| l.2);
        self.look.message = format!("Look: {look}");
        self.canvas.message = format!("Canvas: {}", canvas_name(opts.background));
        if !file.is_empty() && file != self.titled_from {
            let suggested = crate::custom_disc::title_of(&self.titled_from);
            if self.field.text().is_empty() || self.field.text() == suggested {
                self.field.set_text(&ctx.font, &crate::custom_disc::title_of(&file));
            }
            self.titled_from = file;
        }
        // the preview texture of an older render is dropped
        let key = custom_painting::preview_key();
        if key != self.shown {
            if let Some(old) = self.shown.take() {
                ctx.textures.remove(&old);
            }
            self.shown = key;
        }
    }

    /// A left click: the buttons (true when one took it), then the field.
    pub fn click(&mut self, ctx: &mut Ctx, player: &SharedPlayer, mouse_x: i32, mouse_y: i32) -> bool {
        if self.my_art.mouse_clicked(ctx, mouse_x, mouse_y) {
            crate::sound::click();
            self.open_my_art = true;
            return true;
        }
        if self.choose.mouse_clicked(ctx, mouse_x, mouse_y) {
            crate::sound::click();
            custom_painting::pick_file();
            return true;
        }
        if self.paint.mouse_clicked(ctx, mouse_x, mouse_y) {
            crate::sound::click();
            let window = player.borrow().open.as_ref().map_or(0, |o| o.network_id);
            custom_painting::request_write(window as u8, &self.field.text());
            return true;
        }
        let mut changed = false;
        if self.size.mouse_clicked(ctx, mouse_x, mouse_y) {
            custom_painting::easel(|e| e.size = cycle(&SIZES, e.size));
            changed = true;
        } else if self.detail.mouse_clicked(ctx, mouse_x, mouse_y) {
            custom_painting::easel(|e| {
                let max = e.max_px();
                let list: Vec<u32> = mc_art_image::PX_CHOICES.iter().copied().filter(|p| *p <= max).collect();
                e.opts.px = cycle(&list, e.opts.px);
            });
            changed = true;
        } else if self.fit.mouse_clicked(ctx, mouse_x, mouse_y) {
            custom_painting::easel(|e| e.opts.fit = cycle(&[Fit::Fill, Fit::Letterbox, Fit::Stretch], e.opts.fit));
            changed = true;
        } else if self.look.mouse_clicked(ctx, mouse_x, mouse_y) {
            custom_painting::easel(|e| {
                let now = LOOKS.iter().position(|(f, p, _)| *f == e.opts.filter && *p == e.opts.palette).unwrap_or(0);
                let (f, p, _) = LOOKS[(now + 1) % LOOKS.len()];
                (e.opts.filter, e.opts.palette) = (f, p);
            });
            changed = true;
        } else if self.canvas.mouse_clicked(ctx, mouse_x, mouse_y) {
            custom_painting::easel(|e| {
                e.opts.background = cycle(&CANVASES, e.opts.background);
                // (the zoom-out below the picture is only for a transparent canvas)
                if let Some(f) = e.crop_frame() {
                    e.opts.view = f.clamp(e.opts.view);
                }
            });
            changed = true;
        }
        if changed {
            crate::sound::click();
            custom_painting::changed();
            return true;
        }
        // a press on the picture in the preview starts a drag (the Crop shape only)
        if let Some((bx, by, bw, bh)) = custom_painting::easel(|e| e.crop_frame().and(e.rendered.as_ref()).map(|(i, _)| picture_box(i.width as i32, i.height as i32))) {
            let (rx, ry) = (mouse_x - self.origin.0, mouse_y - self.origin.1);
            if rx >= bx && rx < bx + bw && ry >= by && ry < by + bh {
                self.drag = Some((mouse_x, mouse_y));
                return true;
            }
        }
        self.field.mouse_clicked(ctx, mouse_x, mouse_y, 0);
        false
    }

    /// Each frame: the wheel over the preview zooms around the cursor; a drag that started on the picture pans it (the picture follows the cursor).
    pub fn drive(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        let wheel = std::mem::take(&mut ctx.wheel);
        if !ctx.ui_mouse_down {
            self.drag = None;
        }
        let Some((iw, ih)) = custom_painting::easel(|e| e.rendered.as_ref().map(|(i, _)| (i.width as i32, i.height as i32))) else {
            self.drag = None;
            return;
        };
        let (bx, by, bw, bh) = picture_box(iw, ih);
        let (rx, ry) = (mouse_x - self.origin.0, mouse_y - self.origin.1);
        if in_preview(rx, ry) {
            let (u, v) = ((rx - bx) as f64 / bw as f64, (ry - by) as f64 / bh as f64);
            for d in wheel {
                custom_painting::zoom_view(wheel_factor(d), u, v);
            }
        }
        if let Some((lx, ly)) = self.drag {
            if (lx, ly) != (mouse_x, mouse_y) {
                let (du, dv) = drag_fractions(mouse_x - lx, mouse_y - ly, bw, bh);
                custom_painting::pan_view(du, dv);
                self.drag = Some((mouse_x, mouse_y));
            }
        }
    }

    pub fn render_buttons(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        for b in [&mut self.choose, &mut self.paint, &mut self.size, &mut self.detail, &mut self.fit, &mut self.look, &mut self.canvas, &mut self.my_art] {
            b.render(ctx, mouse_x, mouse_y);
        }
    }
}

/// A recessed slot frame around the item origin (sx, sy), as vanilla's (the player's own slots come with the panel's texture).
fn slot_frame(ctx: &mut Ctx, sx: i32, sy: i32) {
    crate::gui::fill(&mut ctx.tess, sx, sy, sx + 18, sy + 18, 0xFFFFFFFFu32 as i32);
    crate::gui::fill(&mut ctx.tess, sx - 1, sy - 1, sx + 17, sy + 17, 0xFF373737u32 as i32);
    crate::gui::fill(&mut ctx.tess, sx, sy, sx + 16, sy + 16, 0xFF8B8B8Bu32 as i32);
}

/// The panel, the slots, the preview and the title field's backdrop.
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, _player: &SharedPlayer) {
    let (x, y) = (st.x, st.y);
    let fill = |ctx: &mut Ctx, x1: i32, y1: i32, x2: i32, y2: i32, c: u32| crate::gui::fill(&mut ctx.tess, x1, y1, x2, y2, c as i32);
    super::art_panel::render_panel(ctx, st, WIDTH, HEIGHT);
    for i in 0..3 {
        let (sx, sy) = slot_pos(i);
        slot_frame(ctx, x + sx, y + sy);
    }
    // the preview box and the picture in it, as large as fits and in the painting's shape
    let (bx, by, bw, bh) = (x + PREVIEW.0, y + PREVIEW.1, PREVIEW.2, PREVIEW.3);
    fill(ctx, bx - 1, by - 1, bx + bw + 1, by + bh + 1, 0xFF373737);
    fill(ctx, bx, by, bx + bw, by + bh, 0xFF8B8B8B);
    if let Some(key) = custom_painting::preview_key() {
        let ((iw, ih), clear) = custom_painting::easel(|e| (e.rendered.as_ref().map_or((1, 1), |(i, _)| (i.width as i32, i.height as i32)), e.rendered_clear));
        let (rx, ry, dw, dh) = picture_box(iw, ih);
        let (dx, dy) = (x + rx, y + ry);
        if clear {
            // (a transparent painting: no frame, a checkerboard shows through the cutout)
            checkerboard(ctx, dx, dy, dw, dh);
        } else {
            // (the painting's frame: a dark rim round the picture)
            fill(ctx, dx - 1, dy - 1, dx + dw + 1, dy + dh + 1, 0xFF3B2A14);
        }
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Enable(gl::TEXTURE_2D);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        ctx.bind(&key);
        let z = st.draw_offset as f64;
        ctx.tess.begin();
        ctx.tess.vertex_uv(dx as f64, (dy + dh) as f64, z, 0.0, 1.0);
        ctx.tess.vertex_uv((dx + dw) as f64, (dy + dh) as f64, z, 1.0, 1.0);
        ctx.tess.vertex_uv((dx + dw) as f64, dy as f64, z, 1.0, 0.0);
        ctx.tess.vertex_uv(dx as f64, dy as f64, z, 0.0, 0.0);
        ctx.tess.end();
        unsafe { gl::Disable(gl::BLEND) };
    }
    // the title field's backdrop
    fill(ctx, x + 8, y + 94, x + 192, y + 109, 0xFFA0A0A0);
    fill(ctx, x + 9, y + 95, x + 191, y + 108, 0xFF000000);
}

/// "Easel" at (8, 5), the empty preview's hint, the title field's hint and the status line at (8, 136): red for an error, cut to the width. No "Inventory" label (ART-UI-NO-INV-LABEL).
pub fn render_labels(ctx: &mut Ctx, title: &str, state: Option<&State>) {
    unsafe { gl::Disable(gl::LIGHTING) };
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, title, 8, 5, 4210752, false);
    let (line, error, has_picture) = custom_painting::easel(|e| {
        let (l, er) = e.line();
        (l, er, e.rendered.is_some())
    });
    if !has_picture {
        let t = "No image";
        let w = ctx.font.width(t);
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, t, PREVIEW.0 + (PREVIEW.2 - w) / 2, PREVIEW.1 + PREVIEW.3 / 2 - 4, 0x404040, false);
    }
    if state.is_some_and(|s| s.field.text().is_empty() && !s.field.is_focused()) {
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, "Title", 11, 98, 0x707070, false);
    }
    let (mut text, color) = match (state.and_then(|s| s.hint.clone()), error) {
        (_, true) => (line, 0xA02020),
        (Some(h), _) => (h, 0x805000),
        _ => (line, 4210752),
    };
    while !text.is_empty() && ctx.font.width(&text) > 184 {
        text.pop();
    }
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, 8, 136, color, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_box_is_the_painting_shape_centred_in_the_preview() {
        let (px, py, pw, ph) = PREVIEW;
        // a wide picture fills the width, a tall one the height, a square one the smaller side
        let (x, y, w, h) = picture_box(64, 16);
        assert_eq!((x, w), (px, pw));
        assert_eq!(h, pw / 4);
        assert_eq!(y, py + (ph - h) / 2);
        let (x, y, w, h) = picture_box(16, 64);
        assert_eq!((y, h), (py, ph));
        assert_eq!(w, ph / 4);
        assert_eq!(x, px + (pw - w) / 2);
        let (_, _, w, h) = picture_box(48, 48);
        assert_eq!((w, h), (ph, ph));
        // every size of the Easel fits inside the preview area and is never empty
        for (bw, bh) in SIZES {
            for px_per_block in [16, 32, 64] {
                let (x, y, w, h) = picture_box(bw * px_per_block, bh * px_per_block);
                assert!(w >= 1 && h >= 1 && x >= PREVIEW.0 && y >= PREVIEW.1 && x + w <= PREVIEW.0 + PREVIEW.2 && y + h <= PREVIEW.1 + PREVIEW.3, "{bw}x{bh}");
            }
        }
        // nonsense sizes do not divide by zero
        assert!(picture_box(0, 0).2 >= 1);
    }

    #[test]
    fn a_drag_is_a_fraction_of_the_picture_and_the_wheel_is_twelve_percent_a_notch() {
        assert_eq!(drag_fractions(20, -10, 40, 20), (0.5, -0.5));
        assert_eq!(drag_fractions(5, 5, 0, 0), (5.0, 5.0), "no division by zero");
        assert!((wheel_factor(120) - 1.12).abs() < 1e-12 && (wheel_factor(-120) - 1.0 / 1.12).abs() < 1e-12 && wheel_factor(0) == 1.0);
        assert!((wheel_factor(240) - 1.12 * 1.12).abs() < 1e-12);
        assert!(in_preview(PREVIEW.0, PREVIEW.1) && !in_preview(PREVIEW.0 - 1, PREVIEW.1) && !in_preview(PREVIEW.0 + PREVIEW.2, PREVIEW.1));
    }

    /// The player's slots are vanilla's (shared with the Disc Lathe), the panel's top part is clear of the strip where vanilla draws its "Inventory" label (this screen draws none), and nothing of the top part
    /// reaches into vanilla's 96 rows.
    #[test]
    fn the_inventory_part_is_vanillas_and_the_top_part_ends_above_it() {
        assert_eq!(slot_pos(3), (20, HEIGHT - 82));
        assert_eq!(slot_pos(3 + 27), (20, HEIGHT - 24));
        assert_eq!(slot_pos(3 + 27 + 8), (20 + 8 * 18, HEIGHT - 24));
        let top = HEIGHT - super::super::art_panel::STRIP;
        for i in 0..3 {
            assert!(slot_pos(i).1 + 17 <= top, "slot {i}");
        }
        // the Paint button, the title field's backdrop and the status line (8 px tall at 136) end above the inventory part
        assert!(136 + 8 <= top);
        const { assert!(HEIGHT <= 240) };
    }

    #[test]
    fn the_canvas_button_cycles_white_black_clear() {
        let mut b = Background::White;
        let mut seen = Vec::new();
        for _ in 0..4 {
            seen.push(canvas_name(b));
            b = cycle(&CANVASES, b);
        }
        assert_eq!(seen, ["White", "Black", "Clear", "White"]);
    }

    #[test]
    fn every_size_the_easel_offers_is_one_the_server_and_the_tag_allow() {
        assert!(SIZES.len() >= 11 && SIZES.contains(&(3, 3)) && SIZES.contains(&(1, 3)) && SIZES.contains(&(3, 1)));
        assert!(SIZES.iter().all(|&(w, h)| custom_art::size_allowed(w, h)));
        // the size button walks the whole list and wraps
        let mut s = SIZES[0];
        for _ in 0..SIZES.len() {
            s = cycle(&SIZES, s);
        }
        assert_eq!(s, SIZES[0]);
    }
}
