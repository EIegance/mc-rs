//! The server's side of `MCRS|Ext` (see `mc_net::ext_channel`): a Rust client that lists the channel in its `REGISTER` message is
//! told that `modern-trapdoors` is on, so its world predicts the modern placement, and which backports (BP-1) it should predict. With
//! the switch off and no backport on nothing is sent: not one byte, so the client predicts vanilla and the packets stay as they are.

use mc_net::ext_channel as ch;
use mc_net::packets::CustomPayload;
use mc_net::JString;

use crate::Net;

impl Net {
    /// `REGISTER` from player `idx`: when it lists `MCRS|Ext` and `modern-trapdoors` is on, the player is told so (once per REGISTER).
    pub(crate) fn ext_register(&mut self, idx: usize, data: Option<&[u8]>, mounts_used: bool) {
        if !data.is_some_and(ch::registers) {
            return;
        }
        // the grid shift-click is served only with `craft-shift-into-grid` on (a client asks only when this bit came)
        let flags = self.announced_flags();
        let Some(data) = ch::announcement(flags, mc_backports::with_mounts_used(self.backports.flags(), mounts_used)) else { return };
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(ch::CHANNEL), size, data: Some(data) });
    }

    /// The bits this server announces: the per-server switches of `Net` and the process-wide Sonar and Illumination.
    pub(crate) fn announced_flags(&self) -> u8 {
        // the grid shift-click is served only with `craft-shift-into-grid` on (a client asks only when this bit came)
        (if self.craft_shift_grid { ch::FLAG_CRAFT_SHIFT_GRID } else { 0 })
            | if self.modern_trapdoors { ch::FLAG_MODERN_TRAPDOORS } else { 0 }
            // (the process holds both switches: the dedicated server's `main` or the single-player world's open sets them; off sends no bit)
            | if mc_core::sonar::active() { ch::FLAG_SONAR } else { 0 }
            | if mc_core::illum::active() { ch::FLAG_ILLUMINATION } else { 0 }
            // (RAGDOLL V2: the server simulates a collapse and streams the body; without the bit the key is the client's own RD-1 collapse)
            | if self.ragdoll_physics { ch::FLAG_RAGDOLL } else { 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world that has had a floor button announces it (a bit that is no backport) even with every backport off; the client reads it back.
    #[test]
    fn the_mounts_used_bit_rides_the_announcement() {
        let flags = mc_backports::with_mounts_used(mc_backports::Backports::none().flags(), true);
        let data = ch::announcement(0, flags).expect("a world with floor buttons has something to say");
        let (_, bits) = ch::decode_all(&data).unwrap();
        assert!(mc_backports::mounts_used(bits));
        assert_eq!(mc_backports::Backports::from_flags(bits), mc_backports::Backports::none(), "it switches no backport on");
        assert!(ch::announcement(0, mc_backports::with_mounts_used(0, false)).is_none(), "a world without them sends nothing, as before");
    }

    /// The Sonar and Illumination bits follow the process switches; with both off (and nothing else on) the announcement stays empty (vanilla).
    #[test]
    fn the_sonar_and_illumination_bits_follow_the_switches_and_off_sends_nothing() {
        let net = Net::new(3, 1, 0);
        for (sonar, illum) in [(false, false), (true, false), (false, true), (true, true)] {
            let flags = mc_core::sonar::scoped(sonar, || mc_core::illum::scoped(illum, || net.announced_flags()));
            assert_eq!((ch::sonar(flags), ch::illumination(flags)), (sonar, illum));
            assert_eq!(ch::announcement(flags, 0).is_some(), sonar || illum);
        }
    }
}
