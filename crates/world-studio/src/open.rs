//! Opening a world folder: what level.dat says, whether the game holds the world (`session.lock`), and the world's
//! worldgen config (`<world>/worldgen/`, written by the worldgen extension) or, without one, the vanilla config of the
//! world's generator type as a draft.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mc_core::level::{load_level, LevelLoad};
use mc_worldgen_config::{BaseKind, GenConfig, WorldgenConfig};

/// A `session.lock` touched within this long ago counts as held: the game writes it when it opens the world and the
/// studio has no better way to tell (the game keeps no OS lock on it).
pub const FRESH_LOCK: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lock {
    /// No `session.lock`, or an old one: nobody has the world open.
    Free,
    /// The game has the world open (or opened it a moment ago): the studio only reads.
    Held(String),
}

impl Lock {
    pub fn is_held(&self) -> bool {
        matches!(self, Lock::Held(_))
    }
}

/// Whether the game holds the world. `now` is a parameter so the check is testable.
pub fn lock_state(world: &Path, now: SystemTime) -> Lock {
    let lock = world.join("session.lock");
    let Ok(meta) = std::fs::metadata(&lock) else { return Lock::Free };
    // another process has the file open with no sharing (Windows): the game
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if std::fs::OpenOptions::new().read(true).share_mode(0).open(&lock).is_err() {
            return Lock::Held("session.lock is open in another program".into());
        }
    }
    match meta.modified().ok().and_then(|m| now.duration_since(m).ok()) {
        Some(age) if age < FRESH_LOCK => Lock::Held(format!("session.lock was written {} s ago: the game has this world open", age.as_secs())),
        _ => Lock::Free,
    }
}

/// What the studio shows of an opened world.
#[derive(Clone, Debug)]
pub struct WorldSummary {
    pub folder: PathBuf,
    pub name: String,
    pub seed: i64,
    /// `default`, `largeBiomes`, `flat`, `default_1_1`.
    pub generator: String,
    pub lock: Lock,
    /// Where the config came from: a `worldgen/versions` file, or a note that it is the vanilla draft.
    pub config_source: String,
    pub notes: Vec<String>,
}

pub fn base_for_generator(generator: &str) -> BaseKind {
    match generator.to_ascii_lowercase().as_str() {
        "largebiomes" => BaseKind::VanillaLargeBiomes,
        "default_1_1" => BaseKind::Vanilla11,
        _ => BaseKind::VanillaDefault,
    }
}

/// Reads level.dat (or level.dat_old, as the game does) and the world's worldgen config.
pub fn open_world(folder: &Path, now: SystemTime) -> Result<(WorldSummary, WorldgenConfig), String> {
    let read = |name: &str| std::fs::read(folder.join(name)).ok();
    // (WG-T3) the world's stamps join the library, so the config's entries find them
    mc_worldgen_config::stamps::load_dir(&folder.join("worldgen").join("stamps"));
    let (dat, old) = (read("level.dat"), read("level.dat_old"));
    if dat.is_none() && old.is_none() {
        return Err(format!("{}: not a world (no level.dat)", folder.display()));
    }
    // a stamp file the world's versions name is gone or damaged: the game refuses this world (its new chunks would come out different), so the
    // Studio says so instead of showing a config that looks fine
    if let Some(p) = mc_worldgen_config::WorldGenStore::stamp_problem(folder) {
        return Err(p);
    }
    let data = match load_level(dat.as_deref(), old.as_deref()) {
        LevelLoad::Loaded { data, .. } => data,
        LevelLoad::NewWorld { primary_error, .. } => {
            return Err(format!("{}: level.dat cannot be read ({})", folder.display(), primary_error.unwrap_or_else(|| "unusable".into())))
        }
        LevelLoad::Crash(e) => return Err(format!("{}: {e}", folder.display())),
    };
    let generator = data.generator_name.as_ref().map(|g| g.to_string_lossy()).unwrap_or_else(|| "default".into());
    let name = {
        let n = data.level_name.to_string_lossy();
        if n.is_empty() {
            folder.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            n
        }
    };
    let mut notes = Vec::new();
    if generator.eq_ignore_ascii_case("flat") {
        notes.push("A superflat world: the generator config does not apply to it.".to_string());
    }
    let base = base_for_generator(&generator);
    let (cfg, config_source) = match read_worldgen(folder) {
        Some(Ok((cfg, file))) => (cfg, format!("worldgen/versions/{file}")),
        Some(Err(e)) => {
            notes.push(format!("The world's worldgen config cannot be read ({e}); showing the vanilla draft."));
            (WorldgenConfig::new(name.clone(), base, GenConfig::vanilla(base)), "vanilla draft".to_string())
        }
        None => (WorldgenConfig::new(name.clone(), base, GenConfig::vanilla(base)), "vanilla draft (the world has no worldgen config yet)".to_string()),
    };
    let lock = lock_state(folder, now);
    Ok((WorldSummary { folder: folder.to_path_buf(), name, seed: data.seed, generator, lock, config_source, notes }, cfg))
}

/// WG-TALL-320: a note when the config's `terrain.max_height` (`want`) lets the terrain reach higher than the opened world is tall (the generator cuts the column at the
/// world's top: a vanilla-bounds world stops at 256). `None` when the world is tall enough or the config stays within 256.
pub fn height_note(folder: &Path, want: i32) -> Option<String> {
    if want <= 256 {
        return None;
    }
    let top = mc_worldgen_config::WorldBounds::load(folder).map_or(256, |b| b.max_y);
    (top < want).then(|| {
        format!(
            "This config lets the terrain reach y {want}, but this world stops at y {top}: the terrain is cut off there. Use \"Upgrade to deep & tall world\" (the world gets the range -128 to 512), or lower the terrain height limit."
        )
    })
}

/// The active version of `<world>/worldgen/`: `active.txt` holds a version number or file name; without it the newest file.
/// `None` when the world has no such folder.
fn read_worldgen(folder: &Path) -> Option<Result<(WorldgenConfig, String), String>> {
    let versions = folder.join("worldgen").join("versions");
    let mut files: Vec<String> = std::fs::read_dir(&versions)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".json"))
        .collect();
    files.sort();
    let active = std::fs::read_to_string(folder.join("worldgen").join("active.txt")).ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    let file = match active {
        Some(a) => files.iter().find(|f| **f == a || **f == format!("{a}.json") || f.starts_with(&format!("{a}-")) || f.starts_with(&format!("{a:0>4}-"))).cloned(),
        None => files.last().cloned(),
    };
    let file = file?;
    let result = std::fs::read_to_string(versions.join(&file))
        .map_err(|e| e.to_string())
        .and_then(|t| WorldgenConfig::from_json_str(&t).map_err(|e| e.to_string()))
        .map(|c| (c, file));
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::nbt::{self, Nbt, NamedCompound, NbtCompound};
    use mc_jvm::JString;

    fn level_dat(name: &str, seed: i64, generator: Option<&str>) -> Vec<u8> {
        let mut data = NbtCompound::new();
        data.put("LevelName", Nbt::String(JString::from(name)));
        data.put("RandomSeed", Nbt::Long(seed));
        if let Some(g) = generator {
            data.put("generatorName", Nbt::String(JString::from(g)));
        }
        let mut root = NbtCompound::new();
        root.put("Data", Nbt::Compound(data));
        mc_core::compression::gzip_compress(&nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap())
    }

    fn world(dir: &Path, name: &str, generator: Option<&str>) -> PathBuf {
        let w = dir.join("w");
        std::fs::create_dir_all(&w).unwrap();
        std::fs::write(w.join("level.dat"), level_dat(name, -77, generator)).unwrap();
        w
    }

    /// WG-F5: a world whose biome registry already holds two custom biomes, for the import screenshot (`MC_F5_FIXTURE_OUT=<dir>`).
    #[test]
    #[ignore = "writes a fixture world for the F5 screenshot"]
    fn write_the_f5_fixture_world() {
        let out = PathBuf::from(std::env::var("MC_F5_FIXTURE_OUT").expect("MC_F5_FIXTURE_OUT"));
        let w = out.join("Pack Test World");
        std::fs::create_dir_all(&w).unwrap();
        std::fs::write(w.join("level.dat"), level_dat("Pack Test World", 424242, None)).unwrap();
        let mut setup = mc_core::worldgen_ext::WorldGenSetup::create(&w, "vanilla", mc_core::biome_layer::WorldGeneratorType::Default).unwrap();
        // the world's own biomes: 40 and 41 are taken (frozen_peaks is in the pack too, with the id 41 there)
        assert_eq!(setup.store.register_biome("frozen_peaks").unwrap(), 40);
        assert_eq!(setup.store.register_biome("moss_forest").unwrap(), 41);
    }

    #[test]
    fn opens_a_world_and_reads_level_dat() {
        let tmp = tempfile::tempdir().unwrap();
        let w = world(tmp.path(), "My World", None);
        let (s, cfg) = open_world(&w, SystemTime::now()).unwrap();
        assert_eq!((s.name.as_str(), s.seed, s.generator.as_str()), ("My World", -77, "default"));
        assert_eq!(cfg.base, BaseKind::VanillaDefault);
        assert_eq!(cfg.gen, GenConfig::default());
        assert!(s.config_source.starts_with("vanilla draft"));
        assert_eq!(s.lock, Lock::Free);
    }

    #[test]
    fn a_world_with_a_missing_stamp_file_is_refused_with_the_stamp_named() {
        use mc_worldgen_config::stamps::{self, Shape, Stamp, StampRef, StampScatter};
        let samples: Vec<i16> = (0..256).map(|i| (i % 7) as i16 * 10).collect();
        let sha = stamps::register(&Stamp::new(Shape::Height { w: 16, h: 16, cell: 4, unit: 8, samples }).encode()).unwrap();
        let mut b = mc_worldgen_config::BandBiome::frozen_peaks();
        b.name = "hills_open".into();
        b.id = 41;
        b.title = "hills open".into();
        b.decorator.biome = 41;
        b.stamps = vec![StampScatter { spacing: 64, chance: 1.0, ..StampScatter::new(StampRef { name: "cone".into(), sha: sha.clone() }) }];
        let mut gen = GenConfig::default();
        gen.band_biomes.push(b);
        gen.layers.placements.push(mc_worldgen_config::BiomePlacement { biome: 41, climate: mc_worldgen_config::Climate::Any, weight: 8.0 });
        let cfg = WorldgenConfig::new("stamped", BaseKind::VanillaDefault, gen);
        assert!(cfg.validate().is_empty(), "{:?}", cfg.validate());
        let tmp = tempfile::tempdir().unwrap();
        let w = world(tmp.path(), "Stamped", None);
        mc_worldgen_config::WorldGenStore::create(&w, &cfg).unwrap();
        assert!(open_world(&w, SystemTime::now()).is_ok());
        std::fs::remove_file(w.join("worldgen").join("stamps").join(format!("{sha}.stamp"))).unwrap();
        let e = open_world(&w, SystemTime::now()).unwrap_err();
        assert!(e.contains("cone") && e.contains("missing"), "{e}");
    }

    #[test]
    fn the_generator_type_picks_the_base() {
        let tmp = tempfile::tempdir().unwrap();
        let w = world(tmp.path(), "Big", Some("largeBiomes"));
        let (_, cfg) = open_world(&w, SystemTime::now()).unwrap();
        assert_eq!(cfg.base, BaseKind::VanillaLargeBiomes);
        assert_eq!(cfg.gen.layers.zoom_count, 6);
        let w = world(tmp.path(), "Flat", Some("flat"));
        let (s, _) = open_world(&w, SystemTime::now()).unwrap();
        assert!(s.notes.iter().any(|n| n.contains("superflat")));
    }

    #[test]
    fn not_a_world_and_broken_worlds_are_errors() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(open_world(&tmp.path().join("missing"), SystemTime::now()).unwrap_err().contains("not a world"));
        let w = tmp.path().join("w");
        std::fs::create_dir_all(&w).unwrap();
        std::fs::write(w.join("level.dat"), b"garbage").unwrap();
        assert!(open_world(&w, SystemTime::now()).unwrap_err().contains("level.dat"));
    }

    #[test]
    fn a_fresh_session_lock_means_the_game_holds_the_world() {
        let tmp = tempfile::tempdir().unwrap();
        let w = world(tmp.path(), "Locked", None);
        assert_eq!(lock_state(&w, SystemTime::now()), Lock::Free, "no session.lock");
        std::fs::write(w.join("session.lock"), 1i64.to_be_bytes()).unwrap();
        let held = lock_state(&w, SystemTime::now());
        assert!(held.is_held(), "{held:?}");
        let (s, _) = open_world(&w, SystemTime::now()).unwrap();
        assert!(s.lock.is_held());
        // an hour later the same file is just a leftover
        let later = SystemTime::now() + Duration::from_secs(3600);
        assert_eq!(lock_state(&w, later), Lock::Free);
    }

    /// WG-TALL-320: a config that reaches above the opened world's top gets a note; a tall world or a low config does not.
    #[test]
    fn a_config_taller_than_the_world_is_noted() {
        let tmp = tempfile::tempdir().unwrap();
        let w = world(tmp.path(), "Short", None);
        assert_eq!(height_note(&w, 128), None);
        assert_eq!(height_note(&w, 256), None, "a vanilla-bounds world holds 256");
        let note = height_note(&w, 352).expect("a note");
        assert!(note.contains("352") && note.contains("y 256") && note.contains("tall world"), "{note}");
        mc_worldgen_config::WorldBounds::TALL.save(&w).unwrap();
        assert_eq!(height_note(&w, 352), None);
        assert_eq!(height_note(&w, 512), None);
        mc_worldgen_config::WorldBounds::new(0, 320).unwrap().save(&w).unwrap();
        assert!(height_note(&w, 352).unwrap().contains("y 320"));
    }

    #[test]
    fn the_active_worldgen_version_is_read() {
        let tmp = tempfile::tempdir().unwrap();
        let w = world(tmp.path(), "Tweaked", None);
        let versions = w.join("worldgen").join("versions");
        std::fs::create_dir_all(&versions).unwrap();
        let mut a = WorldgenConfig::vanilla();
        let mut b = WorldgenConfig::vanilla();
        b.gen.terrain.sea_level = 70;
        b.name = "tweaked".into();
        a.name = "first".into();
        std::fs::write(versions.join(a.version_file_name(0)), a.pretty_json()).unwrap();
        std::fs::write(versions.join(b.version_file_name(1)), b.pretty_json()).unwrap();
        // no active.txt: the newest
        let (s, cfg) = open_world(&w, SystemTime::now()).unwrap();
        assert_eq!(cfg.gen.terrain.sea_level, 70);
        assert!(s.config_source.contains(&b.version_file_name(1)));
        // active.txt names a version by number
        std::fs::write(w.join("worldgen").join("active.txt"), "0\n").unwrap();
        let (_, cfg) = open_world(&w, SystemTime::now()).unwrap();
        assert_eq!(cfg.gen.terrain.sea_level, 63);
        // an unreadable version falls back to the draft with a note
        std::fs::write(versions.join(b.version_file_name(1)), "{").unwrap();
        std::fs::write(w.join("worldgen").join("active.txt"), "1").unwrap();
        let (s, cfg) = open_world(&w, SystemTime::now()).unwrap();
        assert_eq!(cfg.gen.terrain.sea_level, 63);
        assert!(s.notes.iter().any(|n| n.contains("cannot be read")));
    }
}
