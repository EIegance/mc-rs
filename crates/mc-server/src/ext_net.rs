//! The server's side of `MCRS|Ext` (see `mc_net::ext_channel`): a Rust client that lists the channel in its `REGISTER` message is
//! told that `modern-trapdoors` is on, so its world predicts the modern placement. With the switch off nothing is sent: not one
//! byte, so the client predicts vanilla and the packets stay as they are.

use mc_net::ext_channel as ch;
use mc_net::packets::CustomPayload;
use mc_net::JString;

use crate::Net;

impl Net {
    /// `REGISTER` from player `idx`: when it lists `MCRS|Ext` and `modern-trapdoors` is on, the player is told so (once per REGISTER).
    pub(crate) fn ext_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if !self.modern_trapdoors || !data.is_some_and(ch::registers) {
            return;
        }
        let tick = self.ticks;
        let data = ch::encode(ch::FLAG_MODERN_TRAPDOORS);
        let size = data.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(ch::CHANNEL), size, data: Some(data) });
    }
}
