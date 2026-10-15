//! Scripted sandbox scenes for the vehicles, portals and the End (`MC_SANDBOX_VEHICLES=<mode>`), for screenshots and for
//! checking the integration without a mouse: a line-up of the new entities, a rail loop with a rider, a boat ride, a
//! lit portal, the End with the dragon.

use super::*;
use mc_core::entity::{Entity, MobKind};

impl Game {
    /// A flat grass patch around the camera (loaded chunks only), `x0 - 12 ..= x0 + 12` by `z0 - 4 ..= z0 + 18`: returns
    /// `(x0, ground, z0)`.
    pub(super) fn flat_patch(&mut self) -> Option<(i32, i32, i32)> {
        let w = self.world.as_mut()?;
        let (x0, z0) = (self.pos.0.floor() as i32, self.pos.2.floor() as i32);
        let ground = (0..256).rev().find(|&y| matches!(w.get_block(x0, y, z0), 1 | 2 | 3 | 12 | 13)).unwrap_or(64);
        for cx in ((x0 - 14) >> 4)..=((x0 + 14) >> 4) {
            for cz in ((z0 - 6) >> 4)..=((z0 + 20) >> 4) {
                if !w.is_chunk_loaded_at(cx, cz) {
                    let _ = catch_unwind(AssertUnwindSafe(|| w.load_chunk(cx, cz)));
                }
            }
        }
        for dx in -12..=12 {
            for dz in -4..=18 {
                for dy in 1..=10 {
                    w.set_block_with_metadata(x0 + dx, ground + dy, z0 + dz, 0, 0, 3);
                }
                w.set_block_with_metadata(x0 + dx, ground, z0 + dz, 2, 0, 3);
                w.set_block_with_metadata(x0 + dx, ground - 1, z0 + dz, 3, 0, 3);
            }
        }
        w.difficulty = 0;
        Some((x0, ground, z0))
    }

    /// Adds a pinned line-up entity (`pin_mobs` keeps it in place; special 20 also pins its height).
    fn pin(&mut self, e: Entity, p: (f64, f64, f64), yaw: f32) {
        let Some(w) = self.world.as_mut() else { return };
        if let Some(id) = w.add_entity_id(e) {
            self.mob_line.push((id, p, yaw, -1.0, 20));
        }
    }

    /// `MC_SANDBOX_VEHICLES=show`: carts on rails (one with a chest), a boat on a pool, an ender crystal, an eye of ender, a
    /// firework rocket, an experience bottle and item frames on a wall, in front of the camera.
    pub(super) fn scripted_vehicles(&mut self, mode: &str) {
        if self.age == 20 && mode == "show" {
            self.scene_show();
        } else if mode == "cart" || mode == "boat" || mode == "pig" || mode == "horse" {
            self.scene_ride(mode);
        } else if mode == "portal" || mode == "end" {
            self.scene_travel(mode);
        } else if self.age == 20 && mode == "blocks" {
            self.scene_blocks();
        } else if self.age == 20 && mode == "dragon" {
            self.scene_dragon();
        } else if self.age > 20 && mode == "dragon" {
            // the flight history is held (the dragon's own tick would push its pinned heading into it)
            let Some(w) = self.world.as_mut() else { return };
            for e in w.entity_map.values_mut() {
                if let Entity::PathMob(m) = e {
                    if let Some(d) = m.living.dragon.as_mut() {
                        for (i, seg) in d.segments.iter_mut().enumerate() {
                            seg[0] = 180.0 + (i as f64) * 0.8;
                            seg[1] = m.base.y + (i as f64) * 0.15;
                        }
                        d.latest_segment = 63;
                    }
                }
            }
        } else if self.age == 40 {
            if let Some(w) = self.world.as_ref() {
                for e in w.entities() {
                    if let Entity::Boat(b) = e {
                        eprintln!("[vehicles] boat at {:.2} {:.2} {:.2} removed={} in_water={}", b.base.x, b.base.y, b.base.z, b.base.removed, b.in_water);
                    }
                }
            }
        }
    }

    fn scene_show(&mut self) {
        use mc_core::entity::{CrystalEntity, EnderEyeEntity, FireworkEntity, ThrownEntity, ThrownKind};
        let Some((x0, ground, z0)) = self.flat_patch() else { return };
        let gy = ground as f64 + 1.0;
        let (cx, cz) = (x0 as f64 + 0.5, z0 as f64 + 0.5);
        {
            let w = self.world.as_mut().unwrap();
            // rails along x at z0 + 5 (powered rail and plain rail; metadata 1: east-west), the carts on them
            for dx in -11..=-3 {
                w.set_block_with_metadata(x0 + dx, ground + 1, z0 + 5, 66, 1, 3);
            }
            // a pool for the boat
            for dx in 1..=4 {
                for dz in 4..=7 {
                    w.set_block_with_metadata(x0 + dx, ground, z0 + dz, 9, 0, 3);
                }
            }
            // a stone wall for the item frames
            for dx in -5..=5 {
                for dy in 1..=4 {
                    w.set_block_with_metadata(x0 + dx, ground + dy, z0 + 12, 1, 0, 3);
                }
            }
        }
        let carts = [(-9.5, 0), (-6.5, 1)];
        for (dx, variant) in carts {
            let w = self.world.as_ref().unwrap();
            let e = w.new_minecart(variant, cx + dx, gy + 0.0625, cz + 5.0);
            self.pin(e, (cx + dx, gy + 0.0625, cz + 5.0), 90.0);
        }
        // (a boat's position is the middle of its model: 0.3 above its floor)
        let boat = self.world.as_ref().unwrap().new_boat(cx + 3.0, gy - 0.05, cz + 5.5);
        self.pin(boat, (cx + 3.0, gy - 0.05, cz + 5.5), 20.0);
        let boat2 = self.world.as_ref().unwrap().new_boat(cx - 1.5, gy + 0.3, cz + 6.5);
        self.pin(boat2, (cx - 1.5, gy + 0.3, cz + 6.5), -40.0);
        let seed = self.world.as_ref().unwrap().entity_randoms;
        let mut crystal = CrystalEntity::new(seed);
        crystal.place(cx + 7.0, gy, cz + 5.5, 0.0);
        let y = crystal.base.y;
        self.pin(Entity::Crystal(crystal), (cx + 7.0, y, cz + 5.5), 0.0);
        let eye = EnderEyeEntity::new(cx - 3.0, gy + 1.2, cz + 3.0, seed);
        self.pin(Entity::EnderEye(eye), (cx - 3.0, gy + 1.2, cz + 3.0), 0.0);
        let rocket = FireworkEntity::new(cx - 1.5, gy + 1.2, cz + 3.0, None, seed);
        self.pin(Entity::Firework(rocket), (cx - 1.5, gy + 1.2, cz + 3.0), 0.0);
        let bottle = ThrownEntity::new(ThrownKind::XpBottle, cx, gy + 1.2, cz + 3.0, seed);
        self.pin(Entity::Thrown(bottle), (cx, gy + 1.2, cz + 3.0), 0.0);
        // item frames on the wall's south face, each with something in it (the last one empty)
        let items = [(267, 0), (5, 0), (345, 0), (260, 0), (347, 0)];
        {
            let w = self.world.as_mut().unwrap();
            let mut body = survival::make_body(w, "Player", (x0, ground, z0), true);
            for (i, (id, meta)) in items.iter().chain([(0, 0)].iter()).enumerate() {
                let x = x0 - 5 + i as i32 * 2;
                let mut stack = ItemStack::new(389, 1, 0);
                w.decoration_item_use_on(&mut body, &mut stack, x, ground + 2, z0 + 12, 2);
                if *id != 0 {
                    let frame = w.entities().filter_map(|e| if let Entity::Hanging(h) = e { Some(h.base.id) } else { None }).max();
                    if let Some(fid) = frame {
                        if let Some(Entity::Hanging(h)) = w.entity_map.get_mut(&fid) {
                            if let mc_core::entity::HangingKind::ItemFrame { item, rotation, .. } = &mut h.kind {
                                *item = Some(ItemStack::new(*id, 1, *meta));
                                *rotation = (i % 4) as i32;
                            }
                        }
                    }
                }
            }
        }
        self.pos = (cx, gy + 1.62 + 1.0, cz - 1.5);
        self.yaw = 0.0;
        self.pitch = 12.0;
        self.focus_camera((cx, gy, cz));
        self.remesh_now();
    }

    /// `MC_SANDBOX_VEHICLES=blocks`: three mob spawners (a zombie, a skeleton, a spider), a beacon on an iron pyramid and a lit
    /// end portal in its frame.
    fn scene_blocks(&mut self) {
        use mc_core::block_entity::BlockEntity;
        let Some((x0, ground, z0)) = self.flat_patch() else { return };
        let gy = ground as f64 + 1.0;
        let (cx, cz) = (x0 as f64 + 0.5, z0 as f64 + 0.5);
        let w = self.world.as_mut().unwrap();
        for (i, ty) in ["Zombie", "Skeleton", "Spider"].into_iter().enumerate() {
            let (x, z) = (x0 - 9 + i as i32 * 3, z0 + 6);
            w.set_block_with_metadata(x, ground + 1, z, 52, 0, 3);
            if let Some(BlockEntity::MobSpawner(sp)) = w.get_block_entity(x, ground + 1, z) {
                sp.entity_type = ty.to_string();
                sp.delay = 20;
            }
        }
        // a beacon over a 3 x 3 iron layer
        let (bx, bz) = (x0 + 8, z0 + 8);
        for dx in -1..=1 {
            for dz in -1..=1 {
                w.set_block_with_metadata(bx + dx, ground, bz + dz, 42, 0, 3);
            }
        }
        w.set_block_with_metadata(bx, ground + 1, bz, 138, 0, 3);
        if let Some(BlockEntity::Beacon { levels, active, .. }) = w.get_block_entity(bx, ground + 1, bz) {
            *levels = 1;
            *active = true;
        }
        // the end portal: a ring of frames with eyes, the nine portal blocks inside
        let (px, pz) = (x0, z0 + 10);
        for dx in -2i32..=2 {
            for dz in -2i32..=2 {
                let edge = dx.abs() == 2 || dz.abs() == 2;
                let corner = dx.abs() == 2 && dz.abs() == 2;
                if corner {
                    continue;
                }
                if edge {
                    // the frame faces the portal (metadata 0..3: south, west, north, east) with an eye (+4)
                    let facing = if dz == -2 { 0 } else if dz == 2 { 2 } else if dx == -2 { 3 } else { 1 };
                    w.set_block_with_metadata(px + dx, ground + 1, pz + dz, 120, facing | 4, 3);
                } else {
                    w.set_block_with_metadata(px + dx, ground + 1, pz + dz, 119, 0, 3);
                }
            }
        }
        self.pos = (cx - 3.0, gy + 1.62 + 3.0, cz - 2.0);
        self.yaw = -20.0;
        self.pitch = 18.0;
        self.focus_camera((cx, gy, cz));
        self.remesh_now();
    }

    /// The eye at `from`, looking at `to` (`Entity.getLookVector`: `(-sin yaw cos pitch, -sin pitch, cos yaw cos pitch)`).
    fn aim_at(&mut self, from: (f64, f64, f64), to: (f64, f64, f64)) {
        let (dx, dy, dz) = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
        self.pos = from;
        self.prev = from;
        self.yaw = (-dx).atan2(dz).to_degrees() as f32;
        self.pitch = (-(dy / (dx * dx + dy * dy + dz * dz).sqrt()).asin()).to_degrees() as f32;
        self.sync_body();
    }

    /// The first entity of a kind in the world: its id and position.
    fn find_entity(&self, f: impl Fn(&Entity) -> bool) -> Option<(u64, (f64, f64, f64))> {
        let w = self.world.as_ref()?;
        w.entity_map.iter().filter(|(_, e)| f(e) && !e.base().removed).map(|(id, e)| (*id, (e.base().x, e.base().y, e.base().z))).min_by_key(|(id, _)| *id)
    }

    /// `MC_SANDBOX_VEHICLES=cart|boat|pig|horse`: the whole input path by script - the vehicle is placed with the item (a cart on a
    /// rail, a boat on the water) or is there (a saddled pig, a tame horse), the right click mounts it, the keys drive it, the camera
    /// goes with it. Prints `[ride]` lines with the camera's position. `MC_SANDBOX_RIDE_SNEAK=<tick>` gets off at that tick.
    fn scene_ride(&mut self, mode: &str) {
        use mc_core::entity::{HorseState, Loot, PathMob};
        let t = self.age - 20;
        let sneak_at: i32 = std::env::var("MC_SANDBOX_RIDE_SNEAK").ok().and_then(|v| v.parse().ok()).unwrap_or(-1);
        if t == 0 {
            let Some((x0, ground, z0)) = self.flat_patch() else { return };
            self.scene_anchor = Some((x0, ground, z0));
            let (cx, cz) = (x0 as f64 + 0.5, z0 as f64 + 0.5);
            let gy = ground as f64 + 1.0;
            {
                let w = self.world.as_mut().unwrap();
                match mode {
                    "cart" => {
                        // a loop of rails, 9 x 7 (corners 6..9: south-east, south-west, north-west, north-east), a redstone block
                        // under a powered rail on each long side
                        let (xa, xb, za, zb) = (x0 - 4, x0 + 4, z0 + 4, z0 + 10);
                        for x in xa..=xb {
                            for z in za..=zb {
                                let edge_x = x == xa || x == xb;
                                let edge_z = z == za || z == zb;
                                if !edge_x && !edge_z {
                                    continue;
                                }
                                let meta = match (x == xa, x == xb, z == za, z == zb) {
                                    (true, _, true, _) => 6,
                                    (_, true, true, _) => 7,
                                    (_, true, _, true) => 8,
                                    (true, _, _, true) => 9,
                                    (_, _, true, _) | (_, _, _, true) => 1,
                                    _ => 0,
                                };
                                let powered = meta == 1 && (x == x0 || x == x0 + 1);
                                if powered {
                                    w.set_block_with_metadata(x, ground, z, 152, 0, 3);
                                    w.set_block_with_metadata(x, ground + 1, z, 27, meta, 3);
                                } else {
                                    w.set_block_with_metadata(x, ground + 1, z, 66, meta, 3);
                                }
                            }
                        }
                    }
                    "boat" => {
                        for dx in -5..=5 {
                            for dz in 3..=14 {
                                w.set_block_with_metadata(x0 + dx, ground, z0 + dz, 9, 0, 3);
                                w.set_block_with_metadata(x0 + dx, ground - 1, z0 + dz, 9, 0, 3);
                            }
                        }
                    }
                    "pig" => {
                        let mut pig: PathMob = w.new_animal(mc_core::entity::MobKind::Pig, cx, gy, cz + 5.0);
                        pig.living.loot = Loot::Pig { saddled: true };
                        // (a pig that has walked about: steering reads the speed its last walk left, which is 0 on a new one)
                        pig.living.speed = 0.25;
                        w.add_entity_id(Entity::PathMob(pig));
                    }
                    _ => {
                        let mut horse: PathMob = w.new_animal(mc_core::entity::MobKind::Horse, cx, gy, cz + 5.0);
                        horse.living.horse = Some(HorseState { htype: 0, variant: 3, flags: 2 | 4, ..HorseState::default() });
                        w.add_entity_id(Entity::PathMob(horse));
                    }
                }
            }
            {
                let mut p = self.player.borrow_mut();
                // (`MC_SANDBOX_RIDE_SURVIVAL=1`: survival, for the health hearts of the mount)
                p.creative = std::env::var("MC_SANDBOX_RIDE_SURVIVAL").is_err();
                p.inv.items[0] = Some(ItemStack::new(if mode == "cart" { 328 } else if mode == "pig" { 398 } else { 333 }, 8, 0));
                p.select(0);
            }
            self.pos = (cx, gy + 1.62, cz);
            self.prev = self.pos;
            self.sync_body();
            self.remesh_now();
            return;
        }
        let Some((x0, ground, z0)) = self.scene_anchor else { return };
        let gy = ground as f64 + 1.0;
        match (mode, t) {
            // the cart: aim at the rail's cell and use the item
            ("cart", 2) => self.aim_at((x0 as f64 + 0.5, gy + 1.62, z0 as f64 + 0.5), (x0 as f64 + 0.5, gy, z0 as f64 + 4.5)),
            ("cart", 4) => self.use_item(),
            ("cart", 6) => {
                // the cart is on the rail: aim at it
                if let Some((_, p)) = self.find_entity(|e| matches!(e, Entity::Minecart(_))) {
                    self.aim_at((p.0, p.1 + 1.0, p.2 - 2.5), p);
                }
            }
            ("cart", 8) => self.use_item(),
            // the boat: aim at the water three blocks ahead, use the item (the boat is put on the water), then aim at the boat
            ("boat", 2) => self.aim_at((x0 as f64 + 0.5, gy + 1.62, z0 as f64 + 0.5), (x0 as f64 + 0.5, gy - 0.5, z0 as f64 + 6.5)),
            ("boat", 4) => self.use_item(),
            ("boat", 8) => {
                if let Some((_, p)) = self.find_entity(|e| matches!(e, Entity::Boat(_))) {
                    self.aim_at((p.0, p.1 + 1.6, p.2 - 2.0), p);
                }
            }
            ("boat", 10) => self.use_item(),
            ("pig" | "horse", 2) => {
                // (the world has its own animals: the one of the scene is the saddled pig / the tame horse)
                let mine = |e: &Entity| match e {
                    Entity::PathMob(m) => matches!(m.living.loot, mc_core::entity::Loot::Pig { saddled: true }) || m.living.horse.as_ref().is_some_and(|h| h.flags & 2 != 0),
                    _ => false,
                };
                if let Some((_, p)) = self.find_entity(mine) {
                    self.aim_at((p.0, p.1 + 1.6, p.2 - 2.5), (p.0, p.1 + 0.7, p.2));
                }
            }
            ("pig" | "horse", 4) => self.use_item(),
            _ => {}
        }
        // after mounting: the keys drive (forward; the boat turns left slowly), `MC_SANDBOX_RIDE_SNEAK` gets off
        let mounted_at = match mode {
            "cart" => 10,
            "boat" => 12,
            _ => 6,
        };
        if t >= mounted_at {
            let sneak = t >= sneak_at && sneak_at >= 0;
            // `MC_SANDBOX_RIDE_HOLD=1`: the jump key stays down (the bar stays charged for a screenshot)
            let hold_jump = std::env::var("MC_SANDBOX_RIDE_HOLD").is_ok();
            let keys = WalkKeys { forward: !sneak, jump: mode == "horse" && (t % 30 < 12 || hold_jump) && t > mounted_at + 6, sneak, ..Default::default() };
            self.scripted_keys = Some(keys);
            if mode == "boat" {
                self.yaw -= 1.5;
            }
            if mode == "pig" || mode == "horse" {
                // look at the road ahead
                self.pitch = 8.0;
            }
            if mode == "pig" && t > mounted_at + 4 && t % 12 == 0 {
                // the carrot on a stick lures it (a freshly saddled pig reads a stale speed and stands still until then)
                self.use_item();
            }
            if t % 10 == 0 {
                let v = self.body.as_ref().and_then(|b| b.base.vehicle);
                eprintln!("[ride] t={t} camera {:.2} {:.2} {:.2} vehicle={:?} riding={}", self.pos.0, self.pos.1, self.pos.2, v, self.riding());
            }
        }
    }

    /// The frame of the end portal around nine portal blocks at `(px, y, pz)` (the middle), the frames' eyes in.
    fn build_end_portal(&mut self, px: i32, y: i32, pz: i32) {
        let Some(w) = self.world.as_mut() else { return };
        for dx in -2i32..=2 {
            for dz in -2i32..=2 {
                let edge = dx.abs() == 2 || dz.abs() == 2;
                let corner = dx.abs() == 2 && dz.abs() == 2;
                if corner {
                    continue;
                }
                if edge {
                    // the frame faces the portal (metadata 0..3: south, west, north, east) with an eye (+4)
                    let facing = if dz == -2 {
                        0
                    } else if dz == 2 {
                        2
                    } else if dx == -2 {
                        3
                    } else {
                        1
                    };
                    w.set_block_with_metadata(px + dx, y, pz + dz, 120, facing | 4, 3);
                } else {
                    w.set_block_with_metadata(px + dx, y, pz + dz, 119, 0, 3);
                }
            }
        }
    }

    /// `MC_SANDBOX_VEHICLES=portal`: an obsidian frame is lit with flint and steel (the item path), the body walks into the portal
    /// and arrives in the Nether (the `PortalForcer` builds the other portal); after 20 ticks it walks out of the portal, turns and
    /// walks in again: back in the overworld. `end`: the same through a ring of end portal frames into the End, where the dragon is
    /// hit by script. Prints `[travel]` lines.
    fn scene_travel(&mut self, mode: &str) {
        let t = self.age - 20;
        let dim = self.world.as_ref().map_or(0, |w| w.dimension);
        let mark = self.scene_mark;
        if t == 0 {
            let Some((x0, ground, z0)) = self.flat_patch() else { return };
            self.scene_anchor = Some((x0, ground, z0));
            let g = ground + 1;
            if mode == "portal" {
                let w = self.world.as_mut().unwrap();
                // an obsidian frame in the x-y plane at z0 + 5: 4 wide, 5 high
                for dx in 0..4 {
                    for dy in 0..5 {
                        let edge = dx == 0 || dx == 3 || dy == 0 || dy == 4;
                        if edge {
                            // (the frame's bottom row replaces the floor: its top is level with it)
                            w.set_block_with_metadata(x0 + dx, ground + dy, z0 + 5, 49, 0, 3);
                        }
                    }
                }
            } else {
                self.build_end_portal(x0, g, z0 + 6);
            }
            {
                let mut p = self.player.borrow_mut();
                // (`MC_SANDBOX_PORTAL_SURVIVAL=1`: a survival body waits 80 ticks in the portal, the overlay grows meanwhile)
                p.creative = mode == "portal" && std::env::var("MC_SANDBOX_PORTAL_SURVIVAL").is_err();
                p.inv.items[0] = Some(ItemStack::new(259, 1, 0));
                p.inv.items[1] = Some(ItemStack::new(276, 1, 0));
                p.select(0);
            }
            let creative = self.player.borrow().creative;
            if let Some(b) = self.body.as_mut() {
                survival::set_mode(b, creative);
                b.spawn_protection_ticks = 0;
            }
            self.pos = (x0 as f64 + 2.0, g as f64 + 1.62, z0 as f64 + 1.5);
            self.prev = self.pos;
            self.yaw = 0.0;
            self.pitch = 0.0;
            self.sync_body();
            self.remesh_now();
            return;
        }
        let Some((x0, ground, z0)) = self.scene_anchor else { return };
        let g = ground + 1;
        if t % 10 == 0 && t > 0 {
            let st = self.body.as_ref().map(|b| (b.base.in_portal, b.base.portal_time, b.base.portal_cooldown, b.abilities.invulnerable, b.living.health));
            if dim != 0 || std::env::var("MC_SANDBOX_MIRROR").is_ok() {
                if let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_ref()) {
                    let (x, y, z) = (b.base.x.floor() as i32, b.base.shape.min_y.floor() as i32, b.base.z.floor() as i32);
                    let below: Vec<i32> = (0..4).map(|d| w.get_block(x, y - d, z)).collect();
                    eprintln!("[travel] body feet {:.2} on_ground {} vy {:.3} blocks below {below:?} loaded chunks {} flying {}", b.base.shape.min_y, b.base.on_ground, b.base.velocity_y, w.chunk_map().len(), b.abilities.flying);
                }
            }
            eprintln!("[travel] t={t} dimension {dim} camera {:.2} {:.2} {:.2} portal {st:?} msg={:?}", self.pos.0, self.pos.1, self.pos.2, self.message.as_ref().map(|m| m.0.clone()));
        }
        if dim == 0 && mark.is_none() {
            if mode == "portal" {
                match t {
                    2 => self.aim_at((x0 as f64 + 1.5, g as f64 + 1.62 + 0.5, z0 as f64 + 3.0), (x0 as f64 + 1.5, g as f64, z0 as f64 + 5.5)),
                    4 => self.use_item(),
                    10 => {
                        self.pos = (x0 as f64 + 2.0, g as f64 + 1.62, z0 as f64 + 1.5);
                        self.prev = self.pos;
                        self.yaw = 0.0;
                        self.pitch = 0.0;
                        self.sync_body();
                    }
                    _ => {}
                }
                // (a survival body steps into the portal and stays: 80 ticks to the Nether)
                let survival = std::env::var("MC_SANDBOX_PORTAL_SURVIVAL").is_ok();
                if t >= 24 {
                    self.scripted_keys = Some(WalkKeys { forward: !survival || t < 42, ..Default::default() });
                }
            } else if t >= 6 {
                // the player jumps over the ring's frames (0.8125 high) onto the portal blocks
                self.scripted_keys = Some(WalkKeys { forward: true, jump: t % 12 < 6, ..Default::default() });
            }
        }
        if dim != 0 && mark.is_none() {
            self.scene_mark = Some(self.age);
            self.scripted_keys = None;
            eprintln!("[travel] arrived in dimension {dim} at tick {} (camera {:.2} {:.2} {:.2})", self.age, self.pos.0, self.pos.1, self.pos.2);
        }
        let Some(a) = self.scene_mark.map(|m| self.age - m) else { return };
        if mode == "portal" && dim == -1 {
            // after the arrival: stand, walk on a little, turn around and walk back into the portal
            match a {
                20..=34 => self.scripted_keys = Some(WalkKeys { forward: true, ..Default::default() }),
                35..=49 => self.scripted_keys = None,
                50 => {
                    self.yaw += 180.0;
                    self.scripted_keys = None;
                }
                52..=200 => self.scripted_keys = Some(WalkKeys { forward: true, ..Default::default() }),
                _ => {}
            }
        }
        if mode == "portal" && dim == 0 && a > 20 {
            self.scripted_keys = None;
        }
        if mode == "end" && dim == 1 {
            // the dragon and the crystals appear as the chunks around the origin are generated: the body goes to the dragon
            // (a teleport, at 100 ticks after the arrival), aims at its body and hits it with the sword: `Picked::DragonPart`
            let dragon = self.find_entity(|e| matches!(e, Entity::PathMob(m) if m.kind == MobKind::EnderDragon));
            if a == 102 {
                self.player.borrow_mut().select(1);
            }
            if a == 30 && std::env::var("MC_SANDBOX_END_EXIT").is_ok() {
                // the way out: the exit portal block's touch (the world refuses to place one outside the dragon's death, so the
                // flag its `onEntityCollision` sets is raised by script)
                if let Some(w) = self.world.as_mut() {
                    w.end_portal_hit = true;
                }
                self.end_portal_after_tick();
                eprintln!("[travel] left the End: dimension {}", self.world.as_ref().map_or(99, |w| w.dimension));
            }
            if a == 30 && std::env::var("MC_SANDBOX_END_DIE").is_ok_and(|v| v == "void") {
                // off the island: 272, 192 is over the void (the death by falling out of the world)
                self.pos = (272.5, 70.0, 192.5);
                self.prev = self.pos;
                self.sync_body();
                eprintln!("[travel] teleported over the End's void");
            }
            if a == 30 && std::env::var("MC_SANDBOX_END_DIE").is_ok_and(|v| v != "void") {
                // dying in the End (`/kill`'s damage); `MC_SANDBOX_RESPAWN=1` then presses Respawn
                self.with_body(|w, b, _m| {
                    w.player_take_damage(b, mc_core::world::mining::PlayerDamage::OutOfWorld, f32::MAX);
                });
                eprintln!("[travel] died in the End");
            }
            if a < 100 {
                // from the obsidian platform towards the island: the pillars, the crystals, the dragon
                self.yaw = 90.0;
                self.pitch = -14.0;
            }
            if let Some((did, dp)) = dragon {
                if a % 20 == 0 {
                    eprintln!("[travel] dragon {did} at {:.1} {:.1} {:.1}", dp.0, dp.1, dp.2);
                }
                if (100..112).contains(&a) && a % 2 == 0 && std::env::var("MC_SANDBOX_END_DIE").is_err() {
                    let body = self.world.as_ref().and_then(|w| mc_core::world::dragon_part_shape(w, mc_core::world::dragon_part_id(did, 1)));
                    if let Some((shape, _)) = body {
                        let c = ((shape.min_x + shape.max_x) / 2.0, (shape.min_y + shape.max_y) / 2.0, (shape.min_z + shape.max_z) / 2.0);
                        let eye = (c.0, c.1 + 0.5, c.2 - 4.0);
                        self.aim_at(eye, c);
                        // the world ticks after this: the next hit is on a new frame; look now
                        let health = |g: &Game| match g.world.as_ref()?.entity_map.get(&did) {
                            Some(Entity::PathMob(m)) => Some(m.living.health),
                            _ => None,
                        };
                        let before = health(self);
                        let picked = self.pick_entity();
                        eprintln!("[travel] a={a} picked {picked:?} dragon health {before:?}");
                        if let Some(p) = picked {
                            self.attack_picked(p);
                            eprintln!("[travel] after the hit: dragon health {:?}", health(self));
                        }
                    }
                }
            }
        }
    }

    /// `MC_SANDBOX_VEHICLES=dragon`: an ender dragon above a crystal that heals it (the beam), pinned in front of the camera.
    /// `MC_SANDBOX_DRAGON_DEATH=<ticks>` shows its death (the rays, the exploding texture), `MC_SANDBOX_DRAGON_HURT=1` the red flash.
    fn scene_dragon(&mut self) {
        use mc_core::entity::CrystalEntity;
        let Some((x0, ground, z0)) = self.flat_patch() else { return };
        let _ = (x0, z0);
        let gy = ground as f64 + 1.0;
        let (cx, cz) = (x0 as f64 + 0.5, z0 as f64 + 0.5);
        let seed = self.world.as_ref().unwrap().entity_randoms;
        let mut crystal = CrystalEntity::new(seed);
        crystal.place(cx + 9.0, gy + 2.0, cz + 8.0, 0.0);
        let crystal_pos = (cx + 9.0, crystal.base.y, cz + 8.0);
        self.pin(Entity::Crystal(crystal), crystal_pos, 0.0);
        let crystal_id = self.mob_line.last().map(|e| e.0);
        let death: i32 = std::env::var("MC_SANDBOX_DRAGON_DEATH").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let hurt = std::env::var("MC_SANDBOX_DRAGON_HURT").is_ok();
        let pos = (cx, gy + 9.0, cz + 22.0);
        let mut dragon = self.world.as_mut().unwrap().new_animal(MobKind::EnderDragon, pos.0, pos.1, pos.2);
        if let Some(d) = dragon.living.dragon.as_mut() {
            d.connected_crystal = crystal_id;
            d.ticks_since_death = death;
            // a flight history: the dragon has been banking
            for (i, seg) in d.segments.iter_mut().enumerate() {
                seg[0] = 180.0 + (i as f64) * 0.8;
                seg[1] = pos.1 + (i as f64) * 0.15;
            }
            d.latest_segment = 63;
            d.wing_position = 0.3;
            d.last_wing_position = 0.3;
        }
        // (the dragon never counts `deathTicks`: its own `tickPostDeath` runs instead; a hit sets `damagedTimer`)
        if let Some(w) = self.world.as_mut() {
            if let Some(id) = w.add_entity_id(Entity::PathMob(dragon)) {
                self.mob_line.push((id, pos, 180.0, -1.0, if hurt { 1 } else { 21 }));
            }
        }
        self.pos = (cx, gy + 1.62 + 2.0, cz - 1.0);
        self.yaw = 0.0;
        self.pitch = -8.0;
        self.focus_camera((cx, gy, cz));
        self.remesh_now();
    }

    /// `MC_SANDBOX_VEHICLES_FOCUS=dx,dy,dz,yaw,pitch`: the camera (eye) at that offset from the patch's centre.
    fn focus_camera(&mut self, c: (f64, f64, f64)) {
        if let Ok(f) = std::env::var("MC_SANDBOX_VEHICLES_FOCUS") {
            let v: Vec<f64> = f.split(',').filter_map(|v| v.trim().parse().ok()).collect();
            if v.len() == 5 {
                self.pos = (c.0 + v[0], c.1 + v[1], c.2 + v[2]);
                self.yaw = v[3] as f32;
                self.pitch = v[4] as f32;
            }
        }
        self.prev = self.pos;
        self.sync_body();
    }
}
