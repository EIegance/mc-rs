//! The renderers of the vehicles and the End's entities, ported from `client/render/entity`: `MinecartRenderer` (the rail
//! snapping that tilts the cart along the slope, the damage swing, the block inside a chest cart), `BoatRenderer`,
//! `EnderCrystalRenderer`, `EnderDragonRenderer` (`LivingEntityRenderer.render` with the dragon's own `applyRotation`,
//! the exploding texture pass, the eyes layer, the death rays and the beam to the crystal that heals it),
//! `ItemSpriteRenderer` (the eye of ender, the firework rocket) and `ItemFrameRenderer`.

use crate::entity_model::DEG;
use crate::entity_render::{render_item_forced, View};
use crate::item_render::{self, RESCALE_NORMAL};
use crate::vehicle_models::{BoatModel, CrystalModel, DragonModel, DragonPose, MinecartModel};
use crate::Ctx;
use mc_core::entity::{BoatEntity, CrystalEntity, DragonState, EntityBase, HangingEntity, HangingKind, ItemEntity, LivingBase, MinecartEntity};
use mc_core::math_helper::{cos, sin};
use render_gl::gl;
use std::cell::RefCell;

const SCALE: f32 = 0.0625;
const PI: f32 = std::f32::consts::PI;

struct Models {
    minecart: MinecartModel,
    boat: BoatModel,
    crystal: CrystalModel,
    dragon: DragonModel,
}

thread_local! {
    static MODELS: RefCell<Option<Models>> = const { RefCell::new(None) };
}

fn with_models<R>(f: impl FnOnce(&mut Models) -> R) -> R {
    MODELS.with(|cell| {
        let mut g = cell.borrow_mut();
        let m = g.get_or_insert_with(|| Models { minecart: MinecartModel::new(), boat: BoatModel::new(), crystal: CrystalModel::new(), dragon: DragonModel::new() });
        f(m)
    })
}

// ---------------------------------------------------------------------------------------------------------------
// Minecarts

/// `MinecartEntity.ADJACENT_RAIL_POSITIONS_BY_SHAPE`.
const ADJACENT: [[[i32; 3]; 2]; 10] = [
    [[0, 0, -1], [0, 0, 1]],
    [[-1, 0, 0], [1, 0, 0]],
    [[-1, -1, 0], [1, 0, 0]],
    [[-1, 0, 0], [1, -1, 0]],
    [[0, 0, -1], [0, -1, 1]],
    [[0, -1, -1], [0, 0, 1]],
    [[0, 0, 1], [1, 0, 0]],
    [[0, 0, 1], [-1, 0, 0]],
    [[0, 0, -1], [-1, 0, 0]],
    [[0, 0, -1], [1, 0, 0]],
];

fn is_rail(id: i32) -> bool {
    matches!(id, 27 | 28 | 66 | 157)
}

fn floor(v: f64) -> i32 {
    mc_core::math_helper::floor_d(v)
}

/// `MinecartEntity.snapPositionToRail(x, y, z)` over a block lookup (id, metadata).
fn snap_position_to_rail(block: &dyn Fn(i32, i32, i32) -> (i32, i32), x: f64, y: f64, z: f64) -> Option<(f64, f64, f64)> {
    let (var7, mut var8, var9) = (floor(x), floor(y), floor(z));
    if is_rail(block(var7, var8 - 1, var9).0) {
        var8 -= 1;
    }
    let (id, mut meta) = block(var7, var8, var9);
    if !is_rail(id) {
        return None;
    }
    // (`isAlwaysStraight`: every rail but the plain one)
    if id != 66 {
        meta &= 7;
    }
    // (a plain rail with metadata 10..15 from a bad chunk: the original throws, the cart is simply not snapped)
    let a = *ADJACENT.get(meta as usize)?;
    let var15 = var7 as f64 + 0.5 + a[0][0] as f64 * 0.5;
    let var17 = var8 as f64 + 0.5 + a[0][1] as f64 * 0.5;
    let var19 = var9 as f64 + 0.5 + a[0][2] as f64 * 0.5;
    let var21 = var7 as f64 + 0.5 + a[1][0] as f64 * 0.5;
    let var23 = var8 as f64 + 0.5 + a[1][1] as f64 * 0.5;
    let var25 = var9 as f64 + 0.5 + a[1][2] as f64 * 0.5;
    let var27 = var21 - var15;
    let var29 = (var23 - var17) * 2.0;
    let var31 = var25 - var19;
    let var13 = if var27 == 0.0 {
        z - var9 as f64
    } else if var31 == 0.0 {
        x - var7 as f64
    } else {
        let var33 = x - var15;
        let var35 = z - var19;
        (var33 * var27 + var35 * var31) * 2.0
    };
    let nx = var15 + var27 * var13;
    let mut var41 = var17 + var29 * var13;
    let nz = var19 + var31 * var13;
    if var29 < 0.0 {
        var41 += 1.0;
    }
    if var29 > 0.0 {
        var41 += 0.5;
    }
    Some((nx, var41, nz))
}

/// `MinecartEntity.snapPositionToRailWithOffset(x, y, z, offset)`.
fn snap_with_offset(block: &dyn Fn(i32, i32, i32) -> (i32, i32), x: f64, y: f64, z: f64, offset: f64) -> Option<(f64, f64, f64)> {
    let (var9, mut var10, var11) = (floor(x), floor(y), floor(z));
    if is_rail(block(var9, var10 - 1, var11).0) {
        var10 -= 1;
    }
    let (id, mut meta) = block(var9, var10, var11);
    if !is_rail(id) {
        return None;
    }
    if id != 66 {
        meta &= 7;
    }
    let mut var22 = var10 as f64;
    if (2..=5).contains(&meta) {
        var22 = (var10 + 1) as f64;
    }
    let a = *ADJACENT.get(meta as usize)?;
    let mut var15 = (a[1][0] - a[0][0]) as f64;
    let mut var17 = (a[1][2] - a[0][2]) as f64;
    let var19 = (var15 * var15 + var17 * var17).sqrt();
    var15 /= var19;
    var17 /= var19;
    let var21 = x + var15 * offset;
    let var23 = z + var17 * offset;
    if a[0][1] != 0 && floor(var21) - var9 == a[0][0] && floor(var23) - var11 == a[0][2] {
        var22 += a[0][1] as f64;
    } else if a[1][1] != 0 && floor(var21) - var9 == a[1][0] && floor(var23) - var11 == a[1][2] {
        var22 += a[1][1] as f64;
    }
    snap_position_to_rail(block, var21, var22, var23)
}

/// `Vec3d.length()` / `normalize()` use `MathHelper.sqrt`, a float square root.
fn vec_length(v: (f64, f64, f64)) -> f64 {
    (v.0 * v.0 + v.1 * v.1 + v.2 * v.2).sqrt() as f32 as f64
}

/// The shake a damaged vehicle gets (`getDamagedTimer() - tickDelta`, `getDamage() - tickDelta`, the swing direction).
fn damage_swing(damaged_timer: i32, damage: f32, swing_direction: i32, t: f32) {
    let var32 = damaged_timer as f32 - t;
    let mut var33 = damage - t;
    if var33 < 0.0 {
        var33 = 0.0;
    }
    if var32 > 0.0 {
        unsafe { gl::Rotatef(sin(var32) * var32 * var33 / 10.0 * swing_direction as f32, 1.0, 0.0, 0.0) };
    }
}

/// The few thousandths each cart is shifted by so that two carts in one place do not z-fight (`entity.networkId * 493286711L` and
/// the two long multiplications of `MinecartRenderer.render`).
fn cart_jitter(network_id: i32) -> (f32, f32, f32) {
    let mut var10 = (network_id as i64).wrapping_mul(493286711);
    var10 = var10.wrapping_mul(var10).wrapping_mul(4392167121).wrapping_add(var10.wrapping_mul(98761));
    let at = |shift: u32| -> f32 { ((((var10 >> shift) & 7) as f32 + 0.5) / 8.0 - 0.5) * 0.004 };
    (at(16), at(20), at(24))
}

/// `MinecartRenderer.render`. `p` is the interpolated position, `yaw` the interpolated yaw, `d` the offset from the camera.
pub fn render_minecart(ctx: &mut Ctx, m: &MinecartEntity, p: (f64, f64, f64), mut yaw: f32, d: (f64, f64, f64), v: &View) {
    let t = v.partial;
    unsafe { gl::PushMatrix() };
    ctx.bind("textures/entity/minecart.png");
    let (jx, jy, jz) = cart_jitter(m.base.network_id);
    unsafe { gl::Translatef(jx, jy, jz) };
    let (var15, var17, var19) = p;
    let var21 = 0.3f32 as f64;
    let (mut dx, mut dy, mut dz) = d;
    let var23 = snap_position_to_rail(v.block, var15, var17, var19);
    let mut var24 = m.last_pitch + (m.pitch - m.last_pitch) * t;
    if let Some(var23) = var23 {
        let var25 = snap_with_offset(v.block, var15, var17, var19, var21).unwrap_or(var23);
        let var26 = snap_with_offset(v.block, var15, var17, var19, -var21).unwrap_or(var23);
        dx += var23.0 - var15;
        dy += (var25.1 + var26.1) / 2.0 - var17;
        dz += var23.2 - var19;
        let mut var27 = (var26.0 + -var25.0, var26.1 + -var25.1, var26.2 + -var25.2);
        if vec_length(var27) != 0.0 {
            // normalize
            let len = vec_length(var27);
            var27 = if len < 1.0e-4 { (0.0, 0.0, 0.0) } else { (var27.0 / len, var27.1 / len, var27.2 / len) };
            yaw = (mc_jvm::strict_trig::atan2(var27.2, var27.0) * 180.0 / std::f64::consts::PI) as f32;
            var24 = (mc_jvm::strict_trig::atan(var27.1) * 73.0) as f32;
        }
    }
    unsafe {
        gl::Translatef(dx as f32, dy as f32, dz as f32);
        gl::Rotatef(180.0 - yaw, 0.0, 1.0, 0.0);
        gl::Rotatef(-var24, 0.0, 0.0, 1.0);
    }
    damage_swing(m.damaged_timer, m.damage, m.swing_direction, t);
    let offset = m.display_block_offset();
    if let Some(block) = m.display_block() {
        // (`bindTexture(BLOCKS_LOCATION)`: the block's own sprites are bound by `render_block_as_item`)
        unsafe {
            gl::PushMatrix();
            let s = 0.75f32;
            gl::Scalef(s, s, s);
            gl::Translatef(0.0, offset as f32 / 16.0, 0.0);
        }
        render_block_in_minecart(ctx, m, t, block, m.display_block_meta(), v);
        unsafe {
            gl::PopMatrix();
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
        ctx.bind("textures/entity/minecart.png");
    }
    unsafe { gl::Scalef(-1.0, -1.0, 1.0) };
    with_models(|ms| ms.minecart.render(-0.1, SCALE));
    unsafe { gl::PopMatrix() };
}

/// One log line per display block the cart cannot show (the frame loop would repeat it every frame).
fn note_undrawn_display_block(block: i32, meta: i32) -> bool {
    static SEEN: std::sync::Mutex<Vec<(i32, i32)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.contains(&(block, meta)) || seen.len() >= 64 {
        return false;
    }
    seen.push((block, meta));
    eprintln!("[render] the minecart display block {block}:{meta} is not in the item table; drawn empty");
    true
}

/// `MinecartRenderer.renderBlockInMinecart` (a `TntMinecartRenderer` for a TNT cart: the scale pulse before the block and the white
/// flash over it). The spawner cart's spinning mob (`SpawnerMinecartRenderer`) is not drawn.
fn render_block_in_minecart(ctx: &mut Ctx, m: &MinecartEntity, t: f32, block: i32, meta: i32, v: &View) {
    let tnt = m.variant == 3;
    let fuse = m.fuse_ticks;
    if tnt && fuse > -1 && fuse as f32 - t + 1.0 < 10.0 {
        // (the two ifs of the original: 0 below, 1 above; no NaN is possible here)
        let mut var6 = (1.0 - (fuse as f32 - t + 1.0) / 10.0).clamp(0.0, 1.0);
        var6 *= var6;
        var6 *= var6;
        let var7 = 1.0 + var6 * 0.3;
        unsafe { gl::Scalef(var7, var7, var7) };
    }
    // MinecartRenderer.renderBlockInMinecart: the cart's brightness, `renderAsItem` in a matrix of its own
    let brightness = (v.brightness)(&m.base);
    unsafe { gl::PushMatrix() };
    if !item_render::render_block_as_item(ctx, block, meta, brightness) {
        // a block the item table does not list (a server's `CustomDisplayTile` of a plant, a door, a sign ...): `renderAsItem` draws
        // nothing for a render type it does not handle, so neither does the cart
        note_undrawn_display_block(block, meta);
    }
    unsafe { gl::PopMatrix() };
    if tnt && fuse > -1 && fuse / 5 % 2 == 0 {
        unsafe {
            gl::Disable(gl::TEXTURE_2D);
            gl::Disable(gl::LIGHTING);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::DST_ALPHA);
            gl::Color4f(1.0, 1.0, 1.0, (1.0 - (fuse as f32 - t + 1.0) / 100.0) * 0.8);
            gl::PushMatrix();
        }
        item_render::render_block_as_item(ctx, 46, 0, 1.0);
        unsafe {
            gl::PopMatrix();
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::BLEND);
            gl::Enable(gl::LIGHTING);
            gl::Enable(gl::TEXTURE_2D);
        }
    }
}

/// `BoatRenderer.render`.
pub fn render_boat(ctx: &mut Ctx, b: &BoatEntity, yaw: f32, d: (f64, f64, f64), v: &View) {
    let t = v.partial;
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Rotatef(180.0 - yaw, 0.0, 1.0, 0.0);
    }
    damage_swing(b.damaged_timer, b.damage, b.swing_direction, t);
    let var12 = 0.75f32;
    unsafe {
        gl::Scalef(var12, var12, var12);
        gl::Scalef(1.0 / var12, 1.0 / var12, 1.0 / var12);
    }
    ctx.bind("textures/entity/boat.png");
    unsafe { gl::Scalef(-1.0, -1.0, 1.0) };
    with_models(|ms| ms.boat.render(SCALE));
    unsafe { gl::PopMatrix() };
}

// ---------------------------------------------------------------------------------------------------------------
// The End

/// `EnderCrystalRenderer.render`.
pub fn render_crystal(ctx: &mut Ctx, c: &CrystalEntity, d: (f64, f64, f64), v: &View) {
    let var10 = c.render_ticks as f32 + v.partial;
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
    }
    ctx.bind("textures/entity/endercrystal/endercrystal.png");
    let mut var11 = sin(var10 * 0.2) / 2.0 + 0.5;
    var11 = var11 * var11 + var11;
    with_models(|ms| ms.crystal.render(var10 * 3.0, var11 * 0.2, SCALE));
    unsafe { gl::PopMatrix() };
}

/// `EnderDragonEntity.getSegmentProperties(segment, tickDelta)`.
pub fn segment_properties(d: &DragonState, health: f32, segment: i32, mut tick_delta: f32) -> [f64; 3] {
    if health <= 0.0 {
        tick_delta = 0.0;
    }
    tick_delta = 1.0 - tick_delta;
    let a = ((d.latest_segment - segment) & 63) as usize;
    let b = ((d.latest_segment - segment - 1) & 63) as usize;
    let mut out = [0.0f64; 3];
    let mut v = d.segments[a][0];
    let mut w = mc_core::math_helper::wrap_degrees_d(d.segments[b][0] - v);
    out[0] = v + w * tick_delta as f64;
    v = d.segments[a][1];
    w = d.segments[b][1] - v;
    out[1] = v + w * tick_delta as f64;
    out[2] = d.segments[a][2] + (d.segments[b][2] - d.segments[a][2]) * tick_delta as f64;
    out
}

/// What `EnderDragonRenderer.render` needs: the dragon, and the crystal that heals it (position, `renderTicks`).
pub struct DragonView<'a> {
    pub base: &'a EntityBase,
    pub living: &'a LivingBase,
    pub state: &'a DragonState,
    pub crystal: Option<(f64, f64, f64, i32)>,
}

fn model_pass(ctx: &mut Ctx, dv: &DragonView, t: f32) {
    let _ = ctx;
    let seg = |i: i32| segment_properties(dv.state, dv.living.health, i, t);
    let wing = dv.state.last_wing_position + (dv.state.wing_position - dv.state.last_wing_position) * t;
    with_models(|ms| ms.dragon.render(&DragonPose { wing_position: wing, segment: &seg }, SCALE));
}

/// `EnderDragonRenderer.render` (`LivingEntityRenderer.render` with its overrides), then the beam to the connected crystal.
pub fn render_dragon(ctx: &mut Ctx, dv: &DragonView, d: (f64, f64, f64), v: &View) {
    let t = v.partial;
    let (e, l, st) = (dv.base, dv.living, dv.state);
    unsafe {
        gl::PushMatrix();
        gl::Disable(gl::CULL_FACE);
        // applyTranslation
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
    }
    // applyRotation
    let var5 = segment_properties(st, l.health, 7, t)[0] as f32;
    let var6 = (segment_properties(st, l.health, 5, t)[1] - segment_properties(st, l.health, 10, t)[1]) as f32;
    unsafe {
        gl::Rotatef(-var5, 0.0, 1.0, 0.0);
        gl::Rotatef(var6 * 10.0, 1.0, 0.0, 0.0);
        gl::Translatef(0.0, 0.0, 1.0);
    }
    if l.death_ticks > 0 {
        let var7 = (l.death_ticks as f32 + t - 1.0) / 20.0 * 1.6;
        let mut var8 = mc_core::math_helper::sqrt_f(var7);
        if var8 > 1.0 {
            var8 = 1.0;
        }
        unsafe { gl::Rotatef(var8 * 90.0, 0.0, 0.0, 1.0) };
    }
    unsafe {
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(-1.0, -1.0, 1.0);
        gl::Translatef(0.0, -24.0 * SCALE - 0.0078125, 0.0);
        gl::Enable(gl::ALPHA_TEST);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
    // renderModel
    if st.ticks_since_death > 0 {
        let var8 = st.ticks_since_death as f32 / 200.0;
        unsafe {
            gl::DepthFunc(gl::LEQUAL);
            gl::Enable(gl::ALPHA_TEST);
            gl::AlphaFunc(gl::GREATER, var8);
        }
        ctx.bind("textures/entity/enderdragon/dragon_exploding.png");
        model_pass(ctx, dv, t);
        unsafe {
            gl::AlphaFunc(gl::GREATER, 0.1);
            gl::DepthFunc(gl::EQUAL);
        }
    }
    ctx.bind("textures/entity/enderdragon/dragon.png");
    model_pass(ctx, dv, t);
    if l.damaged_timer > 0 {
        unsafe {
            gl::DepthFunc(gl::EQUAL);
            gl::Disable(gl::TEXTURE_2D);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::Color4f(1.0, 0.0, 0.0, 0.5);
        }
        model_pass(ctx, dv, t);
        unsafe {
            gl::Enable(gl::TEXTURE_2D);
            gl::Disable(gl::BLEND);
            gl::DepthFunc(gl::LEQUAL);
        }
    }
    // the decoration layers: layer 0 is the glowing eyes (`bindTexture(mob, 0, tickDelta)`), layer 1 resets the depth test
    unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    ctx.bind("textures/entity/enderdragon/dragon_eyes.png");
    unsafe {
        gl::Enable(gl::BLEND);
        gl::Disable(gl::ALPHA_TEST);
        gl::BlendFunc(gl::ONE, gl::ONE);
        gl::Disable(gl::LIGHTING);
        gl::DepthFunc(gl::EQUAL);
    }
    render_gl::set_lightmap_coords(61680.0, 0.0);
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Enable(gl::LIGHTING);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
    }
    model_pass(ctx, dv, t);
    unsafe {
        gl::Disable(gl::BLEND);
        gl::Enable(gl::ALPHA_TEST);
        gl::DepthFunc(gl::LEQUAL);
        gl::DepthMask(gl::TRUE);
    }
    render_dragon_more(st, t);
    // the red overlay of a hurt or dying mob
    if l.damaged_timer > 0 || l.death_ticks > 0 {
        unsafe {
            gl::Disable(gl::TEXTURE_2D);
            gl::Disable(gl::ALPHA_TEST);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::DepthFunc(gl::EQUAL);
            gl::Color4f(1.0, 0.0, 0.0, 0.4);
        }
        model_pass(ctx, dv, t);
        unsafe {
            gl::DepthFunc(gl::LEQUAL);
            gl::Disable(gl::BLEND);
            gl::Enable(gl::ALPHA_TEST);
            gl::Enable(gl::TEXTURE_2D);
        }
    }
    unsafe {
        gl::Disable(RESCALE_NORMAL);
        gl::Enable(gl::CULL_FACE);
        gl::PopMatrix();
    }
    if let Some((cx, cy, cz, render_ticks)) = dv.crystal {
        let var10 = render_ticks as f32 + t;
        let mut var11 = sin(var10 * 0.2) / 2.0 + 0.5;
        var11 = (var11 * var11 + var11) * 0.2;
        let k = (1.0f32 - t) as f64;
        let var12 = (cx - e.x - (l.last_x - e.x) * k) as f32;
        let var13 = (var11 as f64 + cy - 1.0 - e.y - (l.last_y - e.y) * k) as f32;
        let var14 = (cz - e.z - (l.last_z - e.z) * k) as f32;
        let var15 = mc_core::math_helper::sqrt_f(var12 * var12 + var14 * var14);
        let var16 = mc_core::math_helper::sqrt_f(var12 * var12 + var13 * var13 + var14 * var14);
        unsafe {
            gl::PushMatrix();
            gl::Translatef(d.0 as f32, d.1 as f32 + 2.0, d.2 as f32);
            gl::Rotatef((-mc_jvm::strict_trig::atan2(var14 as f64, var12 as f64)) as f32 * 180.0 / PI - 90.0, 0.0, 1.0, 0.0);
            gl::Rotatef((-mc_jvm::strict_trig::atan2(var15 as f64, var13 as f64)) as f32 * 180.0 / PI - 90.0, 1.0, 0.0, 0.0);
        }
        item_render::lighting::turn_off();
        unsafe {
            gl::Disable(gl::CULL_FACE);
        }
        ctx.bind("textures/entity/endercrystal/endercrystal_beam.png");
        let ticks = e.ticks as f32 + t;
        let var18 = 0.0 - ticks * 0.01;
        let var19 = mc_core::math_helper::sqrt_f(var12 * var12 + var13 * var13 + var14 * var14) / 32.0 - ticks * 0.01;
        unsafe {
            gl::ShadeModel(gl::SMOOTH);
            gl::Begin(gl::TRIANGLE_STRIP);
            let n = 8;
            for i in 0..=n {
                let a = (i % n) as f32 * PI * 2.0 / n as f32;
                let var22 = sin(a) * 0.75;
                let var23 = cos(a) * 0.75;
                let var24 = (i % n) as f32 * 1.0 / n as f32;
                gl::Color4ub(0, 0, 0, 255);
                gl::TexCoord2f(var24, var19);
                gl::Vertex3f(var22 * 0.2, var23 * 0.2, 0.0);
                gl::Color4ub(255, 255, 255, 255);
                gl::TexCoord2f(var24, var18);
                gl::Vertex3f(var22, var23, var16);
            }
            gl::End();
            gl::Enable(gl::CULL_FACE);
            gl::ShadeModel(gl::FLAT);
        }
        item_render::lighting::turn_on();
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::PopMatrix();
        }
    }
}

/// `EnderDragonRenderer.renderMore`: the light rays of the death (up to 60 fans from `Random(432)`).
fn render_dragon_more(st: &DragonState, t: f32) {
    if st.ticks_since_death <= 0 {
        return;
    }
    item_render::lighting::turn_off();
    let var4 = (st.ticks_since_death as f32 + t) / 200.0;
    let mut var5 = 0.0f32;
    if var4 > 0.8 {
        var5 = (var4 - 0.8) / 0.2;
    }
    let r = mc_jvm::JavaRandom::new(432);
    unsafe {
        gl::Disable(gl::TEXTURE_2D);
        gl::ShadeModel(gl::SMOOTH);
        gl::Enable(gl::BLEND);
        gl::BlendFunc(gl::SRC_ALPHA, gl::ONE);
        gl::Disable(gl::ALPHA_TEST);
        gl::Enable(gl::CULL_FACE);
        gl::DepthMask(gl::FALSE);
        gl::PushMatrix();
        gl::Translatef(0.0, -1.0, -2.0);
    }
    let count = (var4 + var4 * var4) / 2.0 * 60.0;
    let mut i = 0;
    while (i as f32) < count {
        unsafe {
            gl::Rotatef(r.next_float() * 360.0, 1.0, 0.0, 0.0);
            gl::Rotatef(r.next_float() * 360.0, 0.0, 1.0, 0.0);
            gl::Rotatef(r.next_float() * 360.0, 0.0, 0.0, 1.0);
            gl::Rotatef(r.next_float() * 360.0, 1.0, 0.0, 0.0);
            gl::Rotatef(r.next_float() * 360.0, 0.0, 1.0, 0.0);
            gl::Rotatef(r.next_float() * 360.0 + var4 * 90.0, 0.0, 0.0, 1.0);
        }
        let var8 = r.next_float() * 20.0 + 5.0 + var5 * 10.0;
        let var9 = r.next_float() * 2.0 + 1.0 + var5 * 2.0;
        unsafe {
            gl::Begin(gl::TRIANGLE_FAN);
            gl::Color4ub(255, 255, 255, (255.0f32 * (1.0 - var5)) as i32 as u8);
            gl::Vertex3d(0.0, 0.0, 0.0);
            gl::Color4ub(255, 0, 255, 0);
            gl::Vertex3d(-0.866 * var9 as f64, var8 as f64, (-0.5f32 * var9) as f64);
            gl::Vertex3d(0.866 * var9 as f64, var8 as f64, (-0.5f32 * var9) as f64);
            gl::Vertex3d(0.0, var8 as f64, (1.0f32 * var9) as f64);
            gl::Vertex3d(-0.866 * var9 as f64, var8 as f64, (-0.5f32 * var9) as f64);
            gl::End();
        }
        i += 1;
    }
    unsafe {
        gl::PopMatrix();
        gl::DepthMask(gl::TRUE);
        gl::Disable(gl::CULL_FACE);
        gl::Disable(gl::BLEND);
        gl::ShadeModel(gl::FLAT);
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Enable(gl::TEXTURE_2D);
        gl::Enable(gl::ALPHA_TEST);
    }
    item_render::lighting::turn_on();
}

// ---------------------------------------------------------------------------------------------------------------
// Sprites and item frames

/// `ItemSpriteRenderer.render` for a plain items-atlas sprite: a billboard scaled 0.5.
pub fn render_item_sprite(ctx: &mut Ctx, sprite: &'static str, d: (f64, f64, f64), v: &View) {
    unsafe {
        gl::PushMatrix();
        gl::Translatef(d.0 as f32, d.1 as f32, d.2 as f32);
        gl::Enable(RESCALE_NORMAL);
        gl::Scalef(0.5, 0.5, 0.5);
    }
    let [u_min, u_max, v_min, v_max] = ctx.bind_atlas_sprite(1, Some(sprite));
    unsafe {
        gl::Rotatef(180.0 - v.yaw, 0.0, 1.0, 0.0);
        gl::Rotatef(-v.pitch, 1.0, 0.0, 0.0);
        gl::Begin(gl::QUADS);
        gl::Normal3f(0.0, 1.0, 0.0);
        gl::TexCoord2f(u_min, v_max);
        gl::Vertex3f(0.0 - 0.5, 0.0 - 0.25, 0.0);
        gl::TexCoord2f(u_max, v_max);
        gl::Vertex3f(1.0 - 0.5, 0.0 - 0.25, 0.0);
        gl::TexCoord2f(u_max, v_min);
        gl::Vertex3f(1.0 - 0.5, 1.0 - 0.25, 0.0);
        gl::TexCoord2f(u_min, v_min);
        gl::Vertex3f(0.0 - 0.5, 1.0 - 0.25, 0.0);
        gl::End();
        gl::Disable(RESCALE_NORMAL);
        gl::PopMatrix();
    }
}

const X_OFFSET: [i32; 4] = [0, -1, 0, 1];
const Z_OFFSET: [i32; 4] = [1, 0, -1, 0];

/// `ItemFrameRenderer.render`: the frame is drawn at the block it hangs in (`entity.x - dx` is the camera), then the item.
pub fn render_item_frame(ctx: &mut Ctx, h: &HangingEntity, d: (f64, f64, f64), v: &View) {
    let HangingKind::ItemFrame { item, rotation, .. } = &h.kind else { return };
    let (cam_x, cam_y, cam_z) = ((h.base.x - d.0) as f32 - 0.5, (h.base.y - d.1) as f32 - 0.5, (h.base.z - d.2) as f32 - 0.5);
    let dir = (h.dir & 3) as usize;
    let var13 = h.block_x + X_OFFSET[dir];
    let var14 = h.block_y;
    let var15 = h.block_z + Z_OFFSET[dir];
    unsafe {
        gl::PushMatrix();
        gl::Translatef(var13 as f32 - cam_x, var14 as f32 - cam_y, var15 as f32 - cam_z);
    }
    render_frame(ctx, h);
    if let Some(stack) = item {
        render_display_item(ctx, h, stack, *rotation, v);
    }
    unsafe { gl::PopMatrix() };
}

/// `ItemFrameRenderer.renderItemFrame`: the background and the four wooden borders, boxes of the planks block.
fn render_frame(ctx: &mut Ctx, h: &HangingEntity) {
    let var3 = 0.0625f32;
    let var4 = 0.75f32;
    let var5 = var4 / 2.0;
    unsafe {
        gl::PushMatrix();
        gl::Rotatef(h.base.yaw, 0.0, 1.0, 0.0);
    }
    let b = |a: f32, bb: f32, c: f32, d: f32, e: f32, f: f32| [a as f64, bb as f64, c as f64, d as f64, e as f64, f as f64];
    // the background (the item frame sprite), then the borders (the planks sprite)
    unsafe { gl::PushMatrix() };
    item_render::render_frame_box(ctx, b(0.0, 0.5 - var5 + 0.0625, 0.5 - var5 + 0.0625, var3 * 0.5, 0.5 + var5 - 0.0625, 0.5 + var5 - 0.0625), "itemframe_background");
    unsafe { gl::PopMatrix() };
    let borders = [
        b(0.0, 0.5 - var5, 0.5 - var5, var3 + 1.0e-4, var3 + 0.5 - var5, 0.5 + var5),
        b(0.0, 0.5 + var5 - var3, 0.5 - var5, var3 + 1.0e-4, 0.5 + var5, 0.5 + var5),
        b(0.0, 0.5 - var5, 0.5 - var5, var3, 0.5 + var5, var3 + 0.5 - var5),
        b(0.0, 0.5 - var5, 0.5 + var5 - var3, var3, 0.5 + var5, 0.5 + var5),
    ];
    for bounds in borders {
        unsafe { gl::PushMatrix() };
        item_render::render_frame_box(ctx, bounds, "planks_birch");
        unsafe { gl::PopMatrix() };
    }
    unsafe { gl::PopMatrix() };
}

/// `ItemFrameRenderer.renderDisplayItem`: a map shows its background sheet and its contents (`MapRenderer.render`).
fn render_display_item(ctx: &mut Ctx, h: &HangingEntity, stack: &mc_core::item::ItemStack, rotation: i32, v: &View) {
    let mut one = stack.clone();
    one.size = 1;
    let it = ItemEntity::new(0.0, 0.0, 0.0, one);
    let dir = (h.dir & 3) as usize;
    unsafe {
        gl::PushMatrix();
        gl::Translatef(-0.453125 * X_OFFSET[dir] as f32, -0.18, -0.453125 * Z_OFFSET[dir] as f32);
        gl::Rotatef(180.0 + h.base.yaw, 0.0, 1.0, 0.0);
        gl::Rotatef(-90.0 * rotation as f32, 0.0, 0.0, 1.0);
        match rotation {
            1 => gl::Translatef(-0.16, -0.16, 0.0),
            2 => gl::Translatef(0.0, -0.32, 0.0),
            3 => gl::Translatef(0.16, -0.16, 0.0),
            _ => {}
        }
    }
    if stack.id == 358 {
        // a filled map: the background sheet, then the map's colours and decorations a hair in front of it
        ctx.bind("textures/map/map_background.png");
        unsafe {
            gl::Rotatef(180.0, 0.0, 1.0, 0.0);
            gl::Rotatef(180.0, 0.0, 0.0, 1.0);
            gl::Scalef(0.00390625, 0.00390625, 0.00390625);
            gl::Translatef(-65.0, -107.0, -3.0);
        }
        crate::map_render::render_background(ctx);
        unsafe { gl::Translatef(0.0, 0.0, -1.0) };
        if let Some(data) = (v.map)(stack.metadata) {
            crate::map_render::render(ctx, stack.metadata, data);
        }
    } else {
        render_item_forced(ctx, &it, (0.0, 0.0, 0.0), v, 1.0, true);
    }
    unsafe { gl::PopMatrix() };
    let _ = DEG;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rails(cells: &[((i32, i32, i32), i32, i32)]) -> impl Fn(i32, i32, i32) -> (i32, i32) + '_ {
        move |x, y, z| cells.iter().find(|c| c.0 == (x, y, z)).map_or((0, 0), |c| (c.1, c.2))
    }

    /// Crash audit 1115 #1 / #7: a display block outside the item table is skipped (logged once), and a plain rail with metadata 10..15
    /// does not snap a cart (no index panic).
    #[test]
    fn a_bad_display_block_or_rail_metadata_does_not_panic() {
        assert!(note_undrawn_display_block(55, 0));
        assert!(!note_undrawn_display_block(55, 0), "logged once");
        for meta in 10..16 {
            let cells = [((5, 64, 5), 66, meta)];
            let b = rails(&cells);
            assert!(snap_position_to_rail(&b, 5.8, 64.3, 5.2).is_none());
            assert!(snap_with_offset(&b, 5.8, 64.3, 5.2, 0.3).is_none());
        }
    }

    /// A straight east-west rail (metadata 1): the cart snaps onto the line through the cell, level with its floor.
    #[test]
    fn a_cart_snaps_to_a_straight_rail() {
        let b = rails(&[((5, 64, 5), 66, 1)]);
        let p = snap_position_to_rail(&b, 5.8, 64.3, 5.2).expect("on a rail");
        assert_eq!(p.2, 5.5);
        assert!((p.0 - 5.8).abs() < 1e-9);
        assert_eq!(p.1, 64.5);
        // nothing there
        assert!(snap_position_to_rail(&b, 9.5, 64.0, 9.5).is_none());
    }

    /// An ascending rail (metadata 2: up to the east): the cart rises over the cell; the offset lookups on either side differ in
    /// height, which is what tilts the cart.
    #[test]
    fn a_cart_on_a_slope_tilts() {
        let b = rails(&[((5, 64, 5), 66, 2)]);
        let (x, y, z) = (5.5, 64.5, 5.5);
        let front = snap_with_offset(&b, x, y, z, 0.3f32 as f64).expect("front");
        let back = snap_with_offset(&b, x, y, z, -(0.3f32 as f64)).expect("back");
        assert!(front.1 != back.1, "{front:?} {back:?}");
        // the slope runs along x
        assert!((front.0 - back.0).abs() > 0.1 && (front.2 - back.2).abs() < 1e-9);
    }

    /// The jitter of three network ids, from the Java expression evaluated with 64-bit wrapping and float rounding (Python).
    #[test]
    fn carts_are_shifted_by_their_network_id() {
        let c = |a: f64, b: f64, d: f64| (a as f32, b as f32, d as f32);
        assert_eq!(cart_jitter(1), c(0.0017500000540167093, 0.000750000006519258, 0.0017500000540167093));
        assert_eq!(cart_jitter(7), c(-0.0002500000118743628, -0.0002500000118743628, 0.000750000006519258));
        assert_eq!(cart_jitter(12345), c(-0.000750000006519258, -0.0017500000540167093, -0.0017500000540167093));
    }

    #[test]
    fn dragon_segments_blend_with_the_tick_delta() {
        let mut d = DragonState::new();
        d.latest_segment = 10;
        d.segments[10] = [10.0, 70.0, 0.0];
        d.segments[9] = [20.0, 74.0, 0.0];
        // tickDelta 1: the newer entry; 0: the one before it
        assert_eq!(segment_properties(&d, 100.0, 0, 1.0), [10.0, 70.0, 0.0]);
        assert_eq!(segment_properties(&d, 100.0, 0, 0.0), [20.0, 74.0, 0.0]);
        // a dead dragon uses tick delta 0
        assert_eq!(segment_properties(&d, 0.0, 0, 1.0), [20.0, 74.0, 0.0]);
    }
}
