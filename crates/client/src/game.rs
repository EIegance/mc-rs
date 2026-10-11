//! The in-world preview: a free-flying camera over the loaded chunks (no player entity, no ticking world yet), the
//! HUD's crosshair and hotbar frame, the F3 position lines, the loading screen and `GameMenuScreen`.

use crate::gui::{self, Button};
use crate::options_screens::OptionsScreen;
use crate::render_world::WorldRenderer;
use crate::screen::{draw_background_texture, render_background, Action, Base, MessageScreen, Screen};
use crate::world_load::LoadedWorld;
use crate::Ctx;
use render_gl::{gl, glu_perspective};

pub struct Game {
    pub name: String,
    renderer: WorldRenderer,
    pos: (f64, f64, f64),
    prev: (f64, f64, f64),
    pub yaw: f32,
    pub pitch: f32,
    notes: Vec<String>,
    /// Ticks since the world was entered (the controls tip fades out).
    age: i32,
    pub debug: bool,
}

impl Game {
    pub fn new(ctx: &mut Ctx, w: LoadedWorld) -> Self {
        let renderer = WorldRenderer::new(&mut ctx.res, &w.layout, &w.meshes);
        let pos = (w.camera.0, w.camera.1, w.camera.2);
        Self {
            name: w.name,
            renderer,
            pos,
            prev: pos,
            yaw: w.camera.3,
            pitch: w.camera.4,
            notes: w.notes,
            age: 0,
            debug: false,
        }
    }

    /// Mouse look (`EntityRenderer.updateCameraAndRender`: sensitivity curve, then `Entity.setAngles`).
    pub fn look(&mut self, ctx: &Ctx, dx: f64, dy: f64) {
        let f = ctx.options.sensitivity * 0.6 + 0.2;
        let f = f * f * f * 8.0;
        let (mx, my) = (dx as f32 * f, -dy as f32 * f);
        let inv = if ctx.options.invert_mouse { -1.0 } else { 1.0 };
        self.yaw += mx * 0.15;
        self.pitch -= my * inv * 0.15;
        self.pitch = self.pitch.clamp(-90.0, 90.0);
    }

    /// One tick of free flight (WASD from the key bindings, jump up, sneak down; Ctrl doubles the speed).
    pub fn tick(&mut self, ctx: &Ctx, playing: bool) {
        self.age += 1;
        self.prev = self.pos;
        if !playing {
            return;
        }
        let key = |i: usize| ctx.keys_down.contains(&ctx.options.keys[i].code);
        let (mut fwd, mut strafe, mut up) = (0.0f64, 0.0f64, 0.0f64);
        if key(2) {
            fwd += 1.0;
        }
        if key(4) {
            fwd -= 1.0;
        }
        if key(3) {
            strafe += 1.0;
        }
        if key(5) {
            strafe -= 1.0;
        }
        if key(6) {
            up += 1.0;
        }
        if key(7) {
            up -= 1.0;
        }
        let speed = if ctx.ctrl { 1.1 } else { 0.55 };
        let yaw = (self.yaw as f64).to_radians();
        let (s, c) = (yaw.sin(), yaw.cos());
        self.pos.0 += (strafe * c - fwd * s) * speed;
        self.pos.2 += (fwd * c + strafe * s) * speed;
        self.pos.1 += up * speed;
    }

    fn camera(&self, partial: f32) -> (f64, f64, f64) {
        let p = partial as f64;
        (
            self.prev.0 + (self.pos.0 - self.prev.0) * p,
            self.prev.1 + (self.pos.1 - self.prev.1) * p,
            self.prev.2 + (self.pos.2 - self.prev.2) * p,
        )
    }

    /// The 3D view: sky colour, fog by render distance, the terrain.
    pub fn render_world(&self, ctx: &Ctx, partial: f32) {
        let far = (256 >> ctx.options.view_distance) as f64;
        let cam = self.camera(partial);
        // the plains sky (Biome.getSkyColor at temperature 0.8) and the day fog colour
        let sky = [0.478_431_37_f32, 0.654_902, 1.0];
        let fog = [0.7529412f32 * 0.85 + sky[0] * 0.15, 0.84705883 * 0.85 + sky[1] * 0.15, 1.0];
        let fov = 70.0 + ctx.options.fov * 40.0;
        unsafe {
            gl::ClearColor(fog[0], fog[1], fog[2], 1.0);
            gl::Clear(gl::COLOR_BUFFER_BIT | gl::DEPTH_BUFFER_BIT);
            gl::Viewport(0, 0, ctx.display_width, ctx.display_height);
            gl::MatrixMode(gl::PROJECTION);
            gl::LoadIdentity();
            glu_perspective(fov, ctx.display_width as f32 / ctx.display_height.max(1) as f32, 0.05, far as f32 * 2.0);
            gl::MatrixMode(gl::MODELVIEW);
            gl::LoadIdentity();
            gl::Rotatef(self.pitch, 1.0, 0.0, 0.0);
            gl::Rotatef(self.yaw + 180.0, 0.0, 1.0, 0.0);
            gl::Enable(gl::FOG);
            gl::Fogi(gl::FOG_MODE, gl::LINEAR as i32);
            gl::Fogf(gl::FOG_START, (far * 0.25) as f32);
            gl::Fogf(gl::FOG_END, far as f32);
            gl::Fogfv(gl::FOG_COLOR, [fog[0], fog[1], fog[2], 1.0].as_ptr());
            // the sky plane 16 blocks above the camera (WorldRenderer.renderSky's first list)
            gl::Disable(gl::TEXTURE_2D);
            gl::DepthMask(gl::FALSE);
            gl::Color3f(sky[0], sky[1], sky[2]);
            gl::Begin(gl::QUADS);
            let r = 384.0f32;
            gl::Vertex3f(-r, 16.0, -r);
            gl::Vertex3f(r, 16.0, -r);
            gl::Vertex3f(r, 16.0, r);
            gl::Vertex3f(-r, 16.0, r);
            gl::End();
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::TEXTURE_2D);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Enable(gl::DEPTH_TEST);
            gl::Enable(gl::ALPHA_TEST);
            gl::AlphaFunc(gl::GREATER, 0.1);
        }
        self.renderer.render(cam, far);
        unsafe {
            gl::Disable(gl::FOG);
            gl::ClearColor(0.0, 0.0, 0.0, 1.0);
        }
    }

    /// The HUD (`GameGui.render`, the parts that exist without a player): crosshair, hotbar frame, F3 lines, and
    /// the preview's notes.
    pub fn render_hud(&self, ctx: &mut Ctx, width: i32, height: i32, partial: f32, show_crosshair: bool) {
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
        ctx.bind("textures/gui/widgets.png");
        gui::draw_texture(&mut ctx.tess, -90.0, width / 2 - 91, height - 22, 0, 0, 182, 22);
        gui::draw_texture(&mut ctx.tess, -90.0, width / 2 - 91 - 1, height - 22 - 1, 0, 22, 24, 22);
        if show_crosshair {
            ctx.bind("textures/gui/icons.png");
            unsafe { gl::BlendFunc(gl::ONE_MINUS_DST_COLOR, gl::ONE_MINUS_SRC_COLOR) };
            gui::draw_texture(&mut ctx.tess, -90.0, width / 2 - 7, height / 2 - 7, 0, 0, 16, 16);
            unsafe { gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA) };
        }
        unsafe { gl::Disable(gl::BLEND) };
        let cam = self.camera(partial);
        if self.debug {
            let feet = cam.1 - 1.62;
            let facing = ((self.yaw * 4.0 / 360.0) as f64 + 0.5).floor() as i32 & 3;
            let lines = [
                "Minecraft 1.6.4 (Rust port preview)".to_string(),
                format!("x: {:.5} ({}) // c: {} ({})", cam.0, cam.0.floor() as i32, cam.0.floor() as i32 >> 4, cam.0.floor() as i32 & 15),
                format!("y: {:.3} (feet pos, {:.3} eyes pos)", feet, cam.1),
                format!("z: {:.5} ({}) // c: {} ({})", cam.2, cam.2.floor() as i32, cam.2.floor() as i32 >> 4, cam.2.floor() as i32 & 15),
                format!("f: {} ({}) / {}", facing, ["SOUTH", "WEST", "NORTH", "EAST"][facing as usize], self.yaw.rem_euclid(360.0)),
            ];
            for (i, l) in lines.iter().enumerate() {
                gui::draw_string(ctx, l, 2, 2 + 10 * i as i32, 14737632);
            }
        } else if self.age < 200 {
            let mut lines = vec![
                format!("{} - free camera preview (no player yet)", self.name),
                "WASD move, Space up, Shift down, Ctrl faster, F3 position, Esc menu".to_string(),
            ];
            lines.extend(self.notes.iter().cloned());
            for (i, l) in lines.iter().enumerate() {
                gui::draw_string(ctx, l, 2, 2 + 10 * i as i32, 16777215);
            }
        }
    }
}

/// The screen shown while the world is generated or read (`ProgressScreen` layout: title, stage).
pub struct LoadingScreen {
    width: i32,
    height: i32,
    pub title: String,
    pub stage: String,
}

impl LoadingScreen {
    pub fn new(title: String) -> Self {
        Self { width: 0, height: 0, title, stage: String::new() }
    }
}

impl Screen for LoadingScreen {
    fn init(&mut self, _ctx: &mut Ctx, width: i32, height: i32) {
        self.width = width;
        self.height = height;
    }

    fn render(&mut self, ctx: &mut Ctx, _mouse_x: i32, _mouse_y: i32, _delta: f32) {
        draw_background_texture(ctx, self.width, self.height, 0);
        gui::draw_centered_string(ctx, &self.title.clone(), self.width / 2, self.height / 2 - 4 - 16, 16777215);
        gui::draw_centered_string(ctx, &self.stage.clone(), self.width / 2, self.height / 2 - 4 + 8, 16777215);
    }

    fn mouse_clicked(&mut self, _ctx: &mut Ctx, _x: i32, _y: i32, _b: i32) -> Action {
        Action::None
    }

    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, _key: i32) -> Action {
        Action::None
    }

    fn set_status(&mut self, status: &str) {
        self.stage = status.to_string();
    }
}

/// `GameMenuScreen`.
pub struct GameMenuScreen {
    base: Base,
}

impl GameMenuScreen {
    pub fn new() -> Self {
        Self { base: Base::default() }
    }
}

impl Screen for GameMenuScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        let o = -16;
        let (w2, h4) = (width / 2, height / 4);
        self.base.buttons.push(Button::new(1, w2 - 100, h4 + 120 + o, &t("menu.returnToMenu")));
        self.base.buttons.push(Button::new(4, w2 - 100, h4 + 24 + o, &t("menu.returnToGame")));
        self.base.buttons.push(Button::sized(0, w2 - 100, h4 + 96 + o, 98, 20, &t("menu.options")));
        self.base.buttons.push(Button::sized(7, w2 + 2, h4 + 96 + o, 98, 20, &t("menu.shareToLan")));
        self.base.buttons.push(Button::sized(5, w2 - 100, h4 + 48 + o, 98, 20, &t("gui.achievements")));
        self.base.buttons.push(Button::sized(6, w2 + 2, h4 + 48 + o, 98, 20, &t("gui.stats")));
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        render_background(ctx, self.base.width, self.base.height);
        gui::draw_centered_string(ctx, "Game menu", self.base.width / 2, 40, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            match id {
                0 => return Action::Open(Box::new(OptionsScreen::new())),
                1 => {
                    self.base.button(1).active = false;
                    return Action::QuitWorld;
                }
                4 => return Action::ResumeGame,
                5 => return Action::Open(Box::new(MessageScreen::not_ported(ctx, "gui.achievements", "Achievements"))),
                6 => return Action::Open(Box::new(MessageScreen::not_ported(ctx, "gui.stats", "Statistics"))),
                7 => return Action::Open(Box::new(MessageScreen::not_ported(ctx, "lanServer.title", "Open to LAN"))),
                _ => {}
            }
        }
        Action::None
    }

    /// Escape: `openScreen(null)` and lock the mouse (back to the game).
    fn key_pressed(&mut self, _ctx: &mut Ctx, _chr: char, key: i32) -> Action {
        if key == crate::keys::ESCAPE {
            Action::ResumeGame
        } else {
            Action::None
        }
    }
}
