//! CUSTOM-ART: the Easel's screen (window type 13, `MenuKind::Easel`; placeholder look - plain panels drawn with fills - until the user's texture exists).
//! The left is the live preview of the painting as it will be stored (the picture made to the chosen size, 16 pixels per block by default); the right
//! is five buttons that cycle through the choices (size, detail, crop / fit / stretch, the look, the canvas colour) and "Choose Image..." (the system's file
//! picker; the picture is read and rendered on a worker thread, `crate::custom_painting`); under them the title field, the Painting and dye slots, "Paint"
//! (enabled with a painting rendered, the materials in and the output empty; a creative player needs no materials) and the written painting's slot.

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
pub const HEIGHT: i32 = 226;

const CHOOSE: i32 = 1;
const PAINT: i32 = 2;
const SIZE: i32 = 3;
const DETAIL: i32 = 4;
const FIT: i32 = 5;
const LOOK: i32 = 6;
const CANVAS: i32 = 7;

/// The preview's box.
const PREVIEW: (i32, i32, i32, i32) = (8, 16, 88, 56);

/// The Painting slot (9, 114), the dye (31, 114), the written painting (173, 114), then the player's inventory (3-29) and hotbar (30-38).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (9, 114),
        1 => (31, 114),
        2 => (173, 114),
        _ => {
            let k = (i - 3) as i32;
            if k < 27 {
                (12 + k % 9 * 18, 148 + k / 9 * 18)
            } else {
                (12 + (k - 27) * 18, 206)
            }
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
        }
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
        self.canvas.message = format!("Canvas: {}", if opts.background == Background::White { "White" } else { "Black" });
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
            custom_painting::easel(|e| e.opts.background = cycle(&[Background::White, Background::Black], e.opts.background));
            changed = true;
        }
        if changed {
            crate::sound::click();
            custom_painting::changed();
            return true;
        }
        self.field.mouse_clicked(ctx, mouse_x, mouse_y, 0);
        false
    }

    pub fn render_buttons(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        for b in [&mut self.choose, &mut self.paint, &mut self.size, &mut self.detail, &mut self.fit, &mut self.look, &mut self.canvas] {
            b.render(ctx, mouse_x, mouse_y);
        }
    }
}

/// A recessed slot frame around the item origin (sx, sy).
fn slot_frame(ctx: &mut Ctx, sx: i32, sy: i32) {
    crate::gui::fill(&mut ctx.tess, sx, sy, sx + 18, sy + 18, 0xFFFFFFFFu32 as i32);
    crate::gui::fill(&mut ctx.tess, sx - 1, sy - 1, sx + 17, sy + 17, 0xFF373737u32 as i32);
    crate::gui::fill(&mut ctx.tess, sx, sy, sx + 16, sy + 16, 0xFF8B8B8Bu32 as i32);
}

/// The panel, the slots, the preview and the title field's backdrop.
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, _player: &SharedPlayer) {
    let (x, y) = (st.x, st.y);
    let fill = |ctx: &mut Ctx, x1: i32, y1: i32, x2: i32, y2: i32, c: u32| crate::gui::fill(&mut ctx.tess, x1, y1, x2, y2, c as i32);
    fill(ctx, x, y, x + WIDTH, y + HEIGHT, 0xFF000000);
    fill(ctx, x + 1, y + 1, x + WIDTH - 1, y + HEIGHT - 1, 0xFFC6C6C6);
    fill(ctx, x + 1, y + 1, x + WIDTH - 2, y + 3, 0xFFFFFFFF);
    fill(ctx, x + 1, y + 1, x + 3, y + HEIGHT - 2, 0xFFFFFFFF);
    fill(ctx, x + 2, y + HEIGHT - 3, x + WIDTH - 1, y + HEIGHT - 1, 0xFF555555);
    fill(ctx, x + WIDTH - 3, y + 2, x + WIDTH - 1, y + HEIGHT - 1, 0xFF555555);
    for i in 0..3 + 36 {
        let (sx, sy) = slot_pos(i);
        slot_frame(ctx, x + sx, y + sy);
    }
    // the preview box and the picture in it, as large as fits and in the painting's shape
    let (bx, by, bw, bh) = (x + PREVIEW.0, y + PREVIEW.1, PREVIEW.2, PREVIEW.3);
    fill(ctx, bx - 1, by - 1, bx + bw + 1, by + bh + 1, 0xFF373737);
    fill(ctx, bx, by, bx + bw, by + bh, 0xFF8B8B8B);
    if let Some(key) = custom_painting::preview_key() {
        let (iw, ih) = custom_painting::easel(|e| e.rendered.as_ref().map_or((1, 1), |(i, _)| (i.width as i32, i.height as i32)));
        let scale = (bw as f32 / iw as f32).min(bh as f32 / ih as f32);
        let (dw, dh) = (((iw as f32 * scale) as i32).max(1), ((ih as f32 * scale) as i32).max(1));
        let (dx, dy) = (bx + (bw - dw) / 2, by + (bh - dh) / 2);
        // (the painting's frame: a dark rim round the picture)
        fill(ctx, dx - 1, dy - 1, dx + dw + 1, dy + dh + 1, 0xFF3B2A14);
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Enable(gl::TEXTURE_2D);
        }
        ctx.bind(&key);
        let z = st.draw_offset as f64;
        ctx.tess.begin();
        ctx.tess.vertex_uv(dx as f64, (dy + dh) as f64, z, 0.0, 1.0);
        ctx.tess.vertex_uv((dx + dw) as f64, (dy + dh) as f64, z, 1.0, 1.0);
        ctx.tess.vertex_uv((dx + dw) as f64, dy as f64, z, 1.0, 0.0);
        ctx.tess.vertex_uv(dx as f64, dy as f64, z, 0.0, 0.0);
        ctx.tess.end();
    }
    // the title field's backdrop
    fill(ctx, x + 8, y + 94, x + 192, y + 109, 0xFFA0A0A0);
    fill(ctx, x + 9, y + 95, x + 191, y + 108, 0xFF000000);
}

/// "Easel" at (8, 5), the empty preview's hint, the title field's hint and the status line at (8, 138): red for an error, cut to the width.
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
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &text, 8, 138, color, false);
}
