//! The server's side of `MCRS|Vehicle` (see `mc_net::vehicle_channel`; `bp_boats`): the driver of a boat tells where its client moved it, and the
//! server takes the move when it is one a boat can make (`World::boat_accept_drive`).

use crate::Net;
use mc_core::world::{DriveMove, World};

impl Net {
    /// `MCRS|Vehicle` from player `idx`.
    pub(crate) fn vehicle_message(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        if !self.backports.is(mc_backports::Feature::Boats) {
            return;
        }
        let Some(m) = data.and_then(mc_net::vehicle_channel::decode) else { return };
        let eid = self.players[idx].eid;
        // the boat it names must be the one it rides
        let Some(boat) = world.entity_map.get(&eid).and_then(|e| e.base().vehicle) else { return };
        if world.entity_map.get(&boat).is_none_or(|b| b.base().network_id != m.id) {
            return;
        }
        let mv = DriveMove { x: m.x, y: m.y, z: m.z, yaw: m.yaw, velocity: m.velocity, on_ground: m.flags & mc_net::vehicle_channel::FLAG_ON_GROUND != 0 };
        world.boat_accept_drive(eid, mv);
    }
}
