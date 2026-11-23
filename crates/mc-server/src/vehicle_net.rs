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
        // (a 0.7.19 client sends version 1: its moves are taken and it is answered in version 1, never kicked)
        let Some((m, version)) = data.and_then(mc_net::vehicle_channel::decode_any) else { return };
        let eid = self.players[idx].eid;
        // the boat it names must be the one it rides
        let Some(boat) = world.entity_map.get(&eid).and_then(|e| e.base().vehicle) else { return };
        if world.entity_map.get(&boat).is_none_or(|b| b.base().network_id != m.id) {
            return;
        }
        let mv = DriveMove { x: m.x, y: m.y, z: m.z, yaw: m.yaw, velocity: m.velocity, on_ground: m.flags & mc_net::vehicle_channel::FLAG_ON_GROUND != 0 };
        if !world.boat_accept_drive(eid, mv) {
            // refused (too far, a lag burst past the backlog, an unloaded chunk): without a reply the driver sails on from where the server's boat
            // is not, every later move is "too far" and the boat desyncs for good. Tell it where the boat is; the client takes that at any distance.
            if let Some((id, s)) = world.boat_drive_state(eid) {
                let flags = if s.on_ground { mc_net::vehicle_channel::FLAG_ON_GROUND } else { 0 };
                let data = mc_net::vehicle_channel::encode_as(&mc_net::vehicle_channel::VehicleMove { id, x: s.x, y: s.y, z: s.z, yaw: s.yaw, velocity: s.velocity, flags, seq: m.seq }, version);
                let tick = self.ticks;
                self.send(idx, tick, &mc_net::packets::CustomPayload { channel: mc_net::JString::from(mc_net::vehicle_channel::CHANNEL), size: data.len() as i32, data: Some(data) });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::Server;
    use mc_backports::Backports;
    use mc_core::biome_layer::WorldGeneratorType;
    use mc_core::entity::{BoatEntity, Entity};
    use mc_net::vehicle_channel::{self as vc, VehicleMove};

    /// A server with a player riding a boat at (8.5, 70, 8.5): (server, player index, boat eid, the boat's network id).
    fn riding() -> (Server, usize, u64, i32) {
        let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
        let mut world = started.world;
        world.spawn_animals = false;
        world.do_mob_spawning = false;
        let mut server = Server::new(world, 3, 20, 0);
        server.net().arbitrary_attr_hashes = true;
        server.set_backports(Backports::all());
        let idx = server.login("driver");
        for _ in 0..3 {
            server.tick();
        }
        // an air room over a stone floor around (8.5, 70, 8.5), the player in it (the chunks there are loaded)
        let t = server.net().ticks + 1;
        server.world_edit_at(t, |w| {
            for x in 0..32 {
                for z in 0..32 {
                    for y in 60..80 {
                        w.set_block_with_metadata(x, y, z, if y < 70 { 1 } else { 0 }, 0, 3);
                    }
                }
            }
        });
        let t = server.net().ticks + 1;
        server.teleport_player_at(idx, t, 8.5, 70.0, 8.5, 0.0, 0.0);
        server.net().players[idx].teleported = true;
        server.tick();
        server.tick();
        let (boat, nid) = server.with_net(|net, w| {
            let eid = net.players[idx].eid;
            let b = BoatEntity::new(8.5, 70.0, 8.5, w.entity_randoms);
            let boat = w.add_entity_id(Entity::Boat(b)).expect("a boat");
            if let Some(Entity::Player(p)) = w.entity_map.get_mut(&eid) {
                p.base.vehicle = Some(boat);
            }
            let nid = match w.entity_map.get_mut(&boat) {
                Some(Entity::Boat(b)) => {
                    b.base.rider = Some(eid);
                    b.base.network_id
                }
                _ => panic!("a boat"),
            };
            (boat, nid)
        });
        (server, idx, boat, nid)
    }

    fn boat_x(server: &Server, boat: u64) -> f64 {
        server.world.entity_map[&boat].base().x
    }

    /// The `MCRS|Vehicle` data (custom payload packets, id 250) the player was sent: the packet ends with `[i16 size][data]`.
    fn corrections(server: &mut Server, idx: usize) -> Vec<Vec<u8>> {
        let sent: Vec<Vec<u8>> = server.net().players[idx].sent.iter().filter(|p| p.id == 250).filter_map(|p| p.bytes.clone()).collect();
        sent.into_iter()
            .filter_map(|b| [vc::LEN, vc::LEN_V1].into_iter().find(|&n| b.len() > n + 2 && b[b.len() - n - 2..b.len() - n] == (n as i16).to_be_bytes()).map(|n| b[b.len() - n..].to_vec()))
            .collect()
    }

    fn send(server: &mut Server, idx: usize, data: &[u8]) {
        server.with_net(|net, w| net.vehicle_message(w, idx, Some(data)));
    }

    /// A 0.7.19 client (version 1, no `seq`): a sane move is applied and none is answered; a refused one is answered in version 1 with the
    /// server's boat. A version 2 client is answered in version 2 with its `seq`.
    #[test]
    fn a_version_1_driver_is_taken_and_corrected_in_version_1() {
        let (mut s, idx, boat, id) = riding();
        let mv = |x: f64, seq: u32| VehicleMove { id, x, y: 70.0, z: 8.5, yaw: 0.0, velocity: (0.4, 0.0, 0.0), flags: 0, seq };
        let before = corrections(&mut s, idx).len();
        send(&mut s, idx, &vc::encode_as(&mv(8.9, 0), vc::VERSION_1));
        assert!((boat_x(&s, boat) - 8.9).abs() < 1e-9, "the v1 move is applied: {}", boat_x(&s, boat));
        assert_eq!(corrections(&mut s, idx).len(), before, "an accepted move is not answered");
        // too far: refused, answered with the server's boat in version 1
        send(&mut s, idx, &vc::encode_as(&mv(60.0, 0), vc::VERSION_1));
        assert!((boat_x(&s, boat) - 8.9).abs() < 1e-9, "the refused move changes nothing");
        let c = corrections(&mut s, idx);
        assert_eq!(c.len(), before + 1);
        let (m, v) = vc::decode_any(&c[before]).expect("a v1 correction");
        assert_eq!((c[before].len(), v), (vc::LEN_V1, vc::VERSION_1));
        assert!((m.x - 8.9).abs() < 1e-9 && m.id == id, "{m:?}");
        // a v2 driver is answered in v2 with its seq
        send(&mut s, idx, &vc::encode(&mv(60.0, 77)));
        let c = corrections(&mut s, idx);
        assert_eq!(c.len(), before + 2);
        let (m, v) = vc::decode_any(&c[before + 1]).expect("a v2 correction");
        assert_eq!((v, m.seq), (vc::VERSION, 77));
    }
}
