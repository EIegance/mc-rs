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

    /// The key `new WorldData(nbt)` ends up with for `generatorType` (`WorldGeneratorType.getKey()`): no `generatorName` tag, or
    /// a name `byKey` does not know, is "default"; "default" read with `generatorVersion` 0 (or none) is "default_1_1" (its
    /// terrain is the 1.1 generator's). `byKey` ignores case; the key is the registered spelling.
    pub fn generator_key(&self) -> &'static str {
        let Some(name) = &self.generator_name else { return "default" };
        match name.to_string_lossy().to_ascii_lowercase().as_str() {
            "default" if self.generator_version == 0 => "default_1_1",
            "default" => "default",
            "flat" => "flat",
            "largebiomes" => "largeBiomes",
            "default_1_1" => "default_1_1",
            _ => "default",
        }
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

/// WORLD-STAMP: the `level.dat` `Data` tag with the version of the build that saved the world (`mc_update::build_stamp::TAG_VERSION`).
pub const BUILD_TAG: &str = "mcrsBuild";
/// WORLD-STAMP: the tag with that build's commit.
pub const BUILD_COMMIT_TAG: &str = "mcrsBuildCommit";

/// Puts the build stamp into a `Data` compound (harmless to a build that does not know the tags: `WorldData` reads by key).
pub fn put_build_stamp(data: &mut NbtCompound, version: &str, commit: &str) {
    data.put(BUILD_TAG, Nbt::String(JString::from(version)));
    data.put(BUILD_COMMIT_TAG, Nbt::String(JString::from(commit)));
}

/// The `(version, commit)` stamp of a level.dat file's bytes (gzip), or None: no file content, no `Data`, no tag, a tag of another type.
/// Never an error: a world whose level.dat cannot be read is the loader's problem, not the warning's.
pub fn read_build_stamp(level_dat: &[u8]) -> Option<(String, String)> {
    let root = nbt::read_compressed(level_dat).ok()?;
    let data = root.compound.get_compound("Data")?;
    let text = |k: &str| match data.get(k) {
        Some(Nbt::String(s)) => Some(s.to_string_lossy()),
        _ => None,
    };
    let version = text(BUILD_TAG)?;
    Some((version, text(BUILD_COMMIT_TAG).unwrap_or_default()))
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
    /// `WorldData.sizeOnDisk` (0 for a new world; the original never sets it: a loaded world writes back what it read).
    /// (`version` is not a setting: `AnvilWorldStorage.saveData` sets 19133 on every save.)
    pub size_on_disk: i64,
}

/// `GameRules` defaults (a `TreeMap`: written in key order). `announceSleep` (ours) is not written until set: see `game_rules.rs`.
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
    /// What `WorldData` holds after `AlphaWorldStorage.loadData()` and `World.<init>` for a world read from level.dat, as
    /// `writeNbt` writes it back: `name` is `data.setName(name)` (the name the server was given), `game_type` the default game mode
    /// (a dedicated server sets it from `server.properties` after the load). The seed, generator (see
    /// [`LevelData::generator_key`]), options, structures flag, spawn, hardcore, commands flag and `SizeOnDisk` are the file's
    /// (`version` is always 19133: `AnvilWorldStorage.saveData`). Nothing else of the file survives a save: the original writes a fixed list of tags - no `Player` compound (a
    /// dedicated server saves with no single-player data), no tag it does not know - and `LastPlayed` is the clock then.
    pub fn from_loaded(data: &LevelData, name: &str, game_type: i32) -> Self {
        NewLevel {
            seed: data.seed,
            generator_name: data.generator_key().to_string(),
            generator_options: data.generator_options.as_ref().map(|o| o.to_string_lossy()).unwrap_or_default(),
            game_type,
            map_features: data.map_features,
            spawn: data.spawn,
            level_name: name.to_string(),
            hardcore: data.hardcore,
            allow_commands: data.allow_commands,
            last_played: 0,
            size_on_disk: data.size_on_disk,
        }
    }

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
        d.put("SizeOnDisk", Nbt::Long(self.size_on_disk));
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

#[cfg(test)]
mod resave {
    //! A level.dat loaded and written again: `WorldData(NbtCompound)` then `writeNbt` (see [`NewLevel::from_loaded`]).
    use super::*;

    fn s(v: &str) -> Nbt {
        Nbt::String(JString::from(v))
    }

    /// `Nbt` has no `PartialEq`: compare what it prints.
    fn show(v: Option<&Nbt>) -> String {
        format!("{v:?}")
    }

    /// A level.dat `Data` compound with values a fresh world does not have, a `Player` compound and a tag nobody knows.
    fn old_world() -> NbtCompound {
        let mut d = NbtCompound::new();
        d.put("RandomSeed", Nbt::Long(-1234567890123));
        d.put("generatorName", s("largeBiomes"));
        d.put("generatorVersion", Nbt::Int(0));
        d.put("generatorOptions", s("3;minecraft:bedrock"));
        d.put("GameType", Nbt::Int(2));
        d.put("MapFeatures", Nbt::Byte(0));
        d.put("SpawnX", Nbt::Int(-33));
        d.put("SpawnY", Nbt::Int(70));
        d.put("SpawnZ", Nbt::Int(15));
        d.put("Time", Nbt::Long(123456));
        d.put("DayTime", Nbt::Long(5000));
        d.put("SizeOnDisk", Nbt::Long(987654321));
        d.put("LastPlayed", Nbt::Long(1_600_000_000_000));
        d.put("LevelName", s("Old Name"));
        d.put("version", Nbt::Int(19132));
        d.put("rainTime", Nbt::Int(77));
        d.put("raining", Nbt::Byte(1));
        d.put("thunderTime", Nbt::Int(88));
        d.put("thundering", Nbt::Byte(0));
        d.put("hardcore", Nbt::Byte(1));
        d.put("allowCommands", Nbt::Byte(1));
        d.put("initialized", Nbt::Byte(1));
        let mut player = NbtCompound::new();
        player.put("Dimension", Nbt::Int(-1));
        player.put("Health", Nbt::Short(20));
        d.put("Player", Nbt::Compound(player));
        d.put("ModData", s("from a mod"));
        d
    }

    #[test]
    fn a_resave_keeps_what_world_data_keeps_and_drops_the_rest() {
        let data = LevelData::from_nbt(&old_world()).unwrap();
        let level = NewLevel::from_loaded(&data, "world", 0);
        let out = level.to_nbt();
        let out = out.get_compound("Data").unwrap();
        let old = old_world();
        // kept as read: the seed, the generator and its options, the structures flag, the spawn point, SizeOnDisk, version,
        // hardcore, allowCommands (the live fields - time, weather, game rules - are the world's)
        for k in ["RandomSeed", "generatorOptions", "MapFeatures", "SpawnX", "SpawnY", "SpawnZ", "SizeOnDisk", "hardcore", "allowCommands", "initialized"] {
            assert_eq!(show(out.get(k)), show(old.get(k)), "{k}");
        }
        // the file's old version number is replaced (`AnvilWorldStorage.saveData` sets 19133 on every save)
        assert_eq!(show(out.get("version")), show(Some(&Nbt::Int(19133))));
        // 'largeBiomes' keeps its key, and its version is 0
        assert_eq!(show(out.get("generatorName")), show(Some(&s("largeBiomes"))));
        assert_eq!(show(out.get("generatorVersion")), show(Some(&Nbt::Int(0))));
        // the name the server was given replaces LevelName; the game mode is the one handed in
        assert_eq!(show(out.get("LevelName")), show(Some(&s("world"))));
        assert_eq!(show(out.get("GameType")), show(Some(&Nbt::Int(0))));
        // `Player` and unknown tags are not written (a dedicated server saves with no single-player data)
        assert!(!out.contains("Player"));
        assert!(!out.contains("ModData"));
        // the same tags as a fresh world's file, in the same order
        let fresh = NewLevel::from_loaded(&LevelData::default(), "x", 0).to_nbt();
        let keys = |c: &NbtCompound| c.iter().map(|(k, _)| k.to_string_lossy()).collect::<Vec<_>>();
        assert_eq!(keys(out), keys(fresh.get_compound("Data").unwrap()));
    }

    #[test]
    fn a_new_world_writes_the_vanilla_rules_and_no_announce_sleep() {
        let data = LevelData::from_nbt(&old_world()).unwrap();
        let level = NewLevel::from_loaded(&data, "world", 0);
        let rules = format!("{:?}", level.to_nbt().get_compound("Data").unwrap().get("GameRules"));
        assert!(!rules.contains("announceSleep"), "{rules}");
        assert!(rules.contains("doDaylightCycle"), "{rules}");
    }

    #[test]
    fn last_played_is_written_as_given() {
        let data = LevelData::from_nbt(&old_world()).unwrap();
        let mut level = NewLevel::from_loaded(&data, "world", 0);
        level.last_played = 1_700_000_000_123;
        assert_eq!(show(level.to_nbt().get_compound("Data").unwrap().get("LastPlayed")), show(Some(&Nbt::Long(1_700_000_000_123))));
    }

    #[test]
    fn the_generator_key_follows_world_data() {
        let key = |name: Option<&str>, version: Option<i32>| {
            let mut d = NbtCompound::new();
            if let Some(n) = name {
                d.put("generatorName", s(n));
            }
            if let Some(v) = version {
                d.put("generatorVersion", Nbt::Int(v));
            }
            LevelData::from_nbt(&d).unwrap().generator_key()
        };
        assert_eq!(key(None, None), "default", "no generatorName: the field's default");
        assert_eq!(key(Some("default"), Some(1)), "default");
        assert_eq!(key(Some("DEFAULT"), Some(1)), "default", "byKey ignores case");
        assert_eq!(key(Some("default"), Some(0)), "default_1_1", "version 0 is the 1.1 generator");
        assert_eq!(key(Some("default"), None), "default_1_1");
        assert_eq!(key(Some("flat"), None), "flat");
        assert_eq!(key(Some("LARGEBIOMES"), Some(0)), "largeBiomes");
        assert_eq!(key(Some("default_1_1"), None), "default_1_1");
        assert_eq!(key(Some("nonsense"), Some(0)), "default", "an unknown key is DEFAULT, unversioned");
    }
}

#[cfg(test)]
mod build_stamp_tests {
    //! WORLD-STAMP: the tags a save adds and the read that finds them.
    use super::*;
    use crate::compression::gzip_compress;
    use crate::nbt::NamedCompound;

    fn file(data: Option<NbtCompound>) -> Vec<u8> {
        let mut root = NbtCompound::new();
        if let Some(d) = data {
            root.put("Data", Nbt::Compound(d));
        }
        gzip_compress(&nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap())
    }

    #[test]
    fn a_stamp_written_is_the_stamp_read_and_world_data_still_loads() {
        let mut d = NbtCompound::new();
        d.put("RandomSeed", Nbt::Long(5));
        put_build_stamp(&mut d, "0.7.11", "abcd1234");
        let bytes = file(Some(d));
        assert_eq!(read_build_stamp(&bytes), Some(("0.7.11".to_string(), "abcd1234".to_string())));
        // an older build of ours (and vanilla) reads the file as before: the tags are unknown keys
        match load_level(Some(&bytes), None) {
            LevelLoad::Loaded { data, .. } => assert_eq!(data.seed, 5),
            _ => panic!("the stamped level.dat loads"),
        }
    }

    #[test]
    fn no_file_no_data_no_tag_or_a_wrong_type_is_no_stamp() {
        assert_eq!(read_build_stamp(b""), None);
        assert_eq!(read_build_stamp(b"not gzip at all"), None);
        assert_eq!(read_build_stamp(&file(None)), None);
        assert_eq!(read_build_stamp(&file(Some(NbtCompound::new()))), None);
        let mut d = NbtCompound::new();
        d.put(BUILD_TAG, Nbt::Int(7));
        assert_eq!(read_build_stamp(&file(Some(d))), None);
        // a version without a commit tag still reads
        let mut d = NbtCompound::new();
        d.put(BUILD_TAG, Nbt::String(JString::from("0.7.9")));
        assert_eq!(read_build_stamp(&file(Some(d))), Some(("0.7.9".to_string(), String::new())));
    }
}
