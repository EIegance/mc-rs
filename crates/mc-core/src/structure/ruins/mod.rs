//! The game's built-in ruins (STRUCTURES-1, `docs/extensions/worldgen/STRUCTURES-1.md`): small 1.6.4-style finds, as data. Each ruin is a
//! text schematic (`data/<name>.txt`: a palette and layers of characters) and a structure definition (`data/<name>.json`, the same JSON as a
//! content pack's `structures/<name>.json`), placed by the custom structure engine (`super::custom`) with its decay (`super::decay`).
//!
//! * **Surface ruins** join the world's custom structures as standalone structures on their grids when the `surface-ruins` setting is on
//!   ([`with_surface_ruins`]); off, the set is the packs' alone (vanilla without packs).
//! * **Deep ruins** are a stage of the deep band's generator (`deep_gen`, `DeepConfig::ruins`): [`deep_overlay`] is a pure function of the
//!   world seed and the chunk, drawn for the chunk and its eight neighbours so a ruin that crosses a border agrees on both sides.
//!
//! Text schematic format: `//` lines are comments; `palette` starts the palette (`CHAR = ID[:META] [chest | spawner MOB]`, `.` is always
//! air and `_` the void block [`VOID`]); each `layer` line starts the next layer up, its rows are the z lines (north = the first row), the
//! characters the x cells. A chest tile is a `Chest` block entity (empty: the definition's `loot_table` fills it), a spawner a `MobSpawner`.

use std::sync::{Arc, OnceLock};

use mc_content::structures::StructureDef;

use super::custom::{self, Cell, CustomStructures, PreparedStructure};
use super::decay;
use crate::nbt::{Nbt, NbtCompound, NbtList};
use crate::schematic::{self, Schematic};

/// The block id that stands for "clear to air" in the ruins' schematics (block 36, the piston extension: never part of a ruin).
pub const VOID: u16 = 36;

const SURFACE: &[(&str, &str, &str)] = &[
    ("sunken_courtyard", include_str!("data/sunken_courtyard.json"), include_str!("data/sunken_courtyard.txt")),
    ("watchtower", include_str!("data/watchtower.json"), include_str!("data/watchtower.txt")),
    ("overgrown_well", include_str!("data/overgrown_well.json"), include_str!("data/overgrown_well.txt")),
    ("pillar_ring", include_str!("data/pillar_ring.json"), include_str!("data/pillar_ring.txt")),
];

const DEEP: &[(&str, &str, &str)] = &[
    ("miners_camp", include_str!("data/miners_camp.json"), include_str!("data/miners_camp.txt")),
    ("deep_crypt", include_str!("data/deep_crypt.json"), include_str!("data/deep_crypt.txt")),
    ("flooded_shrine", include_str!("data/flooded_shrine.json"), include_str!("data/flooded_shrine.txt")),
    ("library_alcove", include_str!("data/library_alcove.json"), include_str!("data/library_alcove.txt")),
];

/// The widest a deep ruin may be: it is drawn for the chunk and its eight neighbours, centred in its own chunk.
pub const MAX_DEEP_SIDE: usize = 32;

/// Parse a text schematic.
pub fn parse_text(text: &str) -> Result<Schematic, String> {
    #[derive(Clone)]
    struct Entry {
        id: u16,
        meta: u8,
        tile: Option<String>,
    }
    let mut palette: Vec<(char, Entry)> = vec![('.', Entry { id: 0, meta: 0, tile: None }), ('_', Entry { id: VOID, meta: 0, tile: None })];
    let mut layers: Vec<Vec<String>> = Vec::new();
    let mut in_palette = false;
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim_end();
        if line.trim().is_empty() || line.trim_start().starts_with("//") {
            continue;
        }
        let lineno = n + 1;
        if line.trim() == "palette" {
            in_palette = true;
            continue;
        }
        if line.trim() == "layer" {
            in_palette = false;
            layers.push(Vec::new());
            continue;
        }
        if in_palette {
            let (ch, rest) = line.trim().split_once('=').ok_or_else(|| format!("line {lineno}: a palette line is CHAR = ID[:META] [chest | spawner MOB]"))?;
            let ch = ch.trim();
            if ch.chars().count() != 1 {
                return Err(format!("line {lineno}: the palette character must be one character"));
            }
            let ch = ch.chars().next().unwrap();
            let mut words = rest.split_whitespace();
            let block = words.next().ok_or_else(|| format!("line {lineno}: no block id"))?;
            let (id, meta) = match block.split_once(':') {
                Some((i, m)) => (i.parse::<u16>().map_err(|_| format!("line {lineno}: bad block id {i}"))?, m.parse::<u8>().map_err(|_| format!("line {lineno}: bad metadata {m}"))?),
                None => (block.parse::<u16>().map_err(|_| format!("line {lineno}: bad block id {block}"))?, 0),
            };
            if id > 255 || meta > 15 {
                return Err(format!("line {lineno}: block ids are 0 to 255, metadata 0 to 15"));
            }
            let tile = match words.next() {
                None => None,
                Some("chest") => Some("Chest".to_string()),
                Some("spawner") => Some(format!("MobSpawner {}", words.next().ok_or_else(|| format!("line {lineno}: spawner needs a mob name"))?)),
                Some(w) => return Err(format!("line {lineno}: unknown word {w}")),
            };
            palette.retain(|(c, _)| *c != ch);
            palette.push((ch, Entry { id, meta, tile }));
            continue;
        }
        match layers.last_mut() {
            Some(l) => l.push(line.to_string()),
            None => return Err(format!("line {lineno}: a row before the first layer")),
        }
    }
    let height = layers.len();
    let length = layers.first().map_or(0, |l| l.len());
    let width = layers.first().and_then(|l| l.first()).map_or(0, |r| r.chars().count());
    if height == 0 || length == 0 || width == 0 {
        return Err("the schematic is empty".into());
    }
    let mut s = Schematic::new(width, height, length);
    for (y, layer) in layers.iter().enumerate() {
        if layer.len() != length {
            return Err(format!("layer {y} has {} rows, the first {length}", layer.len()));
        }
        for (z, row) in layer.iter().enumerate() {
            if row.chars().count() != width {
                return Err(format!("layer {y} row {z} has {} cells, the first row {width}", row.chars().count()));
            }
            for (x, ch) in row.chars().enumerate() {
                let e = palette.iter().find(|(c, _)| *c == ch).map(|(_, e)| e.clone()).ok_or_else(|| format!("layer {y} row {z}: '{ch}' is not in the palette"))?;
                s.set(x, y, z, e.id, e.meta);
                if let Some(t) = e.tile {
                    let mut c = NbtCompound::new();
                    let (kind, arg) = t.split_once(' ').unwrap_or((t.as_str(), ""));
                    c.put("id", Nbt::String(mc_jvm::JString::from(kind)));
                    if kind == "MobSpawner" {
                        c.put("EntityId", Nbt::String(mc_jvm::JString::from(arg)));
                        c.put("Delay", Nbt::Short(20));
                    } else {
                        c.put("Items", Nbt::List(NbtList::new()));
                    }
                    schematic::set_tile_pos(&mut c, x, y, z);
                    s.tile_entities.push(c);
                }
            }
        }
    }
    Ok(s)
}

fn build(list: &[(&str, &str, &str)]) -> Vec<Arc<PreparedStructure>> {
    let mut out = Vec::new();
    for (name, json, text) in list {
        let def = StructureDef::parse(json.as_bytes()).unwrap_or_else(|e| panic!("built-in ruin {name}.json: {e}"));
        let schem = parse_text(text).unwrap_or_else(|e| panic!("built-in ruin {name}.txt: {e}"));
        let ps = PreparedStructure::new(&format!("builtin:{name}"), &def, &schem).unwrap_or_else(|e| panic!("built-in ruin {name}: {e}"));
        out.push(Arc::new(ps));
    }
    out
}

/// The surface ruins, prepared once.
pub fn surface_set() -> &'static [Arc<PreparedStructure>] {
    static SET: OnceLock<Vec<Arc<PreparedStructure>>> = OnceLock::new();
    SET.get_or_init(|| build(SURFACE))
}

/// The deep ruins, prepared once.
pub fn deep_set() -> &'static [Arc<PreparedStructure>] {
    static SET: OnceLock<Vec<Arc<PreparedStructure>>> = OnceLock::new();
    SET.get_or_init(|| build(DEEP))
}

/// Whether `key` is one of the built-in surface ruins.
pub fn is_surface_key(key: &str) -> bool {
    surface_set().iter().any(|p| p.key == key)
}

/// Studio audit C: the biomes whose decorator row sets `surface_ruins` (id, may start), a vanilla row before a custom biome's own (as
/// `GenConfig::decorator` looks them up). Empty = the ruins' own biome lists everywhere.
pub fn surface_ruin_biomes(cfg: &crate::gen_config::GenConfig) -> Vec<(i32, bool)> {
    let mut out: Vec<(i32, bool)> = cfg.decorators.iter().filter_map(|d| Some((d.biome, d.surface_ruins?))).collect();
    for b in &cfg.band_biomes {
        if let Some(may) = b.decorator.surface_ruins {
            if !cfg.decorators.iter().any(|d| d.biome == b.id) {
                out.push((b.id, may));
            }
        }
    }
    out
}

/// The world's custom structures with the surface ruins added when `on` (`None` stays `None` when off: vanilla).
pub fn with_surface_ruins(cs: Option<Arc<CustomStructures>>, on: bool) -> Option<Arc<CustomStructures>> {
    if !on {
        return cs;
    }
    Some(Arc::new(CustomStructures::with_more(cs.as_deref(), surface_set())))
}

// ------------------------------------------------------------------------------------------------------------------------------ the deep

const SALT_DEEP: u64 = 0xDEE9_0001;
/// Rows of the deep band (y + 128).
const ROWS: i32 = 128;
/// A deep ruin keeps this many rows from the band's bottom and top (the floor bedrock, the bedrock ceiling's reach).
const MARGIN_LOW: i32 = 8;
const MARGIN_HIGH: i32 = 6;

/// A block entity of a deep ruin, in world coordinates.
#[derive(Clone, Debug)]
pub struct DeepTile {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub nbt: Vec<u8>,
    pub loot: String,
}

/// What the deep ruins put into one chunk: cells as `(x, row, z, id, meta)` (x, z in the chunk, row = y + 128) and the block entities.
#[derive(Clone, Debug, Default)]
pub struct DeepOverlay {
    pub cells: Vec<(u8, u8, u8, u16, u8)>,
    pub tiles: Vec<DeepTile>,
}

/// The deep ruin that starts in chunk (cx, cz), if any: the structure, its facing, and the corner of its box (world x, row, world z).
pub type DeepStart = (&'static Arc<PreparedStructure>, u8, (i32, i32, i32));

pub fn deep_start(seed: i64, cx: i32, cz: i32) -> Option<DeepStart> {
    let h = decay::hash(seed, SALT_DEEP, cx, 0, cz);
    let u = decay::unit(h);
    let mut acc = 0.0;
    let ps = deep_set().iter().find(|p| {
        acc += p.def.standalone.chance;
        u < acc
    })?;
    let rot = ((h >> 8) & 3) as u8;
    let v = ps.variant(rot, false);
    let (w, hgt, l) = (v.width as i32, v.height as i32, v.length as i32);
    let s = &ps.def.standalone;
    let lo = s.y_min.max(MARGIN_LOW);
    let hi = s.y_max.min(ROWS - MARGIN_HIGH - hgt);
    if hi < lo {
        return None;
    }
    let row = lo + ((h >> 16) % (hi - lo + 1) as u64) as i32;
    Some((ps, rot, (cx * 16 + 8 - w / 2, row, cz * 16 + 8 - l / 2)))
}

/// The cells and tiles of the deep ruins in chunk (cx, cz): the starts of the chunk and its eight neighbours, clipped to the chunk.
pub fn deep_overlay(seed: i64, cx: i32, cz: i32) -> DeepOverlay {
    let mut out = DeepOverlay::default();
    let (bx, bz) = (cx * 16, cz * 16);
    for ncx in cx - 1..=cx + 1 {
        for ncz in cz - 1..=cz + 1 {
            let Some((ps, rot, (ox, orow, oz))) = deep_start(seed, ncx, ncz) else { continue };
            let v = ps.variant(rot, false);
            let (w, h, l) = (v.width as i32, v.height as i32, v.length as i32);
            let (x0, x1) = ((bx - ox).max(0), (bx + 15 - ox).min(w - 1));
            let (z0, z1) = ((bz - oz).max(0), (bz + 15 - oz).min(l - 1));
            if x0 > x1 || z0 > z1 {
                continue;
            }
            let origin = (ox, orow - ROWS, oz);
            for y in 0..h {
                let row = orow + y;
                if !(0..ROWS).contains(&row) {
                    continue;
                }
                for z in z0..=z1 {
                    for x in x0..=x1 {
                        let (lx, lz) = ((ox + x - bx) as u8, (oz + z - bz) as u8);
                        match custom::cell(ps, v, seed, origin, (x as usize, y as usize, z as usize)) {
                            Cell::Keep | Cell::Vine(_) => {}
                            Cell::Air => out.cells.push((lx, row as u8, lz, 0, 0)),
                            Cell::Block(id, meta) => out.cells.push((lx, row as u8, lz, id, meta)),
                        }
                    }
                }
            }
            for t in &v.tiles {
                let (wx, wy, wz) = (ox + t.x as i32, orow + t.y as i32 - ROWS, oz + t.z as i32);
                if wx >> 4 == cx && wz >> 4 == cz && (0..ROWS).contains(&(orow + t.y as i32)) {
                    out.tiles.push(DeepTile { x: wx, y: wy, z: wz, nbt: t.nbt.clone(), loot: ps.def.loot_table.clone() });
                }
            }
        }
    }
    out
}

/// Whether the deep ruins put anything into chunk (cx, cz) (a cheap check: the nine starts).
pub fn deep_touches(seed: i64, cx: i32, cz: i32) -> bool {
    (cx - 1..=cx + 1).any(|ncx| (cz - 1..=cz + 1).any(|ncz| deep_start(seed, ncx, ncz).is_some()))
}

/// The sum of the deep ruins' per-chunk chances: a chunk starts a ruin with this chance.
pub fn deep_chance() -> f64 {
    deep_set().iter().map(|p| p.def.standalone.chance).sum()
}

#[cfg(test)]
mod tests;
