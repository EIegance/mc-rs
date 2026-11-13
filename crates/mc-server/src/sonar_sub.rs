//! SPAWN-SONAR: what a client that does not know the Sonar is sent instead of it (`mc_core::sonar::strip_block` / `strip_stack`: a note block).
//!
//! A client without the block (0.7.10 and older) panics on an unregistered id (the collision box, the rain, the break particles). It is never kicked for it
//! (user 2026-11-11): the server rewrites the Sonar in what it sends, for every player that did not list `MCRS|Sonar` in its `REGISTER` (the Rust client lists it
//! whenever it knows the block). The rewrite is in the encoded packet, at [`Net::send_encoded`] (one place for every sender, the trackers' shared encodings too);
//! the packets that can carry a block or an item stack are the block change (53, 52, 242, 243), the chunk data (51, 56, 240), the window and slot contents (103, 104),
//! the equipment (5), the entity metadata (40), the player's hand item (20) and the block break effect (61).
//!
//! With the extension off (`sonar::active()` false) nothing here runs: the bytes are the vanilla ones (a world that keeps Sonars after the switch went off is the
//! owner's to strip; the note in `docs/decisions/pending/sonar-review-fixes.md`).

use mc_core::compression::{inflate_once, zlib_compress};
use mc_core::sonar::{strip_block, strip_stack, SONAR};
use mc_net::packets::{EntityData, InventoryMenuContent, RAW_CHUNK_MARKER};
use mc_net::packets_gen::{EntityEquipment, InventoryMenuSlotContent, WorldEvent};
use mc_net::proto2::{BandSections, BlockChangeV2, BlocksChangeV2};
use mc_net::{In, NetItem, Out, Packet};

/// The note block (`strip_block(SONAR)`).
const STAND_IN: i32 = 25;

/// Whether a packet of this id may carry a Sonar (the cheap test before any decoding).
#[inline]
pub(crate) fn may_carry(id: u8) -> bool {
    matches!(id, 5 | 20 | 40 | 51 | 52 | 53 | 56 | 61 | 103 | 104 | 240 | 242 | 243)
}

/// The body of packet `id` with every Sonar replaced, or `None` when it holds none (or cannot be decoded: it is then sent as it is).
pub(crate) fn substitute(id: u8, body: &[u8]) -> Option<Vec<u8>> {
    match id {
        53 => block_update(body),
        52 => blocks_update(body),
        51 => chunk(body),
        56 => chunks(body),
        103 => typed::<InventoryMenuSlotContent>(body, |p| item(&mut p.item)),
        104 => typed::<InventoryMenuContent>(body, |p| p.items.iter_mut().flatten().fold(false, |a, i| item(i) | a)),
        5 => typed::<EntityEquipment>(body, |p| item(&mut p.item)),
        40 => typed::<EntityData>(body, |p| entries(&mut p.dataEntries)),
        20 => add_player(body),
        61 => typed::<WorldEvent>(body, |p| {
            let hit = p.event == 2001 && p.data & 4095 == SONAR;
            if hit {
                p.data = p.data & !4095 | STAND_IN;
            }
            hit
        }),
        242 => typed::<BlockChangeV2>(body, |p| {
            let hit = p.block == SONAR;
            if hit {
                p.block = STAND_IN;
                p.metadata = 0;
            }
            hit
        }),
        243 => typed::<BlocksChangeV2>(body, |p| {
            let mut hit = false;
            for c in &mut p.changes {
                if i32::from(c.block) == SONAR {
                    c.block = STAND_IN as u16;
                    c.metadata = 0;
                    hit = true;
                }
            }
            hit
        }),
        240 => band_sections(body),
        _ => None,
    }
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

/// A Sonar stack becomes a note block stack (the count kept, the tag dropped); true when it changed.
fn item(i: &mut Option<NetItem>) -> bool {
    let Some(it) = i.as_mut() else { return false };
    if it.id != SONAR {
        return false;
    }
    let s = mc_core::item::ItemStack::new(it.id, it.size, 0);
    let to = strip_stack(&s).map_or(STAND_IN, |s| s.id);
    *it = NetItem { id: to, size: it.size, metadata: 0, nbt: None };
    true
}

fn entries(list: &mut Option<Vec<Option<mc_net::packets::SyncedEntry>>>) -> bool {
    let mut hit = false;
    for e in list.iter_mut().flatten().flatten() {
        if let Some(mc_net::packets::SyncedValue::Item(i)) = e.value.as_mut() {
            hit |= item(i);
        }
    }
    hit
}

/// 20: the item in hand is a short after the name.
fn add_player(body: &[u8]) -> Option<Vec<u8>> {
    let chars = usize::from(u16::from_be_bytes([*body.get(4)?, *body.get(5)?]));
    let at = 6 + 2 * chars + 12 + 2;
    let v = i16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]);
    if i32::from(v) != SONAR {
        return None;
    }
    let mut b = body.to_vec();
    b[at..at + 2].copy_from_slice(&(STAND_IN as i16).to_be_bytes());
    Some(b)
}

/// 53: x i32, y u8, z i32, block u16, metadata u8.
fn block_update(body: &[u8]) -> Option<Vec<u8>> {
    let at = 9;
    let b = i32::from(u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]));
    if strip_block(b).is_none() {
        return None;
    }
    let mut o = body.to_vec();
    o[at..at + 2].copy_from_slice(&(STAND_IN as u16).to_be_bytes());
    *o.get_mut(at + 2)? = 0;
    Some(o)
}

/// 52: chunk x z i32, count i16, data size i32, then `count` entries of (position i16, block << 4 | metadata i16).
fn blocks_update(body: &[u8]) -> Option<Vec<u8>> {
    let head = 14;
    let count = usize::from(u16::from_be_bytes([*body.get(8)?, *body.get(9)?]));
    let mut o = body.to_vec();
    let mut hit = false;
    for k in 0..count {
        let at = head + k * 4 + 2;
        let v = u16::from_be_bytes([*body.get(at)?, *body.get(at + 1)?]);
        if i32::from(v >> 4) == SONAR {
            o[at..at + 2].copy_from_slice(&((STAND_IN as u16) << 4).to_be_bytes());
            hit = true;
        }
    }
    hit.then_some(o)
}

/// The block ids (low bytes) of the sections of one chunk's data: a section with an upper-bits array can hold ids above 255, so only those without it are rewritten
/// (nothing above 255 is registered; the others are left alone).
fn patch_ids(data: &mut [u8], sections: u16, upper: u16) -> bool {
    let mut hit = false;
    let mut k = 0usize;
    for s in 0..16 {
        if sections >> s & 1 == 0 {
            continue;
        }
        let at = k * 4096;
        k += 1;
        if upper >> s & 1 != 0 {
            continue;
        }
        if let Some(ids) = data.get_mut(at..at + 4096) {
            for b in ids {
                if i32::from(*b) == SONAR {
                    *b = STAND_IN as u8;
                    hit = true;
                }
            }
        }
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
fn chunk(body: &[u8]) -> Option<Vec<u8>> {
    let sections = u16::from_be_bytes([*body.get(9)?, *body.get(10)?]);
    let upper = u16::from_be_bytes([*body.get(11)?, *body.get(12)?]);
    let size = usize::try_from(i32::from_be_bytes(body.get(13..17)?.try_into().ok()?)).ok()?;
    if sections == 0 {
        return None;
    }
    let comp = body.get(17..17 + size)?;
    let cap = 12288 * sections.count_ones() as usize + 256;
    let (mut data, raw) = unpack(comp, cap)?;
    if !patch_ids(&mut data, sections, upper) {
        return None;
    }
    let packed = pack(&data, raw);
    let mut o = body[..13].to_vec();
    o.extend_from_slice(&(packed.len() as i32).to_be_bytes());
    o.extend_from_slice(&packed);
    Some(o)
}

/// 56: count i16, size i32, light bool, the data, then per chunk x z i32, sections u16, upper u16.
fn chunks(body: &[u8]) -> Option<Vec<u8>> {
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
        hit |= patch_ids(part, secs, up);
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
fn band_sections(body: &[u8]) -> Option<Vec<u8>> {
    let mut p = BandSections::default();
    p.read(&mut In::new(body)).ok()?;
    let mut secs = p.sections().ok()?;
    let mut hit = false;
    for (_, s) in &mut secs {
        let add = s.add.clone();
        for (i, b) in s.blocks.iter_mut().enumerate() {
            let upper = add.as_ref().map_or(0, |a| (a[i >> 1] >> ((i & 1) * 4)) & 15);
            if i32::from(*b) == SONAR && upper == 0 {
                *b = STAND_IN as u8;
                hit = true;
            }
        }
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
        let p: BlockUpdate = read(&substitute(53, &b).expect("rewritten"));
        assert_eq!((p.x, p.y, p.z, p.block, p.metadata), (1, 64, -2, 25, 0));
        assert!(substitute(53, &body(&BlockUpdate { x: 1, y: 64, z: -2, block: 1, metadata: 0 })).is_none());
        assert!(substitute(53, &b[..5]).is_none(), "a short body is left as it is");
    }

    #[test]
    fn a_multi_block_change_rewrites_only_its_sonars() {
        let mut up = Vec::new();
        for (pos, id, meta) in [(0x0102i16, 1i32, 5i32), (0x0203, SONAR, 2), (0x0304, 3, 0)] {
            up.extend_from_slice(&pos.to_be_bytes());
            up.extend_from_slice(&(((id << 4) | meta) as i16).to_be_bytes());
        }
        let b = body(&BlocksUpdate { chunkX: 4, chunkZ: -3, updates: Some(up), blockChangeCount: 3 });
        let p: BlocksUpdate = read(&substitute(52, &b).expect("rewritten"));
        let u = p.updates.expect("data");
        let ids: Vec<i32> = (0..3).map(|k| i32::from(u16::from_be_bytes([u[k * 4 + 2], u[k * 4 + 3]]) >> 4)).collect();
        assert_eq!(ids, vec![1, 25, 3]);
        assert_eq!((p.chunkX, p.chunkZ, p.blockChangeCount), (4, -3, 3));
        let none = body(&BlocksUpdate { chunkX: 0, chunkZ: 0, updates: Some(vec![0, 1, 0, 16]), blockChangeCount: 1 });
        assert!(substitute(52, &none).is_none());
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
            let out = substitute(51, &b).expect("rewritten");
            assert_eq!(&out[..13], &b[..13], "the header is the same");
            let got = chunk_ids(&out);
            assert_eq!((got[7], got[4096 + 99], got[8]), (25, 25, 1), "raw={raw}");
            assert_eq!(out[17] == RAW_CHUNK_MARKER, raw, "the form is kept");
            assert!(got.iter().enumerate().all(|(i, &v)| v == ids[i] || (v == 25 && ids[i] == SONAR as u8)));
        }
        // no Sonar: untouched; a section with upper bits (ids above 255) is not touched at all
        assert!(substitute(51, &chunk_body(&vec![1u8; 8192], 0, false)).is_none());
        assert!(substitute(51, &chunk_body(&ids, 0b101, false)).is_none());
        // an unload packet (no sections) and a cut one
        assert!(substitute(51, &[0, 0, 0, 1, 0, 0, 0, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_none());
        assert!(substitute(51, &chunk_body(&ids, 0, false)[..20]).is_none());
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
        let out = substitute(56, &b).expect("rewritten");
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
        assert!(substitute(56, &none).is_none());
    }

    #[test]
    fn item_stacks_in_slots_windows_equipment_and_entity_data_become_note_blocks() {
        let s: InventoryMenuSlotContent = read(&substitute(103, &body(&InventoryMenuSlotContent { menuId: 0, slot: 9, item: sonar_item(7) })).expect("rewritten"));
        assert_eq!((s.slot, s.item.map(|i| (i.id, i.size))), (9, Some((25, 7))));
        assert!(substitute(103, &body(&InventoryMenuSlotContent { menuId: 0, slot: 9, item: None })).is_none());
        assert!(substitute(103, &body(&InventoryMenuSlotContent { menuId: 0, slot: 9, item: Some(NetItem { id: 1, size: 1, metadata: 0, nbt: None }) })).is_none());

        let w = InventoryMenuContent { menuId: 2, items: Some(vec![None, sonar_item(3), Some(NetItem { id: 5, size: 2, metadata: 1, nbt: None })]) };
        let w: InventoryMenuContent = read(&substitute(104, &body(&w)).expect("rewritten"));
        let ids: Vec<Option<i32>> = w.items.expect("items").iter().map(|i| i.as_ref().map(|i| i.id)).collect();
        assert_eq!(ids, vec![None, Some(25), Some(5)]);

        let e: EntityEquipment = read(&substitute(5, &body(&EntityEquipment { id: 8, slot: 0, item: sonar_item(1) })).expect("rewritten"));
        assert_eq!(e.item.map(|i| i.id), Some(25));

        let entry = |item| SyncedEntry { type_: 5, id: 10, value: Some(SyncedValue::Item(item)), dirty: true };
        let d = EntityData { id: 4, dataEntries: Some(vec![Some(entry(sonar_item(2)))]) };
        let d: EntityData = read(&substitute(40, &body(&d)).expect("rewritten"));
        match d.dataEntries.expect("entries")[0].as_ref().and_then(|e| e.value.clone()) {
            Some(SyncedValue::Item(Some(i))) => assert_eq!((i.id, i.size), (25, 2)),
            other => panic!("{other:?}"),
        }
        assert!(substitute(40, &body(&EntityData { id: 4, dataEntries: Some(vec![Some(entry(None))]) })).is_none());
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
        let out = substitute(20, &b).expect("rewritten");
        assert_eq!(i16::from_be_bytes([out[24], out[25]]), 25);
        assert_eq!(out.len(), b.len());
        b[24..26].copy_from_slice(&276i16.to_be_bytes());
        assert!(substitute(20, &b).is_none());
    }

    #[test]
    fn the_break_effect_of_a_sonar_shows_a_note_block() {
        let e = WorldEvent { event: 2001, data: SONAR | 3 << 12, x: 1, y: 2, z: 3, global: false };
        let p: WorldEvent = read(&substitute(61, &body(&e)).expect("rewritten"));
        assert_eq!(p.data, 25 | 3 << 12);
        assert!(substitute(61, &body(&WorldEvent { event: 1003, data: SONAR, ..Default::default() })).is_none(), "another event's data is not a block");
    }

    #[test]
    fn the_band_packets_of_the_deep_are_rewritten_too() {
        let p: BlockChangeV2 = read(&substitute(242, &body(&BlockChangeV2 { x: 1, y: -20, z: 3, block: SONAR, metadata: 4 })).expect("rewritten"));
        assert_eq!((p.y, p.block, p.metadata), (-20, 25, 0));
        let c = BlocksChangeV2 { chunk_x: 1, chunk_z: 2, changes: vec![mc_net::proto2::ColumnChange { x: 1, z: 2, y: -5, block: SONAR as u16, metadata: 1 }, mc_net::proto2::ColumnChange { x: 3, z: 4, y: -6, block: 1, metadata: 0 }] };
        let p: BlocksChangeV2 = read(&substitute(243, &body(&c)).expect("rewritten"));
        assert_eq!((p.changes[0].block, p.changes[1].block), (25, 1));

        let mut s = mc_core::chunk::Section::new(-16, true);
        s.blocks[7] = SONAR as u8;
        s.blocks[8] = 1;
        let packet = BandSections::build(3, 4, &[(-1, &s)], true);
        let out = substitute(240, &body(&packet)).expect("rewritten");
        let p: BandSections = read(&out);
        let secs = p.sections().expect("decodes");
        assert_eq!((secs[0].1.blocks[7], secs[0].1.blocks[8]), (25, 1));
        assert_eq!((p.chunk_x, p.chunk_z, p.count), (3, 4, 1));
        let mut plain = mc_core::chunk::Section::new(-16, true);
        plain.blocks[7] = 1;
        assert!(substitute(240, &body(&BandSections::build(3, 4, &[(-1, &plain)], true))).is_none());
    }

    #[test]
    fn only_the_packets_that_can_hold_a_block_are_looked_at() {
        for id in [5u8, 20, 40, 51, 52, 53, 56, 61, 103, 104, 240, 242, 243] {
            assert!(may_carry(id), "{id}");
        }
        for id in [0u8, 3, 13, 34, 250, 255] {
            assert!(!may_carry(id), "{id}");
            assert!(substitute(id, &[1, 2, 3]).is_none());
        }
    }
}
