//! ST-SHELL: the Studio's own look: a dark neutral "production app" theme (flat panels, thin borders, one blue accent, compact rows).
//! No Minecraft textures or fonts in the chrome. Dark is the default; a light variant stays for the View menu.

use eframe::egui::{self, Color32, CornerRadius, Margin, Rect, Shadow, Stroke, Ui};

/// The colours of one look.
#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// The window and viewport background.
    pub bg: Color32,
    /// Docked panels.
    pub panel: Color32,
    /// Raised surfaces: buttons, menu bar, tabs.
    pub raised: Color32,
    pub border: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub warn: Color32,
    pub error: Color32,
    pub ok: Color32,
    /// Section titles (the accent).
    pub heading: Color32,
}

const DARK: Palette = Palette {
    dark: true,
    bg: Color32::from_rgb(0x1E, 0x1E, 0x1E),
    panel: Color32::from_rgb(0x25, 0x25, 0x26),
    raised: Color32::from_rgb(0x2D, 0x2D, 0x30),
    border: Color32::from_rgb(0x3C, 0x3C, 0x3C),
    text: Color32::from_rgb(0xD4, 0xD4, 0xD4),
    weak: Color32::from_rgb(0x8A, 0x8A, 0x8A),
    accent: Color32::from_rgb(0x3D, 0x8E, 0xE6),
    warn: Color32::from_rgb(0xE5, 0xA5, 0x0A),
    error: Color32::from_rgb(0xF0, 0x6B, 0x6B),
    ok: Color32::from_rgb(0x6C, 0xC0, 0x7A),
    heading: Color32::from_rgb(0x6F, 0xB1, 0xF5),
};

const LIGHT: Palette = Palette {
    dark: false,
    bg: Color32::from_rgb(0xE8, 0xE8, 0xE8),
    panel: Color32::from_rgb(0xF3, 0xF3, 0xF3),
    raised: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    border: Color32::from_rgb(0xC8, 0xC8, 0xC8),
    text: Color32::from_rgb(0x2B, 0x2B, 0x2B),
    weak: Color32::from_rgb(0x70, 0x70, 0x70),
    accent: Color32::from_rgb(0x1F, 0x6F, 0xCC),
    warn: Color32::from_rgb(0x9A, 0x62, 0x00),
    error: Color32::from_rgb(0xB4, 0x1E, 0x1E),
    ok: Color32::from_rgb(0x1E, 0x7A, 0x2E),
    heading: Color32::from_rgb(0x1F, 0x6F, 0xCC),
};

pub fn palette(dark: bool) -> Palette {
    if dark { DARK } else { LIGHT }
}

/// Status colours for messages, readable on either look.
pub fn ok(ui: &Ui) -> Color32 {
    palette(ui.visuals().dark_mode).ok
}
#[allow(dead_code)]
pub fn warn(ui: &Ui) -> Color32 {
    ui.visuals().warn_fg_color
}
pub fn err(ui: &Ui) -> Color32 {
    ui.visuals().error_fg_color
}

/// Applies the look to egui: flat widgets, 3 px corners, 13 px body text, compact rows.
pub fn apply(ctx: &egui::Context, p: Palette) {
    ctx.set_theme(if p.dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 4.0);
        style.spacing.button_padding = egui::vec2(8.0, 2.0);
        style.spacing.interact_size.y = 20.0;
        style.spacing.menu_margin = Margin::same(4);
        for (id, font) in style.text_styles.iter_mut() {
            match id {
                egui::TextStyle::Body | egui::TextStyle::Button => font.size = 13.0,
                egui::TextStyle::Small => font.size = 11.0,
                egui::TextStyle::Heading => font.size = 16.0,
                _ => {}
            }
        }
        let v = &mut style.visuals;
        v.dark_mode = p.dark;
        v.override_text_color = None;
        v.panel_fill = p.panel;
        v.window_fill = p.panel;
        v.window_stroke = Stroke::new(1.0, p.border);
        v.window_corner_radius = CornerRadius::same(4);
        v.menu_corner_radius = CornerRadius::same(3);
        v.window_shadow = Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(90) };
        v.popup_shadow = v.window_shadow;
        v.slider_trailing_fill = true;
        v.striped = false;
        v.hyperlink_color = p.accent;
        v.extreme_bg_color = if p.dark { Color32::from_rgb(0x1A, 0x1A, 0x1A) } else { Color32::WHITE };
        v.faint_bg_color = Color32::from_rgba_unmultiplied(128, 128, 128, 14);
        v.code_bg_color = p.bg;
        v.warn_fg_color = p.warn;
        v.error_fg_color = p.error;
        v.weak_text_color = Some(p.weak);
        v.selection.bg_fill = p.accent.gamma_multiply(0.55);
        v.selection.stroke = Stroke::new(1.0, if p.dark { Color32::WHITE } else { p.accent });
        let w = &mut v.widgets;
        let hover = if p.dark { Color32::from_rgb(0x3A, 0x3A, 0x3E) } else { Color32::from_rgb(0xE2, 0xEC, 0xF8) };
        let press = p.accent.gamma_multiply(if p.dark { 0.7 } else { 0.35 });
        for (wv, fill, stroke, text) in [
            (&mut w.noninteractive, p.panel, Stroke::new(1.0, p.border), p.text),
            (&mut w.inactive, p.raised, Stroke::new(1.0, p.border), p.text),
            (&mut w.hovered, hover, Stroke::new(1.0, p.accent.gamma_multiply(0.8)), p.text),
            (&mut w.active, press, Stroke::new(1.0, p.accent), if p.dark { Color32::WHITE } else { p.text }),
            (&mut w.open, hover, Stroke::new(1.0, p.border), p.text),
        ] {
            wv.bg_fill = fill;
            wv.weak_bg_fill = fill;
            wv.bg_stroke = stroke;
            wv.fg_stroke = Stroke::new(1.0, text);
            wv.corner_radius = CornerRadius::same(3);
            wv.expansion = 0.0;
        }
    });
}

/// The frame of a docked panel.
pub fn panel_frame(p: Palette) -> egui::Frame {
    egui::Frame::NONE.fill(p.panel).stroke(Stroke::new(1.0, p.border)).inner_margin(Margin::symmetric(8, 6))
}

/// The frame of the menu / toolbar strips.
pub fn bar_frame(p: Palette) -> egui::Frame {
    egui::Frame::NONE.fill(p.raised).stroke(Stroke::new(1.0, p.border)).inner_margin(Margin::symmetric(8, 2))
}

/// A section title: small caps-like accent text with a thin rule under it.
pub fn section(ui: &mut Ui, p: Palette, title: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(title).strong().color(p.heading));
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), ui.cursor().min.y, Stroke::new(1.0, p.border));
    ui.add_space(4.0);
}

/// A section title for pages that do not pass the palette (it follows the dark or light look).
pub fn heading(ui: &mut Ui, title: &str) {
    section(ui, palette(ui.visuals().dark_mode), title);
}

/// A flat tab button: the selected one gets the accent underline. Returns whether it was clicked.
pub fn tab(ui: &mut Ui, p: Palette, label: &str, selected: bool) -> egui::Response {
    let text = egui::RichText::new(label).color(if selected { p.text } else { p.weak });
    let resp = ui.add(egui::Button::new(text).frame(false).min_size(egui::vec2(0.0, 22.0)));
    if selected {
        let r: Rect = resp.rect;
        ui.painter().hline(r.x_range(), r.bottom() - 1.0, Stroke::new(2.0, p.accent));
    }
    resp
}

/// A square tool button for the tools strip: a short label, highlighted when `on`.
pub fn tool_button(ui: &mut Ui, p: Palette, label: &str, on: bool) -> egui::Response {
    let size = egui::vec2(34.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if on {
        p.accent.gamma_multiply(0.6)
    } else if resp.hovered() {
        p.raised
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 3.0, fill);
    if on {
        ui.painter().rect_filled(Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height())), 0.0, p.accent);
    }
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.0), if on { Color32::WHITE } else { p.text });
    resp
}

/// A collapsible section, closed by default.
#[allow(dead_code)]
pub fn collapsing(ui: &mut Ui, title: &str, id: &str, add: impl FnOnce(&mut Ui)) {
    egui::CollapsingHeader::new(egui::RichText::new(title).strong()).id_salt(id).show(ui, add);
}
