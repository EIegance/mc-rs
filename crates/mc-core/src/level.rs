//! level.dat: `WorldData(NbtCompound)` and `AlphaWorldStorage.loadData()`, bug-for-bug.
//!
//! `NbtCompound.getX(key)` returns a default when the key is missing and throws `CrashException` when the tag has
//! another type; `loadData` catches every `Exception` (falling back to level.dat_old, then to "no data", which
//! makes the game create a new world) but not `Error`s such as `OutOfMemoryError`, which crash the game.

use crate::nbt::{self, Nbt, NbtCompound, NbtError};
use mc_jvm::JString;

/// A `ClassCastException` inside a typed getter: `CrashException` in the original.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrongType {
    pub key: String,
}

fn get_long(c: &NbtCompound, k: &str) -> Result<i64, WrongType> {
    match c.get(k) {
        None => Ok(0),
        Some(Nbt::Long(v)) => Ok(*v),
        Some(_) => Err(WrongType { key: k.into() }),
    }
}

fn get_int(c: &NbtCompound, k: &str) -> Result<i32, WrongType> {
    match c.get(k) {
        None => Ok(0),
        Some(Nbt::Int(v)) => Ok(*v),
        Some(_) => Err(WrongType { key: k.into() }),
    }
}

fn get_byte(c: &NbtCompound, k: &str) -> Result<i8, WrongType> {
    match c.get(k) {
        None => Ok(0),
        Some(Nbt::Byte(v)) => Ok(*v),
        Some(_) => Err(WrongType { key: k.into() }),
    }
}

fn get_bool(c: &NbtCompound, k: &str) -> Result<bool, WrongType> {
    Ok(get_byte(c, k)? != 0)
}

fn get_string(c: &NbtCompound, k: &str) -> Result<JString, WrongType> {
    match c.get(k) {
        None => Ok(JString::new()),
        Some(Nbt::String(v)) => Ok(v.clone()),
        Some(_) => Err(WrongType { key: k.into() }),
    }
}

/// `getCompound`: a missing key gives a new empty compound.
fn get_compound(c: &NbtCompound, k: &str) -> Result<NbtCompound, WrongType> {
    match c.get(k) {
        None => Ok(NbtCompound::new()),
        Some(Nbt::Compound(v)) => Ok(v.clone()),
        Some(_) => Err(WrongType { key: k.into() }),
    }
}

/// The fields of `net.minecraft.world.WorldData` read from level.dat's `Data` compound.
#[derive(Clone, Debug, Default)]
pub struct LevelData {
    pub seed: i64,
    pub generator_name: Option<JString>,
    pub generator_version: i32,
    pub generator_options: Option<JString>,
    /// Raw `GameType`; `GameMode.byId` maps unknown ids to SURVIVAL.
    pub game_type: i32,
    pub map_features: bool,
    pub spawn: (i32, i32, i32),
    pub time: i64,
    pub day_time: i64,
    pub last_played: i64,
    pub size_on_disk: i64,
    pub level_name: JString,
    pub version: i32,
    pub rain_time: i32,
    pub raining: bool,
    pub thunder_time: i32,
    pub thundering: bool,
    pub hardcore: bool,
    pub initialized: bool,
    pub allow_commands: bool,
    pub player: Option<NbtCompound>,
    pub dimension: i32,
    pub game_rules: Vec<(JString, JString)>,
}

impl LevelData {
    /// `new WorldData(nbt)`, field reads in the original's order.
    pub fn from_nbt(nbt: &NbtCompound) -> Result<Self, WrongType> {
        let mut d = LevelData { seed: get_long(nbt, "RandomSeed")?, ..Default::default() };
        if nbt.contains("generatorName") {
            d.generator_name = Some(get_string(nbt, "generatorName")?);
            // WorldGeneratorType.byKey / getTypeForVersion never throw; only typed reads can.
            let versioned = d.generator_name.as_ref().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("default"));
            if versioned && nbt.contains("generatorVersion") {
                d.generator_version = get_int(nbt, "generatorVersion")?;
            }
            if nbt.contains("generatorOptions") {
                d.generator_options = Some(get_string(nbt, "generatorOptions")?);
            }
        }
        d.game_type = get_int(nbt, "GameType")?;
        d.map_features = if nbt.contains("MapFeatures") { get_bool(nbt, "MapFeatures")? } else { true };
        d.spawn = (get_int(nbt, "SpawnX")?, get_int(nbt, "SpawnY")?, get_int(nbt, "SpawnZ")?);
        d.time = get_long(nbt, "Time")?;
        d.day_time = if nbt.contains("DayTime") { get_long(nbt, "DayTime")? } else { d.time };
        d.last_played = get_long(nbt, "LastPlayed")?;
        d.size_on_disk = get_long(nbt, "SizeOnDisk")?;
        d.level_name = get_string(nbt, "LevelName")?;
        d.version = get_int(nbt, "version")?;
        d.rain_time = get_int(nbt, "rainTime")?;
        d.raining = get_bool(nbt, "raining")?;
        d.thunder_time = get_int(nbt, "thunderTime")?;
        d.thundering = get_bool(nbt, "thundering")?;
        d.hardcore = get_bool(nbt, "hardcore")?;
        d.initialized = if nbt.contains("initialized") { get_bool(nbt, "initialized")? } else { true };
        d.allow_commands =
            if nbt.contains("allowCommands") { get_bool(nbt, "allowCommands")? } else { d.game_type == 1 };
        if nbt.contains("Player") {
            let p = get_compound(nbt, "Player")?;
            d.dimension = get_int(&p, "Dimension")?;
            d.player = Some(p);
        }
        if nbt.contains("GameRules") {
            let rules = get_compound(nbt, "GameRules")?;
            for (k, _) in rules.iter() {
                let key = k.to_string_lossy();
                d.game_rules.push((k.clone(), get_string(&rules, &key)?));
            }
        }
        Ok(d)
    }

    /// `WorldSettings.GameMode.byId`.
    pub fn game_mode_name(&self) -> &'static str {
        match self.game_type {
            1 => "Creative",
            2 => "Adventure",
            _ => "Survival",
        }
    }
}

/// Why one level file could not be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LevelFileError {
    /// An `Exception` (caught by `loadData`): unreadable NBT/GZIP, or a wrongly typed field.
    Exception(String),
    /// An `Error` (not caught): the game crashes.
    Error(String),
}

/// The outcome of `AlphaWorldStorage.loadData()`.
#[derive(Clone, Debug)]
pub enum LevelLoad {
    /// Loaded from level.dat (`from_old == false`) or level.dat_old.
    Loaded { data: Box<LevelData>, from_old: bool, data_missing: bool, primary_error: Option<String> },
    /// Both missing or unusable: `loadData` returns null and the game starts a new world in this folder.
    NewWorld { primary_error: Option<String>, old_error: Option<String> },
    /// An `Error` escaped: the game crashes while loading.
    Crash(String),
}

fn load_one(bytes: &[u8]) -> Result<(LevelData, bool), LevelFileError> {
    let root = nbt::read_compressed(bytes).map_err(|e| match e {
        NbtError::OutOfMemory => LevelFileError::Error(e.java_name()),
        _ => LevelFileError::Exception(e.java_name()),
    })?;
    let data_missing = !root.compound.contains("Data");
    let data = get_compound(&root.compound, "Data")
        .and_then(|d| LevelData::from_nbt(&d))
        .map_err(|w| LevelFileError::Exception(format!("CrashException (\"{}\" has the wrong type)", w.key)))?;
    Ok((data, data_missing))
}

/// `AlphaWorldStorage.loadData()` given the bytes of level.dat and level.dat_old (if present).
pub fn load_level(level_dat: Option<&[u8]>, level_dat_old: Option<&[u8]>) -> LevelLoad {
    let mut primary_error = None;
    if let Some(b) = level_dat {
        match load_one(b) {
            Ok((data, data_missing)) => {
                return LevelLoad::Loaded { data: Box::new(data), from_old: false, data_missing, primary_error: None }
            }
            Err(LevelFileError::Error(e)) => return LevelLoad::Crash(format!("level.dat: {e}")),
            Err(LevelFileError::Exception(e)) => primary_error = Some(e),
        }
    }
    let mut old_error = None;
    if let Some(b) = level_dat_old {
        match load_one(b) {
            Ok((data, data_missing)) => {
                return LevelLoad::Loaded { data: Box::new(data), from_old: true, data_missing, primary_error }
            }
            Err(LevelFileError::Error(e)) => return LevelLoad::Crash(format!("level.dat_old: {e}")),
            Err(LevelFileError::Exception(e)) => old_error = Some(e),
        }
    }
    LevelLoad::NewWorld { primary_error, old_error }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compression::gzip_compress;
    use crate::nbt::NamedCompound;

    fn level(data: Option<NbtCompound>) -> Vec<u8> {
        let mut root = NbtCompound::new();
        if let Some(d) = data {
            root.put("Data", Nbt::Compound(d));
        }
        gzip_compress(&nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap())
    }

    #[test]
    fn falls_back_like_load_data() {
        let mut good = NbtCompound::new();
        good.put("RandomSeed", Nbt::Long(5));
        let mut bad = NbtCompound::new();
        bad.put("RandomSeed", Nbt::Int(5)); // wrong type -> CrashException -> fallback
        let ok = level(Some(good));
        let wrong = level(Some(bad));
        match load_level(Some(&wrong), Some(&ok)) {
            LevelLoad::Loaded { data, from_old: true, primary_error: Some(_), .. } => assert_eq!(data.seed, 5),
            other => panic!("{other:?}"),
        }
        match load_level(Some(b"garbage"), None) {
            LevelLoad::NewWorld { primary_error: Some(_), old_error: None } => {}
            other => panic!("{other:?}"),
        }
        match load_level(Some(&level(None)), None) {
            LevelLoad::Loaded { data, data_missing: true, .. } => assert_eq!(data.seed, 0),
            other => panic!("{other:?}"),
        }
    }
}

/// The world settings a new world's level.dat is written from (`WorldSettings` + what the server sets at start-up).
#[derive(Clone, Debug)]
pub struct NewLevel {
    pub seed: i64,
    /// `WorldGeneratorType.getKey()`: "default", "flat", "largeBiomes", "default_1_1".
    pub generator_name: String,
    pub generator_options: String,
    /// 0 survival, 1 creative, 2 adventure.
    pub game_type: i32,
    pub map_features: bool,
    pub spawn: (i32, i32, i32),
    pub level_name: String,
    pub hardcore: bool,
    pub allow_commands: bool,
    /// `MinecraftServer.getTimeMillis()` at saving.
    pub last_played: i64,
}

/// `GameRules` defaults (a `TreeMap`: written in key order).
const GAME_RULES: [(&str, &str); 9] = [
    ("commandBlockOutput", "true"),
    ("doDaylightCycle", "true"),
    ("doFireTick", "true"),
    ("doMobLoot", "true"),
    ("doMobSpawning", "true"),
    ("doTileDrops", "true"),
    ("keepInventory", "false"),
    ("mobGriefing", "true"),
    ("naturalRegeneration", "true"),
];

impl NewLevel {
    /// `WorldData.writeNbt` for a world that has just been started (spawn area prepared, nothing ticked): time 0,
    /// no weather yet, `initialized` set, default game rules, no player data. The root compound is `{"Data": ...}`.
    pub fn to_nbt(&self) -> NbtCompound {
        let version = if self.generator_name == "default" { 1 } else { 0 };
        let mut d = NbtCompound::new();
        d.put("RandomSeed", Nbt::Long(self.seed));
        d.put("generatorName", Nbt::String(JString::from(self.generator_name.as_str())));
        d.put("generatorVersion", Nbt::Int(version));
        d.put("generatorOptions", Nbt::String(JString::from(self.generator_options.as_str())));
        d.put("GameType", Nbt::Int(self.game_type));
        d.put("MapFeatures", Nbt::Byte(self.map_features as i8));
        d.put("SpawnX", Nbt::Int(self.spawn.0));
        d.put("SpawnY", Nbt::Int(self.spawn.1));
        d.put("SpawnZ", Nbt::Int(self.spawn.2));
        d.put("Time", Nbt::Long(0));
        d.put("DayTime", Nbt::Long(0));
        d.put("SizeOnDisk", Nbt::Long(0));
        d.put("LastPlayed", Nbt::Long(self.last_played));
        d.put("LevelName", Nbt::String(JString::from(self.level_name.as_str())));
        d.put("version", Nbt::Int(19133));
        d.put("rainTime", Nbt::Int(0));
        d.put("raining", Nbt::Byte(0));
        d.put("thunderTime", Nbt::Int(0));
        d.put("thundering", Nbt::Byte(0));
        d.put("hardcore", Nbt::Byte(self.hardcore as i8));
        d.put("allowCommands", Nbt::Byte(self.allow_commands as i8));
        d.put("initialized", Nbt::Byte(1));
        let mut rules = NbtCompound::new();
        for (k, v) in GAME_RULES {
            rules.put(k, Nbt::String(JString::from(v)));
        }
        d.put("GameRules", Nbt::Compound(rules));
        let mut root = NbtCompound::new();
        root.put("Data", Nbt::Compound(d));
        root
    }

    /// The gzip-compressed level.dat file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let raw = nbt::write(&nbt::NamedCompound { name: JString::new(), compound: self.to_nbt() }).expect("level.dat");
        crate::compression::gzip_compress(&raw)
    }
}
