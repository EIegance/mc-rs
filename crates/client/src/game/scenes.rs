//! Scripted sandbox scenes for the vehicles, portals and the End (`MC_SANDBOX_VEHICLES=<mode>`), for screenshots and for
//! checking the integration without a mouse: a line-up of the new entities, a rail loop with a rider, a boat ride, a
//! lit portal, the End with the dragon.

use super::*;
use mc_core::entity::{Entity, MobKind};

impl Game {
    /// A flat grass patch around the camera (loaded chunks only), `x0 - 12 ..= x0 + 12` by `z0 - 4 ..= z0 + 18`: returns
    /// `(x0, ground, z0)`.
    fn flat_patch(&mut self) -> Option<(i32, i32, i32)> {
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
