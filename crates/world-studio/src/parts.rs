//! Parts (`.mcpart`): one or more pieces of a pack (a biome, a formation, a custom feature, a structure, a loot table ...) in a file anyone can import
//! into another pack. The format, the catalogue of what a pack holds (with the dependencies of each piece), the export of a selection and the
//! import plan live here, free of any window; `parts_ui.rs` is the dialogs around it.
//!
//! The file is a zip: `part.json` (`kind` = "mcpart", `version`, `studio`, texts and the `items`) and the files the items refer to, in the layout of an
//! `.mcsp` (`structures/<n>.json` + `.schematic`, `entities/<n>.json`, `textures/entity/<n>.png`, `loot/<n>.json`, `worldgen/stamps/<n>.stamp`).
//! World gen items (biomes, trees, formations, regions, shore variants, custom features, ores) carry their JSON in `part.json`.
//!
//! * Export pulls the dependencies in ([`closure`]): a biome brings its stamps and the biomes it names, a structure its loot table, an entity its
//!   texture and loot table, a spawn rule its entity.
//! * Import ([`plan_import`]) never changes anything itself: it returns the edits. Biomes get the next free id from 40 up (ids of the world's registry
//!   are never reused), every other kind is matched by name and a clash is renamed (`name_2`; a title or label gets " (2)"). References between the
//!   imported pieces are rewritten. A piece that does not fit the config types is left out and reported; what is only out of range stays in and the
//!   Problems list shows it, as for any edit.
//! * A file of a newer format is read as far as this Studio knows it (unknown kinds and keys are skipped with a warning); a file of this format
//!   with an unknown key is refused.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{Cursor, Read, Write};

use mc_content::entities::{EntityDef, SpawnRule};
use mc_content::loot::{EntryKind, LootTable};
use mc_content::pack::valid_item_name;
use mc_content::structures::StructureDef;
use mc_worldgen_config::stamps;
use mc_worldgen_config::GenConfig;
use serde_json::{json, Map, Value};

use crate::vertical::arr;

/// The part layout version this code writes and reads.
pub const FORMAT: u32 = 1;
/// The file extension (without the dot).
pub const EXTENSION: &str = "mcpart";
pub const MANIFEST: &str = "part.json";
/// A part file bigger than this is refused unread.
pub const MAX_PART_BYTES: u64 = 64 << 20;
pub const MAX_ENTRIES: usize = 512;
pub const MAX_ITEMS: usize = 400;
const MAX_MANIFEST: u64 = 8 << 20;
const FIRST_ID: i64 = 40;
const LAST_ID: i64 = 254;
const MAX_TEXT: usize = 2000;

/// The paths of the lists that place a biome (by id; `bands` by name). The "placement rows" option of an export.
pub const ROW_PATHS: [&str; 6] = ["layers.placements", "layers.rare_variants", "layers.sub_biomes", "layers.biome_sizes", "layers.biome_rivers", "bands"];

// ---------------------------------------------------------------------------------------------------------------------------------
// kinds and items

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Biome,
    Tree,
    Formation,
    Region,
    ShoreVariant,
    Feature,
    Ore,
    Stamp,
    Structure,
    Entity,
    Spawn,
    Loot,
    Texture,
}

impl Kind {
    pub const ALL: [Kind; 13] = [Kind::Biome, Kind::Tree, Kind::Formation, Kind::Region, Kind::ShoreVariant, Kind::Feature, Kind::Ore, Kind::Stamp, Kind::Structure, Kind::Entity, Kind::Spawn, Kind::Loot, Kind::Texture];

    pub fn key(self) -> &'static str {
        match self {
            Kind::Biome => "biome",
            Kind::Tree => "tree",
            Kind::Formation => "formation",
            Kind::Region => "region",
            Kind::ShoreVariant => "shore_variant",
            Kind::Feature => "feature",
            Kind::Ore => "ore",
            Kind::Stamp => "stamp",
            Kind::Structure => "structure",
            Kind::Entity => "entity",
            Kind::Spawn => "spawn",
            Kind::Loot => "loot",
            Kind::Texture => "texture",
        }
    }

    pub fn from_key(k: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|x| x.key() == k)
    }

    /// The heading of the kind's group in the dialogs.
    pub fn plural(self) -> &'static str {
        match self {
            Kind::Biome => "Biomes",
            Kind::Tree => "Custom trees",
            Kind::Formation => "Formations",
            Kind::Region => "Regions",
            Kind::ShoreVariant => "Shore variants",
            Kind::Feature => "Custom features",
            Kind::Ore => "Ores",
            Kind::Stamp => "Stamps",
            Kind::Structure => "Structures",
            Kind::Entity => "Entity variants",
            Kind::Spawn => "Spawn rules",
            Kind::Loot => "Loot tables",
            Kind::Texture => "Entity textures",
        }
    }

    pub fn singular(self) -> &'static str {
        match self {
            Kind::Biome => "biome",
            Kind::Tree => "tree",
            Kind::Formation => "formation",
            Kind::Region => "region",
            Kind::ShoreVariant => "shore variant",
            Kind::Feature => "custom feature",
            Kind::Ore => "ore",
            Kind::Stamp => "stamp",
            Kind::Structure => "structure",
            Kind::Entity => "entity variant",
            Kind::Spawn => "spawn rule",
            Kind::Loot => "loot table",
            Kind::Texture => "texture",
        }
    }
}

/// The name a formation, region, feature, ore, shore variant or spawn rule goes by in a part: its own name, or `formation_3` (its place in the
/// list, counted from 1) when it has none.
pub fn named(kind: Kind, name: &str, index: usize) -> String {
    if !name.is_empty() {
        return name.to_string();
    }
    format!("{}_{}", kind.key(), index + 1)
}

/// A piece of a pack by kind and name (`biome:cliffs`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemRef {
    pub kind: Kind,
    pub name: String,
}

impl ItemRef {
    pub fn new(kind: Kind, name: impl Into<String>) -> ItemRef {
        ItemRef { kind, name: name.into() }
    }

    pub fn id(&self) -> String {
        format!("{}:{}", self.kind.key(), self.name)
    }

    pub fn parse(s: &str) -> Option<ItemRef> {
        let (k, n) = s.split_once(':')?;
        Some(ItemRef { kind: Kind::from_key(k)?, name: n.to_string() })
    }
}

/// One row of a placement list that names a biome (`layers.placements[3]`, a band rule ...).
#[derive(Clone, Debug, PartialEq)]
pub struct RowRef {
    pub path: String,
    pub row: Value,
}

/// One piece in a part file.
#[derive(Clone, Debug, PartialEq)]
pub struct PartItem {
    pub kind: Kind,
    /// The name inside the part: the registry name of a biome, the file name of a structure, `ore_2` for what has no name of its own ...
    pub name: String,
    /// What the dialogs show.
    pub label: String,
    /// The JSON of a world gen item or a spawn rule; `Null` for the kinds that live in files.
    pub data: Value,
    pub needs: Vec<ItemRef>,
    /// Biomes: the rows that place it (only when the export asked for them).
    pub rows: Vec<RowRef>,
    /// Trees: the biome it was taken from.
    pub from: String,
}

impl PartItem {
    pub fn item_ref(&self) -> ItemRef {
        ItemRef::new(self.kind, self.name.clone())
    }
}

/// A part: its texts, its items and the files they refer to.
#[derive(Clone, Debug, Default)]
pub struct Part {
    pub name: String,
    pub author: String,
    pub description: String,
    /// "World Studio 0.7.3" of the maker.
    pub studio: String,
    pub version: u32,
    pub items: Vec<PartItem>,
    pub files: BTreeMap<String, Vec<u8>>,
    /// Things worth telling that did not stop the read (a newer format, a file this Studio ignores).
    pub warnings: Vec<String>,
}

impl Part {
    pub fn get(&self, r: &ItemRef) -> Option<&PartItem> {
        self.items.iter().find(|i| i.kind == r.kind && i.name == r.name)
    }
}

/// Why a part could not be written or read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartError {
    Zip(String),
    TooBig(String),
    UnsafePath(String),
    Missing,
    /// `part.json` is wrong.
    Manifest(String),
    /// Written by a Studio too old to know the format (version 0) or a file that is not a part.
    NotAPart(String),
    Io(String),
    /// An item cannot be exported.
    Item(String),
}

impl fmt::Display for PartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PartError::Zip(m) => write!(f, "not a usable part file (zip): {m}"),
            PartError::TooBig(m) => write!(f, "too big: {m}"),
            PartError::UnsafePath(n) => write!(f, "the file has an unsafe entry name \"{n}\" and was refused"),
            PartError::Missing => write!(f, "the file has no {MANIFEST}: it is not a part"),
            PartError::Manifest(m) => write!(f, "{MANIFEST}: {m}"),
            PartError::NotAPart(m) => write!(f, "{m}"),
            PartError::Io(m) => write!(f, "{m}"),
            PartError::Item(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for PartError {}

// ---------------------------------------------------------------------------------------------------------------------------------
// the zip

/// The most bytes a file of the part may inflate to, `None` for a name this version does not know.
fn file_limit(name: &str) -> Option<u64> {
    let item = |rest: &str, ext: &str| rest.strip_suffix(ext).is_some_and(valid_item_name);
    if let Some(r) = name.strip_prefix("structures/") {
        if item(r, ".json") {
            return Some(64 << 10);
        }
        if item(r, ".schematic") {
            return Some(4 << 20);
        }
    } else if let Some(r) = name.strip_prefix("entities/") {
        if item(r, ".json") {
            return Some(64 << 10);
        }
    } else if let Some(r) = name.strip_prefix("loot/") {
        if item(r, ".json") {
            return Some(256 << 10);
        }
    } else if let Some(r) = name.strip_prefix("textures/entity/") {
        if item(r, ".png") {
            return Some(1 << 20);
        }
    } else if let Some(r) = name.strip_prefix("worldgen/stamps/") {
        if r.strip_suffix(".stamp").is_some_and(stamps::valid_name) {
            return Some(stamps::MAX_STAMP_BYTES as u64);
        }
    }
    None
}

fn check_text(what: &str, text: &str, max: usize) -> Result<(), PartError> {
    if text.chars().count() > max || text.chars().any(|c| c.is_control() && c != '\n') {
        return Err(PartError::Manifest(format!("{what} is longer than {max} characters or holds control characters")));
    }
    Ok(())
}

/// The bytes of a part file (a deterministic zip: sorted entries, fixed timestamps).
pub fn write(part: &Part) -> Result<Vec<u8>, PartError> {
    check_text("name", &part.name, 64)?;
    check_text("author", &part.author, 64)?;
    check_text("description", &part.description, MAX_TEXT)?;
    if part.items.len() > MAX_ITEMS {
        return Err(PartError::TooBig(format!("{} items (a part holds at most {MAX_ITEMS})", part.items.len())));
    }
    let items: Vec<Value> = part
        .items
        .iter()
        .map(|i| {
            let mut o = Map::new();
            o.insert("kind".into(), json!(i.kind.key()));
            o.insert("name".into(), json!(i.name));
            o.insert("label".into(), json!(i.label));
            if !i.data.is_null() {
                o.insert("data".into(), i.data.clone());
            }
            if !i.needs.is_empty() {
                o.insert("needs".into(), json!(i.needs.iter().map(ItemRef::id).collect::<Vec<_>>()));
            }
            if !i.rows.is_empty() {
                o.insert("rows".into(), json!(i.rows.iter().map(|r| json!({"path": r.path, "row": r.row})).collect::<Vec<_>>()));
            }
            if !i.from.is_empty() {
                o.insert("from".into(), json!(i.from));
            }
            Value::Object(o)
        })
        .collect();
    let manifest = json!({
        "kind": "mcpart",
        "version": FORMAT,
        "studio": part.studio,
        "name": part.name,
        "author": part.author,
        "description": part.description,
        "items": items,
    });
    let text = mc_worldgen_config::canonical::pretty(&manifest);
    let zip_err = |e: zip::result::ZipError| PartError::Zip(e.to_string());
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut entries: Vec<(&str, &[u8])> = vec![(MANIFEST, text.as_bytes())];
    for (name, bytes) in &part.files {
        if file_limit(name).is_none() {
            return Err(PartError::Item(format!("the file \"{name}\" is not one a part can hold")));
        }
        entries.push((name.as_str(), bytes.as_slice()));
    }
    entries.sort_by(|a, b| a.0.cmp(b.0));
    for (name, bytes) in entries {
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated).compression_level(Some(6)).last_modified_time(zip::DateTime::default()).unix_permissions(0o644);
        zip.start_file(name, options).map_err(zip_err)?;
        zip.write_all(bytes).map_err(|e| PartError::Io(e.to_string()))?;
    }
    let out = zip.finish().map_err(zip_err)?.into_inner();
    if out.len() as u64 > MAX_PART_BYTES {
        return Err(PartError::TooBig(format!("the part would be {} bytes (the limit is {MAX_PART_BYTES})", out.len())));
    }
    Ok(out)
}

/// Read and check a part file. Nothing is extracted to disk; sizes, entry names and the entry count are limited.
pub fn read(bytes: &[u8]) -> Result<Part, PartError> {
    if bytes.len() as u64 > MAX_PART_BYTES {
        return Err(PartError::TooBig(format!("the file is {} bytes (the limit is {MAX_PART_BYTES})", bytes.len())));
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| PartError::Zip(e.to_string()))?;
    if archive.len() > MAX_ENTRIES {
        return Err(PartError::TooBig(format!("the file has {} entries (the limit is {MAX_ENTRIES})", archive.len())));
    }
    let mut warnings = Vec::new();
    let mut wanted: Vec<(String, usize, u64)> = Vec::new();
    let mut manifest_at = None;
    let mut seen = BTreeSet::new();
    for i in 0..archive.len() {
        let f = archive.by_index_raw(i).map_err(|e| PartError::Zip(e.to_string()))?;
        let name = f.name().map_err(|_| PartError::UnsafePath("(a name that is not text)".into()))?.to_string();
        if !mc_worldgen_config::pack::safe_entry_name(&name) {
            return Err(PartError::UnsafePath(name.chars().filter(|c| !c.is_control()).take(80).collect()));
        }
        if !seen.insert(name.clone()) {
            return Err(PartError::Zip(format!("the entry \"{name}\" is there twice")));
        }
        if f.is_dir() {
            continue;
        }
        if name == MANIFEST {
            if f.size() > MAX_MANIFEST {
                return Err(PartError::TooBig(format!("{MANIFEST} is {} bytes (the limit is {MAX_MANIFEST})", f.size())));
            }
            manifest_at = Some(i);
            continue;
        }
        match file_limit(&name) {
            Some(limit) => {
                if f.size() > limit {
                    return Err(PartError::TooBig(format!("{name} is {} bytes (the limit is {limit})", f.size())));
                }
                wanted.push((name, i, limit));
            }
            None => warnings.push(format!("ignored the file \"{name}\" (this Studio does not know it)")),
        }
    }
    let manifest_at = manifest_at.ok_or(PartError::Missing)?;
    let mut text = Vec::new();
    archive.by_index(manifest_at).map_err(|e| PartError::Zip(e.to_string()))?.take(MAX_MANIFEST + 1).read_to_end(&mut text).map_err(|e| PartError::Zip(format!("{MANIFEST}: {e}")))?;
    let v: Value = serde_json::from_slice(&text).map_err(|e| PartError::Manifest(format!("not JSON: {e}")))?;
    let mut part = parse_manifest(&v, &mut warnings)?;
    let mut total = 0u64;
    for (name, i, limit) in wanted {
        let f = archive.by_index(i).map_err(|e| PartError::Zip(e.to_string()))?;
        let mut data = Vec::new();
        // the header's size is only a claim: stop at the limit whatever the stream holds
        f.take(limit + 1).read_to_end(&mut data).map_err(|e| PartError::Zip(format!("{name}: {e}")))?;
        if data.len() as u64 > limit {
            return Err(PartError::TooBig(format!("{name} is over {limit} bytes")));
        }
        total += data.len() as u64;
        if total > MAX_PART_BYTES {
            return Err(PartError::TooBig(format!("the files hold over {MAX_PART_BYTES} bytes")));
        }
        part.files.insert(name, data);
    }
    part.warnings = warnings;
    Ok(part)
}

const TOP_KEYS: [&str; 7] = ["kind", "version", "studio", "name", "author", "description", "items"];
const ITEM_KEYS: [&str; 7] = ["kind", "name", "label", "data", "needs", "rows", "from"];

fn parse_manifest(v: &Value, warnings: &mut Vec<String>) -> Result<Part, PartError> {
    let o = v.as_object().ok_or_else(|| PartError::Manifest("not an object".into()))?;
    if o.get("kind").and_then(Value::as_str) != Some("mcpart") {
        return Err(PartError::NotAPart("this is not a part file (\"kind\" is not \"mcpart\")".into()));
    }
    let version = o.get("version").and_then(Value::as_u64).filter(|v| *v >= 1).ok_or_else(|| PartError::Manifest("\"version\" must be a number from 1".into()))? as u32;
    // a newer format is read as far as we know it; the same format is strict: an unknown key is refused (the crate convention)
    let lenient = version > FORMAT;
    if lenient {
        warnings.push(format!("this part was made by a newer World Studio (format {version}; this one reads {FORMAT}): what this version does not know is left out"));
    } else if let Some(k) = o.keys().find(|k| !TOP_KEYS.contains(&k.as_str())) {
        return Err(PartError::Manifest(format!("unknown key \"{k}\"")));
    }
    let text = |k: &str| -> Result<String, PartError> {
        match o.get(k) {
            None => Ok(String::new()),
            Some(Value::String(s)) => {
                check_text(k, s, MAX_TEXT)?;
                Ok(s.clone())
            }
            Some(_) => Err(PartError::Manifest(format!("\"{k}\" must be text"))),
        }
    };
    let list = o.get("items").and_then(Value::as_array).ok_or_else(|| PartError::Manifest("\"items\" must be a list".into()))?;
    if list.len() > MAX_ITEMS {
        return Err(PartError::TooBig(format!("{} items (the limit is {MAX_ITEMS})", list.len())));
    }
    let mut items: Vec<PartItem> = Vec::new();
    for (n, raw) in list.iter().enumerate() {
        let at = |m: &str| PartError::Manifest(format!("items[{n}]: {m}"));
        let io = raw.as_object().ok_or_else(|| at("not an object"))?;
        if !lenient {
            if let Some(k) = io.keys().find(|k| !ITEM_KEYS.contains(&k.as_str())) {
                return Err(at(&format!("unknown key \"{k}\"")));
            }
        }
        let key = io.get("kind").and_then(Value::as_str).ok_or_else(|| at("\"kind\" must be text"))?;
        let Some(kind) = Kind::from_key(key) else {
            if lenient {
                warnings.push(format!("items[{n}]: the kind \"{key}\" is not known to this Studio: left out"));
                continue;
            }
            return Err(at(&format!("unknown kind \"{key}\"")));
        };
        let name = io.get("name").and_then(Value::as_str).filter(|s| !s.is_empty() && s.len() <= 200 && !s.chars().any(char::is_control)).ok_or_else(|| at("\"name\" must be 1 to 200 characters of text"))?.to_string();
        let label = io.get("label").and_then(Value::as_str).unwrap_or(&name).to_string();
        let needs = match io.get("needs") {
            None => Vec::new(),
            Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).filter_map(ItemRef::parse).collect(),
            Some(_) => return Err(at("\"needs\" must be a list")),
        };
        let mut rows = Vec::new();
        match io.get("rows") {
            None => {}
            Some(Value::Array(a)) => {
                for r in a {
                    let path = r.get("path").and_then(Value::as_str).filter(|p| ROW_PATHS.contains(p)).ok_or_else(|| at("a row names a list this Studio does not place biomes with"))?;
                    rows.push(RowRef { path: path.to_string(), row: r.get("row").cloned().unwrap_or(Value::Null) });
                }
            }
            Some(_) => return Err(at("\"rows\" must be a list")),
        }
        if items.iter().any(|i| i.kind == kind && i.name == name) {
            return Err(at(&format!("{} \"{name}\" is there twice", kind.singular())));
        }
        items.push(PartItem { kind, name, label, data: io.get("data").cloned().unwrap_or(Value::Null), needs, rows, from: io.get("from").and_then(Value::as_str).unwrap_or("").to_string() });
    }
    Ok(Part { name: text("name")?, author: text("author")?, description: text("description")?, studio: text("studio")?, version, items, files: BTreeMap::new(), warnings: Vec::new() })
}

// ---------------------------------------------------------------------------------------------------------------------------------
// walking ids

/// The keys that hold one biome id.
const ID_KEYS: [&str; 4] = ["biome", "parent", "shore", "band_biome"];
/// The keys that hold a list of biome ids.
const ID_LIST_KEYS: [&str; 5] = ["biomes", "parents", "replaces", "neighbours", "ids"];

/// Rewrites every biome id of `v` that is a key of `map` (all at once, so a swap works).
fn remap_ids(v: &mut Value, map: &BTreeMap<i64, i64>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                if ID_KEYS.contains(&k.as_str()) {
                    if let Some(n) = x.as_i64() {
                        if let Some(&t) = map.get(&n) {
                            *x = json!(t);
                        }
                        continue;
                    }
                }
                if ID_LIST_KEYS.contains(&k.as_str()) {
                    if let Value::Array(a) = x {
                        for e in a.iter_mut() {
                            if let Some(&t) = e.as_i64().and_then(|n| map.get(&n)) {
                                *e = json!(t);
                            }
                        }
                    }
                }
                remap_ids(x, map);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|e| remap_ids(e, map)),
        _ => {}
    }
}

/// Every custom biome id (40 and up) `v` names.
fn collect_ids(v: &Value, out: &mut BTreeSet<i64>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if ID_KEYS.contains(&k.as_str()) {
                    if let Some(n) = x.as_i64() {
                        if n >= FIRST_ID {
                            out.insert(n);
                        }
                        continue;
                    }
                }
                if ID_LIST_KEYS.contains(&k.as_str()) {
                    if let Value::Array(a) = x {
                        out.extend(a.iter().filter_map(Value::as_i64).filter(|n| *n >= FIRST_ID));
                    }
                }
                collect_ids(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|e| collect_ids(e, out)),
        _ => {}
    }
}

/// Every `{name, sha}` stamp reference in `v` (sha only).
fn collect_stamp_shas(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            if let (Some(Value::String(_)), Some(Value::String(sha))) = (m.get("name"), m.get("sha")) {
                if m.len() == 2 && stamps::valid_sha(sha) {
                    if !out.contains(sha) {
                        out.push(sha.clone());
                    }
                    return;
                }
            }
            m.values().for_each(|x| collect_stamp_shas(x, out));
        }
        Value::Array(a) => a.iter().for_each(|e| collect_stamp_shas(e, out)),
        _ => {}
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the catalogue (export)

/// What an export reads.
pub struct Source<'a> {
    /// The open document (the generation keys as JSON).
    pub doc: &'a Value,
    /// The vanilla document: ores it already has are not offered.
    pub vanilla: &'a Value,
    /// The pack entries of the content pages (`entities/`, `textures/entity/`, `structures/`, `loot/`, `spawns.json`).
    pub content: &'a BTreeMap<String, Vec<u8>>,
    /// The id the Pack page gives the pack (its own `loot_table` references carry it as a prefix).
    pub pack_id: &'a str,
    /// The stamps the Studio knows: (name, sha).
    pub stamps: &'a [(String, String)],
}

/// One piece of the open pack: the item and the files it brings.
#[derive(Clone, Debug)]
pub struct Entry {
    pub item: PartItem,
    pub files: Vec<(String, Vec<u8>)>,
}

/// `loot_table` text of this pack -> the table's own name (`pack:smith` and `smith` are the pack's `smith`).
fn local_loot(r: &str, pack_id: &str, names: &BTreeSet<String>) -> Option<String> {
    let (prefix, short) = match r.rsplit_once(':') {
        Some((p, s)) => (Some(p), s),
        None => (None, r),
    };
    if prefix.is_some_and(|p| p != pack_id) {
        return None;
    }
    names.contains(short).then(|| short.to_string())
}

fn entries_named<'a>(content: &'a BTreeMap<String, Vec<u8>>, dir: &str, ext: &str) -> Vec<(String, &'a Vec<u8>)> {
    content.iter().filter_map(|(p, b)| Some((p.strip_prefix(dir)?.strip_suffix(ext)?.to_string(), b))).collect()
}

/// Everything the open pack holds that a part can carry, with what each piece needs.
pub fn catalogue(src: &Source) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let biomes = arr(src.doc, "band_biomes");
    let id_to_name: BTreeMap<i64, String> = biomes.iter().filter_map(|b| Some((b.get("id")?.as_i64()?, b.get("name")?.as_str()?.to_string()))).collect();
    let region_names: BTreeSet<String> = arr(src.doc, "layers.regions").iter().map(|r| str_of(r, "name").to_string()).filter(|n| !n.is_empty()).collect();

    // stamps: by sha, a name that two shas share gets a suffix
    let mut stamp_items: Vec<(String, String)> = Vec::new();
    for (name, sha) in src.stamps {
        if stamp_items.iter().any(|(_, s)| s == sha) || stamps::raw(sha).is_none() {
            continue;
        }
        let mut n = name.clone();
        let mut k = 2;
        while stamp_items.iter().any(|(x, _)| *x == n) {
            n = format!("{name}-{k}");
            k += 1;
        }
        stamp_items.push((n, sha.clone()));
    }
    let stamp_needs = |v: &Value| -> Vec<ItemRef> {
        let mut shas = Vec::new();
        collect_stamp_shas(v, &mut shas);
        shas.iter().filter_map(|s| stamp_items.iter().find(|(_, x)| x == s)).map(|(n, _)| ItemRef::new(Kind::Stamp, n.clone())).collect()
    };
    let biome_needs = |v: &Value, own: Option<i64>| -> Vec<ItemRef> {
        let mut ids = BTreeSet::new();
        collect_ids(v, &mut ids);
        ids.iter().filter(|i| Some(**i) != own).filter_map(|i| id_to_name.get(i)).map(|n| ItemRef::new(Kind::Biome, n.clone())).collect()
    };
    let push = |out: &mut Vec<Entry>, kind: Kind, name: String, label: String, data: Value, needs: Vec<ItemRef>, files: Vec<(String, Vec<u8>)>| {
        out.push(Entry { item: PartItem { kind, name, label, data, needs, rows: Vec::new(), from: String::new() }, files });
    };

    // biomes (with the rows that place them) and the trees inside them
    for b in biomes {
        let (name, id) = (str_of(b, "name"), b.get("id").and_then(Value::as_i64));
        let (Some(id), false) = (id, name.is_empty()) else { continue };
        let title = Some(str_of(b, "title")).filter(|t| !t.is_empty()).unwrap_or(name);
        let mut needs = stamp_needs(b);
        needs.extend(biome_needs(b, Some(id)));
        let mut rows = Vec::new();
        for path in ROW_PATHS {
            for r in arr(src.doc, path) {
                let hit = if path == "bands" { r.get("biome").and_then(Value::as_str) == Some(name) } else { r.get("biome").and_then(Value::as_i64) == Some(id) };
                if hit {
                    rows.push(RowRef { path: path.to_string(), row: r.clone() });
                }
            }
        }
        out.push(Entry { item: PartItem { kind: Kind::Biome, name: name.to_string(), label: format!("{title} ({name}, id {id})"), data: b.clone(), needs, rows, from: String::new() }, files: Vec::new() });
        for t in b.get("decoration").and_then(|d| d.get("custom_trees")).and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
            let tn = str_of(t, "name");
            if tn.is_empty() {
                continue;
            }
            out.push(Entry { item: PartItem { kind: Kind::Tree, name: format!("{name}/{tn}"), label: format!("{tn} (a tree of {title})"), data: t.clone(), needs: Vec::new(), rows: Vec::new(), from: name.to_string() }, files: Vec::new() });
        }
    }
    // formations, regions, shore variants, features, ores
    for (i, f) in arr(src.doc, "formations").iter().enumerate() {
        let n = named(Kind::Formation, str_of(f, "name"), i);
        let mut needs = biome_needs(f, None);
        needs.extend(f.get("filter").and_then(|x| x.get("regions")).and_then(Value::as_array).map_or(&[][..], Vec::as_slice).iter().filter_map(Value::as_str).filter(|r| region_names.contains(*r)).map(|r| ItemRef::new(Kind::Region, r)));
        needs.extend(stamp_needs(f));
        push(&mut out, Kind::Formation, n.clone(), format!("{n} ({})", str_of(f, "kind")), f.clone(), needs, Vec::new());
    }
    for (i, r) in arr(src.doc, "layers.regions").iter().enumerate() {
        let n = named(Kind::Region, str_of(r, "name"), i);
        let mut needs = biome_needs(r, None);
        needs.extend(stamp_needs(r));
        push(&mut out, Kind::Region, n.clone(), n, r.clone(), needs, Vec::new());
    }
    for (i, s) in arr(src.doc, "layers.shore_variants").iter().enumerate() {
        let biome = s.get("biome").and_then(Value::as_i64).map_or_else(|| "?".to_string(), |id| id_to_name.get(&id).cloned().unwrap_or_else(|| format!("biome {id}")));
        push(&mut out, Kind::ShoreVariant, named(Kind::ShoreVariant, "", i), format!("Shore of {biome}"), s.clone(), biome_needs(s, None), Vec::new());
    }
    for (i, f) in arr(src.doc, "custom_features").iter().enumerate() {
        let n = named(Kind::Feature, str_of(f, "name"), i);
        push(&mut out, Kind::Feature, n.clone(), n, f.clone(), biome_needs(f, None), Vec::new());
    }
    let vanilla_ores = arr(src.vanilla, "ores");
    for (i, o) in arr(src.doc, "ores").iter().enumerate() {
        if vanilla_ores.contains(o) {
            continue;
        }
        let block = o.get("block").and_then(Value::as_i64).unwrap_or(0);
        push(&mut out, Kind::Ore, named(Kind::Ore, "", i), format!("Ore of block {block}, y {} to {}", o.get("min_y").and_then(Value::as_i64).unwrap_or(0), o.get("max_y").and_then(Value::as_i64).unwrap_or(0)), o.clone(), Vec::new(), Vec::new());
    }
    for (name, sha) in &stamp_items {
        if let Some(bytes) = stamps::raw(sha) {
            push(&mut out, Kind::Stamp, name.clone(), name.clone(), json!({"sha": sha}), Vec::new(), vec![(format!("worldgen/stamps/{name}.stamp"), bytes.as_ref().clone())]);
        }
    }

    // content pages
    let loot_files = entries_named(src.content, "loot/", ".json");
    let loot_names: BTreeSet<String> = loot_files.iter().map(|(n, _)| n.clone()).collect();
    let texture_files = entries_named(src.content, "textures/entity/", ".png");
    let texture_names: BTreeSet<String> = texture_files.iter().map(|(n, _)| n.clone()).collect();
    let entity_files = entries_named(src.content, "entities/", ".json");
    let entity_names: BTreeSet<String> = entity_files.iter().map(|(n, _)| n.clone()).collect();
    for (name, bytes) in &loot_files {
        let Ok(t) = LootTable::parse(bytes) else { continue };
        let needs = t.references().into_iter().filter_map(|r| local_loot(r, src.pack_id, &loot_names)).filter(|n| n != name).map(|n| ItemRef::new(Kind::Loot, n)).collect();
        let text = portable_loot(&t, src.pack_id, &loot_names).to_json().into_bytes();
        push(&mut out, Kind::Loot, name.clone(), name.clone(), Value::Null, needs, vec![(format!("loot/{name}.json"), text)]);
    }
    for (name, bytes) in &texture_files {
        push(&mut out, Kind::Texture, name.clone(), name.clone(), Value::Null, Vec::new(), vec![(format!("textures/entity/{name}.png"), (*bytes).clone())]);
    }
    for (name, bytes) in &entity_files {
        let Ok(mut def) = EntityDef::parse(bytes) else { continue };
        let mut needs = Vec::new();
        if texture_names.contains(&def.texture) {
            needs.push(ItemRef::new(Kind::Texture, def.texture.clone()));
        }
        if let Some(l) = local_loot(&def.loot_table, src.pack_id, &loot_names) {
            needs.push(ItemRef::new(Kind::Loot, l.clone()));
            def.loot_table = l;
        }
        push(&mut out, Kind::Entity, name.clone(), format!("{} ({name})", def.name), Value::Null, needs, vec![(format!("entities/{name}.json"), def.to_json().into_bytes())]);
    }
    for (name, bytes) in entries_named(src.content, "structures/", ".json") {
        let Ok(mut def) = StructureDef::parse(bytes) else { continue };
        let Some(schem) = src.content.get(&format!("structures/{name}.schematic")) else { continue };
        let mut needs = biome_needs(&serde_json::to_value(&def.standalone.biomes).map(|b| json!({"biomes": b})).unwrap_or(Value::Null), None);
        if let Some(l) = local_loot(&def.loot_table, src.pack_id, &loot_names) {
            needs.push(ItemRef::new(Kind::Loot, l.clone()));
            def.loot_table = l;
        }
        let label = if def.title.is_empty() { name.clone() } else { format!("{} ({name})", def.title) };
        push(&mut out, Kind::Structure, name.clone(), label, Value::Null, needs, vec![(format!("structures/{name}.json"), def.to_json().into_bytes()), (format!("structures/{name}.schematic"), schem.clone())]);
    }
    if let Some(Ok(file)) = src.content.get("spawns.json").map(|b| mc_content::entities::SpawnsFile::parse(b)) {
        for (i, r) in file.rules.iter().enumerate() {
            let mut needs: Vec<ItemRef> = biome_needs(&json!({"biomes": r.biomes}), None);
            let short = r.mob.rsplit(':').next().unwrap_or("");
            let local = !r.mob.contains(':') || r.mob.starts_with(&format!("{}:", src.pack_id));
            let mut rule = r.clone();
            if local && entity_names.contains(short) {
                needs.push(ItemRef::new(Kind::Entity, short));
                rule.mob = short.to_string();
            }
            let label = format!("{} (weight {}, {})", r.mob, r.weight, if r.biomes.is_empty() { "every biome".to_string() } else { format!("{} biome{}", r.biomes.len(), if r.biomes.len() == 1 { "" } else { "s" }) });
            push(&mut out, Kind::Spawn, named(Kind::Spawn, "", i), label, serde_json::to_value(&rule).unwrap_or(Value::Null), needs, Vec::new());
        }
    }
    out
}

/// The table with the references to the pack's own tables written as bare names (`pack:smith` -> `smith`), so the part does not depend on the pack id.
fn portable_loot(t: &LootTable, pack_id: &str, names: &BTreeSet<String>) -> LootTable {
    let mut t = t.clone();
    for p in &mut t.pools {
        for e in &mut p.entries {
            if let EntryKind::Table(n) = &mut e.kind {
                if let Some(l) = local_loot(n, pack_id, names) {
                    *n = l;
                }
            }
        }
    }
    t
}

/// `picked` and everything they need (and what that needs), in catalogue order. A need that is not in the catalogue is left out.
pub fn closure(cat: &[Entry], picked: &[ItemRef]) -> Vec<ItemRef> {
    let mut set: BTreeSet<ItemRef> = BTreeSet::new();
    let mut stack: Vec<ItemRef> = picked.to_vec();
    while let Some(r) = stack.pop() {
        let Some(e) = cat.iter().find(|e| e.item.kind == r.kind && e.item.name == r.name) else { continue };
        if set.insert(r) {
            stack.extend(e.item.needs.iter().cloned());
        }
    }
    cat.iter().map(|e| e.item.item_ref()).filter(|r| set.contains(r)).collect()
}

/// The features and formations whose biome list names a picked biome: they stand in that biome (a boulder, an arch), so an export of the
/// biome offers them too. They are not `needs` of the biome (a feature needs its biomes: the cycle would pull everything in).
pub fn used_in_biomes(cat: &[Entry], picked: &[ItemRef]) -> Vec<ItemRef> {
    let biomes: Vec<&ItemRef> = picked.iter().filter(|r| r.kind == Kind::Biome).collect();
    cat.iter()
        .filter(|e| matches!(e.item.kind, Kind::Feature | Kind::Formation))
        .filter(|e| e.item.needs.iter().any(|n| biomes.iter().any(|b| **b == *n)))
        .map(|e| e.item.item_ref())
        .filter(|r| !picked.contains(r))
        .collect()
}

/// The things `picked` pulls in that were not picked themselves.
pub fn dependencies(cat: &[Entry], picked: &[ItemRef]) -> Vec<ItemRef> {
    closure(cat, picked).into_iter().filter(|r| !picked.contains(r)).collect()
}

/// The texts and options of an export.
#[derive(Clone, Debug, Default)]
pub struct ExportMeta {
    pub name: String,
    pub author: String,
    pub description: String,
    /// "World Studio 0.7.3".
    pub studio: String,
    /// Biomes bring the rows that place them.
    pub rows: bool,
}

/// The part made of exactly the items in `items` (the caller adds the dependencies with [`closure`]; one the person unticked stays out and the
/// import reports it). Each item must be in the catalogue.
pub fn build_part(cat: &[Entry], items: &[ItemRef], meta: &ExportMeta) -> Result<Part, PartError> {
    let mut part = Part { name: meta.name.trim().to_string(), author: meta.author.trim().to_string(), description: meta.description.trim().to_string(), studio: meta.studio.clone(), version: FORMAT, ..Part::default() };
    for r in items {
        let e = cat.iter().find(|e| e.item.kind == r.kind && e.item.name == r.name).ok_or_else(|| PartError::Item(format!("the {} \"{}\" is not in this pack", r.kind.singular(), r.name)))?;
        let mut item = e.item.clone();
        if !meta.rows {
            item.rows.clear();
        }
        part.items.push(item);
        for (path, bytes) in &e.files {
            part.files.insert(path.clone(), bytes.clone());
        }
    }
    if part.items.is_empty() {
        return Err(PartError::Item("nothing is picked".into()));
    }
    // (checked now so the person sees the problem at the export, not at the import)
    write(&part)?;
    Ok(part)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the import plan

/// The names the open pack already uses, for the content kinds that live on pages.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub entities: Vec<String>,
    pub textures: Vec<String>,
    pub structures: Vec<String>,
    pub loot: Vec<String>,
    pub stamps: Vec<String>,
}

/// What an import reads of the open pack.
pub struct Target<'a> {
    pub doc: &'a Value,
    /// The custom biomes (name, id) the world's registry already gave out: never reused.
    pub reg: &'a [(String, i32)],
    pub pack_id: &'a str,
    pub base: mc_worldgen_config::BaseKind,
    pub names: Names,
    /// Where a tree goes when its own biome is not imported with it: the name of a biome of the open document.
    pub tree_biome: Option<&'a str>,
}

/// The content an import adds to the pages.
#[derive(Clone, Debug, Default)]
pub struct ContentAdds {
    pub entities: Vec<(String, EntityDef)>,
    pub textures: Vec<(String, Vec<u8>)>,
    pub structures: Vec<(String, StructureDef, Vec<u8>)>,
    pub loot: Vec<(String, LootTable)>,
    pub spawns: Vec<SpawnRule>,
}

impl ContentAdds {
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty() && self.textures.is_empty() && self.structures.is_empty() && self.loot.is_empty() && self.spawns.is_empty()
    }
}

/// The edits an import makes. Nothing is applied until the app does it.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// The whole lists the import changed (`band_biomes`, `layers.placements` ...), one undo step.
    pub edits: Vec<(String, Value)>,
    pub content: ContentAdds,
    /// Stamps to register and save in the stamp library (name, bytes).
    pub stamps: Vec<(String, Vec<u8>)>,
    /// What it does, one line each (ids given, renames).
    pub lines: Vec<String>,
    /// What was left out or is wrong; the app puts these in the Problems list.
    pub problems: Vec<String>,
    /// The biomes it adds: (name, id).
    pub biomes: Vec<(String, i64)>,
    pub added: usize,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty() && self.content.is_empty() && self.stamps.is_empty()
    }
}

/// The items of `part` that `picked` and their needs name, in file order; a need the file does not hold is reported in `missing`.
pub fn part_closure(part: &Part, picked: &[ItemRef]) -> (Vec<ItemRef>, Vec<String>) {
    let mut set: BTreeSet<ItemRef> = BTreeSet::new();
    let mut missing = Vec::new();
    let mut stack: Vec<(ItemRef, Option<ItemRef>)> = picked.iter().map(|p| (p.clone(), None)).collect();
    while let Some((r, by)) = stack.pop() {
        match part.get(&r) {
            Some(i) => {
                if set.insert(r) {
                    stack.extend(i.needs.iter().map(|n| (n.clone(), Some(i.item_ref()))));
                }
            }
            None => {
                if let Some(by) = by {
                    let m = format!("the {} \"{}\" needs the {} \"{}\", which this file does not hold", by.kind.singular(), by.name, r.kind.singular(), r.name);
                    if !missing.contains(&m) {
                        missing.push(m);
                    }
                }
            }
        }
    }
    (part.items.iter().map(PartItem::item_ref).filter(|r| set.contains(r)).collect(), missing)
}

/// `base_2`, `base_3` ... until `taken` says no; the number it ended on is returned (0: `base` itself was free).
fn unique(taken: &dyn Fn(&str) -> bool, base: &str, max_len: usize) -> (String, u32) {
    if !taken(base) {
        return (base.to_string(), 0);
    }
    for k in 2u32.. {
        let suffix = format!("_{k}");
        let stem: String = base.chars().take(max_len.saturating_sub(suffix.len())).collect();
        let n = format!("{stem}{suffix}");
        if !taken(&n) {
            return (n, k);
        }
    }
    unreachable!("a free name")
}

fn titled(label: &str, k: u32) -> String {
    if k == 0 {
        label.to_string()
    } else {
        format!("{label} ({k})")
    }
}

/// The document an import builds up, with the validator's issues it had before the piece being added (a piece may not bring new ones).
struct Work {
    doc: Value,
    base: mc_worldgen_config::BaseKind,
    issues: BTreeSet<String>,
}

impl std::ops::Deref for Work {
    type Target = Value;
    fn deref(&self) -> &Value {
        &self.doc
    }
}

/// The validator's issues of a document as text; `None` when it does not read as a config.
fn issue_set(doc: &Value, base: mc_worldgen_config::BaseKind) -> Option<BTreeSet<String>> {
    let gen: GenConfig = serde_json::from_value(doc.clone()).ok()?;
    Some(mc_worldgen_config::WorldgenConfig::new("part", base, gen).validate().iter().map(ToString::to_string).collect())
}

impl Work {
    fn new(doc: &Value, base: mc_worldgen_config::BaseKind) -> Work {
        Work { doc: doc.clone(), base, issues: issue_set(doc, base).unwrap_or_default() }
    }
}

/// Adds `item` to the list at `path` of `work` when the result still reads as a config and the validator finds nothing new. `Err`: why not (the
/// work is left as it was).
fn try_push(work: &mut Work, path: &str, item: Value) -> Result<(), String> {
    let mut list = arr(work, path).to_vec();
    list.push(item);
    try_set(work, path, Value::Array(list))
}

fn try_set(work: &mut Work, path: &str, value: Value) -> Result<(), String> {
    let mut next = work.doc.clone();
    crate::model::set(&mut next, path, value)?;
    let gen: GenConfig = serde_json::from_value(next.clone()).map_err(|e| e.to_string())?;
    let after: BTreeSet<String> = mc_worldgen_config::WorldgenConfig::new("part", work.base, gen).validate().iter().map(ToString::to_string).collect();
    let new: Vec<&String> = after.difference(&work.issues).collect();
    if !new.is_empty() {
        return Err(format!("it would make the pack invalid: {}", new.iter().take(3).map(|m| m.as_str()).collect::<Vec<_>>().join("; ")));
    }
    work.doc = next;
    work.issues = after;
    Ok(())
}

/// A piece that names a custom biome (40 and up) that is not imported with it would land in whatever biome has that id here: it is left out.
fn dangling(plan: &mut Plan, idmap: &BTreeMap<i64, i64>, what: &str, v: &Value) -> bool {
    let mut ids = BTreeSet::new();
    collect_ids(v, &mut ids);
    let bad: Vec<String> = ids.into_iter().filter(|i| !idmap.contains_key(i)).map(|i| i.to_string()).collect();
    if bad.is_empty() {
        return false;
    }
    plan.problems.push(format!("{what} names the biome id {} of the file's pack, which is not imported with it: left out (tick the biome too)", bad.join(", ")));
    true
}

fn short_err(e: &str) -> String {
    e.chars().take(200).collect()
}

/// Turns the pieces of `part` named by `picked` (and their needs) into the edits that add them to the pack `t`.
pub fn plan_import(part: &Part, picked: &[ItemRef], t: &Target) -> Plan {
    let mut plan = Plan::default();
    let (chosen, missing) = part_closure(part, picked);
    plan.problems.extend(missing);
    let items: Vec<&PartItem> = chosen.iter().filter_map(|r| part.get(r)).collect();
    let of = |k: Kind| items.iter().copied().filter(move |i| i.kind == k);
    let mut work = Work::new(t.doc, t.base);
    let mut touched: Vec<String> = Vec::new();
    fn touch(p: &str, touched: &mut Vec<String>) {
        if !touched.iter().any(|x| x == p) {
            touched.push(p.to_string());
        }
    }

    // ---- the ids and names the biomes get (all of them first: the pieces refer to each other)
    let mut used_ids: BTreeSet<i64> = arr(&work, "band_biomes").iter().filter_map(|b| b.get("id").and_then(Value::as_i64)).chain(t.reg.iter().map(|(_, i)| i64::from(*i))).collect();
    let mut used_names: BTreeSet<String> = arr(&work, "band_biomes").iter().map(|b| str_of(b, "name").to_string()).chain(t.reg.iter().map(|(n, _)| n.clone())).collect();
    let mut used_titles: BTreeSet<String> = arr(&work, "band_biomes").iter().map(|b| str_of(b, "title").to_string()).collect();
    let mut idmap: BTreeMap<i64, i64> = BTreeMap::new();
    let mut name_map: BTreeMap<String, String> = BTreeMap::new();
    let mut new_biomes: Vec<(&PartItem, i64, String, u32, String)> = Vec::new();
    for b in of(Kind::Biome) {
        let Some(old) = b.data.get("id").and_then(Value::as_i64) else {
            plan.problems.push(format!("the biome \"{}\" has no id: left out", b.name));
            continue;
        };
        if idmap.contains_key(&old) {
            plan.problems.push(format!("the biome \"{}\" has the same id ({old}) as another biome of the file: left out", b.name));
            continue;
        }
        let Some(id) = (FIRST_ID..=LAST_ID).find(|i| !used_ids.contains(i)) else {
            plan.problems.push(format!("no free biome id is left (40 to 254): the biome \"{}\" is left out", b.name));
            continue;
        };
        used_ids.insert(id);
        let base = str_of(&b.data, "name");
        let (name, k) = unique(&|n| used_names.contains(n), if base.is_empty() { &b.name } else { base }, 64);
        used_names.insert(name.clone());
        let mut title = str_of(&b.data, "title").to_string();
        if title.is_empty() {
            title = b.name.clone();
        }
        if k > 0 {
            // (the number in brackets counts the titles: the first copy of "Cliffs" is "Cliffs (2)", whatever number its name ended on)
            let n = (2u32..).find(|n| !used_titles.contains(&format!("{title} ({n})"))).expect("a free title");
            title = format!("{title} ({n})");
        }
        used_titles.insert(title.clone());
        idmap.insert(old, id);
        name_map.insert(base.to_string(), name.clone());
        new_biomes.push((b, id, name, k, title));
    }

    // ---- stamps
    for s in of(Kind::Stamp) {
        let Some(bytes) = part.files.get(&format!("worldgen/stamps/{}.stamp", s.name)) else {
            plan.problems.push(format!("the stamp \"{}\" has no file in this part", s.name));
            continue;
        };
        if let Err(e) = stamps::Stamp::decode(bytes) {
            plan.problems.push(format!("the stamp \"{}\" is not usable: {}", s.name, short_err(&e)));
            continue;
        }
        let taken: Vec<&String> = t.names.stamps.iter().chain(plan.stamps.iter().map(|(n, _)| n)).collect();
        let (name, k) = unique_dash(&|n| taken.iter().any(|x| x.as_str() == n), &s.name);
        if k > 0 {
            plan.lines.push(format!("stamp {} -> {name} (the name was taken)", s.name));
        }
        // (the library is keyed by content: registering now lets the validator see the stamps the biomes name)
        let _ = stamps::register(bytes);
        plan.stamps.push((name, bytes.clone()));
        plan.added += 1;
    }

    // ---- biomes and the rows that place them
    for (b, id, name, k, title) in &new_biomes {
        if dangling(&mut plan, &idmap, &format!("the biome \"{}\"", b.name), &b.data) {
            // (nothing else may point at it: its rows, features and formations name an id no biome gets)
            idmap.remove(&b.data.get("id").and_then(Value::as_i64).unwrap_or(-1));
            continue;
        }
        let mut v = b.data.clone();
        remap_ids(&mut v, &idmap);
        v["id"] = json!(id);
        v["name"] = json!(name);
        if *k > 0 {
            v["title"] = json!(title);
        }
        if let Some(d) = v.get_mut("decorator").and_then(Value::as_object_mut) {
            d.insert("biome".into(), json!(id));
        }
        match try_push(&mut work, "band_biomes", v) {
            Ok(()) => {
                touch("band_biomes", &mut touched);
                plan.biomes.push((name.clone(), *id));
                plan.added += 1;
                plan.lines.push(format!("biome {} -> id {id}{}", b.name, if name != str_of(&b.data, "name") { format!(", renamed {name}") } else { String::new() }));
            }
            Err(e) => {
                plan.problems.push(format!("the biome \"{}\" does not fit this Studio's config and was left out: {}", b.name, short_err(&e)));
                // (nothing else may point at it)
                idmap.remove(&b.data.get("id").and_then(Value::as_i64).unwrap_or(-1));
                continue;
            }
        }
        for r in &b.rows {
            if dangling(&mut plan, &idmap, &format!("a placement row of the biome \"{}\" ({})", b.name, r.path), &r.row) {
                continue;
            }
            let mut row = r.row.clone();
            remap_ids(&mut row, &idmap);
            if r.path == "bands" {
                if let Some(rn) = row.get("biome").and_then(Value::as_str).and_then(|n| name_map.get(n)) {
                    row["biome"] = json!(rn);
                }
            }
            match try_push(&mut work, &r.path, row) {
                Ok(()) => touch(&r.path, &mut touched),
                Err(e) => plan.problems.push(format!("a placement row of the biome \"{}\" ({}) was left out: {}", b.name, r.path, short_err(&e))),
            }
        }
    }

    // ---- named world gen pieces: regions first (the formations name them)
    let mut region_map: BTreeMap<String, String> = BTreeMap::new();
    let mut taken_regions: BTreeSet<String> = arr(&work, "layers.regions").iter().map(|r| str_of(r, "name").to_string()).filter(|n| !n.is_empty()).collect();
    for r in of(Kind::Region) {
        if dangling(&mut plan, &idmap, &format!("the region \"{}\"", r.name), &r.data) {
            continue;
        }
        let mut v = r.data.clone();
        remap_ids(&mut v, &idmap);
        let old = str_of(&r.data, "name").to_string();
        if !old.is_empty() {
            let (n, k) = unique(&|n| taken_regions.contains(n), &old, 64);
            taken_regions.insert(n.clone());
            if k > 0 {
                plan.lines.push(format!("region {old} -> {n} (the name was taken)"));
            }
            v["name"] = json!(n);
            region_map.insert(old, n);
        }
        add_piece(&mut work, "layers.regions", v, r, &mut plan, &mut touched);
    }
    let mut taken_formations: BTreeSet<String> = arr(&work, "formations").iter().map(|r| str_of(r, "name").to_string()).filter(|n| !n.is_empty()).collect();
    for f in of(Kind::Formation) {
        if dangling(&mut plan, &idmap, &format!("the formation \"{}\"", f.name), &f.data) {
            continue;
        }
        let mut v = f.data.clone();
        remap_ids(&mut v, &idmap);
        if let Some(rs) = v.get_mut("filter").and_then(|x| x.get_mut("regions")).and_then(Value::as_array_mut) {
            for r in rs {
                if let Some(n) = r.as_str().and_then(|s| region_map.get(s)) {
                    *r = json!(n);
                }
            }
        }
        let old = str_of(&f.data, "name").to_string();
        if !old.is_empty() {
            let (n, k) = unique(&|n| taken_formations.contains(n), &old, 64);
            taken_formations.insert(n.clone());
            if k > 0 {
                plan.lines.push(format!("formation {old} -> {n} (the name was taken)"));
            }
            v["name"] = json!(n);
        }
        add_piece(&mut work, "formations", v, f, &mut plan, &mut touched);
    }
    let mut taken_features: BTreeSet<String> = arr(&work, "custom_features").iter().map(|r| str_of(r, "name").to_string()).filter(|n| !n.is_empty()).collect();
    for f in of(Kind::Feature) {
        if dangling(&mut plan, &idmap, &format!("the custom feature \"{}\"", f.name), &f.data) {
            continue;
        }
        let mut v = f.data.clone();
        remap_ids(&mut v, &idmap);
        let old = str_of(&f.data, "name").to_string();
        if !old.is_empty() {
            // (a feature name is at most 40 characters)
            let (n, k) = unique(&|n| taken_features.contains(n), &old, 40);
            taken_features.insert(n.clone());
            if k > 0 {
                plan.lines.push(format!("custom feature {old} -> {n} (the name was taken)"));
            }
            v["name"] = json!(n);
        }
        // its points get a salt of their own: the pack's other features keep theirs, and the imported one never copies another's pattern
        if let Some(o) = v.as_object_mut() {
            o.insert("salt".into(), json!(crate::features_ui::next_salt(&work)));
        }
        add_piece(&mut work, "custom_features", v, f, &mut plan, &mut touched);
    }
    for s in of(Kind::ShoreVariant) {
        if dangling(&mut plan, &idmap, &format!("the shore variant \"{}\"", s.name), &s.data) {
            continue;
        }
        let mut v = s.data.clone();
        remap_ids(&mut v, &idmap);
        add_piece(&mut work, "layers.shore_variants", v, s, &mut plan, &mut touched);
    }
    for o in of(Kind::Ore) {
        add_piece(&mut work, "ores", o.data.clone(), o, &mut plan, &mut touched);
    }
    // trees: into their own biome when it came along, else into the biome the person picked
    for tr in of(Kind::Tree) {
        let target = name_map.get(&tr.from).cloned().filter(|n| plan.biomes.iter().any(|(b, _)| b == n)).or_else(|| t.tree_biome.map(str::to_string));
        let Some(target) = target else {
            plan.problems.push(format!("the tree \"{}\" has no biome to go into: pick one for the trees", tr.name));
            continue;
        };
        let mut list = arr(&work, "band_biomes").to_vec();
        let Some(b) = list.iter_mut().find(|b| str_of(b, "name") == target) else {
            plan.problems.push(format!("the tree \"{}\" cannot go into \"{target}\": there is no such biome", tr.name));
            continue;
        };
        let existing: Vec<Value> = b.get("decoration").and_then(|d| d.get("custom_trees")).and_then(Value::as_array).cloned().unwrap_or_default();
        // (the biome of the same import already has it)
        if existing.contains(&tr.data) {
            continue;
        }
        let mut tree = tr.data.clone();
        let base = str_of(&tr.data, "name").to_string();
        let (n, k) = unique(&|n| existing.iter().any(|e| str_of(e, "name") == n), &base, 32);
        tree["name"] = json!(n);
        if k > 0 {
            plan.lines.push(format!("tree {base} -> {n} in {target} (the name was taken)"));
        }
        let mut trees = existing;
        trees.push(tree);
        if !b.get("decoration").is_some_and(Value::is_object) {
            b["decoration"] = json!({});
        }
        b["decoration"]["custom_trees"] = Value::Array(trees);
        match try_set(&mut work, "band_biomes", Value::Array(list)) {
            Ok(()) => {
                touch("band_biomes", &mut touched);
                plan.added += 1;
            }
            Err(e) => plan.problems.push(format!("the tree \"{}\" does not fit this Studio's config and was left out: {}", tr.name, short_err(&e))),
        }
    }
    for p in &touched {
        if let Some(v) = crate::model::get(&work, p) {
            plan.edits.push((p.clone(), v.clone()));
        }
    }

    // ---- content
    plan_content(part, &items, t, &idmap, &mut plan);
    plan
}

fn add_piece(work: &mut Work, path: &str, v: Value, item: &PartItem, plan: &mut Plan, touched: &mut Vec<String>) {
    match try_push(work, path, v) {
        Ok(()) => {
            if !touched.iter().any(|x| x == path) {
                touched.push(path.to_string());
            }
            plan.added += 1;
        }
        Err(e) => plan.problems.push(format!("the {} \"{}\" does not fit this Studio's config and was left out: {}", item.kind.singular(), item.name, short_err(&e))),
    }
}

/// Like [`unique`] for the names of stamps (`name-2`).
fn unique_dash(taken: &dyn Fn(&str) -> bool, base: &str) -> (String, u32) {
    if !taken(base) {
        return (base.to_string(), 0);
    }
    for k in 2u32.. {
        let n = format!("{base}-{k}");
        if !taken(&n) {
            return (n, k);
        }
    }
    unreachable!("a free name")
}

fn plan_content(part: &Part, items: &[&PartItem], t: &Target, idmap: &BTreeMap<i64, i64>, plan: &mut Plan) {
    let of = |k: Kind| items.iter().copied().filter(move |i| i.kind == k);
    let name_for = |taken: &dyn Fn(&str) -> bool, base: &str| unique(taken, base, 64);
    let file = |p: String| part.files.get(&p);
    let pack_ref = |n: &str| if t.pack_id.is_empty() { n.to_string() } else { format!("{}:{n}", t.pack_id) };

    // loot tables
    let mut loot_map: BTreeMap<String, String> = BTreeMap::new();
    let mut loot_parsed: Vec<(&PartItem, LootTable)> = Vec::new();
    let mut taken_loot: BTreeSet<String> = t.names.loot.iter().cloned().collect();
    for l in of(Kind::Loot) {
        let Some(bytes) = file(format!("loot/{}.json", l.name)) else {
            plan.problems.push(format!("the loot table \"{}\" has no file in this part", l.name));
            continue;
        };
        match LootTable::parse(bytes) {
            Ok(table) => {
                let (n, k) = name_for(&|n| taken_loot.contains(n), &l.name);
                taken_loot.insert(n.clone());
                if k > 0 {
                    plan.lines.push(format!("loot table {} -> {n} (the name was taken)", l.name));
                }
                loot_map.insert(l.name.clone(), n);
                loot_parsed.push((l, table));
            }
            Err(e) => plan.problems.push(format!("the loot table \"{}\" is not valid: {}", l.name, short_err(&e))),
        }
    }
    // (the references of a part are bare names; a reference to another pack or a vanilla table has a prefix and stays)
    let rewrite_loot = |r: &str| -> String {
        match loot_map.get(r) {
            Some(n) => pack_ref(n),
            None => r.to_string(),
        }
    };
    for (l, mut table) in loot_parsed {
        for p in &mut table.pools {
            for e in &mut p.entries {
                if let EntryKind::Table(n) = &mut e.kind {
                    if loot_map.contains_key(n.as_str()) {
                        *n = loot_map[n.as_str()].clone();
                    }
                }
            }
        }
        if let Err(e) = table.validate() {
            plan.problems.push(format!("the loot table \"{}\" is not valid: {}", l.name, short_err(&e)));
            continue;
        }
        plan.content.loot.push((loot_map[&l.name].clone(), table));
        plan.added += 1;
    }

    // textures
    let mut tex_map: BTreeMap<String, String> = BTreeMap::new();
    let mut taken_tex: BTreeSet<String> = t.names.textures.iter().cloned().collect();
    for x in of(Kind::Texture) {
        let Some(bytes) = file(format!("textures/entity/{}.png", x.name)) else {
            plan.problems.push(format!("the texture \"{}\" has no file in this part", x.name));
            continue;
        };
        if mc_content::entities::png_size(bytes).is_none() {
            plan.problems.push(format!("the texture \"{}\" is not a PNG picture", x.name));
            continue;
        }
        let (n, k) = name_for(&|n| taken_tex.contains(n), &x.name);
        taken_tex.insert(n.clone());
        if k > 0 {
            plan.lines.push(format!("texture {} -> {n} (the name was taken)", x.name));
        }
        tex_map.insert(x.name.clone(), n.clone());
        plan.content.textures.push((n, bytes.clone()));
        plan.added += 1;
    }

    // entities
    let mut ent_map: BTreeMap<String, String> = BTreeMap::new();
    let mut taken_ent: BTreeSet<String> = t.names.entities.iter().cloned().collect();
    for e in of(Kind::Entity) {
        let Some(bytes) = file(format!("entities/{}.json", e.name)) else {
            plan.problems.push(format!("the entity \"{}\" has no file in this part", e.name));
            continue;
        };
        let mut def = match EntityDef::parse(bytes) {
            Ok(d) => d,
            Err(m) => {
                plan.problems.push(format!("the entity \"{}\" is not valid: {}", e.name, short_err(&m)));
                continue;
            }
        };
        let (n, k) = name_for(&|n| taken_ent.contains(n), &e.name);
        taken_ent.insert(n.clone());
        if k > 0 {
            plan.lines.push(format!("entity {} -> {n} (the name was taken)", e.name));
            def.name = titled(&def.name, k);
        }
        if let Some(n) = tex_map.get(&def.texture) {
            def.texture = n.clone();
        }
        if !def.loot_table.is_empty() {
            def.loot_table = rewrite_loot(&def.loot_table);
        }
        if let Err(m) = def.validate() {
            plan.problems.push(format!("the entity \"{}\" is not valid: {}", e.name, short_err(&m)));
            continue;
        }
        ent_map.insert(e.name.clone(), n.clone());
        plan.content.entities.push((n, def));
        plan.added += 1;
    }

    // structures
    let mut taken_st: BTreeSet<String> = t.names.structures.iter().cloned().collect();
    for s in of(Kind::Structure) {
        let (Some(json), Some(schem)) = (file(format!("structures/{}.json", s.name)), file(format!("structures/{}.schematic", s.name))) else {
            plan.problems.push(format!("the structure \"{}\" is missing its .json or .schematic file in this part", s.name));
            continue;
        };
        let mut def = match StructureDef::parse(json) {
            Ok(d) => d,
            Err(m) => {
                plan.problems.push(format!("the structure \"{}\" is not valid: {}", s.name, short_err(&m)));
                continue;
            }
        };
        let (n, k) = name_for(&|n| taken_st.contains(n), &s.name);
        taken_st.insert(n.clone());
        if k > 0 {
            plan.lines.push(format!("structure {} -> {n} (the name was taken)", s.name));
            if !def.title.is_empty() {
                def.title = titled(&def.title, k);
            }
        }
        if dangling(plan, idmap, &format!("the structure \"{}\"", s.name), &json!({"biomes": def.standalone.biomes})) {
            continue;
        }
        for b in &mut def.standalone.biomes {
            if let Some(&nb) = idmap.get(&i64::from(*b)) {
                *b = nb as i32;
            }
        }
        if !def.loot_table.is_empty() {
            def.loot_table = rewrite_loot(&def.loot_table);
        }
        plan.content.structures.push((n, def, schem.clone()));
        plan.added += 1;
    }

    // spawn rules
    for s in of(Kind::Spawn) {
        let mut rule: SpawnRule = match serde_json::from_value(s.data.clone()) {
            Ok(r) => r,
            Err(e) => {
                plan.problems.push(format!("the spawn rule \"{}\" is not valid: {}", s.name, short_err(&e.to_string())));
                continue;
            }
        };
        if dangling(plan, idmap, &format!("the spawn rule \"{}\"", s.name), &json!({"biomes": rule.biomes})) {
            continue;
        }
        for b in &mut rule.biomes {
            if let Some(&nb) = idmap.get(&i64::from(*b)) {
                *b = nb as i32;
            }
        }
        if let Some(n) = ent_map.get(&rule.mob) {
            rule.mob = n.clone();
        }
        if let Err(m) = rule.validate() {
            plan.problems.push(format!("the spawn rule \"{}\" is not valid: {}", s.name, short_err(&m)));
            continue;
        }
        plan.content.spawns.push(rule);
        plan.added += 1;
    }
}

/// The texts of the import summary: one line per piece the plan adds, and a count.
pub fn summary(plan: &Plan) -> Vec<String> {
    let mut v = vec![format!("{} piece{} will be added.", plan.added, if plan.added == 1 { "" } else { "s" })];
    v.extend(plan.lines.iter().cloned());
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Editor;
    use mc_worldgen_config::WorldgenConfig;

    fn empty_content() -> BTreeMap<String, Vec<u8>> {
        BTreeMap::new()
    }

    fn editor_with_biomes(n: usize) -> Editor {
        let mut e = Editor::new(WorldgenConfig::vanilla());
        for t in 0..n {
            let (op, _) = crate::surface::add_surface_biome(e.doc(), &[]).unwrap();
            match op {
                crate::ui_pages::Op::Many(m, k) => {
                    e.set_many(&m, &k, t as f64).unwrap();
                }
                crate::ui_pages::Op::Set(p, v) => {
                    e.set(&p, v, t as f64).unwrap();
                }
                crate::ui_pages::Op::Focus(_) => {}
            }
        }
        e
    }

    fn apply_plan(e: &mut Editor, plan: &Plan, now: f64) {
        if !plan.edits.is_empty() {
            e.set_many(&plan.edits, "parts-import", now).unwrap();
        }
    }

    fn target<'a>(doc: &'a Value, reg: &'a [(String, i32)], names: Names) -> Target<'a> {
        Target { doc, reg, pack_id: "mine", base: mc_worldgen_config::BaseKind::VanillaDefault, names, tree_biome: None }
    }

    fn source<'a>(e: &'a Editor, vanilla: &'a Value, content: &'a BTreeMap<String, Vec<u8>>, stamps: &'a [(String, String)]) -> Source<'a> {
        Source { doc: e.doc(), vanilla, content, pack_id: "mine", stamps }
    }

    fn vanilla_doc() -> Value {
        Editor::new(WorldgenConfig::vanilla()).doc().clone()
    }

    fn roundtrip(part: &Part) -> Part {
        read(&write(part).unwrap()).unwrap()
    }

    fn meta() -> ExportMeta {
        ExportMeta { name: "Test".into(), studio: "World Studio test".into(), rows: true, ..ExportMeta::default() }
    }

    #[test]
    fn a_biome_export_offers_the_features_that_stand_in_it() {
        let mut e = editor_with_biomes(1);
        let id = e.cfg().gen.band_biomes[0].id;
        for (n, biomes) in [vec![id], vec![1], vec![]].into_iter().enumerate() {
            let op = crate::features_ui::add_feature_op(e.doc());
            match op {
                crate::ui_pages::Op::Set(p, v) => e.set(&p, v, 1.0 + n as f64).unwrap(),
                _ => panic!("a Set"),
            };
            e.set(&format!("custom_features[{n}].placement.biomes"), json!(biomes), 9.0 + n as f64).unwrap();
        }
        let vanilla = vanilla_doc();
        let content = empty_content();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        let biome = cat.iter().find(|x| x.item.kind == Kind::Biome).unwrap().item.item_ref();
        let used = used_in_biomes(&cat, std::slice::from_ref(&biome));
        assert_eq!(used, vec![ItemRef::new(Kind::Feature, "Feature 1")]);
        // not a need: exporting the feature alone pulls the biome in, the biome alone does not pull the feature in
        assert_eq!(closure(&cat, std::slice::from_ref(&biome)), vec![biome]);
        assert!(used_in_biomes(&cat, &[]).is_empty());
    }

    #[test]
    fn a_biome_round_trips_with_its_settings_and_a_new_id() {
        let mut e = editor_with_biomes(1);
        e.set("band_biomes[0].base_height", json!(1.2), 5.0).unwrap();
        e.set("band_biomes[0].temperature", json!(0.1), 6.0).unwrap();
        e.set("band_biomes[0].title", json!("Tall One"), 7.0).unwrap();
        let vanilla = vanilla_doc();
        let content = empty_content();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        let biome = cat.iter().find(|x| x.item.kind == Kind::Biome).unwrap();
        assert_eq!(biome.item.label, "Tall One (surface_biome, id 40)");
        assert_eq!(biome.item.rows.len(), 1, "the weighted row of the Surface page");
        let part = build_part(&cat, &[biome.item.item_ref()], &meta()).unwrap();
        let back = roundtrip(&part);
        assert_eq!((back.name.as_str(), back.version), ("Test", FORMAT));
        assert_eq!(back.items.len(), 1);
        // into vanilla, with an id the world already gave away: the new biome takes the next free one
        let mut target_ed = Editor::new(WorldgenConfig::vanilla());
        let reg = vec![("old_one".to_string(), 40)];
        let plan = plan_import(&back, &[ItemRef::new(Kind::Biome, "surface_biome")], &target(target_ed.doc(), &reg, Names::default()));
        assert!(plan.problems.is_empty(), "{:?}", plan.problems);
        assert_eq!(plan.biomes, vec![("surface_biome".to_string(), 41)]);
        apply_plan(&mut target_ed, &plan, 1.0);
        let (a, b) = (&e.cfg().gen.band_biomes[0], &target_ed.cfg().gen.band_biomes[0]);
        assert_eq!((b.id, b.name.as_str(), b.title.as_str()), (41, "surface_biome", "Tall One"));
        assert_eq!((b.base_height, b.temperature, b.colors.sky), (a.base_height, a.temperature, a.colors.sky));
        assert_eq!(b.decorator.biome, 41, "the decorator row names the new id");
        assert_eq!(target_ed.doc()["layers"]["placements"].as_array().unwrap().iter().filter(|r| r["biome"] == 41).count(), 1, "the placement row came and names the new id");
        assert!(target_ed.issues().is_empty(), "{:?}", target_ed.issues());
        // one undo step takes everything back
        assert!(target_ed.undo());
        assert!(target_ed.cfg().gen.band_biomes.is_empty());
        // without the rows option the placement row stays behind
        let no_rows = ExportMeta { rows: false, ..meta() };
        let part2 = build_part(&cat, &[biome.item.item_ref()], &no_rows).unwrap();
        assert!(part2.items[0].rows.is_empty());
    }

    #[test]
    fn a_clash_is_renamed_and_ids_are_never_reused() {
        let e = editor_with_biomes(2);
        let vanilla = vanilla_doc();
        let content = empty_content();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        let both: Vec<ItemRef> = cat.iter().filter(|x| x.item.kind == Kind::Biome).map(|x| x.item.item_ref()).collect();
        let part = roundtrip(&build_part(&cat, &both, &meta()).unwrap());
        // into the same document: both names are taken
        let plan = plan_import(&part, &both, &target(e.doc(), &[], Names::default()));
        assert!(plan.problems.is_empty(), "{:?}", plan.problems);
        assert_eq!(plan.biomes, vec![("surface_biome_3".to_string(), 42), ("surface_biome_2_2".to_string(), 43)]);
        let mut e2 = editor_with_biomes(2);
        apply_plan(&mut e2, &plan, 10.0);
        let list = &e2.cfg().gen.band_biomes;
        assert_eq!(list.len(), 4);
        assert_eq!(list[2].title, "Surface Biome (2)", "a title gets the number in brackets");
        assert_eq!(list[3].title, "Surface Biome 2 (2)");
        let ids: BTreeSet<i32> = list.iter().map(|b| b.id).collect();
        assert_eq!(ids.len(), 4);
        assert!(e2.issues().is_empty(), "{:?}", e2.issues());
        // the placement rows point at the new ids
        let placements = e2.doc()["layers"]["placements"].as_array().unwrap();
        assert!(placements.iter().any(|r| r["biome"] == 42) && placements.iter().any(|r| r["biome"] == 43));
    }

    #[test]
    fn a_dependency_is_pulled_in_and_an_unticked_one_is_reported() {
        let e = editor_with_biomes(1);
        // a formation that only stands in biome 40
        let mut e = e;
        let f = json!({"name": "stack1", "kind": "pillar", "filter": {"biomes": [40]}});
        let mut doc_formations = vec![f];
        e.set("formations", Value::Array(std::mem::take(&mut doc_formations)), 5.0).unwrap_or_else(|err| panic!("{err}"));
        let vanilla = vanilla_doc();
        let content = empty_content();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        let formation = ItemRef::new(Kind::Formation, "stack1");
        assert_eq!(dependencies(&cat, std::slice::from_ref(&formation)), vec![ItemRef::new(Kind::Biome, "surface_biome")]);
        let all = closure(&cat, std::slice::from_ref(&formation));
        assert_eq!(all.len(), 2);
        // exported with its biome the import gives the formation the biome's new id
        let part = roundtrip(&build_part(&cat, &all, &meta()).unwrap());
        let mut t = Editor::new(WorldgenConfig::vanilla());
        let reg = vec![("gone".to_string(), 40)];
        let plan = plan_import(&part, std::slice::from_ref(&formation), &target(t.doc(), &reg, Names::default()));
        assert!(plan.problems.is_empty(), "{:?}", plan.problems);
        apply_plan(&mut t, &plan, 1.0);
        assert_eq!(t.cfg().gen.band_biomes[0].id, 41);
        assert_eq!(t.doc()["formations"][0]["filter"]["biomes"], json!([41]));
        // exported without the biome: the formation still imports; the file lacks the biome and the plan says so only when it is asked for
        let lone = roundtrip(&build_part(&cat, std::slice::from_ref(&formation), &meta()).unwrap());
        let (_, missing) = part_closure(&lone, std::slice::from_ref(&formation));
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert!(missing[0].contains("needs the biome"));
        let plan2 = plan_import(&lone, &[formation], &target(Editor::new(WorldgenConfig::vanilla()).doc(), &[], Names::default()));
        // (a formation that names a biome that is not in the file is not put into whatever biome has that id here)
        assert!(plan2.problems.iter().any(|p| p.contains("not imported with it")), "{:?}", plan2.problems);
        assert_eq!(plan2.added, 0);
        assert!(plan2.edits.is_empty());
    }

    fn loot_table(name_ref: Option<&str>) -> LootTable {
        let mut t = LootTable::parse(br#"{"pools":[{"rolls":1,"entries":[{"type":"item","name":"minecraft:bread","weight":1}]}]}"#).unwrap();
        if let Some(r) = name_ref {
            t.pools[0].entries.push(mc_content::loot::Entry { kind: EntryKind::Table(r.to_string()), weight: 1, quality: 0, conditions: Vec::new(), functions: Vec::new() });
        }
        t
    }

    fn structure_content() -> (BTreeMap<String, Vec<u8>>, Vec<u8>) {
        let mut s = mc_core::schematic::Schematic::new(5, 4, 6);
        for z in 0..6 {
            for x in 0..5 {
                s.set(x, 0, z, 4, 0);
            }
        }
        s.set(2, 1, 0, 64, 0);
        let schem = s.write();
        let def = StructureDef { title: "Hut".into(), loot_table: "mine:chest_loot".into(), ..StructureDef::default() };
        let mut content = BTreeMap::new();
        content.extend(mc_content::structures::pack_entries("hut", &def, &schem).unwrap());
        content.extend(mc_content::loot::pack_entries("chest_loot", &loot_table(Some("mine:extra"))).unwrap());
        content.extend(mc_content::loot::pack_entries("extra", &loot_table(None)).unwrap());
        (content, schem)
    }

    #[test]
    fn a_structure_with_its_loot_tables_and_schematic_round_trips() {
        let (content, schem) = structure_content();
        let e = Editor::new(WorldgenConfig::vanilla());
        let vanilla = vanilla_doc();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        let hut = ItemRef::new(Kind::Structure, "hut");
        let deps = dependencies(&cat, std::slice::from_ref(&hut));
        assert_eq!(deps, vec![ItemRef::new(Kind::Loot, "chest_loot"), ItemRef::new(Kind::Loot, "extra")], "the table and the table it points at");
        let part = roundtrip(&build_part(&cat, &closure(&cat, std::slice::from_ref(&hut)), &meta()).unwrap());
        assert!(part.files.contains_key("structures/hut.schematic") && part.files.contains_key("loot/extra.json"));
        // the target already has a loot table called extra and a structure called hut
        let names = Names { loot: vec!["extra".into()], structures: vec!["hut".into()], ..Names::default() };
        let t = Editor::new(WorldgenConfig::vanilla());
        let plan = plan_import(&part, &[hut], &Target { doc: t.doc(), reg: &[], pack_id: "other", base: mc_worldgen_config::BaseKind::VanillaDefault, names, tree_biome: None });
        assert!(plan.problems.is_empty(), "{:?}", plan.problems);
        let c = &plan.content;
        assert_eq!(c.structures.len(), 1);
        let (name, def, file) = &c.structures[0];
        assert_eq!((name.as_str(), def.title.as_str()), ("hut_2", "Hut (2)"));
        assert_eq!(*file, schem, "the schematic file is carried byte for byte");
        assert_eq!(def.loot_table, "other:chest_loot", "the reference names the table in the importing pack");
        let mut loot: Vec<&str> = c.loot.iter().map(|(n, _)| n.as_str()).collect();
        loot.sort();
        assert_eq!(loot, vec!["chest_loot", "extra_2"], "the table that clashed was renamed");
        let chest = &c.loot.iter().find(|(n, _)| n == "chest_loot").unwrap().1;
        assert!(chest.references().contains(&"extra_2"), "and the table that pointed at it follows: {:?}", chest.references());
    }

    #[test]
    fn an_entity_brings_its_texture_and_loot_and_a_spawn_rule_its_entity() {
        let mut content = BTreeMap::new();
        let def = EntityDef { name: "Cave Zombie".into(), texture: "cavez".into(), loot_table: "mine:zloot".into(), ..EntityDef::default() };
        let png = {
            let mut out = Vec::new();
            let mut enc = png::Encoder::new(&mut out, 64, 32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&vec![255u8; 64 * 32 * 4]).unwrap();
            out
        };
        content.extend(mc_content::entities::pack_entries("cave_zombie", &def, Some(&png)).unwrap());
        content.extend(mc_content::loot::pack_entries("zloot", &loot_table(None)).unwrap());
        let rule = SpawnRule { mob: "cave_zombie".into(), biomes: vec![1], ..SpawnRule::default() };
        content.insert("spawns.json".into(), mc_content::entities::SpawnsFile { rules: vec![rule], ..Default::default() }.to_json().into_bytes());
        let e = Editor::new(WorldgenConfig::vanilla());
        let vanilla = vanilla_doc();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        let spawn = ItemRef::new(Kind::Spawn, "spawn_1");
        let all = closure(&cat, std::slice::from_ref(&spawn));
        assert_eq!(all.len(), 4, "{all:?}");
        let part = roundtrip(&build_part(&cat, &all, &meta()).unwrap());
        let t = Editor::new(WorldgenConfig::vanilla());
        let names = Names { entities: vec!["cave_zombie".into()], textures: vec!["cavez".into()], ..Names::default() };
        let plan = plan_import(&part, &[spawn], &target(t.doc(), &[], names));
        assert!(plan.problems.is_empty(), "{:?}", plan.problems);
        let (en, ed) = &plan.content.entities[0];
        assert_eq!((en.as_str(), ed.name.as_str(), ed.texture.as_str(), ed.loot_table.as_str()), ("cave_zombie_2", "Cave Zombie (2)", "cavez_2", "mine:zloot"));
        assert_eq!(plan.content.textures[0].0, "cavez_2");
        assert_eq!(plan.content.spawns[0].mob, "cave_zombie_2", "the rule follows the renamed entity");
        assert_eq!(plan.content.spawns[0].biomes, vec![1], "vanilla biome ids stay");
    }

    #[test]
    fn a_tree_goes_into_the_picked_biome_and_a_clash_is_renamed() {
        let mut e = editor_with_biomes(1);
        let tree = json!({"name": "pine", "base": "pine"});
        e.set("band_biomes[0].decoration", json!({"custom_trees": [tree]}), 5.0).unwrap();
        let vanilla = vanilla_doc();
        let content = empty_content();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        let tr = ItemRef::new(Kind::Tree, "surface_biome/pine");
        assert!(cat.iter().any(|x| x.item.item_ref() == tr));
        let part = roundtrip(&build_part(&cat, std::slice::from_ref(&tr), &meta()).unwrap());
        // no biome to put it in
        let mut t = editor_with_biomes(1);
        let none = plan_import(&part, std::slice::from_ref(&tr), &target(t.doc(), &[], Names::default()));
        assert_eq!(none.problems.len(), 1);
        // into the picked one
        let plan = plan_import(&part, &[tr], &Target { doc: t.doc(), reg: &[], pack_id: "x", base: mc_worldgen_config::BaseKind::VanillaDefault, names: Names::default(), tree_biome: Some("surface_biome") });
        assert!(plan.problems.is_empty(), "{:?}", plan.problems);
        apply_plan(&mut t, &plan, 1.0);
        let trees = &t.cfg().gen.band_biomes[0].decoration.as_ref().unwrap().custom_trees;
        assert_eq!(trees.len(), 1);
        assert!(t.issues().is_empty(), "{:?}", t.issues());
    }

    #[test]
    fn bad_files_are_refused_cleanly() {
        assert!(matches!(read(b"not a zip at all"), Err(PartError::Zip(_))));
        assert!(matches!(read(&[]), Err(PartError::Zip(_))));
        let zip_of = |entries: &[(&str, &[u8])]| {
            let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
            for (n, b) in entries {
                z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
                z.write_all(b).unwrap();
            }
            z.finish().unwrap().into_inner()
        };
        // a zip without part.json
        assert_eq!(read(&zip_of(&[("a.txt", b"x")])).unwrap_err(), PartError::Missing);
        // a zip-slip name
        assert!(matches!(read(&zip_of(&[("../evil.json", b"{}")])), Err(PartError::UnsafePath(_))));
        // not JSON, not a part, no version, an unknown key
        assert!(matches!(read(&zip_of(&[(MANIFEST, b"{ nope")])), Err(PartError::Manifest(_))));
        assert!(matches!(read(&zip_of(&[(MANIFEST, br#"{"kind":"mcwg","version":1,"items":[]}"#)])), Err(PartError::NotAPart(_))));
        assert!(matches!(read(&zip_of(&[(MANIFEST, br#"{"kind":"mcpart","items":[]}"#)])), Err(PartError::Manifest(_))));
        let strict = read(&zip_of(&[(MANIFEST, br#"{"kind":"mcpart","version":1,"items":[],"surprise":1}"#)])).unwrap_err();
        assert!(strict.to_string().contains("unknown key"), "{strict}");
        let item_key = read(&zip_of(&[(MANIFEST, br#"{"kind":"mcpart","version":1,"items":[{"kind":"ore","name":"a","extra":1}]}"#)])).unwrap_err();
        assert!(item_key.to_string().contains("unknown key"), "{item_key}");
        let kind = read(&zip_of(&[(MANIFEST, br#"{"kind":"mcpart","version":1,"items":[{"kind":"wizard","name":"a"}]}"#)])).unwrap_err();
        assert!(kind.to_string().contains("unknown kind"), "{kind}");
        // an entry over its limit, and a bomb whose header lies are caught by the limit
        let big = vec![0u8; 70 * 1024];
        assert!(matches!(read(&zip_of(&[(MANIFEST, br#"{"kind":"mcpart","version":1,"items":[]}"#), ("entities/x.json", &big)])), Err(PartError::TooBig(_))));
        // a good empty part reads, with a warning for a file it does not know
        let ok = read(&zip_of(&[(MANIFEST, br#"{"kind":"mcpart","version":1,"studio":"s","items":[]}"#), ("readme.txt", b"hi")])).unwrap();
        assert!(ok.items.is_empty() && ok.warnings.len() == 1, "{:?}", ok.warnings);
        // nothing picked is not an export
        assert!(build_part(&[], &[], &meta()).is_err());
    }

    #[test]
    fn a_newer_format_is_read_as_far_as_it_is_known() {
        let text = br#"{"kind":"mcpart","version":7,"studio":"World Studio 9","future":true,"items":[
            {"kind":"ore","name":"ore_1","label":"Ore","data":{"block":14,"size":9,"count":2,"min_y":0,"max_y":40,"dist":"linear"},"newkey":1},
            {"kind":"hologram","name":"h"}]}"#;
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        z.start_file(MANIFEST, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(text).unwrap();
        let part = read(&z.finish().unwrap().into_inner()).unwrap();
        assert_eq!(part.version, 7);
        assert_eq!(part.items.len(), 1, "the unknown kind is left out");
        assert!(part.warnings.iter().any(|w| w.contains("newer")) && part.warnings.iter().any(|w| w.contains("hologram")), "{:?}", part.warnings);
    }

    #[test]
    fn writing_is_deterministic_and_an_invalid_piece_does_not_enter() {
        let e = editor_with_biomes(1);
        let vanilla = vanilla_doc();
        let content = empty_content();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        let r = cat[0].item.item_ref();
        let a = write(&build_part(&cat, std::slice::from_ref(&r), &meta()).unwrap()).unwrap();
        let b = write(&build_part(&cat, &[r], &meta()).unwrap()).unwrap();
        assert_eq!(a, b);
        // a biome whose JSON has a key the config does not know is left out and reported; the rest of the import goes on
        let mut part = read(&a).unwrap();
        part.items[0].data["not_a_key"] = json!(1);
        let plan = plan_import(&part, &[part.items[0].item_ref()], &target(Editor::new(WorldgenConfig::vanilla()).doc(), &[], Names::default()));
        assert_eq!(plan.problems.len(), 1, "{:?}", plan.problems);
        assert!(plan.problems[0].contains("left out"));
        assert!(plan.edits.is_empty() && plan.is_empty());
    }

    #[test]
    fn a_stamp_travels_by_its_bytes_and_a_vanilla_pack_offers_nothing() {
        let e = Editor::new(WorldgenConfig::vanilla());
        let vanilla = vanilla_doc();
        let content = empty_content();
        assert!(catalogue(&source(&e, &vanilla, &content, &[])).is_empty(), "nothing custom in a vanilla pack");
        let bytes = stamps::Stamp::flat_height(16, 4).encode();
        let sha = stamps::register(&bytes).unwrap();
        let known = vec![("flat".to_string(), sha.clone())];
        let cat = catalogue(&source(&e, &vanilla, &content, &known));
        assert_eq!(cat.len(), 1);
        let part = roundtrip(&build_part(&cat, &[cat[0].item.item_ref()], &meta()).unwrap());
        let names = Names { stamps: vec!["flat".into()], ..Names::default() };
        let plan = plan_import(&part, &[ItemRef::new(Kind::Stamp, "flat")], &target(e.doc(), &[], names));
        assert_eq!(plan.stamps.len(), 1);
        assert_eq!((plan.stamps[0].0.as_str(), &plan.stamps[0].1), ("flat-2", &bytes));
        // a stamp file that is not a stamp is left out
        let mut bad = part.clone();
        bad.files.insert("worldgen/stamps/flat.stamp".into(), b"junk".to_vec());
        let plan = plan_import(&bad, &[ItemRef::new(Kind::Stamp, "flat")], &target(e.doc(), &[], Names::default()));
        assert!(plan.stamps.is_empty() && plan.problems.len() == 1);
    }

    #[test]
    fn a_piece_that_names_a_biome_that_is_not_imported_is_left_out() {
        // a pack with biome 40, a formation that stands in it and a spawn rule for it
        let mut e = editor_with_biomes(1);
        e.set("formations", json!([{"name": "stack1", "kind": "pillar", "filter": {"biomes": [40]}}]), 5.0).unwrap();
        let mut content = BTreeMap::new();
        let rule = SpawnRule { mob: "cave_zombie".into(), biomes: vec![40], ..SpawnRule::default() };
        content.insert("spawns.json".into(), mc_content::entities::SpawnsFile { rules: vec![rule], ..Default::default() }.to_json().into_bytes());
        let vanilla = vanilla_doc();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        // exported WITHOUT the biome (its dependency unticked)
        let only = [ItemRef::new(Kind::Formation, "stack1"), ItemRef::new(Kind::Spawn, "spawn_1")];
        let part = roundtrip(&build_part(&cat, &only, &meta()).unwrap());
        // the target has an unrelated custom biome with the same id 40
        let target_ed = editor_with_biomes(1);
        let plan = plan_import(&part, &only, &target(target_ed.doc(), &[], Names::default()));
        assert!(plan.edits.is_empty(), "the formation must not land in the unrelated biome 40: {:?}", plan.edits);
        assert!(plan.content.spawns.is_empty(), "nor the spawn rule");
        assert_eq!(plan.problems.iter().filter(|p| p.contains("not imported with it")).count(), 2, "{:?}", plan.problems);
        // with the biome ticked the ids follow it
        let all = closure(&cat, &only);
        let full = roundtrip(&build_part(&cat, &all, &meta()).unwrap());
        let plan = plan_import(&full, &only, &target(target_ed.doc(), &[], Names::default()));
        assert!(plan.problems.is_empty(), "{:?}", plan.problems);
        assert_eq!(plan.content.spawns[0].biomes, vec![41]);
    }

    #[test]
    fn a_biome_left_out_as_dangling_takes_the_pieces_that_name_it_with_it() {
        let mut e = editor_with_biomes(1);
        e.set("formations", json!([{"name": "stack1", "kind": "pillar", "filter": {"biomes": [40]}}]), 5.0).unwrap();
        let vanilla = vanilla_doc();
        let content = empty_content();
        let mut cat = catalogue(&source(&e, &vanilla, &content, &[]));
        // the biome names another custom biome (id 77) that the file does not hold
        for x in &mut cat {
            x.item.needs.clear();
            if x.item.kind == Kind::Biome {
                x.item.data["shore"] = json!(77);
            }
        }
        let picked = [ItemRef::new(Kind::Biome, "surface_biome"), ItemRef::new(Kind::Formation, "stack1")];
        let part = roundtrip(&build_part(&cat, &picked, &meta()).unwrap());
        let target_ed = Editor::new(WorldgenConfig::vanilla());
        let plan = plan_import(&part, &picked, &target(target_ed.doc(), &[], Names::default()));
        assert!(plan.biomes.is_empty(), "{:?}", plan.biomes);
        assert!(plan.problems.iter().any(|p| p.contains("the biome")), "{:?}", plan.problems);
        assert!(plan.problems.iter().any(|p| p.contains("the formation")), "the formation must not name an id no biome has: {:?}", plan.problems);
        assert_eq!(plan.added, 0);
    }

    #[test]
    fn an_imported_feature_name_stays_within_the_name_limit() {
        let mut e = editor_with_biomes(0);
        let op = crate::features_ui::add_feature_op(e.doc());
        let crate::ui_pages::Op::Set(p, v) = op else { panic!("a Set") };
        e.set(&p, v, 1.0).unwrap();
        let long = "n".repeat(40);
        e.set("custom_features[0].name", json!(long), 2.0).unwrap();
        let vanilla = vanilla_doc();
        let content = empty_content();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        let r = [ItemRef::new(Kind::Feature, long.as_str())];
        let part = roundtrip(&build_part(&cat, &r, &meta()).unwrap());
        // into the same pack: the name is taken, so it gets a suffix and stays valid; the salt is a free one
        let plan = plan_import(&part, &r, &target(e.doc(), &[], Names::default()));
        assert!(plan.problems.is_empty(), "{:?}", plan.problems);
        let mut e2 = e;
        apply_plan(&mut e2, &plan, 3.0);
        assert!(e2.issues().is_empty(), "{:?}", e2.issues());
        let f = &e2.cfg().gen.custom_features;
        assert_eq!(f.len(), 2);
        assert!(f[1].name.chars().count() <= 40 && f[1].name != f[0].name, "{}", f[1].name);
        assert_ne!(f[1].salt, f[0].salt);
        assert!(f[1].salt.is_some());
    }

    #[test]
    fn an_import_never_leaves_the_pack_invalid() {
        let e = editor_with_biomes(1);
        let vanilla = vanilla_doc();
        let content = empty_content();
        let cat = catalogue(&source(&e, &vanilla, &content, &[]));
        let r = ItemRef::new(Kind::Biome, "surface_biome");
        let mut part = roundtrip(&build_part(&cat, std::slice::from_ref(&r), &meta()).unwrap());
        // a biome the validator refuses (a registry name has no spaces)
        part.items[0].data["name"] = json!("Bad Name");
        let mut t = Editor::new(WorldgenConfig::vanilla());
        let plan = plan_import(&part, &[part.items[0].item_ref()], &target(t.doc(), &[], Names::default()));
        assert!(plan.edits.is_empty(), "{:?}", plan.edits);
        assert_eq!(plan.problems.len(), 1, "{:?}", plan.problems);
        assert!(plan.problems[0].contains("invalid"), "{}", plan.problems[0]);
        // its good twin comes in and the document still validates (Fly / Apply stay on)
        let good = roundtrip(&build_part(&cat, std::slice::from_ref(&r), &meta()).unwrap());
        let plan = plan_import(&good, &[r], &target(t.doc(), &[], Names::default()));
        apply_plan(&mut t, &plan, 1.0);
        assert!(t.issues().is_empty(), "{:?}", t.issues());
        // a pack that was already invalid before is not made worse, and not blamed for what it had
        let mut broken = Editor::new(WorldgenConfig::vanilla());
        broken.set("terrain.sea_level", json!(100_000), 0.0).ok();
        if !broken.issues().is_empty() {
            let before = broken.issues().len();
            let plan = plan_import(&good, &[ItemRef::new(Kind::Biome, "surface_biome")], &target(broken.doc(), &[], Names::default()));
            apply_plan(&mut broken, &plan, 1.0);
            assert_eq!(broken.issues().len(), before, "{:?}", broken.issues());
        }
    }

    #[test]
    fn the_ids_of_a_swap_are_rewritten_all_at_once() {
        let mut v = json!({"biome": 40, "parents": [41, 3], "x": [{"biome": 41, "shore": 40}], "filter": {"distance": [{"to": {"ids": [40, 41]}}]}});
        let map: BTreeMap<i64, i64> = [(40, 41), (41, 40)].into();
        remap_ids(&mut v, &map);
        assert_eq!(v, json!({"biome": 41, "parents": [40, 3], "x": [{"biome": 40, "shore": 41}], "filter": {"distance": [{"to": {"ids": [41, 40]}}]}}));
        let mut ids = BTreeSet::new();
        collect_ids(&v, &mut ids);
        assert_eq!(ids.into_iter().collect::<Vec<_>>(), vec![40, 41], "vanilla ids are not dependencies");
    }
}
