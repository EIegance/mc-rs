//! ART-MANAGE M3: the "My Art" screen (`docs/extensions/custom-art/MANAGE-PLAN.md` section 4; not vanilla; the server's `ca-enabled`). Opened by the "My Art" button of the
//! Easel and the Disc Lathe, and by `/art mine`. It looks like the game's own lists (the server list's dirt panel, vanilla buttons): the player's uploads, newest first,
//! each with a thumbnail (a painting; a disc has a Play / Stop box that plays it through the game's sound system), its title, size and date; two usage bars on top
//! (Paintings, Discs: the count and the megabytes against the server's limits; a third for the whole server when it is nearly full); "Delete" asks first (the file goes to
//! the server's trash) and "Restore" brings a deleted one back while it is in the trash. Everything it knows comes from `crate::my_art`.
//!
//! The screen does not pause the game: the connection must keep running for the server's answers.

use crate::font::TextRenderer;
use crate::gui::{self, Button};
use crate::my_art::{self, my_art};
use crate::screen::{render_background, Action, Base, ConfirmScreen, Screen};
use crate::widgets::ListWidget;
use crate::{custom_painting, Ctx};
use mc_net::art_channel::{self as ch, Hash, Meta, MyRow};
use render_gl::gl;

const DELETE: i32 = 1;
const PLAY: i32 = 2;
const DONE: i32 = 3;
/// The id of the delete confirm screen.
const CONFIRM_DELETE: i32 = 7301;

const ROW_H: i32 = 30;
const THUMB: (i32, i32) = (40, 26);
const TEXT_X: i32 = 46;

/// What the main button does for the selected row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primary {
    /// Nothing is selected.
    None,
    /// "Delete" (a live file).
    Delete(Hash),
    /// "Restore" (a file in the trash).
    Restore(Hash),
}

impl Primary {
    pub fn label(&self) -> &'static str {
        match self {
            Primary::Restore(_) => "Restore",
            _ => "Delete",
        }
    }
}

/// The main button's action for the row `selected` names (a row that left the list selects nothing).
pub fn primary_for(rows: &[MyRow], selected: Option<Hash>) -> Primary {
    match selected.and_then(|h| rows.iter().find(|r| r.hash == h)) {
        None => Primary::None,
        Some(r) if r.trashed => Primary::Restore(r.hash),
        Some(r) => Primary::Delete(r.hash),
    }
}

/// The disc the Play button works on: the selected row when it is a live disc.
pub fn playable(rows: &[MyRow], selected: Option<Hash>) -> Option<Hash> {
    selected.and_then(|h| rows.iter().find(|r| r.hash == h && !r.trashed && matches!(r.meta, Meta::Disc { .. }))).map(|r| r.hash)
}

/// A painting's thumbnail box, the shape of the painting inside the 40 x 26 area (offset from its corner, size).
pub fn thumb_box(w: u8, h: u8) -> (i32, i32, i32, i32) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let s = (THUMB.0 as f32 / w).min(THUMB.1 as f32 / h);
    let (dw, dh) = (((w * s) as i32).max(1), ((h * s) as i32).max(1));
    ((THUMB.0 - dw) / 2, (THUMB.1 - dh) / 2, dw, dh)
}

/// The list's top: under the title and the bars (two, or three when the server's store is nearly full).
pub fn list_top(bars: i32) -> i32 {
    20 + 17 * bars + 4
}

pub struct MyArtScreen {
    base: Base,
    list: ListWidget,
    selected: Option<Hash>,
    /// A scene's choice of row (applied when the list is there).
    pending_select: Option<usize>,
    /// The file the confirm screen is about.
    deleting: Option<Hash>,
    /// Each drawn row's thumbnail box, as of the last frame: (row, x, y).
    thumbs: Vec<(usize, i32, i32)>,
}

impl MyArtScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), list: ListWidget::new(0, 0, 0, 0, ROW_H), selected: None, pending_select: None, deleting: None, thumbs: Vec::new() }
    }

    /// A scene's screen with row `i` selected.
    pub fn scene(select: Option<usize>) -> Self {
        Self { pending_select: select, ..Self::new() }
    }

    fn bars(&self) -> i32 {
        my_art(|m| m.usage()).map_or(2, |u| if my_art::store_near_cap(&u) { 3 } else { 2 })
    }

    fn rows(&self) -> Vec<MyRow> {
        my_art(|m| m.rows().map(<[MyRow]>::to_vec)).unwrap_or_default()
    }

    /// The main button was pressed: the confirm for a delete, or the restore request.
    fn press_primary(&mut self, ctx: &mut Ctx, rows: &[MyRow]) -> Action {
        match primary_for(rows, self.selected) {
            Primary::None => Action::None,
            Primary::Restore(h) => {
                my_art(|m| m.request_restore(h));
                Action::None
            }
            Primary::Delete(h) => {
                let Some(r) = rows.iter().find(|r| r.hash == h) else { return Action::None };
                let days = my_art(|m| m.usage().map_or(0, |u| u.trash_days));
                let (title, detail) = my_art::confirm_text(r, days);
                self.deleting = Some(h);
                Action::Open(Box::new(ConfirmScreen::new(title, detail, ctx.lang.translate("gui.yes"), ctx.lang.translate("gui.no"), CONFIRM_DELETE)))
            }
        }
    }
}

impl Default for MyArtScreen {
    fn default() -> Self {
        Self::new()
    }
}

fn draw_bar(ctx: &mut Ctx, x: i32, y: i32, w: i32, left: &str, right: &str, fraction: f32) {
    gui::draw_string(ctx, left, x, y, 0xFFFFFF);
    let rw = ctx.font.width(right);
    gui::draw_string(ctx, right, x + w - rw, y, 0xA0A0A0);
    let top = y + 10;
    gui::fill(&mut ctx.tess, x, top, x + w, top + 5, 0xFF000000u32 as i32);
    gui::fill(&mut ctx.tess, x + 1, top + 1, x + w - 1, top + 4, 0xFF373737u32 as i32);
    let inner = (w - 2) as f32 * fraction.clamp(0.0, 1.0);
    let colour = if fraction >= 0.95 {
        0xFFC03030u32
    } else if fraction >= 0.8 {
        0xFFD0B030
    } else {
        0xFF55AA55
    };
    if inner >= 1.0 {
        gui::fill(&mut ctx.tess, x + 1, top + 1, x + 1 + inner as i32, top + 4, colour as i32);
    }
}

/// The text cut to `width` pixels.
fn cut(font: &TextRenderer, text: &str, width: i32) -> String {
    if font.width(text) <= width {
        text.to_string()
    } else {
        font.trim(text, width, false)
    }
}

fn draw_picture(ctx: &mut Ctx, key: &str, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Enable(gl::TEXTURE_2D);
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
    }
    ctx.bind(key);
    let t = &mut ctx.tess;
    t.begin();
    t.vertex_uv(x as f64, (y + h) as f64, 0.0, 0.0, 1.0);
    t.vertex_uv((x + w) as f64, (y + h) as f64, 0.0, 1.0, 1.0);
    t.vertex_uv((x + w) as f64, y as f64, 0.0, 1.0, 0.0);
    t.vertex_uv(x as f64, y as f64, 0.0, 0.0, 0.0);
    t.end();
    unsafe { gl::Disable(gl::BLEND) };
}

impl Screen for MyArtScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let (x, y) = (width / 2 - 110, height - 28);
        self.base.buttons.push(Button::sized(DELETE, x, y, 72, 20, "Delete"));
        self.base.buttons.push(Button::sized(PLAY, x + 74, y, 72, 20, "Play"));
        self.base.buttons.push(Button::sized(DONE, x + 148, y, 72, 20, &ctx.lang.translate("gui.done")));
        self.list = ListWidget::new(width, height, list_top(self.bars()), height - 44, ROW_H);
        my_art(|m| m.request_list());
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        my_art(|m| {
            if m.needs_list() {
                m.request_list();
            }
        });
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        my_art::preview_tick();
        let (width, height) = (self.base.width, self.base.height);
        let rows = self.rows();
        let usage = my_art(|m| m.usage());
        let bars = self.bars();
        self.list.set_bounds(width, height, list_top(bars), height - 44);
        if let (Some(i), false) = (self.pending_select, rows.is_empty()) {
            self.selected = rows.get(i).map(|r| r.hash);
            self.pending_select = None;
        }
        // (a row that left the list selects nothing)
        if self.selected.is_some_and(|h| !rows.iter().any(|r| r.hash == h)) {
            self.selected = None;
        }
        render_background(ctx, width, height);
        let content = rows.len() as i32 * ROW_H;
        if let Some((i, _)) = self.list.input(ctx, mouse_x, mouse_y, rows.len(), content) {
            self.selected = Some(rows[i].hash);
            // a press on a disc's box plays it (or stops it)
            let on_box = self.thumbs.iter().any(|&(r, x, y)| r == i && mouse_x >= x && mouse_x < x + THUMB.0 && mouse_y >= y && mouse_y < y + THUMB.1);
            if on_box && !rows[i].trashed && matches!(rows[i].meta, Meta::Disc { .. }) {
                crate::sound::click();
                my_art(|m| m.toggle_preview(rows[i].hash));
            }
        }
        // what the buttons say now
        let prim = primary_for(&rows, self.selected);
        let disc = playable(&rows, self.selected);
        let playing = disc.is_some_and(|h| my_art(|m| m.previewing(&h)));
        {
            let b = self.base.button(DELETE);
            b.message = prim.label().to_string();
            b.active = prim != Primary::None;
            let b = self.base.button(PLAY);
            b.message = if playing { "Stop" } else { "Play" }.to_string();
            b.active = disc.is_some();
        }
        let selected = self.selected.and_then(|h| rows.iter().position(|r| r.hash == h));
        let mut thumbs = Vec::new();
        let mut visible = Vec::new();
        let previewing: Option<Hash> = my_art(|m| rows.iter().find(|r| m.previewing(&r.hash)).map(|r| r.hash));
        {
            let rows_ref = &rows;
            self.list.draw(ctx, rows.len(), content, selected, &mut |ctx, i, x, y, _h| {
                let r = &rows_ref[i];
                let (tx, ty) = (x, y);
                thumbs.push((i, tx, ty));
                gui::fill(&mut ctx.tess, tx - 1, ty - 1, tx + THUMB.0 + 1, ty + THUMB.1 + 1, 0xFF000000u32 as i32);
                gui::fill(&mut ctx.tess, tx, ty, tx + THUMB.0, ty + THUMB.1, 0xFF303030u32 as i32);
                let dim = r.trashed;
                match r.meta {
                    Meta::Painting { w, h, .. } => {
                        if !dim {
                            visible.push(r.hash);
                            if let Some(key) = custom_painting::texture_key(&ch::hex(&r.hash)) {
                                let (ox, oy, dw, dh) = thumb_box(w, h);
                                draw_picture(ctx, &key, tx + ox, ty + oy, dw, dh);
                            }
                        }
                    }
                    Meta::Disc { .. } => {
                        let label = if previewing == Some(r.hash) { "Stop" } else { "Play" };
                        let lw = ctx.font.width(label);
                        gui::draw_string(ctx, label, tx + (THUMB.0 - lw) / 2, ty + (THUMB.1 - 8) / 2, if dim { 0x707070 } else { 0xFFFFFF });
                    }
                }
                let (title_colour, line_colour) = if dim { (0x808080, 0x606060) } else { (0xFFFFFF, 0x808080) };
                let room = 220 - TEXT_X - 6;
                gui::draw_string(ctx, &cut(&ctx.font, &r.title, room), x + TEXT_X, y + 1, title_colour);
                gui::draw_string(ctx, &cut(&ctx.font, &my_art::size_text(r), room), x + TEXT_X, y + 10, line_colour);
                gui::draw_string(ctx, &cut(&ctx.font, &my_art::date_text(r), room), x + TEXT_X, y + 19, line_colour);
            });
        }
        self.thumbs = thumbs;
        my_art(|m| m.set_visible(visible));
        // the empty list
        let (list_top, list_bottom) = (self.list.min_y, self.list.max_y);
        if rows.is_empty() {
            let text = match (my_art(|m| m.has_server()), my_art(|m| m.rows().is_some())) {
                (false, _) => "This server has no Custom Art",
                (true, false) => "Loading...",
                (true, true) => "No art yet",
            };
            gui::draw_centered_string(ctx, text, width / 2, (list_top + list_bottom) / 2 - 4, 0xA0A0A0);
        }
        // the title, the bars
        gui::draw_centered_string(ctx, "My Art", width / 2, 8, 0xFFFFFF);
        if let Some(u) = usage {
            let (bx, bw) = (width / 2 - 110, 220);
            let mut y = 20;
            let (l, r) = my_art::bar_texts("Paintings", &u.paintings);
            draw_bar(ctx, bx, y, bw, &l, &r, my_art::fill(&u.paintings));
            y += 17;
            let (l, r) = my_art::bar_texts("Discs", &u.discs);
            draw_bar(ctx, bx, y, bw, &l, &r, my_art::fill(&u.discs));
            if my_art::store_near_cap(&u) {
                y += 17;
                let share = u.store_bytes as f64 / u.store_cap as f64;
                draw_bar(ctx, bx, y, bw, "Server", &my_art::bytes_text(u.store_bytes, Some(u.store_cap)), share.clamp(0.0, 1.0) as f32);
            }
        }
        if let Some(s) = my_art(|m| m.status().map(String::from)) {
            gui::draw_centered_string(ctx, &cut(&ctx.font, &s, width - 20), width / 2, height - 40, 0xFF5555);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        let ids = self.base.clicked(ctx, mouse_x, mouse_y, button);
        if ids.contains(&DONE) {
            return Action::Back;
        }
        if ids.contains(&DELETE) {
            let rows = self.rows();
            return self.press_primary(ctx, &rows);
        }
        if ids.contains(&PLAY) {
            let rows = self.rows();
            if let Some(h) = playable(&rows, self.selected) {
                my_art(|m| m.toggle_preview(h));
            }
        }
        Action::None
    }

    fn mouse_released(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, button: i32) {
        self.base.released(button);
    }

    fn confirm_result(&mut self, _ctx: &mut Ctx, result: bool, id: i32) -> Action {
        if id == CONFIRM_DELETE {
            if let (true, Some(h)) = (result, self.deleting) {
                my_art(|m| m.request_delete(h));
            }
            self.deleting = None;
        }
        Action::None
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            Action::Back
        } else {
            Action::None
        }
    }

    fn removed(&mut self) {
        my_art(|m| m.closed());
    }

    /// The connection must keep running for the answers (and the world stays live behind the screen).
    fn pauses_game(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: u8, meta: Meta, trashed: bool) -> MyRow {
        MyRow { hash: [n; 32], meta, bytes: 100, created: 1, shared: false, trashed, days_left: if trashed { 3 } else { 0 }, uses: ch::USES_UNKNOWN, title: format!("t{n}") }
    }

    const PAINT: Meta = Meta::Painting { w: 2, h: 1, px: 16 };
    const DISC: Meta = Meta::Disc { seconds: 30, signal: 1 };

    #[test]
    fn the_main_button_deletes_a_live_file_and_restores_a_trashed_one() {
        let rows = vec![row(1, PAINT, false), row(2, DISC, false), row(3, PAINT, true)];
        assert_eq!(primary_for(&rows, None), Primary::None);
        assert_eq!(primary_for(&rows, Some([1; 32])), Primary::Delete([1; 32]));
        assert_eq!(primary_for(&rows, Some([3; 32])), Primary::Restore([3; 32]));
        assert_eq!(primary_for(&rows, Some([9; 32])), Primary::None, "a row that left the list");
        assert_eq!((Primary::Delete([0; 32]).label(), Primary::Restore([0; 32]).label()), ("Delete", "Restore"));
        // Play: a live disc only
        assert_eq!(playable(&rows, Some([2; 32])), Some([2; 32]));
        assert_eq!(playable(&rows, Some([1; 32])), None);
        assert_eq!(playable(&[row(4, DISC, true)], Some([4; 32])), None, "its file is in the trash");
        assert_eq!(playable(&rows, None), None);
    }

    /// The screen's actions drive the connection's requests: a delete goes out after the confirm said yes (and not after no), a restore goes out at once.
    #[test]
    fn the_confirm_and_the_buttons_make_the_delete_and_restore_requests() {
        use mc_net::art_client::{ArtCache, ArtClient};
        let dir = std::env::temp_dir().join(format!("mcrs-myart-screen-{}", std::process::id()));
        let mut art = ArtClient::new(ArtCache::new(&dir, 1 << 20));
        art.on_message(&ch::ToClient::Hello(ch::Hello { enabled: true, may_upload: true, ..ch::Hello::disabled() }).encode().unwrap()).unwrap();
        art.take_events();
        let mut screen = MyArtScreen::new();
        let rows = vec![row(1, PAINT, false), row(3, PAINT, true)];
        // (the confirm result needs no window: `Ctx` is not used)
        let sent = |art: &mut ArtClient| {
            let mut out = Vec::new();
            my_art::pump(art, &mut out);
            out.iter().map(|p| ch::ToServer::decode(p).unwrap()).collect::<Vec<_>>()
        };
        my_art::new_connection();
        screen.deleting = Some(rows[0].hash);
        assert!(matches!(screen.confirm_result_for_test(false), Action::None));
        assert!(sent(&mut art).is_empty(), "no: nothing is sent");
        screen.deleting = Some(rows[0].hash);
        screen.confirm_result_for_test(true);
        assert_eq!(sent(&mut art), vec![ch::ToServer::DeleteMine([1; 32])]);
        assert!(screen.deleting.is_none());
        // restore: the request is made by the button without a confirm
        my_art(|m| m.request_restore([3; 32]));
        assert_eq!(sent(&mut art), vec![ch::ToServer::RestoreMine([3; 32])]);
        my_art::new_connection();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_thumbnail_keeps_the_paintings_shape_inside_its_box() {
        for (w, h) in [(1, 1), (2, 1), (3, 2), (1, 3), (4, 4), (16, 1), (1, 16), (0, 0)] {
            let (x, y, dw, dh) = thumb_box(w, h);
            assert!(dw >= 1 && dh >= 1 && x >= 0 && y >= 0 && x + dw <= THUMB.0 && y + dh <= THUMB.1, "{w}x{h}: {x},{y} {dw}x{dh}");
        }
        let (_, _, dw, dh) = thumb_box(2, 1);
        assert_eq!((dw, dh), (40, 20));
        let (_, _, dw, dh) = thumb_box(1, 1);
        assert_eq!((dw, dh), (26, 26));
    }

    #[test]
    fn the_list_starts_below_two_or_three_bars_and_leaves_room_for_rows() {
        assert_eq!(list_top(2), 58);
        assert_eq!(list_top(3), 75);
        // the least window (320 x 240) still shows three rows under three bars
        assert!(240 - 44 - list_top(3) >= 3 * ROW_H, "{}", 240 - 44 - list_top(3));
    }
}

#[cfg(test)]
impl MyArtScreen {
    /// `confirm_result` without a `Ctx` (it uses none).
    fn confirm_result_for_test(&mut self, result: bool) -> Action {
        if let (true, Some(h)) = (result, self.deleting) {
            my_art(|m| m.request_delete(h));
        }
        self.deleting = None;
        Action::None
    }
}
