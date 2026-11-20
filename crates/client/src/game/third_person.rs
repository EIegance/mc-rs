//! F5 (D214): `options.perspective` 0 (first person), 1 (behind the player), 2 (in front, looking back). The camera of
//! `GameRenderer.transformCamera` pulled back by `thirdPersonDistance` (4.0) and shortened by the eight rays that keep it out of
//! the walls; the player's own body drawn (`WorldRenderer.renderEntities`: the camera entity is skipped only in the first person
//! view); the limbs, body and head the body needs to be drawn (`LivingEntity.tick` and the end of `travel`, which the sandbox's
//! body does not run).

use super::*;
use mc_core::entity::PlayerEntity;

impl Game {
    /// `Minecraft.runTick`'s F5: 0 -> 1 -> 2 -> 0.
    pub fn cycle_perspective(&mut self) {
        // (ORBIT-CAM holds the view in the third person; F5 waits)
        if self.orbit.is_some() {
            return;
        }
        self.perspective += 1;
        if self.perspective > 2 {
            self.perspective = 0;
        }
    }

    /// `GameRenderer.transformCamera`'s distance: `thirdPersonDistance` (4.0 until a debug camera changes it) cut down to the nearest
    /// hit of eight rays from the corners of a 0.2 cube around the eye to the same corners moved back by the distance.
    pub(super) fn third_person_distance(&mut self, cam: (f64, f64, f64)) -> f64 {
        let (yaw, mut pitch) = (self.yaw, self.pitch);
        if self.perspective == 2 {
            pitch += 180.0;
        }
        self.camera_clip_distance(cam, yaw, pitch, 4.0f32 as f64)
    }

    /// The rule of [`Self::third_person_distance`] for any view: `dist` cut down to the nearest hit of the eight rays of a camera that looks
    /// along `yaw` / `pitch` (`pitch` already turned half a turn for a view from the front) and sits `dist` blocks behind `cam`. ORBIT-CAM
    /// asks it with its own angles and distance, so its camera meets the walls exactly where the F5 camera does.
    pub(super) fn camera_clip_distance(&mut self, cam: (f64, f64, f64), yaw: f32, pitch: f32, dist: f64) -> f64 {
        if self.world.is_none() && self.scene_rays.is_none() {
            // a viewed scene has no world: its chunks stand in for one
            let mut w = World::new(true);
            for c in self.view_chunks.values() {
                w.insert_chunk(c.clone());
            }
            self.scene_rays = Some(Box::new(w));
        }
        let Some(w) = self.world.as_deref_mut().or(self.scene_rays.as_deref_mut()) else { return dist };
        clip_distance(w, cam, yaw, pitch, dist)
    }

    /// `Camera.x / y / z` of a third person view (`gluUnProject` of the middle of the near plane): where the camera is, relative to the
    /// eye. Behind the player (1) or in front of it (2), `distance - 0.05` along the look vector.
    pub(super) fn third_person_offset(&self, distance: f64) -> (f64, f64, f64) {
        match self.orbit.as_ref() {
            // (ORBIT-CAM: behind the orbit's own angles)
            Some(o) => offset_along(o.angles().0, o.angles().1, false, distance),
            None => offset_along(self.yaw, self.pitch, self.perspective == 2, distance),
        }
    }

    /// `minecraft.player` for the model of the inventory screens: the body (a copy), or, in a viewed scene, the camera's own player.
    pub fn preview_player(&self) -> Option<Box<PlayerEntity>> {
        if let Some(b) = self.body.as_ref() {
            return Some(b.clone());
        }
        match crate::scene_entities::own_player((self.pos.0, self.pos.1, self.pos.2, self.yaw, self.pitch)) {
            Entity::Player(p) if self.world.is_none() => Some(p),
            _ => None,
        }
    }

    /// The yaw the billboards (sprites, name tags) face: `EntityRenderDispatcher.cameraYaw`, half a turn more in the front view.
    pub(super) fn billboard_yaw(&self) -> f32 {
        if let Some(o) = self.orbit.as_ref() {
            return o.view_angles().0;
        }
        if self.perspective == 2 {
            self.yaw + 180.0
        } else {
            self.yaw
        }
    }

    /// `EntityRenderDispatcher.prepare`'s `cameraYaw` and `cameraPitch`: the camera's angles between the last tick's and the current
    /// ones by the partial tick (the camera itself is drawn the same way, so a sprite always faces it), half a turn more in the front
    /// view. A sleeper's are fixed by its bed: not ported here (they stay the angles of the frame).
    pub(super) fn billboard_angles(&self, partial: f32) -> (f32, f32) {
        if let Some(o) = self.orbit.as_ref() {
            return o.view_angles();
        }
        if self.sleeping() {
            return (self.billboard_yaw(), self.pitch);
        }
        let yaw = self.last_yaw + (self.yaw - self.last_yaw) * partial;
        let pitch = self.last_pitch + (self.pitch - self.last_pitch) * partial;
        (if self.perspective == 2 { yaw + 180.0 } else { yaw }, pitch)
    }

    /// Whether the player's own body is drawn: `WorldRenderer.renderEntities` skips the camera entity only when `perspective == 0`
    /// and the camera is not sleeping.
    pub(super) fn body_visible_of(&self, b: &PlayerEntity) -> bool {
        b.living.sleeping || self.perspective != 0
    }
}

/// The eight rays of `GameRenderer.transformCamera`: `dist` cut down to the nearest hit of rays from the corners of a 0.2 cube around `cam`
/// to the same corners moved `dist` back along `yaw` / `pitch` (as the Java does it, with its `+ var23 + var25` on x and z).
pub(super) fn clip_distance(w: &mut World, cam: (f64, f64, f64), yaw: f32, pitch: f32, dist: f64) -> f64 {
    let mut dist = dist;
    let pi = std::f64::consts::PI as f32;
    let var14 = (-math_helper::sin(yaw / 180.0 * pi) * math_helper::cos(pitch / 180.0 * pi)) as f64 * dist;
    let var16 = (math_helper::cos(yaw / 180.0 * pi) * math_helper::cos(pitch / 180.0 * pi)) as f64 * dist;
    let var18 = (-math_helper::sin(pitch / 180.0 * pi)) as f64 * dist;
    let (x, y, z) = cam;
    for i in 0..8 {
        let mut a = ((i & 1) * 2 - 1) as f32;
        let mut b = ((i >> 1 & 1) * 2 - 1) as f32;
        let mut c = ((i >> 2 & 1) * 2 - 1) as f32;
        a *= 0.1;
        b *= 0.1;
        c *= 0.1;
        let from = (x + a as f64, y + b as f64, z + c as f64);
        let to = (x - var14 + a as f64 + c as f64, y - var18 + b as f64, z - var16 + c as f64);
        if let Some(h) = w.ray_trace(from, to) {
            let (dx, dy, dz) = (h.point.0 - x, h.point.1 - y, h.point.2 - z);
            let d = (dx * dx + dy * dy + dz * dz).sqrt();
            if d < dist {
                dist = d;
            }
        }
    }
    dist
}

/// Where the camera of a view along `yaw` / `pitch` is, relative to the eye: `distance - 0.05` back along the look vector (forward for a view
/// from the front).
fn offset_along(yaw: f32, pitch: f32, front: bool, distance: f64) -> (f64, f64, f64) {
    let k = distance - 0.05;
    let (yaw, pitch) = ((yaw as f64).to_radians(), (pitch as f64).to_radians());
    let look = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
    let s = if front { 1.0 } else { -1.0 };
    (s * k * look.0, s * k * look.1, s * k * look.2)
}

/// `Entity.updateLocalPlayerCamera(yaw, pitch)`: a frame's mouse turn. The angles move (the pitch clamped to +-90) and the previous
/// tick's angles by the same amount, so what the frame lerps between them keeps following the mouse.
#[allow(clippy::manual_clamp)] // (Java's ifs leave a NaN alone)
pub fn update_local_player_camera(yaw: &mut f32, pitch: &mut f32, last_yaw: &mut f32, last_pitch: &mut f32, turn: f32, tilt: f32) {
    let var3 = *pitch;
    let var4 = *yaw;
    *yaw = (*yaw as f64 + turn as f64 * 0.15) as f32;
    *pitch = (*pitch as f64 - tilt as f64 * 0.15) as f32;
    if *pitch < -90.0 {
        *pitch = -90.0;
    }
    if *pitch > 90.0 {
        *pitch = 90.0;
    }
    *last_pitch += *pitch - var3;
    *last_yaw += *yaw - var4;
}

/// The part of `Entity.baseTick` / `LivingEntity.baseTick` the drawing needs, before the body's tick: the previous body and head angles.
pub fn pose_before(b: &mut PlayerEntity) {
    let l = &mut b.living;
    l.last_body_yaw = l.body_yaw;
    l.last_head_yaw = l.head_yaw;
}

/// The local player's part of a ride tick, run before the vehicle puts it in its seat (`PlayerEntity.rideTick` ->
/// `Entity.rideTick`: `tick()` - `Entity.baseTick` (the previous place, angles and swing), the arm swing, the limbs and the body
/// turn with the player still where the vehicle left it last tick - then `vehicle.updateRiderPositon()`, a plain `setPosition`
/// that keeps those previous values; then `LivingEntity.rideTick` and `PlayerEntity.rideTick`). What a frame interpolates between
/// (the model in the third person views, the fishing line, the camera) is so the seat of the last tick and of this one. `counted`:
/// `World.tickEntity`'s tick counter is this function's (a server game's body) and not the world's.
pub fn ride_tick(b: &mut PlayerEntity, counted: bool) {
    // (`PlayerEntity.tick` ends with the local minutes-played statistic)
    b.local_stat(mc_core::stats::MINUTES_PLAYED, 1);
    if mc_core::bp_ext::render::is(mc_backports::Feature::MoreStats) {
        b.local_tick_stats_bp();
    }
    let ticks = b.base.ticks;
    {
        let (e, l) = (&mut b.base, &mut b.living);
        l.last_attack_animation_progress = l.attack_animation_progress;
        l.last_x = e.x;
        l.last_y = e.y;
        l.last_z = e.z;
        l.last_pitch = l.pitch;
        l.last_yaw = e.yaw;
        l.last_tilt = l.tilt;
    }
    pose_before(b);
    // `PlayerEntity.tickMovement`: the view bobbing dies away (the rider has no velocity), `rideTick` then keeps it at 0
    b.bob += (0.0 - b.bob) * 0.4f32;
    b.living.tilt += (0.0 - b.living.tilt) * 0.8f32;
    // `updateArmSwing` (duration 6)
    let duration = b.living.arm_swing_duration();
    if b.arm_swinging {
        b.arm_swinging_ticks += 1;
        if b.arm_swinging_ticks >= duration {
            b.arm_swinging_ticks = 0;
            b.arm_swinging = false;
        }
    } else {
        b.arm_swinging_ticks = 0;
    }
    b.living.attack_animation_progress = b.arm_swinging_ticks as f32 / duration as f32;
    swing_limbs(b);
    pose_after(b);
    if !counted {
        b.base.ticks = ticks;
    }
    // `LivingEntity.rideTick`, `PlayerEntity.rideTick`
    b.living.last_walk_progress = b.living.walk_progress;
    b.living.walk_progress = 0.0;
    b.base.fall_distance = 0.0;
    b.last_bob = b.bob;
    b.bob = 0.0;
}

/// A server game's rider for a tick (`Entity.rideTick`): its own tick first (what the frames interpolate from is the seat of the last
/// tick), then `vehicle.updateRiderPositon()`: a `setPosition`, which keeps the previous place (`updatePositionAndAngles` would make
/// the last place this one and the model, the line of a rod and the hand's lighting would stand still between the packets). The angles
/// are the mouse's.
pub fn seat_rider(b: &mut PlayerEntity, seat: (f64, f64, f64), yaw: f32, pitch: f32) {
    ride_tick(b, true);
    b.base.eye_height_sneak_offset = 0.0;
    b.base.set_position(seat.0, seat.1, seat.2);
    b.base.yaw = yaw;
    b.living.pitch = pitch;
}

/// The end of `PlayerEntity.rideTick` (after `Entity.rideTick` seated the player): on a pig the body is the pig's
/// (`bodyYaw = ((PigEntity)vehicle).bodyYaw`; the angles it had before the tick are the mouse's, which `seat_rider` set).
pub fn rider_body_on(b: &mut PlayerEntity, vehicle: &mc_core::entity::Entity) {
    if let mc_core::entity::Entity::PathMob(pig) = vehicle {
        if pig.kind == mc_core::entity::MobKind::Pig {
            b.living.body_yaw = pig.living.body_yaw;
        }
    }
}

/// The end of `LivingEntity.travel`: the limb swing. `limbSwingAmount` follows the distance the tick moved the body (`lastX` / `lastZ` are
/// the tick's start), `limbSwing` adds it. Once a tick: a walking body does it inside its tick (`World::living_travel`, so
/// [`pose_after`] must not), a rider's tick runs no travel of the port's and calls this itself.
pub fn swing_limbs(b: &mut PlayerEntity) {
    let (x, z) = (b.base.x, b.base.z);
    let l = &mut b.living;
    l.last_walk_animation_speed = l.walk_animation_speed;
    let dx = x - l.last_x;
    let dz = z - l.last_z;
    let mut s = ((dx * dx + dz * dz).sqrt() as f32) * 4.0f32;
    if s > 1.0 {
        s = 1.0;
    }
    l.walk_animation_speed += (s - l.walk_animation_speed) * 0.4f32;
    l.walk_animation_progress += l.walk_animation_speed;
}

/// After the body's tick: `LivingEntity.mobTick`'s head (`headYaw = yaw` of a locally controlled entity) and `LivingEntity.tick`'s body
/// turn (`bodyMovement`) with its range checks; `World.tickEntity` counts `ticks`. The limbs are not here: the body's own tick swung them
/// (`living_travel`), and a second swing made the legs run twice as fast in the third person view (P18b).
pub fn pose_after(b: &mut PlayerEntity) {
    b.base.ticks += 1;
    let (x, z, yaw, on_ground) = (b.base.x, b.base.z, b.base.yaw, b.base.on_ground);
    let l = &mut b.living;
    l.head_yaw = yaw;
    let dx = x - l.last_x;
    let dz = z - l.last_z;
    // LivingEntity.tick
    let moved = (dx * dx + dz * dz) as f32;
    let mut turn_to = l.body_yaw;
    if moved > 0.0025000002f32 {
        turn_to = (mc_jvm::strict_trig::atan2(dz, dx) as f32) * 180.0f32 / std::f64::consts::PI as f32 - 90.0f32;
    }
    if l.attack_animation_progress > 0.0 {
        turn_to = yaw;
    }
    let _ = on_ground;
    // bodyMovement(yaw, movement)
    let wrap = |a: f32| -> f32 {
        let mut a = a % 360.0;
        if a >= 180.0 {
            a -= 360.0;
        }
        if a < -180.0 {
            a += 360.0;
        }
        a
    };
    let var3 = wrap(turn_to - l.body_yaw);
    l.body_yaw += var3 * 0.3f32;
    let mut var4 = wrap(yaw - l.body_yaw);
    var4 = var4.clamp(-75.0, 75.0);
    l.body_yaw = yaw - var4;
    if var4 * var4 > 2500.0 {
        l.body_yaw += var4 * 0.2f32;
    }
    // the range checks
    while yaw - l.last_yaw < -180.0 {
        l.last_yaw -= 360.0;
    }
    while yaw - l.last_yaw >= 180.0 {
        l.last_yaw += 360.0;
    }
    while l.body_yaw - l.last_body_yaw < -180.0 {
        l.last_body_yaw -= 360.0;
    }
    while l.body_yaw - l.last_body_yaw >= 180.0 {
        l.last_body_yaw += 360.0;
    }
    while l.pitch - l.last_pitch < -180.0 {
        l.last_pitch -= 360.0;
    }
    while l.pitch - l.last_pitch >= 180.0 {
        l.last_pitch += 360.0;
    }
    while l.head_yaw - l.last_head_yaw < -180.0 {
        l.last_head_yaw -= 360.0;
    }
    while l.head_yaw - l.last_head_yaw >= 180.0 {
        l.last_head_yaw += 360.0;
    }
}

#[cfg(test)]
mod tests {
    use super::{rider_body_on, update_local_player_camera};
    use mc_core::entity::{Entity, MobKind};
    use mc_core::world::World;

    /// `PlayerEntity.rideTick` on a pig: the rider's body is the pig's - not on a cow or a horse, whose riders turn their own bodies.
    #[test]
    fn the_body_of_a_rider_on_a_pig_is_the_pigs() {
        let mut w = World::new(true);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
            }
        }
        let mut body = w.new_server_player("Rider", (8, 63, 8), 10, 0);
        body.living.body_yaw = 12.0;
        let mut pig = w.new_animal(MobKind::Pig, 1.0, 64.0, 1.0);
        pig.living.body_yaw = 77.0;
        rider_body_on(&mut body, &Entity::PathMob(Box::new(pig.clone())));
        assert_eq!(body.living.body_yaw, 77.0);
        body.living.body_yaw = 12.0;
        let cow = w.new_animal(MobKind::Cow, 1.0, 64.0, 1.0);
        rider_body_on(&mut body, &Entity::PathMob(Box::new(cow)));
        assert_eq!(body.living.body_yaw, 12.0);
    }

    fn lerp(last: f32, now: f32, t: f32) -> f32 {
        last + (now - last) * t
    }

    #[test]
    fn a_mouse_turn_moves_the_previous_tick_angles_with_the_current_ones() {
        // the tick left last = current; frames of mouse turns before the next tick: what the frame lerps stays the live angle
        let (mut yaw, mut pitch, mut last_yaw, mut last_pitch) = (30.0f32, 10.0f32, 30.0f32, 10.0f32);
        for (turn, tilt) in [(12.5f32, -3.0f32), (40.0, 7.5), (-5.0, 20.0)] {
            update_local_player_camera(&mut yaw, &mut pitch, &mut last_yaw, &mut last_pitch, turn, tilt);
            for t in [0.0f32, 0.25, 0.5, 1.0] {
                assert!((lerp(last_yaw, yaw, t) - yaw).abs() < 1e-3);
                assert!((lerp(last_pitch, pitch, t) - pitch).abs() < 1e-3);
            }
        }
        assert!((yaw - (30.0 + (12.5 + 40.0 - 5.0) * 0.15)).abs() < 1e-3);
        // (a downward tilt of the mouse raises the pitch: it is `pitch - tilt * 0.15`)
        assert!((pitch - (10.0 + (3.0 - 7.5 - 20.0) * 0.15)).abs() < 1e-3);
    }

    #[test]
    fn the_turn_of_a_tick_stays_between_the_ticks() {
        // last = 10, current = 30 at a tick; a further mouse turn of 100 (15 degrees) shifts both by 15
        let (mut yaw, mut pitch, mut last_yaw, mut last_pitch) = (30.0f32, 0.0f32, 10.0f32, 0.0f32);
        update_local_player_camera(&mut yaw, &mut pitch, &mut last_yaw, &mut last_pitch, 100.0, 0.0);
        assert!((yaw - 45.0).abs() < 1e-4 && (last_yaw - 25.0).abs() < 1e-4);
        assert!((lerp(last_yaw, yaw, 0.5) - 35.0).abs() < 1e-4);
    }

    #[test]
    fn the_pitch_clamps_at_ninety_and_the_previous_one_moves_by_the_clamped_change() {
        let (mut yaw, mut pitch, mut last_yaw, mut last_pitch) = (0.0f32, 89.0f32, 0.0f32, 80.0f32);
        update_local_player_camera(&mut yaw, &mut pitch, &mut last_yaw, &mut last_pitch, 0.0, -100.0);
        assert_eq!((pitch, last_pitch), (90.0, 81.0));
        update_local_player_camera(&mut yaw, &mut pitch, &mut last_yaw, &mut last_pitch, 0.0, 2000.0);
        assert_eq!(pitch, -90.0);
        assert_eq!(last_pitch, 81.0 - 180.0);
    }
    #[test]
    fn a_pitch_a_little_past_ninety_is_clamped() {
        let (mut yaw, mut pitch, mut last_yaw, mut last_pitch) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        update_local_player_camera(&mut yaw, &mut pitch, &mut last_yaw, &mut last_pitch, 0.0, 600.3);
        assert_eq!(pitch, -90.0);
        update_local_player_camera(&mut yaw, &mut pitch, &mut last_yaw, &mut last_pitch, 0.0, -1200.2);
        assert_eq!(pitch, 90.0);
    }

    /// A stone plateau (y 0..=63) over 9 x 9 chunks around the origin: the surface is y 64.
    fn plateau() -> World {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in -4..=4 {
            for cz in -4..=4 {
                w.insert_chunk(mc_core::chunk::Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        w.spawn_point = (8, 63, 8);
        w
    }

    /// The drawn position of a rider and of its cart at a partial tick, each between its own previous and current place
    /// (`lastX + (x - lastX) * tickDelta`, as `render_entity` takes them).
    fn drawn(last: (f64, f64, f64), now: (f64, f64, f64), t: f64) -> (f64, f64, f64) {
        (last.0 + (now.0 - last.0) * t, last.1 + (now.1 - last.1) * t, last.2 + (now.2 - last.2) * t)
    }

    /// A server game's rider (`seat_rider`) behind a vehicle that moves 0.4 a tick: the model is on its seat at every partial tick (the
    /// seat of the last tick and of this one, not the one place it was put at).
    #[test]
    fn a_rider_of_a_server_game_stays_on_its_seat_between_ticks() {
        let mut w = plateau();
        let mut body = crate::survival::make_body(&mut w, "Player", (8, 63, 8), false);
        crate::survival::place(&mut body, 5.0, 64.0, 8.5, 270.0, 0.0);
        let mut seat_offset: Option<f64> = None;
        for tick in 0..20 {
            let at = |k: i32| (2.0 + 0.4 * k as f64, 64.5 + 0.1 * k as f64, 8.5 + 0.3 * k as f64);
            let (last_cart, cart) = (at(tick), at(tick + 1));
            let ticks = body.base.ticks;
            // (the eyes ride 1.1 above the cart's middle)
            super::seat_rider(&mut body, (cart.0, cart.1 + 1.1, cart.2), 270.0, 0.0);
            assert_eq!(body.base.ticks, ticks + 1, "the server game's rider counts its own ticks");
            assert_eq!((body.living.last_x, body.base.x), (if tick == 0 { 5.0 } else { last_cart.0 }, cart.0), "tick {tick}");
            if tick == 0 {
                continue;
            }
            for t in [0.0, 0.3, 0.6, 1.0] {
                let r = drawn((body.living.last_x, body.living.last_y, body.living.last_z), (body.base.x, body.base.y, body.base.z), t);
                let c = drawn(last_cart, cart, t);
                let s = *seat_offset.get_or_insert(r.1 - c.1);
                assert!((r.0 - c.0).abs() < 1.0e-9 && (r.1 - c.1 - s).abs() < 1.0e-9 && (r.2 - c.2).abs() < 1.0e-9, "tick {tick} partial {t}: rider {r:?} cart {c:?}");
            }
        }
    }

    /// A sneaking click on a tame adult horse reports `OpenHorseMenu` as an entity event, which the world keeps (no server hooks)
    /// while it logs changes; a wild horse or a plain click opens nothing. Both the menu's kind and the living-mount health row
    /// read the same entity.
    #[test]
    fn a_sneaking_click_on_a_tame_horse_opens_its_menu() {
        use mc_core::entity::HorseState;
        let mut w = plateau();
        let mut body = crate::survival::make_body(&mut w, "Player", (8, 63, 8), false);
        crate::survival::place(&mut body, 5.0, 64.0, 8.5, 270.0, 0.0);
        body.spawn_protection_ticks = 0;
        let pid = w.add_player_entity(Entity::Player(Box::new((*body).clone())));
        body.base.id = pid;
        w.entity_map.remove(&pid);
        let mut ids = Vec::new();
        for (flags, z) in [(2, 8.5), (0, 11.5)] {
            let mut m = w.new_animal(MobKind::Horse, 7.0, 64.0, z);
            m.living.horse = Some(HorseState { flags, ..HorseState::default() });
            ids.push(w.add_entity_id(Entity::PathMob(Box::new(m))).expect("the horse is added"));
        }
        World::player_set_sneaking(&mut body, true);
        for (i, &h) in ids.iter().enumerate() {
            w.log_changes = true;
            w.player_interact_entity(&mut body, h);
            w.log_changes = false;
            let opened: Vec<u64> = std::mem::take(&mut w.entity_events)
                .into_iter()
                .filter_map(|e| if let mc_core::world::EntityEvent::OpenHorseMenu { horse, .. } = e { Some(horse) } else { None })
                .collect();
            assert_eq!(opened, if i == 0 { vec![h] } else { Vec::new() }, "horse {i}");
        }
        assert!(crate::game::living_health(w.entity_map.get(&ids[0]).unwrap()).is_some_and(|(h, m)| h > 0.0 && m >= h));
    }
}
