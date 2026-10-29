//! The server's side of `MCRS|Pick` (see `mc_net::pick_channel`; `bp_pick_nbt`): a creative player who Ctrl+middle-clicked a block gets the block
//! entity's data on the stack in the hotbar slot the message names. Nothing is sent or changed when the switch is off, the player is not in
//! creative mode, the block is out of reach or the stack is not the block's item.

use crate::handler::with_player;
use crate::Net;
use mc_core::entity::Entity;
use mc_core::world::World;
use mc_net::packets_gen::InventoryMenuSlotContent;

/// The farthest a block may be from the player's feet, squared (creative reach 5, a margin for the client's lag).
const REACH_SQ: f64 = 10.0 * 10.0;

impl Net {
    /// `MCRS|Pick` from player `idx`.
    pub(crate) fn pick_message(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        if !self.backports.is(mc_backports::Feature::PickNbt) {
            return;
        }
        let Some(pick) = data.and_then(mc_net::pick_channel::decode).filter(|p| p.with_data()) else { return };
        let eid = self.players[idx].eid;
        let (creative, at) = match world.entity_map.get(&eid) {
            Some(Entity::Player(p)) => (p.game_mode == 1, (p.base.x, p.base.y, p.base.z)),
            _ => return,
        };
        let (dx, dy, dz) = (at.0 - (pick.x as f64 + 0.5), at.1 - (pick.y as f64 + 0.5), at.2 - (pick.z as f64 + 0.5));
        if !creative || dx * dx + dy * dy + dz * dz > REACH_SQ || !world.has_chunk(pick.x >> 4, pick.z >> 4) {
            return;
        }
        let slot = pick.slot as usize;
        let stack = with_player(world, eid, |w, p| {
            let st = p.inventory.items[slot].as_mut()?;
            mc_core::bp_ext::pick_nbt::attach(w, pick.x, pick.y, pick.z, st).then(|| st.clone())
        });
        if let Some(st) = stack {
            let tick = self.ticks;
            self.send(idx, tick, &InventoryMenuSlotContent { menuId: 0, slot: 36 + slot as i32, item: Some(crate::tracker::net_item(&st)) });
        }
    }
}
