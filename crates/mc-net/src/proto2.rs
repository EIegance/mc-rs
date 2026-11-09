//! Protocol v2 (WG-D5, `docs/extensions/worldgen/PLAN.md` section 3): the packets of a world taller / deeper than 0..256, for our own client
//! and server only. Nothing here exists on the wire of a vanilla-bounds world, and a peer that did not negotiate it is never sent one.
//!
//! **Negotiation** (the plugin channel `MCRS|Proto2`, same convention as `MCRS|Ext`): a Rust client lists the channel in its `REGISTER`; a
//! server whose world has bands answers with `[VERSION][min_y i16][max_y i16]` (the world's bounds); the client echoes the same bytes when it
//! accepts them, which switches the connection to v2 for that world. A server with a vanilla-bounds world sends nothing at all, and a
//! client that never registered (or sent no echo) is served the core band with today's packets.
//!
//! **What changes**: the packets of the core band (51, 56, 52, 53, ...) are NOT touched: a v2 peer gets the same bytes for blocks inside
//! 0..255 as a v1 peer. Only the rows outside the core band need the new packets:
//!
//! | id | packet | direction | carries |
//! |---:|---|---|---|
//! | 240 | [`BandSections`] | S2C | whole sections (signed index `sy`) of the deep / high band: blocks, metadata, light, add; zlib |
//! | 241 | [`BandUnload`] | S2C | signed section indices the client drops (left the vertical send window) |
//! | 242 | [`BlockChangeV2`] | S2C | one block change, `i32` y |
//! | 243 | [`BlocksChangeV2`] | S2C | up to 63 changes of one column, `i16` y |
//! | 244 | [`DigV2`] | C2S | `PlayerHandAction` with `i32` y |
//! | 245 | [`PlaceV2`] | C2S | `PlayerUse` with `i32` y |
//! | 246 | [`UseBedV2`] | S2C | `PlayerSleep` with `i32` y |
//! | 247 | [`EffectV2`] | S2C | `WorldEvent` with `i32` y |
//! | 249 | [`BandLight`] | S2C | the light alone of band sections the client holds (a light write must not carry blocks) |
//!
//! The fields that already carry the range stay as they are: positions are `double`s (packets 10 to 13, 60), entity positions fixed-point
//! `int`s (20, 23, 24, 34, ...), moves relative bytes, `short` y of the block entity packets (130, 132, 54).

use crate::{In, NetError, Out, Packet};
use mc_core::chunk::Section;
pub use mc_core::worldgen_ext::WorldBounds;

/// The plugin channel's name (at most 20 characters).
pub const CHANNEL: &str = "MCRS|Proto2";
/// The protocol version carried first in a negotiation payload.
pub const VERSION: u8 = 2;
/// A `REGISTER` over this is refused before it is looked at (the same limit as the other channels).
pub const MAX_PAYLOAD: usize = 16 * 1024;

/// DEEP-EXPOSED-VIEW: the flag bit of the client's 2-byte message on this channel (`[VERSION, flags]`; bit 0 = the client draws the Deep seen
/// through an opening in the bedrock, so the server may send it the Deep sections under one). The 5-byte bounds echo is the other message
/// the client sends; a server that does not know this one ignores it.
pub const DEEP_VIEW_FLAG: u8 = 1;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// The payload of an announcement (server) and of its acknowledgement (client): `[VERSION][min_y][max_y]`.
pub fn encode_bounds(b: WorldBounds) -> Vec<u8> {
    let mut v = vec![VERSION];
    v.extend_from_slice(&(b.min_y as i16).to_be_bytes());
    v.extend_from_slice(&(b.max_y as i16).to_be_bytes());
    v
}

/// The bounds of a payload; `None` for another length or VERSION, or bounds the rules refuse (`WorldBounds::validate`).
pub fn decode_bounds(data: &[u8]) -> Option<WorldBounds> {
    match data {
        [VERSION, a, b, c, d] => WorldBounds::new(i16::from_be_bytes([*a, *b]) as i32, i16::from_be_bytes([*c, *d]) as i32).ok(),
        _ => None,
    }
}

/// Sections a band packet can carry (the deep band has 8, the high band 16).
pub const MAX_SECTIONS: usize = 24;
const MAX_RAW: usize = MAX_SECTIONS * (2 + 4096 + 2048 * 4);
const MAX_COMPRESSED: i32 = MAX_RAW as i32 + 1024;

/// The signed index of a section of a band (`-8..-1` or `16..31`).
pub fn is_band_section(sy: i32) -> bool {
    !(0..16).contains(&sy)
}

fn record_len(has_sky: bool, has_add: bool) -> usize {
    2 + 4096 + 2048 + 2048 + if has_sky { 2048 } else { 0 } + if has_add { 2048 } else { 0 }
}

/// The records of the sections (`i8 sy, u8 flags, blocks 4096, metadata 2048, block light 2048, [sky light 2048], [add 2048]`), uncompressed.
pub fn encode_sections(sections: &[(i32, &Section)], has_sky: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(sections.len() * record_len(has_sky, false));
    for &(sy, s) in sections {
        out.push(sy as i8 as u8);
        out.push(u8::from(s.add.is_some()));
        out.extend_from_slice(&s.blocks);
        out.extend_from_slice(&s.data);
        out.extend_from_slice(&s.block_light);
        if has_sky {
            match &s.sky_light {
                Some(sky) => out.extend_from_slice(sky),
                // (a section made without sky light: open sky above the core band, none below)
                None => out.resize(out.len() + 2048, if sy >= 16 { 0xFF } else { 0 }),
            }
        }
        if let Some(add) = &s.add {
            out.extend_from_slice(add);
        }
    }
    out
}

/// The inverse of [`encode_sections`]: the sections with their signed index, counters recounted. `Err` for data that is cut short, a core
/// band index or a duplicate.
pub fn decode_sections(raw: &[u8], count: usize, has_sky: bool) -> Result<Vec<(i32, Section)>, NetError> {
    let mut at = 0usize;
    let mut out: Vec<(i32, Section)> = Vec::with_capacity(count);
    for _ in 0..count {
        let head = raw.get(at..at + 2).ok_or(NetError::Eof)?;
        let (sy, flags) = (head[0] as i8 as i32, head[1]);
        at += 2;
        if !is_band_section(sy) || out.iter().any(|(o, _)| *o == sy) {
            return Err(NetError::Io);
        }
        let mut s = Section::new(sy << 4, has_sky);
        let mut take = |n: usize| -> Result<&[u8], NetError> {
            let r = raw.get(at..at + n).ok_or(NetError::Eof)?;
            at += n;
            Ok(r)
        };
        s.blocks.copy_from_slice(take(4096)?);
        s.data.copy_from_slice(take(2048)?);
        s.block_light.copy_from_slice(take(2048)?);
        if let Some(sky) = s.sky_light.as_mut() {
            sky.copy_from_slice(take(2048)?);
        }
        if flags & 1 != 0 {
            s.add = Some(take(2048)?.to_vec());
        }
        s.recount_blocks_from_server();
        out.push((sy, s));
    }
    Ok(out)
}

/// 240: whole sections of the bands of one column (`WG-D5`). A section replaces the client's copy; an absent one is not touched.
#[derive(Clone, Debug, Default)]
pub struct BandSections {
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub has_sky: bool,
    pub count: u8,
    /// The length of the uncompressed records.
    pub raw_len: i32,
    pub compressed: Vec<u8>,
}

impl BandSections {
    /// The packet for the sections (at most [`MAX_SECTIONS`]).
    pub fn build(chunk_x: i32, chunk_z: i32, sections: &[(i32, &Section)], has_sky: bool) -> Self {
        assert!(sections.len() <= MAX_SECTIONS);
        let raw = encode_sections(sections, has_sky);
        Self { chunk_x, chunk_z, has_sky, count: sections.len() as u8, raw_len: raw.len() as i32, compressed: mc_core::compression::zlib_compress(&raw) }
    }

    /// The sections the packet carries.
    pub fn sections(&self) -> Result<Vec<(i32, Section)>, NetError> {
        if self.raw_len < 0 || self.raw_len as usize > MAX_RAW {
            return Err(NetError::Io);
        }
        let mut raw = vec![0u8; self.raw_len as usize];
        let n = mc_core::compression::inflate_once(&self.compressed, &mut raw).map_err(|_| NetError::Io)?;
        if n != raw.len() {
            return Err(NetError::Eof);
        }
        decode_sections(&raw, self.count as usize, self.has_sky)
    }
}

impl Packet for BandSections {
    fn id(&self) -> u8 {
        240
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.chunk_x = r.int()?;
        self.chunk_z = r.int()?;
        self.has_sky = r.boolean()?;
        self.count = r.ubyte()? as u8;
        if self.count as usize > MAX_SECTIONS {
            return Err(NetError::Io);
        }
        self.raw_len = r.int()?;
        let n = r.int()?;
        if !(0..=MAX_COMPRESSED).contains(&n) || self.raw_len < 0 || self.raw_len as usize > MAX_RAW {
            return Err(NetError::Io);
        }
        self.compressed = r.fully(n)?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.chunk_x);
        w.int(self.chunk_z);
        w.boolean(self.has_sky);
        w.byte(self.count as i8);
        w.int(self.raw_len);
        w.int(self.compressed.len() as i32);
        w.bytes(&self.compressed);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(18 + self.compressed.len() as i32)
    }
    fn dump(&self) -> String {
        format!("chunk_x={};chunk_z={};has_sky={};count={};raw_len={};compressed={};", self.chunk_x, self.chunk_z, self.has_sky, self.count, self.raw_len, crate::hex(&self.compressed))
    }
}

/// The light of a band section as [`BandLight`] carries it.
pub type SectionLight = (i32, Vec<u8>, Option<Vec<u8>>);

/// 249: only the light (block light, and sky light when the world has it) of band sections the client holds (DEEP-BLOCK-LAG). The light a
/// block change writes in a band used to go as a whole [`BandSections`], and that copy also carried the blocks: it reached a client that had
/// placed or broken more blocks since, and put the old ones back (the Deep "rubber band"). The light alone cannot undo a block.
#[derive(Clone, Debug, Default)]
pub struct BandLight {
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub has_sky: bool,
    pub count: u8,
    /// The length of the uncompressed records (`i8 sy, block light 2048, [sky light 2048]` each).
    pub raw_len: i32,
    pub compressed: Vec<u8>,
}

impl BandLight {
    /// The packet for the sections (at most [`MAX_SECTIONS`]).
    pub fn build(chunk_x: i32, chunk_z: i32, sections: &[(i32, &Section)], has_sky: bool) -> Self {
        assert!(sections.len() <= MAX_SECTIONS);
        let mut raw = Vec::with_capacity(sections.len() * (1 + 2048 * 2));
        for &(sy, s) in sections {
            raw.push(sy as i8 as u8);
            raw.extend_from_slice(&s.block_light);
            if has_sky {
                match &s.sky_light {
                    Some(sky) => raw.extend_from_slice(sky),
                    None => raw.resize(raw.len() + 2048, if sy >= 16 { 0xFF } else { 0 }),
                }
            }
        }
        Self { chunk_x, chunk_z, has_sky, count: sections.len() as u8, raw_len: raw.len() as i32, compressed: mc_core::compression::zlib_compress(&raw) }
    }

    /// The light the packet carries: signed section index, block light, sky light. `Err` for data cut short, a core band index or a repeat.
    pub fn light(&self) -> Result<Vec<SectionLight>, NetError> {
        if self.raw_len < 0 || self.raw_len as usize > MAX_RAW {
            return Err(NetError::Io);
        }
        let mut raw = vec![0u8; self.raw_len as usize];
        let n = mc_core::compression::inflate_once(&self.compressed, &mut raw).map_err(|_| NetError::Io)?;
        if n != raw.len() {
            return Err(NetError::Eof);
        }
        let mut at = 0usize;
        let mut out: Vec<SectionLight> = Vec::with_capacity(self.count as usize);
        for _ in 0..self.count {
            let sy = *raw.get(at).ok_or(NetError::Eof)? as i8 as i32;
            at += 1;
            if !is_band_section(sy) || out.iter().any(|(o, _, _)| *o == sy) {
                return Err(NetError::Io);
            }
            let block = raw.get(at..at + 2048).ok_or(NetError::Eof)?.to_vec();
            at += 2048;
            let sky = if self.has_sky {
                let v = raw.get(at..at + 2048).ok_or(NetError::Eof)?.to_vec();
                at += 2048;
                Some(v)
            } else {
                None
            };
            out.push((sy, block, sky));
        }
        Ok(out)
    }
}

impl Packet for BandLight {
    fn id(&self) -> u8 {
        249
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.chunk_x = r.int()?;
        self.chunk_z = r.int()?;
        self.has_sky = r.boolean()?;
        self.count = r.ubyte()? as u8;
        if self.count as usize > MAX_SECTIONS {
            return Err(NetError::Io);
        }
        self.raw_len = r.int()?;
        let n = r.int()?;
        if !(0..=MAX_COMPRESSED).contains(&n) || self.raw_len < 0 || self.raw_len as usize > MAX_RAW {
            return Err(NetError::Io);
        }
        self.compressed = r.fully(n)?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.chunk_x);
        w.int(self.chunk_z);
        w.boolean(self.has_sky);
        w.byte(self.count as i8);
        w.int(self.raw_len);
        w.int(self.compressed.len() as i32);
        w.bytes(&self.compressed);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(18 + self.compressed.len() as i32)
    }
    fn dump(&self) -> String {
        format!("chunk_x={};chunk_z={};has_sky={};count={};raw_len={};compressed={};", self.chunk_x, self.chunk_z, self.has_sky, self.count, self.raw_len, crate::hex(&self.compressed))
    }
}

/// 241: sections the client drops (the player left their vertical window).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BandUnload {
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub sections: Vec<i8>,
}

impl Packet for BandUnload {
    fn id(&self) -> u8 {
        241
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.chunk_x = r.int()?;
        self.chunk_z = r.int()?;
        let n = r.ubyte()? as usize;
        if n > MAX_SECTIONS {
            return Err(NetError::Io);
        }
        self.sections = (0..n).map(|_| r.byte()).collect::<Result<_, _>>()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.chunk_x);
        w.int(self.chunk_z);
        w.byte(self.sections.len() as i8);
        for &s in &self.sections {
            w.byte(s);
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(9 + self.sections.len() as i32)
    }
    fn dump(&self) -> String {
        format!("chunk_x={};chunk_z={};sections={:?};", self.chunk_x, self.chunk_z, self.sections)
    }
}

/// 242: `BlockUpdate` (53) with an `i32` y.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockChangeV2 {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block: i32,
    pub metadata: i32,
}

impl Packet for BlockChangeV2 {
    fn id(&self) -> u8 {
        242
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.x = r.int()?;
        self.y = r.int()?;
        self.z = r.int()?;
        self.block = r.ushort()?;
        self.metadata = r.ubyte()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.x);
        w.int(self.y);
        w.int(self.z);
        w.short(self.block as i16);
        w.byte(self.metadata as i8);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(15)
    }
    fn dump(&self) -> String {
        format!("x={};y={};z={};block={};metadata={};", self.x, self.y, self.z, self.block, self.metadata)
    }
}

/// One entry of [`BlocksChangeV2`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColumnChange {
    /// Local x (0..15).
    pub x: u8,
    /// Local z (0..15).
    pub z: u8,
    pub y: i16,
    pub block: u16,
    pub metadata: u8,
}

/// 243: `BlocksUpdate` (52) with an `i16` y: up to 63 changes of one column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlocksChangeV2 {
    pub chunk_x: i32,
    pub chunk_z: i32,
    pub changes: Vec<ColumnChange>,
}

/// More entries than this are sent as whole sections (`BandSections`) instead, as the vanilla packet does at 64.
pub const MAX_COLUMN_CHANGES: usize = 63;

impl Packet for BlocksChangeV2 {
    fn id(&self) -> u8 {
        243
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.chunk_x = r.int()?;
        self.chunk_z = r.int()?;
        let n = r.ushort()? as usize;
        if n > MAX_COLUMN_CHANGES {
            return Err(NetError::Io);
        }
        self.changes.clear();
        for _ in 0..n {
            let xz = r.ubyte()? as u8;
            let y = r.short()?;
            let v = r.ushort()?;
            self.changes.push(ColumnChange { x: xz >> 4, z: xz & 15, y, block: (v >> 4) as u16, metadata: (v & 15) as u8 });
        }
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.chunk_x);
        w.int(self.chunk_z);
        w.short(self.changes.len() as i16);
        for c in &self.changes {
            w.byte((c.x << 4 | c.z & 15) as i8);
            w.short(c.y);
            w.short(((c.block & 4095) << 4 | (c.metadata & 15) as u16) as i16);
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(10 + 5 * self.changes.len() as i32)
    }
    fn dump(&self) -> String {
        format!("chunk_x={};chunk_z={};changes={:?};", self.chunk_x, self.chunk_z, self.changes)
    }
}

/// 244: `PlayerHandAction` (14) with an `i32` y.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DigV2 {
    pub action: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub face: i32,
}

impl Packet for DigV2 {
    fn id(&self) -> u8 {
        244
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.action = r.ubyte()?;
        self.x = r.int()?;
        self.y = r.int()?;
        self.z = r.int()?;
        self.face = r.ubyte()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.byte(self.action as i8);
        w.int(self.x);
        w.int(self.y);
        w.int(self.z);
        w.byte(self.face as i8);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(14)
    }
    fn dump(&self) -> String {
        format!("action={};x={};y={};z={};face={};", self.action, self.x, self.y, self.z, self.face)
    }
}

/// 245: `PlayerUse` (15) with an `i32` y.
#[derive(Clone, Debug, Default)]
pub struct PlaceV2(pub crate::packets::PlayerUse);

impl Packet for PlaceV2 {
    fn id(&self) -> u8 {
        245
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        let p = &mut self.0;
        p.x = r.int()?;
        p.y = r.int()?;
        p.z = r.int()?;
        p.face = r.ubyte()?;
        p.itemInHand = r.item()?;
        p.faceX = r.ubyte()? as f32 / 16.0f32;
        p.faceY = r.ubyte()? as f32 / 16.0f32;
        p.faceZ = r.ubyte()? as f32 / 16.0f32;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        let p = &self.0;
        w.int(p.x);
        w.int(p.y);
        w.int(p.z);
        w.byte(p.face as i8);
        w.item(&p.itemInHand)?;
        w.byte((p.faceX * 16.0f32) as i32 as i8);
        w.byte((p.faceY * 16.0f32) as i32 as i8);
        w.byte((p.faceZ * 16.0f32) as i32 as i8);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        let mut o = Out::new();
        self.write(&mut o)?;
        Ok(o.buf.len() as i32)
    }
    fn dump(&self) -> String {
        self.0.dump()
    }
    fn exact_cursor(&self) -> Option<[f32; 3]> {
        self.0.exact_cursor()
    }
}

/// 246: `PlayerSleep` (17) with an `i32` y.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UseBedV2 {
    pub id: i32,
    pub action: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Packet for UseBedV2 {
    fn id(&self) -> u8 {
        246
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.id = r.int()?;
        self.action = r.byte()? as i32;
        self.x = r.int()?;
        self.y = r.int()?;
        self.z = r.int()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.id);
        w.byte(self.action as i8);
        w.int(self.x);
        w.int(self.y);
        w.int(self.z);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(17)
    }
    fn dump(&self) -> String {
        format!("id={};action={};x={};y={};z={};", self.id, self.action, self.x, self.y, self.z)
    }
}

/// 247: `WorldEvent` (61) with an `i32` y.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EffectV2 {
    pub event: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub data: i32,
    pub global: bool,
}

impl Packet for EffectV2 {
    fn id(&self) -> u8 {
        247
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.event = r.int()?;
        self.x = r.int()?;
        self.y = r.int()?;
        self.z = r.int()?;
        self.data = r.int()?;
        self.global = r.boolean()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.event);
        w.int(self.x);
        w.int(self.y);
        w.int(self.z);
        w.int(self.data);
        w.boolean(self.global);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(21)
    }
    fn dump(&self) -> String {
        format!("event={};x={};y={};z={};data={};global={};", self.event, self.x, self.y, self.z, self.data, self.global)
    }
}

#[cfg(test)]
mod tests;
