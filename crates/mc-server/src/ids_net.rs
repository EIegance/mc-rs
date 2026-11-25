//! The server's side of `MCRS|Ids` (FALLBACKS F3, `mc_net::ids_channel`): a Rust client tells which ids it knows (its `COMPAT`); one that does not is inferred from its `REGISTER`
//! (`MCRS|Ext` 30, `MCRS|Sonar` 31) and a client that sends nothing is vanilla (0). The level decides what `fallback_sub` rewrites in everything the client is sent. Never a kick.
//!
//! The chunks go out before the client's `REGISTER` arrives (it is sent after the login), so when the level rises the blocks of the chunks the player holds that were stand-ins are
//! sent again as block changes (a chunk full of them whole) and its windows are refreshed. Nothing is resent for a client that was at or above the ceiling already, and a client that never
//! registers never pays for it.

use crate::{data, Net};
use mc_core::fallback;
use mc_core::world::World;
use mc_net::{ext_channel, ids_channel};

/// Packets audit 1125 M1: the ticks between two resends to one connection, and the level rises one connection may announce (always on, not a `server-hardening` limit).
pub const IDS_RESEND_GAP: i32 = 10;
pub const MAX_IDS_RISES: u8 = 8;

impl Net {
    /// `REGISTER` from player `idx` (after the registrations that set the level's parts): `MCRS|Ext` listed, or `MCRS|Sonar` (the player's `sonar_registered`).
    pub(crate) fn ids_register(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        if data.is_some_and(ext_channel::registers) {
            self.players[idx].fb_ext = true;
        }
        if data.is_some_and(mc_net::vox_channel::registers) {
            self.players[idx].fb_vox = true;
        }
        self.ids_refresh(world, idx);
    }

    /// The `MCRS|Ids` message: the level the client announces. A payload of another version or length is ignored.
    pub(crate) fn ids_message(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        let Some(level) = data.and_then(ids_channel::decode) else { return };
        // only rises count: a client that toggled the level (0, MAX, 0, MAX ...) made every rise rescan all its chunks (audit 1115 #2); with the level never lowered
        // it costs at most one resend per step up to the ceiling
        if self.players[idx].fb_announced.is_some_and(|a| level <= a) {
            return;
        }
        // packets audit 1125 M1: a connection takes at most MAX_IDS_RISES rises (a client announces once or twice); the rest is dropped unread
        if self.players[idx].fb_rises >= MAX_IDS_RISES {
            return;
        }
        self.players[idx].fb_rises += 1;
        self.players[idx].fb_announced = Some(level);
        self.ids_refresh(world, idx);
    }

    /// The level from what is known; when it rose, the resend is marked for [`Net::ids_flush`] (packets audit 1125 M1: the rises of one tick make one resend at the final level).
    fn ids_refresh(&mut self, _world: &mut World, idx: usize) {
        let p = &mut self.players[idx];
        let (old, new) = (p.fb_level, fallback::client_level(p.fb_announced, p.fb_ext, p.fb_vox, p.sonar_registered));
        p.fb_level = new;
        if new > old && old < fallback::sub_ceiling() {
            p.fb_resend_from = Some(p.fb_resend_from.map_or(old, |f| f.min(old)));
        }
    }

    /// After a player's packets of the tick: the one resend of what the rises since the last one made stand-ins, at the level now. At most one per [`IDS_RESEND_GAP`] ticks
    /// per connection (a later rise waits for the gap to pass; nothing is lost, the level itself is already in force).
    pub(crate) fn ids_flush(&mut self, world: &mut World, idx: usize) {
        let Some(from) = self.players[idx].fb_resend_from else { return };
        if self.ticks.wrapping_sub(self.players[idx].fb_resend_tick) < IDS_RESEND_GAP {
            return;
        }
        self.players[idx].fb_resend_from = None;
        if !self.in_world(world, idx) {
            return;
        }
        self.players[idx].fb_resend_tick = self.ticks;
        self.players[idx].fb_resends += 1;
        let new = self.players[idx].fb_level;
        if from < new {
            self.ids_resend(world, idx, from, new);
        }
    }

    /// What the client was sent as a stand-in and now knows: every block of the chunks it holds (and was sent) whose stand-in at the old level is not its stand-in at the new one,
    /// as a block change (a chunk with more than [`MANY`] of them is sent whole), and the windows it has open (the inventory, the cursor).
    fn ids_resend(&mut self, world: &mut World, idx: usize, old: u32, new: u32) {
        /// Block changes for one chunk up to this many; above it the chunk goes whole.
        const MANY: usize = 256;
        let (tick, eid) = (self.ticks, self.players[idx].eid);
        let mut keys: Vec<(i32, i32)> = self
            .chunk_map
            .holders
            .iter()
            .filter(|(k, h)| h.players.contains(&eid) && !self.players[idx].pending_chunks.contains(k) && world.has_chunk(k.0, k.1))
            .map(|(k, _)| *k)
            .collect();
        keys.sort_unstable();
        let keys_held = keys.clone();
        for (cx, cz) in keys {
            let mut spots: Vec<(i32, i32, i32, i32, i32)> = Vec::new();
            if let Some(chunk) = world.chunk(cx, cz) {
                for (s, sec) in chunk.sections.iter().enumerate() {
                    let Some(sec) = sec else { continue };
                    for (i, lo) in sec.blocks.iter().enumerate().take(4096) {
                        let hi = sec.add.as_deref().map_or(0, |a| i32::from(a[i >> 1] >> ((i & 1) * 4) & 15));
                        let id = i32::from(*lo) | hi << 8;
                        if id <= mc_core::block::MAX_VANILLA_BLOCK_ID {
                            continue;
                        }
                        let meta = sec.data.get(i >> 1).map_or(0, |m| i32::from(m >> ((i & 1) * 4) & 15));
                        if fallback::block_for(id, meta, old) != fallback::block_for(id, meta, new) {
                            spots.push((cx * 16 + (i & 15) as i32, s as i32 * 16 + (i >> 8) as i32, cz * 16 + (i >> 4 & 15) as i32, id, meta));
                        }
                    }
                }
            }
            if spots.len() > MANY {
                let pkt = crate::data::chunk_packet(world, cx, cz, true, 65535);
                self.send(idx, tick, &pkt);
                // (the client's full-chunk apply wiped the chunk's block entities: they follow as in the normal chunk send, audit 1115 #2)
                for (x, y, z) in data::block_entities_in(world, cx * 16, 0, cz * 16, cx * 16 + 16, 256, cz * 16 + 16) {
                    if let Some(pkt) = data::block_entity_packet(world, x, y, z) {
                        self.send(idx, tick, pkt.as_ref());
                    }
                }
            } else {
                for (x, y, z, block, metadata) in spots {
                    self.send(idx, tick, &mc_net::packets_gen::BlockUpdate { x, y, z, block, metadata });
                    // (the client makes a block entity of default data for the changed block)
                    if let Some(pkt) = data::block_entity_packet(world, x, y, z) {
                        self.send(idx, tick, pkt.as_ref());
                    }
                }
            }
        }
        self.ids_resend_bands(world, idx, &keys_held);
        self.ids_resend_entities(world, idx);
        self.send_menu_contents(world, idx);
    }

    /// The band sections (the Deep and the High, protocol v2) the client holds of the chunks it holds: sent again whole (the packets are rewritten for its new level).
    fn ids_resend_bands(&mut self, world: &mut World, idx: usize, keys: &[(i32, i32)]) {
        let bounds = world.bounds();
        if !self.players[idx].v2.is_active_for(bounds) {
            return;
        }
        for &key in keys {
            let list: Vec<i32> = (bounds.min_section()..0)
                .chain(16..bounds.max_section())
                .filter(|&sy| self.players[idx].v2.has_section(key, sy) && world.chunk(key.0, key.1).is_some_and(|c| c.section_at(sy << 4).is_some()))
                .collect();
            for part in list.chunks(mc_net::proto2::MAX_SECTIONS) {
                self.send_band_sections(world, idx, key, part);
            }
        }
    }

    /// The entities the client tracks (item frames, dropped items, mobs and players with their equipment) were sent with the stand-ins of the old level: each is removed and
    /// tracked again, so its spawn, metadata and equipment are built for the new one.
    fn ids_resend_entities(&mut self, world: &mut World, idx: usize) {
        let (tick, nid) = (self.ticks, self.players[idx].network_id);
        let mut gone: Vec<i32> = Vec::new();
        for k in self.entity_map.entities.key_list() {
            if k == nid {
                continue;
            }
            if let Some(Some(t)) = self.entity_map.entities.get_mut(&k) {
                if t.players.remove(&nid).is_some() {
                    gone.push(k);
                }
            }
        }
        for part in gone.chunks(127) {
            self.send(idx, tick, &mc_net::packets::RemoveEntities { ids: Some(part.to_vec()) });
        }
        for k in gone {
            self.tracker_update_player(world, k, nid);
        }
    }
}
