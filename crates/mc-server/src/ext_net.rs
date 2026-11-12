//! The server's side of `MCRS|Ext` (see `mc_net::ext_channel`): a Rust client that lists the channel in its `REGISTER` message is
//! told that `modern-trapdoors` is on, so its world predicts the modern placement, and which backports (BP-1) it should predict. With
//! the switch off and no backport on nothing is sent: not one byte, so the client predicts vanilla and the packets stay as they are.

use mc_net::ext_channel as ch;
use mc_net::packets::CustomPayload;
use mc_net::JString;

use crate::Net;

impl Net {
    /// `REGISTER` from player `idx`: when it lists `MCRS|Ext` and `modern-trapdoors` is on, the player is told so (once per REGISTER).
    pub(crate) fn ext_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if !data.is_some_and(ch::registers) {
            return;
        }
        // the grid shift-click is served only with `craft-shift-into-grid` on (a client asks only when this bit came)
        let flags = (if self.craft_shift_grid { ch::FLAG_CRAFT_SHIFT_GRID } else { 0 }) | if self.modern_trapdoors { ch::FLAG_MODERN_TRAPDOORS } else { 0 };
        let Some(data) = ch::announcement(flags, self.backports.flags()) else { return };
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(ch::CHANNEL), size, data: Some(data) });
    }
}
