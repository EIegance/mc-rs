//! Vehicles and the world's view of the walking body (D169). The sandbox's body is not an entity of the world it walks in; riding
//! (`Entity.startRiding`: the vehicle's tick carries its rider, `World.tickEntities`), the Nether's and the End's mobs (they look
//! the players up in `player_ids`) and the dragon's target need it to be one. For those ticks the body is mirrored into the
//! world's entity map ([`Game::mirror_in`]) and read back afterwards ([`Game::mirror_out`]): what the server's player entity
//! does between two packets, with the integrated server's tick as the only step.
//!
//! The input of a rider is what `PlayerInputPacket` carries: the forward and sideways keys, jumping, sneaking (which gets off).

use super::*;
use mc_core::entity::{Entity, PlayerEntity};

/// What `InputClientPlayerEntity` sends in `PlayerInputPacket` while the player rides.
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct RideInput {
    pub forward: f32,
    pub sideways: f32,
    pub jumping: bool,
    pub sneaking: bool,
}

impl RideInput {
    /// `KeyboardInput.tick`: forward / back and left / right as +-1 (the sneaking scale is not used: sneaking gets off).
    pub(super) fn of(keys: &WalkKeys) -> Self {
        let mut forward = 0.0f32;
        let mut sideways = 0.0f32;
        if keys.forward {
            forward += 1.0;
        }
        if keys.back {
            forward -= 1.0;
        }
        if keys.left {
            sideways += 1.0;
        }
        if keys.right {
            sideways -= 1.0;
        }
        Self { forward, sideways, jumping: keys.jump, sneaking: keys.sneak }
    }
}

/// The server's view of the walking body: `y` is the feet, as `ServerPlayerEntity` has it (the client's body has its eyes
/// there, 1.62 up). The box is what `Entity.move` keeps right and is left alone: a box rebuilt from the position drifts below the
/// ground by a rounding error and the body falls through it.
pub(super) fn to_server_view(p: &mut PlayerEntity) {
    let y = p.base.y;
    p.base.eye_height = 0.0;
    p.base.eye_height_sneak_offset = 0.0;
    p.base.y = p.base.shape.min_y;
    // (what a frame lerps from moves with it: `lastY` is the same player's place one tick ago)
    p.living.last_y += p.base.y - y;
}

/// The client's view again: the eyes 1.62 above the feet.
pub(super) fn to_client_view(p: &mut PlayerEntity) {
    let y = p.base.y;
    p.base.eye_height = 1.62;
    p.base.y = p.base.shape.min_y + p.base.eye_height as f64 - p.base.eye_height_sneak_offset as f64;
    // (`lastY` was the feet's one tick ago in the server's view: the eyes' now. The model, the line of a fishing rod and the camera of
    // a rider drew from the feet's `lastY` up to the eyes' `y`, the whole 1.62 each tick)
    p.living.last_y += p.base.y - y;
}

/// What the crosshair is on besides the block: an entity, or one part of the ender dragon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Picked {
    Entity(u64),
    DragonPart(u64, usize),
}

impl Game {
    /// The body is on a vehicle.
    pub(super) fn riding(&self) -> bool {
        self.body.as_ref().is_some_and(|b| b.base.vehicle.is_some())
    }

    /// Whether the body must be an entity of the world this tick: riding, or any dimension but the overworld (the mobs there
    /// hunt the players of `player_ids`).
    pub(super) fn wants_mirror(&self) -> bool {
        // (`MC_SANDBOX_MIRROR=1`: always, to check the mirroring in the overworld)
        self.riding()
            || self.keep_mirror
            || self.world.as_ref().is_some_and(|w| w.dimension != 0)
            || std::env::var("MC_SANDBOX_MIRROR").is_ok()
            // an experience orb looks for the nearest player within 8 blocks (`World.getNearestPlayer`) and flies to it (D207)
            || self.world.as_ref().is_some_and(|w| w.entities().any(|e| matches!(e, Entity::XpOrb(_))))
    }

    /// The body as an entity of the world (made at first use and kept: its id is the body's `base.id`).
    pub(super) fn ensure_player_entity(&mut self) -> Option<u64> {
        let (w, b) = (self.world.as_mut()?, self.body.as_mut()?);
        if let Some(id) = self.mirror_id {
            if matches!(w.entity_map.get(&id), Some(Entity::Player(_))) {
                b.base.id = id;
                return Some(id);
            }
        }
        let id = w.add_player_entity(Entity::Player(Box::new((**b).clone())));
        b.base.id = id;
        self.mirror_id = Some(id);
        Some(id)
    }

    /// The body leaves the world's entity map again (the overworld, nobody on a vehicle).
    pub(super) fn drop_player_entity(&mut self) {
        let Some(id) = self.mirror_id.take() else { return };
        let Some(w) = self.world.as_mut() else { return };
        if let Some(Entity::Player(p)) = w.entity_map.get(&id) {
            if let Some(v) = p.base.vehicle {
                if let Some(ve) = w.entity_map.get_mut(&v) {
                    ve.base_mut().rider = None;
                }
            }
        }
        let _ = w.remove_entity_now(id);
        if let Some(b) = self.body.as_mut() {
            b.base.vehicle = None;
        }
    }

    /// The body's state goes into the world's player entity for the tick: the inventory the player sees, the rider's input
    /// and the way it looks (a boat goes where its rider looks). Returns the entity's id.
    pub(super) fn mirror_in(&mut self) -> Option<u64> {
        let id = self.ensure_player_entity()?;
        let book = self.world.as_ref()?.entity_map.get(&id).map(Self::section_of);
        self.put_mirror(id, book);
        Some(id)
    }

    /// Where an entity is in the world's chunk section lists (`inChunk`, `chunkX`, `chunkY`, `chunkZ`).
    pub(super) fn section_of(e: &Entity) -> (bool, i32, i32, i32) {
        let b = e.base();
        (b.in_chunk, b.chunk_x, b.chunk_y, b.chunk_z)
    }

    /// The server's view of the body goes into the world's entity map at `id`, with the chunk section bookkeeping `book` of the
    /// entity that was there: the inventory the player sees, the rider's input, the way it looks (a boat goes where its rider
    /// looks).
    pub(super) fn put_mirror(&mut self, id: u64, book: Option<(bool, i32, i32, i32)>) {
        let input = self.ride_input;
        let (yaw, pitch) = (self.yaw, self.pitch);
        let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_mut()) else { return };
        swap_inventory(&self.player, b);
        let mut copy = (**b).clone();
        swap_inventory(&self.player, b);
        // the chunk section bookkeeping stays that of the entity in the world's lists
        if let Some((in_chunk, cx, cy, cz)) = book {
            copy.base.in_chunk = in_chunk;
            copy.base.chunk_x = cx;
            copy.base.chunk_y = cy;
            copy.base.chunk_z = cz;
        }
        copy.base.id = id;
        to_server_view(&mut copy);
        if copy.base.vehicle.is_some() {
            // `handlePlayerInput` and the angles packet
            copy.living.forward_speed = input.forward;
            copy.living.sideways_speed = input.sideways;
            copy.living.jumping = input.jumping;
            World::player_set_sneaking(&mut copy, input.sneaking);
            copy.base.yaw = yaw;
            copy.living.pitch = pitch;
        }
        w.entity_map.insert(id, Entity::Player(Box::new(copy)));
    }

    /// What the world did to the player entity in the tick is the body's now (a ride, a hit, an experience orb).
    pub(super) fn mirror_out(&mut self, id: u64) {
        let Some(w) = self.world.as_mut() else { return };
        let Some(Entity::Player(p)) = w.entity_map.get(&id) else { return };
        let mut nb = p.clone();
        to_client_view(&mut nb);
        self.player.borrow_mut().inv = std::mem::take(&mut nb.inventory);
        nb.selected_slot = self.player.borrow().selected as i32;
        let riding = nb.base.vehicle.is_some();
        let was_riding = self.body.as_ref().is_some_and(|b| b.base.vehicle.is_some());
        if riding || was_riding {
            self.pos = (nb.base.x, nb.base.y, nb.base.z);
        }
        self.body = Some(nb);
        if was_riding && !riding {
            self.walk = WalkClient::default();
            self.horse_jump_timer = 0;
            self.horse_jump_size = 0.0;
        }
    }

    /// `InputClientPlayerEntity.mobTick`'s horse jump: the bar fills while the key is held and, when it is released, the jump
    /// strength goes to the server (`PlayerMovementActionPacket` 6: `horse_set_jump_strength`).
    pub(super) fn horse_jump_tick(&mut self, jumping: bool) {
        let Some(vehicle) = self.body.as_ref().and_then(|b| b.base.vehicle) else {
            self.horse_jump_size = 0.0;
            self.last_ride_jump = jumping;
            return;
        };
        let is_horse = self.world.as_ref().is_some_and(|w| matches!(w.entity_map.get(&vehicle), Some(Entity::PathMob(m)) if m.living.horse.is_some()));
        let was = self.last_ride_jump;
        self.last_ride_jump = jumping;
        if !is_horse {
            self.horse_jump_size = 0.0;
            return;
        }
        if self.horse_jump_timer < 0 {
            self.horse_jump_timer += 1;
            if self.horse_jump_timer == 0 {
                self.horse_jump_size = 0.0;
            }
        }
        if was && !jumping {
            self.horse_jump_timer = -10;
            let strength = (self.horse_jump_size * 100.0) as i32;
            if let Some(w) = self.world.as_mut() {
                w.horse_set_jump_strength(vehicle, strength);
            }
        } else if !was && jumping {
            self.horse_jump_timer = 0;
            self.horse_jump_size = 0.0;
        } else if was {
            self.horse_jump_timer += 1;
            self.horse_jump_size = if self.horse_jump_timer < 10 { self.horse_jump_timer as f32 * 0.1 } else { 0.8 + 2.0 / (self.horse_jump_timer - 9) as f32 * 0.1 };
        }
    }

    /// `GameRenderer.updateTargetedEntity`: the nearest entity (or dragon part) with a collision box that the view ray meets within
    /// the entity reach (3 blocks, 6 in creative; the box grown by 0.1) and before the targeted block.
    pub(super) fn pick_entity(&self) -> Option<Picked> {
        let creative = self.player.borrow().creative;
        let o = self.pos;
        let (yaw, pitch) = ((self.yaw as f64).to_radians(), (self.pitch as f64).to_radians());
        let d = (-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos());
        let reach = if creative { 6.0 } else { 3.0 };
        let block = self.target.map(|h| {
            let p = (h.x as f64 + h.fx as f64, h.y as f64 + h.fy as f64, h.z as f64 + h.fz as f64);
            ((p.0 - o.0).powi(2) + (p.1 - o.1).powi(2) + (p.2 - o.2).powi(2)).sqrt()
        });
        let limit = block.map_or(reach, |b| b.min(reach));
        let end = (o.0 + d.0 * reach, o.1 + d.1 * reach, o.2 + d.2 * reach);
        let w = self.world.as_ref()?;
        let hit = |bb: &mc_core::entity::Aabb| -> Option<f64> {
            let bb = bb.grown(0.1, 0.1, 0.1);
            let inside = o.0 > bb.min_x && o.0 < bb.max_x && o.1 > bb.min_y && o.1 < bb.max_y && o.2 > bb.min_z && o.2 < bb.max_z;
            if inside {
                Some(0.0)
            } else {
                bb.clip(o, end).map(|p| ((p.0 - o.0).powi(2) + (p.1 - o.1).powi(2) + (p.2 - o.2).powi(2)).sqrt())
            }
        };
        let mut best: Option<(f64, Picked)> = None;
        let mut consider = |dist: Option<f64>, what: Picked| {
            if let Some(dist) = dist {
                if dist < limit && best.is_none_or(|(b, _)| dist < b) {
                    best = Some((dist, what));
                }
            }
        };
        for (id, e) in w.entity_map.iter() {
            if Some(*id) == self.mirror_id || e.base().removed {
                continue;
            }
            // the rider's own vehicle is looked through (it carries the camera)
            if self.body.as_ref().is_some_and(|b| b.base.vehicle == Some(*id)) {
                continue;
            }
            if let Entity::PathMob(m) = e {
                if let Some(dragon) = m.living.dragon.as_ref() {
                    for k in 0..dragon.parts.len() {
                        if let Some((shape, _)) = mc_core::world::dragon_part_shape(w, mc_core::world::dragon_part_id(*id, k)) {
                            consider(hit(&shape), Picked::DragonPart(*id, k));
                        }
                    }
                    continue;
                }
                if m.living.health <= 0.0 {
                    continue;
                }
            }
            if !e.has_collision() {
                continue;
            }
            let shape = match e {
                Entity::Hanging(h) => World::hanging_shape(h),
                other => other.base().shape,
            };
            consider(hit(&shape), Picked::Entity(*id));
        }
        best.map(|(_, p)| p)
    }

    /// Right click on an entity: `PlayerEntity.interact(target)` - riding a cart, a boat, a saddled pig, a horse; feeding,
    /// shearing, milking; turning an item frame.
    pub(super) fn interact_entity(&mut self, id: u64) {
        self.ensure_player_entity();
        // a horse may open its menu (`ServerPlayerEntity.openHorseMenu`): the world only reports that as an entity event, which it
        // keeps while it logs changes (the sandbox's world does not, so it is switched on for this click)
        let horse = self.world.as_ref().is_some_and(|w| matches!(w.entity_map.get(&id), Some(Entity::PathMob(m)) if m.living.horse.is_some()));
        if horse {
            if let Some(w) = self.world.as_mut() {
                w.log_changes = true;
            }
        }
        self.with_body(|w, b, _m| w.player_interact_entity(b, id));
        if horse {
            let mut opened = None;
            if let Some(w) = self.world.as_mut() {
                w.log_changes = false;
                for e in std::mem::take(&mut w.entity_events) {
                    if let mc_core::world::EntityEvent::OpenHorseMenu { horse, .. } = e {
                        opened = Some(horse);
                    }
                }
            }
            if let Some(h) = opened {
                self.open_horse_menu(h);
            }
        }
        if self.riding() {
            self.say("Sneak to get off.");
        }
    }

    /// `--gui horse|donkey` (screenshots): a tame horse (saddled, in golden armour) or a donkey with a chest and some cargo in
    /// front of the camera, its menu open; a saddle and a diamond horse armour in the hotbar.
    pub(super) fn open_demo_horse(&mut self, donkey: bool) -> bool {
        use mc_core::entity::HorseState;
        use mc_core::entity::MobKind;
        let Some(w) = self.world.as_mut() else { return false };
        let (x, y, z) = (self.pos.0 + 2.0, self.pos.1 - 1.62, self.pos.2);
        let mut m = w.new_animal(MobKind::Horse, x, y, z);
        let mut h = HorseState { htype: if donkey { 1 } else { 0 }, variant: if donkey { 0 } else { 3 | (1 << 8) }, flags: 2 | 4, ..HorseState::default() };
        if donkey {
            h.flags |= 8;
            h.inventory = vec![None; 17];
            h.inventory[0] = Some(ItemStack::new(329, 1, 0));
            for (i, (id, n)) in [(4, 64), (5, 32), (264, 3), (265, 17), (260, 5), (297, 9), (276, 1)].into_iter().enumerate() {
                h.inventory[2 + i * 2] = Some(ItemStack::new(id, n, 0));
            }
        } else {
            h.armor = 2;
            h.inventory[0] = Some(ItemStack::new(329, 1, 0));
            h.inventory[1] = Some(ItemStack::new(418, 1, 0));
        }
        m.living.horse = Some(h);
        let Some(id) = w.add_entity_id(Entity::PathMob(m)) else { return false };
        {
            let mut p = self.player.borrow_mut();
            p.inv.items[0] = Some(ItemStack::new(329, 1, 0));
            p.inv.items[1] = Some(ItemStack::new(419, 1, 0));
        }
        self.open_horse_menu(id)
    }

    /// `ServerPlayerEntity.openHorseMenu(horse, inventory)` and the client's `HorseScreen` over it: the player's open menu is a
    /// `HorseMenu` holding the horse's inventory (the saddle, the armour, a donkey's or mule's chest), named as the server names
    /// it (the horse's custom name, else its kind's). True when a screen was asked for.
    pub(super) fn open_horse_menu(&mut self, horse: u64) -> bool {
        use mc_core::menu::{HorseCtx, MenuKind};
        let Some(w) = self.world.as_ref() else { return false };
        if self.player.borrow().open.is_some() {
            return false;
        }
        let (name, items, armor, entity) = match w.entity_map.get(&horse) {
            Some(e @ Entity::PathMob(m)) => {
                let Some(h) = m.living.horse.as_ref() else { return false };
                if h.htype > 2 {
                    self.say("Not ported: the menu of a zombie or skeleton horse");
                    return false;
                }
                let custom = m.living.custom_name.to_string();
                let name = if custom.is_empty() { ["Horse", "Donkey", "Mule"][h.htype as usize].to_string() } else { custom };
                (name, h.inventory.clone(), h.can_have_armor(), e.clone())
            }
            _ => return false,
        };
        let size = items.len();
        let mut open = crate::player::OpenContainer::new(MenuKind::Horse(HorseCtx { horse, armor, size }), &name);
        open.menu.grid = items;
        open.preview = Some(Box::new(entity));
        self.player.borrow_mut().open = Some(open);
        self.screen_request = true;
        true
    }

    /// Left click on an entity: `PlayerEntity.attack`.
    pub(super) fn attack_picked(&mut self, what: Picked) {
        self.ensure_player_entity();
        // (the mob remembers who hit it: the attacker stays in the world)
        self.keep_mirror = true;
        match what {
            Picked::Entity(id) => {
                self.with_body(|w, b, _m| w.player_attack(b, id));
            }
            Picked::DragonPart(id, k) => {
                self.with_body(|w, b, _m| w.player_attack_dragon_part(b, id, k));
            }
        }
    }

    /// The sandbox's riders on the world's side: the keys are the input of the tick (`PlayerInputPacket`).
    pub(super) fn set_ride_keys(&mut self, keys: &WalkKeys) {
        self.ride_input = RideInput::of(keys);
        self.horse_jump_tick(keys.jump);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::survival;
    use mc_core::chunk::Chunk;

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
                w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        w.spawn_point = (8, 63, 8);
        w
    }

    fn keys(forward: bool, back: bool, left: bool, right: bool) -> WalkKeys {
        WalkKeys { forward, back, left, right, ..Default::default() }
    }

    /// `KeyboardInput.tick`: forward and left are +1, back and right -1, opposite keys cancel.
    #[test]
    fn the_rider_input_follows_the_keys() {
        let i = RideInput::of(&keys(true, false, true, false));
        assert_eq!((i.forward, i.sideways), (1.0, 1.0));
        let i = RideInput::of(&keys(false, true, false, true));
        assert_eq!((i.forward, i.sideways), (-1.0, -1.0));
        let i = RideInput::of(&keys(true, true, true, true));
        assert_eq!((i.forward, i.sideways), (0.0, 0.0));
        let i = RideInput::of(&WalkKeys { jump: true, sneak: true, ..Default::default() });
        assert!(i.jumping && i.sneaking);
    }

    /// The mirror's two views keep the box exactly where it is (a box rebuilt from `y` drifts below the ground and the body falls
    /// through it) and move `y` between the eyes and the feet.
    #[test]
    fn the_server_and_client_views_keep_the_box() {
        let mut w = plateau();
        let mut b = survival::make_body(&mut w, "Player", (8, 63, 8), false);
        survival::place(&mut b, 8.5, 64.0, 8.5, 0.0, 0.0);
        b.base.set_position(8.5, 64.0 + 1.62f32 as f64 - 1.0e-9, 8.5);
        let shape = b.base.shape;
        for _ in 0..1000 {
            to_server_view(&mut b);
            assert_eq!(b.base.y, shape.min_y);
            to_client_view(&mut b);
            assert_eq!(b.base.y, shape.min_y + 1.62f32 as f64);
        }
        assert_eq!(b.base.shape, shape, "the box never moved");
    }

    /// Right-clicking a minecart (`player_interact_entity`, as `Game::interact_entity` does with the body out of the world's map),
    /// then the world's ticks with the body mirrored in: the cart carries its rider; sneaking gets it off.
    #[test]
    fn a_rider_is_carried_by_the_cart_and_sneaking_gets_it_off() {
        let mut w = plateau();
        for x in 2..40 {
            w.set_block_with_metadata(x, 64, 8, 66, 1, 3);
        }
        let cart = w.new_minecart(0, 6.5, 64.0625, 8.5);
        let cart_id = w.add_entity_id(cart).expect("the cart is added");
        let mut body = survival::make_body(&mut w, "Player", (8, 63, 8), false);
        survival::place(&mut body, 5.0, 64.0, 8.5, 270.0, 0.0);
        body.spawn_protection_ticks = 0;
        let id = w.add_player_entity(Entity::Player(Box::new((*body).clone())));
        body.base.id = id;
        // the server acts on the player while it is out of the map
        w.entity_map.remove(&id);
        w.player_interact_entity(&mut body, cart_id);
        assert_eq!(body.base.vehicle, Some(cart_id), "mounted");
        let put = |w: &mut World, b: &PlayerEntity, input: RideInput| {
            let mut copy = b.clone();
            to_server_view(&mut copy);
            copy.living.forward_speed = input.forward;
            World::player_set_sneaking(&mut copy, input.sneaking);
            w.entity_map.insert(id, Entity::Player(Box::new(copy)));
        };
        put(&mut w, &body, RideInput::default());
        if let Some(Entity::Minecart(m)) = w.entity_map.get_mut(&cart_id) {
            m.base.velocity_x = 0.3;
        }
        for _ in 0..20 {
            w.players = vec![(8.0, 64.0, 8.5)];
            w.player_ids = vec![id];
            w.tick_entities();
        }
        let (Some(Entity::Player(p)), Some(Entity::Minecart(m))) = (w.entity_map.get(&id), w.entity_map.get(&cart_id)) else { panic!("the entities") };
        assert!(m.base.x > 9.0, "the cart rolled to {}", m.base.x);
        assert_eq!(p.base.vehicle, Some(cart_id));
        assert_eq!(m.base.rider, Some(id));
        assert!((p.base.x - m.base.x).abs() < 1.0e-9 && (p.base.z - m.base.z).abs() < 1.0e-9, "the rider is where the cart is");
        // the camera: the rider's feet are above the cart's floor, the eyes 1.62 above them
        let mut client = (**p).clone();
        to_client_view(&mut client);
        assert!(client.base.y > m.base.y && client.base.y < m.base.y + 2.5, "eyes {} cart {}", client.base.y, m.base.y);
        // sneaking: the rider gets off
        let mut body = Box::new(client);
        body.living.forward_speed = 0.0;
        put(&mut w, &body, RideInput { sneaking: true, ..Default::default() });
        w.tick_entities();
        let (Some(Entity::Player(p)), Some(Entity::Minecart(m))) = (w.entity_map.get(&id), w.entity_map.get(&cart_id)) else { panic!("the entities") };
        assert_eq!(p.base.vehicle, None, "off");
        assert_eq!(m.base.rider, None);
    }

    /// The drawn position of a rider and of its cart at a partial tick, each between its own previous and current place
    /// (`lastX + (x - lastX) * tickDelta`, as `render_entity` takes them).
    fn drawn(last: (f64, f64, f64), now: (f64, f64, f64), t: f64) -> (f64, f64, f64) {
        (last.0 + (now.0 - last.0) * t, last.1 + (now.1 - last.1) * t, last.2 + (now.2 - last.2) * t)
    }

    /// Riding in the sandbox, tick by tick as `walk_body` / `simulate` do it (the rider's own tick, the body mirrored into the world as the
    /// server's view, the world's tick, the mirror read back as the client's): at every partial tick the model is where the cart is
    /// plus the same seat. It drew from the stale `lastX` and the feet's `lastY`: a sweep over the whole way between two ticks, or
    /// 1.62 blocks up each tick.
    #[test]
    fn a_rider_in_the_sandbox_moves_with_its_cart_at_every_partial_tick() {
        let mut w = plateau();
        for x in 2..60 {
            w.set_block_with_metadata(x, 64, 8, 66, 1, 3);
        }
        let cart = w.new_minecart(0, 6.5, 64.0625, 8.5);
        let cart_id = w.add_entity_id(cart).expect("the cart is added");
        let mut body = survival::make_body(&mut w, "Player", (8, 63, 8), false);
        survival::place(&mut body, 5.0, 64.0, 8.5, 270.0, 0.0);
        body.spawn_protection_ticks = 0;
        let id = w.add_player_entity(Entity::Player(Box::new((*body).clone())));
        body.base.id = id;
        w.entity_map.remove(&id);
        w.player_interact_entity(&mut body, cart_id);
        assert_eq!(body.base.vehicle, Some(cart_id), "mounted");
        // (the client view after the mount: the eyes up, the previous values where the walk left them)
        to_client_view(&mut body);
        if let Some(Entity::Minecart(m)) = w.entity_map.get_mut(&cart_id) {
            m.base.velocity_x = 0.3;
        }
        let mut seat: Option<(f64, f64, f64)> = None;
        let mut swung = false;
        for tick in 0..30 {
            // a click on the way: the arm swings on (`updateArmSwing` runs in the rider's tick too)
            if tick == 5 {
                hand::start_swing(&mut body);
            }
            let progress = body.living.attack_animation_progress;
            // walk_body: the rider's own tick (the world's tick of the mirror counts the tick: not this one)
            let counted = body.base.ticks;
            third_person::ride_tick(&mut body, false);
            assert_eq!(body.base.ticks, counted, "tick {tick}");
            // put_mirror
            let mut copy = (*body).clone();
            to_server_view(&mut copy);
            w.entity_map.insert(id, Entity::Player(Box::new(copy)));
            w.players = vec![(8.0, 64.0, 8.5)];
            w.player_ids = vec![id];
            w.tick_entities();
            // mirror_out
            let (Some(Entity::Player(p)), Some(Entity::Minecart(m))) = (w.entity_map.get(&id), w.entity_map.get(&cart_id)) else { panic!("the entities") };
            let mut nb = p.clone();
            to_client_view(&mut nb);
            body = nb;
            // what the hand lerps (`getAttackAnimationProgress`) goes on from where the last tick left it
            assert_eq!(body.living.last_attack_animation_progress, progress, "tick {tick}");
            swung |= body.living.attack_animation_progress > 0.0;
            let (rl, rn) = ((body.living.last_x, body.living.last_y, body.living.last_z), (body.base.x, body.base.y, body.base.z));
            let (cl, cn) = ((m.last_x, m.last_y, m.last_z), (m.base.x, m.base.y, m.base.z));
            if tick < 2 {
                continue;
            }
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let (r, c) = (drawn(rl, rn, t), drawn(cl, cn, t));
                let d = (r.0 - c.0, r.1 - c.1, r.2 - c.2);
                let s0 = *seat.get_or_insert(d);
                assert!((d.0 - s0.0).abs() < 1.0e-9 && (d.1 - s0.1).abs() < 1.0e-9 && (d.2 - s0.2).abs() < 1.0e-9, "tick {tick} partial {t}: the rider is {d:?} from the cart, was {s0:?}");
            }
        }
        assert!(swung && !body.arm_swinging, "the swing ran its course on the cart");
        assert!(w.entity_map.get(&cart_id).is_some_and(|c| c.base().x > 8.0), "the cart rolled");
        let seat = seat.expect("sampled");
        assert!(seat.0.abs() < 1.0e-9 && seat.2.abs() < 1.0e-9 && seat.1 > 0.5 && seat.1 < 2.5, "a seat above the cart: {seat:?}");
    }

    /// A server game's rider (`seat_rider`) behind a vehicle that moves 0.4 a tick: the model is on its seat at every partial tick (the
    /// seat of the last tick and of this one, not the one place it was put at).
    #[test]
    fn a_rider_of_a_server_game_stays_on_its_seat_between_ticks() {
        let mut w = plateau();
        let mut body = survival::make_body(&mut w, "Player", (8, 63, 8), false);
        survival::place(&mut body, 5.0, 64.0, 8.5, 270.0, 0.0);
        let mut seat_offset: Option<f64> = None;
        for tick in 0..20 {
            let at = |k: i32| (2.0 + 0.4 * k as f64, 64.5 + 0.1 * k as f64, 8.5 + 0.3 * k as f64);
            let (last_cart, cart) = (at(tick), at(tick + 1));
            let ticks = body.base.ticks;
            // (the eyes ride 1.1 above the cart's middle)
            third_person::seat_rider(&mut body, (cart.0, cart.1 + 1.1, cart.2), 270.0, 0.0);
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

    /// The two views change `y` and the `lastY` a frame lerps from together: a body drawn between two ticks does not sweep 1.62 blocks.
    #[test]
    fn the_views_move_the_previous_height_with_the_height() {
        let mut w = plateau();
        let mut b = survival::make_body(&mut w, "Player", (8, 63, 8), false);
        survival::place(&mut b, 8.5, 64.0, 8.5, 0.0, 0.0);
        b.living.last_y = b.base.y - 0.25;
        let gap = b.base.y - b.living.last_y;
        to_server_view(&mut b);
        assert!((b.base.y - b.living.last_y - gap).abs() < 1.0e-9, "the feet's last is the feet's y less the same step");
        b.base.y += 0.1;
        to_client_view(&mut b);
        assert!((b.base.y - b.living.last_y - (gap + 0.1)).abs() < 1.0e-9);
    }

    /// A sneaking click on a tame adult horse reports `OpenHorseMenu` as an entity event, which the world keeps (no server hooks)
    /// while it logs changes; a wild horse or a plain click opens nothing. Both the menu's kind and the living-mount health row
    /// read the same entity.
    #[test]
    fn a_sneaking_click_on_a_tame_horse_opens_its_menu() {
        use mc_core::entity::{HorseState, MobKind};
        let mut w = plateau();
        let mut body = survival::make_body(&mut w, "Player", (8, 63, 8), false);
        survival::place(&mut body, 5.0, 64.0, 8.5, 270.0, 0.0);
        body.spawn_protection_ticks = 0;
        let pid = w.add_player_entity(Entity::Player(Box::new((*body).clone())));
        body.base.id = pid;
        w.entity_map.remove(&pid);
        let mut ids = Vec::new();
        for (flags, z) in [(2, 8.5), (0, 11.5)] {
            let mut m = w.new_animal(MobKind::Horse, 7.0, 64.0, z);
            m.living.horse = Some(HorseState { flags, ..HorseState::default() });
            ids.push(w.add_entity_id(Entity::PathMob(m)).expect("the horse is added"));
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
        assert!(living_health(w.entity_map.get(&ids[0]).unwrap()).is_some_and(|(h, m)| h > 0.0 && m >= h));
    }

    /// `Entity.baseTick`'s portal step is due when the player has been in a portal for 80 ticks, at once in creative.
    #[test]
    fn the_portal_is_due_after_80_ticks_and_at_once_in_creative() {
        let mut w = plateau();
        let mut b = survival::make_body(&mut w, "Player", (8, 63, 8), false);
        assert!(!Game::portal_due(&b));
        b.base.in_portal = true;
        b.base.portal_time = 79;
        assert!(!Game::portal_due(&b));
        b.base.portal_time = 80;
        assert!(Game::portal_due(&b));
        survival::set_mode(&mut b, true);
        b.base.portal_time = 0;
        assert!(Game::portal_due(&b));
        b.base.in_portal = false;
        assert!(!Game::portal_due(&b));
    }
}
