//! The server's side of `MCRS|Chunks` (HZ-2, see `mc_net::chunk_pace`): with `chunk-send-rate` Auto, a Rust client that listed the channel in its
//! `REGISTER` is sent chunks at a rate that follows its acks. Anything else (a fixed rate, a client without the channel, the performance
//! layer off) never gets past the first `if`: the same chunks a tick as before, not one extra packet.

use mc_net::chunk_pace as cp;
use mc_net::packets::CustomPayload;
use mc_net::JString;

use crate::Net;

/// What the server knows about one player's `MCRS|Chunks` state.
#[derive(Debug, Default)]
pub struct PaceLink {
    /// The client listed `MCRS|Chunks` in its REGISTER.
    pub registered: bool,
    /// The send rate adapted to the client's acks.
    pub pacer: cp::Pacer,
}

impl Net {
    /// Whether player `idx` is sent chunks by its acks (Auto on, the client listed the channel).
    pub(crate) fn pace_active(&self, idx: usize) -> bool {
        self.chunk_send_auto && self.players[idx].pace.registered
    }

    /// `REGISTER` from player `idx`: it listed `MCRS|Chunks`.
    pub(crate) fn pace_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if data.is_some_and(cp::registers) {
            self.players[idx].pace.registered = true;
        }
    }

    /// `MCRS|Chunks` from player `idx`: an ack. Anything else (or an ack with Auto off) is ignored.
    pub(crate) fn pace_message(&mut self, idx: usize, data: Option<&[u8]>) {
        if !self.pace_active(idx) {
            return;
        }
        let Some(ack) = data.and_then(cp::decode_ack) else { return };
        let tick = self.ticks;
        self.players[idx].pace.pacer.ack(tick, &ack);
    }

    /// How many chunks player `idx` may be sent this tick: its pacer's budget when it is paced, else the fixed rate.
    pub(crate) fn pace_budget(&self, idx: usize) -> usize {
        if self.pace_active(idx) {
            self.players[idx].pace.pacer.budget(self.ticks, self.chunk_bytes_cap)
        } else {
            self.chunk_send_rate.max(1)
        }
    }

    /// `chunks` chunks (`raw_bytes` before compression) were just sent to player `idx`: the batch marker follows them when it is paced.
    pub(crate) fn pace_sent(&mut self, idx: usize, chunks: usize, raw_bytes: usize) {
        if !self.pace_active(idx) {
            return;
        }
        let tick = self.ticks;
        let batch = self.players[idx].pace.pacer.sent(tick, chunks, raw_bytes);
        let data = cp::encode_batch(&batch);
        let size = data.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(cp::CHANNEL), size, data: Some(data) });
    }
}
