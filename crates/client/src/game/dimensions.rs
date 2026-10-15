//! Portals and dimensions in the sandbox (D169): the Nether and the End are further `World`s next to the overworld, put in the
//! slot of `Game::world` while the body is in them - what `crates/mc-server/src/dimension.rs` does for the one player of the
//! integrated server (`PlayerManager.changeDimension`): the portal timer (the step of `Entity.baseTick` hoisted before the
//! tick), the coordinates scaled by 8, the `PortalForcer` finding or building the portal on the other side, the End's
//! obsidian platform, the way out of the End (the credits are skipped: a message, and the respawn of
//! `PlayerManager.respawn(player, 0, true)`).

use super::*;

impl Game {
    /// `Entity.baseTick`'s portal step would call `changeDimension`: in a portal for the whole time (80 ticks, none in creative).
    pub(super) fn portal_due(b: &PlayerEntity) -> bool {
        let max = if b.abilities.invulnerable { 0 } else { 80 };
        b.base.in_portal && b.base.portal_time >= max
    }

    /// The dimension's world, made on first use: `new ServerWorld(.., dimension)` over the overworld's seed and settings.
    fn make_dimension(&mut self, dim: i32) -> Option<Box<World>> {
        let overworld = self.world.as_ref()?;
        let seed = overworld.source.as_ref()?.seed;
        let random_seed = crate::clock_seed();
        let mut w = match dim {
            -1 => World::new_nether_of(overworld, seed, random_seed),
            1 => World::new_end_of(overworld, seed, random_seed),
            _ => return None,
        };
        // (live play: the unseeded Randoms from the clock; nobody listens to the entity events)
        w.random_tick_lcg = (random_seed >> 8) as i32;
        w.ambient_sound_cooldown = 0;
        // a save: the dimension's chunks are read from and written to its folder
        if let Some(dir) = &self.save_dir {
            w.storage = Some(mc_core::world::storage::RegionStorage::new(dir.join(if dim == -1 { "DIM-1" } else { "DIM1" })));
        }
        w.log_changes = false;
        w.track_dirty = true;
        w.dirty.clear();
        w.light_dirty.clear();
        Some(Box::new(w))
    }

    /// Puts dimension `dim` in the slot of `self.world` (and the world that was there among the others): the statics the worlds
    /// share (counters, Randoms) carry over, the other dimensions' time is the overworld's (which goes on by the ticks the body was
    /// away), the chunk renderer starts over. False when that dimension cannot be made.
    pub(super) fn swap_world_to(&mut self, dim: i32) -> bool {
        let Some(cur) = self.world.as_ref() else { return false };
        if cur.dimension == dim {
            return true;
        }
        let mut next = match self.others.iter().position(|o| o.dimension == dim) {
            Some(k) => self.others.remove(k),
            None => match self.make_dimension(dim) {
                Some(w) => w,
                None => return false,
            },
        };
        let cur = self.world.take().expect("the world");
        next.put_statics(cur.take_statics());
        if cur.dimension == 0 {
            self.overworld_clock = (cur.time, cur.day_time);
            self.left_overworld_at = self.sim_ticks;
        }
        if next.dimension == 0 {
            // the overworld went on while nobody was in it (the time of day, not the rest)
            let away = (self.sim_ticks - self.left_overworld_at) as i64;
            next.time += away;
            next.day_time += away;
        } else {
            next.time = self.overworld_clock.0;
            next.day_time = self.overworld_clock.1;
        }
        next.dirty.clear();
        next.light_dirty.clear();
        next.track_dirty = true;
        next.difficulty = cur.difficulty;
        next.set_allowed_mob_spawns(cur.spawn_monsters, cur.spawn_animals);
        self.others.push(cur);
        self.known = next.chunk_map().keys().copied().collect();
        // (the player joins the other world's chunk map: `addPlayer` again)
        self.view.reset();
        self.load_queue.clear();
        self.world = Some(next);
        // the chunk meshes belong to the old world
        self.renderer.clear_world();
        self.mesh.reload(render_world::chunk_count(self.view_distance));
        let keys: Vec<(i32, i32)> = self.known.iter().copied().collect();
        for (x, z) in keys {
            for sy in 0..16 {
                self.mesh.mark_section((x, sy, z));
            }
        }
        self.mob_line.clear();
        self.target = None;
        self.mining.stop();
        true
    }

    /// The body as the integrated server's player entity (`y` is the feet, as `ServerPlayerEntity` has it), for `f`; the client's
    /// eye height is put back after.
    pub(super) fn server_view<R>(&mut self, f: impl FnOnce(&mut Self, &mut PlayerEntity) -> R) -> Option<R> {
        let mut b = self.body.take()?;
        vehicles::to_server_view(&mut b);
        let r = f(self, &mut b);
        vehicles::to_client_view(&mut b);
        self.pos = (b.base.x, b.base.y, b.base.z);
        self.prev = self.pos;
        self.yaw = b.base.yaw;
        self.pitch = b.living.pitch;
        self.body = Some(b);
        Some(r)
    }

    /// `ServerPlayerEntity.changeDimension(to)` through `PlayerManager.changeDimension`: the overworld and the Nether swap places (x
    /// and z scaled by 8), the overworld leads to the End (the forced spawn point at 100, 50, 0, facing 90). The `PortalForcer` of
    /// the destination finds the portal near the new position or builds one; in the End the obsidian platform is made.
    pub(super) fn change_dimension(&mut self, to: i32) {
        let Some(from) = self.world.as_ref().map(|w| w.dimension) else { return };
        if !matches!((from, to), (0, -1) | (-1, 0) | (0, 1)) {
            self.say(format!("Not ported: changing dimension from {from} to {to}"));
            return;
        }
        self.drop_player_entity();
        self.stop_using();
        let moved = self.server_view(|g, b| {
            let (ox, oy, oz, oyaw) = (b.base.x, b.base.y, b.base.z, b.base.yaw);
            let (nx, y, nz, yaw) = match to {
                1 => (100.0, 50.0, 0.0, 90.0f32),
                -1 => (ox / 8.0, oy, oz / 8.0, oyaw),
                _ => (ox * 8.0, oy, oz * 8.0, oyaw),
            };
            let pitch = b.living.pitch;
            World::set_position_and_angles(&mut b.base, &mut b.living, nx, y, nz, yaw, pitch);
            if !g.swap_world_to(to) {
                return false;
            }
            b.base.dimension = to;
            // the destination takes the player at the clamped coordinates: its chunk is generated, its forcer places it
            let cx = (nx as i32).clamp(-29999872, 29999872) as f64;
            let cz = (nz as i32).clamp(-29999872, 29999872) as f64;
            let w = g.world.as_mut().expect("the destination");
            w.load_chunk((cx as i32) >> 4, (cz as i32) >> 4);
            World::set_position_and_angles(&mut b.base, &mut b.living, cx, y, cz, yaw, pitch);
            w.portal_on_dimension_changed(b, ox, oy, oz, oyaw);
            let (x, z) = ((b.base.x as i32) >> 4, (b.base.z as i32) >> 4);
            w.load_chunk(x, z);
            b.base.fall_distance = 0.0;
            true
        });
        if moved != Some(true) {
            return;
        }
        self.walk = WalkClient::default();
        if let Some(w) = self.world.as_mut() {
            w.portal_step_done = true;
        }
        let name = match to {
            -1 => "the Nether",
            1 => "the End",
            _ => "the Overworld",
        };
        self.say(format!("Entered {name}."));
    }

    /// The portal step of `Entity.baseTick` for the body, at the start of its tick (the server hoists it the same way): when it is
    /// due the body changes dimension and the rest of the tick runs there. True when it did.
    pub(super) fn portal_before_tick(&mut self) -> bool {
        let Some(b) = self.body.as_mut() else { return false };
        if !Self::portal_due(b) || b.living.health <= 0.0 {
            return false;
        }
        let invulnerable = b.abilities.invulnerable;
        if !World::portal_step(&mut b.base, invulnerable) {
            return false;
        }
        let from = self.world.as_ref().map_or(0, |w| w.dimension);
        self.change_dimension(if from == -1 { 0 } else { -1 });
        true
    }

    /// `EndPortalBlock.onEntityCollision` for the body, after the move that touched the block: in the overworld the way into the
    /// End, in the End the way out (the credits, then the respawn).
    pub(super) fn end_portal_after_tick(&mut self) {
        let Some(w) = self.world.as_mut() else { return };
        if !w.end_portal_hit {
            return;
        }
        w.end_portal_hit = false;
        match w.dimension {
            0 => self.change_dimension(1),
            1 => self.leave_the_end(),
            _ => self.say("Not ported: an end portal in the Nether"),
        }
    }

    /// `ServerPlayerEntity.changeDimension(1)` of a player in the End, then the client's answer to the credits
    /// (`ClientStatus 1`): `PlayerManager.respawn(player, 0, true)` - a new player at the overworld's spawn point (its bed's), the
    /// inventory and experience kept. The end poem itself is skipped.
    pub(super) fn leave_the_end(&mut self) {
        self.drop_player_entity();
        let creative = self.player.borrow().creative;
        if !self.swap_world_to(0) {
            return;
        }
        let Some(old) = self.body.take() else { return };
        let Some(w) = self.world.as_mut() else { return };
        let mut b = survival::respawn(w, &old, creative);
        b.xp = old.xp;
        b.xp_level = old.xp_level;
        b.xp_progress = old.xp_progress;
        b.score = old.score;
        b.living.health = old.living.health;
        b.food_level = old.food_level;
        b.saturation = old.saturation;
        b.spawn_point = old.spawn_point;
        b.respawn_forced = old.respawn_forced;
        b.spawn_protection_ticks = 0;
        self.pos = (b.base.x, b.base.y, b.base.z);
        self.prev = self.pos;
        self.yaw = 0.0;
        self.pitch = 0.0;
        self.body = Some(b);
        self.walk = WalkClient::default();
        self.say("You have beaten the game - the end poem is skipped.");
    }
}
