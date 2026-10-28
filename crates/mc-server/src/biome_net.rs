//! The server's side of `MCRS|Biomes` (WG-E2, see `mc_net::biome_channel`): a Rust client that lists the channel in its `REGISTER` message is
//! sent the band biome definitions of a world whose generator config has any, and then the 3D biome cells of each column it is sent.
//!
//! A world without band biomes never gets past the first `if`: no definitions, no cells, not one extra byte, whoever the client is. The
//! cells ride after the chunk packet of their column (the core band's packets 51 / 56 are unchanged for every peer), so a client that did not
//! register reads the column biome everywhere, as a vanilla client does.

use mc_core::world::World;
use mc_net::biome_channel as bc;
use mc_net::packets::CustomPayload;
use mc_net::JString;

use crate::Net;

/// What the server knows about one player's `MCRS|Biomes` state.
#[derive(Debug, Default)]
pub struct BiomeLink {
    /// The client listed `MCRS|Biomes` in its REGISTER.
    pub registered: bool,
    /// The definitions payload the client has (`Some` only while it holds a non-empty list).
    pub defs_sent: Option<Vec<u8>>,
    /// Every column the player has gets its cells again (the definitions were just sent or changed).
    resweep: bool,
}

/// The definitions of the world's generator config as the channel carries them (empty without band biomes, in a dimension other than the
/// overworld, or without a generator).
pub fn world_defs(world: &World) -> Vec<bc::BandDef> {
    if world.dimension != 0 {
        return Vec::new();
    }
    let Some(source) = world.source.as_ref() else { return Vec::new() };
    source
        .config
        .band_biomes
        .iter()
        .filter(|b| (0..=254).contains(&b.id))
        .take(bc::MAX_DEFS)
        .map(|b| bc::BandDef {
            id: b.id as u8,
            name: b.name.clone(),
            title: b.title.clone(),
            temperature: b.temperature,
            rainfall: b.rainfall,
            snowy: b.snowy,
            rainy: b.rainy,
            grass: b.colors.grass & 0xFF_FFFF,
            foliage: b.colors.foliage & 0xFF_FFFF,
            water: b.colors.water & 0xFF_FFFF,
            sky: b.colors.sky & 0xFF_FFFF,
            fog: b.colors.fog_or_sky() & 0xFF_FFFF,
        })
        .collect()
}

impl Net {
    fn bio_send(&mut self, idx: usize, data: Vec<u8>) {
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(bc::CHANNEL), size, data: Some(data) });
    }

    /// `REGISTER` from player `idx`: it listed `MCRS|Biomes`. Nothing is sent yet; the next player tick sends what the world has.
    pub(crate) fn biomes_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if data.is_some_and(bc::registers) {
            self.players[idx].biomes.registered = true;
        }
    }

    /// The player's tick, before its chunks are sent: the definitions when the client lacks the world's current ones, then the cells of
    /// every column the player already has.
    pub(crate) fn biomes_tick(&mut self, world: &World, idx: usize) {
        if !self.players[idx].biomes.registered {
            return;
        }
        // (a cheap early out for the usual case: nothing was ever sent and the world has nothing to send)
        if self.players[idx].biomes.defs_sent.is_none() && (world.dimension != 0 || world.source.as_ref().is_none_or(|s| s.config.band_biomes.is_empty())) {
            return;
        }
        let defs = world_defs(world);
        let want = (!defs.is_empty()).then(|| bc::encode_defs(&defs));
        if want != self.players[idx].biomes.defs_sent {
            // (a client that had definitions and now meets a world without gets the empty list: it forgets them)
            self.bio_send(idx, want.clone().unwrap_or_else(|| bc::encode_defs(&[])));
            let link = &mut self.players[idx].biomes;
            link.defs_sent = want;
            link.resweep = true;
        }
        if !self.players[idx].biomes.resweep {
            return;
        }
        self.players[idx].biomes.resweep = false;
        if self.players[idx].biomes.defs_sent.is_none() {
            return;
        }
        let eid = self.players[idx].eid;
        let cols: Vec<(i32, i32)> = self
            .chunk_map
            .holders
            .iter()
            .filter(|(k, h)| h.players.contains(&eid) && !self.players[idx].pending_chunks.contains(k))
            .map(|(k, _)| *k)
            .collect();
        self.biomes_send_cells(world, idx, &cols);
    }

    /// The cells of the columns just sent to player `idx` (called right after their chunk packet). A column without cells sends nothing.
    pub(crate) fn biomes_send_cells(&mut self, world: &World, idx: usize, cols: &[(i32, i32)]) {
        if self.players[idx].biomes.defs_sent.is_none() {
            return;
        }
        for &(cx, cz) in cols {
            let Some(cells) = world.chunk(cx, cz).and_then(|c| c.biome3d.as_ref()) else { continue };
            let sections: Vec<(i32, &[u8; 64])> = cells.sections().filter(|(sy, _)| (-128..128).contains(sy)).collect();
            if sections.is_empty() {
                continue;
            }
            self.bio_send(idx, bc::encode_cells(cx, cz, &sections));
        }
    }
}
