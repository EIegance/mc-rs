//! `GuiElement` drawing helpers, `ButtonWidget` and `LanguageButton`, bug-for-bug.

// Signatures mirror the original methods (vanilla passes many ints).
#![allow(clippy::too_many_arguments)]

use crate::Ctx;
use render_gl::{gl, Tesselator};

/// `GuiElement.fill(x1, y1, x2, y2, color)`.
pub fn fill(tess: &mut Tesselator, mut x1: i32, mut y1: i32, mut x2: i32, mut y2: i32, color: i32) {
    if x1 < x2 {
        std::mem::swap(&mut x1, &mut x2);
    }
    if y1 < y2 {
        std::mem::swap(&mut y1, &mut y2);
    }
    let a = (color >> 24 & 0xFF) as f32 / 255.0;
    let r = (color >> 16 & 0xFF) as f32 / 255.0;
    let g = (color >> 8 & 0xFF) as f32 / 255.0;
    let b = (color & 0xFF) as f32 / 255.0;
    unsafe {
        gl::Enable(gl::BLEND);
        gl::Disable(gl::TEXTURE_2D);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::Color4f(r, g, b, a);
    }
    tess.begin();
    tess.vertex(x1 as f64, y2 as f64, 0.0);
    tess.vertex(x2 as f64, y2 as f64, 0.0);
    tess.vertex(x2 as f64, y1 as f64, 0.0);
    tess.vertex(x1 as f64, y1 as f64, 0.0);
    tess.end();
    unsafe {
        gl::Enable(gl::TEXTURE_2D);
        gl::Disable(gl::BLEND);
    }
}

/// `GuiElement.fillGradient(x1, y1, x2, y2, color1, color2)` (top colour1, bottom colour2).
pub fn fill_gradient(tess: &mut Tesselator, draw_offset: f32, x1: i32, y1: i32, x2: i32, y2: i32, c1: i32, c2: i32) {
    let f = |c: i32, s: i32| (c >> s & 0xFF) as f32 / 255.0;
    unsafe {
        gl::Disable(gl::TEXTURE_2D);
        gl::Enable(gl::BLEND);
        gl::Disable(gl::ALPHA_TEST);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::ShadeModel(gl::SMOOTH);
    }
    tess.begin();
    tess.color_f(f(c1, 16), f(c1, 8), f(c1, 0), f(c1, 24));
    tess.vertex(x2 as f64, y1 as f64, draw_offset as f64);
    tess.vertex(x1 as f64, y1 as f64, draw_offset as f64);
    tess.color_f(f(c2, 16), f(c2, 8), f(c2, 0), f(c2, 24));
    tess.vertex(x1 as f64, y2 as f64, draw_offset as f64);
    tess.vertex(x2 as f64, y2 as f64, draw_offset as f64);
    tess.end();
    unsafe {
        gl::ShadeModel(gl::FLAT);
        gl::Disable(gl::BLEND);
        gl::Enable(gl::ALPHA_TEST);
        gl::Enable(gl::TEXTURE_2D);
    }
}

/// `GuiElement.drawTexture(x, y, u, v, width, height)` (256x256 texture space).
pub fn draw_texture(tess: &mut Tesselator, draw_offset: f32, x: i32, y: i32, u: i32, v: i32, w: i32, h: i32) {
    let s = 0.00390625f32;
    let z = draw_offset as f64;
    tess.begin();
    tess.vertex_uv((x) as f64, (y + h) as f64, z, (u as f32 * s) as f64, ((v + h) as f32 * s) as f64);
    tess.vertex_uv((x + w) as f64, (y + h) as f64, z, ((u + w) as f32 * s) as f64, ((v + h) as f32 * s) as f64);
    tess.vertex_uv((x + w) as f64, (y) as f64, z, ((u + w) as f32 * s) as f64, (v as f32 * s) as f64);
    tess.vertex_uv((x) as f64, (y) as f64, z, (u as f32 * s) as f64, (v as f32 * s) as f64);
    tess.end();
}

/// `drawCenteredString` (with shadow).
pub fn draw_centered_string(ctx: &mut Ctx, text: &str, cx: i32, y: i32, color: i32) {
    let w = ctx.font.width(text);
    ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, text, cx - w / 2, y, color);
}

/// `drawString` (with shadow).
pub fn draw_string(ctx: &mut Ctx, text: &str, x: i32, y: i32, color: i32) {
    ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, text, x, y, color);
}

/// `ButtonWidget` / `LanguageButton` (the globe icon, no text).
pub struct Button {
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub message: String,
    pub active: bool,
    pub visible: bool,
    pub hovered: bool,
    pub language: bool,
    /// `OptionSliderWidget.value` (None: a plain button). The id is the option's ordinal.
    pub slider: Option<f32>,
    pub dragging: bool,
}

impl Button {
    pub fn new(id: i32, x: i32, y: i32, message: &str) -> Self {
        Self::sized(id, x, y, 200, 20, message)
    }

    pub fn sized(id: i32, x: i32, y: i32, width: i32, height: i32, message: &str) -> Self {
        Self {
            id,
            x,
            y,
            width,
            height,
            message: message.into(),
            active: true,
            visible: true,
            hovered: false,
            language: false,
            slider: None,
            dragging: false,
        }
    }

    /// `OptionSliderWidget(id, x, y, option, message, value)`: 150x20.
    pub fn slider(id: i32, x: i32, y: i32, message: &str, value: f32) -> Self {
        let mut b = Self::sized(id, x, y, 150, 20, message);
        b.slider = Some(value);
        b
    }

    /// `OptionButtonWidget(id, x, y, option, message)`: 150x20.
    pub fn option(id: i32, x: i32, y: i32, message: &str) -> Self {
        Self::sized(id, x, y, 150, 20, message)
    }

    pub fn language(id: i32, x: i32, y: i32) -> Self {
        let mut b = Self::sized(id, x, y, 20, 20, "");
        b.language = true;
        b
    }

    fn y_image(&self, hovered: bool) -> i32 {
        if self.slider.is_some() || !self.active {
            0
        } else if hovered {
            2
        } else {
            1
        }
    }

    pub fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) {
        if !self.visible {
            return;
        }
        ctx.bind("textures/gui/widgets.png");
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let hovered = mouse_x >= self.x && mouse_y >= self.y && mouse_x < self.x + self.width && mouse_y < self.y + self.height;
        if self.language {
            let v = if hovered { 106 + self.height } else { 106 };
            draw_texture(&mut ctx.tess, 0.0, self.x, self.y, 0, v, self.width, self.height);
            return;
        }
        self.hovered = hovered;
        let img = self.y_image(self.hovered);
        draw_texture(&mut ctx.tess, 0.0, self.x, self.y, 0, 46 + img * 20, self.width / 2, self.height);
        draw_texture(&mut ctx.tess, 0.0, self.x + self.width / 2, self.y, 200 - self.width / 2, 46 + img * 20, self.width / 2, self.height);
        // renderBackground: the slider knob (and dragging)
        if let Some(mut value) = self.slider {
            if self.dragging {
                value = ((mouse_x - (self.x + 4)) as f32 / (self.width - 8) as f32).clamp(0.0, 1.0);
                self.set_slider(ctx, value);
            }
            unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
            let kx = self.x + (value * (self.width - 8) as f32) as i32;
            draw_texture(&mut ctx.tess, 0.0, kx, self.y, 0, 66, 4, 20);
            draw_texture(&mut ctx.tess, 0.0, kx + 4, self.y, 196, 66, 4, 20);
        }
        let color = if !self.active {
            -6250336
        } else if self.hovered {
            16777120
        } else {
            14737632
        };
        draw_centered_string(ctx, &self.message.clone(), self.x + self.width / 2, self.y + (self.height - 8) / 2, color);
    }

    /// The slider's new value: `options.set(option, value)` and the message from `getAsString`.
    fn set_slider(&mut self, ctx: &mut Ctx, value: f32) {
        self.slider = Some(value);
        if let Some(o) = crate::options::Opt::by_id(self.id) {
            if o == crate::options::Opt::FramerateLimit {
                // (the Max Framerate slider of Video Settings, `fps_slider.rs`: it edits the `fps_limit` key)
                self.message = crate::fps_slider::on_slide(&ctx.lang.translate("options.framerateLimit"), value);
                return;
            }
            ctx.options.set_float(o, value);
            // (vanilla's `GameOptions.set` resets the chat for these five: every line is split again at the new width, scale and heights)
            if matches!(
                o,
                crate::options::Opt::ChatOpacity | crate::options::Opt::ChatHeightFocused | crate::options::Opt::ChatHeightUnfocused | crate::options::Opt::ChatWidth | crate::options::Opt::ChatScale
            ) {
                ctx.chat.borrow_mut().reset(&ctx.font, &ctx.options);
            }
            self.message = ctx.options.get_as_string(o, &ctx.lang);
        }
    }

    /// `mouseClicked(minecraft, x, y)` with the slider's override (sets the value and starts dragging).
    pub fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32) -> bool {
        if !self.clicked(mouse_x, mouse_y) {
            return false;
        }
        if self.slider.is_some() {
            let value = ((mouse_x - (self.x + 4)) as f32 / (self.width - 8) as f32).clamp(0.0, 1.0);
            self.set_slider(ctx, value);
            self.dragging = true;
        }
        true
    }

    /// `mouseClicked(minecraft, x, y)`: whether the click hits an active, visible button.
    pub fn clicked(&self, mouse_x: i32, mouse_y: i32) -> bool {
        self.active && self.visible && mouse_x >= self.x && mouse_y >= self.y && mouse_x < self.x + self.width && mouse_y < self.y + self.height
    }
}
