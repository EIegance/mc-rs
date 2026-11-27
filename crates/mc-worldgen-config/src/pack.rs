//! Packs (world gen project, WG-F5): a `.mcwg` file is a zip with a world gen config and its custom biomes, for sharing. Data only: nothing in a
//! pack is ever run, and nothing is extracted to disk (the entries are read into memory with size limits).
//!
//! Layout (see `docs/extensions/worldgen/PACKS.md`): `manifest.json`, `config.json`, `biomes.json`, optionally `preview.png`. The zip is
//! deterministic (sorted entries, fixed timestamps, fixed compression), so one config and one set of texts always give the same bytes.
//!
//! * [`write_pack`] / [`read_pack`]: build and check a pack. Reading validates the manifest, runs the config `format` migrations, validates the
//!   config and checks that `biomes.json` agrees with the config's biomes. Unknown entries are ignored with a warning; unsafe entry names
//!   (zip-slip), oversized entries and too many entries are refused.
//! * [`plan_import`]: map the pack's custom biome ids onto a world's `biome_ids.json` by NAME and rewrite the config's references.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::biome_registry::{valid_name, BiomeRegistry, FIRST_CUSTOM_BIOME, LAST_CUSTOM_BIOME, VANILLA_BIOME_NAMES};
use crate::canonical;
use crate::document::{ConfigError, MigrationStep, WorldgenConfig, FIRST_FORMAT, MIGRATIONS};
use crate::store::ENGINE_VERSION;
use crate::types::GenConfig;

/// The pack layout version this code writes and reads.
pub const PACK_FORMAT: u32 = 1;
/// The file extension of a pack (without the dot).
pub const EXTENSION: &str = "mcwg";

pub const MANIFEST: &str = "manifest.json";
pub const CONFIG: &str = "config.json";
pub const BIOMES: &str = "biomes.json";
pub const PREVIEW: &str = "preview.png";
/// The folder of the sculpted stamps (WG-T3): `worldgen/stamps/<name>.stamp`.
pub const STAMP_DIR: &str = "worldgen/stamps/";

/// A pack file bigger than this is refused unread.
pub const MAX_PACK_BYTES: u64 = 16 << 20;
/// The most entries a pack may hold (known and unknown).
pub const MAX_ENTRIES: usize = 32 + crate::stamps::MAX_PACK_STAMPS;
/// The most characters of the text fields.
pub const MAX_NAME: usize = 64;
pub const MAX_AUTHOR: usize = 64;
pub const MAX_DESCRIPTION: usize = 2000;
const MAX_PREVIEW_SIDE: u32 = 1024;

/// The known entries and the most bytes each may inflate to.
const LIMITS: [(&str, u64); 4] = [(MANIFEST, 64 << 10), (CONFIG, 8 << 20), (BIOMES, 1 << 20), (PREVIEW, 4 << 20)];

fn limit_of(name: &str) -> Option<u64> {
    LIMITS.iter().find(|(n, _)| *n == name).map(|(_, l)| *l)
}

/// Why a pack could not be written or read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackError {
    Io(String),
    /// Not a zip, or a damaged one.
    Zip(String),
    /// A size limit was hit (the pack, an entry, the entry count).
    TooBig(String),
    /// An entry name that could leave the pack's folder (`../x`, `/x`, `a\b`, `C:x` ...).
    UnsafePath(String),
    /// A required entry is missing.
    Missing(&'static str),
    /// The manifest (or a text field) is wrong.
    Manifest(String),
    /// The pack or its config is from a newer version of the game.
    Format(String),
    /// `biomes.json` is wrong or disagrees with the config.
    Biomes(String),
    /// The config does not load or validate.
    Config(ConfigError),
    /// The preview is not a PNG of a sane size.
    Preview(String),
}

impl fmt::Display for PackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PackError::Io(m) => write!(f, "{m}"),
            PackError::Zip(m) => write!(f, "not a usable pack (zip): {m}"),
            PackError::TooBig(m) => write!(f, "too big: {m}"),
            PackError::UnsafePath(n) => write!(f, "the pack has an unsafe entry name \"{n}\" and was refused"),
            PackError::Missing(n) => write!(f, "the pack has no {n}"),
            PackError::Manifest(m) => write!(f, "{MANIFEST}: {m}"),
            PackError::Format(m) => write!(f, "{m}"),
            PackError::Biomes(m) => write!(f, "{BIOMES}: {m}"),
            PackError::Config(e) => write!(f, "{CONFIG}: {e}"),
            PackError::Preview(m) => write!(f, "{PREVIEW}: {m}"),
        }
    }
}

impl std::error::Error for PackError {}

impl From<ConfigError> for PackError {
    fn from(e: ConfigError) -> Self {
        PackError::Config(e)
    }
}

/// The texts a person gives a pack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackMeta {
    pub name: String,
    pub author: String,
    pub description: String,
}

/// The parsed manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub pack_format: u32,
    pub name: String,
    pub author: String,
    pub description: String,
    /// The `format` of the config.json as written (before any migration).
    pub config_format: u32,
    pub engine: u32,
    /// SHA-256 (64 hex digits) of the config's hash input at export time.
    pub config_hash: String,
    pub created_by: String,
}

/// One custom biome the pack brings (from `biomes.json`; the full definition is in the config's `band_biomes`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackBiome {
    pub name: String,
    pub id: i32,
    pub title: String,
}

/// One stamp a pack carries (already registered in the stamp library).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackStamp {
    pub name: String,
    pub sha: String,
}

/// A pack that was read and checked.
#[derive(Clone, Debug)]
pub struct Pack {
    pub manifest: Manifest,
    /// Migrated to the current format and validated.
    pub config: WorldgenConfig,
    /// By id.
    pub biomes: Vec<PackBiome>,
    pub preview: Option<Vec<u8>>,
    /// The sculpted stamps of the pack (WG-T3), registered in [`crate::stamps`]; every stamp the config refers to is among them.
    pub stamps: Vec<PackStamp>,
    /// Things worth telling the person that did not stop the import (unknown files, a migration, an edited config).
    pub warnings: Vec<String>,
    /// The pack's config was written in an older config format and upgraded.
    pub migrated: bool,
}

// ------------------------------------------------------------------------------------------------------------------------------ writing

fn check_text(what: &str, text: &str, max: usize, multiline: bool, required: bool) -> Result<(), PackError> {
    if required && text.trim().is_empty() {
        return Err(PackError::Manifest(format!("{what} must not be empty")));
    }
    if text.chars().count() > max {
        return Err(PackError::Manifest(format!("{what} is longer than {max} characters")));
    }
    if text.chars().any(|c| c.is_control() && !(multiline && c == '\n')) {
        return Err(PackError::Manifest(format!("{what} must not hold control characters")));
    }
    Ok(())
}

fn biome_list(gen: &GenConfig) -> Vec<PackBiome> {
    let mut v: Vec<PackBiome> = gen.band_biomes.iter().map(|b| PackBiome { name: b.name.clone(), id: b.id, title: b.title.clone() }).collect();
    v.sort_by_key(|b| b.id);
    v
}

/// The bytes of a pack for `cfg`. The config must validate. `created_by` is the app and version text (`"World Studio 0.6.0"`). The same inputs
/// give the same bytes. `preview` is an optional PNG (the Studio's map).
pub fn write_pack(cfg: &WorldgenConfig, meta: &PackMeta, created_by: &str, preview: Option<&[u8]>) -> Result<Vec<u8>, PackError> {
    let issues = cfg.validate();
    if !issues.is_empty() {
        return Err(ConfigError::Invalid(issues).into());
    }
    let name = meta.name.trim();
    check_text("name", name, MAX_NAME, false, true)?;
    check_text("author", meta.author.trim(), MAX_AUTHOR, false, false)?;
    check_text("description", meta.description.trim(), MAX_DESCRIPTION, true, false)?;
    check_text("created_by", created_by, MAX_NAME, false, false)?;
    if let Some(png) = preview {
        check_png(png)?;
    }
    // the stamps the config refers to travel in the pack (from the library, by sha)
    let mut stamp_files: Vec<(String, std::sync::Arc<Vec<u8>>)> = Vec::new();
    for r in crate::stamps::referenced(&cfg.gen) {
        if stamp_files.iter().any(|(n, _)| *n == format!("{STAMP_DIR}{}.stamp", r.name)) {
            return Err(PackError::Manifest(format!("two different stamps are both called \"{}\"", r.name)));
        }
        let bytes = crate::stamps::raw(&r.sha).ok_or_else(|| PackError::Manifest(format!("the stamp \"{}\" ({}) is not in the library", r.name, r.sha)))?;
        stamp_files.push((format!("{STAMP_DIR}{}.stamp", r.name), bytes));
    }
    if stamp_files.len() > crate::stamps::MAX_PACK_STAMPS {
        return Err(PackError::TooBig(format!("{} stamps (a pack holds at most {})", stamp_files.len(), crate::stamps::MAX_PACK_STAMPS)));
    }
    stamp_files.sort_by(|a, b| a.0.cmp(&b.0));
    let biomes: Vec<Value> = biome_list(&cfg.gen).iter().map(|b| json!({"name": b.name, "id": b.id, "title": b.title})).collect();
    let manifest = json!({
        "pack_format": PACK_FORMAT,
        "name": name,
        "author": meta.author.trim(),
        "description": meta.description.trim(),
        "config_format": cfg.format(),
        "engine": ENGINE_VERSION,
        "config_hash": cfg.content_hash_full(),
        "created_by": created_by,
    });
    let manifest_text = canonical::pretty(&manifest);
    let biomes_text = canonical::pretty(&json!({"format": 1, "biomes": biomes}));
    let config_text = cfg.version_file_json();

    // sorted by entry name
    let mut entries: Vec<(&str, &[u8], bool)> = vec![
        (BIOMES, biomes_text.as_bytes(), true),
        (CONFIG, config_text.as_bytes(), true),
        (MANIFEST, manifest_text.as_bytes(), true),
    ];
    if let Some(png) = preview {
        entries.push((PREVIEW, png, false));
    }
    let zip_err = |e: zip::result::ZipError| PackError::Zip(e.to_string());
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (entry, bytes) in &stamp_files {
        entries.push((entry.as_str(), bytes.as_slice(), true));
    }
    for (entry, bytes, deflate) in entries {
        let method = if deflate { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(method)
            .compression_level(deflate.then_some(6))
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(0o644);
        zip.start_file(entry, options).map_err(zip_err)?;
        zip.write_all(bytes).map_err(|e| PackError::Io(e.to_string()))?;
    }
    let out = zip.finish().map_err(zip_err)?.into_inner();
    if out.len() as u64 > MAX_PACK_BYTES {
        return Err(PackError::TooBig(format!("the pack would be {} bytes (the limit is {MAX_PACK_BYTES})", out.len())));
    }
    Ok(out)
}

/// Writes `bytes` to `path` and syncs them to the disk before returning (S3: a rename of an unsynced temporary file can survive a power cut
/// while its data does not, which leaves a zero-filled file under the final name).
pub fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut f = std::fs::File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// Write a pack file (next to its name, then renamed into place).
pub fn write_pack_file(path: &Path, cfg: &WorldgenConfig, meta: &PackMeta, created_by: &str, preview: Option<&[u8]>) -> Result<(), PackError> {
    let bytes = write_pack(cfg, meta, created_by, preview)?;
    let tmp = path.with_extension("mcwg.tmp");
    write_synced(&tmp, &bytes).map_err(|e| PackError::Io(format!("{}: {e}", tmp.display())))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        PackError::Io(format!("{}: {e}", path.display()))
    })
}

// ------------------------------------------------------------------------------------------------------------------------------ reading

/// Whether `name` is a plain relative path inside the pack: no `..`, no absolute or drive paths, no backslashes, no control characters.
pub fn safe_entry_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 200 || name.starts_with('/') || name.contains('\\') || name.contains(':') || name.chars().any(char::is_control) {
        return false;
    }
    let trimmed = name.strip_suffix('/').unwrap_or(name);
    !trimmed.is_empty() && trimmed.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

pub fn check_png(png: &[u8]) -> Result<(), PackError> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if png.len() < 33 || png[..8] != SIG || &png[12..16] != b"IHDR" {
        return Err(PackError::Preview("not a PNG file".into()));
    }
    let w = u32::from_be_bytes(png[16..20].try_into().expect("4 bytes"));
    let h = u32::from_be_bytes(png[20..24].try_into().expect("4 bytes"));
    if w == 0 || h == 0 || w > MAX_PREVIEW_SIDE || h > MAX_PREVIEW_SIDE {
        return Err(PackError::Preview(format!("the picture is {w}x{h}; at most {MAX_PREVIEW_SIDE}x{MAX_PREVIEW_SIDE}")));
    }
    if png.len() as u64 > limit_of(PREVIEW).unwrap_or(0) {
        return Err(PackError::TooBig(format!("{PREVIEW} is over {} bytes", limit_of(PREVIEW).unwrap_or(0))));
    }
    Ok(())
}

/// Read and check pack bytes.
pub fn read_pack(bytes: &[u8]) -> Result<Pack, PackError> {
    read_pack_with(bytes, FIRST_FORMAT, MIGRATIONS)
}

/// [`read_pack`] with an explicit config migration table (the mechanism is tested with a fake older format).
pub fn read_pack_with(bytes: &[u8], first: u32, steps: &[MigrationStep]) -> Result<Pack, PackError> {
    if bytes.len() as u64 > MAX_PACK_BYTES {
        return Err(PackError::TooBig(format!("the pack is {} bytes (the limit is {MAX_PACK_BYTES})", bytes.len())));
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| PackError::Zip(e.to_string()))?;
    if archive.len() > MAX_ENTRIES {
        return Err(PackError::TooBig(format!("the pack has {} entries (the limit is {MAX_ENTRIES})", archive.len())));
    }
    // names first: one unsafe name refuses the whole pack, whether we would read it or not
    let mut warnings = Vec::new();
    let mut known: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut stamp_entries: Vec<(String, usize)> = Vec::new();
    let mut seen = BTreeSet::new();
    for i in 0..archive.len() {
        let f = archive.by_index_raw(i).map_err(|e| PackError::Zip(e.to_string()))?;
        let name = f.name().map_err(|_| PackError::UnsafePath("(a name that is not text)".into()))?.to_string();
        if !safe_entry_name(&name) {
            return Err(PackError::UnsafePath(name.chars().filter(|c| !c.is_control()).take(80).collect()));
        }
        if !seen.insert(name.clone()) {
            return Err(PackError::Zip(format!("the entry \"{name}\" is there twice")));
        }
        if f.is_dir() {
            continue;
        }
        if name.starts_with(STAMP_DIR) && name.ends_with(".stamp") {
            if f.size() > crate::stamps::MAX_STAMP_BYTES as u64 {
                return Err(PackError::TooBig(format!("{name} is {} bytes (the limit is {})", f.size(), crate::stamps::MAX_STAMP_BYTES)));
            }
            stamp_entries.push((name[STAMP_DIR.len()..name.len() - ".stamp".len()].to_string(), i));
            continue;
        }
        match LIMITS.iter().find(|(n, _)| *n == name) {
            Some((n, limit)) => {
                if f.size() > *limit {
                    return Err(PackError::TooBig(format!("{n} is {} bytes (the limit is {limit})", f.size())));
                }
                known.insert(n, i);
            }
            None => warnings.push(format!("ignored the file \"{name}\" (a pack holds only {MANIFEST}, {CONFIG}, {BIOMES} and {PREVIEW})")),
        }
    }
    let mut read = |name: &'static str| -> Result<Option<Vec<u8>>, PackError> {
        let Some(&i) = known.get(name) else { return Ok(None) };
        let limit = limit_of(name).expect("a known entry");
        let f = archive.by_index(i).map_err(|e| PackError::Zip(e.to_string()))?;
        let mut data = Vec::new();
        // the header's size is only a claim: stop at the limit whatever the stream holds
        f.take(limit + 1).read_to_end(&mut data).map_err(|e| PackError::Zip(format!("{name}: {e}")))?;
        if data.len() as u64 > limit {
            return Err(PackError::TooBig(format!("{name} inflates past {limit} bytes")));
        }
        Ok(Some(data))
    };
    let manifest_bytes = read(MANIFEST)?.ok_or(PackError::Missing(MANIFEST))?;
    let config_bytes = read(CONFIG)?.ok_or(PackError::Missing(CONFIG))?;
    let biomes_bytes = read(BIOMES)?.ok_or(PackError::Missing(BIOMES))?;
    let preview = read(PREVIEW)?;
    drop(read);
    if stamp_entries.len() > crate::stamps::MAX_PACK_STAMPS {
        return Err(PackError::TooBig(format!("{} stamps (a pack holds at most {})", stamp_entries.len(), crate::stamps::MAX_PACK_STAMPS)));
    }
    let mut stamps = Vec::new();
    for (name, i) in &stamp_entries {
        if !crate::stamps::valid_name(name) {
            return Err(PackError::Manifest(format!("\"{name}\" is not a stamp name")));
        }
        let f = archive.by_index(*i).map_err(|e| PackError::Zip(e.to_string()))?;
        let mut data = Vec::new();
        f.take(crate::stamps::MAX_STAMP_BYTES as u64 + 1).read_to_end(&mut data).map_err(|e| PackError::Zip(format!("{name}: {e}")))?;
        let sha = crate::stamps::register(&data).map_err(|e| PackError::Manifest(format!("the stamp \"{name}\": {e}")))?;
        stamps.push(PackStamp { name: name.clone(), sha });
    }

    let manifest = parse_manifest(&manifest_bytes)?;
    let (config, biomes, migrated, more) = load_parts(&config_bytes, &biomes_bytes, manifest.config_format, &manifest.config_hash, first, steps)?;
    warnings.extend(more);
    if let Some(png) = &preview {
        check_png(png)?;
    }
    for r in crate::stamps::referenced(&config.gen) {
        if !stamps.iter().any(|s| s.sha == r.sha) {
            return Err(PackError::Manifest(format!("the config uses the stamp \"{}\" ({}) but the pack does not carry it", r.name, r.sha)));
        }
    }
    Ok(Pack { manifest, config, biomes, preview, stamps, warnings, migrated })
}

/// The world gen part of a pack (the config text, `biomes.json`, the `config_format` and `config_hash` its manifest names): migrated, validated and
/// checked against each other. Shared with the content packs (`.mcsp`, `mc-content`), whose `worldgen/` entries are the same two files.
/// Returns the config, the biomes, whether the config was upgraded and the warnings.
pub fn load_parts(
    config_bytes: &[u8],
    biomes_bytes: &[u8],
    config_format: u32,
    config_hash: &str,
    first: u32,
    steps: &[MigrationStep],
) -> Result<(WorldgenConfig, Vec<PackBiome>, bool, Vec<String>), PackError> {
    let mut warnings = Vec::new();
    let config_text = std::str::from_utf8(config_bytes).map_err(|_| PackError::Config(ConfigError::Json("not UTF-8 text".into())))?;
    let value: Value = serde_json::from_str(config_text).map_err(|e| PackError::Config(ConfigError::Json(e.to_string())))?;
    let written = value.get("format").and_then(Value::as_u64);
    if written != Some(config_format as u64) {
        return Err(PackError::Manifest(format!("config_format is {} but {CONFIG} says format {}", config_format, written.map_or("nothing".to_string(), |f| f.to_string()))));
    }
    let config = WorldgenConfig::from_value_with_migrations(value, first, steps)?;
    let migrated = config_format < config.format();
    let issues = config.validate();
    if !issues.is_empty() {
        return Err(ConfigError::Invalid(issues).into());
    }
    if migrated {
        warnings.push(format!("the config was written in format {config_format} and was upgraded to format {}", config.format()));
    } else if config.content_hash_full() != config_hash {
        warnings.push(format!("{CONFIG} does not match the hash in {MANIFEST}: the pack was changed after it was exported"));
    }
    let biomes = parse_biomes(biomes_bytes, &config.gen)?;
    Ok((config, biomes, migrated, warnings))
}

/// Read a pack file (the size is checked before the file is read).
pub fn read_pack_file(path: &Path) -> Result<Pack, PackError> {
    let len = std::fs::metadata(path).map_err(|e| PackError::Io(format!("{}: {e}", path.display())))?.len();
    if len > MAX_PACK_BYTES {
        return Err(PackError::TooBig(format!("{} is {len} bytes (the limit is {MAX_PACK_BYTES})", path.display())));
    }
    let bytes = std::fs::read(path).map_err(|e| PackError::Io(format!("{}: {e}", path.display())))?;
    read_pack(&bytes)
}

fn parse_manifest(bytes: &[u8]) -> Result<Manifest, PackError> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| PackError::Manifest(format!("not valid JSON: {e}")))?;
    let obj = v.as_object().ok_or_else(|| PackError::Manifest("must be a JSON object".into()))?;
    let num = |key: &str| -> Result<u32, PackError> {
        obj.get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| PackError::Manifest(format!("\"{key}\" is missing or not a whole number")))
    };
    let text = |key: &str, required: bool| -> Result<String, PackError> {
        match obj.get(key) {
            None if !required => Ok(String::new()),
            Some(Value::String(s)) => Ok(s.clone()),
            _ => Err(PackError::Manifest(format!("\"{key}\" is missing or not text"))),
        }
    };
    let pack_format = num("pack_format")?;
    if pack_format > PACK_FORMAT {
        return Err(PackError::Format(format!("pack format {pack_format} was made by a newer version of the game (this one reads up to {PACK_FORMAT})")));
    }
    if pack_format < 1 {
        return Err(PackError::Manifest("\"pack_format\" must be 1 or more".into()));
    }
    let engine = num("engine")?;
    if engine > ENGINE_VERSION {
        return Err(PackError::Format(format!("the pack was made for generator engine {engine}; this game has engine {ENGINE_VERSION}")));
    }
    let m = Manifest {
        pack_format,
        name: text("name", true)?,
        author: text("author", false)?,
        description: text("description", false)?,
        config_format: num("config_format")?,
        engine,
        config_hash: text("config_hash", true)?,
        created_by: text("created_by", false)?,
    };
    check_text("name", m.name.trim(), MAX_NAME, false, true)?;
    check_text("author", &m.author, MAX_AUTHOR, false, false)?;
    check_text("description", &m.description, MAX_DESCRIPTION, true, false)?;
    check_text("created_by", &m.created_by, MAX_NAME, false, false)?;
    if m.config_hash.len() != 64 || !m.config_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(PackError::Manifest("\"config_hash\" must be 64 hex digits".into()));
    }
    Ok(m)
}

fn parse_biomes(bytes: &[u8], gen: &GenConfig) -> Result<Vec<PackBiome>, PackError> {
    let err = |m: String| PackError::Biomes(m);
    let v: Value = serde_json::from_slice(bytes).map_err(|e| err(format!("not valid JSON: {e}")))?;
    match v.get("format").and_then(Value::as_u64) {
        Some(1) => {}
        Some(n) if n > 1 => return Err(PackError::Format(format!("{BIOMES} format {n} is newer than this game understands"))),
        _ => return Err(err("\"format\" must be 1".into())),
    }
    let list = v.get("biomes").and_then(Value::as_array).ok_or_else(|| err("\"biomes\" must be a list".into()))?;
    let mut out = Vec::new();
    for (i, b) in list.iter().enumerate() {
        let name = b.get("name").and_then(Value::as_str).filter(|n| valid_name(n)).ok_or_else(|| err(format!("biomes[{i}].name: 1 to 64 characters of a-z 0-9 _ . : -")))?;
        let id = b
            .get("id")
            .and_then(Value::as_i64)
            .filter(|&id| (FIRST_CUSTOM_BIOME as i64..=LAST_CUSTOM_BIOME as i64).contains(&id))
            .ok_or_else(|| err(format!("biomes[{i}].id: a whole number from {FIRST_CUSTOM_BIOME} to {LAST_CUSTOM_BIOME}")))?;
        let title = b.get("title").and_then(Value::as_str).ok_or_else(|| err(format!("biomes[{i}].title: text")))?;
        out.push(PackBiome { name: name.to_string(), id: id as i32, title: title.to_string() });
    }
    out.sort_by_key(|b| b.id);
    let defined: Vec<(String, i32)> = {
        let mut d: Vec<_> = gen.band_biomes.iter().map(|b| (b.name.clone(), b.id)).collect();
        d.sort_by_key(|x| x.1);
        d
    };
    let listed: Vec<(String, i32)> = out.iter().map(|b| (b.name.clone(), b.id)).collect();
    if listed != defined {
        let show = |l: &[(String, i32)]| if l.is_empty() { "none".to_string() } else { l.iter().map(|(n, i)| format!("{n} ({i})")).collect::<Vec<_>>().join(", ") };
        return Err(err(format!("lists {} but {CONFIG} defines {}", show(&listed), show(&defined))));
    }
    for b in &out {
        if VANILLA_BIOME_NAMES.contains(&b.name.as_str()) {
            return Err(err(format!("\"{}\" is the name of a vanilla biome", b.name)));
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------------------------------------ importing

/// What happens to one custom biome of a pack when it is applied to a world.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiomeOutcome {
    pub name: String,
    pub title: String,
    /// The id in the pack, and the id it gets in the world.
    pub pack_id: i32,
    pub id: i32,
    /// The world has a biome of this name already (it keeps its id; the pack's definition replaces its settings).
    pub existing: bool,
}

impl BiomeOutcome {
    pub fn remapped(&self) -> bool {
        self.pack_id != self.id
    }
}

/// A pack's config ready to apply to a world: the biome ids mapped and the references rewritten.
#[derive(Clone, Debug)]
pub struct ImportPlan {
    pub config: WorldgenConfig,
    pub biomes: Vec<BiomeOutcome>,
}

impl ImportPlan {
    pub fn new_biomes(&self) -> impl Iterator<Item = &BiomeOutcome> {
        self.biomes.iter().filter(|b| !b.existing)
    }

    pub fn remapped_biomes(&self) -> impl Iterator<Item = &BiomeOutcome> {
        self.biomes.iter().filter(|b| b.remapped())
    }
}

/// Map the pack's custom biome ids onto `world`'s registry by name: a name the world has keeps the world's id; a new name keeps its pack id when
/// that is free in the world, else gets the lowest free id from 40. The config's references are rewritten and the result validated.
pub fn plan_import(pack: &Pack, world: &BiomeRegistry) -> Result<ImportPlan, PackError> {
    let mut taken: BTreeSet<i32> = world.entries().map(|(_, id)| id as i32).collect();
    let mut map: BTreeMap<i32, i32> = BTreeMap::new();
    let mut existing: BTreeSet<i32> = BTreeSet::new();
    // 1. a name the world has keeps its id
    for b in &pack.biomes {
        if let Some(id) = world.id(&b.name) {
            if (id as i32) < FIRST_CUSTOM_BIOME as i32 {
                return Err(PackError::Biomes(format!("\"{}\" is the name of a vanilla biome", b.name)));
            }
            map.insert(b.id, id as i32);
            existing.insert(b.id);
        }
    }
    // 2. a new name keeps its id when the world does not use it
    let new_names: Vec<&PackBiome> = pack.biomes.iter().filter(|b| !map.contains_key(&b.id)).collect();
    let mut rest = Vec::new();
    for b in new_names {
        if taken.insert(b.id) {
            map.insert(b.id, b.id);
        } else {
            rest.push(b);
        }
    }
    // 3. the rest get the lowest free id
    for b in rest {
        let id = (FIRST_CUSTOM_BIOME as i32..=LAST_CUSTOM_BIOME as i32)
            .find(|i| !taken.contains(i))
            .ok_or_else(|| PackError::Biomes("the world has no free biome id left (215 custom biomes)".into()))?;
        map.insert(b.id, id);
        taken.insert(id);
    }
    let mut config = pack.config.clone();
    remap_biome_ids(&mut config.gen, &map);
    let issues = config.validate();
    if !issues.is_empty() {
        return Err(ConfigError::Invalid(issues).into());
    }
    // the world's own check (the store runs it when the version is added): every (name, id) must fit its registry
    let mut check = world.clone();
    for b in &config.gen.band_biomes {
        check.ensure(&b.name, b.id as u8).map_err(PackError::Biomes)?;
    }
    let biomes = pack
        .biomes
        .iter()
        .map(|b| BiomeOutcome { name: b.name.clone(), title: b.title.clone(), pack_id: b.id, id: map[&b.id], existing: existing.contains(&b.id) })
        .collect();
    Ok(ImportPlan { config, biomes })
}

/// Rewrite every biome id of `gen` that is a key of `map` (all at once, so a swap works). Ids not in the map (vanilla ones) stay.
pub fn remap_biome_ids(gen: &mut GenConfig, map: &BTreeMap<i32, i32>) {
    let m = |id: &mut i32| {
        if let Some(&n) = map.get(id) {
            *id = n;
        }
    };
    for d in &mut gen.decorators {
        m(&mut d.biome);
    }
    for b in &mut gen.band_biomes {
        m(&mut b.id);
        m(&mut b.decorator.biome);
    }
    let l = &mut gen.layers;
    for (id, _) in &mut l.biome_table {
        m(id);
    }
    m(&mut l.cold_keep);
    m(&mut l.cold_fallback);
    for p in &mut l.placements {
        m(&mut p.biome);
    }
    for r in &mut l.rare_variants {
        m(&mut r.biome);
        r.parents.iter_mut().for_each(m);
        r.neighbours.iter_mut().for_each(m);
        if let Some(s) = &mut r.shore {
            m(s);
        }
    }
    for s in &mut l.sub_biomes {
        m(&mut s.parent);
        m(&mut s.biome);
    }
    for s in &mut l.biome_sizes {
        m(&mut s.biome);
    }
    for rule in &mut gen.bands {
        rule.parents.iter_mut().for_each(m);
    }
    // (WG-FORM) the biomes the formation filters name
    for f in &mut gen.formations {
        f.filter.biomes.iter_mut().for_each(m);
        for d in &mut f.filter.distance {
            if let crate::surface2::DistanceTarget::Ids(ids) = &mut d.to {
                ids.iter_mut().for_each(m);
            }
        }
    }
    // the biomes the custom features' placements name
    for f in &mut gen.custom_features {
        f.placement.biomes.iter_mut().for_each(m);
    }
    // the cave builder's per-biome lists (WG-F6; the deep carvers ignore theirs, but they are rewritten too)
    for e in gen.carvers.extra.iter_mut().chain(gen.deep.carvers.extra.iter_mut()) {
        e.biomes.iter_mut().for_each(m);
        // (WG-CAVES2: the band biome a carver makes its cells)
        if let Some(b) = &mut e.band_biome {
            m(b);
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------------------ summary

const MAX_CHANGE_LINES: usize = 14;

/// The paths that differ between two configs, one readable line each (`terrain.max_height: 128 -> 512`); lists are compared whole.
pub fn describe_changes(old: &WorldgenConfig, new: &WorldgenConfig) -> Vec<String> {
    let mut out = Vec::new();
    let (mut a, mut b) = (old.to_value(), new.to_value());
    for v in [&mut a, &mut b] {
        if let Value::Object(m) = v {
            m.remove("format");
            m.remove("name");
        }
    }
    diff_value("", &a, &b, &mut out);
    if old.name != new.name {
        out.insert(0, format!("name: \"{}\" -> \"{}\"", old.name, new.name));
    }
    if out.len() > MAX_CHANGE_LINES {
        let more = out.len() - MAX_CHANGE_LINES;
        out.truncate(MAX_CHANGE_LINES);
        out.push(format!("... and {more} more"));
    }
    out
}

fn short(v: &Value) -> String {
    let t = canonical::canonical(v);
    if t.chars().count() > 40 {
        format!("{}...", t.chars().take(37).collect::<String>())
    } else {
        t
    }
}

fn diff_value(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                let p = if path.is_empty() { k.to_string() } else { format!("{path}.{k}") };
                match (x.get(k), y.get(k)) {
                    (Some(l), Some(r)) => diff_value(&p, l, r, out),
                    (None, Some(r)) => out.push(format!("{p}: added {}", short(r))),
                    (Some(l), None) => out.push(format!("{p}: removed (was {})", short(l))),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                out.push(format!("{path}: {} -> {} entries", x.len(), y.len()));
            } else {
                let n = x.iter().zip(y).filter(|(l, r)| l != r).count();
                out.push(format!("{path}: {n} of {} entries changed", x.len()));
            }
        }
        _ => out.push(format!("{path}: {} -> {}", short(a), short(b))),
    }
}

/// The text shown before a pack is applied: who made it, the biomes (new / remapped / already there) and what changes against `current`.
pub fn summary_lines(pack: &Pack, plan: &ImportPlan, current: Option<&WorldgenConfig>) -> Vec<String> {
    let m = &pack.manifest;
    let mut out = vec![format!("Pack \"{}\"{}", m.name, if m.author.trim().is_empty() { String::new() } else { format!(" by {}", m.author) })];
    if !m.description.trim().is_empty() {
        out.push(m.description.trim().to_string());
    }
    out.push(format!(
        "Made with {} (pack format {}, config format {}, engine {}). Config hash {}",
        if m.created_by.is_empty() { "an unknown app" } else { &m.created_by },
        m.pack_format,
        m.config_format,
        m.engine,
        plan.config.content_hash()
    ));
    if plan.biomes.is_empty() {
        out.push("No custom biomes.".into());
    } else {
        let new = plan.new_biomes().count();
        let remapped = plan.remapped_biomes().count();
        out.push(format!("{} custom biome{}: {new} new, {} already in the world, {remapped} with another id.", plan.biomes.len(), if plan.biomes.len() == 1 { "" } else { "s" }, plan.biomes.len() - new));
        for b in &plan.biomes {
            let state = match (b.existing, b.remapped()) {
                (false, false) => "new".to_string(),
                (false, true) => format!("new, id {} -> {} (taken in this world)", b.pack_id, b.id),
                (true, false) => "already in the world, its settings are replaced".to_string(),
                (true, true) => format!("already in the world as id {} (the pack says {}), its settings are replaced", b.id, b.pack_id),
            };
            out.push(format!("  {} ({}), id {}: {state}", b.title, b.name, b.id));
        }
    }
    if let Some(cur) = current {
        let changes = describe_changes(cur, &plan.config);
        if changes.is_empty() {
            out.push("The generation settings are the same as the current ones.".into());
        } else {
            out.push("Changes to the current config:".into());
            out.extend(changes.into_iter().map(|c| format!("  {c}")));
        }
    }
    for w in &pack.warnings {
        out.push(format!("Note: {w}"));
    }
    out
}

// ------------------------------------------------------------------------------------------------------------------------------ folders

/// A pack found in a folder (for the Create World list).
#[derive(Clone, Debug)]
pub struct PackListing {
    pub path: PathBuf,
    pub name: String,
    pub description: String,
}

/// The valid `*.mcwg` packs of a folder, by file name (at most `limit`); a file that does not read is skipped.
pub fn list_packs(dir: &Path, limit: usize) -> Vec<PackListing> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(EXTENSION)) && p.is_file())
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|path| read_pack_file(&path).ok().map(|p| PackListing { path, name: p.manifest.name.clone(), description: p.manifest.description.clone() }))
        .take(limit)
        .collect()
}

/// The config a new world starts with from a pack file: the pack's config with the ids it was exported with (a new world has no custom ids yet).
pub fn config_from_pack_file(path: &Path) -> Result<WorldgenConfig, PackError> {
    let pack = read_pack_file(path)?;
    Ok(plan_import(&pack, &BiomeRegistry::vanilla())?.config)
}

#[cfg(test)]
mod tests;
