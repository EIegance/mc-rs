//! `CreditsScreen` (the end poem and the credits): opened by game event 4, the server's answer to a player who touched the exit
//! portal of the End (`ServerPlayerEntity.changeDimension(1)` from the End removed the entity). The text scrolls up; when it has
//! run out, or on Escape, the screen sends `ClientStatus 1` and closes - the server's `PlayerManager.respawn(player, 0, true)`
//! then puts the player in the overworld. Without that answer the player stays a ghost: removed on the server, flying on the client.

use crate::screen::{Action, Base, Screen};
use crate::Ctx;
use mc_jvm::JavaRandom;
use render_gl::gl;

pub struct CreditsScreen {
    base: Base,
    ticks_open: i32,
    lines: Option<Vec<String>>,
    credits_height: i32,
    speed: f32,
}

impl CreditsScreen {
    pub fn new() -> Self {
        Self { base: Base::default(), ticks_open: 0, lines: None, credits_height: 0, speed: 0.5 }
    }

    /// `CreditsScreen.init`: `texts/end.txt` (the poem; its scrambled-name marker becomes obfuscated `X`s from a `Random(8124371)`), eight
    /// empty lines, then `texts/credits.txt`, every line split to 274 pixels with an empty line after it.
    fn load(&mut self, ctx: &mut Ctx) {
        if self.lines.is_some() {
            return;
        }
        let name = ctx.local.name.clone();
        let marker = "\u{a7}f\u{a7}k\u{a7}a\u{a7}b";
        let width = 274;
        let mut lines: Vec<String> = Vec::new();
        let rng = JavaRandom::new(8124371);
        if let Ok(bytes) = ctx.res.get("texts/end.txt") {
            for raw in String::from_utf8_lossy(&bytes).lines() {
                let mut line = raw.replace("PLAYERNAME", &name);
                while let Some(at) = line.find(marker) {
                    let before = line[..at].to_string();
                    let after = line[at + marker.len()..].to_string();
                    let n = (rng.next_int_bounded(4) + 3) as usize;
                    line = format!("{before}\u{a7}f\u{a7}k{}{after}", &"XXXXXXXX"[..n]);
                }
                lines.extend(ctx.font.split(&line, width));
                lines.push(String::new());
            }
        }
        for _ in 0..8 {
            lines.push(String::new());
        }
        if let Ok(bytes) = ctx.res.get("texts/credits.txt") {
            for raw in String::from_utf8_lossy(&bytes).lines() {
                let line = raw.replace("PLAYERNAME", &name).replace('\t', "    ");
                lines.extend(ctx.font.split(&line, width));
                lines.push(String::new());
            }
        }
        self.credits_height = lines.len() as i32 * 12;
        self.lines = Some(lines);
    }

    /// `respawn()`: `ClientStatusPacket(1)`, then `openScreen(null)`.
    fn respawn(ctx: &mut Ctx) -> Action {
        ctx.respawn = true;
        Action::ResumeGame
    }

    fn render_background(&self, ctx: &mut Ctx, tick_delta: f32) {
        ctx.bind("textures/gui/options_background.png");
        let (width, height) = (self.base.width, self.base.height);
        let t = self.ticks_open as f32 + tick_delta;
        let var6 = 0.0f32 - t * 0.5f32 * self.speed;
        let var7 = height as f32 - t * 0.5f32 * self.speed;
        let var8 = 0.015625f32;
        let mut var9 = t * 0.02f32;
        let var10 = (self.credits_height + height + height + 24) as f32 / self.speed;
        let var11 = (var10 - 20.0f32 - t) * 0.005f32;
        if var11 < var9 {
            var9 = var11;
        }
        if var9 > 1.0 {
            var9 = 1.0;
        }
        var9 *= var9;
        var9 = var9 * 96.0 / 255.0;
        let tess = &mut ctx.tess;
        tess.begin();
        tess.color_f3(var9, var9, var9);
        let (w, h) = (width as f64, height as f64);
        tess.vertex_uv(0.0, h, 0.0, 0.0, (var6 * var8) as f64);
        tess.vertex_uv(w, h, 0.0, (width as f32 * var8) as f64, (var6 * var8) as f64);
        tess.vertex_uv(w, 0.0, 0.0, (width as f32 * var8) as f64, (var7 * var8) as f64);
        tess.vertex_uv(0.0, 0.0, 0.0, 0.0, (var7 * var8) as f64);
        tess.end();
    }
}

impl Screen for CreditsScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.load(ctx);
    }

    fn tick(&mut self, ctx: &mut Ctx) {
        self.ticks_open += 1;
        let limit = (self.credits_height + self.base.height + self.base.height + 24) as f32 / self.speed;
        if self.ticks_open as f32 > limit {
            ctx.respawn = true;
            ctx.pending = Some(Action::ResumeGame);
        }
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            return Self::respawn(ctx);
        }
        Action::None
    }

    fn mouse_clicked(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, _b: i32) -> Action {
        Action::None
    }

    fn render(&mut self, ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, tick_delta: f32) {
        self.render_background(ctx, tick_delta);
        let (width, height) = (self.base.width, self.base.height);
        let var5 = 274;
        let var6 = width / 2 - var5 / 2;
        let var7 = height + 50;
        let var8 = -(self.ticks_open as f32 + tick_delta) * self.speed;
        unsafe {
            gl::PushMatrix();
            gl::Translatef(0.0, var8, 0.0);
        }
        ctx.bind("textures/gui/title/minecraft.png");
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
        crate::gui::draw_texture(&mut ctx.tess, 0.0, var6, var7, 0, 0, 155, 44);
        crate::gui::draw_texture(&mut ctx.tess, 0.0, var6 + 155, var7, 0, 45, 155, 44);
        let lines = self.lines.clone().unwrap_or_default();
        let mut var9 = var7 + 200;
        for (i, line) in lines.iter().enumerate() {
            if i == lines.len() - 1 {
                let var11 = var9 as f32 + var8 - (height / 2 - 6) as f32;
                if var11 < 0.0 {
                    unsafe { gl::Translatef(0.0, -var11, 0.0) };
                }
            }
            if var9 as f32 + var8 + 12.0 + 8.0 > 0.0 && (var9 as f32 + var8) < height as f32 {
                if let Some(centered) = line.strip_prefix("[C]") {
                    let w = ctx.font.width(centered);
                    ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, centered, var6 + (var5 - w) / 2, var9, 16777215);
                } else {
                    ctx.font.set_random_seed(i as i64 * 4238972211i64 + (self.ticks_open / 4) as i64);
                    ctx.font.draw_with_shadow(&mut ctx.res, &mut ctx.tess, line, var6, var9, 16777215);
                }
            }
            var9 += 12;
        }
        unsafe { gl::PopMatrix() };
        ctx.bind("textures/misc/vignette.png");
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::ZERO, gl::ONE_MINUS_SRC_COLOR);
        }
        let tess = &mut ctx.tess;
        tess.begin();
        tess.color_f(1.0, 1.0, 1.0, 1.0);
        let (w, h) = (width as f64, height as f64);
        tess.vertex_uv(0.0, h, 0.0, 0.0, 1.0);
        tess.vertex_uv(w, h, 0.0, 1.0, 1.0);
        tess.vertex_uv(w, 0.0, 0.0, 1.0, 0.0);
        tess.vertex_uv(0.0, 0.0, 0.0, 0.0, 0.0);
        tess.end();
        unsafe { gl::Disable(gl::BLEND) };
    }

    /// `shouldPauseGame()`: true (the integrated server's world stands still behind the credits).
    fn pauses_game(&self) -> bool {
        true
    }
}
