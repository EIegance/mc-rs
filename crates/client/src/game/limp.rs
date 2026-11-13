//! RAGDOLL, the game's side (docs/extensions/ragdoll/PLAN.md, RD-1): the key, the camera, the input block and the body's tick for the own
//! player. The physics is `crate::ragdoll`; the body is drawn from the frames `Bodies::publish` hands the renderer each frame.
//!
//! While limp the player stands still on the server's side (no key moves it, none attacks, uses or drops: `input_blocked`), the view is
//! the F5 view behind the player (the perspective it had comes back at the get-up), and the ragdoll lies where the physics left it, held near
//! the entity by a soft anchor. What ends it: the key again or a movement / jump key (the blend), death, a respawn, a dimension change, a
//! move of more than 8 blocks (a teleport), spectator mode, sleeping, mounting, leaving the world.

use super::*;
use crate::ragdoll::{self, pose::Root, End, Limp, Status};

impl Game {
    /// The own body is limp (not yet getting up): no walking, attacking, using, dropping, inventory.
    pub fn limp(&self) -> bool {
        self.own_limp().is_some_and(|l| l.is_limp())
    }

    /// Input that acts on the player is blocked: the orbit view or a limp body.
    pub fn input_blocked(&self) -> bool {
        self.orbit.is_some() || self.limp()
    }

    fn own_limp(&self) -> Option<&Limp> {
        let id = self.body.as_ref()?.base.id;
        self.ragdoll.map.get(&id)
    }

    /// What a body is told this tick.
    fn limp_status(&self, ctx: &Ctx) -> Option<Status> {
        let b = self.body.as_ref()?;
        let w = self.world.as_ref()?;
        let down = |i: usize| ctx.keys_down.contains(&ctx.options.keys[i].code);
        Some(Status {
            feet: [b.base.x, b.base.shape.min_y, b.base.z],
            dimension: w.dimension,
            entity: b.base.id,
            dead: self.is_dead(),
            spectator: b.is_spectator(),
            sleeping: b.living.sleeping,
            riding: b.base.vehicle.is_some(),
            move_down: [2, 3, 4, 5, 6].into_iter().any(down),
        })
    }

    /// The ragdoll key (no screen open): collapses the player, or starts the get-up. Does nothing outside a server game, dead, asleep, riding
    /// or in spectator mode.
    pub fn toggle_ragdoll(&mut self, ctx: &Ctx) {
        if let Some(l) = self.own_limp() {
            if l.is_limp() {
                let id = self.body.as_ref().map(|b| b.base.id);
                if let Some(l) = id.and_then(|id| self.ragdoll.map.get_mut(&id)) {
                    l.get_up();
                }
                self.release_limp_camera();
            }
            return;
        }
        if self.remote.is_none() || self.is_dead() || self.sleeping() {
            return;
        }
        let Some(st) = self.limp_status(ctx) else { return };
        if st.spectator || st.riding {
            return;
        }
        let Some(b) = self.body.as_ref() else { return };
        // the pose the player has now: the model as the renderer poses it, from the entity's feet, turned by the body's yaw
        let yaw0 = b.living.body_yaw;
        let held = self.player.borrow().selected_stack().is_some();
        let anim = crate::entity_model::Anim {
            walk: b.living.walk_animation_progress,
            speed: b.living.walk_animation_speed.min(1.0),
            bob: b.base.ticks as f32,
            yaw: b.living.head_yaw - b.living.body_yaw,
            pitch: b.living.pitch,
            attack: 0.0,
            item_right: i32::from(held),
            ..Default::default()
        };
        let root = Root { origin: [b.base.x, b.base.y - b.base.eye_height as f64, b.base.z], yaw_deg: yaw0 as f64 };
        let frames = ragdoll::start_frames(&anim, &root);
        let vel = [b.base.velocity_x, b.base.velocity_y, b.base.velocity_z];
        let seed = (self.age as u32).wrapping_mul(2654435761) ^ (b.base.x.to_bits() as u32);
        let limp = Limp::start(&ragdoll::pose::player_rig(), frames, &st, vel, seed, yaw0);
        let id = st.entity;
        // (the orbit view gives way: the view is the F5 one while limp)
        self.end_orbit();
        self.ragdoll_perspective = Some(self.perspective);
        self.perspective = 1;
        self.ragdoll.map.insert(id, limp);
    }

    /// The perspective the collapse replaced comes back (the get-up began or the body ended).
    fn release_limp_camera(&mut self) {
        if let Some(p) = self.ragdoll_perspective.take() {
            self.perspective = p;
        }
    }

    /// Once a tick, after the entity's: the body's physics, the get-up triggers and the end conditions.
    pub(super) fn ragdoll_tick(&mut self, ctx: &Ctx) {
        if self.ragdoll.map.is_empty() {
            return;
        }
        let Some(st) = self.limp_status(ctx) else {
            // no body or no world (a disconnect, a dimension change in flight)
            self.ragdoll.clear();
            self.release_limp_camera();
            return;
        };
        let Some(mut limp) = self.ragdoll.map.remove(&st.entity) else {
            // (another entity's body, or none for the body now: the player respawned)
            self.ragdoll.clear();
            self.release_limp_camera();
            return;
        };
        let end = match self.world.as_mut() {
            Some(w) => limp.tick(&st, &mut |b| w.get_block_collisions(b)),
            None => Some(End::Dimension),
        };
        if !limp.is_limp() {
            self.release_limp_camera();
        }
        match end {
            None => {
                self.ragdoll.map.insert(st.entity, limp);
            }
            Some(_) => {
                self.ragdoll.clear();
                self.release_limp_camera();
            }
        }
    }
}
