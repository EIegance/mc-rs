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
        self.perspective += 1;
        if self.perspective > 2 {
            self.perspective = 0;
        }
    }

    /// `GameRenderer.transformCamera`'s distance: `thirdPersonDistance` (4.0 until a debug camera changes it) cut down to the nearest
    /// hit of eight rays from the corners of a 0.2 cube around the eye to the same corners moved back by the distance.
    pub(super) fn third_person_distance(&mut self, cam: (f64, f64, f64)) -> f64 {
        let mut dist = 4.0f32 as f64;
        if self.world.is_none() && self.scene_rays.is_none() {
            // a viewed scene has no world: its chunks stand in for one
            let mut w = World::new(true);
            for c in self.view_chunks.values() {
                w.insert_chunk(c.clone());
            }
            self.scene_rays = Some(Box::new(w));
        }
        let Some(w) = self.world.as_deref_mut().or(self.scene_rays.as_deref_mut()) else { return dist };
        let (yaw, pitch) = (self.yaw, self.pitch);
        let var32 = yaw;
        let mut var33 = pitch;
        if self.perspective == 2 {
            var33 += 180.0;
        }
        let pi = std::f64::consts::PI as f32;
        let var14 = (-math_helper::sin(var32 / 180.0 * pi) * math_helper::cos(var33 / 180.0 * pi)) as f64 * dist;
        let var16 = (math_helper::cos(var32 / 180.0 * pi) * math_helper::cos(var33 / 180.0 * pi)) as f64 * dist;
        let var18 = (-math_helper::sin(var33 / 180.0 * pi)) as f64 * dist;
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

    /// `Camera.x / y / z` of a third person view (`gluUnProject` of the middle of the near plane): where the camera is, relative to the
    /// eye. Behind the player (1) or in front of it (2), `distance - 0.05` along the look vector.
    pub(super) fn third_person_offset(&self, distance: f64) -> (f64, f64, f64) {
        let k = distance - 0.05;
        let (yaw, pitch) = ((self.yaw as f64).to_radians(), (self.pitch as f64).to_radians());
        let look = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
        let s = if self.perspective == 2 { 1.0 } else { -1.0 };
        (s * k * look.0, s * k * look.1, s * k * look.2)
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
        if self.perspective == 2 {
            self.yaw + 180.0
        } else {
            self.yaw
        }
    }

    /// Whether the player's own body is drawn: `WorldRenderer.renderEntities` skips the camera entity only when `perspective == 0`
    /// and the camera is not sleeping.
    pub(super) fn body_visible_of(&self, b: &PlayerEntity) -> bool {
        b.living.sleeping || self.perspective != 0
    }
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

/// After the body's tick: `LivingEntity.mobTick`'s head (`headYaw = yaw` of a locally controlled entity), the limb swing at the end of
/// `travel`, and `LivingEntity.tick`'s body turn (`bodyMovement`) with its range checks; `World.tickEntity` counts `ticks`.
pub fn pose_after(b: &mut PlayerEntity) {
    b.base.ticks += 1;
    let (x, z, yaw, on_ground) = (b.base.x, b.base.z, b.base.yaw, b.base.on_ground);
    let l = &mut b.living;
    l.head_yaw = yaw;
    // the end of LivingEntity.travel
    l.last_walk_animation_speed = l.walk_animation_speed;
    let dx = x - l.last_x;
    let dz = z - l.last_z;
    let mut s = ((dx * dx + dz * dz).sqrt() as f32) * 4.0f32;
    if s > 1.0 {
        s = 1.0;
    }
    l.walk_animation_speed += (s - l.walk_animation_speed) * 0.4f32;
    l.walk_animation_progress += l.walk_animation_speed;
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
    use super::update_local_player_camera;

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
}
