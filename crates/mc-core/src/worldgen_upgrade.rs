//! Upgrading an EXISTING world to the deep & tall range (world gen project, WG-UPG; `docs/extensions/worldgen/PLAN.md` sections 3, 8, 12).
//!
//! One function, [`upgrade_world`], used by every UI (the game's Edit World screen, `mc_serve --upgrade-world`, the `/worldgen upgrade`
//! console command, the World Studio's Open world). It works on a world folder nobody has open:
//!
//! 1. checks: a layered overworld (not superflat), a loadable `level.dat`, no earlier upgrade, nobody holding `session.lock`;
//! 2. a BACKUP of the whole world folder as `<parent>/<world>-before-deep-<yyyymmdd-hhmmss>.zip`, read back and compared byte for byte;
//! 3. `worldgen/` with the world's own vanilla config as version 0 (no frontier: every chunk that exists is vanilla terrain, so new chunks
//!    continue it exactly), the biome registry and `bounds.txt`; when a non-vanilla preset is asked for it is published right after, which
//!    takes the frontier snapshot (the existing chunks), so chunks generated later blend against the old ones;
//! 4. the marker `worldgen/upgrade.txt`, written last. Its presence is what makes a second upgrade refuse.
//!
//! Existing chunks are never rewritten: their deep band comes from the pure deep generator when they load (the bedrock layer at y 0..4
//! stays as it was), their high band is empty. A failure after step 2 removes the `worldgen/` folder again (the backup stays).
#![deny(clippy::disallowed_methods)] // worldgen: no platform libm, use mc_jvm::det_math

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mc_worldgen_config::{WorldBounds, WorldGenStore};

use crate::biome_layer::WorldGeneratorType;
use crate::level::{load_level, LevelLoad};

/// The marker file inside `worldgen/`.
pub const MARKER: &str = "upgrade.txt";

/// A `session.lock` touched within this long ago counts as held. The game rewrites it on every save (every 45 s) while a world is open
/// ([`touch_session_lock`]) and backdates it when the world closes cleanly ([`release_session_lock`]).
pub const FRESH_LOCK: Duration = Duration::from_secs(60);

/// What to upgrade to.
#[derive(Clone, Debug)]
pub struct UpgradeOptions {
    /// The new range ([`WorldBounds::TALL`] = -128..512 by default).
    pub bounds: WorldBounds,
    /// The config new chunks use from now on: `vanilla` (the default) or a preset id. A preset other than `vanilla` is activated right
    /// after version 0 is made, so the frontier of the existing chunks is recorded and new chunks blend against them.
    pub preset: String,
    /// The caller IS the process that has the world open (the `/worldgen upgrade` console command, after it saved everything and before
    /// it stops): the `session.lock` check is skipped.
    pub owner: bool,
    /// WG-G2: the config new chunks use gets the Deep biome (`GenConfig::ensure_deep_biome`: `below 0 -> the_deep`, unless the preset has a rule
    /// under y 0) and is published right after version 0, like a preset. Off (the default, what the tests use) = the config is exactly the preset's.
    pub deep_biome: bool,
}

impl Default for UpgradeOptions {
    fn default() -> Self {
        Self { bounds: WorldBounds::TALL, preset: "vanilla".into(), owner: false, deep_biome: false }
    }
}

/// What an upgrade did.
#[derive(Clone, Debug)]
pub struct UpgradeReport {
    pub backup: PathBuf,
    pub backup_bytes: u64,
    pub files: usize,
    pub bounds: WorldBounds,
    pub preset: String,
    /// The active version number afterwards (0, or 1 when a preset was asked for).
    pub version: u32,
}

impl UpgradeReport {
    pub fn summary(&self) -> String {
        format!(
            "Upgraded to {}..{} (config: {}). Backup of {} files ({} bytes): {}",
            self.bounds.min_y,
            self.bounds.max_y,
            self.preset,
            self.files,
            self.backup_bytes,
            self.backup.display()
        )
    }
}

/// The text every UI shows before it asks for the go-ahead.
pub fn warning(bounds: WorldBounds) -> String {
    format!(
        "Upgrade this world to the deep & tall range ({}..{})? This cannot be undone: the world gets a deeper floor and a taller sky, and the extra \
         rows exist only in this game, not in the original. A backup of the whole world folder is made first (a .zip next to the world); keep it if you \
         may want the old world back. Existing chunks keep their blocks; the new rows are added when they load.",
        bounds.min_y, bounds.max_y
    )
}

fn layered_type(key: &str) -> Result<WorldGeneratorType, String> {
    match key {
        "default" => Ok(WorldGeneratorType::Default),
        "largeBiomes" => Ok(WorldGeneratorType::LargeBiomes),
        "default_1_1" => Ok(WorldGeneratorType::Default11),
        "flat" => Err("a superflat world cannot be upgraded (it has no layered terrain to extend)".into()),
        other => Err(format!("the {other} world type cannot be upgraded")),
    }
}

/// Whether `world` has been upgraded by this module.
pub fn is_upgraded(world: &Path) -> bool {
    WorldGenStore::folder(world).join(MARKER).is_file()
}

/// Why `world` can not be upgraded right now, or `Ok` with the world's generator type. `owner`: skip the `session.lock` check. Reads
/// `level.dat` only; nothing is written.
pub fn check(world: &Path, bounds: WorldBounds, owner: bool) -> Result<WorldGeneratorType, String> {
    bounds.validate()?;
    if bounds.is_vanilla() {
        return Err("the target range is the vanilla one: there is nothing to upgrade to".into());
    }
    let read = |name: &str| std::fs::read(world.join(name)).ok();
    let (dat, old) = (read("level.dat"), read("level.dat_old"));
    if dat.is_none() && old.is_none() {
        return Err(format!("{}: not a world (no level.dat)", world.display()));
    }
    let data = match load_level(dat.as_deref(), old.as_deref()) {
        LevelLoad::Loaded { data, .. } => data,
        _ => return Err(format!("{}: level.dat cannot be read", world.display())),
    };
    if data.version != 19133 {
        return Err(format!("{}: level.dat has version {} (the Anvil format is 19133): open the world once in the game first", world.display(), data.version));
    }
    let ty = layered_type(data.generator_key())?;
    if is_upgraded(world) {
        return Err("this world was upgraded already".into());
    }
    let existing = WorldBounds::load(world).map_err(|e| e.to_string())?;
    if !existing.is_vanilla() {
        return Err(format!("this world is already {}..{} high", existing.min_y, existing.max_y));
    }
    if !owner {
        if let Some(why) = world_in_use(world, SystemTime::now()) {
            return Err(format!("the world is open elsewhere ({why}): close it first"));
        }
    }
    Ok(ty)
}

/// `Some(reason)` when another program seems to have the world open (a fresh or locked `session.lock`).
pub fn world_in_use(world: &Path, now: SystemTime) -> Option<String> {
    let lock = world.join("session.lock");
    let meta = std::fs::metadata(&lock).ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if std::fs::OpenOptions::new().read(true).share_mode(0).open(&lock).is_err() {
            return Some("session.lock is open in another program".into());
        }
    }
    match meta.modified().ok().and_then(|m| now.duration_since(m).ok()) {
        Some(age) if age < FRESH_LOCK => Some(format!("session.lock was written {} s ago", age.as_secs())),
        _ => None,
    }
}

/// A world is open: (re)write `session.lock`, which is what [`world_in_use`] looks at. Best effort.
pub fn touch_session_lock(world: &Path) {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    let _ = std::fs::write(world.join("session.lock"), now.to_be_bytes());
}

/// The world was closed cleanly: backdate `session.lock` so the next tool need not wait out [`FRESH_LOCK`]. Best effort.
pub fn release_session_lock(world: &Path) {
    let lock = world.join("session.lock");
    if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&lock) {
        let _ = f.set_modified(SystemTime::UNIX_EPOCH);
    }
}

/// `yyyymmdd-hhmmss` (UTC).
pub fn stamp(secs: u64) -> String {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}-{:02}{:02}{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// The files of the world folder (relative, `/`-separated, sorted), without `session.lock`.
fn world_files(dir: &Path, prefix: &str, out: &mut Vec<String>, dirs: &mut Vec<String>) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().to_string();
        let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let path = e.path();
        if path.is_dir() {
            dirs.push(rel.clone());
            world_files(&path, &rel, out, dirs)?;
        } else if !(prefix.is_empty() && name == "session.lock") {
            out.push(rel);
        }
    }
    Ok(())
}

/// Zip `world` to `zip_path` (entries `<folder>/...`) and read it back, comparing every file. Removes the zip when anything fails.
pub fn backup_and_verify(world: &Path, zip_path: &Path) -> Result<(usize, u64), String> {
    let result = backup_and_verify_inner(world, zip_path);
    if result.is_err() {
        let _ = std::fs::remove_file(zip_path);
    }
    result
}

fn backup_and_verify_inner(world: &Path, zip_path: &Path) -> Result<(usize, u64), String> {
    let top = world.file_name().map(|n| n.to_string_lossy().to_string()).ok_or("the world folder has no name")?;
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    world_files(world, "", &mut files, &mut dirs)?;
    let file = std::fs::File::create(zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
    let mut zip = zip::ZipWriter::new(std::io::BufWriter::new(file));
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).large_file(true);
    for d in &dirs {
        zip.add_directory(format!("{top}/{d}/"), opts).map_err(|e| e.to_string())?;
    }
    let mut buf = vec![0u8; 1 << 16];
    for rel in &files {
        zip.start_file(format!("{top}/{rel}"), opts).map_err(|e| e.to_string())?;
        let path = world.join(rel);
        let mut f = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        loop {
            let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
            if n == 0 {
                break;
            }
            zip.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        }
    }
    zip.finish().map_err(|e| e.to_string())?;
    // read it back: every file, byte for byte (the zip crate also checks each entry's CRC)
    let mut archive = zip::ZipArchive::new(std::fs::File::open(zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?)
        .map_err(|e| format!("the backup cannot be read back: {e}"))?;
    let mut total = 0u64;
    let mut other = vec![0u8; 1 << 16];
    for rel in &files {
        let mut entry = archive.by_name(&format!("{top}/{rel}")).map_err(|e| format!("the backup misses {rel}: {e}"))?;
        let path = world.join(rel);
        let mut f = std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut size = 0u64;
        loop {
            let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", path.display()))?;
            if n == 0 {
                break;
            }
            entry.read_exact(&mut other[..n]).map_err(|e| format!("the backup of {rel} is shorter than the file: {e}"))?;
            if buf[..n] != other[..n] {
                return Err(format!("the backup of {rel} differs from the file"));
            }
            size += n as u64;
        }
        if entry.read(&mut other[..1]).map_err(|e| e.to_string())? != 0 {
            return Err(format!("the backup of {rel} is longer than the file"));
        }
        total += size;
    }
    Ok((files.len(), total))
}

/// The backup `<parent>/<world>-<tag>-<yyyymmdd-hhmmss>[-n].zip` of a world folder (verified byte for byte): its path, file count and bytes.
fn make_backup(world: &Path, tag: &str, secs: u64) -> Result<(PathBuf, usize, u64), String> {
    let folder = world.file_name().map(|n| n.to_string_lossy().to_string()).ok_or("the world folder has no name")?;
    let parent = world.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut zip_path = parent.join(format!("{folder}-{tag}-{}.zip", stamp(secs)));
    let mut n = 1;
    while zip_path.exists() {
        n += 1;
        zip_path = parent.join(format!("{folder}-{tag}-{}-{n}.zip", stamp(secs)));
    }
    let (files, bytes) = backup_and_verify(world, &zip_path)?;
    Ok((zip_path, files, bytes))
}

/// Upgrade the world folder `world` (see the module comment). Nothing is changed when a check fails; a failure after the backup removes
/// the `worldgen/` folder again.
pub fn upgrade_world(world: &Path, opts: &UpgradeOptions) -> Result<UpgradeReport, String> {
    let ty = check(world, opts.bounds, opts.owner)?;
    let preset = if opts.preset.is_empty() { "vanilla" } else { opts.preset.as_str() };
    // (an unknown preset is refused before anything is written)
    let mut target = crate::worldgen_ext::initial_config(preset, ty)?;
    let deep_added = opts.deep_biome && opts.bounds.min_y < 0 && target.gen.ensure_deep_biome();
    let base = crate::worldgen_ext::initial_config("vanilla", ty)?;

    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (zip_path, files, backup_bytes) = make_backup(world, "before-deep", secs)?;

    let created = !WorldGenStore::exists(world);
    let result = (|| -> Result<u32, String> {
        let mut store = if created {
            WorldGenStore::create_for_existing_world(world, &base).map_err(|e| e.to_string())?
        } else {
            // a world made with the extension at vanilla height: it has its config already, only the range is new
            WorldGenStore::open(world).map_err(|e| e.to_string())?.ok_or("the worldgen folder vanished")?
        };
        if created {
            opts.bounds.save(world).map_err(|e| e.to_string())?;
        } else {
            WorldBounds::upgrade(world, opts.bounds).map_err(|e| e.to_string())?;
        }
        // (a world that already runs a custom config - a content pack's, a Studio version - keeps it: the "vanilla" default of this call must not
        // replace the active config with the level type's vanilla one; pack-deep bug)
        let keeps_custom_config = !created && preset == "vanilla" && store.versions().len() > 1;
        if !keeps_custom_config && (preset != "vanilla" || deep_added) {
            store.publish(&target).map_err(|e| e.to_string())?;
        }
        let version = store.active_number();
        let marker = format!(
            "upgraded={secs}\nfrom=vanilla\nbackup={}\nmin_y={}\nmax_y={}\nconfig={preset}\nengine={}\n",
            zip_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            opts.bounds.min_y,
            opts.bounds.max_y,
            mc_worldgen_config::ENGINE_VERSION
        );
        std::fs::write(WorldGenStore::folder(world).join(MARKER), marker).map_err(|e| e.to_string())?;
        Ok(version)
    })();
    match result {
        Ok(version) => Ok(UpgradeReport { backup: zip_path, backup_bytes, files, bounds: opts.bounds, preset: preset.to_string(), version }),
        Err(e) => {
            if created {
                let _ = std::fs::remove_dir_all(WorldGenStore::folder(world));
            } else {
                let _ = std::fs::remove_file(WorldBounds::path(world));
            }
            Err(format!("{e} (the backup {} is kept)", zip_path.display()))
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// WG-QUICK: custom world gen on an existing world at VANILLA height, and publishing a config to it while it is closed.

/// The marker `worldgen/enabled.txt` of [`enable_worldgen`]. Unlike [`MARKER`] it does not stop a later deep & tall [`upgrade_world`].
pub const ENABLE_MARKER: &str = "enabled.txt";

/// What [`enable_worldgen`] did.
#[derive(Clone, Debug)]
pub struct EnableReport {
    pub backup: PathBuf,
    pub backup_bytes: u64,
    pub files: usize,
}

/// The text every UI shows before it asks for the go-ahead of [`enable_worldgen`].
pub fn enable_warning() -> String {
    "Enable custom world gen for this world? A backup of the whole world folder is made first (a .zip next to the world; keep it if you may want \
     the old world back). The world keeps its height and every chunk that exists; only chunks that are made later can use another world gen config. \
     Edit the config in the World Studio and apply it to this world there."
        .to_string()
}

/// Why the world cannot get `worldgen/` right now, or the world's generator type. `owner`: skip the `session.lock` check. Reads only.
pub fn check_enable(world: &Path, owner: bool) -> Result<WorldGeneratorType, String> {
    let ty = check_world(world, owner)?;
    if WorldGenStore::exists(world) {
        return Err("this world has custom world gen already".into());
    }
    Ok(ty)
}

/// The checks every operation on a closed world shares: a loadable layered overworld, nobody has it open.
fn check_world(world: &Path, owner: bool) -> Result<WorldGeneratorType, String> {
    let read = |name: &str| std::fs::read(world.join(name)).ok();
    let (dat, old) = (read("level.dat"), read("level.dat_old"));
    if dat.is_none() && old.is_none() {
        return Err(format!("{}: not a world (no level.dat)", world.display()));
    }
    let data = match load_level(dat.as_deref(), old.as_deref()) {
        LevelLoad::Loaded { data, .. } => data,
        _ => return Err(format!("{}: level.dat cannot be read", world.display())),
    };
    if data.version != 19133 {
        return Err(format!("{}: level.dat has version {} (the Anvil format is 19133): open the world once in the game first", world.display(), data.version));
    }
    let ty = layered_type(data.generator_key())?;
    if !owner {
        if let Some(why) = world_in_use(world, SystemTime::now()) {
            return Err(format!("the world is open elsewhere ({why}): close it first"));
        }
    }
    Ok(ty)
}

/// Give an existing world a `worldgen/` folder at its own (vanilla) height: a verified backup, then version 0 = the world's own vanilla config
/// with no frontier (every existing chunk is vanilla terrain, so new chunks made by version 0 continue it exactly), the biome registry, and the
/// marker. The bounds stay 0..256. Nothing is changed when a check or the backup fails; a failure after the backup removes the folder again.
pub fn enable_worldgen(world: &Path, owner: bool) -> Result<EnableReport, String> {
    let ty = check_enable(world, owner)?;
    let base = crate::worldgen_ext::initial_config("vanilla", ty)?;
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (zip_path, files, backup_bytes) = make_backup(world, "before-worldgen", secs)?;
    let result = (|| -> Result<(), String> {
        WorldGenStore::create_for_existing_world(world, &base).map_err(|e| e.to_string())?;
        let marker = format!(
            "enabled={secs}\nfrom=vanilla\nbackup={}\nmin_y=0\nmax_y=256\nengine={}\n",
            zip_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            mc_worldgen_config::ENGINE_VERSION
        );
        std::fs::write(WorldGenStore::folder(world).join(ENABLE_MARKER), marker).map_err(|e| e.to_string())
    })();
    match result {
        Ok(()) => Ok(EnableReport { backup: zip_path, backup_bytes, files }),
        Err(e) => {
            let _ = std::fs::remove_dir_all(WorldGenStore::folder(world));
            Err(format!("{e} (the backup {} is kept)", zip_path.display()))
        }
    }
}

/// Whether `world` can take [`apply_config`] now (it has `worldgen/`, nobody has it open); `Err` is the reason.
pub fn check_apply(world: &Path, owner: bool) -> Result<(), String> {
    check_world(world, owner)?;
    if !WorldGenStore::exists(world) {
        return Err("this world has no custom world gen yet: enable it first".into());
    }
    Ok(())
}

/// What [`apply_config`] / [`activate_version`] did.
#[derive(Clone, Debug)]
pub struct ApplyReport {
    /// The active version afterwards, and the one that was active before.
    pub version: u32,
    pub previous: u32,
    /// The active version did not change (the identical config was active already).
    pub unchanged: bool,
    /// The versions the world has: (number, content hash).
    pub versions: Vec<(u32, String)>,
}

impl ApplyReport {
    pub fn summary(&self) -> String {
        if self.unchanged {
            format!("Version {} is active already: nothing changed.", self.version)
        } else {
            format!(
                "Version {} is active now (before: {}). Chunks made from now on use it and blend into the existing ones; \"Activate previous\" undoes it.",
                self.version, self.previous
            )
        }
    }
}

fn report(store: &WorldGenStore, previous: u32) -> ApplyReport {
    ApplyReport {
        version: store.active_number(),
        previous,
        unchanged: store.active_number() == previous,
        versions: store.versions().iter().map(|v| (v.number, v.hash.clone())).collect(),
    }
}

/// Publish `cfg` to a CLOSED world as a new immutable version (the identical one when it exists) and activate it: the same store path as the
/// server's publish / activate, so the frontier of the chunks that exist is snapshot and chunks made later blend against them.
pub fn apply_config(world: &Path, cfg: &crate::worldgen_ext::WorldgenConfig, owner: bool) -> Result<ApplyReport, String> {
    check_apply(world, owner)?;
    let mut store = WorldGenStore::open(world).map_err(|e| e.to_string())?.ok_or("the worldgen folder vanished")?;
    let previous = store.active_number();
    store.publish(cfg).map_err(|e| e.to_string())?;
    Ok(report(&store, previous))
}

/// Make stored version `number` of a CLOSED world the active one again ("Activate previous" is the undo of [`apply_config`]).
pub fn activate_version(world: &Path, number: u32, owner: bool) -> Result<ApplyReport, String> {
    check_apply(world, owner)?;
    let mut store = WorldGenStore::open(world).map_err(|e| e.to_string())?.ok_or("the worldgen folder vanished")?;
    let previous = store.active_number();
    store.activate(number).map_err(|e| e.to_string())?;
    Ok(report(&store, previous))
}

/// The active version number and the versions (number, hash) of a world's `worldgen/` folder; `None` when it has none or it cannot be read.
pub fn versions_of(world: &Path) -> Option<(u32, Vec<(u32, String)>)> {
    let store = WorldGenStore::open(world).ok()??;
    Some((store.active_number(), store.versions().iter().map(|v| (v.number, v.hash.clone())).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_are_utc() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(951_782_400), "20000229-000000");
        assert_eq!(stamp(1_792_540_800 + 3661), "20261021-010101");
    }

    #[test]
    fn a_folder_without_level_dat_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let e = upgrade_world(dir.path(), &UpgradeOptions::default()).unwrap_err();
        assert!(e.contains("not a world"), "{e}");
        assert!(!WorldGenStore::exists(dir.path()));
    }

    #[test]
    fn the_vanilla_range_is_nothing_to_upgrade_to() {
        let dir = tempfile::tempdir().unwrap();
        let e = check(dir.path(), WorldBounds::VANILLA, true).unwrap_err();
        assert!(e.contains("nothing to upgrade"), "{e}");
    }

    #[test]
    fn the_lock_is_fresh_after_a_touch_and_free_after_the_release() {
        let dir = tempfile::tempdir().unwrap();
        assert!(world_in_use(dir.path(), SystemTime::now()).is_none(), "no file");
        touch_session_lock(dir.path());
        assert!(world_in_use(dir.path(), SystemTime::now()).is_some());
        release_session_lock(dir.path());
        assert!(world_in_use(dir.path(), SystemTime::now()).is_none());
        touch_session_lock(dir.path());
        assert!(world_in_use(dir.path(), SystemTime::now() + Duration::from_secs(61)).is_none(), "an old lock is free");
    }

    #[test]
    fn the_backup_zip_equals_the_folder_and_leaves_out_the_lock() {
        let root = tempfile::tempdir().unwrap();
        let world = root.path().join("W");
        std::fs::create_dir_all(world.join("region")).unwrap();
        std::fs::write(world.join("level.dat"), b"abc").unwrap();
        std::fs::write(world.join("region").join("r.0.0.mca"), vec![7u8; 100_000]).unwrap();
        std::fs::write(world.join("session.lock"), b"x").unwrap();
        let zip_path = root.path().join("W.zip");
        let (files, bytes) = backup_and_verify(&world, &zip_path).unwrap();
        assert_eq!((files, bytes), (2, 100_003));
        let a = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
        let names: Vec<String> = a.file_names().map(|n| n.unwrap().to_string()).collect();
        assert!(names.contains(&"W/level.dat".to_string()) && names.contains(&"W/region/r.0.0.mca".to_string()), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("session.lock")));
    }
}
