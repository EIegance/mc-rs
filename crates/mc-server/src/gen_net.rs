//! The server's side of `MCRS|Gen` (SEEDGEN-LOD S3, playtest 1115 L4; see `mc_net::gen_channel`): a Rust client that lists the channel in its `REGISTER` message
//! is sent how the overworld is generated (the seed, the world's bounds and the generator config of the active version), so it can make the distant terrain
//! of land nobody has seen from the seed itself, on its own CPU. The server builds nothing for it: no LOD thread, no store, no section.
//!
//! Switch: the property `lod-share-worldgen` (default true; the owner may turn it off). A world without a seed generator (a superflat one, the Nether, the
//! End) sends nothing, and a vanilla client or server never sees the channel. The message is made once per config (the compressed wire form is kept) and
//! sent again to every registered client when the config changes (a Studio publish, a pack swap).

use std::sync::Arc;

use mc_core::lod_seed::SeedInfo;
use mc_core::world::World;
use mc_net::gen_channel as gc;
use mc_net::packets::CustomPayload;
use mc_net::JString;

use crate::Net;

/// Fragments one player is sent a tick (a config of a few hundred kB takes a few ticks; the chunks and the game do not wait for it).
const FRAGMENTS_PER_TICK: usize = 4;

/// What the server knows about one player's `MCRS|Gen` state.
#[derive(Debug, Default)]
pub struct GenLink {
    /// The client listed `MCRS|Gen` in its REGISTER.
    pub registered: bool,
    /// The serial of the message the client has (or is being sent).
    sent: Option<u32>,
    /// The fragments of the message in progress and how many went out.
    queue: Option<(Arc<Vec<Vec<u8>>>, usize)>,
}

/// The wire form of the overworld's generator as last made, and what it was made from.
#[derive(Debug)]
pub struct GenCache {
    /// The config's address (a published config is a new `Arc`), the seed and the bounds: the key.
    key: (usize, i64, i32, i32),
    serial: u32,
    parts: Arc<Vec<Vec<u8>>>,
    /// Keeps the config alive, so its address is never reused by another one while it is the key.
    _config: Arc<mc_core::gen_config::GenConfig>,
}

/// The wire form of the overworld of `world`, or `None` for a world with no seed generator for the distant terrain.
fn wire_of(world: &World) -> Option<(usize, Vec<u8>)> {
    if world.dimension != 0 {
        return None;
    }
    let source = world.source.as_ref()?;
    if source.flat.is_some() || source.nether.is_some() || source.end.is_some() {
        return None;
    }
    // (LOD world id: the stamp saved in the world's folder, made the first time; a world with no folder sends none)
    let world_id = world.storage.as_ref().and_then(|s| mc_core::lod_seed::read_or_create_world_id(&s.dir));
    // (LOD-POP-FIX: the level's `generate-structures`, so a client's populated near land has no villages where the world has none)
    let info = SeedInfo::new(source.seed, source.config.clone(), world.bounds()).with_world_id(world_id).with_map_features(source.map_features);
    Some((Arc::as_ptr(&source.config) as usize, info.to_wire()))
}

impl Net {
    /// `REGISTER` from player `idx`: it listed `MCRS|Gen`. Nothing is sent yet; the next player tick sends what the world has.
    pub(crate) fn gen_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if data.is_some_and(gc::registers) {
            self.players[idx].gen.registered = true;
        }
    }

    /// The player's tick: starts the message when the client lacks the world's current one, then sends a few of its fragments.
    pub(crate) fn gen_tick(&mut self, world: &World, idx: usize) {
        if !self.lod_share_worldgen || !self.players[idx].gen.registered || world.dimension != 0 {
            return;
        }
        // (the usual tick: the client has the message and nothing is queued)
        let link = &self.players[idx].gen;
        if link.queue.is_none() && link.sent.is_some() && self.gen_cache.as_ref().is_some_and(|c| Some(c.serial) == link.sent) && self.gen_key_is_current(world) {
            return;
        }
        let Some(source) = world.source.as_ref() else { return };
        let key = (Arc::as_ptr(&source.config) as usize, source.seed, world.bounds().min_y, world.bounds().max_y);
        if self.gen_cache.as_ref().is_none_or(|c| c.key != key) {
            let Some((_, wire)) = wire_of(world) else { return };
            let serial = self.gen_cache.as_ref().map_or(1, |c| c.serial.wrapping_add(1));
            let parts = gc::encode(serial, &wire);
            if parts.is_empty() {
                crate::slog!("[lod] the world's generator config is too big to send to clients ({} bytes)", wire.len());
                self.lod_share_worldgen = false;
                return;
            }
            self.gen_cache = Some(GenCache { key, serial, parts: Arc::new(parts), _config: source.config.clone() });
        }
        let cache = self.gen_cache.as_ref().expect("made above");
        let (serial, parts) = (cache.serial, cache.parts.clone());
        let link = &mut self.players[idx].gen;
        if link.sent != Some(serial) {
            // (a new message starts, whatever the client was sent of an older one)
            link.sent = Some(serial);
            link.queue = Some((parts, 0));
        }
        let mut out: Vec<Vec<u8>> = Vec::new();
        if let Some((parts, next)) = link.queue.as_mut() {
            while *next < parts.len() && out.len() < FRAGMENTS_PER_TICK {
                out.push(parts[*next].clone());
                *next += 1;
            }
            if *next >= parts.len() {
                link.queue = None;
            }
        }
        let tick = self.ticks;
        for data in out {
            let size = data.len() as i32;
            self.send(idx, tick, &CustomPayload { channel: JString::from(gc::CHANNEL), size, data: Some(data) });
        }
    }

    /// Whether the cached message was made from the world's current config, seed and bounds (the check that makes a tick with nothing to send cost a few compares).
    fn gen_key_is_current(&self, world: &World) -> bool {
        let (Some(c), Some(source)) = (self.gen_cache.as_ref(), world.source.as_ref()) else { return false };
        c.key == (Arc::as_ptr(&source.config) as usize, source.seed, world.bounds().min_y, world.bounds().max_y)
    }
}
