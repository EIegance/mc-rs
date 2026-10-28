//! The biome id registry of a world (`<world>/worldgen/biome_ids.json`): name -> `u8` id. The 23 vanilla biomes keep their ids
//! 0..=22 for ever; custom biomes (the builder, a later phase) get ids from 40 up, and an id once given is never reused
//! (a chunk stores ids, so a registry that forgot one would turn old chunks' biome columns into another biome).

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

/// The vanilla names by id (1.6.4 `Biome.BY_ID`, snake_case).
pub const VANILLA_BIOME_NAMES: [&str; 23] = [
    "ocean",
    "plains",
    "desert",
    "extreme_hills",
    "forest",
    "taiga",
    "swampland",
    "river",
    "hell",
    "sky",
    "frozen_ocean",
    "frozen_river",
    "ice_plains",
    "ice_mountains",
    "mushroom_island",
    "mushroom_island_shore",
    "beach",
    "desert_hills",
    "forest_hills",
    "taiga_hills",
    "extreme_hills_edge",
    "jungle",
    "jungle_hills",
];

/// The first id a custom biome gets (23..=39 stay free for later vanilla-like additions).
pub const FIRST_CUSTOM_BIOME: u8 = 40;
/// The last usable id: 255 is the chunk's "biome not computed yet" marker.
pub const LAST_CUSTOM_BIOME: u8 = 254;

/// The registry file format.
pub const REGISTRY_FORMAT: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiomeRegistry {
    by_name: BTreeMap<String, u8>,
}

impl Default for BiomeRegistry {
    fn default() -> Self {
        Self::vanilla()
    }
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b':' | b'-'))
}

impl BiomeRegistry {
    /// Only the vanilla biomes.
    pub fn vanilla() -> Self {
        Self { by_name: VANILLA_BIOME_NAMES.iter().enumerate().map(|(i, n)| (n.to_string(), i as u8)).collect() }
    }

    pub fn id(&self, name: &str) -> Option<u8> {
        self.by_name.get(name).copied()
    }

    pub fn name(&self, id: u8) -> Option<&str> {
        self.by_name.iter().find(|(_, &i)| i == id).map(|(n, _)| n.as_str())
    }

    /// Every (name, id), by name.
    pub fn entries(&self) -> impl Iterator<Item = (&str, u8)> {
        self.by_name.iter().map(|(n, &i)| (n.as_str(), i))
    }

    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// The custom ids (>= 40), for the config validator's `Context::custom_biomes`.
    pub fn custom_ids(&self) -> BTreeSet<i32> {
        self.by_name.values().filter(|&&i| i >= FIRST_CUSTOM_BIOME).map(|&i| i as i32).collect()
    }

    /// The id of `name`, giving it the lowest free id from 40 up when it is new.
    pub fn register(&mut self, name: &str) -> Result<u8, String> {
        if !valid_name(name) {
            return Err(format!("biome name \"{name}\": use 1 to 64 characters of a-z 0-9 _ . : -"));
        }
        if let Some(id) = self.id(name) {
            return Ok(id);
        }
        let used: BTreeSet<u8> = self.by_name.values().copied().collect();
        let id = (FIRST_CUSTOM_BIOME..=LAST_CUSTOM_BIOME).find(|i| !used.contains(i)).ok_or("the biome id registry is full (215 custom biomes)")?;
        self.by_name.insert(name.to_string(), id);
        Ok(id)
    }

    /// Make sure `name` has exactly the id `id` (a band biome's id comes from its config, WG-E1): registers it when the name and the id are both
    /// new; an error when the name has another id or the id belongs to another name.
    pub fn ensure(&mut self, name: &str, id: u8) -> Result<(), String> {
        if !valid_name(name) {
            return Err(format!("biome name \"{name}\": use 1 to 64 characters of a-z 0-9 _ . : -"));
        }
        if !(FIRST_CUSTOM_BIOME..=LAST_CUSTOM_BIOME).contains(&id) {
            return Err(format!("biome \"{name}\": the id {id} is outside {FIRST_CUSTOM_BIOME}..={LAST_CUSTOM_BIOME}"));
        }
        match self.id(name) {
            Some(have) if have == id => Ok(()),
            Some(have) => Err(format!("biome \"{name}\" has the id {have} in this world's biome_ids.json, the config says {id}")),
            None => {
                if let Some(other) = self.name(id) {
                    return Err(format!("the id {id} belongs to the biome \"{other}\" in this world's biome_ids.json, not \"{name}\""));
                }
                self.by_name.insert(name.to_string(), id);
                Ok(())
            }
        }
    }

    /// `{"format": 1, "biomes": {name: id, ...}}`, names sorted.
    pub fn to_json(&self) -> String {
        let biomes: serde_json::Map<String, Value> = self.by_name.iter().map(|(n, &i)| (n.clone(), Value::from(i))).collect();
        let mut text = serde_json::to_string_pretty(&json!({ "format": REGISTRY_FORMAT, "biomes": biomes })).expect("a registry serialises");
        text.push('\n');
        text
    }

    /// Parse and check: the vanilla names keep their ids, custom ids are 40..=254 and unique, names are well formed.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("biome_ids.json: not valid JSON: {e}"))?;
        let format = v.get("format").and_then(Value::as_u64).ok_or("biome_ids.json: \"format\" is missing")?;
        if format > REGISTRY_FORMAT as u64 {
            return Err(format!("biome_ids.json: format {format} is newer than this game understands ({REGISTRY_FORMAT})"));
        }
        let biomes = v.get("biomes").and_then(Value::as_object).ok_or("biome_ids.json: \"biomes\" must be an object")?;
        let mut by_name = BTreeMap::new();
        let mut ids = BTreeSet::new();
        for (name, id) in biomes {
            if !valid_name(name) {
                return Err(format!("biome_ids.json: biome name \"{name}\" is not valid"));
            }
            let id = id.as_u64().filter(|&i| i <= LAST_CUSTOM_BIOME as u64).ok_or_else(|| format!("biome_ids.json: \"{name}\": the id must be 0 to 254"))? as u8;
            if !ids.insert(id) {
                return Err(format!("biome_ids.json: the id {id} is used twice"));
            }
            let vanilla = VANILLA_BIOME_NAMES.iter().position(|n| n == name);
            match (vanilla, id) {
                (Some(v), id) if v as u8 != id => return Err(format!("biome_ids.json: vanilla biome \"{name}\" must keep id {v}")),
                (None, id) if id < FIRST_CUSTOM_BIOME => {
                    return Err(format!("biome_ids.json: \"{name}\": custom biomes use ids from {FIRST_CUSTOM_BIOME}"));
                }
                _ => {}
            }
            by_name.insert(name.clone(), id);
        }
        for (i, n) in VANILLA_BIOME_NAMES.iter().enumerate() {
            if by_name.get(*n) != Some(&(i as u8)) {
                return Err(format!("biome_ids.json: vanilla biome \"{n}\" (id {i}) is missing"));
            }
        }
        Ok(Self { by_name })
    }
}
