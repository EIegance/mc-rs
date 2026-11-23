//! Extension channels go only to the peers that announced them (the plugin-channel convention of this game: a client lists a channel in its
//! `REGISTER` message, the server sends on it only then). `MCRS|Spec`, `MCRS|Dust`, `MCRS|Hook` and `MCRS|Bite` were sent to every player (a
//! vanilla client ignores unknown channels, so it was harmless, but a vanilla peer should get nothing extra), and the Custom Painting spawn rode
//! `MCRS|Art` to every tracker (a client that did not register the art channel never draws it, and an older art client was sent a version it
//! refuses). [`Net::send`] drops a message on one of these channels for a player that did not list it; a `REGISTER` that comes late (the
//! client sends it right after the login, the chunks and entities may be sent first) makes [`Net::channels_resend`] send what was missed.

use mc_core::entity::{Entity, HangingKind};
use mc_core::world::World;
use mc_net::dust_channel;
use mc_net::hook_channel;
use mc_net::spec_channel;

use crate::Net;

pub(crate) const CH_SPEC: u8 = 1;
pub(crate) const CH_DUST: u8 = 2;
pub(crate) const CH_HOOK: u8 = 4;
pub(crate) const CH_BITE: u8 = 8;
pub(crate) const CH_DAY: u8 = 16;
pub(crate) const CH_RAGDOLL: u8 = 32;

/// The bit a gated channel has in `ServerPlayer::channels` (the art channel is gated by the art registry).
fn bit_of(channel: &str) -> Option<u8> {
    Some(match channel {
        spec_channel::CHANNEL => CH_SPEC,
        dust_channel::CHANNEL => CH_DUST,
        hook_channel::CHANNEL => CH_HOOK,
        hook_channel::BITE_CHANNEL => CH_BITE,
        mc_net::day_channel::CHANNEL => CH_DAY,
        mc_net::ragdoll_channel::CHANNEL => CH_RAGDOLL,
        _ => return None,
    })
}

/// The channel name of a packet 250 body (`[u16 chars][UTF-16BE]...`).
pub(crate) fn channel_of(body: &[u8]) -> Option<String> {
    let n = u16::from_be_bytes([*body.first()?, *body.get(1)?]) as usize;
    let raw = body.get(2..2 + n * 2)?;
    Some(String::from_utf16_lossy(&(0..n).map(|i| u16::from_be_bytes([raw[i * 2], raw[i * 2 + 1]])).collect::<Vec<_>>()))
}

/// The gated channels a `REGISTER` message lists.
pub(crate) fn listed(data: &[u8]) -> u8 {
    if data.len() > 16 * 1024 {
        return 0;
    }
    data.split(|b| *b == 0).filter_map(|n| std::str::from_utf8(n).ok()).filter_map(bit_of).fold(0, |a, b| a | b)
}

impl Net {
    /// Whether a message on `channel` may go to player `idx`: the channels above need the player's `REGISTER`, every other channel and every
    /// vanilla packet is not looked at here.
    pub(crate) fn channel_allowed(&self, idx: usize, channel: &str) -> bool {
        if channel == mc_net::art_channel::CHANNEL {
            return self.art.is_registered(self.players[idx].conn);
        }
        bit_of(channel).is_none_or(|b| self.players[idx].channels & b != 0)
    }

    /// `REGISTER` from player `idx`: the gated channels it lists are open from now on. Returns the bits that were not open before.
    pub(crate) fn channels_register(&mut self, idx: usize, data: Option<&[u8]>) -> u8 {
        let bits = data.map_or(0, listed);
        let newly = bits & !self.players[idx].channels;
        self.players[idx].channels |= bits;
        newly
    }

    /// What the player missed before it listed the channels `newly`: the spectator list, the dust crosses of the chunks it holds, the hook
    /// and bite state of the bobbers it tracks. (The Custom Painting spawns: [`Net::art_late_spawns`], after the art registration.)
    pub(crate) fn channels_resend(&mut self, world: &World, idx: usize, newly: u8) {
        if newly & CH_SPEC != 0 && !self.spectators.is_empty() {
            self.spectator_send(idx);
        }
        if newly & CH_DAY != 0 {
            let tick = self.ticks;
            self.send_played(idx, tick);
        }
        if newly & CH_RAGDOLL != 0 && !self.ragdolls.is_empty() {
            for (nid, _) in self.tracked_by(idx) {
                self.ragdoll_state_to(idx, nid);
            }
        }
        if newly & CH_DUST != 0 {
            let eid = self.players[idx].eid;
            let cols: Vec<(i32, i32)> = self
                .chunk_map
                .holders
                .iter()
                .filter(|(k, h)| h.players.contains(&eid) && !self.players[idx].pending_chunks.contains(k))
                .map(|(k, _)| *k)
                .collect();
            self.dust_send_cells(world, idx, &cols);
        }
        if newly & (CH_HOOK | CH_BITE) != 0 {
            for (nid, eid) in self.tracked_by(idx) {
                if let Some(Entity::Bobber(_)) = world.entity_map.get(&eid) {
                    self.bobber_state_to(world, idx, nid, eid);
                }
            }
        }
    }

    /// The Custom Painting spawns of the paintings player `idx` tracks (it just registered `MCRS|Art`; they were dropped before).
    pub(crate) fn art_late_spawns(&mut self, world: &World, idx: usize) {
        let tick = self.ticks;
        for (nid, eid) in self.tracked_by(idx) {
            if let Some(e @ Entity::Hanging(h)) = world.entity_map.get(&eid) {
                if matches!(h.kind, HangingKind::CustomPainting { .. }) {
                    let p = self.create_add_packet(world, nid, e);
                    self.send(idx, tick, p.as_ref());
                }
            }
        }
    }

    /// `(network id, entity id)` of the entities player `idx` tracks.
    fn tracked_by(&self, idx: usize) -> Vec<(i32, u64)> {
        let me = self.players[idx].network_id;
        self.entity_map
            .entities
            .key_list()
            .into_iter()
            .filter_map(|nid| match self.entity_map.entities.get(&nid) {
                Some(Some(t)) if t.players.contains_key(&me) => Some((nid, t.eid)),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ServerPlayer;
    use mc_net::packets::CustomPayload;
    use mc_net::JString;

    fn net(n: usize) -> Net {
        let mut net = Net::new(3, 10, 0);
        net.net_mode = true;
        for i in 0..n {
            let mut p = ServerPlayer::new(1, 1, format!("P{i}"), 0);
            p.conn = i as u32 + 1;
            p.network_id = 100 + i as i32;
            net.players.push(p);
        }
        net
    }

    fn payload(channel: &str, data: Vec<u8>) -> CustomPayload {
        CustomPayload { channel: JString::from(channel), size: data.len() as i32, data: Some(data) }
    }

    fn take(n: &mut Net, i: usize) -> Vec<u8> {
        std::mem::take(&mut n.players[i].outbox)
    }

    #[test]
    fn gated_channels_go_only_to_a_player_that_listed_them() {
        let mut n = net(2);
        let all = [
            payload(spec_channel::CHANNEL, spec_channel::encode(&["a".to_string()])),
            payload(dust_channel::CHANNEL, dust_channel::encode(1, 2, 3, true)),
            payload(hook_channel::CHANNEL, hook_channel::encode(5, 6)),
            payload(hook_channel::BITE_CHANNEL, hook_channel::encode_bite(5, true)),
        ];
        for p in &all {
            n.broadcast(0, p);
        }
        assert!(take(&mut n, 0).is_empty() && take(&mut n, 1).is_empty(), "nothing before the REGISTER");
        // player 1 lists two of them (and channels that are not gated), player 0 only a channel that is not
        assert_eq!(n.channels_register(1, Some(b"MCRS|Skin\0MCRS|Spec\0MCRS|Bite")), CH_SPEC | CH_BITE);
        assert_eq!(n.channels_register(0, Some(b"MCRS|Skin\0MCRS|Ench")), 0);
        for p in &all {
            n.broadcast(0, p);
        }
        assert!(take(&mut n, 0).is_empty(), "player 0 listed none");
        let got = take(&mut n, 1);
        let chans: Vec<String> = {
            let mut r = mc_net::In::new(&got);
            let mut v = Vec::new();
            while let Ok(id) = r.byte() {
                assert_eq!(id as u8, 250);
                let mut p = CustomPayload::default();
                mc_net::Packet::read(&mut p, &mut r).unwrap();
                v.push(p.channel.to_string_lossy().to_string());
            }
            v
        };
        assert_eq!(chans, [spec_channel::CHANNEL, hook_channel::BITE_CHANNEL]);
        // a second REGISTER opens nothing new
        assert_eq!(n.channels_register(1, Some(b"MCRS|Spec")), 0);
    }

    #[test]
    fn a_channel_that_is_not_gated_and_vanilla_packets_are_not_touched() {
        let mut n = net(1);
        n.send(0, 0, &payload("MC|Brand", b"vanilla".to_vec()));
        n.send(0, 0, &payload(mc_net::skin_channel::CHANNEL, vec![1, 2, 3]));
        n.send(0, 0, &mc_net::packets_gen::KeepAlive { timeMillis: 7 });
        assert!(!take(&mut n, 0).is_empty());
        // the art channel (the Custom Painting spawn) needs the art registration
        n.send(0, 0, &payload(mc_net::art_channel::CHANNEL, vec![3, 0]));
        assert!(take(&mut n, 0).is_empty());
    }

    #[test]
    fn a_plugin_message_over_the_length_limit_is_dropped_not_wrapped() {
        let mut n = net(1);
        n.send(0, 0, &payload("MC|Brand", vec![7; crate::MAX_PLUGIN_PAYLOAD]));
        let ok = take(&mut n, 0).len();
        assert!(ok > crate::MAX_PLUGIN_PAYLOAD, "the largest payload goes out whole");
        n.send(0, 0, &payload("MC|Brand", vec![7; crate::MAX_PLUGIN_PAYLOAD + 1]));
        assert!(take(&mut n, 0).is_empty(), "one byte more would wrap the length: dropped");
        n.send(0, 0, &payload("MC|Brand", vec![7; 40_000]));
        assert!(take(&mut n, 0).is_empty());
        // the next packet is unharmed
        n.send(0, 0, &payload("MC|Brand", b"vanilla".to_vec()));
        assert!(!take(&mut n, 0).is_empty());
    }

    #[test]
    fn the_channel_name_is_read_from_the_encoded_body() {
        let mut o = mc_net::Out::new();
        mc_net::Packet::write(&payload("MCRS|Hook", vec![1]), &mut o).unwrap();
        assert_eq!(channel_of(&o.buf).as_deref(), Some("MCRS|Hook"));
        assert_eq!(channel_of(&[]), None);
        assert_eq!(channel_of(&[0, 9, 0, 1]), None);
    }
}
