//! Items in and out of the hands (D207): the drop key, the middle click and the pickup animation.
//!
//! - `Minecraft.runTick`: `dropKey` -> `player.dropItem(Screen.isControlDown())`. A server game sends `PlayerHandActionPacket(4)`
//!   (`3` with Control: the whole stack) and waits for the server's slot packets.
//! - `Minecraft.doPick` (`pickItemKey`, the middle button): [`crate::pick_block`].
//! - `ClientNetworkHandler.handleEntityPickup` (packet 22): the sound and the [`PickupFx`] that flies the entity to the collector.

use super::*;
use crate::pick_block;
use crate::pickup_fx::PickupFx;

impl Game {
    /// The drop key (`Q`; `whole` with Control): one item of the held stack, or all of it, is thrown.
    pub fn drop_item(&mut self, whole: bool) {
        if let Some(r) = self.remote.as_mut() {
            // `LocalClientPlayerEntity.dropItem`: the packet only (status 3 drops the stack, 4 one item); the server's slot
            // packet puts the inventory right and its item entity comes with the tracker
            r.net.send_dig(if whole { 3 } else { 4 }, 0, 0, 0, 0);
            return;
        }
        if self.body.is_none() || self.is_dead() {
            return;
        }
        self.with_body(|w, b| w.player_drop_selected_item(b, whole));
    }

    /// The middle click: `Minecraft.doPick()`. The held-item gate is the caller's (`hasItemInUse` swallows the click).
    pub fn pick_block(&mut self) {
        if self.is_dead() || self.world.is_none() || self.body.is_none() {
            return;
        }
        let in_use = self.body.as_ref().is_some_and(|b| b.item_in_use.is_some()) || self.remote.as_ref().is_some_and(|r| r.using);
        if in_use {
            return;
        }
        let creative = self.player.borrow().creative;
        let pick = match self.crosshair_entity() {
            // an entity under the crosshair (nearer than the block): creative only, and nothing else is picked then
            Some(e) => {
                if !creative {
                    return;
                }
                match e.as_ref().and_then(pick_block::entity_pick) {
                    Some(p) => p,
                    None => return,
                }
            }
            None => {
                let Some(h) = self.target else { return };
                let Some(w) = self.world.as_mut() else { return };
                let (block, meta) = (w.get_block(h.x, h.y, h.z), w.get_block_metadata(h.x, h.y, h.z));
                let skull = || match w.get_block_entity(h.x, h.y, h.z) {
                    Some(mc_core::block_entity::BlockEntity::Skull { skull_type, .. }) => Some(*skull_type),
                    _ => None,
                };
                match catch_unwind(AssertUnwindSafe(|| pick_block::block_pick(block, meta, skull))) {
                    Ok(Some(p)) => p,
                    Ok(None) => return,
                    Err(e) => {
                        let t = panic_text(e);
                        self.report(&format!("Not ported: {t}"));
                        return;
                    }
                }
            }
        };
        let mut p = self.player.borrow_mut();
        let mut selected = p.selected;
        pick.select_slot(&mut p.inv, &mut selected, creative);
        p.select(selected);
        if creative {
            // `addItemToCreativeMenu(inventory.getItem(selectedSlot), slots.size() - 9 + selectedSlot)`: the packet in a server game
            let item = p.inv.items[selected].clone();
            p.creative_send(36 + selected as i32, item);
        }
    }

    /// The entity under the crosshair (`crosshairTarget.type == ENTITY`): None when it is the block or nothing; Some(None) for an
    /// ender dragon's part (an entity whose `Entities.getId` is 0: nothing is picked from it).
    fn crosshair_entity(&self) -> Option<Option<Entity>> {
        let r = self.remote.as_ref()?;
        let id = self.pick_remote_entity()?;
        Some(r.net.entities.map.get(&id).map(|e| e.entity.clone()))
    }

    /// `handleEntityPickup`: the sound (`random.orb` for an experience orb, else `random.pop`, volume 0.2, pitch from two draws of the
    /// handler's Random) at the entity, and the particle that flies it to `collector` (a network id; None: the local player).
    pub(super) fn pickup_effect(&mut self, entity: Entity, hidden: bool, collector: Option<i32>) {
        let what = match &entity {
            Entity::Item(it) => format!("item {}x{}", it.stack.id, it.stack.size),
            Entity::XpOrb(o) => format!("xp_orb {}", o.xp),
            Entity::Arrow(_) => "arrow".to_string(),
            _ => "entity".to_string(),
        };
        eprintln!("[client] pickup {what} collector={}", collector.map_or("local".to_string(), |c| c.to_string()));
        // S2: `ClientNetworkHandler.handleEntityPickup` plays `world.playSound((Entity)entity, "random.orb" | "random.pop", 0.2F, pitch)`.
        // That is `World.playSound(entity, ...)`, which only calls the client's listener, and `WorldRenderer.playSound` is empty: silent.
        // The server's own pop (its `playSound` in the pickup, packet 62, or the sandbox's `item_on_player_collision`) is what is heard.
        // The two pitch draws are still made.
        let _pitch = ((self.drop_random.next_float() - self.drop_random.next_float()) * 0.7f32 + 1.0f32) * 2.0f32;
        if !hidden {
            self.pickups.push(PickupFx::new(entity, collector));
        }
    }

    /// One tick of the pickup particles (`ParticleManager.tick`): a particle is removed on its third tick.
    pub(super) fn tick_pickups(&mut self) {
        self.pickups.retain_mut(|p| p.tick());
    }

    /// The collector's interpolated place (`prevX + (x - prevX) * tickDelta`, the eyes' height for the local player).
    fn collector_position(&self, collector: Option<i32>, partial: f32) -> (f64, f64, f64) {
        let known = collector.and_then(|id| self.remote.as_ref()?.net.entities.map.get(&id)).map(|e| &e.entity);
        match known {
            Some(e) => {
                let b = e.base();
                let last = match e {
                    Entity::Player(p) => (p.living.last_x, p.living.last_y, p.living.last_z),
                    Entity::PathMob(m) => (m.living.last_x, m.living.last_y, m.living.last_z),
                    _ => (b.x, b.y, b.z),
                };
                let t = partial as f64;
                (last.0 + (b.x - last.0) * t, last.1 + (b.y - last.1) * t, last.2 + (b.z - last.2) * t)
            }
            None => {
                let t = partial as f64;
                (self.prev.0 + (self.pos.0 - self.prev.0) * t, self.prev.1 + (self.pos.1 - self.prev.1) * t, self.prev.2 + (self.pos.2 - self.prev.2) * t)
            }
        }
    }

    /// `EntityPickupParticle.render`: each collected entity at its point of the flight, lit as the particle's cell is.
    pub(super) fn render_pickups(&self, ctx: &mut Ctx, view: &crate::entity_render::View, cam: (f64, f64, f64), partial: f32) {
        for p in &self.pickups {
            let c = self.collector_position(p.collector, partial);
            let at = p.position(c, partial);
            let (lx, ly, lz) = p.light_cell();
            let level = if self.chunk_at(lx >> 4, lz >> 4).is_some() { self.light_color(lx, ly, lz) } else { 0 };
            // (GFXFIX-3)
            let level = crate::dyn_lights::raise(level, [at.0, at.1, at.2]);
            render_gl::set_lightmap_coords((level % 65536) as f32, (level / 65536) as f32);
            unsafe { gl::Color4f(1.0, 1.0, 1.0, 1.0) };
            crate::entity_render::render_entity_with(ctx, &p.entity, view, Some((at.0 - cam.0, at.1 - cam.1, at.2 - cam.2)));
        }
    }
}
