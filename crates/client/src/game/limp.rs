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
        self.own_limp().is_some_and(|l| l.is_limp()) || self.own_streamed().is_some_and(|s| s.is_limp())
    }

    /// RAGDOLL V2: the own body the server simulates.
    fn own_streamed(&self) -> Option<&crate::ragdoll::stream::Streamed> {
        let id = self.body.as_ref()?.base.id;
        self.ragdoll.streamed.get(&id)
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
        // RAGDOLL V2: a server that simulates ragdolls is asked (the get-up is queued there while the body falls or tumbles)
        if self.remote.as_ref().is_some_and(|r| r.net.ragdoll_physics) {
            let limp = self.own_streamed().is_some_and(|s| s.is_limp());
            let st = self.limp_status(ctx);
            let seed = if limp { None } else { self.collapse_seed() };
            let blocked = self.is_dead() || self.sleeping() || st.is_none_or(|st| st.spectator || st.riding);
            if let Some(r) = self.remote.as_mut() {
                if limp {
                    r.net.send_ragdoll(mc_net::ragdoll_channel::Up::GetUp);
                } else if !blocked {
                    // (the body falls over from the pose and the speed it has now: mid-stride, carrying the run)
                    let from = seed.map_or(mc_net::ragdoll_channel::Up::Collapse, mc_net::ragdoll_channel::Up::CollapseFrom);
                    r.net.send_ragdoll(from);
                    self.ragdoll_moves_down = st.is_some_and(|st| st.move_down);
                }
            }
            return;
        }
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
        let anim = self.own_anim();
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

    /// The animation inputs of the own player's model now (the limb swing, the head's turn, the arm that holds an item).
    fn own_anim(&self) -> crate::entity_model::Anim {
        let Some(b) = self.body.as_ref() else { return Default::default() };
        let held = self.player.borrow().selected_stack().is_some();
        crate::entity_model::Anim {
            walk: b.living.walk_animation_progress,
            speed: b.living.walk_animation_speed.min(1.0),
            bob: b.base.ticks as f32,
            // (the drawn head turn is the difference wrapped to a half turn: the raw one may be any number of turns)
            yaw: (b.living.head_yaw - b.living.body_yaw + 180.0).rem_euclid(360.0) - 180.0,
            pitch: b.living.pitch,
            attack: 0.0,
            item_right: i32::from(held),
            ..Default::default()
        }
    }

    /// RAGDOLL V2: what the server needs to start the body where the player is: the model's yaw, the speed this tick and the part angles of the
    /// model as it is drawn (the walk cycle's limbs, the head's turn).
    fn collapse_seed(&self) -> Option<mc_net::ragdoll_channel::Seed> {
        let b = self.body.as_ref()?;
        let mut h = crate::entity_model::Humanoid::biped(0.0);
        h.setup(&self.own_anim());
        let poses = ragdoll::poses_of(&h);
        Some(mc_net::ragdoll_channel::Seed {
            yaw: b.living.body_yaw,
            // (the move of the last tick: the game's own `prev` / `pos` of the body, `base.prev_x` is not kept on the client)
            vel: [(self.pos.0 - self.prev.0) as f32, (self.pos.1 - self.prev.1) as f32, (self.pos.2 - self.prev.2) as f32],
            angles: std::array::from_fn(|i| poses[ragdoll::pose::MODEL_INDEX[i]].rot),
        })
    }

    /// The perspective the collapse replaced comes back (the get-up began or the body ended).
    fn release_limp_camera(&mut self) {
        if let Some(p) = self.ragdoll_perspective.take() {
            self.perspective = p;
        }
    }

    /// Once a tick, after the entity's: the body's physics, the get-up triggers and the end conditions.
    pub(super) fn ragdoll_tick(&mut self, ctx: &Ctx) {
        if !self.ragdoll.streamed.is_empty() {
            self.streamed_tick(ctx);
        }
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

    /// RAGDOLL V2: `MCRS|Ragdoll` from the server: a body's pose (the first one starts it: the own one takes the F5 view and the input) or its end.
    pub(super) fn ragdoll_event(&mut self, r: &mut super::remote::RemoteGame, m: mc_net::ragdoll_channel::Down) {
        use mc_net::ragdoll_channel::Down;
        let entity = match &m {
            Down::Pose { entity, .. } | Down::End { entity, .. } => *entity,
        };
        let own = r.net.entities.own_id == Some(entity);
        let found = if own {
            self.body.as_ref().map(|b| (b.base.id, b.living.body_yaw, b.base.height as f64 * 0.5))
        } else {
            r.net.entities.map.get(&entity).and_then(|e| {
                let b = e.entity.base();
                living_of(&e.entity).map(|l| (b.id, l.body_yaw, b.height as f64 * 0.5))
            })
        };
        let Some((id, yaw, half)) = found else { return };
        match m {
            Down::Pose { flags, feet, parts, .. } => {
                if let Some(limp) = self.ragdoll.streamed.get(&id).map(|s| s.is_limp()) {
                    if own && !limp {
                        self.take_limp_camera();
                    }
                    if let Some(s) = self.ragdoll.streamed.get_mut(&id) {
                        s.pose(feet, flags, &parts);
                    }
                } else {
                    if own {
                        self.take_limp_camera();
                    } else if let Some(w) = self.world.as_mut() {
                        // (a corpse or a dead player's body stays past its 20th death tick until the end)
                        w.ragdoll_hold.insert(id);
                    }
                    eprintln!("[ragdoll] body of entity {entity} starts ({} parts{})", parts.len(), if own { ", own" } else { "" });
                    self.ragdoll.streamed.insert(id, crate::ragdoll::stream::Streamed::new(feet, flags, &parts, yaw, half));
                }
            }
            Down::End { feet, .. } => {
                eprintln!("[ragdoll] body of entity {entity} ends");
                if let Some(s) = self.ragdoll.streamed.get_mut(&id) {
                    s.end(feet);
                }
                if let Some(w) = self.world.as_mut() {
                    w.ragdoll_hold.remove(&id);
                }
                if let Some(e) = r.net.entities.map.get_mut(&entity) {
                    if let Some(l) = living_of_mut(&mut e.entity) {
                        if l.death_ticks >= 20 {
                            // (released: the next death tick is the 20th, the body goes with the puffs)
                            l.death_ticks = 19;
                        }
                    }
                }
                if own {
                    self.release_limp_camera();
                    self.put_own_at(feet);
                }
            }
        }
    }

    /// The F5 view on the own body (the perspective it had comes back at the end).
    fn take_limp_camera(&mut self) {
        self.end_orbit();
        self.ragdoll.map.clear();
        if self.ragdoll_perspective.is_none() {
            self.ragdoll_perspective = Some(self.perspective);
        }
        self.perspective = 1;
    }

    /// The own entity at these feet, standing still.
    fn put_own_at(&mut self, feet: [f64; 3]) {
        if let Some(b) = self.body.as_mut() {
            let eye = b.base.y - b.base.shape.min_y;
            b.base.set_position(feet[0], feet[1] + eye, feet[2]);
            (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z) = (0.0, 0.0, 0.0);
            b.base.fall_distance = 0.0;
            self.pos = (b.base.x, b.base.y, b.base.z);
        }
    }

    /// RAGDOLL V2, once a tick: the drawing moves on, ended bodies and bodies of entities that are gone go, the own entity is where the body is,
    /// a movement key pressed while limp asks for the get-up.
    fn streamed_tick(&mut self, ctx: &Ctx) {
        let own_id = self.body.as_ref().map(|b| b.base.id);
        let alive: std::collections::HashSet<u64> = match self.remote.as_ref() {
            Some(r) => r.net.entities.map.values().map(|e| e.entity.base().id).chain(own_id).collect(),
            None => Default::default(),
        };
        let mut gone = Vec::new();
        for (id, s) in self.ragdoll.streamed.iter_mut() {
            if s.tick() || !alive.contains(id) {
                gone.push(*id);
            }
        }
        for id in gone {
            self.ragdoll.streamed.remove(&id);
            if let Some(w) = self.world.as_mut() {
                w.ragdoll_hold.remove(&id);
            }
            if Some(id) == own_id {
                self.release_limp_camera();
            }
        }
        let Some(s) = self.own_streamed() else { return };
        let (limp, feet) = (s.is_limp(), s.feet);
        if !limp {
            return;
        }
        self.put_own_at(feet);
        let move_down = self.limp_status(ctx).is_some_and(|st| st.move_down);
        if move_down && !self.ragdoll_moves_down {
            if let Some(r) = self.remote.as_mut() {
                r.net.send_ragdoll(mc_net::ragdoll_channel::Up::GetUp);
            }
        }
        self.ragdoll_moves_down = move_down;
    }
}

fn living_of(e: &Entity) -> Option<&mc_core::entity::LivingBase> {
    match e {
        Entity::Player(p) => Some(&p.living),
        Entity::PathMob(m) => Some(&m.living),
        _ => None,
    }
}

fn living_of_mut(e: &mut Entity) -> Option<&mut mc_core::entity::LivingBase> {
    match e {
        Entity::Player(p) => Some(&mut p.living),
        Entity::PathMob(m) => Some(&mut m.living),
        _ => None,
    }
}
