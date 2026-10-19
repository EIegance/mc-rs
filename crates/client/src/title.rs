//! `TitleScreen` (the main menu), bug-for-bug: splash text (unseeded `Random`, date overrides, the never-shown
//! splash skipped by its hash), the rotating, blurred panorama, the logo ("Minceraft" with probability 1e-4), the
//! buttons, version and copyright lines.
//!
//! Not ported: Realms (the button stays hidden: vanilla shows it only after a network check against Mojang's
//! servers, which the remake must not contact), the demo-mode buttons, the old-PowerPC/Java 1.5 warning (never
//! shown on Java 8), the click sound, and the screens the buttons open.

use crate::gui::{self, Button};
use crate::screen::{Action, MessageScreen, Screen};
use crate::Ctx;
use mc_jvm::JavaRandom;
use render_gl::{gl, glu_perspective, Texture};

pub struct TitleScreen {
    /// `ticks`: below 1e-4 the logo reads "Minceraft".
    ticks: f32,
    splash: String,
    time: i32,
    background: Option<Texture>,
    pub buttons: Vec<Button>,
    width: i32,
    height: i32,
    draw_offset: f32,
}

/// `String.hashCode()` (UTF-16 code units).
fn java_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

/// The local calendar date (month 1..12, day), from the system clock (`Calendar.getInstance()`).
fn local_date() -> (u32, u32) {
    // days since 1970-01-01 in local time: the offset is not available without a time-zone database, so UTC is
    // used (differs from vanilla only around midnight on the special dates)
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = (secs / 86400) as i64;
    // civil-from-days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (m, d)
}

impl TitleScreen {
    /// `new TitleScreen()`: the splash from `texts/splashes.txt` (trimmed, non-empty lines) with the screen class's
    /// static unseeded `Random`, then `ticks = RANDOM.nextFloat()`.
    pub fn new(ctx: &mut Ctx, random: &JavaRandom) -> Self {
        let mut splash = "missingno".to_string();
        if let Ok(bytes) = ctx.res.get("texts/splashes.txt") {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            let lines: Vec<String> =
                text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
            if !lines.is_empty() {
                loop {
                    splash = lines[random.next_int_bounded(lines.len() as i32) as usize].clone();
                    if java_hash(&splash) != 125780783 {
                        break;
                    }
                }
            }
        }
        let ticks = random.next_float();
        Self { ticks, splash, time: 0, background: None, buttons: Vec::new(), width: 0, height: 0, draw_offset: 0.0 }
    }

    /// `init(minecraft, width, height)` -> `init()`.
    fn init_screen(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.width = width;
        self.height = height;
        self.buttons.clear();
        if self.background.is_none() {
            self.background = Some(Texture::blank(256, 256));
        }
        let (month, day) = local_date();
        match (month, day) {
            (11, 9) => self.splash = "Happy birthday, ez!".into(),
            (6, 1) => self.splash = "Happy birthday, Notch!".into(),
            (12, 24) => self.splash = "Merry X-mas!".into(),
            (1, 1) => self.splash = "Happy new year!".into(),
            (10, 31) => self.splash = "OOoooOOOoooo! Spooky!".into(),
            _ => {}
        }
        let y = self.height / 4 + 48;
        let spacing = 24;
        self.buttons.push(Button::new(1, self.width / 2 - 100, y, &ctx.lang.translate("menu.singleplayer")));
        self.buttons.push(Button::new(2, self.width / 2 - 100, y + spacing, &ctx.lang.translate("menu.multiplayer")));
        let mut realms = Button::new(14, self.width / 2 - 100, y + spacing * 2, &ctx.lang.translate("menu.online"));
        realms.visible = false;
        self.buttons.push(realms);
        self.buttons.push(Button::sized(0, self.width / 2 - 100, y + 72 + 12, 98, 20, &ctx.lang.translate("menu.options")));
        self.buttons.push(Button::sized(4, self.width / 2 + 2, y + 72 + 12, 98, 20, &ctx.lang.translate("menu.quit")));
        self.buttons.push(Button::language(5, self.width / 2 - 124, y + 72 + 12));
    }

    /// `tick()`.
    fn tick_screen(&mut self) {
        self.time += 1;
    }

    /// `drawBackgroundBase`: the panorama cube, 64 slightly offset passes with falling alpha.
    fn draw_background_base(&mut self, ctx: &mut Ctx, tick_delta: f32) {
        unsafe {
            gl::MatrixMode(gl::PROJECTION);
            gl::PushMatrix();
            gl::LoadIdentity();
            glu_perspective(120.0, 1.0, 0.05, 10.0);
            gl::MatrixMode(gl::MODELVIEW);
            gl::PushMatrix();
            gl::LoadIdentity();
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Rotatef(180.0, 1.0, 0.0, 0.0);
            gl::Enable(gl::BLEND);
            gl::Disable(gl::ALPHA_TEST);
            gl::Disable(gl::CULL_FACE);
            gl::DepthMask(gl::FALSE);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        let n = 8;
        for i in 0..n * n {
            unsafe {
                gl::PushMatrix();
                let dx = ((i % n) as f32 / n as f32 - 0.5) / 64.0;
                let dy = ((i / n) as f32 / n as f32 - 0.5) / 64.0;
                gl::Translatef(dx, dy, 0.0);
                gl::Rotatef(mc_core_sin((self.time as f32 + tick_delta) / 400.0) * 25.0 + 20.0, 1.0, 0.0, 0.0);
                gl::Rotatef(-(self.time as f32 + tick_delta) * 0.1, 0.0, 1.0, 0.0);
            }
            for side in 0..6 {
                unsafe {
                    gl::PushMatrix();
                    match side {
                        1 => gl::Rotatef(90.0, 0.0, 1.0, 0.0),
                        2 => gl::Rotatef(180.0, 0.0, 1.0, 0.0),
                        3 => gl::Rotatef(-90.0, 0.0, 1.0, 0.0),
                        4 => gl::Rotatef(90.0, 1.0, 0.0, 0.0),
                        5 => gl::Rotatef(-90.0, 1.0, 0.0, 0.0),
                        _ => {}
                    }
                }
                ctx.bind(&format!("textures/gui/title/background/panorama_{side}.png"));
                let t = &mut ctx.tess;
                t.begin();
                t.color_rgb_alpha(16777215, 255 / (i + 1));
                let e = 0.0f32;
                t.vertex_uv(-1.0, -1.0, 1.0, (0.0 + e) as f64, (0.0 + e) as f64);
                t.vertex_uv(1.0, -1.0, 1.0, (1.0 - e) as f64, (0.0 + e) as f64);
                t.vertex_uv(1.0, 1.0, 1.0, (1.0 - e) as f64, (1.0 - e) as f64);
                t.vertex_uv(-1.0, 1.0, 1.0, (0.0 + e) as f64, (1.0 - e) as f64);
                t.end();
                unsafe { gl::PopMatrix() };
            }
            unsafe {
                gl::PopMatrix();
                gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::FALSE);
            }
        }
        ctx.tess.offset(0.0, 0.0, 0.0);
        unsafe {
            gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE);
            gl::MatrixMode(gl::PROJECTION);
            gl::PopMatrix();
            gl::MatrixMode(gl::MODELVIEW);
            gl::PopMatrix();
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::CULL_FACE);
            gl::Enable(gl::ALPHA_TEST);
            gl::Enable(gl::DEPTH_TEST);
        }
    }

    /// `drawBackgroundImage`: copy the 256x256 framebuffer corner into the background texture, draw it back three
    /// times shifted by -1/256, 0, +1/256 with alpha 1, 1/2, 1/3 (a horizontal blur).
    fn draw_background_image(&mut self, ctx: &mut Ctx) {
        self.background.unwrap().bind();
        unsafe {
            gl::CopyTexSubImage2D(gl::TEXTURE_2D, 0, 0, 0, 0, 0, 256, 256);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::FALSE);
        }
        let t = &mut ctx.tess;
        t.begin();
        let passes = 3;
        for p in 0..passes {
            t.color_f(1.0, 1.0, 1.0, 1.0 / (p + 1) as f32);
            let (w, h) = (self.width as f64, self.height as f64);
            let o = (p - passes / 2) as f32 / 256.0;
            let z = self.draw_offset as f64;
            t.vertex_uv(w, h, z, (0.0 + o) as f64, 0.0);
            t.vertex_uv(w, 0.0, z, (1.0 + o) as f64, 0.0);
            t.vertex_uv(0.0, 0.0, z, (1.0 + o) as f64, 1.0);
            t.vertex_uv(0.0, h, z, (0.0 + o) as f64, 1.0);
        }
        t.end();
        unsafe { gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE) };
    }

    /// `drawBackground`: panorama into a 256x256 viewport, 8 blur passes, then stretched over the screen.
    fn draw_background(&mut self, ctx: &mut Ctx, tick_delta: f32) {
        unsafe { gl::Viewport(0, 0, 256, 256) };
        self.draw_background_base(ctx, tick_delta);
        unsafe {
            gl::Disable(gl::TEXTURE_2D);
            gl::Enable(gl::TEXTURE_2D);
        }
        for _ in 0..8 {
            self.draw_background_image(ctx);
        }
        unsafe { gl::Viewport(0, 0, ctx.display_width, ctx.display_height) };
        let s = if self.width > self.height { 120.0f32 / self.width as f32 } else { 120.0f32 / self.height as f32 };
        let sh = self.height as f32 * s / 256.0;
        let sw = self.width as f32 * s / 256.0;
        unsafe {
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
        }
        let t = &mut ctx.tess;
        t.begin();
        t.color_f(1.0, 1.0, 1.0, 1.0);
        let (w, h, z) = (self.width as f64, self.height as f64, self.draw_offset as f64);
        t.vertex_uv(0.0, h, z, (0.5 - sh) as f64, (0.5 + sw) as f64);
        t.vertex_uv(w, h, z, (0.5 - sh) as f64, (0.5 - sw) as f64);
        t.vertex_uv(w, 0.0, z, (0.5 + sh) as f64, (0.5 - sw) as f64);
        t.vertex_uv(0.0, 0.0, z, (0.5 + sh) as f64, (0.5 + sw) as f64);
        t.end();
    }

    /// `render(mouseX, mouseY, tickDelta)`.
    fn render_screen(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, tick_delta: f32) {
        self.draw_background(ctx, tick_delta);
        let logo_w = 274;
        let lx = self.width / 2 - logo_w / 2;
        let ly = 30;
        gui::fill_gradient(&mut ctx.tess, self.draw_offset, 0, 0, self.width, self.height, -2130706433, 16777215);
        gui::fill_gradient(&mut ctx.tess, self.draw_offset, 0, 0, self.width, self.height, 0, i32::MIN);
        ctx.bind("textures/gui/title/minecraft.png");
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        let o = self.draw_offset;
        if (self.ticks as f64) < 1.0E-4 {
            gui::draw_texture(&mut ctx.tess, o, lx, ly, 0, 0, 99, 44);
            gui::draw_texture(&mut ctx.tess, o, lx + 99, ly, 129, 0, 27, 44);
            gui::draw_texture(&mut ctx.tess, o, lx + 99 + 26, ly, 126, 0, 3, 44);
            gui::draw_texture(&mut ctx.tess, o, lx + 99 + 26 + 3, ly, 99, 0, 26, 44);
            gui::draw_texture(&mut ctx.tess, o, lx + 155, ly, 0, 45, 155, 44);
        } else {
            gui::draw_texture(&mut ctx.tess, o, lx, ly, 0, 0, 155, 44);
            gui::draw_texture(&mut ctx.tess, o, lx + 155, ly, 0, 45, 155, 44);
        }
        ctx.tess.color_rgb(16777215);
        unsafe {
            gl::PushMatrix();
            gl::Translatef((self.width / 2 + 90) as f32, 70.0, 0.0);
            gl::Rotatef(-20.0, 0.0, 0.0, 1.0);
        }
        let pulse = 1.8f32
            - (mc_core_sin((ctx.timer.millis() % 1000) as f32 / 1000.0 * std::f32::consts::PI * 2.0) * 0.1).abs();
        let scale = pulse * 100.0 / (ctx.font.width(&self.splash) + 32) as f32;
        unsafe { gl::Scalef(scale, scale, scale) };
        let splash = self.splash.clone();
        gui::draw_centered_string(ctx, &splash, 0, -8, 16776960);
        unsafe { gl::PopMatrix() };
        gui::draw_string(ctx, "Minecraft 1.6.4", 2, self.height - 10, 16777215);
        let copyright = "Copyright Mojang AB. Do not distribute!";
        let cw = ctx.font.width(copyright);
        gui::draw_string(ctx, copyright, self.width - cw - 2, self.height - 10, 16777215);
        // Screen.render: the buttons
        let mut buttons = std::mem::take(&mut self.buttons);
        for b in buttons.iter_mut() {
            b.render(ctx, mouse_x, mouse_y);
        }
        self.buttons = buttons;
    }

    /// `Screen.mouseClicked` -> `buttonClicked`: the id of the button hit; each hit plays
    /// the click first (`soundEngine.play("random.click", 1.0F, 1.0F)`).
    fn clicked_ids(&mut self, mouse_x: i32, mouse_y: i32, button: i32) -> Vec<i32> {
        let mut hit = Vec::new();
        if button == 0 {
            for b in &self.buttons {
                if b.clicked(mouse_x, mouse_y) {
                    crate::sound::click();
                    hit.push(b.id);
                }
            }
        }
        hit
    }
}

impl Screen for TitleScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.init_screen(ctx, width, height);
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.tick_screen();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, delta: f32) {
        self.render_screen(ctx, mouse_x, mouse_y, delta);
    }

    /// `buttonClicked`: options (0), singleplayer (1), multiplayer (2), quit (4), language (5).
    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.clicked_ids(mouse_x, mouse_y, button) {
            let open: Box<dyn Screen> = match id {
                0 => Box::new(crate::options_screens::OptionsScreen::new()),
                1 => Box::new(crate::worlds::SelectWorldScreen::new()),
                2 => Box::new(crate::multiplayer::MultiplayerScreen::new()),
                4 => return Action::Quit,
                5 => Box::new(crate::options_screens::LanguageScreen::new()),
                14 => Box::new(MessageScreen::not_ported(ctx, "menu.online", "Minecraft Realms")),
                _ => continue,
            };
            return Action::Open(open);
        }
        Action::None
    }

    /// `TitleScreen.keyPressed` does nothing (Escape included).
    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    fn is_title(&self) -> bool {
        true
    }
}

/// `MathHelper.sin` (the 65,536-entry sine table).
fn mc_core_sin(x: f32) -> f32 {
    mc_core::math_helper::sin(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A title screen with the buttons of `init` (as a 427x240 GUI lays them out), without a `Ctx`.
    fn screen() -> TitleScreen {
        let (width, height) = (427, 240);
        let y = height / 4 + 48;
        let mut realms = Button::new(14, width / 2 - 100, y + 48, "Minecraft Realms");
        realms.visible = false;
        let buttons = vec![
            Button::new(1, width / 2 - 100, y, "Singleplayer"),
            Button::new(2, width / 2 - 100, y + 24, "Multiplayer"),
            realms,
            Button::sized(0, width / 2 - 100, y + 84, 98, 20, "Options"),
            Button::sized(4, width / 2 + 2, y + 84, 98, 20, "Quit"),
            Button::language(5, width / 2 - 124, y + 84),
        ];
        TitleScreen { ticks: 0.5, splash: String::new(), time: 0, background: None, buttons, width, height, draw_offset: 0.0 }
    }

    /// `Screen.mouseClicked`: every button hit by a left click plays `random.click` once, then runs its action.
    #[test]
    fn a_click_on_each_title_button_queues_random_click_once() {
        crate::sound::install_test_engine();
        let mut s = screen();
        let centres: Vec<(i32, i32, i32)> = s.buttons.iter().map(|b| (b.id, b.x + b.width / 2, b.y + b.height / 2)).collect();
        let mut clicks = 0;
        for (id, x, y) in centres {
            let hit = s.clicked_ids(x, y, 0);
            if id == 14 {
                // the invisible Realms button is not hit and plays nothing
                assert!(hit.is_empty());
            } else {
                assert_eq!(hit, vec![id]);
                clicks += 1;
            }
            assert_eq!(crate::sound::test_played("random.click"), clicks, "button {id}");
        }
        assert_eq!(clicks, 5);
    }

    #[test]
    fn a_miss_or_a_right_click_plays_no_click() {
        crate::sound::install_test_engine();
        let mut s = screen();
        assert!(s.clicked_ids(0, 0, 0).is_empty());
        let b = &s.buttons[0];
        let (x, y) = (b.x + 5, b.y + 5);
        assert!(s.clicked_ids(x, y, 1).is_empty());
        assert!(s.clicked_ids(x, y, 2).is_empty());
        assert_eq!(crate::sound::test_played("random.click"), 0);
    }
}
