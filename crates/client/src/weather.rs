#![allow(clippy::precedence, clippy::all)]
//! `GameRenderer.renderSnowAndRain(tickDelta)` (D155 step 5): the rain and snow streaks, a column of 21 x 21 (fancy) or
//! 11 x 11 (fast) quads facing the camera, scrolled by the renderer's tick counter and a per-column random.

use crate::Ctx;
use mc_core::block::{self, Material};
use mc_core::chunk::Chunk;
use mc_core::math_helper;
use render_gl::{gl, LightMapTexture};

/// `World.getLight(type, x, y, z)` on a chunk lookup (an unloaded chunk gives the type's default, 15 for sky).
fn get_light<'c>(chunk: &dyn Fn(i32, i32) -> Option<&'c Chunk>, has_sky: bool, sky: bool, x: i32, y: i32, z: i32) -> i32 {
    let default = if sky { 15 } else { 0 };
    let Some(c) = chunk(x >> 4, z >> 4) else { return default };
    // (WG-D6: the world's rows; vanilla 0..=255)
    let b = c.bounds();
    let y = y.clamp(b.min_y, b.max_y - 1);
    if let Some((s, b)) = crate::client_light::read().and_then(|o| o.cell(x, y, z)) {
        return if sky { if has_sky { s } else { 0 } } else { b };
    }
    match c.section_at(y) {
        None => {
            if c.has_sky_access_at(x & 15, y, z & 15) {
                if sky { 15 } else { 0 }
            } else {
                0
            }
        }
        Some(s) => {
            if sky {
                if has_sky { s.get_sky_light(x & 15, y & 15, z & 15) } else { 0 }
            } else {
                s.get_block_light(x & 15, y & 15, z & 15)
            }
        }
    }
}

/// `World.getBrightness(type, x, y, z)`.
fn get_brightness<'c>(chunk: &dyn Fn(i32, i32) -> Option<&'c Chunk>, has_sky: bool, sky: bool, x: i32, y: i32, z: i32) -> i32 {
    let default = if sky { 15 } else { 0 };
    if sky && !has_sky {
        return 0;
    }
    let Some(c) = chunk(x >> 4, z >> 4) else { return default };
    let b = c.bounds();
    let y = y.max(b.min_y);
    if y >= b.max_y {
        return default;
    }
    if block::uses_neighbor_light(c.get_block(x & 15, y, z & 15)) {
        let mut v = get_light(chunk, has_sky, sky, x, y + 1, z);
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let n = get_light(chunk, has_sky, sky, x + dx, y, z + dz);
            if n > v {
                v = n;
            }
        }
        v
    } else {
        get_light(chunk, has_sky, sky, x, y, z)
    }
}

/// `World.getLightColor(x, y, z, 0)`.
fn light_color<'c>(chunk: &dyn Fn(i32, i32) -> Option<&'c Chunk>, has_sky: bool, x: i32, y: i32, z: i32) -> i32 {
    let sky = get_brightness(chunk, has_sky, true, x, y, z);
    let block = get_brightness(chunk, has_sky, false, x, y, z);
    sky << 20 | block << 4
}

/// `WorldChunk.getPrecipitationHeightAt` (the cache of the original is a pure function of the blocks).
pub(crate) fn precipitation_height(c: &Chunk, lx: i32, lz: i32) -> i32 {
    // (WG-D6: a chunk with bands walks down from its highest band section to the world's bottom, as the server's `get_precipitation_height`)
    let core = c.highest_section_offset();
    let (mut y, lo) = match c.ext.as_ref() {
        Some(e) => (e.highest_high_offset().map_or(core, |h| h.max(core)) + 15, c.bounds().min_y),
        None => (core + 15, 0),
    };
    while y > lo {
        let id = c.get_block(lx, y, lz);
        let m = if id == 0 { Material::Air } else { block::by_id(id).map_or(Material::Stone, |b| b.material) };
        if m.props().blocks_movement || m.props().liquid {
            return y + 1;
        }
        y -= 1;
    }
    -1
}

/// What the renderer reads of the camera and the world.
pub struct Weather<'a> {
    /// The chunk at a chunk coordinate (a viewed world or the live one).
    pub chunk: &'a dyn Fn(i32, i32) -> Option<&'a Chunk>,
    pub has_sky: bool,
    /// `World.getRain(tickDelta)`.
    pub rain: f32,
    /// The camera entity's position (`x`, `y`, `z`) and its previous one.
    pub pos: (f64, f64, f64),
    pub prev: (f64, f64, f64),
    pub partial: f32,
    /// `GameRenderer.ticks`.
    pub ticks: i32,
    pub fancy: bool,
}

/// The alpha of the rain and snow streaks (`var2`, `World.getRain` times the EXT-RAIN option): `rain` itself at 100 %, the same bits;
/// `rain` times the share otherwise (0 draws nothing).
pub fn rain_alpha(rain: f32, percent: u8) -> f32 {
    if percent == 100 {
        rain
    } else {
        rain * (percent as f32 / 100.0)
    }
}

/// The column radius of the rain and snow draw: vanilla's 5, or 10 with fancy graphics; LOWEND-5 (`rain_radius=fast`, not vanilla) keeps
/// 5 also under fancy graphics. Only the draw reads it: `tickRain` (the splashes and the sound) reads the fancy flag itself.
pub fn column_radius(fancy: bool, fast_rain: bool) -> i32 {
    if fancy && !fast_rain { 10 } else { 5 }
}

pub fn render_snow_and_rain(ctx: &mut Ctx, lightmap: &LightMapTexture, w: &Weather) {
    let _tag = render_gl::emu_tag::Scope::new(render_gl::emu_tag::Tag::Sky);
    // (EXT-RAIN: the alpha of the streaks times the weather_opacity option; 100 % is `w.rain` itself)
    let var2 = rain_alpha(w.rain, crate::gfx_options::weather_opacity());
    if var2 <= 0.0 {
        return;
    }
    let tick_delta = w.partial;
    lightmap.enable();
    let random = mc_jvm::JavaRandom::new(0);
    let var43 = w.pos.0.floor() as i32;
    let var44 = w.pos.1.floor() as i32;
    let var45 = w.pos.2.floor() as i32;
    let mut t = crate::buf_pool::tesselator();
    unsafe {
        gl::Disable(gl::CULL_FACE);
        gl::Normal3f(0.0, 1.0, 0.0);
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        gl::AlphaFunc(gl::GREATER, 0.01);
    }
    ctx.bind("textures/environment/snow.png");
    let var9 = w.prev.0 + (w.pos.0 - w.prev.0) * tick_delta as f64;
    let var11 = w.prev.1 + (w.pos.1 - w.prev.1) * tick_delta as f64;
    let var13 = w.prev.2 + (w.pos.2 - w.prev.2) * tick_delta as f64;
    let var15 = var11.floor() as i32;
    let mut var18 = -1;
    let var19 = w.ticks as f32 + tick_delta;
    // (vanilla sets 5 and then 10 for fancy graphics, twice; LOWEND-5: the `rain_radius` option `fast` keeps 5 under fancy graphics)
    let var16 = column_radius(w.fancy, crate::gfx_options::fast_rain());
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    for var20 in var45 - var16..=var45 + var16 {
        for var21 in var43 - var16..=var43 + var16 {
            // rainSizeX / rainSizeZ of the cell (index (z + 16) * 32 + x + 16)
            let fx = (var21 - var43) as f32;
            let fz = (var20 - var45) as f32;
            let len = math_helper::sqrt_f(fx * fx + fz * fz);
            let var23 = (-fz / len) * 0.5f32;
            let var24 = (fx / len) * 0.5f32;
            let Some(c) = (w.chunk)(var21 >> 4, var20 >> 4) else { continue };
            let id = c.biomes.get(((var20 & 15) << 4 | (var21 & 15)) as usize).copied().unwrap_or(1);
            let mut biome = mc_core::client_bands::biome_of(id);
            if c.biome3d.is_some() {
                // (WG-E2: a column with band biome cells: rain or snow by the biome at the height the stream is judged at, the higher of the
                // precipitation height and the camera's y)
                let h = precipitation_height(c, var21 & 15, var20 & 15).max(var15);
                if let Some(band) = mc_core::client_bands::of_cell(c, var21 & 15, h, var20 & 15) {
                    biome = band.biome;
                }
            }
            if biome.is_rainy() || biome.is_snowy() {
                let var26 = precipitation_height(c, var21 & 15, var20 & 15);
                let mut var27 = var44 - var16;
                let mut var28 = var44 + var16;
                if var27 < var26 {
                    var27 = var26;
                }
                if var28 < var26 {
                    var28 = var26;
                }
                let var29 = 1.0f32;
                let mut var30 = var26;
                if var30 < var15 {
                    var30 = var15;
                }
                if var27 != var28 {
                    let hash_a = var21.wrapping_mul(var21).wrapping_mul(3121).wrapping_add(var21.wrapping_mul(45238971));
                    let hash_b = var20.wrapping_mul(var20).wrapping_mul(418711).wrapping_add(var20.wrapping_mul(13761));
                    random.set_seed((hash_a ^ hash_b) as i64);
                    let var31 = biome.temperature;
                    if var31 >= 0.15 {
                        if var18 != 0 {
                            if var18 >= 0 {
                                t.end();
                            }
                            var18 = 0;
                            ctx.bind("textures/environment/rain.png");
                            t.begin();
                        }
                        let var32 = (((w.ticks.wrapping_add(hash_a).wrapping_add(hash_b)) & 31) as f32 + tick_delta) / 32.0f32 * (3.0f32 + random.next_float());
                        let var33 = (var21 as f32 + 0.5f32) as f64 - w.pos.0;
                        let var35 = (var20 as f32 + 0.5f32) as f64 - w.pos.2;
                        let var37 = math_helper::sqrt_d(var33 * var33 + var35 * var35) / var16 as f32;
                        let var38 = 1.0f32;
                        t.brightness(light_color(w.chunk, w.has_sky, var21, var30, var20));
                        t.color_f(var38, var38, var38, ((1.0 - var37 * var37) * 0.5 + 0.5) * var2);
                        t.offset(-var9 * 1.0, -var11 * 1.0, -var13 * 1.0);
                        let (xf, zf) = (var21 as f32, var20 as f32);
                        let v0 = var27 as f32 * var29 / 4.0 + var32 * var29;
                        let v1 = var28 as f32 * var29 / 4.0 + var32 * var29;
                        t.vertex_uv((xf - var23) as f64 + 0.5, var27 as f64, (zf - var24) as f64 + 0.5, (0.0 * var29) as f64, v0 as f64);
                        t.vertex_uv((xf + var23) as f64 + 0.5, var27 as f64, (zf + var24) as f64 + 0.5, (1.0 * var29) as f64, v0 as f64);
                        t.vertex_uv((xf + var23) as f64 + 0.5, var28 as f64, (zf + var24) as f64 + 0.5, (1.0 * var29) as f64, v1 as f64);
                        t.vertex_uv((xf - var23) as f64 + 0.5, var28 as f64, (zf - var24) as f64 + 0.5, (0.0 * var29) as f64, v1 as f64);
                        t.offset(0.0, 0.0, 0.0);
                    } else {
                        if var18 != 1 {
                            if var18 >= 0 {
                                t.end();
                            }
                            var18 = 1;
                            ctx.bind("textures/environment/snow.png");
                            t.begin();
                        }
                        let var47 = ((w.ticks & 511) as f32 + tick_delta) / 512.0;
                        let var48 = random.next_float() + var19 * 0.01 * random.next_gaussian() as f32;
                        let var34 = random.next_float() + var19 * random.next_gaussian() as f32 * 0.001;
                        let var49 = (var21 as f32 + 0.5f32) as f64 - w.pos.0;
                        let var50 = (var20 as f32 + 0.5f32) as f64 - w.pos.2;
                        let var39 = math_helper::sqrt_d(var49 * var49 + var50 * var50) / var16 as f32;
                        let var40 = 1.0f32;
                        let lc = light_color(w.chunk, w.has_sky, var21, var30, var20);
                        t.brightness(lc.wrapping_mul(3).wrapping_add(15728880) / 4);
                        t.color_f(var40, var40, var40, ((1.0 - var39 * var39) * 0.3 + 0.5) * var2);
                        t.offset(-var9 * 1.0, -var11 * 1.0, -var13 * 1.0);
                        let (xf, zf) = (var21 as f32, var20 as f32);
                        let v0 = var27 as f32 * var29 / 4.0 + var47 * var29 + var34;
                        let v1 = var28 as f32 * var29 / 4.0 + var47 * var29 + var34;
                        t.vertex_uv((xf - var23) as f64 + 0.5, var27 as f64, (zf - var24) as f64 + 0.5, (0.0 * var29 + var48) as f64, v0 as f64);
                        t.vertex_uv((xf + var23) as f64 + 0.5, var27 as f64, (zf + var24) as f64 + 0.5, (1.0 * var29 + var48) as f64, v0 as f64);
                        t.vertex_uv((xf + var23) as f64 + 0.5, var28 as f64, (zf + var24) as f64 + 0.5, (1.0 * var29 + var48) as f64, v1 as f64);
                        t.vertex_uv((xf - var23) as f64 + 0.5, var28 as f64, (zf - var24) as f64 + 0.5, (0.0 * var29 + var48) as f64, v1 as f64);
                        t.offset(0.0, 0.0, 0.0);
                    }
                }
            }
        }
    }
    if var18 >= 0 {
        t.end();
    }
    unsafe {
        gl::Enable(gl::CULL_FACE);
        gl::Disable(gl::BLEND);
        gl::AlphaFunc(gl::GREATER, 0.1);
    }
    LightMapTexture::disable();
}

#[cfg(test)]
mod tests {
    use super::{column_radius, rain_alpha};
    use mc_core::chunk::Chunk;

    /// A block id this build lacks (a newer server's) stops the rain like a solid block, never a panic.
    #[test]
    fn an_unknown_block_id_catches_the_rain() {
        let mut c = Chunk::from_blocks(&vec![0u8; 16 * 16 * 256], 0, 0, true);
        assert!(mc_core::block::registered(3000).is_none());
        c.set_block(3, 70, 3, 3000, 0, true);
        assert_eq!(super::precipitation_height(&c, 3, 3), 71);
    }

    #[test]
    fn the_column_radius_is_vanillas_unless_the_fast_rain_option_is_on() {
        // (fancy, option) -> radius: only fancy graphics with `rain_radius=fast` differ from vanilla
        assert_eq!(column_radius(true, false), 10);
        assert_eq!(column_radius(false, false), 5);
        assert_eq!(column_radius(false, true), 5);
        assert_eq!(column_radius(true, true), 5);
        assert_eq!((2 * column_radius(true, false) + 1).pow(2), 441);
        assert_eq!((2 * column_radius(true, true) + 1).pow(2), 121);
    }

    #[test]
    fn the_default_keeps_the_rain_alpha_bit_for_bit() {
        for r in [0.2f32, 0.5, 0.75, 1.0, 0.3333] {
            assert_eq!(rain_alpha(r, 100).to_bits(), r.to_bits());
        }
    }

    #[test]
    fn the_option_scales_the_alpha_and_zero_removes_it() {
        assert!((rain_alpha(0.8, 50) - 0.4).abs() < 1e-6);
        assert_eq!(rain_alpha(0.8, 0), 0.0);
        assert!((rain_alpha(1.0, 25) - 0.25).abs() < 1e-6);
        assert!((rain_alpha(0.6, 70) - 0.42).abs() < 1e-6);
    }
}
