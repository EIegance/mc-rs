//! The `.mcsp` content pack (ST-3, `docs/extensions/studio/PLAN.md` section 2.2): a zip of a manifest and typed sections.
//!
//! Data only: nothing in a pack is run, nothing is extracted to disk (entries are read into memory with size limits), entry names are checked
//! for zip-slip, and the zip is deterministic (sorted entries, fixed timestamps, fixed compression), so the same inputs give the same bytes and a
//! pack that is read and written again comes out byte for byte the same.
//!
//! | entry | section | limit |
//! |---|---|---|
//! | `manifest.json` | manifest | 64 KiB |
//! | `worldgen/config.json`, `worldgen/biomes.json` | world gen (the `.mcwg` content) | 8 MiB, 1 MiB |
//! | `entities/<name>.json`, `spawns.json`, `loot/<name>.json`, `structures/<name>.json` / `.schematic`, `textures/entity/<name>.png` | the later slices' types (ST-4..6): checked as JSON / PNG and kept as they are | per entry, see [`classify`] |
//! | `particles/<name>.json`, `atmosphere/<name>.json`, `textures/particle/<name>.png` | biome atmosphere (ATM-1, [`crate::atmos`]) | 32 KiB, 64 KiB, 64 KiB |
//! | `preview.png` | preview | 4 MiB |
//!
//! Anything else is an **unknown section**: kept (a newer pack from a newer game still travels through this one unchanged) and reported as a
//! warning. A `.mcwg` (format 1) is read as a pack with only a world gen part and written back as an `.mcsp`.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use mc_worldgen_config::canonical::{self, sha256_hex};
use mc_worldgen_config::pack as wg;
use mc_worldgen_config::pack::PackBiome;
use mc_worldgen_config::{WorldgenConfig, ENGINE_VERSION, FIRST_FORMAT, MIGRATIONS};
use serde_json::{json, Value};

/// The pack layout version this code writes and reads (1 is the `.mcwg`).
pub const PACK_FORMAT: u32 = 2;
/// The file extension of a pack (without the dot).
pub const EXTENSION: &str = "mcsp";

pub const MANIFEST: &str = "manifest.json";
pub const WORLDGEN_CONFIG: &str = "worldgen/config.json";
pub const WORLDGEN_BIOMES: &str = "worldgen/biomes.json";
pub const PREVIEW: &str = "preview.png";
pub const SPAWNS: &str = "spawns.json";
/// The folder of the sculpted stamps the world gen config refers to: `worldgen/stamps/<name>.stamp` (the same layout as a `.mcwg`).
pub const STAMP_DIR: &str = "worldgen/stamps/";

/// A pack bigger than this is refused unread.
pub const MAX_PACK_BYTES: u64 = 64 << 20;
/// The most entries a pack may hold (known and unknown).
pub const MAX_ENTRIES: usize = 1024;
/// The most bytes of entity textures in one pack.
pub const MAX_TEXTURE_BYTES: u64 = 16 << 20;
/// The longest side of an entity texture.
pub const MAX_TEXTURE_SIDE: u32 = 256;
pub const MAX_NAME: usize = 64;
pub const MAX_AUTHOR: usize = 64;
pub const MAX_DESCRIPTION: usize = 2000;
pub const MAX_VERSION: usize = 32;
pub const MAX_NEEDS: usize = 32;

/// The kinds of content a pack can hold. The later slices bring the code that uses `Entities`, `Spawns`, `Loot`, `Structures` and `Textures`;
/// here they are only checked and carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Section {
    Manifest,
    Worldgen,
    Entities,
    Spawns,
    Loot,
    Structures,
    Textures,
    /// `particles/<name>.json`: one particle emitter (ATM-1).
    Particles,
    /// `atmosphere/<name>.json`: a profile of biomes, emitters and fog (ATM-1).
    Atmosphere,
    /// `textures/particle/<name>.png`: a strip of square particle frames (ATM-1).
    ParticleTextures,
    Preview,
    /// Not an entry of this version: kept and warned about.
    Unknown,
}

impl Section {
    /// The sections World Studio writes from its pages, by the word an admin request uses (`merge.replace`).
    pub fn from_key(key: &str) -> Option<Section> {
        Some(match key {
            "entities" => Section::Entities,
            "spawns" => Section::Spawns,
            "loot" => Section::Loot,
            "structures" => Section::Structures,
            "textures" => Section::Textures,
            "particles" => Section::Particles,
            "atmosphere" => Section::Atmosphere,
            "particle textures" => Section::ParticleTextures,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Section::Manifest => "manifest",
            Section::Worldgen => "world gen",
            Section::Entities => "entities",
            Section::Spawns => "spawns",
            Section::Loot => "loot",
            Section::Structures => "structures",
            Section::Textures => "textures",
            Section::Particles => "particles",
            Section::Atmosphere => "atmosphere",
            Section::ParticleTextures => "particle textures",
            Section::Preview => "preview",
            Section::Unknown => "unknown",
        }
    }

    /// Whether a client draws or must know it before the world shows (a publish marks these "pending restart", PLAN section 1).
    pub fn client_facing(self) -> bool {
        matches!(self, Section::Entities | Section::Textures | Section::Particles | Section::Atmosphere | Section::ParticleTextures)
    }
}

/// A name of a piece of content (`tower`, `cave_zombie`): 1 to 64 characters of `a-z 0-9 _ -`.
pub fn valid_item_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// A pack id (`villages_plus`): 1 to 32 characters of `a-z 0-9 _`.
pub fn valid_pack_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// `Villages Plus!` -> `villages_plus`.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out: String = out.trim_matches('_').chars().take(32).collect();
    let out = out.trim_end_matches('_').to_string();
    if out.is_empty() {
        // a name without a letter or digit of ours (a Cyrillic one, "!!!"): its own id, so two such packs are two packs
        format!("pack_{}", &sha256_hex(name.trim().as_bytes())[..8])
    } else {
        out
    }
}

/// The section of an entry name and the most bytes it may inflate to. An entry that matches nothing (or whose name is not a valid item name) is
/// [`Section::Unknown`] with a 1 MiB limit.
pub fn classify(name: &str) -> (Section, u64) {
    const UNKNOWN: (Section, u64) = (Section::Unknown, 1 << 20);
    let item = |rest: &str, ext: &str| rest.strip_suffix(ext).is_some_and(valid_item_name);
    match name {
        MANIFEST => (Section::Manifest, 64 << 10),
        WORLDGEN_CONFIG => (Section::Worldgen, 8 << 20),
        WORLDGEN_BIOMES => (Section::Worldgen, 1 << 20),
        PREVIEW => (Section::Preview, 4 << 20),
        SPAWNS => (Section::Spawns, 1 << 20),
        _ => {
            if let Some(r) = name.strip_prefix(STAMP_DIR) {
                // the sculpted stamps the world gen config refers to (WG-T3), as in a `.mcwg`
                if r.strip_suffix(".stamp").is_some_and(mc_worldgen_config::stamps::valid_name) {
                    return (Section::Worldgen, mc_worldgen_config::stamps::MAX_STAMP_BYTES as u64);
                }
            } else if let Some(r) = name.strip_prefix("entities/") {
                if item(r, ".json") {
                    return (Section::Entities, 64 << 10);
                }
            } else if let Some(r) = name.strip_prefix("loot/") {
                if item(r, ".json") {
                    return (Section::Loot, 256 << 10);
                }
            } else if let Some(r) = name.strip_prefix("structures/") {
                if item(r, ".json") {
                    return (Section::Structures, 64 << 10);
                }
                if item(r, ".schematic") {
                    return (Section::Structures, 4 << 20);
                }
            } else if let Some(r) = name.strip_prefix("textures/entity/") {
                if item(r, ".png") {
                    return (Section::Textures, 1 << 20);
                }
            } else if let Some(r) = name.strip_prefix("textures/particle/") {
                if item(r, ".png") {
                    return (Section::ParticleTextures, crate::atmos::MAX_STRIP_BYTES);
                }
            } else if let Some(r) = name.strip_prefix("particles/") {
                if item(r, ".json") {
                    return (Section::Particles, crate::atmos::def::MAX_EMITTER_JSON as u64);
                }
            } else if let Some(r) = name.strip_prefix("atmosphere/") {
                if item(r, ".json") {
                    return (Section::Atmosphere, crate::atmos::def::MAX_PROFILE_JSON as u64);
                }
            }
            UNKNOWN
        }
    }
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
    Missing(String),
    /// The manifest (or a text field) is wrong.
    Manifest(String),
    /// The pack is from a newer version of the game.
    Format(String),
    /// An entry that is not valid for its section (JSON that does not parse, a PNG that is not one ...).
    Entry(String, String),
    /// The world gen part is wrong.
    Worldgen(String),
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
            PackError::Entry(n, m) => write!(f, "{n}: {m}"),
            PackError::Worldgen(m) => write!(f, "world gen part: {m}"),
        }
    }
}

impl std::error::Error for PackError {}

impl From<wg::PackError> for PackError {
    fn from(e: wg::PackError) -> Self {
        match e {
            wg::PackError::Format(m) => PackError::Format(m),
            wg::PackError::UnsafePath(n) => PackError::UnsafePath(n),
            wg::PackError::TooBig(m) => PackError::TooBig(m),
            other => PackError::Worldgen(other.to_string()),
        }
    }
}

/// The texts and numbers a person gives a pack when it is made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    /// `a-z 0-9 _`; empty = made from the name.
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    /// Free text (`1.0.0`); empty = `1`.
    pub version: String,
    /// The ids of the packs this one needs.
    pub needs: Vec<String>,
}

/// What the manifest says about the world gen part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldgenMeta {
    pub config_format: u32,
    pub config_hash: String,
}

/// The parsed manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub pack_format: u32,
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub version: String,
    pub engine: u32,
    pub needs: Vec<String>,
    pub created_by: String,
    /// SHA-256 (64 hex digits) of the other entries (see [`entries_hash`]).
    pub content_hash: String,
    pub worldgen: Option<WorldgenMeta>,
}

/// The world gen part of a pack, migrated and validated.
#[derive(Clone, Debug)]
pub struct WorldgenPart {
    pub config: WorldgenConfig,
    /// By id.
    pub biomes: Vec<PackBiome>,
    pub migrated: bool,
}

/// A pack that was read and checked.
#[derive(Clone, Debug)]
pub struct ContentPack {
    pub manifest: Manifest,
    manifest_raw: Vec<u8>,
    /// Every entry but the manifest, by name: the exact bytes that were in the zip.
    pub entries: BTreeMap<String, Vec<u8>>,
    pub worldgen: Option<WorldgenPart>,
    /// Things worth telling the person that did not stop the read (unknown sections, a changed hash, a migration).
    pub warnings: Vec<String>,
    /// 1: it was a `.mcwg` (converted); 2: an `.mcsp`.
    pub source_format: u32,
}

/// What a pack holds, for lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub worldgen: bool,
    pub custom_biomes: usize,
    pub entities: usize,
    pub spawns: bool,
    pub loot: usize,
    pub structures: usize,
    pub textures: usize,
    /// Particle emitters (`particles/`).
    pub particles: usize,
    /// Atmosphere profiles (`atmosphere/`).
    pub atmospheres: usize,
    pub unknown: usize,
}

impl Summary {
    /// `world gen, 2 entities, 1 structure`; `empty` for a pack with nothing.
    pub fn describe(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let n = |c: usize, one: &str, many: &str| format!("{c} {}", if c == 1 { one } else { many });
        if self.worldgen {
            parts.push(if self.custom_biomes > 0 { format!("world gen ({})", n(self.custom_biomes, "biome", "biomes")) } else { "world gen".into() });
        }
        if self.entities > 0 {
            parts.push(n(self.entities, "entity", "entities"));
        }
        if self.spawns {
            parts.push("spawns".into());
        }
        if self.loot > 0 {
            parts.push(n(self.loot, "loot table", "loot tables"));
        }
        if self.structures > 0 {
            parts.push(n(self.structures, "structure", "structures"));
        }
        if self.textures > 0 {
            parts.push(n(self.textures, "texture", "textures"));
        }
        if self.particles > 0 {
            parts.push(n(self.particles, "particle emitter", "particle emitters"));
        }
        if self.atmospheres > 0 {
            parts.push(n(self.atmospheres, "atmosphere", "atmospheres"));
        }
        if self.unknown > 0 {
            parts.push(n(self.unknown, "unknown file", "unknown files"));
        }
        if parts.is_empty() {
            "empty".into()
        } else {
            parts.join(", ")
        }
    }
}

/// SHA-256 of the entries (not the manifest): for each entry in name order `name NUL length NUL bytes`.
pub fn entries_hash(entries: &BTreeMap<String, Vec<u8>>) -> String {
    let mut all = Vec::new();
    for (name, data) in entries {
        all.extend_from_slice(name.as_bytes());
        all.push(0);
        all.extend_from_slice(data.len().to_string().as_bytes());
        all.push(0);
        all.extend_from_slice(data);
    }
    sha256_hex(&all)
}

fn check_text(what: &str, text: &str, max: usize, multiline: bool, required: bool) -> Result<(), PackError> {
    let err = |m: String| PackError::Manifest(format!("{what} {m}"));
    if required && text.trim().is_empty() {
        return Err(err("must not be empty".into()));
    }
    if text.chars().count() > max {
        return Err(err(format!("is longer than {max} characters")));
    }
    if text.chars().any(|c| c.is_control() && !(multiline && c == '\n')) {
        return Err(err("must not hold control characters".into()));
    }
    Ok(())
}

fn biome_json(config: &WorldgenConfig) -> String {
    let mut list: Vec<(i32, Value)> = config.gen.band_biomes.iter().map(|b| (b.id, json!({"name": b.name, "id": b.id, "title": b.title}))).collect();
    list.sort_by_key(|b| b.0);
    canonical::pretty(&json!({"format": 1, "biomes": list.into_iter().map(|b| b.1).collect::<Vec<_>>()}))
}

impl ContentPack {
    /// Make a pack from texts, an optional world gen config and other entries (`preview.png`, the later slices' sections). The result went through
    /// [`read`], so a pack that builds is a pack that reads. The same inputs give the same pack.
    pub fn build(meta: &Meta, created_by: &str, worldgen: Option<&WorldgenConfig>, extra: BTreeMap<String, Vec<u8>>) -> Result<ContentPack, PackError> {
        let name = meta.name.trim();
        check_text("name", name, MAX_NAME, false, true)?;
        check_text("author", meta.author.trim(), MAX_AUTHOR, false, false)?;
        check_text("description", meta.description.trim(), MAX_DESCRIPTION, true, false)?;
        check_text("version", meta.version.trim(), MAX_VERSION, false, false)?;
        check_text("created_by", created_by, MAX_NAME, false, false)?;
        let id = if meta.id.trim().is_empty() { slugify(name) } else { meta.id.trim().to_string() };
        if !valid_pack_id(&id) {
            return Err(PackError::Manifest(format!("id \"{id}\" must be 1 to 32 characters of a-z 0-9 _")));
        }
        let mut entries = extra;
        if let Some(bad) = entries.keys().find(|k| k.as_str() == MANIFEST || k.starts_with("worldgen/")) {
            return Err(PackError::Entry(bad.clone(), "is written by the pack itself".into()));
        }
        let mut wg_meta = None;
        if let Some(cfg) = worldgen {
            let issues = cfg.validate();
            if !issues.is_empty() {
                return Err(PackError::Worldgen(mc_worldgen_config::ConfigError::Invalid(issues).to_string()));
            }
            // the stamps the config refers to travel in the pack (from the library, by sha), or the carvers that use them would do nothing on
            // the machine that reads the pack (the server)
            let mut stamp_count = 0;
            for r in mc_worldgen_config::stamps::referenced(&cfg.gen) {
                let key = format!("{STAMP_DIR}{}.stamp", r.name);
                if entries.contains_key(&key) {
                    return Err(PackError::Worldgen(format!("two different stamps are both called \"{}\"", r.name)));
                }
                let bytes = mc_worldgen_config::stamps::raw(&r.sha).ok_or_else(|| PackError::Worldgen(format!("the stamp \"{}\" ({}) is not in the library", r.name, r.sha)))?;
                entries.insert(key, bytes.to_vec());
                stamp_count += 1;
            }
            if stamp_count > mc_worldgen_config::stamps::MAX_PACK_STAMPS {
                return Err(PackError::TooBig(format!("{stamp_count} stamps (a pack holds at most {})", mc_worldgen_config::stamps::MAX_PACK_STAMPS)));
            }
            entries.insert(WORLDGEN_CONFIG.into(), cfg.version_file_json().into_bytes());
            entries.insert(WORLDGEN_BIOMES.into(), biome_json(cfg).into_bytes());
            wg_meta = Some(json!({"config_format": cfg.format(), "config_hash": cfg.content_hash_full()}));
        }
        let mut manifest = json!({
            "pack_format": PACK_FORMAT,
            "id": id,
            "name": name,
            "author": meta.author.trim(),
            "description": meta.description.trim(),
            "version": if meta.version.trim().is_empty() { "1" } else { meta.version.trim() },
            "engine": ENGINE_VERSION,
            "needs": meta.needs,
            "created_by": created_by,
            "content_hash": entries_hash(&entries),
        });
        if let Some(w) = wg_meta {
            manifest["worldgen"] = w;
        }
        let manifest_text = canonical::pretty(&manifest);
        let bytes = zip_bytes(manifest_text.as_bytes(), &entries)?;
        read(&bytes)
    }

    /// The pack as `.mcsp` bytes: deterministic, and for a pack that [`read`] gave back the same bytes it was read from (when it was written by this
    /// code; a `.mcwg` comes out as the converted `.mcsp`).
    pub fn to_bytes(&self) -> Result<Vec<u8>, PackError> {
        zip_bytes(&self.manifest_raw, &self.entries)
    }

    /// SHA-256 of [`to_bytes`](Self::to_bytes): what `lock.json` and the sync know the pack by.
    pub fn sha256(&self) -> Result<String, PackError> {
        Ok(sha256_hex(&self.to_bytes()?))
    }

    pub fn summary(&self) -> Summary {
        let mut s = Summary { worldgen: self.worldgen.is_some(), custom_biomes: self.worldgen.as_ref().map_or(0, |w| w.biomes.len()), ..Summary::default() };
        for name in self.entries.keys() {
            match classify(name) {
                (Section::Entities, _) => s.entities += 1,
                (Section::Spawns, _) => s.spawns = true,
                (Section::Loot, _) => s.loot += 1,
                (Section::Structures, _) if name.ends_with(".json") => s.structures += 1,
                (Section::Textures, _) => s.textures += 1,
                (Section::Particles, _) => s.particles += 1,
                (Section::Atmosphere, _) => s.atmospheres += 1,
                (Section::Unknown, _) => s.unknown += 1,
                _ => {}
            }
        }
        s
    }

    /// The named things the pack defines, by kind (`entity`, `structure`, `loot`) and name: what `lock.json` gives ids to.
    pub fn provides(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        for name in self.entries.keys() {
            let (section, _) = classify(name);
            let (kind, prefix, ext) = match section {
                Section::Entities => ("entity", "entities/", ".json"),
                Section::Loot => ("loot", "loot/", ".json"),
                Section::Structures if name.ends_with(".json") => ("structure", "structures/", ".json"),
                _ => continue,
            };
            if let Some(n) = name.strip_prefix(prefix).and_then(|r| r.strip_suffix(ext)) {
                out.push((kind, n.to_string()));
            }
        }
        out
    }

    /// Whether a client draws or must know something from this pack before the world shows.
    pub fn client_facing(&self) -> bool {
        self.entries.keys().any(|n| classify(n).0.client_facing())
    }

    /// The pack carries a world gen part that this build could not read (so [`worldgen`](Self::worldgen) is `None` and the raw entries stay).
    pub fn worldgen_unreadable(&self) -> bool {
        self.worldgen.is_none() && self.manifest.worldgen.is_some()
    }

    /// The preview picture, if any.
    pub fn preview(&self) -> Option<&[u8]> {
        self.entries.get(PREVIEW).map(Vec::as_slice)
    }

    /// The same pack with other manifest texts (name, author, description, version, needs); the entries stay. The id stays unless `meta.id` is set.
    pub fn with_meta(&self, meta: &Meta, created_by: &str) -> Result<ContentPack, PackError> {
        let mut extra = self.entries.clone();
        extra.retain(|k, _| !k.starts_with("worldgen/"));
        let mut meta = meta.clone();
        if meta.id.trim().is_empty() {
            meta.id = self.manifest.id.clone();
        }
        let cfg = self.worldgen.as_ref().map(|w| &w.config);
        let built = ContentPack::build(&meta, created_by, cfg, extra)?;
        if self.worldgen_unreadable() {
            // the world gen part is kept as it is (its raw entries and manifest line), over the rebuilt rest
            return merge_over(self, &built, &[]);
        }
        Ok(built)
    }
}

/// `new` laid over `old` (two versions of the pack with one id): what `new` has wins by entry name, and nothing `old` has that `new` does not
/// define is lost: its entries stay, its world gen part stays when `new` has none. The sections in `replace` are the exception: `new` defines
/// them as a whole (a page that loaded them from the pack and removed some), so `old`'s entries of those sections go. The manifest texts are
/// `new`'s.
pub fn merge_over(old: &ContentPack, new: &ContentPack, replace: &[Section]) -> Result<ContentPack, PackError> {
    let wg_entry = |k: &str| k.starts_with("worldgen/");
    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (k, v) in &old.entries {
        if !wg_entry(k) && !replace.contains(&classify(k).0) {
            entries.insert(k.clone(), v.clone());
        }
    }
    for (k, v) in &new.entries {
        if !wg_entry(k) {
            entries.insert(k.clone(), v.clone());
        }
    }
    // (an old part this build could not read, `worldgen_unreadable`, stays as raw entries too)
    let has_wg = |p: &ContentPack| p.worldgen.is_some() || p.worldgen_unreadable();
    let wg_from = if has_wg(new) || !has_wg(old) { new } else { old };
    for (k, v) in &wg_from.entries {
        if wg_entry(k) {
            entries.insert(k.clone(), v.clone());
        }
    }
    let m = &new.manifest;
    let mut manifest = json!({
        "pack_format": PACK_FORMAT,
        "id": m.id,
        "name": m.name,
        "author": m.author,
        "description": m.description,
        "version": m.version,
        "engine": ENGINE_VERSION,
        "needs": m.needs,
        "created_by": m.created_by,
        "content_hash": entries_hash(&entries),
    });
    if let Some(w) = &wg_from.manifest.worldgen {
        manifest["worldgen"] = json!({"config_format": w.config_format, "config_hash": w.config_hash});
    }
    read(&zip_bytes(canonical::pretty(&manifest).as_bytes(), &entries)?)
}

fn zip_bytes(manifest: &[u8], entries: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, PackError> {
    let zip_err = |e: zip::result::ZipError| PackError::Zip(e.to_string());
    let mut all: BTreeMap<&str, &[u8]> = entries.iter().map(|(k, v)| (k.as_str(), v.as_slice())).collect();
    all.insert(MANIFEST, manifest);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in all {
        let deflate = !name.ends_with(".png");
        let method = if deflate { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(method)
            .compression_level(deflate.then_some(6))
            .last_modified_time(zip::DateTime::default())
            .unix_permissions(0o644);
        zip.start_file(name, options).map_err(zip_err)?;
        zip.write_all(bytes).map_err(|e| PackError::Io(e.to_string()))?;
    }
    let out = zip.finish().map_err(zip_err)?.into_inner();
    if out.len() as u64 > MAX_PACK_BYTES {
        return Err(PackError::TooBig(format!("the pack would be {} bytes (the limit is {MAX_PACK_BYTES})", out.len())));
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------------------------------------ reading

/// Read and check pack bytes: an `.mcsp`, or a `.mcwg` (converted: the returned pack has `source_format` 1).
pub fn read(bytes: &[u8]) -> Result<ContentPack, PackError> {
    if bytes.len() as u64 > MAX_PACK_BYTES {
        return Err(PackError::TooBig(format!("the pack is {} bytes (the limit is {MAX_PACK_BYTES})", bytes.len())));
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| PackError::Zip(e.to_string()))?;
    if archive.len() > MAX_ENTRIES {
        return Err(PackError::TooBig(format!("the pack has {} entries (the limit is {MAX_ENTRIES})", archive.len())));
    }
    // names first: one unsafe name refuses the whole pack, whether we would read it or not
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for i in 0..archive.len() {
        let f = archive.by_index_raw(i).map_err(|e| PackError::Zip(e.to_string()))?;
        let name = f.name().map_err(|_| PackError::UnsafePath("(a name that is not text)".into()))?.to_string();
        if !wg::safe_entry_name(&name) {
            return Err(PackError::UnsafePath(name.chars().filter(|c| !c.is_control()).take(80).collect()));
        }
        if index.contains_key(&name) {
            return Err(PackError::Zip(format!("the entry \"{name}\" is there twice")));
        }
        if !f.is_dir() {
            index.insert(name, i);
        }
    }
    let read_entry = |archive: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str, limit: u64| -> Result<Vec<u8>, PackError> {
        let i = index[name];
        let f = archive.by_index(i).map_err(|e| PackError::Zip(e.to_string()))?;
        if f.size() > limit {
            return Err(PackError::TooBig(format!("{name} is {} bytes (the limit is {limit})", f.size())));
        }
        let mut data = Vec::new();
        // the header's size is only a claim: stop at the limit whatever the stream holds
        f.take(limit + 1).read_to_end(&mut data).map_err(|e| PackError::Zip(format!("{name}: {e}")))?;
        if data.len() as u64 > limit {
            return Err(PackError::TooBig(format!("{name} inflates past {limit} bytes")));
        }
        Ok(data)
    };
    if !index.contains_key(MANIFEST) {
        return Err(PackError::Missing(MANIFEST.into()));
    }
    let manifest_raw = read_entry(&mut archive, MANIFEST, 64 << 10)?;
    let manifest_value: Value = serde_json::from_slice(&manifest_raw).map_err(|e| PackError::Manifest(format!("not valid JSON: {e}")))?;
    let format = manifest_value.get("pack_format").and_then(Value::as_u64).ok_or_else(|| PackError::Manifest("\"pack_format\" is missing or not a whole number".into()))?;
    if format == 1 {
        // a .mcwg: the world gen pack code reads it, and it is converted
        let old = wg::read_pack(bytes)?;
        return from_mcwg(old);
    }
    if format > PACK_FORMAT as u64 {
        return Err(PackError::Format(format!("pack format {format} was made by a newer version of the game (this one reads up to {PACK_FORMAT})")));
    }
    if format < 2 {
        return Err(PackError::Manifest("\"pack_format\" must be 1 or more".into()));
    }
    let manifest = parse_manifest(&manifest_value)?;

    let mut warnings = Vec::new();
    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let (mut total, mut textures, mut particle_textures) = (0u64, 0u64, 0u64);
    let names: Vec<String> = index.keys().filter(|n| n.as_str() != MANIFEST).cloned().collect();
    for name in names {
        let (section, limit) = classify(&name);
        if section == Section::Unknown {
            warnings.push(format!("kept the file \"{name}\": it is not a section this version of the game uses"));
        }
        let data = read_entry(&mut archive, &name, limit)?;
        total += data.len() as u64;
        if total > MAX_PACK_BYTES {
            return Err(PackError::TooBig(format!("the pack inflates past {MAX_PACK_BYTES} bytes")));
        }
        if section == Section::Textures {
            textures += data.len() as u64;
            if textures > MAX_TEXTURE_BYTES {
                return Err(PackError::TooBig(format!("the textures are over {MAX_TEXTURE_BYTES} bytes")));
            }
        }
        if section == Section::ParticleTextures {
            particle_textures += data.len() as u64;
            if particle_textures > crate::atmos::MAX_TEXTURE_BYTES {
                return Err(PackError::TooBig(format!("the particle textures are over {} bytes", crate::atmos::MAX_TEXTURE_BYTES)));
            }
        }
        check_entry(&name, section, &data)?;
        entries.insert(name, data);
    }

    let worldgen = match (entries.get(WORLDGEN_CONFIG), entries.get(WORLDGEN_BIOMES), &manifest.worldgen) {
        (None, None, None) => None,
        (Some(config), Some(biomes), Some(meta)) => {
            // STUDIO-P13 (M1): a world gen part this build cannot read (a key a newer build added, a newer format) costs only the world gen:
            // the rest of the pack is used, and the raw `worldgen/` entries stay in `entries` so a re-export keeps them
            match wg::load_parts(config, biomes, meta.config_format, &meta.config_hash, FIRST_FORMAT, MIGRATIONS) {
                Ok((config, biomes, migrated, more)) => {
                    warnings.extend(more);
                    Some(WorldgenPart { config, biomes, migrated })
                }
                Err(e) => {
                    warnings.push(format!("the world gen part of this pack is not used: this version of the game cannot read it ({e}); the rest of the pack works"));
                    None
                }
            }
        }
        (config, biomes, meta) => {
            return Err(PackError::Worldgen(format!(
                "{WORLDGEN_CONFIG} ({}), {WORLDGEN_BIOMES} ({}) and the manifest's \"worldgen\" ({}) go together",
                if config.is_some() { "there" } else { "missing" },
                if biomes.is_some() { "there" } else { "missing" },
                if meta.is_some() { "there" } else { "missing" }
            )))
        }
    };
    // the pack's stamps join the library (the generator looks a stamp up by its hash); a stamp the config names that the pack does not carry (a pack
    // exported before packs carried them) leaves its carver doing nothing
    let mut carried = 0;
    for (name, data) in entries.iter().filter(|(n, _)| n.starts_with(STAMP_DIR)) {
        mc_worldgen_config::stamps::register(data).map_err(|e| PackError::Entry(name.clone(), format!("not a usable stamp: {e}")))?;
        carried += 1;
    }
    if carried > mc_worldgen_config::stamps::MAX_PACK_STAMPS {
        return Err(PackError::TooBig(format!("{carried} stamps (a pack holds at most {})", mc_worldgen_config::stamps::MAX_PACK_STAMPS)));
    }
    if let Some(part) = &worldgen {
        for r in mc_worldgen_config::stamps::referenced(&part.config.gen) {
            if mc_worldgen_config::stamps::lookup(&r.sha).is_none() {
                warnings.push(format!("the stamp \"{}\" is not in the pack or in this game's stamp library: the carvers that use it make nothing (export the pack again)", r.name));
            }
        }
    }
    if entries.keys().any(|n| matches!(classify(n).0, Section::Particles | Section::Atmosphere)) {
        // a wrong emitter or profile does not refuse the pack (the rest is used); the person is told which entry and why
        warnings.extend(crate::atmos::read_entries(&entries).problems);
    }
    if let Some(png) = entries.get(PREVIEW) {
        wg::check_png(png).map_err(|e| PackError::Entry(PREVIEW.into(), e.to_string().trim_start_matches("preview.png: ").to_string()))?;
    }
    if entries_hash(&entries) != manifest.content_hash {
        warnings.push("the files do not match the hash in manifest.json: the pack was changed after it was made".into());
    }
    Ok(ContentPack { manifest, manifest_raw, entries, worldgen, warnings, source_format: 2 })
}

/// Read a pack file (the size is checked before the file is read).
pub fn read_file(path: &Path) -> Result<ContentPack, PackError> {
    let len = std::fs::metadata(path).map_err(|e| PackError::Io(format!("{}: {e}", path.display())))?.len();
    if len > MAX_PACK_BYTES {
        return Err(PackError::TooBig(format!("{} is {len} bytes (the limit is {MAX_PACK_BYTES})", path.display())));
    }
    let bytes = std::fs::read(path).map_err(|e| PackError::Io(format!("{}: {e}", path.display())))?;
    read(&bytes)
}

/// Write a pack file (next to its name, then renamed into place).
pub fn write_file(path: &Path, pack: &ContentPack) -> Result<(), PackError> {
    write_bytes_file(path, &pack.to_bytes()?)
}

/// Write pack bytes to a file atomically.
pub fn write_bytes_file(path: &Path, bytes: &[u8]) -> Result<(), PackError> {
    let tmp = path.with_extension("tmp");
    wg::write_synced(&tmp, bytes).map_err(|e| PackError::Io(format!("{}: {e}", tmp.display())))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        PackError::Io(format!("{}: {e}", path.display()))
    })
}

fn from_mcwg(old: wg::Pack) -> Result<ContentPack, PackError> {
    let meta = Meta { id: String::new(), name: old.manifest.name.clone(), author: old.manifest.author.clone(), description: old.manifest.description.clone(), version: "1".into(), needs: Vec::new() };
    let mut extra = BTreeMap::new();
    if let Some(png) = old.preview {
        extra.insert(PREVIEW.to_string(), png);
    }
    let created_by = if old.manifest.created_by.is_empty() { "a .mcwg pack".to_string() } else { old.manifest.created_by.clone() };
    let mut pack = ContentPack::build(&meta, &created_by, Some(&old.config), extra)?;
    pack.warnings.extend(old.warnings);
    pack.warnings.push("a .mcwg world gen pack (pack format 1): read as a content pack with only a world gen part".into());
    pack.source_format = 1;
    Ok(pack)
}

fn parse_manifest(v: &Value) -> Result<Manifest, PackError> {
    let obj = v.as_object().ok_or_else(|| PackError::Manifest("must be a JSON object".into()))?;
    let num = |key: &str| -> Result<u32, PackError> {
        obj.get(key).and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).ok_or_else(|| PackError::Manifest(format!("\"{key}\" is missing or not a whole number")))
    };
    let text = |key: &str, required: bool| -> Result<String, PackError> {
        match obj.get(key) {
            None if !required => Ok(String::new()),
            Some(Value::String(s)) => Ok(s.clone()),
            _ => Err(PackError::Manifest(format!("\"{key}\" is missing or not text"))),
        }
    };
    let engine = num("engine")?;
    if engine > ENGINE_VERSION {
        return Err(PackError::Format(format!("the pack was made for generator engine {engine}; this game has engine {ENGINE_VERSION}")));
    }
    let needs = match obj.get("needs") {
        None => Vec::new(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| x.as_str().filter(|s| valid_pack_id(s)).map(str::to_string).ok_or_else(|| PackError::Manifest("\"needs\" must list pack ids (a-z 0-9 _)".into())))
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err(PackError::Manifest("\"needs\" must be a list".into())),
    };
    if needs.len() > MAX_NEEDS {
        return Err(PackError::Manifest(format!("\"needs\" lists more than {MAX_NEEDS} packs")));
    }
    let worldgen = match obj.get("worldgen") {
        None => None,
        Some(w) => {
            let config_format = w.get("config_format").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).ok_or_else(|| PackError::Manifest("\"worldgen.config_format\" is missing".into()))?;
            let config_hash = w.get("config_hash").and_then(Value::as_str).filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit())).ok_or_else(|| PackError::Manifest("\"worldgen.config_hash\" must be 64 hex digits".into()))?;
            Some(WorldgenMeta { config_format, config_hash: config_hash.to_string() })
        }
    };
    let m = Manifest {
        pack_format: num("pack_format")?,
        id: text("id", true)?,
        name: text("name", true)?,
        author: text("author", false)?,
        description: text("description", false)?,
        version: text("version", false)?,
        engine,
        needs,
        created_by: text("created_by", false)?,
        content_hash: text("content_hash", true)?,
        worldgen,
    };
    if !valid_pack_id(&m.id) {
        return Err(PackError::Manifest("\"id\" must be 1 to 32 characters of a-z 0-9 _".into()));
    }
    check_text("name", m.name.trim(), MAX_NAME, false, true)?;
    check_text("author", &m.author, MAX_AUTHOR, false, false)?;
    check_text("description", &m.description, MAX_DESCRIPTION, true, false)?;
    check_text("version", &m.version, MAX_VERSION, false, false)?;
    check_text("created_by", &m.created_by, MAX_NAME, false, false)?;
    if m.content_hash.len() != 64 || !m.content_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(PackError::Manifest("\"content_hash\" must be 64 hex digits".into()));
    }
    Ok(m)
}

/// The checks of a known entry: JSON text parses to an object, a PNG has a header and a sane size. (World gen entries are checked as a whole.)
fn check_entry(name: &str, section: Section, data: &[u8]) -> Result<(), PackError> {
    let bad = |m: String| PackError::Entry(name.to_string(), m);
    match section {
        Section::Entities | Section::Spawns | Section::Loot => {
            let v: Value = serde_json::from_slice(data).map_err(|e| bad(format!("not valid JSON: {e}")))?;
            if !v.is_object() {
                return Err(bad("must be a JSON object".into()));
            }
        }
        Section::Structures if name.ends_with(".json") => {
            let v: Value = serde_json::from_slice(data).map_err(|e| bad(format!("not valid JSON: {e}")))?;
            if !v.is_object() {
                return Err(bad("must be a JSON object".into()));
            }
        }
        Section::Particles | Section::Atmosphere => {
            let v: Value = serde_json::from_slice(data).map_err(|e| bad(format!("not valid JSON: {e}")))?;
            if !v.is_object() {
                return Err(bad("must be a JSON object".into()));
            }
        }
        Section::ParticleTextures => crate::atmos::check_texture_entry(data).map_err(bad)?,
        Section::Textures => {
            const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            if data.len() < 33 || data[..8] != SIG || &data[12..16] != b"IHDR" {
                return Err(bad("not a PNG file".into()));
            }
            let w = u32::from_be_bytes(data[16..20].try_into().expect("4 bytes"));
            let h = u32::from_be_bytes(data[20..24].try_into().expect("4 bytes"));
            if w == 0 || h == 0 || w > MAX_TEXTURE_SIDE || h > MAX_TEXTURE_SIDE {
                return Err(bad(format!("the picture is {w}x{h}; at most {MAX_TEXTURE_SIDE}x{MAX_TEXTURE_SIDE}")));
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod section_key_tests {
    use super::Section;

    /// `merge.replace` carries `Section::label()` (World Studio's publish after "Load from this world's packs"): the server must read every one back.
    #[test]
    fn from_key_reads_every_label_a_studio_page_sends() {
        for s in [Section::Entities, Section::Spawns, Section::Loot, Section::Structures, Section::Textures, Section::Particles, Section::Atmosphere, Section::ParticleTextures] {
            assert_eq!(Section::from_key(s.label()), Some(s), "{}", s.label());
        }
        assert_eq!(Section::from_key("nonsense"), None);
        assert_eq!(Section::from_key("manifest"), None);
    }
}
