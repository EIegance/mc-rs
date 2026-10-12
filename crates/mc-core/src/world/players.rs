//! Players in the world: `new ServerPlayerEntity(server, world, name, interactionManager)` (the constructors' draws
//! and the spawn search), bug-for-bug.

use super::*;
use crate::entity::{EntityBase, LivingBase, PlayerAbilities, PlayerEntity};
use crate::math_helper::floor_d;

const PI_F: f64 = std::f32::consts::PI as f64;

impl World {
    /// `setPositionAndAngles(x, y, z, yaw, pitch)` of a living entity: the previous positions, the angles, the box.
    pub fn set_position_and_angles(b: &mut EntityBase, l: &mut LivingBase, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        l.last_x = x;
        l.last_y = y;
        l.last_z = z;
        b.yaw = yaw;
        l.pitch = pitch;
        // (prevX/prevY/prevZ and lastYaw/lastPitch are the entity's own copies)
        b.set_position(x, y, z);
    }

    /// `new ServerPlayerEntity(...)` for a world whose spawn point is `spawn`: the entity's Random takes the next seed
    /// (`entity_randoms`), the living constructor draws `Math.random()` three times, the player constructor stands at
    /// the spawn point, and the server player searches a spot within `max(5, spawn_protection - 6)` of it (two draws of
    /// its own Random) on the surface, moving up out of blocks. `game_mode` is the level's default (adventure keeps the
    /// spawn point).
    pub fn new_server_player(&mut self, name: &str, spawn: (i32, i32, i32), spawn_protection: i32, game_mode: i32) -> PlayerEntity {
        let mut base = EntityBase::new();
        let f1 = (self.math_random.next_double() + 1.0) as f32 * 0.01f32;
        base.set_position(base.x, base.y, base.z);
        let f2 = self.math_random.next_double() as f32 * 12398.0f32;
        base.yaw = (self.math_random.next_double() * PI_F * 2.0) as f32;
        base.step_height = 0.5;
        let mut living = LivingBase::new(20.0, base.yaw, f1, f2, self.entity_randoms);
        // PlayerEntity: eye height 1.62, at the spawn point, rotation offset, fire safety
        base.eye_height = 1.62;
        Self::set_position_and_angles(&mut base, &mut living, spawn.0 as f64 + 0.5, (spawn.1 + 1) as f64, spawn.2 as f64 + 0.5, 0.0, 0.0);
        base.safe_on_fire_time = 20;
        // ServerPlayerEntity
        let (mut x, mut z, mut y) = (spawn.0, spawn.2, spawn.1);
        if game_mode != 2 {
            let r = (spawn_protection - 6).max(5);
            x += living.random.next_int_bounded(r * 2) - r;
            z += living.random.next_int_bounded(r * 2) - r;
            y = self.get_surface_height(x, z);
        }
        base.step_height = 0.0;
        base.eye_height = 0.0;
        Self::set_position_and_angles(&mut base, &mut living, x as f64 + 0.5, y as f64, z as f64 + 0.5, 0.0, 0.0);
        while !self.get_collisions(&base.shape.clone()).is_empty() {
            let (px, py, pz) = (base.x, base.y + 1.0, base.z);
            base.set_position(px, py, pz);
        }
        let _ = floor_d;
        PlayerEntity {
            base,
            living,
            name: name.to_string(),
            abilities: PlayerAbilities::default(),
            selected_slot: 0,
            game_mode,
            food_level: 20,
            saturation: 5.0,
            xp_level: 0,
            xp: 0,
            xp_progress: 0.0,
            spawn_protection_ticks: 60,
        }
    }
}
