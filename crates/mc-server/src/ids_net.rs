//! The server's side of `MCRS|Ids` (FALLBACKS F3, `mc_net::ids_channel`): a Rust client tells which ids it knows (its `COMPAT`); one that does not is inferred from its `REGISTER`
//! (`MCRS|Ext` 30, `MCRS|Sonar` 31) and a client that sends nothing is vanilla (0). The level decides what `fallback_sub` rewrites in everything the client is sent. Never a kick.
//!
//! The chunks go out before the client's `REGISTER` arrives (it is sent after the login), so when the level rises the chunks the player holds are sent again (as the client now
//! knows the ids, or with fewer stand-ins) and its windows are refreshed. Nothing is resent for a client that was at or above the ceiling already, and a client that never
//! registers never pays for it.

use crate::Net;
use mc_core::fallback;
use mc_core::world::World;
use mc_net::{ext_channel, ids_channel};

impl Net {
    /// `REGISTER` from player `idx` (after the registrations that set the level's parts): `MCRS|Ext` listed, or `MCRS|Sonar` (the player's `sonar_registered`).
    pub(crate) fn ids_register(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        if data.is_some_and(ext_channel::registers) {
            self.players[idx].fb_ext = true;
        }
        self.ids_refresh(world, idx);
    }

    /// The `MCRS|Ids` message: the level the client announces. A payload of another version or length is ignored.
    pub(crate) fn ids_message(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        let Some(level) = data.and_then(ids_channel::decode) else { return };
        self.players[idx].fb_announced = Some(level);
        self.ids_refresh(world, idx);
    }

    /// The level from what is known; when it rose, what the client was sent before is sent again.
    fn ids_refresh(&mut self, world: &mut World, idx: usize) {
        let p = &mut self.players[idx];
        let (old, new) = (p.fb_level, fallback::client_level(p.fb_announced, p.fb_ext, p.sonar_registered));
        p.fb_level = new;
        if new > old && old < fallback::sub_ceiling() && self.in_world(world, idx) {
            self.ids_resend(world, idx);
        }
    }

    /// The chunks the player holds and has been sent, whole, and the windows it has open (the inventory, the cursor): at its new level.
    fn ids_resend(&mut self, world: &mut World, idx: usize) {
        let (tick, eid) = (self.ticks, self.players[idx].eid);
        let mut keys: Vec<(i32, i32)> = self
            .chunk_map
            .holders
            .iter()
            .filter(|(k, h)| h.players.contains(&eid) && !self.players[idx].pending_chunks.contains(k) && world.has_chunk(k.0, k.1))
            .map(|(k, _)| *k)
            .collect();
        keys.sort_unstable();
        for (cx, cz) in keys {
            let pkt = crate::data::chunk_packet(world, cx, cz, true, 65535);
            self.send(idx, tick, &pkt);
        }
        self.send_menu_contents(world, idx);
    }
}
