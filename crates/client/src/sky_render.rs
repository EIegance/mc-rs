#![allow(clippy::precedence, clippy::all)]
//! `WorldRenderer.renderSky` and `renderClouds` / `renderFancyClouds` (D155 part 2b): the sky plane at y 16 and the
//! dark plane at y -16 (display lists built as the constructor does), the sunrise fan, the sun, the moon's phase,
//! the stars from `Random(10842)`, the void box below the horizon, and the clouds at the dimension's cloud height.
#![allow(clippy::precedence, clippy::identity_op, clippy::if_same_then_else, clippy::manual_range_patterns, clippy::needless_range_loop, clippy::manual_clamp, dead_code)]

use crate::item_render::lighting;
use crate::sky::SkyEnv;
use crate::Ctx;
use mc_core::math_helper;
use render_gl::{gl, Tesselator};

pub struct SkyRenderer {
    stars: u32,
    light_sky: u32,
    dark_sky: u32,
}

impl SkyRenderer {
    /// The three lists of the `WorldRenderer` constructor.
    pub fn new() -> Self {
        let mut t = Tesselator::new();
        let stars = unsafe { gl::GenLists(3) };
        unsafe {
            gl::PushMatrix();
            gl::NewList(stars, gl::COMPILE);
        }
        render_stars(&mut t);
        unsafe {
            gl::EndList();
            gl::PopMatrix();
        }
        let light_sky = stars + 1;
        unsafe { gl::NewList(light_sky, gl::COMPILE) };
        let var6 = 64;
        let var7 = 256 / var6 + 2;
        let mut var5 = 16.0f32;
        let mut var8 = -var6 * var7;
        while var8 <= var6 * var7 {
            let mut var9 = -var6 * var7;
            while var9 <= var6 * var7 {
                t.begin();
                t.vertex((var8 + 0) as f64, var5 as f64, (var9 + 0) as f64);
                t.vertex((var8 + var6) as f64, var5 as f64, (var9 + 0) as f64);
                t.vertex((var8 + var6) as f64, var5 as f64, (var9 + var6) as f64);
                t.vertex((var8 + 0) as f64, var5 as f64, (var9 + var6) as f64);
                t.end();
                var9 += var6;
            }
            var8 += var6;
        }
        unsafe { gl::EndList() };
        let dark_sky = stars + 2;
        unsafe { gl::NewList(dark_sky, gl::COMPILE) };
        var5 = -16.0;
        t.begin();
        let mut var11 = -var6 * var7;
        while var11 <= var6 * var7 {
            let mut var12 = -var6 * var7;
            while var12 <= var6 * var7 {
                t.vertex((var11 + var6) as f64, var5 as f64, (var12 + 0) as f64);
                t.vertex((var11 + 0) as f64, var5 as f64, (var12 + 0) as f64);
                t.vertex((var11 + 0) as f64, var5 as f64, (var12 + var6) as f64);
                t.vertex((var11 + var6) as f64, var5 as f64, (var12 + var6) as f64);
                var12 += var6;
            }
            var11 += var6;
        }
        t.end();
        unsafe { gl::EndList() };
        Self { stars, light_sky, dark_sky }
    }

    /// `renderSky` of dimension 1: the cube of `end_sky.png` around the camera, tinted `0x282828`.
    fn render_end_sky(&self, ctx: &mut Ctx) {
        unsafe {
            gl::Disable(gl::FOG);
            gl::Disable(gl::ALPHA_TEST);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        lighting::turn_off();
        unsafe { gl::DepthMask(gl::FALSE) };
        ctx.bind("textures/environment/end_sky.png");
        for face in 0..6 {
            unsafe {
                gl::PushMatrix();
                match face {
                    1 => gl::Rotatef(90.0, 1.0, 0.0, 0.0),
                    2 => gl::Rotatef(-90.0, 1.0, 0.0, 0.0),
                    3 => gl::Rotatef(180.0, 1.0, 0.0, 0.0),
                    4 => gl::Rotatef(90.0, 0.0, 0.0, 1.0),
                    5 => gl::Rotatef(-90.0, 0.0, 0.0, 1.0),
                    _ => {}
                }
                gl::Begin(gl::QUADS);
                gl::Color4ub(0x28, 0x28, 0x28, 255);
                gl::TexCoord2d(0.0, 0.0);
                gl::Vertex3d(-100.0, -100.0, -100.0);
                gl::TexCoord2d(0.0, 16.0);
                gl::Vertex3d(-100.0, -100.0, 100.0);
                gl::TexCoord2d(16.0, 16.0);
                gl::Vertex3d(100.0, -100.0, 100.0);
                gl::TexCoord2d(16.0, 0.0);
                gl::Vertex3d(100.0, -100.0, -100.0);
                gl::End();
                gl::PopMatrix();
            }
        }
        unsafe {
            gl::DepthMask(gl::TRUE);
            gl::Enable(gl::TEXTURE_2D);
            gl::Enable(gl::ALPHA_TEST);
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    /// `renderSky(tickDelta)` for a natural dimension and the End's sky box (six dim quads of `end_sky.png`);
    /// `eye_y` is the player's position y (`getPosition(tickDelta).y`), `rain` the rain gradient.
    pub fn render_sky(&self, ctx: &mut Ctx, env: &SkyEnv, eye_y: f64, partial: f32) {
        let _tag = render_gl::emu_tag::Scope::new(render_gl::emu_tag::Tag::Sky);
        if env.dimension == 1 {
            self.render_end_sky(ctx);
            return;
        }
        // (the Nether's dimension is not natural: no sky, no sun, no stars)
        if env.dimension != 0 {
            return;
        }
        let mut t = crate::buf_pool::tesselator();
        // (VK-D, not vanilla: the Details toggles; each one skips its part of the sky, the GL state round it stays vanilla's)
        let (show_sky, show_stars, show_sun_moon) = (crate::gfx_options::sky(), crate::gfx_options::stars(), crate::gfx_options::sun_moon());
        let [var3, var4, var5] = env.sky_color(partial);
        unsafe {
            gl::Disable(gl::TEXTURE_2D);
            gl::Color3f(var3, var4, var5);
            gl::DepthMask(gl::FALSE);
            gl::Enable(gl::FOG);
            gl::Color3f(var3, var4, var5);
            if show_sky {
                gl::CallList(self.light_sky);
            }
            gl::Disable(gl::FOG);
            gl::Disable(gl::ALPHA_TEST);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        lighting::turn_off();
        if let Some(var24) = if show_sky { env.sunrise_color(partial) } else { None } {
            unsafe {
                gl::Disable(gl::TEXTURE_2D);
                gl::ShadeModel(gl::SMOOTH);
                gl::PushMatrix();
                gl::Rotatef(90.0, 1.0, 0.0, 0.0);
                gl::Rotatef(if math_helper::sin(env.sun_angle(partial)) < 0.0 { 180.0 } else { 0.0 }, 0.0, 0.0, 1.0);
                gl::Rotatef(90.0, 0.0, 0.0, 1.0);
            }
            t.begin_mode(gl::TRIANGLE_FAN);
            t.color_f(var24[0], var24[1], var24[2], var24[3]);
            t.vertex(0.0, 100.0, 0.0);
            let var31 = 16;
            t.color_f(var24[0], var24[1], var24[2], 0.0);
            for var34 in 0..=var31 {
                let var38 = var34 as f32 * std::f32::consts::PI * 2.0 / var31 as f32;
                let var14 = math_helper::sin(var38);
                let var15 = math_helper::cos(var38);
                t.vertex((var14 * 120.0) as f64, (var15 * 120.0) as f64, (-var15 * 40.0 * var24[3]) as f64);
            }
            t.end();
            unsafe {
                gl::PopMatrix();
                gl::ShadeModel(gl::FLAT);
            }
        }
        unsafe {
            gl::Enable(gl::TEXTURE_2D);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE);
            gl::PushMatrix();
        }
        let var26 = 1.0 - env.rain;
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, var26);
            gl::Translatef(0.0, 0.0, 0.0);
            gl::Rotatef(-90.0, 0.0, 1.0, 0.0);
            gl::Rotatef(env.time_of_day(partial) * 360.0, 1.0, 0.0, 0.0);
        }
        let mut var35 = 30.0f32;
        if show_sun_moon {
            ctx.bind("textures/environment/sun.png");
            t.begin();
            t.vertex_uv(-var35 as f64, 100.0, -var35 as f64, 0.0, 0.0);
            t.vertex_uv(var35 as f64, 100.0, -var35 as f64, 1.0, 0.0);
            t.vertex_uv(var35 as f64, 100.0, var35 as f64, 1.0, 1.0);
            t.vertex_uv(-var35 as f64, 100.0, var35 as f64, 0.0, 1.0);
            t.end();
            var35 = 20.0;
            ctx.bind("textures/environment/moon_phases.png");
            let var39 = env.moon_phase();
            let var41 = var39 % 4;
            let var42 = var39 / 4 % 2;
            let var16 = (var41 + 0) as f32 / 4.0;
            let var17 = (var42 + 0) as f32 / 2.0;
            let var18 = (var41 + 1) as f32 / 4.0;
            let var19 = (var42 + 1) as f32 / 2.0;
            t.begin();
            t.vertex_uv(-var35 as f64, -100.0, var35 as f64, var18 as f64, var19 as f64);
            t.vertex_uv(var35 as f64, -100.0, var35 as f64, var16 as f64, var19 as f64);
            t.vertex_uv(var35 as f64, -100.0, -var35 as f64, var16 as f64, var17 as f64);
            t.vertex_uv(-var35 as f64, -100.0, -var35 as f64, var18 as f64, var17 as f64);
            t.end();
        }
        unsafe { gl::Disable(gl::TEXTURE_2D) };
        let var20 = env.star_brightness(partial) * var26;
        if var20 > 0.0 && show_stars {
            unsafe {
                gl::Color4f(var20, var20, var20, var20);
                gl::CallList(self.stars);
            }
        }
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::BLEND);
            gl::Enable(gl::ALPHA_TEST);
            gl::Enable(gl::FOG);
            gl::PopMatrix();
            gl::Disable(gl::TEXTURE_2D);
            gl::Color3f(0.0, 0.0, 0.0);
        }
        let var27 = eye_y - env.horizon_height();
        if var27 < 0.0 && show_sky {
            unsafe {
                gl::PushMatrix();
                gl::Translatef(0.0, 12.0, 0.0);
                gl::CallList(self.dark_sky);
                gl::PopMatrix();
            }
            let var29 = 1.0f32;
            let var32 = -((var27 + 65.0) as f32);
            let var35 = -var29;
            let var40 = var32;
            t.begin();
            t.color_rgb_alpha(0, 255);
            t.vertex(-var29 as f64, var40 as f64, var29 as f64);
            t.vertex(var29 as f64, var40 as f64, var29 as f64);
            t.vertex(var29 as f64, var35 as f64, var29 as f64);
            t.vertex(-var29 as f64, var35 as f64, var29 as f64);
            t.vertex(-var29 as f64, var35 as f64, -var29 as f64);
            t.vertex(var29 as f64, var35 as f64, -var29 as f64);
            t.vertex(var29 as f64, var40 as f64, -var29 as f64);
            t.vertex(-var29 as f64, var40 as f64, -var29 as f64);
            t.vertex(var29 as f64, var35 as f64, -var29 as f64);
            t.vertex(var29 as f64, var35 as f64, var29 as f64);
            t.vertex(var29 as f64, var40 as f64, var29 as f64);
            t.vertex(var29 as f64, var40 as f64, -var29 as f64);
            t.vertex(-var29 as f64, var40 as f64, -var29 as f64);
            t.vertex(-var29 as f64, var40 as f64, var29 as f64);
            t.vertex(-var29 as f64, var35 as f64, var29 as f64);
            t.vertex(-var29 as f64, var35 as f64, -var29 as f64);
            t.vertex(-var29 as f64, var35 as f64, -var29 as f64);
            t.vertex(-var29 as f64, var35 as f64, var29 as f64);
            t.vertex(var29 as f64, var35 as f64, var29 as f64);
            t.vertex(var29 as f64, var35 as f64, -var29 as f64);
            t.end();
        }
        unsafe {
            // dimension.hasGround(): true for the overworld
            gl::Color3f(var3 * 0.2 + 0.04, var4 * 0.2 + 0.04, var5 * 0.6 + 0.1);
            if show_sky {
                gl::PushMatrix();
                gl::Translatef(0.0, -((var27 - 16.0) as f32), 0.0);
                gl::CallList(self.dark_sky);
                gl::PopMatrix();
            }
            gl::Enable(gl::TEXTURE_2D);
            gl::DepthMask(gl::TRUE);
        }
    }

    /// `renderClouds(tickDelta)`: `cam` is the camera's interpolated position (`lastX + (x - lastX) * tickDelta`
    /// for x / z, `prevY + (y - prevY) * tickDelta` for y), `ticks` the world renderer's tick counter.
    pub fn render_clouds(&self, ctx: &mut Ctx, env: &SkyEnv, cam: (f64, f64, f64), ticks: i32, partial: f32, fancy: bool, phase: CloudPhase) {
        // (`MC_GFX_DIFF=vk_cached_clouds` draws the clouds at other times too)
        let ticks = ticks.wrapping_add(DIFF_TICKS.load(std::sync::atomic::Ordering::Relaxed));
        let _tag = render_gl::emu_tag::Scope::new(render_gl::emu_tag::Tag::Sky);
        if env.dimension != 0 {
            return;
        }
        if fancy {
            self.render_fancy_clouds(ctx, env, cam, ticks, partial, phase);
            return;
        }
        let mut t = crate::buf_pool::tesselator();
        unsafe { gl::Disable(gl::CULL_FACE) };
        let var2 = cam.1 as f32;
        let var3 = 32;
        let var4 = 256 / var3;
        ctx.bind("textures/environment/clouds.png");
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        let [var7, var8, var9] = env.cloud_color(partial);
        let var24 = 4.8828125E-4f32;
        let var25 = (ticks as f32 + partial) as f64;
        let mut var13 = cam.0 + var25 * 0.03f32 as f64;
        let mut var15 = cam.2;
        let var17 = (var13 / 2048.0).floor() as i32;
        let var18 = (var15 / 2048.0).floor() as i32;
        var13 -= (var17 * 2048) as f64;
        var15 -= (var18 * 2048) as f64;
        let var19 = 128.0f32 - var2 + 0.33;
        let var20 = (var13 * var24 as f64) as f32;
        let var21 = (var15 * var24 as f64) as f32;
        // (SOD-22b: the depth-only half of the two draws the late sky puts the sky between; the colour half is the plane drawn once more)
        if phase == CloudPhase::Depth {
            unsafe { gl::ColorMask(gl::FALSE, gl::FALSE, gl::FALSE, gl::FALSE) };
        }
        t.begin();
        t.color_f(var7, var8, var9, 0.8);
        let mut var22 = -var3 * var4;
        while var22 < var3 * var4 {
            let mut var23 = -var3 * var4;
            while var23 < var3 * var4 {
                t.vertex_uv((var22 + 0) as f64, var19 as f64, (var23 + var3) as f64, ((var22 + 0) as f32 * var24 + var20) as f64, ((var23 + var3) as f32 * var24 + var21) as f64);
                t.vertex_uv((var22 + var3) as f64, var19 as f64, (var23 + var3) as f64, ((var22 + var3) as f32 * var24 + var20) as f64, ((var23 + var3) as f32 * var24 + var21) as f64);
                t.vertex_uv((var22 + var3) as f64, var19 as f64, (var23 + 0) as f64, ((var22 + var3) as f32 * var24 + var20) as f64, ((var23 + 0) as f32 * var24 + var21) as f64);
                t.vertex_uv((var22 + 0) as f64, var19 as f64, (var23 + 0) as f64, ((var22 + 0) as f32 * var24 + var20) as f64, ((var23 + 0) as f32 * var24 + var21) as f64);
                var23 += var3;
            }
            var22 += var3;
        }
        t.end();
        if phase == CloudPhase::Depth {
            unsafe { gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE) };
        }
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::BLEND);
            gl::Enable(gl::CULL_FACE);
        }
    }

    /// `renderFancyClouds(tickDelta)`; `phase`: both passes (the original), or one of them (SOD-22b).
    fn render_fancy_clouds(&self, ctx: &mut Ctx, env: &SkyEnv, cam: (f64, f64, f64), ticks: i32, partial: f32, phase: CloudPhase) {
        let passes = phase.passes();
        let mut t = crate::buf_pool::tesselator();
        unsafe { gl::Disable(gl::CULL_FACE) };
        let var2 = cam.1 as f32;
        let var4 = 12.0f32;
        let var6 = (ticks as f32 + partial) as f64;
        let var8 = (cam.0 + var6 * 0.03f32 as f64) / var4 as f64;
        let var10 = cam.2 / var4 as f64 + 0.33f32 as f64;
        let var12 = 128.0f32 - var2 + 0.33;
        let var13 = (var8 / 2048.0).floor() as i32;
        let var14 = (var10 / 2048.0).floor() as i32;
        let var35 = var8 - (var13 * 2048) as f64;
        let var36 = var10 - (var14 * 2048) as f64;
        ctx.bind("textures/environment/clouds.png");
        unsafe {
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        let [var16, var17, var18] = env.cloud_color(partial);
        let var41 = 0.00390625f32;
        let var37 = var35.floor() as i32 as f32 * var41;
        let var39 = var36.floor() as i32 as f32 * var41;
        let var22 = (var35 - var35.floor()) as f32;
        let var23 = (var36 - var36.floor()) as f32;
        let var25 = 4;
        unsafe { gl::Scalef(var4, 1.0, var4) };
        let fv = FancyVars { var12, var16, var17, var18, var22, var23, var37, var39 };
        // one cell of the 8 x 8 grid: its faces, as one tesselator batch (`var28`, `var29`: the cell)
        let cell = |t: &mut render_gl::Tesselator, var28: i32, var29: i32| fancy_cell(t, &fv, var28, var29);
        if native_clouds() && crate::vk_backend::cached_clouds() {
            // SOD-20 (`vk_cached_clouds`, Vulkan only): the 64 cells are a mesh kept on the graphics card, whose vertex shader adds the scroll (`var22`,
            // `var23`, the height `var12` and the texture offset `var37`, `var39`) with the operations above, in their order; the colour is the
            // tesselator's bytes of the four face groups. Each pass is one draw of that mesh, as each pass drew the batch of the next branch.
            for var27 in passes.clone() {
                unsafe {
                    if var27 == 0 {
                        gl::ColorMask(gl::FALSE, gl::FALSE, gl::FALSE, gl::FALSE);
                    } else {
                        gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE);
                    }
                }
                crate::vk_backend::cloud_pass(var12, [var22, var23], [var37, var39], [var16, var17, var18]);
            }
        } else if native_clouds() {
            // N5 (`sky_path=native`, Vulkan only): both passes draw the same vertices, and every cell's batch has the same state and flags
            // (a colour, a normal and texture coordinates before every vertex), so the 64 cells are built once as one batch and each pass
            // draws it: the triangles, their order and their state are the 64 draws' (one draw of them is what the emulator's merging makes)
            t.begin();
            for var28 in (-var25 + 1)..=var25 {
                for var29 in (-var25 + 1)..=var25 {
                    cell(&mut t, var28, var29);
                }
            }
            let batch = t.take();
            for var27 in passes.clone() {
                unsafe {
                    if var27 == 0 {
                        gl::ColorMask(gl::FALSE, gl::FALSE, gl::FALSE, gl::FALSE);
                    } else {
                        gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE);
                    }
                }
                batch.draw();
            }
            // (the allocation goes back to the tesselator)
            drop(t.set_buffer(batch.data));
        } else {
            for var27 in passes.clone() {
                unsafe {
                    if var27 == 0 {
                        gl::ColorMask(gl::FALSE, gl::FALSE, gl::FALSE, gl::FALSE);
                    } else {
                        gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE);
                    }
                }
                for var28 in (-var25 + 1)..=var25 {
                    for var29 in (-var25 + 1)..=var25 {
                        t.begin();
                        cell(&mut t, var28, var29);
                        t.end();
                    }
                }
            }
        }
        if phase == CloudPhase::Depth {
            // (the loop ends with its colour mask off)
            unsafe { gl::ColorMask(gl::TRUE, gl::TRUE, gl::TRUE, gl::TRUE) };
        }
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::BLEND);
            gl::Enable(gl::CULL_FACE);
        }
    }
}

/// Which of the clouds' draws a call makes. `Both` is the original's; the other two are the halves SOD-22b (`vk_sky_after_opaque` with the clouds
/// drawn before the terrain) puts the sky between: the clouds' depth (fancy: pass 0; fast: the plane with the colour mask off), then the colour
/// (fancy: pass 1; fast: the plane again, which finds its own depth under `GL_LEQUAL`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CloudPhase {
    Both,
    Depth,
    Colour,
}

impl CloudPhase {
    /// The fancy clouds' passes (`var27`) of this phase.
    pub fn passes(self) -> std::ops::Range<i32> {
        match self {
            CloudPhase::Both => 0..2,
            CloudPhase::Depth => 0..1,
            CloudPhase::Colour => 1..2,
        }
    }
}

/// What `renderFancyClouds` computed before its cells: the height of the clouds (`var12`), their colour, the scroll inside the cell and the texture offset.
#[derive(Clone, Copy)]
pub struct FancyVars {
    pub var12: f32,
    pub var16: f32,
    pub var17: f32,
    pub var18: f32,
    pub var22: f32,
    pub var23: f32,
    pub var37: f32,
    pub var39: f32,
}

/// One cell of `renderFancyClouds`' 8 x 8 grid (`var28`, `var29`): its faces in the tesselator.
pub fn fancy_cell(t: &mut render_gl::Tesselator, fv: &FancyVars, var28: i32, var29: i32) {
    let FancyVars { var12, var16, var17, var18, var22, var23, var37, var39 } = *fv;
    let var5 = 4.0f32;
    let var24 = 8;
    let var26 = 9.765625E-4f32;
    let var41 = 0.00390625f32;
    let var30 = (var28 * var24) as f32;
    let var31 = (var29 * var24) as f32;
    let var32 = var30 - var22;
    let var33 = var31 - var23;
    let u = |a: f32| ((var30 + a) * var41 + var37) as f64;
    let v = |a: f32| ((var31 + a) * var41 + var39) as f64;
    let p = var24 as f32;
    if var12 > -var5 - 1.0 {
        t.color_f(var16 * 0.7, var17 * 0.7, var18 * 0.7, 0.8);
        t.normal(0.0, -1.0, 0.0);
        t.vertex_uv((var32 + 0.0) as f64, (var12 + 0.0) as f64, (var33 + p) as f64, u(0.0), v(p));
        t.vertex_uv((var32 + p) as f64, (var12 + 0.0) as f64, (var33 + p) as f64, u(p), v(p));
        t.vertex_uv((var32 + p) as f64, (var12 + 0.0) as f64, (var33 + 0.0) as f64, u(p), v(0.0));
        t.vertex_uv((var32 + 0.0) as f64, (var12 + 0.0) as f64, (var33 + 0.0) as f64, u(0.0), v(0.0));
    }
    if var12 <= var5 + 1.0 {
        t.color_f(var16, var17, var18, 0.8);
        t.normal(0.0, 1.0, 0.0);
        t.vertex_uv((var32 + 0.0) as f64, (var12 + var5 - var26) as f64, (var33 + p) as f64, u(0.0), v(p));
        t.vertex_uv((var32 + p) as f64, (var12 + var5 - var26) as f64, (var33 + p) as f64, u(p), v(p));
        t.vertex_uv((var32 + p) as f64, (var12 + var5 - var26) as f64, (var33 + 0.0) as f64, u(p), v(0.0));
        t.vertex_uv((var32 + 0.0) as f64, (var12 + var5 - var26) as f64, (var33 + 0.0) as f64, u(0.0), v(0.0));
    }
    t.color_f(var16 * 0.9, var17 * 0.9, var18 * 0.9, 0.8);
    if var28 > -1 {
        t.normal(-1.0, 0.0, 0.0);
        for var34 in 0..var24 {
            let a = var34 as f32;
            t.vertex_uv((var32 + a + 0.0) as f64, (var12 + 0.0) as f64, (var33 + p) as f64, u(a + 0.5), v(p));
            t.vertex_uv((var32 + a + 0.0) as f64, (var12 + var5) as f64, (var33 + p) as f64, u(a + 0.5), v(p));
            t.vertex_uv((var32 + a + 0.0) as f64, (var12 + var5) as f64, (var33 + 0.0) as f64, u(a + 0.5), v(0.0));
            t.vertex_uv((var32 + a + 0.0) as f64, (var12 + 0.0) as f64, (var33 + 0.0) as f64, u(a + 0.5), v(0.0));
        }
    }
    if var28 <= 1 {
        t.normal(1.0, 0.0, 0.0);
        for var42 in 0..var24 {
            let a = var42 as f32;
            t.vertex_uv((var32 + a + 1.0 - var26) as f64, (var12 + 0.0) as f64, (var33 + p) as f64, u(a + 0.5), v(p));
            t.vertex_uv((var32 + a + 1.0 - var26) as f64, (var12 + var5) as f64, (var33 + p) as f64, u(a + 0.5), v(p));
            t.vertex_uv((var32 + a + 1.0 - var26) as f64, (var12 + var5) as f64, (var33 + 0.0) as f64, u(a + 0.5), v(0.0));
            t.vertex_uv((var32 + a + 1.0 - var26) as f64, (var12 + 0.0) as f64, (var33 + 0.0) as f64, u(a + 0.5), v(0.0));
        }
    }
    t.color_f(var16 * 0.8, var17 * 0.8, var18 * 0.8, 0.8);
    if var29 > -1 {
        t.normal(0.0, 0.0, -1.0);
        for var43 in 0..var24 {
            let a = var43 as f32;
            t.vertex_uv((var32 + 0.0) as f64, (var12 + var5) as f64, (var33 + a + 0.0) as f64, u(0.0), v(a + 0.5));
            t.vertex_uv((var32 + p) as f64, (var12 + var5) as f64, (var33 + a + 0.0) as f64, u(p), v(a + 0.5));
            t.vertex_uv((var32 + p) as f64, (var12 + 0.0) as f64, (var33 + a + 0.0) as f64, u(p), v(a + 0.5));
            t.vertex_uv((var32 + 0.0) as f64, (var12 + 0.0) as f64, (var33 + a + 0.0) as f64, u(0.0), v(a + 0.5));
        }
    }
    if var29 <= 1 {
        t.normal(0.0, 0.0, 1.0);
        for var44 in 0..var24 {
            let a = var44 as f32;
            t.vertex_uv((var32 + 0.0) as f64, (var12 + var5) as f64, (var33 + a + 1.0 - var26) as f64, u(0.0), v(a + 0.5));
            t.vertex_uv((var32 + p) as f64, (var12 + var5) as f64, (var33 + a + 1.0 - var26) as f64, u(p), v(a + 0.5));
            t.vertex_uv((var32 + p) as f64, (var12 + 0.0) as f64, (var33 + a + 1.0 - var26) as f64, u(p), v(a + 0.5));
            t.vertex_uv((var32 + 0.0) as f64, (var12 + 0.0) as f64, (var33 + a + 1.0 - var26) as f64, u(0.0), v(a + 0.5));
        }
    }
}

impl Drop for SkyRenderer {
    fn drop(&mut self) {
        unsafe { gl::DeleteLists(self.stars, 3) };
    }
}

/// N5: the fancy clouds of both passes are one batch built once (`sky_path=native` with the Vulkan renderer; set by `vk_backend`). Off: the
/// 64 batches per pass of vanilla, the GL calls of the original.
static NATIVE_CLOUDS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn native_clouds() -> bool {
    NATIVE_CLOUDS.load(std::sync::atomic::Ordering::Relaxed)
}

/// `MC_GFX_DIFF=vk_cached_clouds`: ticks added to the world renderer's counter for the clouds (the scroll follows the time).
static DIFF_TICKS: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Sets the ticks the diff harness adds to the clouds' clock.
pub fn set_diff_ticks(ticks: i32) {
    DIFF_TICKS.store(ticks, std::sync::atomic::Ordering::Relaxed);
}

/// Turns the native clouds on (the Vulkan renderer with `sky_path=native`).
#[cfg_attr(not(feature = "vulkan"), allow(dead_code))]
pub fn set_native_clouds(on: bool) {
    NATIVE_CLOUDS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// `WorldRenderer.renderStars()`: 1500 draws of `Random(10842)`, the ones inside the unit sphere as quads at 100.
fn render_stars(t: &mut Tesselator) {
    let r = mc_jvm::JavaRandom::new(10842);
    t.begin();
    for _ in 0..1500 {
        let mut var4 = (r.next_float() * 2.0 - 1.0) as f64;
        let mut var6 = (r.next_float() * 2.0 - 1.0) as f64;
        let mut var8 = (r.next_float() * 2.0 - 1.0) as f64;
        let var10 = (0.15 + r.next_float() * 0.1) as f64;
        let mut var12 = var4 * var4 + var6 * var6 + var8 * var8;
        if var12 < 1.0 && var12 > 0.01 {
            var12 = 1.0 / var12.sqrt();
            var4 *= var12;
            var6 *= var12;
            var8 *= var12;
            let var14 = var4 * 100.0;
            let var16 = var6 * 100.0;
            let var18 = var8 * 100.0;
            let var20 = mc_jvm::strict_trig::atan2(var4, var8);
            let var22 = mc_jvm::strict_trig::sin(var20);
            let var24 = mc_jvm::strict_trig::cos(var20);
            let var26 = mc_jvm::strict_trig::atan2((var4 * var4 + var8 * var8).sqrt(), var6);
            let var28 = mc_jvm::strict_trig::sin(var26);
            let var30 = mc_jvm::strict_trig::cos(var26);
            let var32 = r.next_double() * std::f64::consts::PI * 2.0;
            let var34 = mc_jvm::strict_trig::sin(var32);
            let var36 = mc_jvm::strict_trig::cos(var32);
            for var38 in 0..4 {
                let var39 = 0.0;
                let var41 = ((var38 & 2) - 1) as f64 * var10;
                let var43 = ((var38 + 1 & 2) - 1) as f64 * var10;
                let var45 = var39;
                let var47 = var41 * var36 - var43 * var34;
                let var49 = var43 * var36 + var41 * var34;
                let var51 = var49;
                let var53 = var47 * var28 + var45 * var30;
                let var55 = var45 * var28 - var47 * var30;
                let var57 = var55 * var22 - var51 * var24;
                let var59 = var53;
                let var61 = var51 * var22 + var55 * var24;
                t.vertex(var14 + var57, var16 + var59, var18 + var61);
            }
        }
    }
    t.end();
}

#[cfg(all(test, feature = "vulkan"))]
mod tests {
    use super::*;
    use render_vk::emu::cloud::{reference, CloudParams, Mesh};

    /// The tesselator batch of `renderFancyClouds`' 64 cells, as the original makes it.
    fn original_batch(fv: &FancyVars) -> Vec<u8> {
        let mut t = render_gl::Tesselator::new();
        t.begin();
        for var28 in -3..=4 {
            for var29 in -3..=4 {
                fancy_cell(&mut t, fv, var28, var29);
            }
        }
        let b = t.take();
        assert_eq!(b.vertex_count as usize * 8, b.data.len());
        b.data.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// A small deterministic generator (xorshift).
    fn rng(mut s: u64) -> impl FnMut() -> f64 {
        move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    /// The cached mesh with the scroll of the vertex stage (`render_vk::emu::cloud::reference`, which the shader repeats) is the batch of the
    /// original byte for byte: every vertex, normal and colour, for random heights (all four face sets), scrolls, texture offsets and colours.
    #[test]
    fn the_cached_cloud_mesh_with_its_scroll_is_the_original_batch() {
        let mut r = rng(0x9E37_79B9_7F4A_7C15);
        let mut meshes: [Option<Mesh>; 4] = Default::default();
        for i in 0..600 {
            // the height `128 - cameraY + 0.33`: the camera far below, in, above and far above the clouds; the edges of the two switches
            let var12 = match i % 7 {
                0 => 5.0,
                1 => -5.0,
                2 => 5.000001,
                3 => -5.000001,
                _ => ((r() * 40.0 - 20.0) as f32) + 0.33,
            };
            // the scroll `var22` in [0, 1) (also its extremes), the texture offset `var37` a multiple of 1 / 256 below 8
            let var22 = [0.0, 0.999_999_94, (r() as f32).min(0.999_999_94)][i % 3];
            let var23 = [(r() as f32).min(0.999_999_94), 0.0, 0.5][i % 3];
            let var37 = (r() * 2048.0).floor() as f32 * 0.00390625;
            let var39 = (r() * 2048.0).floor() as f32 * 0.00390625;
            let rgb = if i % 11 == 0 { [1.0, 1.0, 1.0] } else { [r() as f32, r() as f32, r() as f32] };
            let fv = FancyVars { var12, var16: rgb[0], var17: rgb[1], var18: rgb[2], var22, var23, var37, var39 };
            let p = CloudParams::new(var12, [var22, var23], [var37, var39], rgb);
            let mesh = meshes[p.variant()].get_or_insert_with(|| Mesh::build(p.bottom, p.top));
            let want = original_batch(&fv);
            let got = reference(mesh, &p);
            assert_eq!(got.len(), want.len(), "{i}: the vertex count ({var12})");
            if let Some(at) = got.iter().zip(&want).position(|(a, b)| a != b) {
                panic!("{i}: vertex {} byte {} differs ({var12}, {var22}, {var23}, {var37}, {var39}, {rgb:?})", at / 32, at % 32);
            }
        }
    }
}
