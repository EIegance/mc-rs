//! Importing and inspecting 1.6.4 worlds and NBT files, using the verified mc-core NBT / region code.
//!
//! Sources are never modified: everything is read into memory (opening a region file the way the game does
//! can rewrite it, see mc_core::region), and imports are byte-for-byte copies checked by hash afterwards.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use mc_core::level::{load_level, LevelData, LevelLoad};
use mc_core::nbt::{self, Nbt, NbtCompound, NbtError};
use mc_core::region::{MemFile, RegionFile};

/// Anvil format version written by 1.6.4 (`level.dat` Data.version).
pub const ANVIL_VERSION: i32 = 19133;

#[derive(Clone, Debug, Default)]
pub struct DimensionInfo {
    pub name: String,
    pub region_files: usize,
    /// Chunks 1.6.4 loads.
    pub chunks: usize,
    /// Chunks 1.6.4 cannot use (unreadable, or missing Level/Sections): it regenerates them and the new terrain
    /// overwrites them on the next save.
    pub regenerated_chunks: usize,
    /// Chunks whose stored xPos/zPos differ from their slot. 1.6.4 logs "relocating" but, due to a vanilla bug
    /// (it fixes the root compound, not Level), keeps the stored position.
    pub misplaced_chunks: usize,
}

#[derive(Clone, Debug, Default)]
pub struct WorldInfo {
    pub folder: String,
    /// The level data 1.6.4 would use (None: it creates a new world in this folder).
    pub level: Option<LevelData>,
    /// Which file that data came from.
    pub level_source: &'static str,
    pub dimensions: Vec<DimensionInfo>,
    pub players: Vec<String>,
    /// Things the user should know but that do not stop an import.
    pub warnings: Vec<String>,
    /// Problems that make the world unusable in 1.6.4.
    pub errors: Vec<String>,
    /// What the Rust port can load from this world (entity kinds, block entities, block ids).
    pub rust: crate::rustreport::RustReport,
}

impl WorldInfo {
    pub fn level_name(&self) -> String {
        self.level
            .as_ref()
            .map(|l| l.level_name.to_string_lossy())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| self.folder.clone())
    }
}

/// An in-memory view of a world's files (from a folder or a zip), keyed by '/'-separated relative path.
pub struct WorldFiles {
    pub folder: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

impl WorldFiles {
    /// Read a world folder (the directory containing level.dat).
    pub fn from_dir(dir: &Path) -> Result<Self, String> {
        if !dir.join("level.dat").is_file() && !dir.join("level.dat_old").is_file() {
            return Err(format!("{} has no level.dat: not a Minecraft world folder", dir.display()));
        }
        let mut files = BTreeMap::new();
        collect(dir, dir, &mut files)?;
        let folder = dir.file_name().map_or("world".into(), |n| n.to_string_lossy().into_owned());
        Ok(Self { folder, files })
    }

    /// Read a world from a zip: the world is the directory in the archive that holds level.dat.
    pub fn from_zip(path: &Path) -> Result<Self, String> {
        let f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("not a readable zip: {e}"))?;
        let names: Vec<String> = zip
            .file_names()
            .map(|n| n.map(|n| n.into_owned()))
            .collect::<Result<_, _>>()
            .map_err(|e| format!("unreadable zip entry name: {e}"))?;
        let level = names
            .iter()
            .filter(|n| n.ends_with("level.dat") || n.ends_with("level.dat_old"))
            .min_by_key(|n| n.matches('/').count())
            .ok_or("the zip contains no level.dat")?;
        let prefix = level.rsplit_once('/').map_or(String::new(), |(p, _)| format!("{p}/"));
        let mut files = BTreeMap::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let name = entry.name().map_err(|e| format!("unreadable zip entry name: {e}"))?.into_owned();
            if entry.is_dir() || !name.starts_with(&prefix) {
                continue;
            }
            if entry.enclosed_name().is_none() {
                return Err(format!("unsafe path in zip: {name}"));
            }
            let rel = name[prefix.len()..].to_owned();
            check_relative_path(&rel).map_err(|e| format!("unsafe path in zip: {name} ({e})"))?;
            let mut buf = Vec::new();
            entry.read_to_end(&mut buf).map_err(|e| format!("{name}: {e}"))?;
            files.insert(rel, buf);
        }
        let folder = prefix
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .map_or_else(|| path.file_stem().map_or("world".into(), |s| s.to_string_lossy().into_owned()), str::to_owned);
        Ok(Self { folder, files })
    }

    /// Inspect the world the way 1.6.4 would read it.
    pub fn inspect(&self) -> WorldInfo {
        let mut info = WorldInfo { folder: self.folder.clone(), ..Default::default() };
        let primary = self.files.get("level.dat").map(Vec::as_slice);
        let old = self.files.get("level.dat_old").map(Vec::as_slice);
        match load_level(primary, old) {
            LevelLoad::Loaded { data, from_old, data_missing, primary_error } => {
                if from_old {
                    info.warnings.push(match primary_error {
                        Some(e) => format!("level.dat is unusable ({e}); 1.6.4 falls back to level.dat_old"),
                        None => "level.dat is missing; 1.6.4 uses level.dat_old".into(),
                    });
                }
                if data_missing {
                    info.warnings.push(
                        "level data has no Data compound: 1.6.4 loads it with defaults (seed 0, spawn 0,0,0)".into(),
                    );
                }
                if data.version != ANVIL_VERSION {
                    info.warnings.push(format!("level format version {} (1.6.4 writes {ANVIL_VERSION})", data.version));
                }
                info.level_source = if from_old { "level.dat_old" } else { "level.dat" };
                info.level = Some(*data);
            }
            LevelLoad::NewWorld { primary_error, old_error } => info.errors.push(format!(
                "no usable level data (level.dat: {}, level.dat_old: {}): 1.6.4 would create a NEW world with a new \
                 seed in this folder",
                primary_error.as_deref().unwrap_or("missing"),
                old_error.as_deref().unwrap_or("missing")
            )),
            LevelLoad::Crash(e) => info.errors.push(format!("1.6.4 crashes reading the level data ({e})")),
        }

        let mut dims: BTreeMap<&str, DimensionInfo> = BTreeMap::new();
        let mut mcr = 0;
        for (path, bytes) in &self.files {
            let (dim, file) = match path.rsplit_once("region/") {
                Some((d, f)) if !f.contains('/') => (d, f),
                _ => continue,
            };
            let dim_name = match dim {
                "" => "Overworld",
                "DIM-1/" => "Nether",
                "DIM1/" => "The End",
                other => other.trim_end_matches('/'),
            };
            if file.ends_with(".mcr") {
                mcr += 1;
                continue;
            }
            if !file.ends_with(".mca") {
                continue;
            }
            let d = dims.entry(dim_name).or_insert_with(|| DimensionInfo { name: dim_name.into(), ..Default::default() });
            d.region_files += 1;
            inspect_region(path, file, bytes, d, &mut info);
        }
        info.dimensions = dims.into_values().collect();
        if mcr > 0 && info.dimensions.is_empty() {
            info.warnings.push(format!(
                "{mcr} old McRegion (.mcr) files and no Anvil files: 1.6.4 converts the world on first load"
            ));
        }

        for (path, bytes) in &self.files {
            if let Some(name) = path.strip_prefix("players/").and_then(|p| p.strip_suffix(".dat")) {
                match nbt::read_compressed(bytes) {
                    Ok(_) => info.players.push(name.to_owned()),
                    Err(e) => info.warnings.push(format!(
                        "player file {path} is unreadable ({}): that player starts fresh",
                        e.java_name()
                    )),
                }
            }
        }
        info.rust = crate::rustreport::scan(self);
        info
    }

    pub fn total_bytes(&self) -> u64 {
        self.files.values().map(|b| b.len() as u64).sum()
    }
}

fn collect(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    for entry in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        // Never follow links or junctions out of the world (and never loop).
        if meta.file_type().is_symlink() || is_reparse_point(&meta) {
            return Err(format!("{} is a link or junction; copy the real world folder instead", path.display()));
        }
        if meta.is_dir() {
            collect(root, &path, out)?;
        } else {
            let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            out.insert(rel, bytes);
        }
    }
    Ok(())
}

fn inspect_region(path: &str, file: &str, bytes: &[u8], d: &mut DimensionInfo, info: &mut WorldInfo) {
    let len = bytes.len();
    if (4096..8192).contains(&len) {
        info.errors.push(format!("{path}: {len} bytes - 1.6.4 crashes when opening this region file"));
        return;
    }
    if !len.is_multiple_of(4096) && len >= 8192 {
        info.warnings.push(format!(
            "{path}: length {len} is not a multiple of 4096 - opening it, 1.6.4 overwrites the first {} bytes of \
             its chunk table with zeros (vanilla bug), losing those chunks",
            len % 4096
        ));
    }
    // Region coordinates from the file name: r.<x>.<z>.mca
    let coords: Vec<i32> = file.split('.').filter_map(|p| p.parse().ok()).collect();
    // Simulate the game's view on a copy (the original's constructor may write to the file).
    let Ok(mut region) = RegionFile::open(MemFile::new(bytes.to_vec()), Box::new(|| 0)) else {
        info.errors.push(format!("{path}: 1.6.4 crashes when opening this region file"));
        return;
    };
    let mut crashes = 0;
    for z in 0..32 {
        for x in 0..32 {
            if !region.has_chunk(x, z).unwrap_or(false) {
                continue;
            }
            // RegionFile.getChunkInputStream returned null: the chunk is generated afresh.
            let Some(stream) = region.chunk_stream(x, z) else {
                d.regenerated_chunks += 1;
                continue;
            };
            // AnvilChunkStorage.loadChunk: NbtIo.read on the stream; any Exception -> null -> regenerated;
            // an Error (OutOfMemoryError) crashes the server.
            let root = match stream.read_nbt() {
                Ok(root) => root,
                Err(NbtError::OutOfMemory) => {
                    crashes += 1;
                    continue;
                }
                Err(_) => {
                    d.regenerated_chunks += 1;
                    continue;
                }
            };
            // Missing "Level" or "Level.Sections" (or a wrongly typed Level): skipped, regenerated.
            let level = match root.compound.get("Level") {
                Some(Nbt::Compound(l)) if l.contains("Sections") => l,
                _ => {
                    d.regenerated_chunks += 1;
                    continue;
                }
            };
            d.chunks += 1;
            if let [rx, rz] = coords.as_slice() {
                let want = (rx * 32 + x, rz * 32 + z);
                if (level.get_int("xPos"), level.get_int("zPos")) != (Some(want.0), Some(want.1)) {
                    d.misplaced_chunks += 1;
                }
            }
        }
    }
    if crashes > 0 {
        info.errors.push(format!(
            "{path}: {crashes} chunk(s) make 1.6.4 run out of memory (OutOfMemoryError) and crash"
        ));
    }
    if d.regenerated_chunks > 0 {
        info.warnings.push(format!(
            "{} chunk(s) in {} cannot be loaded by 1.6.4: it regenerates them, and the new terrain overwrites them \
             on the next save",
            d.regenerated_chunks, d.name
        ));
    }
    if d.misplaced_chunks > 0 {
        info.warnings.push(format!(
            "{} chunk(s) in {} are stored at the wrong position: 1.6.4 logs \"relocating\" but (vanilla bug) keeps \
             the stored position",
            d.misplaced_chunks, d.name
        ));
    }
}

/// Where an imported world goes.
#[derive(Clone, Debug)]
pub enum Destination {
    /// `<client game dir>/saves/<folder>` (single-player).
    ClientSaves(PathBuf),
    /// `<server dir>/<folder>`, and `level-name=<folder>` in server.properties.
    Server(PathBuf),
}

/// Copy the world byte-for-byte to a new folder (never overwriting) and verify every file afterwards.
/// Returns the folder it was written to.
pub fn import(world: &WorldFiles, dest: &Destination) -> Result<PathBuf, String> {
    let (parent, server_dir) = match dest {
        Destination::ClientSaves(game_dir) => (game_dir.join("saves"), None),
        Destination::Server(dir) => (dir.clone(), Some(dir.clone())),
    };
    std::fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
    let mut name = sanitize(&world.folder);
    let mut target = parent.join(&name);
    let mut n = 2;
    while target.exists() {
        name = format!("{}-{n}", sanitize(&world.folder));
        target = parent.join(&name);
        n += 1;
    }
    // Validate every path before writing anything.
    let mut seen = std::collections::HashSet::new();
    for rel in world.files.keys() {
        check_relative_path(rel).map_err(|e| format!("refusing to import {rel}: {e}"))?;
        if !seen.insert(rel.to_lowercase()) {
            return Err(format!("refusing to import: two files differ only in case ({rel})"));
        }
    }
    std::fs::create_dir(&target).map_err(|e| format!("{}: {e}", target.display()))?;
    let result = write_and_verify(world, &target);
    if result.is_err() {
        // The folder is new and only holds what we just wrote: remove the partial import.
        let _ = std::fs::remove_dir_all(&target);
    }
    result?;
    if let Some(dir) = server_dir {
        set_server_property(&dir, "level-name", &name)?;
    }
    Ok(target)
}

fn write_and_verify(world: &WorldFiles, target: &Path) -> Result<(), String> {
    for (rel, bytes) in &world.files {
        let path = target.join(rel);
        if !path.starts_with(target) {
            return Err(format!("{rel} would be written outside the world folder"));
        }
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    for (rel, bytes) in &world.files {
        let written = std::fs::read(target.join(rel)).map_err(|e| e.to_string())?;
        if written != *bytes {
            return Err(format!("verification failed for {rel}"));
        }
    }
    Ok(())
}

/// A '/'-separated relative path that cannot leave the folder it is joined to on Windows or Unix.
pub fn check_relative_path(rel: &str) -> Result<(), &'static str> {
    if rel.is_empty() || rel.starts_with('/') {
        return Err("empty or absolute path");
    }
    if rel.contains('\\') || rel.contains(':') || rel.contains('\0') {
        return Err("contains a backslash, colon or NUL");
    }
    for c in rel.split('/') {
        if c.is_empty() || c == "." || c == ".." {
            return Err("empty, . or .. path component");
        }
        if c.ends_with(' ') || c.ends_with('.') {
            return Err("component ends with a space or dot (Windows strips these)");
        }
        let stem = c.split('.').next().unwrap_or("").to_ascii_uppercase();
        let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
            || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4);
        if reserved {
            return Err("Windows device name");
        }
    }
    Ok(())
}

#[cfg(windows)]
fn is_reparse_point(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_meta: &std::fs::Metadata) -> bool {
    false
}

/// Folder names are kept ASCII: the server reads `level-name` from server.properties as ISO-8859-1.
fn sanitize(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || " -_()".contains(c) { c } else { '_' }).collect();
    let s = s.trim().to_owned();
    if s.is_empty() { "world".into() } else { s }
}

fn set_server_property(dir: &Path, key: &str, value: &str) -> Result<(), String> {
    let path = dir.join("server.properties");
    // (SAVE-FIX-D: a file that exists but cannot be read is not replaced by one line: only "not found" starts a new file)
    let text = match std::fs::read(&path) {
        Ok(b) => String::from_utf8(b).map_err(|_| format!("{}: not UTF-8 text", path.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut found = false;
    let mut lines: Vec<String> = text
        .lines()
        .map(|l| {
            if l.split('=').next() == Some(key) {
                found = true;
                format!("{key}={value}")
            } else {
                l.to_owned()
            }
        })
        .collect();
    if !found {
        lines.push(format!("{key}={value}"));
    }
    mc_settings::file::write_atomic_bytes(&path, (lines.join("\n") + "\n").as_bytes()).map_err(|e| e.to_string())
}

/// Import a player data file (`.dat`, GZIP NBT) into a world as `players/<username>.dat`: 1.6.4 identifies
/// players by name (offline accounts). Refuses to overwrite and validates the NBT first.
pub fn import_player(dat: &[u8], world_dir: &Path, username: &str) -> Result<PathBuf, String> {
    let root = nbt::read_compressed(dat).map_err(|e| format!("not a player data file: {}", e.java_name()))?.compound;
    if !root.contains("Pos") || !root.contains("Inventory") {
        return Err("this NBT file has no Pos/Inventory: it does not look like player data".into());
    }
    if username.is_empty() || !username.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("usernames may only contain letters, digits and _".into());
    }
    let dir = world_dir.join("players");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{username}.dat"));
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    std::fs::write(&path, dat).map_err(|e| e.to_string())?;
    Ok(path)
}

/// A file opened in the NBT viewer.
pub enum Inspected {
    /// A single NBT document (GZIP-compressed or raw).
    Nbt { compressed: bool, name: String, root: NbtCompound },
    /// A region file: its chunks, each decoded on demand.
    Region { chunks: Vec<RegionChunk>, warnings: Vec<String> },
}

pub struct RegionChunk {
    pub x: i32,
    pub z: i32,
    pub result: Result<NbtCompound, String>,
}

/// Open any NBT-bearing file for viewing: .mca/.mcr regions, GZIP NBT (.dat), or raw NBT.
pub fn open_for_viewing(path: &Path) -> Result<Inspected, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if ext == "mca" || ext == "mcr" {
        let mut warnings = Vec::new();
        if !bytes.len().is_multiple_of(4096) {
            warnings.push(format!("length {} is not a multiple of 4096 (see the import report)", bytes.len()));
        }
        let mut region = RegionFile::open(MemFile::new(bytes), Box::new(|| 0))
            .map_err(|e| format!("1.6.4 cannot open this region file ({})", e.java_class()))?;
        let mut chunks = Vec::new();
        for z in 0..32 {
            for x in 0..32 {
                if !region.has_chunk(x, z).unwrap_or(false) {
                    continue;
                }
                // Read exactly as the game loads a chunk.
                let result = match region.chunk_stream(x, z) {
                    None => Err("unreadable chunk header".into()),
                    Some(s) => s.read_nbt().map(|r| r.compound).map_err(|e| e.java_name()),
                };
                chunks.push(RegionChunk { x, z, result });
            }
        }
        return Ok(Inspected::Region { chunks, warnings });
    }
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let root = nbt::read_compressed(&bytes).map_err(|e| e.java_name())?;
        return Ok(Inspected::Nbt { compressed: true, name: root.name.to_string_lossy(), root: root.compound });
    }
    let root = nbt::read(&bytes).map_err(|e| format!("not NBT data ({})", e.java_name()))?;
    Ok(Inspected::Nbt { compressed: false, name: root.name.to_string_lossy(), root: root.compound })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SAVE-FIX-D F12: an unreadable server.properties is not replaced by one line, and a failing write leaves the old file whole.
    #[test]
    fn set_server_property_never_replaces_what_it_cannot_read_and_writes_atomically() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("server.properties");
        // a folder stands in for a file a scanner holds
        std::fs::create_dir(&path).unwrap();
        assert!(set_server_property(d.path(), "level-name", "w").is_err());
        assert!(path.is_dir(), "left as it is");
        std::fs::remove_dir(&path).unwrap();
        // not UTF-8 text (an ISO-8859-1 level-name): refused, not replaced
        std::fs::write(&path, b"level-name=caf\xe9\n").unwrap();
        assert!(set_server_property(d.path(), "motd", "x").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"level-name=caf\xe9\n");
        // a failing temporary file leaves the old content whole
        std::fs::write(&path, b"level-name=a\nmotd=keep\n").unwrap();
        std::fs::create_dir(d.path().join("server.properties.tmp")).unwrap();
        assert!(set_server_property(d.path(), "level-name", "b").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"level-name=a\nmotd=keep\n");
        std::fs::remove_dir(d.path().join("server.properties.tmp")).unwrap();
        set_server_property(d.path(), "level-name", "b").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "level-name=b\nmotd=keep\n");
        // a missing file starts a new one
        let d2 = tempfile::tempdir().unwrap();
        set_server_property(d2.path(), "level-name", "n").unwrap();
        assert_eq!(std::fs::read_to_string(d2.path().join("server.properties")).unwrap(), "level-name=n\n");
    }
    use mc_core::nbt::{NamedCompound, NbtList};
    use mc_jvm::JString;

    fn gz(c: NbtCompound) -> Vec<u8> {
        mc_core::compression::gzip_compress(&nbt::write(&NamedCompound { name: JString::new(), compound: c }).unwrap())
    }

    fn chunk(x: i32, z: i32) -> Vec<u8> {
        let mut level = NbtCompound::new();
        level.put("xPos", Nbt::Int(x));
        level.put("zPos", Nbt::Int(z));
        level.put("Sections", Nbt::List(NbtList::new()));
        let mut root = NbtCompound::new();
        root.put("Level", Nbt::Compound(level));
        nbt::write(&NamedCompound { name: JString::new(), compound: root }).unwrap()
    }

    fn synthetic_world() -> WorldFiles {
        let mut data = NbtCompound::new();
        data.put("LevelName", Nbt::String("Test World".into()));
        data.put("RandomSeed", Nbt::Long(-42));
        data.put("GameType", Nbt::Int(1));
        data.put("version", Nbt::Int(ANVIL_VERSION));
        let mut root = NbtCompound::new();
        root.put("Data", Nbt::Compound(data));
        let mut region = RegionFile::open(MemFile::default(), Box::new(|| 7)).unwrap();
        region.write_chunk_nbt(0, 0, &chunk(32, 64)).unwrap(); // r.1.2 -> chunk (32, 64): correct
        region.write_chunk_nbt(5, 1, &chunk(0, 0)).unwrap(); // misplaced
        let mut player = NbtCompound::new();
        player.put("Pos", Nbt::List(NbtList::new()));
        player.put("Inventory", Nbt::List(NbtList::new()));
        let mut files = BTreeMap::new();
        files.insert("level.dat".into(), gz(root));
        files.insert("region/r.1.2.mca".into(), region.into_inner().data);
        files.insert("DIM-1/region/r.0.0.mca".into(), vec![0u8; 8192 + 100]); // padding bug length
        files.insert("players/Steve.dat".into(), gz(player));
        WorldFiles { folder: "Test World".into(), files }
    }

    #[test]
    fn inspects_level_regions_players_and_vanilla_hazards() {
        let info = synthetic_world().inspect();
        assert!(info.errors.is_empty(), "{:?}", info.errors);
        assert_eq!(info.level_name(), "Test World");
        let level = info.level.as_ref().unwrap();
        assert_eq!(level.seed, -42);
        assert_eq!(level.game_mode_name(), "Creative");
        assert_eq!(info.level_source, "level.dat");
        assert_eq!(info.players, vec!["Steve".to_string()]);
        let over = info.dimensions.iter().find(|d| d.name == "Overworld").unwrap();
        assert_eq!((over.region_files, over.chunks, over.misplaced_chunks), (1, 2, 1));
        assert!(info.warnings.iter().any(|w| w.contains("not a multiple of 4096")), "{:?}", info.warnings);
        assert!(info.warnings.iter().any(|w| w.contains("wrong position")), "{:?}", info.warnings);
    }

    #[test]
    fn reports_what_vanilla_does_with_damaged_data() {
        let mut w = synthetic_world();
        // A damaged zlib checksum: a large chunk still loads in vanilla (its checksum sits in a later 512-byte
        // input fill that NBT parsing never needs) ...
        let mut region = RegionFile::open(MemFile::default(), Box::new(|| 7)).unwrap();
        let mut big = NbtCompound::new();
        let mut level = NbtCompound::new();
        level.put("xPos", Nbt::Int(0));
        level.put("zPos", Nbt::Int(0));
        level.put("Sections", Nbt::List(NbtList::new()));
        let rng = mc_jvm::JavaRandom::new(1);
        let mut noise = vec![0u8; 3000];
        rng.next_bytes(&mut noise);
        level.put("Noise", Nbt::ByteArray(noise));
        big.put("Level", Nbt::Compound(level));
        let mut z = mc_core::compression::zlib_compress(&nbt::write(&NamedCompound { name: JString::new(), compound: big }).unwrap());
        assert!(z.len() > 1024);
        let n = z.len();
        z[n - 1] ^= 0xff;
        region.write_chunk(0, 0, &z).unwrap();
        // ... while a small one is rejected: the whole stream is one fill, the checksum is checked (regenerated).
        let mut small = mc_core::compression::zlib_compress(&chunk(3, 0));
        let n = small.len();
        small[n - 1] ^= 0xff;
        region.write_chunk(3, 0, &small).unwrap();
        // ... a chunk without Sections is skipped and regenerated ...
        let mut no_sections = NbtCompound::new();
        let mut level = NbtCompound::new();
        level.put("xPos", Nbt::Int(1));
        level.put("zPos", Nbt::Int(0));
        no_sections.put("Level", Nbt::Compound(level));
        let raw = nbt::write(&NamedCompound { name: JString::new(), compound: no_sections }).unwrap();
        region.write_chunk_nbt(1, 0, &raw).unwrap();
        // ... and a truncated chunk cannot be read: regenerated.
        let full = mc_core::compression::zlib_compress(&chunk(2, 0));
        region.write_chunk(2, 0, &full[..full.len() / 2]).unwrap();
        w.files.insert("region/r.0.0.mca".into(), region.into_inner().data);
        let info = w.inspect();
        let over = info.dimensions.iter().find(|d| d.name == "Overworld").unwrap();
        assert_eq!(over.region_files, 2);
        assert_eq!((over.chunks, over.regenerated_chunks), (3, 3), "{over:?}");
        assert!(info.warnings.iter().any(|m| m.contains("regenerates")), "{:?}", info.warnings);

        // level.dat unusable (wrong type) -> vanilla falls back to level.dat_old.
        let mut bad = NbtCompound::new();
        bad.put("RandomSeed", Nbt::String("nope".into()));
        let mut root = NbtCompound::new();
        root.put("Data", Nbt::Compound(bad));
        let good = w.files["level.dat"].clone();
        w.files.insert("level.dat".into(), gz(root));
        w.files.insert("level.dat_old".into(), good);
        let info = w.inspect();
        assert_eq!(info.level_source, "level.dat_old");
        assert_eq!(info.level.as_ref().unwrap().seed, -42);
        assert!(info.warnings.iter().any(|m| m.contains("falls back")), "{:?}", info.warnings);

        // Neither usable -> vanilla would make a new world: an error.
        w.files.remove("level.dat_old");
        assert!(w.inspect().errors.iter().any(|e| e.contains("NEW world")));
    }

    #[test]
    fn rejects_regions_that_crash_vanilla() {
        let mut w = synthetic_world();
        w.files.insert("region/r.0.0.mca".into(), vec![0u8; 5000]);
        assert!(w.inspect().errors.iter().any(|e| e.contains("crashes")));
    }

    #[test]
    fn import_copies_byte_for_byte_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let world = synthetic_world();
        let a = import(&world, &Destination::ClientSaves(dir.path().into())).unwrap();
        let b = import(&world, &Destination::ClientSaves(dir.path().into())).unwrap();
        assert_ne!(a, b, "second import must go to a new folder");
        for (rel, bytes) in &world.files {
            assert_eq!(&std::fs::read(a.join(rel)).unwrap(), bytes, "{rel}");
        }
        let srv = dir.path().join("server");
        let s = import(&world, &Destination::Server(srv.clone())).unwrap();
        let props = std::fs::read_to_string(srv.join("server.properties")).unwrap();
        assert!(props.contains(&format!("level-name={}", s.file_name().unwrap().to_string_lossy())));
    }

    #[test]
    fn zip_import_finds_the_world_folder() {
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("w.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (rel, bytes) in &synthetic_world().files {
            z.start_file(format!("My Backup/My World/{rel}"), opts).unwrap();
            std::io::Write::write_all(&mut z, bytes).unwrap();
        }
        z.finish().unwrap();
        let w = WorldFiles::from_zip(&zip_path).unwrap();
        assert_eq!(w.folder, "My World");
        assert_eq!(w.files.len(), synthetic_world().files.len());
        assert_eq!(w.inspect().level_name(), "Test World");
    }

    #[test]
    fn player_import_validates_and_refuses_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let w = synthetic_world();
        let dat = &w.files["players/Steve.dat"];
        let p = import_player(dat, dir.path(), "Alex").unwrap();
        assert_eq!(&std::fs::read(p).unwrap(), dat);
        assert!(import_player(dat, dir.path(), "Alex").is_err());
        assert!(import_player(&w.files["level.dat"], dir.path(), "Bob").is_err(), "level.dat is not player data");
        assert!(import_player(dat, dir.path(), "bad name").is_err());
    }

    #[test]
    fn zip_slip_and_unsafe_names_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let escape = dir.path().join("escape");
        for evil in [
            format!("w/{}/abs.txt", escape.display().to_string().replace('\\', "/")), // drive-absolute
            r"w/a\..\..\..\escape\bs.txt".to_string(),                        // backslash traversal
            "w/../../escape/dots.txt".to_string(),
            "w/region/CON.mca".to_string(),
            "w/region/x.mca ".to_string(),
        ] {
            let zip_path = dir.path().join("evil.zip");
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            for (rel, bytes) in &synthetic_world().files {
                z.start_file(format!("w/{rel}"), opts).unwrap();
                std::io::Write::write_all(&mut z, bytes).unwrap();
            }
            z.start_file(evil.as_str(), opts).unwrap();
            std::io::Write::write_all(&mut z, b"pwned").unwrap();
            z.finish().unwrap();
            if let Ok(w) = WorldFiles::from_zip(&zip_path) {
                // Even if a reader accepted it, import must refuse before writing anything.
                assert!(import(&w, &Destination::ClientSaves(dir.path().join("game"))).is_err(), "{evil}");
            }
            assert!(!escape.exists(), "wrote outside the target for {evil}");
        }
        // A manually built WorldFiles is validated too.
        let mut w = synthetic_world();
        w.files.insert("region/Foo.mca".into(), vec![]);
        w.files.insert("region/foo.mca".into(), vec![]);
        let game = dir.path().join("game2");
        assert!(import(&w, &Destination::ClientSaves(game.clone())).is_err(), "case collision");
        assert!(!game.join("saves").join("Test World").exists(), "partial import left behind");
    }

    #[test]
    fn relative_path_rules() {
        for ok in ["level.dat", "region/r.0.0.mca", "DIM-1/region/r.0.0.mca", "data/villages.dat"] {
            assert!(check_relative_path(ok).is_ok(), "{ok}");
        }
        for bad in ["", "/etc/passwd", "a/../b", "a//b", "./a", "C:/x", r"a\b", "nul.txt", "COM1", "a. ", "x/"] {
            assert!(check_relative_path(bad).is_err(), "{bad:?}");
        }
    }

    /// A real world generated by the original game (the named server from the launcher test).
    #[test]
    #[ignore]
    fn inspects_a_world_written_by_the_original_game() {
        let layout = crate::game::Layout::discover().unwrap();
        let dir = layout.root.join("run").join("server-named").join("world");
        let w = WorldFiles::from_dir(&dir).expect("run the launcher server test first");
        let info = w.inspect();
        assert!(info.errors.is_empty(), "{:?}", info.errors);
        assert_eq!(info.level.as_ref().map(|l| l.version), Some(ANVIL_VERSION));
        let over = info.dimensions.iter().find(|d| d.name == "Overworld").unwrap();
        assert!(over.chunks > 100 && over.regenerated_chunks == 0 && over.misplaced_chunks == 0, "{over:?}");
        println!("{info:#?}");
    }
}
