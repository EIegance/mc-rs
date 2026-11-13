//! `MCRS|Prec` on the server (MOB-WALL-SNAP, the extension `entity-net-smooth`): the exact positions that vanilla's 1/32 block move packets lose.
//! See `mc_net::prec_channel`. A client that listed the channel gets, after the tracker pass of a tick, one payload with the residual of every
//! entity whose position packet (move or teleport) went to it that tick. With the setting off, or for a client that did not register, nothing is
//! noted and nothing is sent: the packets of the tick are the vanilla ones.

use super::*;
use mc_net::packets::CustomPayload;
use mc_net::prec_channel as ch;

/// What a player's link keeps for the channel.
#[derive(Debug, Default)]
pub struct PrecLink {
    /// The client listed `MCRS|Prec` in a `REGISTER`.
    pub registered: bool,
    /// The residuals of this tick's position packets, sent by [`Net::prec_flush`].
    pub out: Vec<ch::Entry>,
}

impl Net {
    /// `REGISTER` from player `idx`: it listed `MCRS|Prec`.
    pub(crate) fn prec_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if data.is_some_and(ch::registers) {
            self.players[idx].prec.registered = true;
        }
    }

    /// A position packet of the entity `nid` (the vanilla values `sent`, 1/32 blocks) went to its trackers; its exact position is `at`. Noted for the
    /// trackers that registered the channel.
    pub(crate) fn prec_note(&mut self, watchers: &[i32], nid: i32, at: (f64, f64, f64), sent: (i32, i32, i32)) {
        if !self.entity_net_smooth {
            return;
        }
        let entry = ch::Entry { id: nid, r: (ch::residual(at.0, sent.0), ch::residual(at.1, sent.1), ch::residual(at.2, sent.2)) };
        // (the viewers come from the caller: `tracker_tick` holds the entry of the entity out of its table slot while it runs; and the index
        // of a viewer is `player_index_of`, not a scan)
        for &w in watchers {
            if let Some(i) = self.player_index_of(w) {
                if self.players[i].prec.registered {
                    self.players[i].prec.out.push(entry);
                }
            }
        }
    }

    /// The noted residuals, one payload (or more, over the cap) per player; then the lists are empty.
    pub(crate) fn prec_flush(&mut self) {
        if !self.entity_net_smooth {
            return;
        }
        let tick = self.ticks;
        for idx in 0..self.players.len() {
            if self.players[idx].prec.out.is_empty() {
                continue;
            }
            let out = std::mem::take(&mut self.players[idx].prec.out);
            for chunk in out.chunks(ch::MAX_ENTRIES) {
                let data = ch::encode(chunk);
                self.send(idx, tick, &CustomPayload { channel: mc_net::JString::from(ch::CHANNEL), size: data.len() as i32, data: Some(data) });
            }
        }
    }
}
