//! What the Rust port can load from an imported world, per world. The launcher reads the same chunks the port reads
//! (region files, `Level.Entities`, `Level.TileEntities`, `Level.Sections[].Blocks`) and says which entity kinds, block
//! entities and block ids the port has no loader or behaviour for yet.
//!
//! The lists below mirror the loaders in `mc-core` (`entity_nbt.rs` `read_entity`, `chunk.rs` `read_block_entity`). They
//! are copied rather than imported because the launcher must not change mc-core; when a loader is added there, add it
//! here. What the port does with an entity id it does not know: `read_entity` returns None and the entity is dropped
//! when its chunk loads (so it is gone after the next save). Vanilla 1.6.4 also drops unknown ids, but it knows many
//! more kinds, so the port loses more.

use std::collections::BTreeMap;

use mc_core::nbt::{Nbt, NbtCompound};
use mc_core::region::{MemFile, RegionFile};

use crate::worlds::WorldFiles;

/// Entity ids with a loader in the Rust port.
pub const LOADED_ENTITIES: &[&str] = &[
    "Item", "FallingSand", "XPOrb", "PrimedTnt", "Arrow", "Snowball", "Bat", "Chicken", "Pig", "Cow", "Sheep", "Zombie",
    "Skeleton", "Creeper", "Spider", "Squid",
];

/// Block entity ids with a loader in the Rust port.
pub const LOADED_TILE_ENTITIES: &[&str] = &[
    "Chest", "Trap", "Furnace", "MobSpawner", "Piston", "Dropper", "Sign", "Music", "Skull", "Beacon", "Control",
    "Comparator", "EnchantTable", "EnderChest", "DLDetector", "Airportal", "RecordPlayer", "Hopper", "Cauldron",
];

#[derive(Clone, Debug, Default)]
pub struct RustReport {
    /// Entity id -> count over every chunk.
    pub entities: BTreeMap<String, usize>,
    /// Block entity id -> count.
    pub tile_entities: BTreeMap<String, usize>,
    /// Block ids that occur in the sections (0..=255; the Add nibble is not read).
    pub block_ids: Vec<u8>,
    /// Entities whose loader in the port panics (baby or villager zombies, leashed mobs).
    pub crashing_entities: usize,
    /// Block entities whose loader in the port panics (spawners with SpawnPotentials / SpawnData, falling blocks
    /// with TileEntityData).
    pub crashing_tile_entities: usize,
    /// Chunks that could not be read at all (the port regenerates them, as vanilla does).
    pub unreadable_chunks: usize,
}

impl RustReport {
    /// Human-readable lines for the report, most important first.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        let (loaded, missing): (Vec<_>, Vec<_>) = self.entities.iter().partition(|(id, _)| LOADED_ENTITIES.contains(&id.as_str()));
        if !missing.is_empty() {
            out.push(format!(
                "Entities the Rust port cannot load yet (dropped when their chunk loads, gone after the next save): {}",
                describe(&missing)
            ));
        }
        if !loaded.is_empty() {
            out.push(format!("Entities the Rust port loads: {}", describe(&loaded)));
        }
        if self.crashing_entities > 0 {
            out.push(format!(
                "{} entit(y/ies) use shapes the Rust port panics on when loaded (baby or villager zombies, leashed mobs, falling blocks with tile data)",
                self.crashing_entities
            ));
        }
        let (tiles_ok, tiles_missing): (Vec<_>, Vec<_>) =
            self.tile_entities.iter().partition(|(id, _)| LOADED_TILE_ENTITIES.contains(&id.as_str()));
        if !tiles_missing.is_empty() {
            out.push(format!("Block entities the Rust port cannot load yet: {}", describe(&tiles_missing)));
        }
        if !tiles_ok.is_empty() {
            out.push(format!("Block entities the Rust port loads: {}", describe(&tiles_ok)));
        }
        if self.crashing_tile_entities > 0 {
            out.push(format!(
                "{} block entit(y/ies) use shapes the Rust port panics on when loaded (spawners with SpawnPotentials or SpawnData)",
                self.crashing_tile_entities
            ));
        }
        if !self.block_ids.is_empty() {
            out.push(format!(
                "{} distinct block ids in the world. The port knows every block id, but a block whose behaviour is not \
                 ported (mining, placing, its ticks) panics the first time it is used.",
                self.block_ids.len()
            ));
        }
        if self.unreadable_chunks > 0 {
            out.push(format!("{} chunk(s) cannot be read by the port and are regenerated", self.unreadable_chunks));
        }
        out
    }
}

fn describe(items: &[(&String, &usize)]) -> String {
    items.iter().map(|(id, n)| format!("{id} x{n}")).collect::<Vec<_>>().join(", ")
}

/// Scans every region file of the world.
pub fn scan(files: &WorldFiles) -> RustReport {
    let mut r = RustReport::default();
    let mut blocks = [false; 256];
    for (path, bytes) in &files.files {
        let Some((_, file)) = path.rsplit_once("region/") else { continue };
        if file.contains('/') || !(file.ends_with(".mca") || file.ends_with(".mcr")) {
            continue;
        }
        let Ok(mut region) = RegionFile::open(MemFile::new(bytes.clone()), Box::new(|| 0)) else { continue };
        for z in 0..32 {
            for x in 0..32 {
                if !region.has_chunk(x, z).unwrap_or(false) {
                    continue;
                }
                let root = match region.chunk_stream(x, z).map(|s| s.read_nbt()) {
                    Some(Ok(root)) => root,
                    _ => {
                        r.unreadable_chunks += 1;
                        continue;
                    }
                };
                let Some(Nbt::Compound(level)) = root.compound.get("Level") else {
                    r.unreadable_chunks += 1;
                    continue;
                };
                scan_level(level, &mut r, &mut blocks);
            }
        }
    }
    r.block_ids = (0..256u16).filter(|&i| blocks[i as usize]).map(|i| i as u8).collect();
    r
}

fn scan_level(level: &NbtCompound, r: &mut RustReport, blocks: &mut [bool; 256]) {
    if let Some(list) = level.get_list("Entities") {
        for e in &list.elements {
            let Nbt::Compound(c) = e else { continue };
            let Some(id) = c.get_string("id").map(|s| s.to_string_lossy()) else { continue };
            *r.entities.entry(id.clone()).or_default() += 1;
            let flag = |k: &str| c.get(k).is_some_and(|v| matches!(v, Nbt::Byte(b) if *b != 0));
            let crashes = (id == "Zombie" && (flag("IsBaby") || flag("IsVillager")))
                || flag("Leashed")
                || (id == "FallingSand" && c.contains("TileEntityData"));
            if crashes {
                r.crashing_entities += 1;
            }
        }
    }
    if let Some(list) = level.get_list("TileEntities") {
        for t in &list.elements {
            let Nbt::Compound(c) = t else { continue };
            let Some(id) = c.get_string("id").map(|s| s.to_string_lossy()) else { continue };
            *r.tile_entities.entry(id.clone()).or_default() += 1;
            if id == "MobSpawner" && (c.contains("SpawnPotentials") || c.contains("SpawnData")) {
                r.crashing_tile_entities += 1;
            }
        }
    }
    if let Some(list) = level.get_list("Sections") {
        for s in &list.elements {
            let Nbt::Compound(sc) = s else { continue };
            if let Some(Nbt::ByteArray(ids)) = sc.get("Blocks") {
                for &id in ids {
                    blocks[id as usize] = true;
                }
            }
        }
    }
}
