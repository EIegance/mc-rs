//! `MCRS|Biomes` (WG-E2, vertical biomes on the client): the plugin channel (packet 250, extension, not a vanilla one) on which a Rust
//! server tells a Rust client about the **band biomes** of its world (`docs/extensions/worldgen/PLAN.md` section 4) and sends it the
//! per-section biome palettes of the columns it sees.
//!
//! Same convention as the other `MCRS|` channels: the client lists the channel in its `REGISTER` message; a server whose world has no
//! band biomes sends nothing at all (not one byte), and a vanilla client or server never sees the channel.
//!
//! * server -> client `Defs`: `[VERSION][1][count]` then per biome `[id u8][name][title][temperature f32][rainfall f32][flags u8]
//!   [grass u32][foliage u32][water u32][sky u32][fog u32]` (strings: `u8` length + UTF-8, at most [`MAX_TEXT`] bytes; flags bit 0 snowy,
//!   bit 1 rainy; colours `0xRRGGBB`). Sent once per world before any `Cells`; it replaces the client's list.
//! * server -> client `Cells`: `[VERSION][2][chunk_x i32][chunk_z i32][count u8]` then per section `[section index i8][64 cell ids]`
//!   (`255` = "the column's biome"): only for a column that has cells, so a column without them costs nothing.
//!
//! A payload of an unknown VERSION or kind, a truncated one, or one with a value out of range is ignored by the client (it then reads
//! the column biome everywhere, as a world without bands does).

/// The channel's name (at most 20 characters, the limit of packet 250's channel string).
pub const CHANNEL: &str = "MCRS|Biomes";
/// The payload format.
pub const VERSION: u8 = 2;
/// A payload over this is refused before it is looked at.
pub const MAX_PAYLOAD: usize = 16 * 1024;
/// The longest name / title in bytes.
pub const MAX_TEXT: usize = 48;
/// Most biomes in a `Defs` payload (a definition is at most ~120 bytes: 64 of them fit in [`MAX_PAYLOAD`]).
pub const MAX_DEFS: usize = 64;
/// Most sections in a `Cells` payload (the deepest and tallest world has 40).
pub const MAX_SECTIONS: usize = 40;
/// "This cell is the column's biome" in a section's palette.
pub const NO_CELL: u8 = 255;

const KIND_DEFS: u8 = 1;
const KIND_CELLS: u8 = 2;

/// Whether a `REGISTER` message lists this channel (NUL separated names).
pub fn registers(data: &[u8]) -> bool {
    data.len() <= MAX_PAYLOAD && data.split(|b| *b == 0).any(|name| name == CHANNEL.as_bytes())
}

/// One band biome as the client needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct BandDef {
    pub id: u8,
    pub name: String,
    pub title: String,
    pub temperature: f32,
    pub rainfall: f32,
    pub snowy: bool,
    pub rainy: bool,
    pub grass: u32,
    pub foliage: u32,
    pub water: u32,
    pub sky: u32,
    /// The fog's base colour (WG-F4; the sky's when the config has none).
    pub fog: u32,
}

/// A decoded payload.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Defs(Vec<BandDef>),
    Cells { chunk_x: i32, chunk_z: i32, sections: Vec<(i32, [u8; 64])> },
}

fn put_text(out: &mut Vec<u8>, s: &str) {
    let mut n = s.len().min(MAX_TEXT);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    out.push(n as u8);
    out.extend_from_slice(&s.as_bytes()[..n]);
}

/// The `Defs` payload of the first [`MAX_DEFS`] biomes.
pub fn encode_defs(defs: &[BandDef]) -> Vec<u8> {
    let defs = &defs[..defs.len().min(MAX_DEFS)];
    let mut out = vec![VERSION, KIND_DEFS, defs.len() as u8];
    for d in defs {
        out.push(d.id);
        put_text(&mut out, &d.name);
        put_text(&mut out, &d.title);
        out.extend_from_slice(&d.temperature.to_be_bytes());
        out.extend_from_slice(&d.rainfall.to_be_bytes());
        out.push(u8::from(d.snowy) | u8::from(d.rainy) << 1);
        for c in [d.grass, d.foliage, d.water, d.sky, d.fog] {
            out.extend_from_slice(&c.to_be_bytes());
        }
    }
    out
}

/// The `Cells` payload of one column: `sections` is (section index, 64 cell ids), sections that hold no band cell left out by the caller.
pub fn encode_cells(chunk_x: i32, chunk_z: i32, sections: &[(i32, &[u8; 64])]) -> Vec<u8> {
    let sections = &sections[..sections.len().min(MAX_SECTIONS)];
    let mut out = vec![VERSION, KIND_CELLS];
    out.extend_from_slice(&chunk_x.to_be_bytes());
    out.extend_from_slice(&chunk_z.to_be_bytes());
    out.push(sections.len() as u8);
    for (sy, cells) in sections {
        out.push(*sy as i8 as u8);
        out.extend_from_slice(&cells[..]);
    }
    out
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = (self.0.get(..n)?, self.0.get(n..)?);
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits).filter(|f| f.is_finite())
    }
    fn text(&mut self) -> Option<String> {
        let n = self.u8()? as usize;
        if n > MAX_TEXT {
            return None;
        }
        String::from_utf8(self.take(n)?.to_vec()).ok()
    }
}

/// Decode a payload; `None` for anything malformed (length, VERSION, kind, counts, text, colours above `0xFFFFFF`).
pub fn decode(data: &[u8]) -> Option<Message> {
    if data.len() > MAX_PAYLOAD {
        return None;
    }
    let mut r = Reader(data);
    if r.u8()? != VERSION {
        return None;
    }
    match r.u8()? {
        KIND_DEFS => {
            let n = r.u8()? as usize;
            if n > MAX_DEFS {
                return None;
            }
            let mut defs = Vec::with_capacity(n);
            for _ in 0..n {
                let id = r.u8()?;
                let name = r.text()?;
                let title = r.text()?;
                let (temperature, rainfall) = (r.f32()?, r.f32()?);
                let flags = r.u8()?;
                let (grass, foliage, water, sky, fog) = (r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?);
                if [grass, foliage, water, sky, fog].iter().any(|&c| c > 0xFF_FFFF) || flags > 3 {
                    return None;
                }
                defs.push(BandDef { id, name, title, temperature, rainfall, snowy: flags & 1 != 0, rainy: flags & 2 != 0, grass, foliage, water, sky, fog });
            }
            r.0.is_empty().then_some(Message::Defs(defs))
        }
        KIND_CELLS => {
            let (chunk_x, chunk_z) = (r.u32()? as i32, r.u32()? as i32);
            let n = r.u8()? as usize;
            if n > MAX_SECTIONS {
                return None;
            }
            let mut sections = Vec::with_capacity(n);
            for _ in 0..n {
                let sy = r.u8()? as i8 as i32;
                let cells = <[u8; 64]>::try_from(r.take(64)?).ok()?;
                sections.push((sy, cells));
            }
            r.0.is_empty().then_some(Message::Cells { chunk_x, chunk_z, sections })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(id: u8) -> BandDef {
        BandDef {
            id,
            name: "frozen_peaks".into(),
            title: "Frozen Peaks".into(),
            temperature: 0.0,
            rainfall: 0.3,
            snowy: true,
            rainy: false,
            grass: 0x80B497,
            foliage: 0x60A17B,
            water: 0x3938C9,
            sky: 0xC8D8F0,
            fog: 0xB0C8E8,
        }
    }

    #[test]
    fn the_definitions_round_trip() {
        let defs = vec![def(41), BandDef { id: 40, name: "deep".into(), title: "Deep Caverns".into(), snowy: false, rainy: true, ..def(40) }];
        assert_eq!(decode(&encode_defs(&defs)), Some(Message::Defs(defs)));
        assert_eq!(decode(&encode_defs(&[])), Some(Message::Defs(Vec::new())));
    }

    #[test]
    fn the_cells_round_trip_with_signed_section_indices() {
        let (a, b) = ([40u8; 64], [NO_CELL; 64]);
        let bytes = encode_cells(-7, 12, &[(-8, &a), (3, &b), (16, &a)]);
        assert_eq!(decode(&bytes), Some(Message::Cells { chunk_x: -7, chunk_z: 12, sections: vec![(-8, a), (3, b), (16, a)] }));
    }

    #[test]
    fn malformed_payloads_are_ignored() {
        let good = encode_defs(&[def(41)]);
        assert!(decode(&good).is_some());
        assert_eq!(decode(&good[..good.len() - 1]), None, "truncated");
        let mut long = good.clone();
        long.push(0);
        assert_eq!(decode(&long), None, "trailing bytes");
        let mut v = good.clone();
        v[0] = VERSION + 1;
        assert_eq!(decode(&v), None, "unknown version");
        let mut k = good;
        k[1] = 9;
        assert_eq!(decode(&k), None, "unknown kind");
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[VERSION, KIND_DEFS, 200]), None, "too many definitions");
        assert_eq!(decode(&[VERSION, KIND_CELLS, 0, 0, 0, 1, 0, 0, 0, 2, 99]), None, "too many sections");
        let mut bad_colour = encode_defs(&[BandDef { sky: 0, ..def(41) }]);
        let n = bad_colour.len();
        bad_colour[n - 4] = 0xFF;
        assert_eq!(decode(&bad_colour), None, "a colour over 24 bits");
        let nan = f32::NAN.to_bits().to_be_bytes();
        let mut bad_t = encode_defs(&[def(41)]);
        let at = 3 + 1 + 1 + "frozen_peaks".len() + 1 + "Frozen Peaks".len();
        bad_t[at..at + 4].copy_from_slice(&nan);
        assert_eq!(decode(&bad_t), None, "a NaN temperature");
    }

    #[test]
    fn long_text_is_cut_on_a_character_boundary_and_a_register_lists_the_channel() {
        let d = BandDef { title: "é".repeat(40), ..def(41) };
        match decode(&encode_defs(&[d])) {
            Some(Message::Defs(v)) => assert_eq!(v[0].title.len(), 48),
            other => panic!("{other:?}"),
        }
        assert!(registers(b"MCRS|Skin\0MCRS|Biomes\0MCRS|Ext"));
        assert!(!registers(b"MCRS|Biomes2"));
        assert!(CHANNEL.len() <= 20);
    }
}
