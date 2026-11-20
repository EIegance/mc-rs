//! FALLBACKS F3 (`docs/extensions/fallbacks/SPEC.md` section 4; was SPAWN-SONAR's `sonar_sub`): what a client that does not know a block, item, window or entity is sent instead.
//!
//! A client without an id panics on it (the collision box, the rain, the break particles, the renderer). It is never kicked for it (user 2026-11-11): the server rewrites
//! what it sends, for every player whose [level](mc_core::fallback::client_level) is below [`mc_core::fallback::sub_ceiling`]: a Rust client announces `MCRS|Ids` (its `COMPAT`),
//! an older one is inferred from its `REGISTER` (`MCRS|Ext` 30, `MCRS|Sonar` 31), a client that sends nothing is vanilla (0). Every decision is the table's
//! (`mc_core::fallback::block_for` / `item_for` / `window_allowed` / `mob_type_for` / `be_id_dropped`), none is made here. A client at or above the ceiling is sent every byte as it
//! is: the caller tests that with one comparison before anything here runs.
//!
//! The rewrite is in the encoded packet, at `Net::send_encoded` (one place for every sender, the trackers' shared encodings too). The packets that can carry something:
//! block change (53, 52, 242, 243), chunk data (51, 56, 240), block event (54), break effect (61), window and slot contents (103, 104), the trade list (250 `MC|TrList`), equipment (5),
//! entity metadata (40, item stacks), the held item of a player (20), falling blocks (23, the block in the spawn data), mob spawns (24, a stand-in type or not sent), tile updates
//! (132, kinds a vanilla client has no packet for are not sent) and the window opening (100, refused for a window the client lacks). An entity that is not sent (`Marker`) is
//! remembered per player and none of its later packets is sent either ([`leading_eid`], [`forget`]).
//!
//! Not rewritten: tags inside items (an unknown enchantment is skipped by every client), the LOD messages (classes, not ids), particles (the server sends no block / item
//! particle by name today).

use mc_core::compression::{inflate_once, zlib_compress};
use mc_core::fallback::{self, EntityFallback, ItemFor};
use mc_net::packets::{AddEntity, BlockEntityUpdate, CustomPayload, EntityData, InventoryMenuContent, OpenInventoryMenu, RAW_CHUNK_MARKER};
use mc_net::packets_gen::{BlockEvent, EntityEquipment, InventoryMenuSlotContent, WorldEvent};
use mc_net::proto2::{BandSections, BlockChangeV2, BlocksChangeV2, EffectV2};
use mc_net::{In, NetItem, Out, Packet};
use std::collections::HashSet;

/// What to do with a packet for a client of a level below the ceiling.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Sub {
    /// Send it as it is.
    Same,
    /// Send this body instead.
    New(Vec<u8>),
    /// Do not send it.
    Drop,
    /// Do not send it, and none of the later packets of this entity either.
    Hide(i32),
}

/// Whether a packet of this id may carry something to rewrite (the cheap test before any decoding).
#[inline]
pub(crate) fn may_carry(id: u8) -> bool {
    matches!(id, 5 | 20 | 23 | 24 | 40 | 51 | 52 | 53 | 54 | 56 | 61 | 100 | 103 | 104 | 132 | 240 | 242 | 243 | 247 | 250)
}

/// The entity a packet of this id talks about (its first field), for the packets that go on after a spawn (velocity, move, look, teleport, head, status, attach, metadata,
/// effects, equipment).
#[inline]
pub(crate) fn leading_eid(id: u8, body: &[u8]) -> Option<i32> {
    if matches!(id, 5 | 28 | 30..=35 | 38 | 39 | 40 | 41 | 42) {
        return Some(i32::from_be_bytes(body.get(..4)?.try_into().ok()?));
    }
    None
}

/// 29 (destroy): the entities in it are not remembered as hidden any more (the client never had them).
pub(crate) fn forget(hidden: &mut HashSet<i32>, body: &[u8]) {
    let n = usize::from(body.first().copied().unwrap_or(0));
    for k in 0..n {
        if let Some(e) = body.get(1 + k * 4..5 + k * 4).and_then(|b| b.try_into().ok()) {
            hidden.remove(&i32::from_be_bytes(e));
        }
    }
}

/// Whether a chunk holds a block id above vanilla (what the rewrite could act on, whatever the level): the check the far ring's worker makes, so that its packets that hold
/// nothing of it are not inflated and scanned again on the tick thread.
pub(crate) fn chunk_has_foreign_any(c: &mc_core::chunk::Chunk) -> bool {
    c.sections.iter().flatten().any(|s| s.add.as_deref().is_some_and(|a| a.iter().any(|b| *b != 0)) || s.blocks.iter().any(|b| i32::from(*b) > mc_core::block::MAX_VANILLA_BLOCK_ID))
}

/// Whether the rewrite would change a block of the chunk for a client of `level`: the check that lets a chunk go through the deferred (worker) compression for a client below the
/// ceiling too, without inflating its packet to look (a level 30 / 31 client that knows the stained glass and the observers is sent such a chunk as it is). The ids are looked
/// up once each (the metadata does not decide whether a row applies).
/// (Its only callers are the deferred-compression checks in `deferred.rs`, built with the `perf-layer` feature.)
#[cfg_attr(not(feature = "perf-layer"), allow(dead_code))]
pub(crate) fn chunk_has_foreign(c: &mc_core::chunk::Chunk, level: u32) -> bool {
    let mut memo = vec![0u8; 4096];
    for s in c.sections.iter().flatten() {
        for (i, lo) in s.blocks.iter().enumerate().take(4096) {
            let hi = s.add.as_deref().map_or(0, |a| i32::from(a[i >> 1] >> ((i & 1) * 4) & 15));
            let id = i32::from(*lo) | hi << 8;
            if id <= mc_core::block::MAX_VANILLA_BLOCK_ID {
                continue;
            }
            let m = &mut memo[id as usize];
            if *m == 0 {
                *m = if fallback::block_for(id, 0, level).0 != id { 2 } else { 1 };
            }
            if *m == 2 {
                return true;
            }
        }
    }
    false
}

/// What a client of `level` is sent for packet `id` with this body.
pub(crate) fn substitute(level: u32, id: u8, body: &[u8]) -> Sub {
    substitute_with(level, id, body, &|t| fallback::mob_type_for(t, level))
}

/// [`substitute`] with the mob rows given (the seam the tests use: the table has no mob row yet).
pub(crate) fn substitute_with(level: u32, id: u8, body: &[u8], mobs: &dyn Fn(i32) -> EntityFallback) -> Sub {
    let patched = match id {
        53 => block_update(level, body),
        52 => blocks_update(level, body),
        51 => chunk(level, body),
        56 => chunks(level, body),
        103 => typed::<InventoryMenuSlotContent>(body, |p| item(&mut p.item, level)),
        104 => typed::<InventoryMenuContent>(body, |p| p.items.iter_mut().flatten().fold(false, |a, i| item(i, level) | a)),
        5 => typed::<EntityEquipment>(body, |p| item(&mut p.item, level)),
        40 => typed::<EntityData>(body, |p| entries(&mut p.dataEntries, level)),
        20 => add_player(level, body),
        61 => typed::<WorldEvent>(body, |p| break_effect(p.event, &mut p.data, level)),
        247 => typed::<EffectV2>(body, |p| break_effect(p.event, &mut p.data, level)),
        54 => typed::<BlockEvent>(body, |p| match blk(p.block & 4095, 0, level) {
            Some((b, _)) => {
                p.block = b;
                true
            }
            None => false,
        }),
        242 => typed::<BlockChangeV2>(body, |p| match blk(p.block, p.metadata, level) {
            Some((b, m)) => {
                (p.block, p.metadata) = (b, m);
                true
            }
            None => false,
        }),
        243 => typed::<BlocksChangeV2>(body, |p| {
            let mut hit = false;
            for c in &mut p.changes {
                if let Some((b, m)) = blk(i32::from(c.block), i32::from(c.metadata), level) {
                    (c.block, c.metadata) = (b as u16, m as u8);
                    hit = true;
                }
            }
            hit
        }),
        240 => band_sections(level, body),
        23 => typed::<AddEntity>(body, |p| {
            // a falling block: the block in the low 16 bits of the data, its metadata above
            if p.type_ != 70 {
                return false;
            }
            let Some((b, m)) = blk(p.data & 0xFFFF, p.data >> 16 & 15, level) else { return false };
            p.data = b | m << 16;
            true
        }),
        24 => return mob(body, mobs),
        100 => {
            let mut p = OpenInventoryMenu::default();
            if p.read(&mut In::new(body)).is_ok() && !fallback::window_allowed(p.type_ as u8, level) {
                return Sub::Drop;
            }
            None
        }
        132 => {
            let mut p = BlockEntityUpdate::default();
            let dropped = p.read(&mut In::new(body)).is_ok() && p.nbt.as_ref().and_then(|n| n.compound.get_string("id")).is_some_and(|s| fallback::be_id_dropped(&s.to_string()));
            if dropped {
                return Sub::Drop;
            }
            None
        }
        250 => trade_list(level, body),
        _ => None,
    };
    patched.map_or(Sub::Same, Sub::New)
}

/// The block `(id, meta)` a client of `level` is sent instead, `None` when it is sent as it is.
#[inline]
fn blk(id: i32, meta: i32, level: u32) -> Option<(i32, i32)> {
    if !(mc_core::block::MAX_VANILLA_BLOCK_ID + 1..4096).contains(&id) {
        return None;
    }
    let (b, m) = fallback::block_for(id, meta, level);
    (b != id || m != meta).then_some((b, m))
}

/// The break effect (world event 2001, packets 61 and 247): its data holds the block id and metadata of the broken block.
fn break_effect(event: i32, data: &mut i32, level: u32) -> bool {
    if event != 2001 {
        return false;
    }
    let Some((b, m)) = blk(*data & 4095, *data >> 12 & 255, level) else { return false };
    *data = b | m << 12;
    true
}

/// Whether an item id may have a row (the vanilla ranges 0..=173 and 256..2300 never do: the cheap test).
#[inline]
pub(crate) fn item_may_change(id: i32) -> bool {
    id > mc_core::block::MAX_VANILLA_BLOCK_ID && !(256..2300).contains(&id)
}

/// Decodes a body as `P`, lets `f` change it (true: changed) and encodes it again.
fn typed<P: Packet + Default>(body: &[u8], f: impl FnOnce(&mut P) -> bool) -> Option<Vec<u8>> {
    let mut p = P::default();
    let mut r = In::new(body);
    p.read(&mut r).ok()?;
    if !f(&mut p) {
        return None;
    }
    let mut o = Out::new();
    p.write(&mut o).ok()?;
    Some(o.buf)
}

/// An item stack becomes its stand-in (the count kept; the damage and the tag as the row says) or an empty slot; true when it changed.
fn item(i: &mut Option<NetItem>, level: u32) -> bool {
    let Some(it) = i.as_mut() else { return false };
    if !item_may_change(it.id) {
        return false;
    }
    match fallback::item_for(it.id, it.metadata, level) {
        ItemFor::Same => false,
        ItemFor::As { id, damage, keep_tag } => {
            it.id = id;
            it.metadata = damage;
            if !keep_tag {
                it.nbt = None;
            }
            true
        }
        ItemFor::Hidden => {
            *i = None;
            true
        }
    }
}

fn entries(list: &mut Option<Vec<Option<mc_net::packets::SyncedEntry>>>, level: u32) -> bool {
    let mut hit = false;
    for e in list.iter_mut().flatten().flatten() {
        if let Some(mc_net::packets::SyncedValue::Item(i)) = e.value.as_mut() {
            hit |= item(i, level);
        }
    }
    hit
}

/// 24: a mob type the client lacks is spawned as its stand-in type, or not at all (and then nothing else about it either). Only the type byte changes: the body is
/// `id i32, type u8, ...` (the packet's own `write` needs the entity's live data, so the bytes are patched).
fn mob(body: &[u8], mobs: &dyn Fn(i32) -> EntityFallback) -> Sub {
    let (Some(id), Some(t)) = (body.get(..4).and_then(|b| b.try_into().ok()), body.get(4)) else { return Sub::Same };
    let id = i32::from_be_bytes(id);
    match mobs(i32::from(*t)) {
        EntityFallback::Vanilla => Sub::Same,
        EntityFallback::Marker => Sub::Hide(id),
        EntityFallback::As { mob_type, .. } => {
            let mut o = body.to_vec();
            o[4] = mob_type as u8;
            Sub::New(o)
        }
    }
}

/// 250 `MC|TrList`: the id of the window, the offers (buy, result, the optional second buy, disabled), every stack rewritten.
fn trade_list(level: u32, body: &[u8]) -> Option<Vec<u8>> {
    // (the channel name first: the cheap test, every plugin message passes here)
    const NAME: &str = "MC|TrList";
    if body.get(..2)? != (NAME.len() as u16).to_be_bytes() || body.len() < 2 + 2 * NAME.len() {
        return None;
    }
    typed::<CustomPayload>(body, |p| {
        if p.channel.to_string() != NAME {
            return false;
        }
        let Some(data) = p.data.as_deref() else { return false };
        let mut r = In::new(data);
        let mut o = Out::new();
        let mut hit = false;
        let ok: Result<(), mc_net::NetError> = (|| {
            o.int(r.int()?);
            let n = r.byte()?;
            o.byte(n);
            for _ in 0..(n as u8) {
                for _ in 0..2 {
                    let mut it = r.item()?;
                    hit |= item(&mut it, level);
                    o.item(&it)?;
                }
                let second = r.boolean()?;
                o.boolean(second);
                if second {
                    let mut it = r.item()?;
                    hit |= item(&mut it, level);
                    o.item(&it)?;
                }
                o.boolean(r.boolean()?);
            }
            Ok(())
        })();
        if ok.is_err() || !hit {
            return false;
        }
        p.size = o.buf.len() as i32;
        p.data = Some(o.buf);
        true
    })
}

/// 20: the item in hand is a short after the name.
fn add_player(level: u32, body: &[u8]) -> Option<Vec<u8>> {
    let chars = usize::from(u16::from_be_bytes([*body.get(4)?, *body.get(5)?]));
    let at = 6 + 2 * chars + 12 + 2;
    let v = i32::from(i16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]));
    if !item_may_change(v) {
        return None;
    }
    let to = match fallback::item_for(v, 0, level) {
        ItemFor::Same => return None,
        ItemFor::As { id, .. } => id,
        ItemFor::Hidden => 0,
    };
    let mut b = body.to_vec();
    b[at..at + 2].copy_from_slice(&(to as i16).to_be_bytes());
    Some(b)
}

/// 53: x i32, y u8, z i32, block u16, metadata u8.
fn block_update(level: u32, body: &[u8]) -> Option<Vec<u8>> {
    let at = 9;
    let b = i32::from(u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]));
    let (to, meta) = blk(b, i32::from(*body.get(at + 2)?), level)?;
    let mut o = body.to_vec();
    o[at..at + 2].copy_from_slice(&(to as u16).to_be_bytes());
    o[at + 2] = meta as u8;
    Some(o)
}

/// 52: chunk x z i32, count i16, data size i32, then `count` entries of (position i16, block << 4 | metadata i16).
fn blocks_update(level: u32, body: &[u8]) -> Option<Vec<u8>> {
    let head = 14;
    let count = usize::from(u16::from_be_bytes([*body.get(8)?, *body.get(9)?]));
    let mut o = body.to_vec();
    let mut hit = false;
    for k in 0..count {
        let at = head + k * 4 + 2;
        let v = u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]);
        if let Some((b, m)) = blk(i32::from(v >> 4), i32::from(v & 15), level) {
            o[at..at + 2].copy_from_slice(&(((b as u16) << 4) | m as u16).to_be_bytes());
            hit = true;
        }
    }
    hit.then_some(o)
}

fn nibble(a: &[u8], i: usize) -> i32 {
    i32::from(a[i >> 1] >> ((i & 1) * 4) & 15)
}

fn set_nibble(a: &mut [u8], i: usize, v: i32) {
    let s = (i & 1) * 4;
    a[i >> 1] = a[i >> 1] & !(15 << s) | ((v & 15) as u8) << s;
}

/// The blocks of one section: ids (low bytes), the optional upper nibbles and the metadata nibbles; a block with a stand-in becomes it. True when any changed.
fn patch_section(ids: &mut [u8], mut add: Option<&mut [u8]>, meta: &mut [u8], level: u32) -> bool {
    // (the common case, no block above vanilla and no upper nibble: one vectorised pass, nothing else)
    if add.as_deref().is_none_or(|a| a.iter().all(|b| *b == 0)) && ids.iter().all(|b| i32::from(*b) <= mc_core::block::MAX_VANILLA_BLOCK_ID) {
        return false;
    }
    let mut hit = false;
    for i in 0..ids.len().min(4096) {
        let hi = add.as_deref().map_or(0, |a| nibble(a, i));
        let id = i32::from(ids[i]) | hi << 8;
        if id <= mc_core::block::MAX_VANILLA_BLOCK_ID {
            continue;
        }
        if let Some((to, m)) = blk(id, nibble(meta, i), level) {
            ids[i] = to as u8;
            if let Some(a) = add.as_deref_mut() {
                set_nibble(a, i, to >> 8);
            }
            set_nibble(meta, i, m);
            hit = true;
        }
    }
    hit
}

/// One chunk's data (as `write_chunk_data` lays it out: every section's ids, then every section's metadata, block light, sky light when the dimension has it, then the upper
/// nibbles of the sections that have them, then the biomes of a full chunk). True when any block changed.
fn patch_chunk(data: &mut [u8], sections: u16, upper: u16, sky: bool, level: u32) -> bool {
    let n = sections.count_ones() as usize;
    let meta_base = n * 4096;
    let add_base = n * (4096 + 2048 + 2048 + if sky { 2048 } else { 0 });
    let (mut k, mut a, mut hit) = (0usize, 0usize, false);
    for s in 0..16 {
        if sections >> s & 1 == 0 {
            continue;
        }
        let sec = k;
        k += 1;
        let has_add = upper >> s & 1 != 0;
        let add_at = add_base + a * 2048;
        if has_add {
            a += 1;
        }
        if data.len() < meta_base + (sec + 1) * 2048 || data.len() < (sec + 1) * 4096 {
            return hit;
        }
        // the three arrays are disjoint ranges of one buffer: split it
        let (ids_all, rest) = data.split_at_mut(meta_base);
        let ids = &mut ids_all[sec * 4096..(sec + 1) * 4096];
        let (meta_all, tail) = rest.split_at_mut(n * 2048);
        let meta = &mut meta_all[sec * 2048..(sec + 1) * 2048];
        let add = if has_add { tail.get_mut(add_at - meta_base - n * 2048..add_at - meta_base - n * 2048 + 2048) } else { None };
        hit |= patch_section(ids, add, meta, level);
    }
    hit
}

/// The compressed data of a chunk packet as bytes: `inflate` of zlib, or the memory connection's raw form (a marker byte, then the bytes); `cap` is the buffer size.
fn unpack(c: &[u8], cap: usize) -> Option<(Vec<u8>, bool)> {
    if c.first() == Some(&RAW_CHUNK_MARKER) {
        return Some((c[1..].to_vec(), true));
    }
    let mut buf = vec![0u8; cap];
    let n = inflate_once(c, &mut buf).ok()?;
    buf.truncate(n);
    Some((buf, false))
}

fn pack(bytes: &[u8], raw: bool) -> Vec<u8> {
    if raw {
        let mut v = Vec::with_capacity(bytes.len() + 1);
        v.push(RAW_CHUNK_MARKER);
        v.extend_from_slice(bytes);
        v
    } else {
        // (`Deflater.deflate` into a buffer of the input's size, as the chunk packets are made)
        let mut c = zlib_compress(bytes);
        c.truncate(bytes.len());
        c
    }
}

/// 51: x z i32, full bool, sections u16, upper u16, size i32, data.
fn chunk(level: u32, body: &[u8]) -> Option<Vec<u8>> {
    let sections = u16::from_be_bytes([*body.get(9)?, *body.get(10)?]);
    let upper = u16::from_be_bytes([*body.get(11)?, *body.get(12)?]);
    let size = usize::try_from(i32::from_be_bytes(body.get(13..17)?.try_into().ok()?)).ok()?;
    if sections == 0 {
        return None;
    }
    let comp = body.get(17..17 + size)?;
    let (n7, n8) = (sections.count_ones() as usize, upper.count_ones() as usize);
    let cap = n7 * 10240 + n8 * 2048 + 256;
    let (mut data, raw) = unpack(comp, cap)?;
    // (the dimension's sky light is told by the length)
    let sky = data.len() >= n7 * 10240 + n8 * 2048;
    if !patch_chunk(&mut data, sections, upper, sky, level) {
        return None;
    }
    let packed = pack(&data, raw);
    let mut o = body[..13].to_vec();
    o.extend_from_slice(&(packed.len() as i32).to_be_bytes());
    o.extend_from_slice(&packed);
    Some(o)
}

/// 56: count i16, size i32, light bool, the data, then per chunk x z i32, sections u16, upper u16.
fn chunks(level: u32, body: &[u8]) -> Option<Vec<u8>> {
    let n = usize::try_from(i16::from_be_bytes([*body.first()?, *body.get(1)?])).ok()?;
    let size = usize::try_from(i32::from_be_bytes(body.get(2..6)?.try_into().ok()?)).ok()?;
    let light = *body.get(6)? != 0;
    let comp = body.get(7..7 + size)?;
    let meta = body.get(7 + size..7 + size + n * 12)?;
    let (mut data, raw) = unpack(comp, 196_864usize.checked_mul(n)?)?;
    let mut off = 0usize;
    let mut hit = false;
    for k in 0..n {
        let m = &meta[k * 12..k * 12 + 12];
        let (secs, up) = (u16::from_be_bytes([m[8], m[9]]), u16::from_be_bytes([m[10], m[11]]));
        let (c7, c8) = (secs.count_ones() as usize, up.count_ones() as usize);
        let len = 8192 * c7 + 256 + 2048 * c8 + if light { 2048 * c7 } else { 0 };
        let part = data.get_mut(off..off + len)?;
        hit |= patch_chunk(part, secs, up, light, level);
        off += len;
    }
    if !hit {
        return None;
    }
    let packed = pack(&data, raw);
    let mut o = body[..2].to_vec();
    o.extend_from_slice(&(packed.len() as i32).to_be_bytes());
    o.push(u8::from(light));
    o.extend_from_slice(&packed);
    o.extend_from_slice(meta);
    Some(o)
}

/// 240 (the bands below and above the core): whole sections, read and built again.
fn band_sections(level: u32, body: &[u8]) -> Option<Vec<u8>> {
    let mut p = BandSections::default();
    p.read(&mut In::new(body)).ok()?;
    let mut secs = p.sections().ok()?;
    let mut hit = false;
    for (_, s) in &mut secs {
        if s.data.len() < 2048 {
            continue;
        }
        let (blocks, add, data) = (&mut s.blocks, s.add.as_deref_mut().filter(|a| a.len() >= 2048), &mut s.data);
        hit |= patch_section(blocks, add, data, level);
    }
    if !hit {
        return None;
    }
    let refs: Vec<(i32, &_)> = secs.iter().map(|(y, s)| (*y, s)).collect();
    let rebuilt = BandSections::build(p.chunk_x, p.chunk_z, &refs, p.has_sky);
    let mut o = Out::new();
    rebuilt.write(&mut o).ok()?;
    Some(o.buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_net::packets::{BlocksUpdate, SyncedEntry, SyncedValue};
    use mc_net::packets_gen::BlockUpdate;

    /// The legacy Rust client (`MCRS|Ext`, no Sonar): every row of the Sonar's time applies.
    const L: u32 = fallback::LEGACY_LEVEL;
    const SONAR: i32 = 240;

    /// The rewritten body of the packet, `None` when it is sent as it is.
    fn sub(level: u32, id: u8, body: &[u8]) -> Option<Vec<u8>> {
        match substitute(level, id, body) {
            Sub::New(b) => Some(b),
            Sub::Same => None,
            other => panic!("{other:?}"),
        }
    }

    fn body<P: Packet>(p: &P) -> Vec<u8> {
        let mut o = Out::new();
        p.write(&mut o).expect("encodes");
        o.buf
    }

    fn read<P: Packet + Default>(b: &[u8]) -> P {
        let mut p = P::default();
        p.read(&mut In::new(b)).expect("decodes");
        p
    }

    fn sonar_item(n: i32) -> Option<NetItem> {
        Some(NetItem { id: SONAR, size: n, metadata: 0, nbt: None })
    }

    #[test]
    fn a_block_change_to_a_sonar_becomes_a_note_block_and_any_other_is_left_alone() {
        let b = body(&BlockUpdate { x: 1, y: 64, z: -2, block: SONAR, metadata: 3 });
        let p: BlockUpdate = read(&sub(L, 53, &b).expect("rewritten"));
        assert_eq!((p.x, p.y, p.z, p.block, p.metadata), (1, 64, -2, 25, 0));
        assert!(sub(L, 53, &body(&BlockUpdate { x: 1, y: 64, z: -2, block: 1, metadata: 0 })).is_none());
        assert!(sub(L, 53, &b[..5]).is_none(), "a short body is left as it is");
    }

    #[test]
    fn a_multi_block_change_rewrites_only_its_sonars() {
        let mut up = Vec::new();
        for (pos, id, meta) in [(0x0102i16, 1i32, 5i32), (0x0203, SONAR, 2), (0x0304, 3, 0)] {
            up.extend_from_slice(&pos.to_be_bytes());
            up.extend_from_slice(&(((id << 4) | meta) as i16).to_be_bytes());
        }
        let b = body(&BlocksUpdate { chunkX: 4, chunkZ: -3, updates: Some(up), blockChangeCount: 3 });
        let p: BlocksUpdate = read(&sub(L, 52, &b).expect("rewritten"));
        let u = p.updates.expect("data");
        let ids: Vec<i32> = (0..3).map(|k| i32::from(u16::from_be_bytes([u[k * 4 + 2], u[k * 4 + 3]]) >> 4)).collect();
        assert_eq!(ids, vec![1, 25, 3]);
        assert_eq!((p.chunkX, p.chunkZ, p.blockChangeCount), (4, -3, 3));
        let none = body(&BlocksUpdate { chunkX: 0, chunkZ: 0, updates: Some(vec![0, 1, 0, 16]), blockChangeCount: 1 });
        assert!(sub(L, 52, &none).is_none());
    }

    /// A packet 51 body: sections 0 and 2 (and the upper-bits flag `upper`), the id bytes `ids` (8192), the rest zero.
    fn chunk_body(ids: &[u8], upper: u16, raw: bool) -> Vec<u8> {
        let mut data = vec![0u8; 2 * (4096 + 3 * 2048) + 256];
        data[..ids.len()].copy_from_slice(ids);
        let packed = if raw { pack(&data, true) } else { pack(&data, false) };
        let mut o = Vec::new();
        o.extend_from_slice(&5i32.to_be_bytes());
        o.extend_from_slice(&(-7i32).to_be_bytes());
        o.push(1);
        o.extend_from_slice(&0b101u16.to_be_bytes());
        o.extend_from_slice(&upper.to_be_bytes());
        o.extend_from_slice(&(packed.len() as i32).to_be_bytes());
        o.extend_from_slice(&packed);
        o
    }

    fn chunk_ids(b: &[u8]) -> Vec<u8> {
        let size = i32::from_be_bytes(b[13..17].try_into().unwrap()) as usize;
        let (data, _) = unpack(&b[17..17 + size], 2 * 12288 + 256).expect("inflates");
        data[..8192].to_vec()
    }

    #[test]
    fn a_chunk_packet_has_its_sonars_rewritten_in_zlib_and_in_the_memory_form() {
        let mut ids = vec![0u8; 8192];
        ids[7] = SONAR as u8;
        ids[4096 + 99] = SONAR as u8;
        ids[8] = 1;
        for raw in [false, true] {
            let b = chunk_body(&ids, 0, raw);
            let out = sub(L, 51, &b).expect("rewritten");
            assert_eq!(&out[..13], &b[..13], "the header is the same");
            let got = chunk_ids(&out);
            assert_eq!((got[7], got[4096 + 99], got[8]), (25, 25, 1), "raw={raw}");
            assert_eq!(out[17] == RAW_CHUNK_MARKER, raw, "the form is kept");
            assert!(got.iter().enumerate().all(|(i, &v)| v == ids[i] || (v == 25 && ids[i] == SONAR as u8)));
        }
        // no Sonar: untouched; a section with upper bits (ids above 255) is not touched at all
        assert!(sub(L, 51, &chunk_body(&vec![1u8; 8192], 0, false)).is_none());
        // an unload packet (no sections) and a cut one
        assert!(sub(L, 51, &[0, 0, 0, 1, 0, 0, 0, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_none());
        assert!(sub(L, 51, &chunk_body(&ids, 0, false)[..20]).is_none());
    }

    #[test]
    fn a_bulk_chunk_packet_rewrites_each_chunk_by_its_own_layout() {
        // chunk 0: one section, light; chunk 1: one section with sonar at its id 3
        let len = 8192 + 2048 + 256;
        let mut data = vec![0u8; 2 * len];
        data[len + 3] = SONAR as u8;
        data[5] = 1;
        let packed = pack(&data, false);
        let mut b = Vec::new();
        b.extend_from_slice(&2i16.to_be_bytes());
        b.extend_from_slice(&(packed.len() as i32).to_be_bytes());
        b.push(1);
        b.extend_from_slice(&packed);
        for (x, z) in [(0i32, 0i32), (1, 0)] {
            b.extend_from_slice(&x.to_be_bytes());
            b.extend_from_slice(&z.to_be_bytes());
            b.extend_from_slice(&1u16.to_be_bytes());
            b.extend_from_slice(&0u16.to_be_bytes());
        }
        let out = sub(L, 56, &b).expect("rewritten");
        let size = i32::from_be_bytes(out[2..6].try_into().unwrap()) as usize;
        let (got, _) = unpack(&out[7..7 + size], 196_864 * 2).expect("inflates");
        assert_eq!((got[len + 3], got[5]), (25, 1));
        assert_eq!(&out[7 + size..], &b[b.len() - 24..], "the chunk list is kept");
        assert_eq!(out[6], 1, "the light flag is kept");
        // a bulk packet without a Sonar is left alone
        data[len + 3] = 1;
        let mut none = b[..7].to_vec();
        let packed = pack(&data, false);
        none[2..6].copy_from_slice(&(packed.len() as i32).to_be_bytes());
        none.extend_from_slice(&packed);
        none.extend_from_slice(&b[b.len() - 24..]);
        assert!(sub(L, 56, &none).is_none());
    }

    #[test]
    fn item_stacks_in_slots_windows_equipment_and_entity_data_become_note_blocks() {
        let s: InventoryMenuSlotContent = read(&sub(L, 103, &body(&InventoryMenuSlotContent { menuId: 0, slot: 9, item: sonar_item(7) })).expect("rewritten"));
        assert_eq!((s.slot, s.item.map(|i| (i.id, i.size))), (9, Some((25, 7))));
        assert!(sub(L, 103, &body(&InventoryMenuSlotContent { menuId: 0, slot: 9, item: None })).is_none());
        assert!(sub(L, 103, &body(&InventoryMenuSlotContent { menuId: 0, slot: 9, item: Some(NetItem { id: 1, size: 1, metadata: 0, nbt: None }) })).is_none());

        let w = InventoryMenuContent { menuId: 2, items: Some(vec![None, sonar_item(3), Some(NetItem { id: 5, size: 2, metadata: 1, nbt: None })]) };
        let w: InventoryMenuContent = read(&sub(L, 104, &body(&w)).expect("rewritten"));
        let ids: Vec<Option<i32>> = w.items.expect("items").iter().map(|i| i.as_ref().map(|i| i.id)).collect();
        assert_eq!(ids, vec![None, Some(25), Some(5)]);

        let e: EntityEquipment = read(&sub(L, 5, &body(&EntityEquipment { id: 8, slot: 0, item: sonar_item(1) })).expect("rewritten"));
        assert_eq!(e.item.map(|i| i.id), Some(25));

        let entry = |item| SyncedEntry { type_: 5, id: 10, value: Some(SyncedValue::Item(item)), dirty: true };
        let d = EntityData { id: 4, dataEntries: Some(vec![Some(entry(sonar_item(2)))]) };
        let d: EntityData = read(&sub(L, 40, &body(&d)).expect("rewritten"));
        match d.dataEntries.expect("entries")[0].as_ref().and_then(|e| e.value.clone()) {
            Some(SyncedValue::Item(Some(i))) => assert_eq!((i.id, i.size), (25, 2)),
            other => panic!("{other:?}"),
        }
        assert!(sub(L, 40, &body(&EntityData { id: 4, dataEntries: Some(vec![Some(entry(None))]) })).is_none());
    }

    /// Finding 1 (compat audit 1120): EffectV2 (247), the band form of the break effect, is rewritten like 61; a current client keeps the real id.
    #[test]
    fn the_effect_v2_break_of_a_sonar_shows_a_note_block_for_an_old_client_only() {
        let e = EffectV2 { event: 2001, data: SONAR | 3 << 12, x: 1, y: 200, z: 3, global: false };
        let p: EffectV2 = read(&sub(L, 247, &body(&e)).expect("rewritten"));
        assert_eq!((p.y, p.data), (200, 25), "the Sonar's row zeroes the metadata, the band y stays");
        assert!(sub(fallback::sub_ceiling(), 247, &body(&e)).is_none(), "a current client gets the real id");
    }

    #[test]
    fn a_player_holding_a_sonar_is_a_player_holding_a_note_block() {
        let mut b = Vec::new();
        b.extend_from_slice(&9i32.to_be_bytes());
        b.extend_from_slice(&2u16.to_be_bytes());
        for c in "ab".encode_utf16() {
            b.extend_from_slice(&c.to_be_bytes());
        }
        for v in [10i32, 20, 30] {
            b.extend_from_slice(&v.to_be_bytes());
        }
        b.extend_from_slice(&[3, 4]);
        b.extend_from_slice(&(SONAR as i16).to_be_bytes());
        b.push(127);
        let out = sub(L, 20, &b).expect("rewritten");
        assert_eq!(i16::from_be_bytes([out[24], out[25]]), 25);
        assert_eq!(out.len(), b.len());
        b[24..26].copy_from_slice(&276i16.to_be_bytes());
        assert!(sub(L, 20, &b).is_none());
    }

    #[test]
    fn the_break_effect_of_a_sonar_shows_a_note_block() {
        let e = WorldEvent { event: 2001, data: SONAR | 3 << 12, x: 1, y: 2, z: 3, global: false };
        let p: WorldEvent = read(&sub(L, 61, &body(&e)).expect("rewritten"));
        assert_eq!(p.data, 25, "the Sonar's row zeroes the metadata");
        assert!(sub(L, 61, &body(&WorldEvent { event: 1003, data: SONAR, ..Default::default() })).is_none(), "another event's data is not a block");
    }

    #[test]
    fn the_band_packets_of_the_deep_are_rewritten_too() {
        let p: BlockChangeV2 = read(&sub(L, 242, &body(&BlockChangeV2 { x: 1, y: -20, z: 3, block: SONAR, metadata: 4 })).expect("rewritten"));
        assert_eq!((p.y, p.block, p.metadata), (-20, 25, 0));
        let c = BlocksChangeV2 { chunk_x: 1, chunk_z: 2, changes: vec![mc_net::proto2::ColumnChange { x: 1, z: 2, y: -5, block: SONAR as u16, metadata: 1 }, mc_net::proto2::ColumnChange { x: 3, z: 4, y: -6, block: 1, metadata: 0 }] };
        let p: BlocksChangeV2 = read(&sub(L, 243, &body(&c)).expect("rewritten"));
        assert_eq!((p.changes[0].block, p.changes[1].block), (25, 1));

        let mut s = mc_core::chunk::Section::new(-16, true);
        s.blocks[7] = SONAR as u8;
        s.blocks[8] = 1;
        let packet = BandSections::build(3, 4, &[(-1, &s)], true);
        let out = sub(L, 240, &body(&packet)).expect("rewritten");
        let p: BandSections = read(&out);
        let secs = p.sections().expect("decodes");
        assert_eq!((secs[0].1.blocks[7], secs[0].1.blocks[8]), (25, 1));
        assert_eq!((p.chunk_x, p.chunk_z, p.count), (3, 4, 1));
        let mut plain = mc_core::chunk::Section::new(-16, true);
        plain.blocks[7] = 1;
        assert!(sub(L, 240, &body(&BandSections::build(3, 4, &[(-1, &plain)], true))).is_none());
    }

    #[test]
    fn only_the_packets_that_can_hold_a_block_are_looked_at() {
        for id in [5u8, 20, 23, 24, 40, 51, 52, 53, 54, 56, 61, 100, 103, 104, 132, 240, 242, 243, 247, 250] {
            assert!(may_carry(id), "{id}");
        }
        for id in [0u8, 3, 13, 34, 255] {
            assert!(!may_carry(id), "{id}");
            assert!(sub(L, id, &[1, 2, 3]).is_none());
        }
    }

    // ------------------------------------------------------------------------------------------------------------ F3: the table, every level, every packet

    fn net_item(id: i32, n: i32, damage: i32) -> Option<NetItem> {
        Some(NetItem { id, size: n, metadata: damage, nbt: None })
    }

    #[test]
    fn a_block_change_follows_the_table_at_every_level() {
        let one = |level, id, meta| {
            let b = body(&BlockUpdate { x: 1, y: 64, z: -2, block: id, metadata: meta });
            sub(level, 53, &b).map(|o| read::<BlockUpdate>(&o)).map(|p| (p.block, p.metadata))
        };
        // the stonecutter: stone bricks for a vanilla client (0), as it is for a legacy one (30) and up
        assert_eq!(one(0, 200, 5), Some((98, 0)));
        assert_eq!(one(fallback::LEGACY_LEVEL, 200, 5), None);
        // the observer keeps its facing in the dispenser's bits, the barrel is a chest that cannot face up
        assert_eq!(one(0, 203, 13), Some((23, 5)));
        assert_eq!(one(0, 207, 0), Some((54, 2)));
        assert_eq!(one(0, 207, 4), Some((54, 4)));
        // the Sonar needs level 31; a placeholder (no row) is bedrock below the floor and as it is from it
        assert_eq!(one(fallback::LEGACY_LEVEL, SONAR, 0), Some((25, 0)));
        assert_eq!(one(fallback::SONAR_LEVEL, SONAR, 0), None);
        assert!(fallback::is_placeholder_block(3000));
        assert_eq!(one(fallback::SONAR_LEVEL, 3000, 6), Some((7, 0)));
        assert_eq!(one(fallback::FLOOR_LEVEL, 3000, 6), None);
        // vanilla ids are never touched
        assert_eq!(one(0, 1, 3), None);
        assert_eq!(one(0, 173, 0), None);
    }

    #[test]
    fn at_the_ceiling_nothing_is_rewritten_for_any_row() {
        let ceiling = fallback::sub_ceiling();
        assert!(ceiling >= fallback::FLOOR_LEVEL && ceiling >= fallback::max_since());
        for r in fallback::BLOCKS.iter() {
            assert_eq!(blk(r.id, 3, ceiling), None, "block {}", r.id);
        }
        for r in fallback::ITEMS.iter() {
            let mut it = net_item(r.id, 2, 0);
            assert!(!item(&mut it, ceiling), "item {}", r.id);
        }
        for (kind, _) in fallback::WINDOWS.iter() {
            assert!(fallback::window_allowed(*kind, ceiling));
        }
    }

    /// A chunk body (packet 51 layout) of the sections in `mask` (sky light on), the sections in `upper` with an upper-nibble array; `f` edits the raw data.
    fn chunk_with(mask: u16, upper: u16, raw: bool, f: impl FnOnce(&mut [u8], usize, usize)) -> Vec<u8> {
        let (n7, n8) = (mask.count_ones() as usize, upper.count_ones() as usize);
        let mut data = vec![0u8; n7 * 10240 + n8 * 2048 + 256];
        let add_base = n7 * 10240;
        f(&mut data, n7, add_base);
        let packed = pack(&data, raw);
        let mut o = Vec::new();
        o.extend_from_slice(&5i32.to_be_bytes());
        o.extend_from_slice(&(-7i32).to_be_bytes());
        o.push(1);
        o.extend_from_slice(&mask.to_be_bytes());
        o.extend_from_slice(&upper.to_be_bytes());
        o.extend_from_slice(&(packed.len() as i32).to_be_bytes());
        o.extend_from_slice(&packed);
        o
    }

    fn unpacked(b: &[u8], cap: usize) -> Vec<u8> {
        let size = i32::from_be_bytes(b[13..17].try_into().unwrap()) as usize;
        unpack(&b[17..17 + size], cap).expect("inflates").0
    }

    #[test]
    fn a_chunk_with_upper_nibbles_and_metadata_is_rewritten_by_its_layout() {
        // sections 0 and 2; section 2 has an upper-nibble array. Block 203 (observer) facing 13 at section 0 index 5; id 256 (upper nibble 1, low 0) at section 2 index 9;
        // the Sonar at section 2 index 4 (even: low nibble) with meta 7
        let b = chunk_with(0b101, 0b100, false, |d, n7, add_base| {
            d[5] = 203;
            d[n7 * 4096 + 5 / 2] = 13 << 4; // index 5: the high nibble of byte 2
            d[4096 + 9] = 0;
            d[add_base + 9 / 2] = 1 << 4; // section 2's upper nibble of index 9
            d[4096 + 4] = SONAR as u8;
            d[n7 * 4096 + 2048 + 4 / 2] = 7;
        });
        let out = sub(0, 51, &b).expect("rewritten");
        let d = unpacked(&out, 2 * 10240 + 2048 + 256);
        assert_eq!(d[5], 23, "the observer is a dispenser");
        assert_eq!(d[2 * 4096 + 2] >> 4, 5, "facing & 7");
        assert_eq!(d[4096 + 9], 7, "id 256 is a placeholder: bedrock below the floor");
        assert_eq!(d[2 * 10240 + 9 / 2] >> 4, 0, "its upper nibble is cleared");
        assert_eq!(d[4096 + 4], 25);
        assert_eq!(d[2 * 4096 + 2048 + 2] & 15, 0, "the Sonar's metadata is zeroed");
        assert_eq!(&out[..13], &b[..13]);
        // level 32: not a byte changes (the placeholder is drawn by the client)
        assert!(sub(fallback::FLOOR_LEVEL, 51, &b).is_none());
        // a dimension without sky light (the Nether): the length tells it
        let b = {
            let (mask, upper) = (0b1u16, 0b1u16);
            let mut data = vec![0u8; 8192 + 2048 + 256];
            data[3] = 201;
            data[8192 + 1] = 0;
            let packed = pack(&data, false);
            let mut o = Vec::new();
            o.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 2, 1]);
            o.extend_from_slice(&mask.to_be_bytes());
            o.extend_from_slice(&upper.to_be_bytes());
            o.extend_from_slice(&(packed.len() as i32).to_be_bytes());
            o.extend_from_slice(&packed);
            o
        };
        let d = unpacked(&sub(0, 51, &b).expect("rewritten"), 12288);
        assert_eq!(d[3], 20, "stained glass is glass, also with an upper array and no sky light");
    }

    #[test]
    fn item_stacks_follow_the_table_and_the_tag_is_dropped() {
        let one = |level, id, damage| {
            let mut it = Some(NetItem { id, size: 3, metadata: damage, nbt: Some(mc_core::nbt::NamedCompound { name: Default::default(), compound: mc_core::nbt::NbtCompound::new() }) });
            item(&mut it, level).then(|| it.map(|i| (i.id, i.size, i.metadata, i.nbt.is_some())))
        };
        assert_eq!(one(0, 2400, 0), Some(Some((321, 3, 0, false))), "the custom painting item is a painting");
        assert_eq!(one(0, 2401, 0), Some(Some((2256, 3, 0, false))), "the blank disc is a record");
        assert_eq!(one(0, 201, 7), Some(Some((20, 3, 0, false))), "a block item is its block's item");
        assert_eq!(one(fallback::LEGACY_LEVEL, 2400, 0), None);
        assert!(fallback::is_placeholder_item(3000));
        assert_eq!(one(fallback::SONAR_LEVEL, 3000, 4), Some(Some((7, 3, 0, false))), "a placeholder item is bedrock below the floor");
        assert_eq!(one(fallback::FLOOR_LEVEL, 3000, 4), None);
        assert_eq!(one(0, 276, 0), None, "a vanilla item is never touched");
        assert_eq!(one(0, 2256, 0), None);
    }

    /// F5, an older build: the world's file declares the stand-ins of ids this build lacks (it reads the text a newer build wrote), and the substitution uses them.
    #[test]
    fn an_older_build_substitutes_with_the_rows_of_the_world_file() {
        let file = br#"{"format":1,"compat":50,"build":"9.9","blocks":[{"id":3950,"key":"future_glass","since":50,"to":20,"meta":"zero"}],
            "items":[{"id":2950,"key":"future_gem","since":50,"to":264,"damage":"zero"}]}"#;
        let f = fallback::world_file::parse(file).unwrap();
        fallback::set_world_rows(f.blocks);
        fallback::set_world_item_rows(f.items);
        let one = |level, id, meta| {
            let b = body(&BlockUpdate { x: 1, y: 64, z: -2, block: id, metadata: meta });
            sub(level, 53, &b).map(|o| read::<BlockUpdate>(&o)).map(|p| (p.block, p.metadata))
        };
        let slot = |level, id| {
            let mut it = net_item(id, 2, 5);
            item(&mut it, level).then(|| it.map(|i| (i.id, i.metadata)))
        };
        // a client of this build's floor gets the file's glass and gem, not bedrock; a client that knows the ids (50) gets them raw
        assert_eq!(one(fallback::FLOOR_LEVEL, 3950, 3), Some((20, 0)));
        assert_eq!(one(0, 3950, 3), Some((20, 0)));
        assert_eq!(one(50, 3950, 3), None);
        assert_eq!(slot(fallback::FLOOR_LEVEL, 2950), Some(Some((264, 0))));
        assert_eq!(slot(50, 2950), None);
        // a chunk: id 3950 = 0xF6E (low byte 110, upper nibble 15) at index 7 of the one section (Nether layout: no sky light)
        let b = chunk_with(0b1, 0b1, false, |d, _, add_base| {
            d[7] = 110;
            d[add_base + 3] = 0xF0;
        });
        let d = unpacked(&sub(fallback::FLOOR_LEVEL, 51, &b).expect("rewritten"), 10240 + 2048 + 256);
        assert_eq!(d[7], 20);
        assert_eq!(d[10240 + 3] >> 4, 0);
        assert!(sub(50, 51, &b).is_none());
        assert!(fallback::sub_ceiling() >= 50);
        // without the file the ids are placeholders again: bedrock below the floor, as they are from it
        fallback::set_world_rows(Vec::new());
        fallback::set_world_item_rows(Vec::new());
        assert_eq!(one(fallback::FLOOR_LEVEL, 3950, 3), None);
        assert_eq!(one(0, 3950, 3), Some((7, 0)));
    }

    #[test]
    fn the_window_opening_is_refused_for_a_window_the_client_lacks() {
        let open = |kind: i32| body(&OpenInventoryMenu { menuId: 3, type_: kind, displayName: mc_net::JString::from("x"), size: 2, hasCustomName: true, ownerId: 0 });
        assert_eq!(substitute(0, 100, &open(12)), Sub::Drop, "the stonecutter");
        assert_eq!(substitute(0, 100, &open(13)), Sub::Drop, "the easel");
        assert_eq!(substitute(0, 100, &open(14)), Sub::Drop, "the disc lathe");
        assert_eq!(substitute(0, 100, &open(1)), Sub::Same, "the crafting table");
        assert_eq!(substitute(fallback::LEGACY_LEVEL, 100, &open(12)), Sub::Same);
        assert_eq!(substitute(0, 100, &[1, 2]), Sub::Same, "a cut body is left alone");
    }

    #[test]
    fn a_tile_update_of_a_kind_a_vanilla_client_lacks_is_not_sent() {
        let tile = |id: &str| {
            let mut c = mc_core::nbt::NbtCompound::new();
            c.put_key(mc_core::nbt_key!("id"), mc_core::nbt::Nbt::String(mc_net::JString::from(id)));
            body(&BlockEntityUpdate { x: 1, y: 64, z: 2, type_: 1, nbt: Some(mc_core::nbt::NamedCompound { name: Default::default(), compound: c }) })
        };
        assert_eq!(substitute(0, 132, &tile("Sonar")), Sub::Drop);
        assert_eq!(substitute(fallback::SONAR_LEVEL, 132, &tile("Sonar")), Sub::Drop, "the table says Drop: the id list is not level dependent");
        assert_eq!(substitute(0, 132, &tile("Chest")), Sub::Same);
        // the list is the table's: the one `Drop` kind has its save id in it
        let mut be = mc_core::block_entity::BlockEntity::Sonar(Default::default());
        assert_eq!(fallback::be_fallback(&be), fallback::BeFallback::Drop);
        let nbt = be.write_nbt(0, 0, 0);
        assert!(fallback::be_id_dropped(&nbt.get_string("id").expect("an id").to_string()));
    }

    #[test]
    fn block_events_falling_blocks_and_trade_lists_are_rewritten() {
        let p: BlockEvent = read(&sub(0, 54, &body(&BlockEvent { x: 1, y: 2, z: 3, r#type: 1, data: 1, block: 207 })).expect("rewritten"));
        assert_eq!((p.block, p.r#type, p.data), (54, 1, 1), "a barrel opens like a chest");
        assert!(sub(0, 54, &body(&BlockEvent { block: 33, ..Default::default() })).is_none());

        let fall = |block: i32, meta: i32| AddEntity { id: 9, type_: 70, data: block | meta << 16, velocityX: 1, velocityY: 2, velocityZ: 3, ..Default::default() };
        let p: AddEntity = read(&sub(0, 23, &body(&fall(201, 4))).expect("rewritten"));
        assert_eq!((p.data & 0xFFFF, p.data >> 16, p.velocityY), (20, 0, 2));
        assert!(sub(0, 23, &body(&fall(12, 0))).is_none(), "sand is sand");
        let mut other = fall(201, 4);
        other.type_ = 2;
        assert!(sub(0, 23, &body(&other)).is_none(), "only a falling block's data is a block");

        // MC|TrList: one offer buying a stonecutter and a blank disc, selling a custom painting
        let mut o = Out::new();
        o.int(7);
        o.byte(1);
        o.item(&net_item(200, 1, 0)).unwrap();
        o.item(&net_item(2400, 1, 0)).unwrap();
        o.boolean(true);
        o.item(&net_item(2401, 2, 0)).unwrap();
        o.boolean(false);
        let pk = CustomPayload { channel: mc_net::JString::from("MC|TrList"), size: o.buf.len() as i32, data: Some(o.buf) };
        let out: CustomPayload = read(&sub(0, 250, &body(&pk)).expect("rewritten"));
        let mut r = In::new(out.data.as_ref().expect("data"));
        assert_eq!((r.int().unwrap(), r.byte().unwrap()), (7, 1));
        assert_eq!(r.item().unwrap().map(|i| i.id), Some(98));
        assert_eq!(r.item().unwrap().map(|i| i.id), Some(321));
        assert!(r.boolean().unwrap());
        assert_eq!(r.item().unwrap().map(|i| (i.id, i.size)), Some((2256, 2)));
        assert!(!r.boolean().unwrap());
        assert_eq!(out.size as usize, out.data.as_ref().unwrap().len());
        // another channel and a trade list of vanilla items are left alone
        let other = CustomPayload { channel: mc_net::JString::from("MC|Other"), size: 1, data: Some(vec![1]) };
        assert!(sub(0, 250, &body(&other)).is_none());
        let mut o = Out::new();
        o.int(1);
        o.byte(0);
        let plain = CustomPayload { channel: mc_net::JString::from("MC|TrList"), size: o.buf.len() as i32, data: Some(o.buf) };
        assert!(sub(0, 250, &body(&plain)).is_none());
    }

    #[test]
    fn a_mob_spawn_is_a_stand_in_a_marker_or_as_it_is() {
        let spawn = |t: i32| {
            let mut o = Out::new();
            o.int(41);
            o.byte(t as i8);
            for v in [32, 64, 96] {
                o.int(v);
            }
            for v in [1i8, 2, 3] {
                o.byte(v);
            }
            for _ in 0..3 {
                o.short(0);
            }
            o.byte(127);
            o.buf
        };
        let rows = |t: i32| match t {
            200 => EntityFallback::As { kind: "Chicken", mob_type: 93 },
            201 => EntityFallback::Marker,
            _ => EntityFallback::Vanilla,
        };
        let Sub::New(b) = substitute_with(0, 24, &spawn(200), &rows) else { panic!("rewritten") };
        assert_eq!((b[4], &b[..4], &b[5..]), (93, &41i32.to_be_bytes()[..], &spawn(200)[5..]), "only the type changes");
        assert_eq!(substitute_with(0, 24, &spawn(201), &rows), Sub::Hide(41));
        assert_eq!(substitute_with(0, 24, &spawn(90), &rows), Sub::Same);
        assert_eq!(substitute(0, 24, &spawn(200)), Sub::Same, "no built-in mob row yet");
    }

    #[test]
    fn a_hidden_entity_is_followed_to_its_destruction() {
        let mut hidden: HashSet<i32> = HashSet::from([41, 42]);
        let eid = |v: i32| v.to_be_bytes();
        for id in [5u8, 28, 30, 31, 32, 33, 34, 35, 38, 39, 40, 41, 42] {
            assert_eq!(leading_eid(id, &eid(41)), Some(41), "{id}");
        }
        assert_eq!(leading_eid(29, &eid(41)), None);
        assert_eq!(leading_eid(34, &[1, 2]), None, "a cut body");
        let mut d = vec![2u8];
        d.extend_from_slice(&eid(41));
        d.extend_from_slice(&eid(7));
        forget(&mut hidden, &d);
        assert_eq!(hidden, HashSet::from([42]));
        forget(&mut hidden, &[]);
        forget(&mut hidden, &[5, 0, 0]);
        assert_eq!(hidden.len(), 1);
    }

    /// The cost per chunk packet (a full chunk of 16 sections, sky light) on the three paths: a full-support client (the ceiling test only), a client below it with a chunk of
    /// vanilla ids only (the packet is inflated and scanned, found clean, sent as it was) and one with new blocks in it (rewritten, deflated again).
    /// `FB_COST=1 cargo test -p mc-server --release fallback_sub_cost -- --nocapture`.
    #[test]
    fn fallback_sub_cost() {
        // (a quick run is the test: the paths do what they say; the numbers are printed with FB_COST=1)
        let report = std::env::var_os("FB_COST").is_some() || REPORT_AS_FAILURE;
        let mut rng = 12345u32;
        let mut next = move || {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            (rng >> 16) as u8
        };
        let mut data = vec![0u8; 16 * 10240 + 256];
        for b in data[..16 * 4096].iter_mut() {
            *b = if next() < 128 { 1 } else { 0 };
        }
        let mk = |data: &[u8]| {
            let packed = pack(data, false);
            let mut o = Vec::new();
            o.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 2, 1]);
            o.extend_from_slice(&0xFFFFu16.to_be_bytes());
            o.extend_from_slice(&0u16.to_be_bytes());
            o.extend_from_slice(&(packed.len() as i32).to_be_bytes());
            o.extend_from_slice(&packed);
            o
        };
        let clean = mk(&data);
        data[5000] = 200;
        let dirty = mk(&data);
        let lines = std::cell::RefCell::new(Vec::<String>::new());
        let time = |name: &str, f: &mut dyn FnMut()| {
            let n = 300;
            let t = std::time::Instant::now();
            for _ in 0..n {
                f();
            }
            let line = format!("{name}: {:.1} us per chunk", t.elapsed().as_secs_f64() * 1e6 / f64::from(n));
            eprintln!("{line}");
            lines.borrow_mut().push(line);
        };
        time("full-support client (ceiling test)", &mut || {
            let level = std::hint::black_box(fallback::FLOOR_LEVEL);
            std::hint::black_box(level < fallback::sub_ceiling());
        });
        time("vanilla client, vanilla ids only", &mut || {
            std::hint::black_box(substitute(0, 51, std::hint::black_box(&clean)));
        });
        time("vanilla client, new blocks present", &mut || {
            std::hint::black_box(substitute(0, 51, std::hint::black_box(&dirty)));
        });
        assert_eq!(substitute(0, 51, &clean), Sub::Same);
        assert!(matches!(substitute(0, 51, &dirty), Sub::New(_)));
        assert!(!report || !REPORT_AS_FAILURE, "{}", lines.borrow().join("; "));
    }

    /// Set while measuring: the numbers come back in the failure message (the test runner hides the output of a passing test).
    const REPORT_AS_FAILURE: bool = false;
}

