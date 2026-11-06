//! CUSTOM-ART: the Disc Lathe's screen (window type 14, `MenuKind::DiscLathe`; placeholder look on the anvil's panel until the user's texture exists). The disc to
//! write on at (27, 47), the written disc at (134, 47) behind the arrow, the title field at (62, 24) (as the anvil's rename field: 32 characters), "Choose..."
//! between the slots (the system's file picker; the pipeline runs on a worker thread, `crate::custom_disc`), a status line (the file and its length, the steps,
//! the upload, errors in red) and "Write" (enabled with a disc made, a disc in the input and the output empty).

use crate::container::ContainerState;
use crate::custom_disc::{self, Status};
use crate::gui::Button;
use crate::player::SharedPlayer;
use crate::widgets::TextField;
use crate::Ctx;
use render_gl::gl;

const TEXTURE: &str = "textures/gui/container/anvil.png";
/// The panel's grey (to cover the anvil's second slot and its plus).
const PANEL: i32 = 0xFFC6C6C6u32 as i32;

const CHOOSE: i32 = 1;
const WRITE: i32 = 2;

/// The input (27, 47), the output (134, 47), then the player's inventory (2-28) and hotbar (29-37).
pub fn slot_pos(i: usize) -> (i32, i32) {
    match i {
        0 => (27, 47),
        1 => (134, 47),
        _ => super::player_part(i, 2, 84, 142),
    }
}

/// The screen's own state.
pub struct State {
    pub field: TextField,
    choose: Button,
    write: Button,
    /// The file name the title was last taken from (a new file gives its name to an untouched field).
    titled_from: String,
}

impl State {
    pub fn new(ctx: &Ctx, st: &ContainerState, old: Option<State>) -> Self {
        let mut field = TextField::new(st.x + 62, st.y + 24, 103, 12);
        field.editable_color = -1;
        field.uneditable_color = -1;
        field.has_border = false;
        field.set_max_length(mc_core::custom_art::tag::TEXT_MAX);
        let mut titled_from = String::new();
        if let Some(o) = old {
            field.set_text(&ctx.font, &o.field.text());
            titled_from = o.titled_from;
        }
        field.set_focused(true);
        let choose = Button::sized(CHOOSE, st.x + 46, st.y + 45, 50, 18, "Choose...");
        let write = Button::sized(WRITE, st.x + 124, st.y + 64, 44, 18, "Write");
        Self { field, choose, write, titled_from }
    }

    /// Each frame / tick: the buttons follow the lathe, a new file names the title, the output tells whether the write happened.
    pub fn poll(&mut self, ctx: &Ctx, player: &SharedPlayer) {
        let (input_ok, output) = {
            let p = player.borrow();
            (p.open_slot(0).is_some_and(|s| mc_core::custom_art::lathe_accepts(&s)), p.open_slot(1))
        };
        custom_disc::lathe_output(output.as_ref());
        let (can_pick, ready, file) = custom_disc::lathe(|l| (l.can_pick(), matches!(l.status, Status::Ready) || (matches!(l.status, Status::Error(_)) && l.disc.is_some()), l.file_name.clone()));
        self.choose.active = can_pick;
        self.write.active = ready && input_ok && output.is_none();
        if !file.is_empty() && file != self.titled_from {
            let suggested = custom_disc::title_of(&self.titled_from);
            if self.field.text().is_empty() || self.field.text() == suggested {
                self.field.set_text(&ctx.font, &custom_disc::title_of(&file));
            }
            self.titled_from = file;
        }
    }

    /// A left click: the buttons (true when one took it), then the field.
    pub fn click(&mut self, ctx: &mut Ctx, player: &SharedPlayer, mouse_x: i32, mouse_y: i32) -> bool {
        if self.choose.mouse_clicked(ctx, mouse_x, mouse_y) {
            crate::sound::click();
            custom_disc::pick_file();
            return true;
        }
        if self.write.mouse_clicked(ctx, mouse_x, mouse_y) {
            crate::sound::click();
            let window = player.borrow().open.as_ref().map_or(0, |o| o.network_id);
            custom_disc::request_write(window as u8, mc_core::custom_art::tag::SIGNAL_DEFAULT as u8, Default::default(), &self.field.text());
            return true;
        }
        self.field.mouse_clicked(ctx, mouse_x, mouse_y, 0);
        false
    }

    pub fn render_buttons(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        self.choose.render(ctx, mouse_x, mouse_y);
        self.write.render(ctx, mouse_x, mouse_y);
    }
}

/// The anvil's panel with the middle slot and its plus covered, the field's backdrop (lit while the input holds a disc) and the arrow's cross after an error.
pub fn render_background(ctx: &mut Ctx, st: &ContainerState, player: &SharedPlayer) {
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind(TEXTURE);
    let (x, y) = (st.x, st.y);
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x, y, 0, 0, st.background_width, st.background_height);
    let has_input = player.borrow().open_slot(0).is_some();
    crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 59, y + 20, 0, st.background_height + if has_input { 0 } else { 16 }, 110, 16);
    let error = custom_disc::lathe(|l| matches!(l.status, Status::Error(_)));
    if error {
        crate::gui::draw_texture(&mut ctx.tess, st.draw_offset, x + 99, y + 45, st.background_width, 0, 28, 21);
    }
    // (the anvil's hammer, its second input and the plus: this panel has one input)
    crate::gui::fill(&mut ctx.tess, x + 4, y + 4, x + 58, y + 20, PANEL);
    crate::gui::fill(&mut ctx.tess, x + 45, y + 44, x + 98, y + 66, PANEL);
}

/// "Disc Lathe" at (60, 6) and the status line at (8, 69), red for an error, cut to the space left of "Write".
pub fn render_labels(ctx: &mut Ctx, title: &str) {
    unsafe { gl::Disable(gl::LIGHTING) };
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, title, 60, 6, 4210752, false);
    let (mut line, error) = custom_disc::lathe(|l| l.line());
    while !line.is_empty() && ctx.font.width(&line) > 112 {
        line.pop();
    }
    ctx.font.draw(&mut ctx.res, &mut ctx.tess, &line, 8, 69, if error { 0xA02020 } else { 4210752 }, false);
}
