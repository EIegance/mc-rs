//! The launcher's look: a dirt backdrop, a dark stone header with a grass edge, a content panel (light or dark), square
//! bevelled buttons and a small dot-matrix font for the logo, the page tabs and the section titles. Every texture is
//! made here from a few colours and a fixed seed (no image files, no game assets); the font is a generic 5x7 matrix.

use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, Pos2, Rect, Response, Sense, Shadow, Shape, Stroke, TextureHandle, TextureOptions, Ui, Vec2,
};

/// Screen points per texel of the backdrop textures.
const TEXEL: f32 = 3.0;

/// The colours of one look.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    backdrop_tint: Color32,
    header_tint: Color32,
    pub panel: Color32,
    pub edge: Color32,
    pub text: Color32,
    weak: Color32,
    tab: Color32,
    tab_text: Color32,
    hover: Color32,
    hover_text: Color32,
    selected_tab_text: Color32,
    pub heading: Color32,
}

const LIGHT: Palette = Palette {
    dark: false,
    backdrop_tint: Color32::from_gray(150),
    header_tint: Color32::from_gray(64),
    panel: Color32::from_rgb(236, 233, 226),
    edge: Color32::from_rgb(24, 24, 24),
    text: Color32::from_rgb(36, 36, 36),
    weak: Color32::from_rgb(105, 102, 96),
    tab: Color32::from_rgb(111, 111, 111),
    tab_text: Color32::from_rgb(230, 230, 230),
    hover: Color32::from_rgb(126, 136, 191),
    hover_text: Color32::from_rgb(255, 255, 160),
    selected_tab_text: Color32::from_rgb(36, 36, 36),
    heading: Color32::from_rgb(64, 96, 36),
};

const DARK: Palette = Palette {
    dark: true,
    backdrop_tint: Color32::from_gray(72),
    header_tint: Color32::from_gray(48),
    panel: Color32::from_black_alpha(150),
    edge: Color32::from_rgb(0, 0, 0),
    text: Color32::from_rgb(224, 224, 224),
    weak: Color32::from_rgb(160, 160, 160),
    tab: Color32::from_rgb(70, 70, 70),
    tab_text: Color32::from_rgb(200, 200, 200),
    hover: Color32::from_rgb(126, 136, 191),
    hover_text: Color32::from_rgb(255, 255, 160),
    selected_tab_text: Color32::from_rgb(255, 255, 255),
    heading: Color32::from_rgb(140, 200, 90),
};

pub fn palette(dark: bool) -> Palette {
    if dark { DARK } else { LIGHT }
}

/// Status colours for messages, readable on either panel.
pub fn ok(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode { Color32::from_rgb(110, 200, 110) } else { Color32::from_rgb(30, 120, 30) }
}
pub fn warn(ui: &Ui) -> Color32 {
    ui.visuals().warn_fg_color
}
pub fn err(ui: &Ui) -> Color32 {
    ui.visuals().error_fg_color
}

/// The generated textures.
pub struct Textures {
    dirt: TextureHandle,
    stone: TextureHandle,
    grass: TextureHandle,
}

impl Textures {
    pub fn new(ctx: &egui::Context) -> Self {
        let opts = TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            minification: egui::TextureFilter::Nearest,
            wrap_mode: egui::TextureWrapMode::Repeat,
            mipmap_mode: None,
        };
        // (each colour listed as often as it should appear)
        let dirt = noise(16, 16, 0x5eed_d127, &[0x866043, 0x866043, 0x866043, 0x79553a, 0x79553a, 0x96704b, 0x593d29, 0x6c4c33, 0xb9855c]);
        let stone = noise(16, 16, 0x5eed_5703, &[0x7f7f7f, 0x7f7f7f, 0x747474, 0x747474, 0x8f8f8f, 0x686868, 0x9e9e9e]);
        Self { dirt: ctx.load_texture("dirt", dirt, opts), stone: ctx.load_texture("stone", stone, opts), grass: ctx.load_texture("grass", grass_edge(), opts) }
    }
}

/// A `w` x `h` image of colours picked from `colors` by a fixed pseudo-random sequence.
fn noise(w: usize, h: usize, seed: u32, colors: &[u32]) -> ColorImage {
    let mut s = seed;
    let pixels = (0..w * h)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            rgb(colors[(s >> 8) as usize % colors.len()])
        })
        .collect();
    ColorImage::new([w, h], pixels)
}

/// The top of a grass block's side: two green rows, then drips of 1 to 4 texels into the dirt below (transparent).
fn grass_edge() -> ColorImage {
    const DRIPS: [usize; 16] = [3, 1, 2, 4, 2, 1, 3, 2, 1, 4, 3, 1, 2, 3, 1, 2];
    const GREENS: [u32; 4] = [0x5d9c34, 0x6aae3c, 0x4e8a2b, 0x77b846];
    let (w, h) = (16, 6);
    let mut pixels = vec![Color32::TRANSPARENT; w * h];
    for x in 0..w {
        for y in 0..2 + DRIPS[x] {
            pixels[y * w + x] = rgb(GREENS[(x * 7 + y * 3) % GREENS.len()]);
        }
    }
    ColorImage::new([w, h], pixels)
}

const fn rgb(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// Fills `rect` with a texture repeated at `TEXEL` points per texel (anchored at the window's origin), tinted.
fn tile(painter: &egui::Painter, tex: &TextureHandle, rect: Rect, tint: Color32) {
    let size = tex.size_vec2() * TEXEL;
    let uv = Rect::from_min_max(Pos2::new(rect.min.x / size.x, rect.min.y / size.y), Pos2::new(rect.max.x / size.x, rect.max.y / size.y));
    painter.image(tex.id(), rect, uv, tint);
}

/// Applies the look's widget colours and square corners to both egui themes.
pub fn apply(ctx: &egui::Context, p: Palette) {
    ctx.set_theme(if p.dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.button_padding = Vec2::new(8.0, 3.0);
        style.spacing.interact_size.y = 22.0;
        let v = &mut style.visuals;
        v.dark_mode = p.dark;
        v.override_text_color = None;
        v.panel_fill = p.panel;
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        v.window_shadow = Shadow::NONE;
        v.popup_shadow = Shadow::NONE;
        v.slider_trailing_fill = true;
        v.striped = false;
        v.hyperlink_color = p.heading;
        if p.dark {
            // (the game's own tooltip colours)
            v.window_fill = Color32::from_rgb(16, 0, 16);
            v.window_stroke = Stroke::new(2.0, Color32::from_rgb(40, 0, 127));
            v.extreme_bg_color = Color32::BLACK;
            v.faint_bg_color = Color32::from_white_alpha(10);
            v.code_bg_color = Color32::from_gray(20);
            v.warn_fg_color = Color32::from_rgb(230, 180, 60);
            v.error_fg_color = Color32::from_rgb(255, 110, 110);
        } else {
            v.window_fill = p.panel;
            v.window_stroke = Stroke::new(2.0, p.edge);
            v.extreme_bg_color = Color32::WHITE;
            v.faint_bg_color = Color32::from_rgb(224, 220, 211);
            v.code_bg_color = Color32::from_rgb(222, 218, 208);
            v.warn_fg_color = Color32::from_rgb(160, 100, 0);
            v.error_fg_color = Color32::from_rgb(180, 24, 24);
        }
        v.weak_text_color = Some(p.weak);
        v.selection.bg_fill = Color32::from_rgb(76, 128, 42);
        v.selection.stroke = Stroke::new(1.5, if p.dark { Color32::WHITE } else { Color32::from_rgb(20, 60, 10) });
        let w = &mut v.widgets;
        let (button, button_text, edge) = if p.dark {
            (Color32::from_rgb(111, 111, 111), Color32::from_rgb(230, 230, 230), Color32::BLACK)
        } else {
            (Color32::from_rgb(198, 198, 198), Color32::from_rgb(30, 30, 30), Color32::from_rgb(55, 55, 55))
        };
        let hover_text = if p.dark { p.hover_text } else { Color32::from_rgb(20, 20, 70) };
        let hover_fill = if p.dark { p.hover } else { Color32::from_rgb(188, 196, 236) };
        for (wv, fill, stroke, text) in [
            (&mut w.noninteractive, p.panel, Stroke::new(1.0, if p.dark { Color32::from_gray(90) } else { Color32::from_rgb(170, 165, 155) }), p.text),
            (&mut w.inactive, button, Stroke::new(1.5, edge), button_text),
            (&mut w.hovered, hover_fill, Stroke::new(1.5, edge), hover_text),
            (&mut w.active, if p.dark { Color32::from_rgb(100, 110, 170) } else { Color32::from_rgb(160, 172, 228) }, Stroke::new(2.0, edge), if p.dark { Color32::WHITE } else { hover_text }),
            (&mut w.open, hover_fill, Stroke::new(1.5, edge), hover_text),
        ] {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.bg_stroke = stroke;
            wv.fg_stroke = Stroke::new(1.5, text);
            wv.corner_radius = CornerRadius::ZERO;
            wv.expansion = 0.0;
        }
        w.noninteractive.weak_bg_fill = p.panel;
        w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    });
}

/// The header: stone darkened, the logo at the left, `right` (small text) at the right.
pub fn header(ui: &mut Ui, tex: &Textures, p: Palette, right: &str) {
    let rect = ui.max_rect();
    let painter = ui.painter();
    tile(painter, &tex.stone, rect, p.header_tint);
    painter.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 2.0), rect.max), 0.0, Color32::BLACK);
    let logo = "MINECRAFT 1.6.4 REMAKE";
    let scale = 3.0;
    let y = rect.center().y - 3.5 * scale;
    pixel_text(painter, Pos2::new(rect.min.x + 16.0, y), logo, scale, Color32::from_rgb(200, 200, 200), Some(Color32::from_rgb(40, 40, 40)));
    let galley = painter.layout_no_wrap(right.to_string(), egui::FontId::proportional(11.0), Color32::from_gray(170));
    painter.galley(Pos2::new(rect.max.x - 14.0 - galley.size().x, rect.center().y - galley.size().y / 2.0), galley, Color32::from_gray(170));
}

/// Fills the central area with the backdrop and the grass edge along its top.
pub fn backdrop(ui: &Ui, tex: &Textures, p: Palette) {
    let rect = ui.max_rect();
    let painter = ui.painter();
    tile(painter, &tex.dirt, rect, p.backdrop_tint);
    let size = tex.grass.size_vec2() * TEXEL;
    let strip = Rect::from_min_size(rect.min, Vec2::new(rect.width(), size.y));
    let uv = Rect::from_min_max(Pos2::new(strip.min.x / size.x, 0.0), Pos2::new(strip.max.x / size.x, 1.0));
    painter.image(tex.grass.id(), strip, uv, p.backdrop_tint);
}

/// The bottom status bar's background.
pub fn status_bar(ui: &Ui, tex: &Textures, p: Palette) {
    let rect = ui.max_rect();
    tile(ui.painter(), &tex.stone, rect, p.header_tint);
    ui.painter().rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.min.y + 2.0)), 0.0, Color32::BLACK);
}

/// A page tab drawn above the panel; the selected one has the panel's colour and joins it.
pub fn tab(ui: &mut Ui, p: Palette, label: &str, selected: bool) -> Response {
    let scale = 2.0;
    let text = pixel_text_size(label, scale);
    let size = Vec2::new(text.x + 20.0, 28.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    let hovered = resp.hovered() && !selected;
    let fill = if selected {
        p.panel
    } else if hovered {
        p.hover
    } else {
        p.tab
    };
    // the selected tab reaches down over the panel's top edge (see `panel`), so the two join
    let body = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, rect.max.y + if selected { 2.0 } else { 0.0 }));
    outline(painter, body, p.edge, !selected);
    let inner = Rect::from_min_max(body.min + Vec2::splat(2.0), Pos2::new(body.max.x - 2.0, body.max.y - if selected { 0.0 } else { 2.0 }));
    painter.rect_filled(inner, 0.0, fill);
    if !selected {
        bevel(painter, inner, 2.0);
    }
    let color = if selected {
        p.selected_tab_text
    } else if hovered {
        p.hover_text
    } else {
        p.tab_text
    };
    let pos = Pos2::new(inner.center().x - text.x / 2.0, inner.center().y - text.y / 2.0 + 1.0);
    pixel_text(painter, pos, label, scale, color, (!selected || p.dark).then_some(Color32::from_gray(40)));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The lighter top and left, darker bottom and right edges of a raised block.
fn bevel(painter: &egui::Painter, r: Rect, w: f32) {
    let light = Color32::from_white_alpha(70);
    let dark = Color32::from_black_alpha(80);
    painter.rect_filled(Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + w)), 0.0, light);
    painter.rect_filled(Rect::from_min_max(Pos2::new(r.min.x, r.min.y + w), Pos2::new(r.min.x + w, r.max.y)), 0.0, light);
    painter.rect_filled(Rect::from_min_max(Pos2::new(r.min.x, r.max.y - w), r.max), 0.0, dark);
    painter.rect_filled(Rect::from_min_max(Pos2::new(r.max.x - w, r.min.y), Pos2::new(r.max.x, r.max.y - w)), 0.0, dark);
}

/// A 2-point outline inside `r` (without its bottom edge unless `bottom`).
fn outline(painter: &egui::Painter, r: Rect, color: Color32, bottom: bool) {
    painter.rect_filled(Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + 2.0)), 0.0, color);
    painter.rect_filled(Rect::from_min_max(Pos2::new(r.min.x, r.min.y + 2.0), Pos2::new(r.min.x + 2.0, r.max.y)), 0.0, color);
    painter.rect_filled(Rect::from_min_max(Pos2::new(r.max.x - 2.0, r.min.y + 2.0), r.max), 0.0, color);
    if bottom {
        painter.rect_filled(Rect::from_min_max(Pos2::new(r.min.x + 2.0, r.max.y - 2.0), Pos2::new(r.max.x - 2.0, r.max.y)), 0.0, color);
    }
}

/// The content panel in `rect` with its outline, the top edge left open under the selected tab (`gap`, its x range).
pub fn panel_shapes(p: Palette, rect: Rect, gap: Option<(f32, f32)>) -> Vec<Shape> {
    let r = |min: Pos2, max: Pos2, c: Color32| Shape::rect_filled(Rect::from_min_max(min, max), 0.0, c);
    let (t, b) = (rect.min.y, rect.max.y);
    let mut out = vec![Shape::rect_filled(rect, 0.0, p.panel)];
    let spans = match gap {
        Some((a, z)) => [(rect.min.x, a + 2.0), (z - 2.0, rect.max.x)],
        None => [(rect.min.x, rect.max.x), (0.0, 0.0)],
    };
    for (a, z) in spans.into_iter().filter(|(a, z)| z > a) {
        out.push(r(Pos2::new(a, t), Pos2::new(z, t + 2.0), p.edge));
    }
    out.push(r(Pos2::new(rect.min.x, t + 2.0), Pos2::new(rect.min.x + 2.0, b), p.edge));
    out.push(r(Pos2::new(rect.max.x - 2.0, t + 2.0), Pos2::new(rect.max.x, b), p.edge));
    out.push(r(Pos2::new(rect.min.x, b - 2.0), Pos2::new(rect.max.x, b), p.edge));
    out
}

/// The content panel's inner margin.
pub const MARGIN: f32 = 14.0;

/// A big square button with a bevel and a dot-matrix label (Play, the server button). `green` is the main action.
pub fn big_button(ui: &mut Ui, label: &str, width: f32, green: bool, enabled: bool) -> Response {
    let scale = 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 40.0), if enabled { Sense::click() } else { Sense::hover() });
    let painter = ui.painter();
    let hovered = enabled && resp.hovered();
    let fill = match (enabled, green, hovered) {
        (false, _, _) => Color32::from_rgb(90, 90, 90),
        (true, true, false) => Color32::from_rgb(76, 128, 42),
        (true, true, true) => Color32::from_rgb(96, 156, 56),
        (true, false, false) => Color32::from_rgb(111, 111, 111),
        (true, false, true) => Color32::from_rgb(126, 136, 191),
    };
    painter.rect_filled(rect, 0.0, Color32::BLACK);
    let inner = rect.shrink(2.0);
    painter.rect_filled(inner, 0.0, fill);
    bevel(painter, inner, 3.0);
    let text = pixel_text_size(label, scale);
    let color = match (enabled, hovered) {
        (false, _) => Color32::from_gray(160),
        (true, true) => Color32::from_rgb(255, 255, 160),
        (true, false) => Color32::WHITE,
    };
    pixel_text(painter, inner.center() - text / 2.0, label, scale, color, Some(Color32::from_gray(40)));
    if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
}

/// A section title in the dot-matrix font with a rule under it.
pub fn section(ui: &mut Ui, p: Palette, title: &str) {
    ui.add_space(6.0);
    let scale = 2.0;
    let text = pixel_text_size(title, scale);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), text.y + 8.0), Sense::hover());
    let painter = ui.painter();
    pixel_text(painter, rect.min, title, scale, p.heading, None);
    painter.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, rect.max.y - 2.0), rect.max), 0.0, p.heading.gamma_multiply(0.5));
}

/// A one-line description under an option; `indent` lines it up with a checkbox's label.
pub fn note(ui: &mut Ui, text: &str, indent: bool) {
    ui.add_space(-4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = 0.0;
        if indent {
            ui.add_space(ui.spacing().icon_width + ui.spacing().icon_spacing);
        }
        ui.label(egui::RichText::new(text).size(11.5).weak());
    });
    ui.add_space(4.0);
}

/// A section title for pages that do not pass the palette (it follows the panel's dark or light look).
pub fn heading(ui: &mut Ui, title: &str) {
    section(ui, palette(ui.visuals().dark_mode), title);
}

/// Opens every collapsible section (the screenshot mode's expanded captures).
pub static EXPAND_ALL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A collapsible section, closed by default.
pub fn collapsing(ui: &mut Ui, title: &str, id: &str, add: impl FnOnce(&mut Ui)) {
    let open = EXPAND_ALL.load(std::sync::atomic::Ordering::Relaxed).then_some(true);
    egui::CollapsingHeader::new(egui::RichText::new(title).strong()).id_salt(id).open(open).show(ui, add);
}

// ------------------------------------------------------------------------------------------------ dot-matrix font

/// 5x7 glyphs, one byte per row, bit 4 = the leftmost column. Narrow glyphs keep their columns at the left.
fn glyph(c: char) -> [u8; 7] {
    match c.to_ascii_uppercase() {
        'A' => [0x0e, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'B' => [0x1e, 0x11, 0x11, 0x1e, 0x11, 0x11, 0x1e],
        'C' => [0x0e, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0e],
        'D' => [0x1e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1e],
        'E' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x1f],
        'F' => [0x1f, 0x10, 0x10, 0x1e, 0x10, 0x10, 0x10],
        'G' => [0x0e, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0f],
        'H' => [0x11, 0x11, 0x11, 0x1f, 0x11, 0x11, 0x11],
        'I' => [0x1c, 0x08, 0x08, 0x08, 0x08, 0x08, 0x1c],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0c],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1f],
        'M' => [0x11, 0x1b, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
        'O' => [0x0e, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'P' => [0x1e, 0x11, 0x11, 0x1e, 0x10, 0x10, 0x10],
        'Q' => [0x0e, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0d],
        'R' => [0x1e, 0x11, 0x11, 0x1e, 0x14, 0x12, 0x11],
        'S' => [0x0f, 0x10, 0x10, 0x0e, 0x01, 0x01, 0x1e],
        'T' => [0x1f, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0e],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0a, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0a],
        'X' => [0x11, 0x11, 0x0a, 0x04, 0x0a, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0a, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1f],
        '0' => [0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e],
        '1' => [0x08, 0x18, 0x08, 0x08, 0x08, 0x08, 0x1c],
        '2' => [0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f],
        '3' => [0x1e, 0x01, 0x01, 0x0e, 0x01, 0x01, 0x1e],
        '4' => [0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02],
        '5' => [0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e],
        '6' => [0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e],
        '7' => [0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e],
        '9' => [0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c],
        '.' => [0, 0, 0, 0, 0, 0x18, 0x18],
        '-' => [0, 0, 0, 0x1e, 0, 0, 0],
        _ => [0; 7],
    }
}

/// Columns a glyph uses (a space is three).
fn glyph_width(rows: &[u8; 7]) -> u32 {
    let bits = rows.iter().fold(0u8, |a, r| a | r);
    if bits == 0 { 3 } else { 5 - bits.trailing_zeros() }
}

pub fn pixel_text_size(text: &str, scale: f32) -> Vec2 {
    let cols: u32 = text.chars().map(|c| glyph_width(&glyph(c)) + 1).sum();
    Vec2::new((cols.saturating_sub(1)) as f32 * scale, 7.0 * scale)
}

/// Draws `text` in the dot-matrix font with its top left at `pos`; `shadow` is drawn one dot down and right first.
pub fn pixel_text(painter: &egui::Painter, pos: Pos2, text: &str, scale: f32, color: Color32, shadow: Option<Color32>) {
    let pos = pos.round();
    let mut layers = Vec::new();
    if let Some(s) = shadow {
        layers.push((Vec2::splat(scale), s));
    }
    layers.push((Vec2::ZERO, color));
    for (offset, color) in layers {
        let mut x = pos.x;
        for c in text.chars() {
            let rows = glyph(c);
            for (row, bits) in rows.iter().enumerate() {
                // one rectangle per run of lit dots
                let mut col = 0;
                while col < 5 {
                    if bits & (0x10 >> col) != 0 {
                        let start = col;
                        while col < 5 && bits & (0x10 >> col) != 0 {
                            col += 1;
                        }
                        let min = Pos2::new(x + start as f32 * scale, pos.y + row as f32 * scale) + offset;
                        painter.rect_filled(Rect::from_min_size(min, Vec2::new((col - start) as f32 * scale, scale)), 0.0, color);
                    } else {
                        col += 1;
                    }
                }
            }
            x += (glyph_width(&rows) + 1) as f32 * scale;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_widths() {
        assert_eq!(glyph_width(&glyph('M')), 5);
        assert_eq!(glyph_width(&glyph('I')), 3);
        assert_eq!(glyph_width(&glyph('.')), 2);
        assert_eq!(glyph_width(&glyph(' ')), 3);
        // "1.6": 3 + 1 + 2 + 1 + 5 columns
        assert_eq!(pixel_text_size("1.6", 1.0), Vec2::new(12.0, 7.0));
    }
}
