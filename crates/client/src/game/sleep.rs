//! Sleeping in a bed, the client's side (D176, P8-3): the server's `PlayerSleepPacket` (17) lets the player (the own body or another
//! player the client has) lie down (`handlePlayerSleep` -> `PlayerEntity.trySleep`), its `EntityAnimationPacket` 3 gets it up
//! (`wakeUp(false, false, false)`), and the sleep screen's "Leave Bed" only asks the server (`PlayerMovementActionPacket` 3).

use super::*;

impl Game {
    /// The body is asleep (`isSleeping()`): the sleep screen is up.
    pub fn is_sleeping(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.living.sleeping)
    }

    /// `getSleepingTime()` of the body (the screen fade of `GameGui`).
    pub(super) fn sleeping_time(&self) -> i32 {
        self.body.as_ref().map_or(0, |b| b.sleeping_time)
    }

    /// The sleep screen's "Leave Bed" (button or Escape): `SleepingChatScreen.stopSleeping` sends
    /// `PlayerMovementActionPacket(player, 3)`; the server wakes the player and tells it back (animation 3 and a position).
    pub fn wake_up(&mut self) {
        if !self.sleeping() {
            return;
        }
        if let Some(r) = self.remote.as_mut() {
            let id = r.info.entity_id;
            r.net.send(&mc_net::packets_gen::PlayerMovementAction { id, action: 3, data: 0 });
        }
    }

    /// `handlePlayerSleep`: `getEntity(id)` is the own player (`minecraft.player`) or an entity of the world; `trySleep` on it.
    pub(super) fn sleep_event(&mut self, r: &mut super::remote::RemoteGame, id: i32, bed: (i32, i32, i32)) {
        let (Some(w), own) = (self.world.as_mut(), r.net.entities.own_id == Some(id)) else { return };
        if own {
            let Some(b) = self.body.as_mut() else { return };
            w.player_try_sleep_client(b, bed.0, bed.1, bed.2);
            self.pos = (b.base.x, b.base.y, b.base.z);
        } else if let Some(Entity::Player(p)) = r.net.entities.map.get_mut(&id).map(|e| &mut e.entity) {
            w.player_try_sleep_client(p, bed.0, bed.1, bed.2);
        }
    }

    /// `handleEntityAnimation` 3: `((PlayerEntity) getEntity(id)).wakeUp(false, false, false)`.
    pub(super) fn wake_event(&mut self, r: &mut super::remote::RemoteGame, id: i32) {
        let (Some(w), own) = (self.world.as_mut(), r.net.entities.own_id == Some(id)) else { return };
        if own {
            let Some(b) = self.body.as_mut() else { return };
            w.player_wake_up_client(b, true);
            self.pos = (b.base.x, b.base.y, b.base.z);
        } else if let Some(Entity::Player(p)) = r.net.entities.map.get_mut(&id).map(|e| &mut e.entity) {
            w.player_wake_up_client(p, false);
        }
    }

    /// `GameGui.render`'s darkening while asleep: up to 220/255 black-blue over 100 ticks, back down in the 10 after waking.
    pub(super) fn render_sleep_fade(&self, ctx: &mut Ctx, width: i32, height: i32) {
        let time = self.sleeping_time();
        if time <= 0 {
            return;
        }
        unsafe {
            gl::Disable(gl::DEPTH_TEST);
            gl::Disable(gl::ALPHA_TEST);
        }
        let mut f = time as f32 / 100.0;
        if f > 1.0 {
            f = 1.0 - (time - 100) as f32 / 10.0;
        }
        let color = (((220.0 * f) as i32) << 24) | 1052704;
        unsafe { gl::Enable(gl::BLEND) };
        crate::gui::fill(&mut ctx.tess, 0, 0, width, height, color);
        unsafe {
            gl::Disable(gl::BLEND);
            gl::Enable(gl::ALPHA_TEST);
            gl::Enable(gl::DEPTH_TEST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::chunk::Chunk;

    const BED: i32 = 26;

    /// A client world (`isMultiplayer`, daylight) with stone under y = 64 and a bed at (8, 64, 8) / (8, 64, 9) facing south
    /// (head at +z), and a body standing next to it.
    fn world_with_bed() -> (World, Box<PlayerEntity>) {
        let mut w = World::new(true);
        w.is_multiplayer = true;
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        for cx in 0..2 {
            for cz in 0..2 {
                w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        w.set_block_with_metadata(8, 64, 8, BED, 0, 0);
        w.set_block_with_metadata(8, 64, 9, BED, 8, 0);
        let mut b = crate::survival::make_body(&mut w, "Tester", (7, 64, 8), false);
        for _ in 0..10 {
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
        }
        w.ambient_darkness = 0;
        (w, b)
    }

    /// `ClientNetworkHandler.handlePlayerSleep` -> `PlayerEntity.trySleep`: the own body lies on the pillow (0.2 x 0.2, eyes 0.2,
    /// 0.9375 over the bed's block, the head end's 0.9 of the way), and the client's tick does not get it up again by daylight
    /// (`PlayerEntity.tick` checks the bed and the sun only when `!world.isMultiplayer`).
    #[test]
    fn the_sleep_packet_puts_the_own_body_in_the_bed_and_the_clients_tick_leaves_it_there() {
        let (mut w, mut b) = world_with_bed();
        assert!(!b.living.sleeping);
        w.player_try_sleep_client(&mut b, 8, 64, 9);
        assert!(b.living.sleeping);
        assert_eq!((b.sleeping_pos, b.sleeping_time), (Some((8, 64, 9)), 0));
        assert_eq!((b.base.width, b.base.height, b.base.eye_height), (0.2, 0.2, 0.2));
        assert_eq!((b.base.x, b.base.y, b.base.z), (8.0 + 0.5f32 as f64, (64.0f32 + 0.9375f32) as f64, (9.0f32 + 0.9f32) as f64));
        assert_eq!((b.base.velocity_x, b.base.velocity_y, b.base.velocity_z), (0.0, 0.0, 0.0));
        // (a daylight client world: the server's check would get it up at once)
        for i in 1..=20 {
            w.player_travel_input(&mut b, 0.0, 0.0, false, false, false);
            assert!(b.living.sleeping, "tick {i}");
            assert_eq!(b.sleeping_time, i);
        }
        assert_eq!(w.get_block_metadata(8, 64, 9) & 4, 0, "a client does not mark the bed occupied itself");
    }

    /// `trySleep` on a player riding: off the vehicle first (`startRiding(null)`).
    #[test]
    fn a_rider_who_goes_to_sleep_leaves_the_vehicle() {
        let (mut w, mut b) = world_with_bed();
        b.base.vehicle = Some(12345);
        b.base.riding_pitch_delta = 1.5;
        b.base.riding_yaw_delta = 2.5;
        w.player_try_sleep_client(&mut b, 8, 64, 9);
        assert_eq!((b.base.vehicle, b.base.riding_pitch_delta, b.base.riding_yaw_delta), (None, 0.0, 0.0));
        assert!(b.living.sleeping);
    }

    /// `handleEntityAnimation` 3: `wakeUp(false, false, false)` - the size and the eye height of the player's class (the own player
    /// 1.62, another player 0), the bed no longer occupied, the spawn point not set, the timer at 100 (the fade back).
    #[test]
    fn the_wake_animation_gets_the_player_up_with_the_clients_eye_height() {
        for (own, eye) in [(true, 1.62f32), (false, 0.0f32)] {
            let (mut w, mut b) = world_with_bed();
            w.player_try_sleep_client(&mut b, 8, 64, 9);
            w.set_block_metadata(8, 64, 9, 8 | 4, 4);
            b.spawn_point = None;
            w.player_wake_up_client(&mut b, own);
            assert!(!b.living.sleeping);
            assert_eq!((b.base.width, b.base.height, b.base.eye_height), (0.6, 1.8, eye));
            assert_eq!(b.sleeping_time, 100);
            assert_eq!(b.spawn_point, None, "wakeUp(false, false, false) sets no spawn point");
            assert_eq!(w.get_block_metadata(8, 64, 9) & 4, 0, "the bed is free again");
            // the spot beside the bed (`BedBlock.getSpawnPoint`), the player's eye height over its block
            let (sx, sy, sz) = w.bed_spawn_point(8, 64, 9, 0).expect("a spot beside the bed");
            assert_eq!((b.base.x, b.base.y, b.base.z), ((sx as f32 + 0.5f32) as f64, ((sy as f32 + eye) + 0.1f32) as f64, (sz as f32 + 0.5f32) as f64));
        }
    }
}

