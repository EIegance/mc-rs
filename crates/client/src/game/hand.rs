//! The first-person view of the body (D176): `GameRenderer.renderItemInHand` with `ItemInHandRenderer.renderHand` for every item
//! (a block as the 3D block, a flat item with the 1/16 extrusion, the empty hand's arm, a filled map in both hands), the swing and
//! equip animations, eating / drinking, the bow drawn, a sword blocking; `applyHurtCam`; `renderScreenEffects` (on fire, in a wall,
//! under water); and the body's `swingArm`.

use super::*;
use crate::equipment_render::{item_in_hand, wielded};
use crate::rod_fix::{self, Mat};
use mc_core::math_helper::{cos, sin};

/// `UseAction` of an item (`getUseAction`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum UseAction {
    None,
    Eat,
    Drink,
    Block,
    Bow,
}

/// `ItemStack.getUseAction()`: food eats; the milk bucket and every potion drink; swords block; the bow draws.
pub(super) fn use_action(stack: &ItemStack) -> UseAction {
    if mc_core::world::mining::food(stack.id).is_some() {
        return UseAction::Eat;
    }
    match stack.id {
        335 | 373 => UseAction::Drink,
        267 | 268 | 272 | 276 | 283 => UseAction::Block,
        261 => UseAction::Bow,
        _ => UseAction::None,
    }
}

/// `ItemStack.getUseDuration()`: 32 for food, milk and potions, 72000 for the bow and the swords, else 0.
pub(super) fn use_duration(stack: &ItemStack) -> i32 {
    match use_action(stack) {
        UseAction::Eat | UseAction::Drink => 32,
        UseAction::Block | UseAction::Bow => 72000,
        UseAction::None => 0,
    }
}

/// What `ItemInHandRenderer.renderHand` reads: `(swing, use_timer, invisible, pitch, yaw, eased_pitch, eased_yaw)`.
type HandInputs = (f32, i32, bool, f32, f32, f32, f32);

/// The numbers of the hand pass's matrix chain up to a held fishing rod (`rod_fix`): `GameRenderer.renderItemInHand`'s hurt tilt and view
/// bobbing, then `ItemInHandRenderer.renderHand`'s lag and the held item's swing, equip and scale.
#[derive(Clone, Copy, Debug)]
pub(super) struct RodHand {
    pub hurt: Option<HurtCam>,
    /// `applyViewBobbing`'s walk phase (`-(walkDistance + ..)`), bob and tilt at `partial`; None with the option off (or no body).
    pub bobbing: Option<(f32, f32, f32)>,
    /// The player's current pitch and yaw and the eased ones at `partial` (the hand lags the head by a tenth of the difference).
    pub pitch: f32,
    pub yaw: f32,
    pub eased_pitch: f32,
    pub eased_yaw: f32,
    /// `getAttackAnimationProgress(tickDelta)`, the equip height at `partial`, the item use timer.
    pub swing: f32,
    pub height: f32,
    pub use_timer: i32,
}

/// The hand pass's model-view matrix at the held fishing rod, where `item_in_hand` starts (`renderHand` for a rod: no use action, the
/// 180 degree turn of `isFlippedWhenWielded`). The same calls `render_hand` makes, on the CPU.
pub(super) fn rod_hand_matrix(h: &RodHand) -> Mat {
    let pi = std::f32::consts::PI;
    let mut m = rod_fix::IDENTITY;
    // applyHurtCam
    if let Some(cam) = h.hurt {
        if let Some(roll) = cam.death_roll {
            m = rod_fix::rotate(&m, roll, 0.0, 0.0, 1.0);
        }
        if let Some((dir, tilt)) = cam.tilt {
            m = rod_fix::rotate(&m, -dir, 0.0, 1.0, 0.0);
            m = rod_fix::rotate(&m, tilt, 0.0, 0.0, 1.0);
            m = rod_fix::rotate(&m, dir, 0.0, 1.0, 0.0);
        }
    }
    // applyViewBobbing
    if let Some((var4, var5, var6)) = h.bobbing {
        m = rod_fix::translate(&m, sin(var4 * pi) * var5 * 0.5, -(cos(var4 * pi) * var5).abs(), 0.0);
        m = rod_fix::rotate(&m, sin(var4 * pi) * var5 * 3.0, 0.0, 0.0, 1.0);
        m = rod_fix::rotate(&m, (cos(var4 * pi - 0.2) * var5).abs() * 5.0, 1.0, 0.0, 0.0);
        m = rod_fix::rotate(&m, var6, 1.0, 0.0, 0.0);
    }
    // renderHand: the lag, then the item
    m = rod_fix::rotate(&m, (h.pitch - h.eased_pitch) * 0.1, 1.0, 0.0, 0.0);
    m = rod_fix::rotate(&m, (h.yaw - h.eased_yaw) * 0.1, 0.0, 1.0, 0.0);
    let var22 = 0.8f32;
    // (a rod has no use action: with the timer running neither the eating nor the swing translation applies)
    if h.use_timer <= 0 {
        let var35 = sin(h.swing * pi);
        let var43 = sin(sqrt(h.swing) * pi);
        m = rod_fix::translate(&m, -var43 * 0.4, sin(sqrt(h.swing) * pi * 2.0) * 0.2, -var35 * 0.2);
    }
    m = rod_fix::translate(&m, 0.7 * var22, -0.65 * var22 - (1.0 - h.height) * 0.6, -0.9 * var22);
    m = rod_fix::rotate(&m, 45.0, 0.0, 1.0, 0.0);
    let var37 = sin(h.swing * h.swing * pi);
    let var45 = sin(sqrt(h.swing) * pi);
    m = rod_fix::rotate(&m, -var37 * 20.0, 0.0, 1.0, 0.0);
    m = rod_fix::rotate(&m, -var45 * 20.0, 0.0, 0.0, 1.0);
    m = rod_fix::rotate(&m, -var45 * 80.0, 1.0, 0.0, 0.0);
    let var54 = 0.4f32;
    m = rod_fix::scale(&m, var54, var54, var54);
    rod_fix::rotate(&m, 180.0, 0.0, 1.0, 0.0)
}

/// The rod's tip as a point of the hand pass's view space, as a point of the world pass's (`hand_fov` and `fov` as `renderItemInHand` and
/// `renderWorld` project): the same place on the screen and the same depth.
pub(super) fn rod_tip_in_world_view(eye: [f64; 3], hand_fov: f32, fov: f32) -> [f64; 3] {
    rod_fix::hand_to_world_view(eye, hand_fov, fov)
}

/// `MC_ROD_FIX_CHECK`: compares the CPU chain with the GL matrix at the held rod, once per frame, and prints the difference.
fn rod_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MC_ROD_FIX_CHECK").is_some())
}

/// `MathHelper.sqrt(float)`.
fn sqrt(x: f32) -> f32 {
    (x as f64).sqrt() as f32
}

/// `LivingEntity.swingArm()`: a swing starts unless one is past its first half.
pub(super) fn start_swing(b: &mut PlayerEntity) {
    if !b.arm_swinging || b.arm_swinging_ticks >= b.living.arm_swing_duration() / 2 || b.arm_swinging_ticks < 0 {
        b.arm_swinging_ticks = -1;
        b.arm_swinging = true;
    }
}

/// What `GameRenderer.applyHurtCam` turns the view by: the roll of a dying player, and after a hit the yaw of the push and the
/// tilt about the view axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct HurtCam {
    pub death_roll: Option<f32>,
    /// (`damagedSwingDir`, the tilt in degrees)
    pub tilt: Option<(f32, f32)>,
}

/// `applyHurtCam`'s numbers for a living entity at `partial`.
pub(super) fn hurt_cam(l: &mc_core::entity::LivingBase, partial: f32) -> HurtCam {
    hurt_cam_of(l.damaged_timer, l.damaged_time, l.damaged_swing_dir, l.health, l.death_ticks, partial)
}

/// `applyHurtCam` from the fields it reads: `damagedTimer`, `damagedTime`, `damagedSwingDir`, the health and `deathTicks`.
pub(super) fn hurt_cam_of(damaged_timer: i32, damaged_time: i32, swing_dir: f32, health: f32, death_ticks: i32, partial: f32) -> HurtCam {
    let mut var3 = damaged_timer as f32 - partial;
    let death_roll = (health <= 0.0).then(|| {
        let var4 = death_ticks as f32 + partial;
        40.0 - 8000.0 / (var4 + 200.0)
    });
    // (`!(x < 0)`: true for NaN too, a hurt time of 0 divides 0 by 0 and the sine table reads index 0)
    let tilt = if !matches!(var3.partial_cmp(&0.0), Some(std::cmp::Ordering::Less)) {
        var3 /= damaged_time as f32;
        var3 = sin(var3 * var3 * var3 * var3 * std::f32::consts::PI);
        Some((swing_dir, -var3 * 14.0))
    } else {
        None
    };
    HurtCam { death_roll, tilt }
}

/// `Entity.isInWall()` of a player (width `width`) whose `y` is `eyes` (`getEyeHeight()` of a player is 0.12): one of the 8 points
/// round its eyes is in a solid block.
pub(super) fn in_wall(width: f32, eyes: (f64, f64, f64), solid: impl Fn(i32, i32, i32) -> bool) -> bool {
    for k in 0..8 {
        let ox = ((k % 2) as f32 - 0.5) * width * 0.8;
        let oy = (((k >> 1) % 2) as f32 - 0.5) * 0.1;
        let oz = (((k >> 2) % 2) as f32 - 0.5) * width * 0.8;
        let (x, y, z) = ((eyes.0 + ox as f64).floor() as i32, (eyes.1 + 0.12f32 as f64 + oy as f64).floor() as i32, (eyes.2 + oz as f64).floor() as i32);
        if solid(x, y, z) {
            return true;
        }
    }
    false
}

/// `Entity.isSubmergedIn(WATER)` of a player whose `y` is `eyes`: the cell at `y + 0.12` holds water and the eyes are below its
/// surface (`height_loss(meta) - 1/9` down from the top of the cell).
pub(super) fn submerged_in_water(eyes: (f64, f64, f64), block_at: impl Fn(i32, i32, i32) -> (i32, i32)) -> bool {
    let eye = eyes.1 + 0.12f32 as f64;
    let (x, y, z) = (eyes.0.floor() as i32, eye.floor() as i32, eyes.2.floor() as i32);
    let (id, meta) = block_at(x, y, z);
    if matches!(id, 8 | 9) {
        let loss = crate::block_renderer::height_loss(meta) - 0.11111111;
        let top = (y + 1) as f32 - loss;
        eye < top as f64
    } else {
        false
    }
}

impl Game {
    /// `LivingEntity.swingArm()` of the body: a swing starts unless one is past its first half.
    pub(super) fn swing_arm(&mut self) {
        if let Some(b) = self.body.as_mut() {
            start_swing(b);
        }
        // LocalClientPlayerEntity.swingArm: the swing is also sent
        if let Some(r) = self.remote.as_mut() {
            r.net.send_swing();
        }
    }

    /// The numbers of `applyHurtCam` for the body, or for a scene's pinned fields of a living player (None: no hurt camera).
    fn hurt_cam_now(&self, partial: f32) -> Option<HurtCam> {
        match (self.body.as_ref(), self.scene_hand.and_then(|h| h.hurt)) {
            (Some(b), _) => Some(hurt_cam(&b.living, partial)),
            // a scene: the pinned fields of a living player
            (None, Some((timer, time, dir))) => Some(hurt_cam_of(timer, time, dir, 20.0, 0, partial)),
            (None, None) => None,
        }
    }

    /// The chain's numbers of the held rod at `partial` (`rod_fix`); None when the hand pass would not draw a hand (a viewed scene
    /// without a body, a sleeper, the third person view) or the item in hand is not a fishing rod.
    fn rod_hand(&self, ctx: &Ctx, partial: f32) -> Option<RodHand> {
        if (self.body.is_none() && self.world.is_some()) || self.sleeping() || self.perspective != 0 {
            return None;
        }
        self.hand.item.as_ref().filter(|s| s.id == 346)?;
        let (swing, use_timer, _, _, _, eased_pitch, eased_yaw) = self.hand_inputs(partial)?;
        let bobbing = (ctx.options.view_bobbing && self.body.is_some()).then(|| {
            let b = self.body.as_ref().expect("checked");
            let var3 = b.base.walk_distance - self.last_walk_distance;
            (-(b.base.walk_distance + var3 * partial), b.last_bob + (b.bob - b.last_bob) * partial, b.living.last_tilt + (b.living.tilt - b.living.last_tilt) * partial)
        });
        Some(RodHand {
            hurt: self.hurt_cam_now(partial),
            bobbing,
            pitch: self.pitch,
            yaw: self.yaw,
            eased_pitch,
            eased_yaw,
            swing,
            height: self.hand.last_height + (self.hand.height - self.hand.last_height) * partial,
            use_timer,
        })
    }

    /// `rod_fix`: the tip of the rod in the first person hand, as a point of the world pass's view space (the hand's own projection
    /// carried into the world's: the same place on the screen and the same depth). None when no rod is drawn in the hand.
    pub(super) fn first_person_rod_tip(&self, ctx: &Ctx, partial: f32, fov: f32, hand_fov: f32) -> Option<[f64; 3]> {
        let h = self.rod_hand(ctx, partial)?;
        let eye = rod_fix::point(&rod_hand_matrix(&h), rod_fix::item_tip(rod_fix::ROD)?);
        if rod_check() {
            // (the tip's place on the screen, to compare with the picture)
            let px = |p: [f64; 3]| {
                let f = 1.0 / (hand_fov as f64 * std::f64::consts::PI / 360.0).tan();
                let a = ctx.display_width as f64 / ctx.display_height.max(1) as f64;
                ((p[0] * f / a / -p[2] + 1.0) * 0.5 * ctx.display_width as f64, (1.0 - (p[1] * f / -p[2] + 1.0) * 0.5) * ctx.display_height as f64)
            };
            eprintln!("[rod-fix] tip eye {eye:?} px {:?} fov {fov} hand {hand_fov} origin px {:?}", px(eye), px(rod_fix::point(&rod_hand_matrix(&h), [0.0, 0.0, 0.0])));
        }
        Some(rod_tip_in_world_view(eye, hand_fov, fov))
    }

    /// `MC_ROD_FIX_CHECK`: the GL matrix at the rod against the CPU chain `rod_fix` uses for the tip.
    fn check_rod_hand_matrix(&self, ctx: &Ctx, partial: f32) {
        let Some(h) = self.rod_hand(ctx, partial) else { return };
        let cpu = rod_hand_matrix(&h);
        let (_, gl_mv) = crate::cam_matrix::read_gl();
        let worst = (0..16).map(|i| (cpu[i] - gl_mv[i] as f64).abs()).fold(0.0, f64::max);
        eprintln!("[rod-fix] hand matrix: CPU chain vs GL, largest difference {worst:e}");
    }

    /// `GameRenderer.applyHurtCam(tickDelta)`: the roll of a dying player and the tilt after a hit, away from where it came from.
    pub(super) fn apply_hurt_cam(&self, partial: f32) {
        let Some(cam) = self.hurt_cam_now(partial) else { return };
        if let Some(roll) = cam.death_roll {
            crate::cam_matrix::rotatef(roll, 0.0, 0.0, 1.0);
        }
        if let Some((dir, tilt)) = cam.tilt {
            crate::cam_matrix::rotatef(-dir, 0.0, 1.0, 0.0);
            crate::cam_matrix::rotatef(tilt, 0.0, 0.0, 1.0);
            crate::cam_matrix::rotatef(dir, 0.0, 1.0, 0.0);
        }
    }

    /// `GameRenderer.transformCamera` after the bobbing: the eye 0.1 in front of the origin and the rotations - or, for a sleeping
    /// player, the view from the pillow (turned to the bed's direction, the head's yaw and pitch reversed).
    pub(super) fn transform_camera(&self, third_person: Option<f64>, partial: f32) {
        let sleeping = self.sleeping();
        // (the angles are drawn between the last tick's and the current ones: `lastYaw + (yaw - lastYaw) * tickDelta`, the mouse
        // having turned `yaw` since the tick)
        let lerp_yaw = self.last_yaw + (self.yaw - self.last_yaw) * partial;
        let lerp_pitch = self.last_pitch + (self.pitch - self.last_pitch) * partial;
        // (ORBIT-CAM, not vanilla: the orbit's own angles, and its pan turns the view about the camera)
        let orbit = self.orbit.as_ref();
        let (lerp_yaw, lerp_pitch) = orbit.map_or((lerp_yaw, lerp_pitch), |o| o.angles());
        // (a scene's sleeper has the eyes 0.2 up, as `trySleep` leaves it)
        let mut var3 = if sleeping { self.body.as_ref().map_or(0.2, |b| b.base.eye_height) - 1.62 } else { 0.0 };
        if sleeping {
            var3 += 1.0;
            crate::cam_matrix::translatef(0.0, 0.3, 0.0);
            let (x, y, z) = (self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32);
            if let Some((26, meta)) = self.chunk_at(x >> 4, z >> 4).filter(|_| self.y_in_world(y)).map(|c| (c.get_block(x & 15, y, z & 15), c.get_metadata(x & 15, y, z & 15))) {
                crate::cam_matrix::rotatef((meta & 3) as f32 * 90.0, 0.0, 1.0, 0.0);
            }
            crate::cam_matrix::rotatef(lerp_yaw + 180.0, 0.0, -1.0, 0.0);
            crate::cam_matrix::rotatef(lerp_pitch, -1.0, 0.0, 0.0);
        } else if let Some(dist) = third_person {
            // options.perspective > 0: back by thirdPersonDistance (the walls cut it); 2 looks back at the player
            let pitch = orbit.map_or(self.pitch, |o| o.angles().1);
            let var33 = if self.perspective == 2 { pitch + 180.0 } else { pitch };
            if self.perspective == 2 {
                crate::cam_matrix::rotatef(180.0, 0.0, 1.0, 0.0);
            }
            if let Some(o) = orbit {
                let (pan_yaw, pan_pitch) = o.pan();
                crate::cam_matrix::rotatef(pan_pitch, 1.0, 0.0, 0.0);
                crate::cam_matrix::rotatef(pan_yaw, 0.0, 1.0, 0.0);
            }
            crate::cam_matrix::rotatef(pitch - var33, 1.0, 0.0, 0.0);
            crate::cam_matrix::translatef(0.0, 0.0, (-dist) as f32);
            crate::cam_matrix::rotatef(var33 - pitch, 1.0, 0.0, 0.0);
        } else {
            crate::cam_matrix::translatef(0.0, 0.0, -0.1);
        }
        crate::cam_matrix::rotatef(lerp_pitch, 1.0, 0.0, 0.0);
        crate::cam_matrix::rotatef(lerp_yaw + 180.0, 0.0, 1.0, 0.0);
        crate::cam_matrix::translatef(0.0, var3, 0.0);
    }

    /// `GameRenderer.renderItemInHand(tickDelta)`: the depth cleared, the hand's own projection, the hurt tilt and the bobbing,
    /// the hand itself, then the screen effects.
    pub(super) fn render_item_in_hand(&mut self, ctx: &mut Ctx, partial: f32, fov: f32, far: f32) {
        let _tag = render_gl::emu_tag::Scope::new(render_gl::emu_tag::Tag::Hand);
        // (a viewed scene has no body: only the screen effects, and the hand of a `hand=` scene)
        if self.body.is_none() && self.world.is_some() {
            return;
        }
        let sleeping = self.sleeping();
        unsafe {
            gl::Clear(gl::DEPTH_BUFFER_BIT);
            gl::MatrixMode(gl::PROJECTION);
            gl::PushMatrix();
            gl::LoadIdentity();
            glu_perspective(fov, ctx.display_width as f32 / ctx.display_height.max(1) as f32, 0.05, far * 2.0);
            gl::MatrixMode(gl::MODELVIEW);
            gl::PushMatrix();
            gl::LoadIdentity();
            gl::PushMatrix();
        }
        self.apply_hurt_cam(partial);
        if ctx.options.view_bobbing {
            self.apply_view_bobbing(partial);
        }
        if !sleeping && self.perspective == 0 && !self.is_spectator() && (!self.hide_gui || self.scene_hand.is_some_and(|h| h.item.is_some())) {
            self.render_hand(ctx, partial);
        }
        unsafe { gl::PopMatrix() };
        if !sleeping && self.perspective == 0 {
            self.render_screen_effects(ctx, partial);
        }
        unsafe {
            gl::PopMatrix();
            gl::MatrixMode(gl::PROJECTION);
            gl::PopMatrix();
            gl::MatrixMode(gl::MODELVIEW);
        }
    }

    /// The numbers `renderHand` starts from: the swing, the item use timer, whether the body is invisible, the pitch and the yaw at
    /// `partial`, and the eased pitch and yaw (the hand lags the head). None for a viewed scene without a hand.
    fn hand_inputs(&self, partial: f32) -> Option<HandInputs> {
        Some(match (self.body.as_ref(), self.scene_hand.as_ref()) {
            (Some(b), _) => {
                let (last, cur) = (b.living.last_attack_animation_progress, b.living.attack_animation_progress);
                let mut diff = cur - last;
                if diff < 0.0 {
                    diff += 1.0;
                }
                (
                    // getAttackAnimationProgress(tickDelta)
                    last + diff * partial,
                    b.item_use_timer,
                    b.base.invisible,
                    self.last_pitch + (self.pitch - self.last_pitch) * partial,
                    self.last_yaw + (self.yaw - self.last_yaw) * partial,
                    self.last_eased_pitch + (self.eased_pitch - self.last_eased_pitch) * partial,
                    self.last_eased_yaw + (self.eased_yaw - self.last_eased_yaw) * partial,
                )
            }
            // a scene: the pinned swing, nothing in use, the angles still
            (None, Some(h)) => (
                h.swing,
                h.use_timer,
                false,
                self.last_pitch + (self.pitch - self.last_pitch) * partial,
                self.last_yaw + (self.yaw - self.last_yaw) * partial,
                self.pitch,
                self.yaw,
            ),
            (None, None) => return None,
        })
    }

    /// `ItemInHandRenderer.renderHand(tickDelta)`.
    fn render_hand(&mut self, ctx: &mut Ctx, partial: f32) {
        let stack = self.hand.item.clone();
        let Some((swing, use_timer, invisible, var4, yaw, eased_pitch, eased_yaw)) = self.hand_inputs(partial) else { return };
        let var2 = self.hand.last_height + (self.hand.height - self.hand.last_height) * partial;
        let pi = std::f32::consts::PI;
        self.lightmap.enable();
        unsafe {
            gl::PushMatrix();
            gl::Rotatef(var4, 1.0, 0.0, 0.0);
            gl::Rotatef(yaw, 0.0, 1.0, 0.0);
        }
        lighting::turn_on();
        unsafe {
            gl::PopMatrix();
            gl::Rotatef((self.pitch - eased_pitch) * 0.1, 1.0, 0.0, 0.0);
            gl::Rotatef((self.yaw - eased_yaw) * 0.1, 0.0, 1.0, 0.0);
        }
        let level = self.light_color(self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32);
        // (GFXFIX-3: the hand is lit by the dynamic lights at the eye, its own torch included)
        let level = crate::dyn_lights::raise(level, [self.pos.0, self.pos.1, self.pos.2]);
        render_gl::set_lightmap_coords((level % 65536) as f32, (level / 65536) as f32);
        let var9 = 1.0f32;
        let gui = stack.as_ref().and_then(crate::item_render::gui);
        match &stack {
            Some(s) => {
                let tint = crate::item_render::color_tint(s, 0);
                let (r, g, bl) = ((tint >> 16 & 0xFF) as f32 / 255.0, (tint >> 8 & 0xFF) as f32 / 255.0, (tint & 0xFF) as f32 / 255.0);
                let _ = s;
                unsafe { gl::Color4f(var9 * r, var9 * g, var9 * bl, 1.0) };
            }
            None => unsafe { gl::Color4f(var9, var9, var9, 1.0) },
        }
        if let Some(s) = stack.as_ref().filter(|s| s.id == mc_core::world::maps::FILLED_MAP) {
            let pose = crate::map_render::HandPose { height: var2, pitch: var4, swing };
            let data = self.world.as_ref().and_then(|w| w.maps.get(&s.metadata));
            crate::map_render::render_held_map(ctx, &pose, s.metadata, data);
        } else if let Some(s) = stack.as_ref() {
            let var22 = 0.8f32;
            let action = use_action(s);
            unsafe {
                gl::PushMatrix();
                if use_timer > 0 {
                    if action == UseAction::Eat || action == UseAction::Drink {
                        let var36 = use_timer as f32 - partial + 1.0;
                        let var44 = 1.0 - var36 / use_duration(s) as f32;
                        let mut var14 = 1.0 - var44;
                        var14 = var14 * var14 * var14;
                        var14 = var14 * var14 * var14;
                        var14 = var14 * var14 * var14;
                        let var15 = 1.0 - var14;
                        let bob = (cos(var36 / 4.0 * pi) * 0.1).abs() * if var44 as f64 > 0.2 { 1.0 } else { 0.0 };
                        gl::Translatef(0.0, bob, 0.0);
                        gl::Translatef(var15 * 0.6, -var15 * 0.5, 0.0);
                        gl::Rotatef(var15 * 90.0, 0.0, 1.0, 0.0);
                        gl::Rotatef(var15 * 10.0, 1.0, 0.0, 0.0);
                        gl::Rotatef(var15 * 30.0, 0.0, 0.0, 1.0);
                    }
                } else {
                    let var35 = sin(swing * pi);
                    let var43 = sin(sqrt(swing) * pi);
                    gl::Translatef(-var43 * 0.4, sin(sqrt(swing) * pi * 2.0) * 0.2, -var35 * 0.2);
                }
                gl::Translatef(0.7 * var22, -0.65 * var22 - (1.0 - var2) * 0.6, -0.9 * var22);
                gl::Rotatef(45.0, 0.0, 1.0, 0.0);
                gl::Enable(RESCALE_NORMAL);
                let var37 = sin(swing * swing * pi);
                let var45 = sin(sqrt(swing) * pi);
                gl::Rotatef(-var37 * 20.0, 0.0, 1.0, 0.0);
                gl::Rotatef(-var45 * 20.0, 0.0, 0.0, 1.0);
                gl::Rotatef(-var45 * 80.0, 1.0, 0.0, 0.0);
                let var54 = 0.4f32;
                gl::Scalef(var54, var54, var54);
                if use_timer > 0 {
                    if action == UseAction::Block {
                        gl::Translatef(-0.5, 0.2, 0.0);
                        gl::Rotatef(30.0, 0.0, 1.0, 0.0);
                        gl::Rotatef(-80.0, 1.0, 0.0, 0.0);
                        gl::Rotatef(60.0, 0.0, 1.0, 0.0);
                    } else if action == UseAction::Bow {
                        gl::Rotatef(-18.0, 0.0, 0.0, 1.0);
                        gl::Rotatef(-12.0, 0.0, 1.0, 0.0);
                        gl::Rotatef(-8.0, 1.0, 0.0, 0.0);
                        gl::Translatef(-0.9, 0.2, 0.0);
                        let var16 = use_duration(s) as f32 - (use_timer as f32 - partial + 1.0);
                        let var17 = var16 / 20.0;
                        let mut var67 = (var17 * var17 + var17 * 2.0) / 3.0;
                        if var67 > 1.0 {
                            var67 = 1.0;
                        }
                        if var67 > 0.1 {
                            gl::Translatef(0.0, sin((var16 - 0.1) * 1.3) * 0.01 * (var67 - 0.1), 0.0);
                        }
                        gl::Translatef(0.0, 0.0, var67 * 0.1);
                        gl::Rotatef(-335.0, 0.0, 0.0, 1.0);
                        gl::Rotatef(-50.0, 0.0, 1.0, 0.0);
                        gl::Translatef(0.0, 0.5, 0.0);
                        let var18 = 1.0 + var67 * 0.2;
                        gl::Scalef(1.0, 1.0, var18);
                        gl::Translatef(0.0, -0.5, 0.0);
                        gl::Rotatef(50.0, 0.0, 1.0, 0.0);
                        gl::Rotatef(335.0, 0.0, 0.0, 1.0);
                    }
                }
                if wielded(s.id).1 {
                    gl::Rotatef(180.0, 0.0, 1.0, 0.0);
                }
            }
            if s.id == 346 && rod_check() {
                self.check_rod_hand_matrix(ctx, partial);
            }
            // PlayerEntity.getItemSprite: the rod with a bobber out is the cast one; an item in use that is the bow is its pulled sprite
            let cast = s.id == 346 && self.body.as_ref().map_or_else(|| self.scene_hand.is_some_and(|h| h.cast), |b| b.fish_hook.is_some());
            let bow_sprite = if cast {
                Some("fishing_rod_cast")
            } else if s.id == 261 && use_timer > 0 {
                let used = 72000 - use_timer;
                if used >= 18 {
                    Some("bow_pulling_2")
                } else if used > 13 {
                    Some("bow_pulling_1")
                } else if used > 0 {
                    Some("bow_pulling_0")
                } else {
                    None
                }
            } else {
                None
            };
            let layered = gui.is_some_and(|g| g.layered);
            if layered {
                item_in_hand(ctx, s, 0, bow_sprite);
                let tint = crate::item_render::color_tint(s, 1);
                let (r, g, bl) = ((tint >> 16 & 0xFF) as f32 / 255.0, (tint >> 8 & 0xFF) as f32 / 255.0, (tint & 0xFF) as f32 / 255.0);
                unsafe { gl::Color4f(var9 * r, var9 * g, var9 * bl, 1.0) };
                item_in_hand(ctx, s, 1, None);
            } else {
                item_in_hand(ctx, s, 0, bow_sprite);
            }
            unsafe { gl::PopMatrix() };
        } else if !invisible {
            let var23 = 0.8f32;
            unsafe {
                gl::PushMatrix();
                let var38 = sin(swing * pi);
                let var46 = sin(sqrt(swing) * pi);
                gl::Translatef(-var46 * 0.3, sin(sqrt(swing) * pi * 2.0) * 0.4, -var38 * 0.4);
                gl::Translatef(0.8 * var23, -0.75 * var23 - (1.0 - var2) * 0.6, -0.9 * var23);
                gl::Rotatef(45.0, 0.0, 1.0, 0.0);
                gl::Enable(RESCALE_NORMAL);
                let var39 = sin(swing * swing * pi);
                let var46 = sin(sqrt(swing) * pi);
                gl::Rotatef(var46 * 70.0, 0.0, 1.0, 0.0);
                gl::Rotatef(-var39 * 20.0, 0.0, 0.0, 1.0);
            }
            crate::entity_render::bind_local_skin(ctx);
            unsafe {
                gl::Translatef(-1.0, 3.6, 3.5);
                gl::Rotatef(120.0, 0.0, 0.0, 1.0);
                gl::Rotatef(200.0, 1.0, 0.0, 0.0);
                gl::Rotatef(-135.0, 0.0, 1.0, 0.0);
                gl::Scalef(1.0, 1.0, 1.0);
                gl::Translatef(5.6, 0.0, 0.0);
                gl::Scalef(1.0, 1.0, 1.0);
            }
            crate::entity_render::render_right_arm(ctx);
            unsafe { gl::PopMatrix() };
        }
        unsafe { gl::Disable(RESCALE_NORMAL) };
        lighting::turn_off();
        render_gl::LightMapTexture::disable();
        unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
    }

    /// `Entity.isOnFire()` of the body.
    pub(super) fn body_on_fire(&self) -> bool {
        self.body.as_ref().map_or_else(|| self.scene_hand.is_some_and(|h| h.fire), |b| !b.base.immune_to_fire && (b.base.on_fire_timer > 0 || b.base.fire_flag))
    }

    /// `Entity.isInWall()` of the body (the client's `y` is the eyes; `getEyeHeight()` of a player is 0.12).
    pub(super) fn body_in_wall(&self) -> bool {
        // (a scene's player is the oracle's: 0.6 wide, no body to read)
        let (width, sleeping) = self.body.as_ref().map_or((0.6, false), |b| (b.base.width, b.living.sleeping));
        // (SPECTATOR: a body that goes through blocks has no view of the inside of one: no dark overlay)
        let no_clip = self.body.as_ref().is_some_and(|b| b.base.no_clip);
        !sleeping && !no_clip && in_wall(width, self.pos, |x, y, z| self.solid_at(x, y, z))
    }

    /// `World.isSolidBlock(x, y, z)` of the loaded chunks.
    fn solid_at(&self, x: i32, y: i32, z: i32) -> bool {
        self.block_at(x, y, z).0 > 0 && block::is_solid(self.block_at(x, y, z).0)
    }

    /// The block id and metadata of a cell (air outside the world and in unloaded chunks).
    pub(super) fn block_at(&self, x: i32, y: i32, z: i32) -> (i32, i32) {
        if !self.y_in_world(y) {
            return (0, 0);
        }
        self.chunk_at(x >> 4, z >> 4).map_or((0, 0), |c| (c.get_block(x & 15, y, z & 15), c.get_metadata(x & 15, y, z & 15)))
    }

    /// `ItemInHandRenderer.renderScreenEffects(tickDelta)`.
    fn render_screen_effects(&mut self, ctx: &mut Ctx, _partial: f32) {
        unsafe { gl::Disable(gl::ALPHA_TEST) };
        if self.body_on_fire() {
            self.render_on_fire_effect(ctx);
        }
        if self.body_in_wall() {
            let (x, y, z) = (self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32);
            let mut id = self.block_at(x, y, z).0;
            if !self.solid_at(x, y, z) {
                let (w, h) = self.body.as_ref().map_or((0.6, 1.8), |b| (b.base.width, b.base.height));
                for k in 0..8 {
                    let ox = ((k % 2) as f32 - 0.5) * w * 0.9;
                    let oy = (((k >> 1) % 2) as f32 - 0.5) * h * 0.2;
                    let oz = (((k >> 2) % 2) as f32 - 0.5) * w * 0.9;
                    let (cx, cy, cz) = ((x as f32 + ox).floor() as i32, (y as f32 + oy).floor() as i32, (z as f32 + oz).floor() as i32);
                    if self.solid_at(cx, cy, cz) {
                        id = self.block_at(cx, cy, cz).0;
                    }
                }
            }
            if block::by_id(id).is_some() {
                self.render_in_wall_effect(ctx, id);
            }
        }
        // (a viewed scene has no world to read the brightness from: no overlay there)
        if self.submerged_in_water() {
            self.render_in_water_effect(ctx);
        }
        unsafe { gl::Enable(gl::ALPHA_TEST) };
    }

    /// `renderInWallEffect(tickDelta, sprite)`: the block's side sprite (`getSprite(2)`) dark across the screen.
    fn render_in_wall_effect(&mut self, ctx: &mut Ctx, id: i32) {
        let name = crate::backport_blocks::render(id).and_then(|b| b.sprite(2, 0));
        let s = self.atlas.sprite(name.unwrap_or("missingno"));
        let (u0, u1, v0, v1) = (s.u_min() as f64, s.u_max() as f64, s.v_min() as f64, s.v_max() as f64);
        crate::anim_lazy::use_gl_name(&s.name);
        unsafe {
            gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id());
            gl::Color4f(0.1, 0.1, 0.1, 0.5);
            gl::PushMatrix();
        }
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(-1.0, -1.0, -0.5, u1, v1);
        t.vertex_uv(1.0, -1.0, -0.5, u0, v1);
        t.vertex_uv(1.0, 1.0, -0.5, u0, v0);
        t.vertex_uv(-1.0, 1.0, -0.5, u1, v0);
        t.end();
        unsafe {
            gl::PopMatrix();
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
        }
    }

    /// `renderInWaterEffect(tickDelta)`: the underwater texture, scrolling with the head, in the brightness at the eyes.
    fn render_in_water_effect(&mut self, ctx: &mut Ctx) {
        ctx.bind("textures/misc/underwater.png");
        let var3 = self.camera_brightness();
        unsafe {
            gl::Color4f(var3, var3, var3, 0.5);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
            gl::PushMatrix();
        }
        let var4 = 4.0f32;
        let var10 = -self.yaw / 64.0;
        let var11 = self.pitch / 64.0;
        let f = |v: f32| v as f64;
        let t = &mut ctx.tess;
        t.begin();
        t.vertex_uv(-1.0, -1.0, -0.5, f(var4 + var10), f(var4 + var11));
        t.vertex_uv(1.0, -1.0, -0.5, f(0.0 + var10), f(var4 + var11));
        t.vertex_uv(1.0, 1.0, -0.5, f(0.0 + var10), f(0.0 + var11));
        t.vertex_uv(-1.0, 1.0, -0.5, f(var4 + var10), f(0.0 + var11));
        t.end();
        unsafe {
            gl::PopMatrix();
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::BLEND);
        }
    }

    /// `renderOnFireEffect(tickDelta)`: two flames of the fire block's second sprite at the edges of the view.
    fn render_on_fire_effect(&mut self, ctx: &mut Ctx) {
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 0.9);
            gl::Enable(gl::BLEND);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);
        }
        let s = self.atlas.sprite("fire_layer_1");
        let (u0, u1, v0, v1) = (s.u_min() as f64, s.u_max() as f64, s.v_min() as f64, s.v_max() as f64);
        crate::anim_lazy::use_gl_name(&s.name);
        let var3 = 1.0f32;
        for k in 0..2 {
            let side = (k * 2 - 1) as f32;
            unsafe {
                gl::PushMatrix();
                gl::BindTexture(gl::TEXTURE_2D, self.renderer.atlas_id());
                gl::Translatef(-side * 0.24, -0.3, 0.0);
                gl::Rotatef(side * 10.0, 0.0, 1.0, 0.0);
            }
            let var10 = ((0.0 - var3) / 2.0) as f64;
            let var11 = var10 + var3 as f64;
            let var12 = (0.0 - var3 / 2.0) as f64;
            let var13 = var12 + var3 as f64;
            let t = &mut ctx.tess;
            t.begin();
            t.vertex_uv(var10, var12, -0.5, u1, v1);
            t.vertex_uv(var11, var12, -0.5, u0, v1);
            t.vertex_uv(var11, var13, -0.5, u0, v0);
            t.vertex_uv(var10, var13, -0.5, u1, v0);
            t.end();
            unsafe { gl::PopMatrix() };
        }
        unsafe {
            gl::Color4f(1.0, 1.0, 1.0, 1.0);
            gl::Disable(gl::BLEND);
        }
    }

    /// `isSubmergedIn(Material.WATER)` of the body.
    pub(super) fn submerged_in_water(&self) -> bool {
        submerged_in_water(self.pos, |x, y, z| self.block_at(x, y, z))
    }

    /// The body is asleep in a bed.
    pub(super) fn sleeping(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.living.sleeping) || self.scene_hand.is_some_and(|h| h.sleep.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survival;
    use mc_core::chunk::Chunk;

    /// A hand at rest: no hurt tilt, no bobbing, the head still, the rod fully raised, no swing.
    fn rod_rest() -> RodHand {
        RodHand { hurt: None, bobbing: None, pitch: 0.0, yaw: 0.0, eased_pitch: 0.0, eased_yaw: 0.0, swing: 0.0, height: 1.0, use_timer: 0 }
    }

    fn rod_tip(h: &RodHand) -> [f64; 3] {
        rod_fix::point(&rod_hand_matrix(h), rod_fix::item_tip(rod_fix::ROD).expect("the rod has a tip"))
    }

    #[test]
    fn the_rod_tip_of_a_hand_at_rest_is_to_the_right_and_ahead_of_the_eye() {
        // by hand: the tip (-0.402, 1.362, 0.406) turned 180 degrees about y, scaled 0.4, turned 45 degrees about y, then moved by
        // (0.56, -0.52, -0.72): to the right (+x), a little below the eye, about one block ahead (-z in the view space)
        let t = rod_tip(&rod_rest());
        assert!((t[0] - 0.5589).abs() < 2e-3 && (t[1] - 0.0248).abs() < 2e-3 && (t[2] + 0.9485).abs() < 2e-3, "{t:?}");
        // vanilla's fixed origin of the first person line is 0.5 to the right and 0.8 ahead: the same corner of the view
        assert!(t[0] > 0.0 && t[2] < 0.0);
    }

    #[test]
    fn the_rod_tip_matches_the_gl_matrix_of_the_fish_scenes() {
        // the values the client printed for fish_cast_fp / fish_move_fp (rest pose) and fish_cast_fp_swing (swing 0.45) with
        // `MC_ROD_FIX_CHECK=1`, where the CPU chain agreed with GL's matrix at the rod to 5e-8
        let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9);
        assert!(near(rod_tip(&rod_rest()), [0.5588180771949228, 0.024844742209828907, -0.9486415622988402]), "{:?}", rod_tip(&rod_rest()));
        let swing = rod_tip(&RodHand { swing: 0.45, ..rod_rest() });
        assert!(near(swing, [0.04665644767026722, -0.6993780735859281, -1.4835473428520536]), "{swing:?}");
    }

    #[test]
    fn the_rod_tip_follows_the_equip_height_the_swing_the_bobbing_the_lag_and_the_hurt_tilt() {
        let rest = rod_tip(&rod_rest());
        // a lowered rod (the equip animation) sits 0.6 lower per unit of height
        let low = rod_tip(&RodHand { height: 0.5, ..rod_rest() });
        assert!((rest[1] - low[1] - 0.3).abs() < 1e-6 && (rest[0] - low[0]).abs() < 1e-9 && (rest[2] - low[2]).abs() < 1e-9, "{low:?}");
        // the swing carries it away from the rest pose
        let swing = rod_tip(&RodHand { swing: 0.5, ..rod_rest() });
        assert!((0..3).any(|i| (swing[i] - rest[i]).abs() > 0.1), "{swing:?}");
        // a running timer applies no swing translation to a rod: only the rotations differ
        let timer = rod_tip(&RodHand { swing: 0.5, use_timer: 5, ..rod_rest() });
        assert!((0..3).any(|i| (timer[i] - swing[i]).abs() > 0.05), "{timer:?}");
        // the bobbing moves the whole hand pass: a bob of 0.1 at the phase where the sine is 1 pushes it 0.05 sideways and tilts it
        let bob = rod_tip(&RodHand { bobbing: Some((0.5, 0.1, 0.0)), ..rod_rest() });
        assert!(bob[0] > rest[0] + 0.03, "{bob:?} {rest:?}");
        // the head ahead of the lagging hand turns the hand a tenth of the difference (the whole pose turns about the eye: 3 degrees)
        let (c, s) = (3f64.to_radians().cos(), 3f64.to_radians().sin());
        let near = |a: [f64; 3], b: [f64; 3], eps: f64| (0..3).all(|i| (a[i] - b[i]).abs() < eps);
        let by_yaw = rod_tip(&RodHand { yaw: 30.0, ..rod_rest() });
        assert!(near(by_yaw, [rest[0] * c + rest[2] * s, rest[1], -rest[0] * s + rest[2] * c], 1e-6), "{by_yaw:?}");
        let by_pitch = rod_tip(&RodHand { pitch: 30.0, ..rod_rest() });
        assert!(near(by_pitch, [rest[0], rest[1] * c - rest[2] * s, rest[1] * s + rest[2] * c], 1e-6), "{by_pitch:?}");
        let lag = rod_tip(&RodHand { yaw: 30.0, ..rod_rest() });
        assert!((lag[0] - rest[0]).abs() > 0.01 && (lag[1] - rest[1]).abs() < 1e-6, "{lag:?}");
        let lag = rod_tip(&RodHand { pitch: 30.0, ..rod_rest() });
        assert!((lag[1] - rest[1]).abs() > 0.01 && (lag[0] - rest[0]).abs() < 1e-6, "{lag:?}");
        // a hurt tilt about the view axis turns the tip about it (its distance from the axis in the view plane stays)
        let hurt = rod_tip(&RodHand { hurt: Some(HurtCam { death_roll: None, tilt: Some((0.0, 10.0)) }), ..rod_rest() });
        let r = |p: [f64; 3]| (p[0] * p[0] + p[1] * p[1]).sqrt();
        assert!((r(hurt) - r(rest)).abs() < 1e-9 && (hurt[0] - rest[0]).abs() > 0.01 && (hurt[2] - rest[2]).abs() < 1e-9, "{hurt:?}");
        // a dying player's roll turns it about the view axis: 20 degrees, counter-clockwise
        let roll = rod_tip(&RodHand { hurt: Some(HurtCam { death_roll: Some(20.0), tilt: None }), ..rod_rest() });
        assert!((r(roll) - r(rest)).abs() < 1e-9 && (roll[0] - rest[0]).abs() > 0.01, "{roll:?}");
        let (c, s) = (20f64.to_radians().cos(), 20f64.to_radians().sin());
        assert!(near(roll, [rest[0] * c - rest[1] * s, rest[0] * s + rest[1] * c, rest[2]], 1e-6), "{roll:?}");
        // the hit's tilt: 10 degrees about the view axis in the direction `dir` = 0 (the same sense)
        let (c, s) = (10f64.to_radians().cos(), 10f64.to_radians().sin());
        assert!(near(hurt, [rest[0] * c - rest[1] * s, rest[0] * s + rest[1] * c, rest[2]], 1e-6), "{hurt:?}");
        // the bobbing (phase 0.5 pi, bob 1, tilt 4 degrees): a sideways step of sin * bob * 0.5, a roll of sin * bob * 3 degrees, a nod of
        // |cos(phase - 0.2)| * bob * 5 degrees and the tilt (the sine tables are good to 1e-4)
        let bob = rod_tip(&RodHand { bobbing: Some((0.5, 1.0, 4.0)), ..rod_rest() });
        let nod = ((std::f64::consts::FRAC_PI_2 - 0.2).cos() * 5.0 + 4.0).to_radians();
        let p = [rest[0], rest[1] * nod.cos() - rest[2] * nod.sin(), rest[1] * nod.sin() + rest[2] * nod.cos()];
        let (c, s) = (3f64.to_radians().cos(), 3f64.to_radians().sin());
        let p = [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]];
        assert!(near(bob, [p[0] + 0.5, p[1], p[2]], 2e-3), "{bob:?} vs {p:?}");
    }

    #[test]
    fn the_rod_tip_crosses_from_the_hand_projection_into_the_world_projection() {
        let eye = [0.3, -0.2, -0.8];
        // the same FOV: unchanged; a narrower world FOV carries it out by the ratio of the tangents; the depth stays
        assert_eq!(rod_tip_in_world_view(eye, 70.0, 70.0), eye);
        let w = rod_tip_in_world_view(eye, 70.0, 30.0);
        let k = (15f64).to_radians().tan() / (35f64).to_radians().tan();
        assert!((w[0] - eye[0] * k).abs() < 1e-12 && (w[1] - eye[1] * k).abs() < 1e-12 && w[2] == eye[2], "{w:?}");
    }

    fn body() -> Box<PlayerEntity> {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                blocks[bx << 11 | bz << 7] = 1;
            }
        }
        w.insert_chunk(Chunk::from_blocks(&blocks, 0, 0, true));
        survival::make_body(&mut w, "Player", (8, 1, 8), false)
    }

    /// The use action and duration of the items the hand animates.
    #[test]
    fn use_actions() {
        let s = |id| ItemStack::new(id, 1, 0);
        assert_eq!(use_action(&s(260)), UseAction::Eat);
        assert_eq!(use_action(&s(335)), UseAction::Drink);
        assert_eq!(use_action(&s(373)), UseAction::Drink);
        assert_eq!(use_action(&s(276)), UseAction::Block);
        assert_eq!(use_action(&s(261)), UseAction::Bow);
        assert_eq!(use_action(&s(1)), UseAction::None);
        assert_eq!((use_duration(&s(260)), use_duration(&s(373)), use_duration(&s(261)), use_duration(&s(276)), use_duration(&s(1))), (32, 32, 72000, 72000, 0));
    }

    /// `swingArm`: a swing starts; another within the first half does nothing; past the half (3 of 6 ticks) it starts again.
    #[test]
    fn the_swing_restarts_only_past_its_first_half() {
        let mut b = body();
        start_swing(&mut b);
        assert_eq!((b.arm_swinging, b.arm_swinging_ticks), (true, -1));
        b.arm_swinging_ticks = 1;
        start_swing(&mut b);
        assert_eq!(b.arm_swinging_ticks, 1, "still in the first half");
        b.arm_swinging_ticks = 3;
        start_swing(&mut b);
        assert_eq!(b.arm_swinging_ticks, -1, "restarted");
    }

    /// `applyHurtCam`: nothing without a hit; after one (10 ticks) the view tilts up to 14 degrees along `sin(t^4 * pi)` with `t` the
    /// fraction of the time left, away from `damagedSwingDir`; a dead player rolls by `40 - 8000 / (deathTicks + 200)`.
    #[test]
    fn the_hurt_tilt_follows_the_timer() {
        let mut b = body();
        b.living.damaged_time = 0;
        b.living.damaged_timer = 0;
        let idle = hurt_cam(&b.living, 0.0);
        assert_eq!(idle.death_roll, None);
        assert_eq!(idle.tilt.map(|t| t.1), Some(-0.0), "0 / 0 is NaN: the table's index 0");
        b.living.damaged_time = 10;
        b.living.damaged_timer = 10;
        b.living.damaged_swing_dir = 90.0;
        let (dir, tilt) = hurt_cam(&b.living, 0.0).tilt.unwrap();
        assert_eq!(dir, 90.0);
        assert!(tilt.abs() < 0.01, "sin(pi) is 0 at the first instant: {tilt}");
        b.living.damaged_timer = 5;
        let expected = -sin(0.5f32.powi(4) * std::f32::consts::PI) * 14.0;
        assert_eq!(hurt_cam(&b.living, 0.0).tilt.map(|t| t.1), Some(expected));
        assert!(expected < -2.0 && expected > -3.0, "{expected}");
        // the timer ran out before this tick's fraction: no tilt
        b.living.damaged_timer = 0;
        assert_eq!(hurt_cam(&b.living, 0.5).tilt, None);
        b.living.health = 0.0;
        b.living.death_ticks = 20;
        assert_eq!(hurt_cam(&b.living, 0.0).death_roll, Some(40.0 - 8000.0 / 220.0));
    }

    /// `isInWall`: a point of the 0.48 x 0.1 x 0.48 box round the eyes (y + 0.12) in a solid block.
    #[test]
    fn walls_around_the_eyes() {
        let stone = |x: i32, y: i32, z: i32| (x, y, z) == (3, 65, 5);
        assert!(in_wall(0.6, (3.5, 65.3, 5.5), stone), "the eyes are in the block");
        assert!(!in_wall(0.6, (3.5, 66.6, 5.5), stone), "above it");
        // at the edge of the block only the corner points reach into the next cell
        assert!(in_wall(0.6, (2.9, 65.3, 5.5), stone), "0.1 off the edge: the 0.24 reach goes in");
        assert!(!in_wall(0.6, (2.6, 65.3, 5.5), stone), "0.4 off the edge");
    }

    /// `isSubmergedIn(WATER)`: the cell at y + 0.12 is water and the eyes are below the flowing surface (a source's top is the cell's;
    /// a flowing block's is lower by `(meta + 1) / 9 - 1/9`).
    #[test]
    fn eyes_under_the_water_surface() {
        let water = |meta: i32| move |x: i32, y: i32, z: i32| if (x, y, z) == (0, 66, 0) { (9, meta) } else { (0, 0) };
        assert!(submerged_in_water((0.5, 65.9, 0.5), water(0)));
        assert!(submerged_in_water((0.5, 66.8, 0.5), water(0)), "a source reaches the top of its cell");
        assert!(!submerged_in_water((0.5, 66.8, 0.5), water(7)), "the lowest flowing block ends at 66.22");
        assert!(submerged_in_water((0.5, 66.0, 0.5), water(7)));
        assert!(!submerged_in_water((0.5, 64.0, 0.5), water(0)), "air at the eyes");
    }
}
