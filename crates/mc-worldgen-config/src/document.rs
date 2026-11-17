//! The config document: `{format, name, base, <GenConfig keys>}`. Loading migrates old formats, completes missing keys
//! from the base preset and refuses unknown ones; saving writes the full expanded document in canonical key order.

use std::fmt;

use serde_json::{Map, Value};

use crate::canonical;
use crate::types::{BaseKind, GenConfig};
use crate::validate::{self, Context, Issue};

/// The newest format version this code reads. A config is written in the OLDEST format that holds it ([`WorldgenConfig::format`]):
/// 1 for everything older builds understand, 2 once it uses the lake switches (a chance of 0, a per-biome lake chance), which an
/// older build would misread (0 as "1 in 0": a lake in every chunk), so it refuses the file as newer instead; 3 once it uses the
/// per-biome cave / ravine amounts or the per-biome surface ruins switch (Studio audit C), so a format-2 build says "made by a newer
/// version" instead of "unknown key".
pub const FORMAT_VERSION: u32 = 3;

/// The format of a config that uses nothing newer.
pub const BASE_FORMAT: u32 = 1;

/// The oldest format `MIGRATIONS` can upgrade from.
pub const FIRST_FORMAT: u32 = 1;

/// One migration step: rewrites the raw JSON object of format `n` into format `n + 1` (the loader sets `format`).
pub type MigrationStep = fn(&mut Map<String, Value>) -> Result<(), String>;

/// `MIGRATIONS[i]` upgrades format `FIRST_FORMAT + i` to the next one; `FIRST_FORMAT + MIGRATIONS.len() == FORMAT_VERSION`.
pub const MIGRATIONS: &[MigrationStep] = &[v1_to_v2, v2_to_v3];

/// Format 2 only adds the lake switches (keys that are absent in a v1 file): nothing to rewrite.
fn v1_to_v2(_: &mut Map<String, Value>) -> Result<(), String> {
    Ok(())
}

/// Format 3 only adds the per-biome cave / ravine amounts and surface ruins switch (keys that are absent in a v2 file): nothing to rewrite.
fn v2_to_v3(_: &mut Map<String, Value>) -> Result<(), String> {
    Ok(())
}

/// Why a config could not be loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// Not JSON.
    Json(String),
    /// JSON of the wrong shape: not an object, a wrong type, an unknown key, an unknown `base`...
    Structure(String),
    /// `format` is newer than this engine, or too old to migrate.
    Format(String),
    /// A migration step failed.
    Migration(String),
    /// Loaded, but outside the allowed ranges.
    Invalid(Vec<Issue>),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Json(m) => write!(f, "not valid JSON: {m}"),
            ConfigError::Structure(m) => write!(f, "{m}"),
            ConfigError::Format(m) => write!(f, "{m}"),
            ConfigError::Migration(m) => write!(f, "could not upgrade the config: {m}"),
            ConfigError::Invalid(issues) => {
                write!(f, "the config has {} problem{}:", issues.len(), if issues.len() == 1 { "" } else { "s" })?;
                for i in issues {
                    write!(f, "\n  {i}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// A named world generation config: the numbers plus the vanilla base it was derived from.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldgenConfig {
    pub name: String,
    pub base: BaseKind,
    pub gen: GenConfig,
}

impl WorldgenConfig {
    pub fn new(name: impl Into<String>, base: BaseKind, gen: GenConfig) -> Self {
        Self { name: name.into(), base, gen }
    }

    /// The vanilla preset: `GenConfig::default()`.
    pub fn vanilla() -> Self {
        Self::new("vanilla", BaseKind::VanillaDefault, GenConfig::default())
    }

    /// The format this config is written in: [`BASE_FORMAT`], or 2 when it switches lakes off (a world-wide chance of 0) or sets a
    /// per-biome lake chance, so that an older build refuses the file instead of reading 0 as "always"; 3 when a biome sets a cave or
    /// ravine amount or the surface ruins switch (Studio audit C). The hash covers it.
    pub fn format(&self) -> u32 {
        let g = &self.gen;
        let rows = || g.decorators.iter().chain(g.band_biomes.iter().map(|b| &b.decorator));
        if rows().any(|d| d.uses_format_3()) {
            return 3;
        }
        let uses = g.features.water_lake_chance == 0.0
            || g.features.lava_lake_chance == 0.0
            || rows().any(|d| d.water_lake_chance.is_some() || d.lava_lake_chance.is_some());
        if uses {
            2
        } else {
            BASE_FORMAT
        }
    }

    /// The generation keys as a JSON value (no `format` / `name` / `base`). Float fields go through their own
    /// shortest text so an `f32` prints as `0.2`, not `0.20000000298023224`.
    fn gen_value(&self) -> Value {
        let text = serde_json::to_string(&self.gen).expect("a GenConfig serialises");
        serde_json::from_str(&text).expect("serde_json output parses")
    }

    /// The whole document as JSON: `format`, `name`, `base` and every generation key.
    pub fn to_value(&self) -> Value {
        let Value::Object(mut map) = self.gen_value() else { unreachable!("GenConfig is a struct") };
        map.insert("format".into(), Value::from(self.format()));
        map.insert("name".into(), Value::from(self.name.clone()));
        map.insert("base".into(), Value::from(self.base.name()));
        Value::Object(map)
    }

    /// Canonical compact JSON of the whole document (sorted keys, stable floats). A NaN / infinite float is written
    /// as `null`; [`validate`](Self::validate) refuses such a config, so validate before saving.
    pub fn canonical_json(&self) -> String {
        canonical::canonical(&self.to_value())
    }

    /// The same, indented: what the `versions/*.json` files hold.
    pub fn pretty_json(&self) -> String {
        canonical::pretty(&self.to_value())
    }

    /// SAVE-AUDIT 1115 (4): the text a world's `versions/*.json` file holds: [`pretty_json`](Self::pretty_json) with the keys that hold the
    /// value an older file implies left out (the strips the hash uses, the graph editor positions kept). A build that adds a key therefore
    /// writes it into a version only when the config really sets it, and an older build still opens every world that does not use the key
    /// (the types refuse unknown keys). The strip is kept only when the text reads back as this very config (a base preset whose value
    /// differs from the default would not); otherwise the whole document is written.
    pub fn version_file_json(&self) -> String {
        let Value::Object(mut map) = self.gen_value() else { unreachable!("GenConfig is a struct") };
        strip_defaults(&mut map, true);
        map.insert("format".into(), Value::from(self.format()));
        map.insert("name".into(), Value::from(self.name.clone()));
        map.insert("base".into(), Value::from(self.base.name()));
        if Self::from_value(Value::Object(map.clone())).is_ok_and(|back| back == *self) {
            canonical::pretty(&Value::Object(map))
        } else {
            self.pretty_json()
        }
    }

    /// What the content hash covers: the format and the generation keys. The `name` and the `base` do not change a
    /// single generated block (the document is fully expanded), so renaming a config keeps its hash.
    pub fn hash_input(&self) -> String {
        self.hash_input_with(true)
    }

    /// [`hash_input`](Self::hash_input); `strip_ruins` = false is the form builds wrote between the `deep.ruins` key's arrival and its strip
    /// (`deep.ruins: false` inside a non-default `deep` section was part of the hash then).
    fn hash_input_with(&self, strip_ruins: bool) -> String {
        let Value::Object(mut map) = self.gen_value() else { unreachable!("GenConfig is a struct") };
        strip_defaults(&mut map, strip_ruins);
        strip_graph_ui(&mut map);
        map.insert("format".into(), Value::from(self.format()));
        canonical::canonical(&Value::Object(map))
    }

    /// Does `name_hash` (16 hex digits, the one in a version file's name) identify this config: today's content hash, or the one of the
    /// short-lived form that kept `deep.ruins: false` in the hash input?
    pub fn matches_stored_hash(&self, name_hash: &str) -> bool {
        let sha = |strip| canonical::sha256_hex(self.hash_input_with(strip).as_bytes());
        sha(true)[..16] == *name_hash || sha(false)[..16] == *name_hash
    }

    /// SHA-256 of [`hash_input`](Self::hash_input), 64 hex digits.
    pub fn content_hash_full(&self) -> String {
        canonical::sha256_hex(self.hash_input().as_bytes())
    }

    /// The first 16 hex digits of the content hash: the version stamp (`versions/0001-<hash>.json`).
    pub fn content_hash(&self) -> String {
        self.content_hash_full()[..16].to_string()
    }

    /// `0003-1a2b3c4d5e6f7a8b.json` for version number 3.
    pub fn version_file_name(&self, number: u32) -> String {
        format!("{number:04}-{}.json", self.content_hash())
    }

    pub fn validate(&self) -> Vec<Issue> {
        self.validate_with(&Context::default())
    }

    pub fn validate_with(&self, ctx: &Context) -> Vec<Issue> {
        let mut issues = validate::validate_with(&self.gen, ctx);
        if self.name.trim().is_empty() {
            issues.insert(0, Issue { path: "name".into(), message: "must not be empty".into() });
        }
        issues
    }

    /// Parse, migrate, complete from the base and validate (vanilla biomes only).
    pub fn load(text: &str) -> Result<Self, ConfigError> {
        Self::load_with(text, &Context::default())
    }

    pub fn load_with(text: &str, ctx: &Context) -> Result<Self, ConfigError> {
        let cfg = Self::from_json_str(text)?;
        let issues = cfg.validate_with(ctx);
        if issues.is_empty() {
            Ok(cfg)
        } else {
            Err(ConfigError::Invalid(issues))
        }
    }

    /// A version a world stored earlier: parse and migrate, and hand back what today's validator says as warnings instead of refusing. A newer
    /// build can narrow a limit; the world's own versions are immutable and the world must still open (what a newer build refuses outright is a
    /// newer `format`, which `migrate` names).
    pub fn load_stored(text: &str, ctx: &Context) -> Result<(Self, Vec<Issue>), ConfigError> {
        let cfg = Self::from_json_str(text)?;
        let issues = cfg.validate_with(ctx);
        Ok((cfg, issues))
    }

    /// Parse, migrate and complete, without range validation.
    pub fn from_json_str(text: &str) -> Result<Self, ConfigError> {
        let value: Value = serde_json::from_str(text).map_err(|e| ConfigError::Json(e.to_string()))?;
        Self::from_value(value)
    }

    pub fn from_value(value: Value) -> Result<Self, ConfigError> {
        Self::from_value_with_migrations(value, FIRST_FORMAT, MIGRATIONS)
    }

    /// [`from_value`](Self::from_value) with an explicit migration table (`steps[i]` upgrades `first + i`); the table
    /// must end at [`FORMAT_VERSION`]. The mechanism is tested with a fake v0.
    pub fn from_value_with_migrations(mut value: Value, first: u32, steps: &[MigrationStep]) -> Result<Self, ConfigError> {
        debug_assert!(first as usize + steps.len() <= FORMAT_VERSION as usize, "the migration table must not end past FORMAT_VERSION");
        let Value::Object(map) = &mut value else {
            return Err(ConfigError::Structure("the config must be a JSON object".into()));
        };
        migrate(map, first, steps)?;
        map.remove("format");

        let name = match map.remove("name") {
            None => "custom".to_string(),
            Some(Value::String(s)) => s,
            Some(_) => return Err(ConfigError::Structure("name: must be a string".into())),
        };
        let base = match map.remove("base") {
            None => BaseKind::VanillaDefault,
            Some(Value::String(s)) => BaseKind::from_name(&s).ok_or_else(|| {
                let all: Vec<_> = BaseKind::ALL.iter().map(|b| b.name()).collect();
                ConfigError::Structure(format!("base: unknown base \"{s}\" (use one of {})", all.join(", ")))
            })?,
            Some(_) => return Err(ConfigError::Structure("base: must be a string".into())),
        };

        // The base preset as JSON, the file's keys laid over it.
        let mut merged = Self::new("", base, GenConfig::vanilla(base)).gen_value();
        merge_object(&mut merged, std::mem::take(map), "")?;
        let gen: GenConfig = serde_json::from_value(merged).map_err(|e| ConfigError::Structure(e.to_string()))?;
        Ok(Self { name, base, gen })
    }
}

/// The keys that hold what an older file implies are removed (all the strips of the hash but the graph editor positions).
fn strip_defaults(map: &mut Map<String, Value>, strip_ruins: bool) {
    if strip_ruins {
        strip_default_ruins(map);
    }
    strip_default_surface_ruins(map);
    strip_default_additions(map);
    strip_default_cave_builder(map);
    strip_default_deep(map, strip_ruins);
    strip_empty_bands(map);
}

/// Keys added after the first released config format (the tall-terrain numbers of WG-D7). A document that holds their default
/// (= the value an older file implies) hashes exactly as before the key existed, so the version files and chunk stamps of existing
/// worlds keep their names.
const ADDED_KEYS: &[(&str, &str, f64)] = &[("terrain", "max_height", 128.0), ("terrain", "height_scale", 1.0), ("surface", "snow_line", 0.0)];

fn strip_default_additions(map: &mut Map<String, Value>) {
    for (section, key, default) in ADDED_KEYS {
        if let Some(Value::Object(o)) = map.get_mut(*section) {
            if o.get(*key).and_then(Value::as_f64) == Some(*default) {
                o.remove(*key);
            }
        }
    }
}

/// `deep.ruins` (STRUCTURES-1) is left out of the hash while it is false (what every older file implies): a config written before the key existed
/// keeps its hash, so its version file and its chunk stamps keep their names. (Builds that forgot this strip made every world with a changed `deep`
/// section refuse to open: "the file's content hashes to ... not the ... in its name".)
fn strip_default_ruins(map: &mut Map<String, Value>) {
    if let Some(Value::Object(d)) = map.get_mut("deep") {
        if d.get("ruins") == Some(&Value::Bool(false)) {
            d.remove("ruins");
        }
    }
}

/// `structures.surface_ruins` (STRUCTURES-1) is left out of the hash and of the version files while it is false (what every older file implies).
fn strip_default_surface_ruins(map: &mut Map<String, Value>) {
    if let Some(Value::Object(s)) = map.get_mut("structures") {
        if s.get("surface_ruins") == Some(&Value::Bool(false)) {
            s.remove("surface_ruins");
        }
    }
}

/// The deep section (WG-D8) is left out of the hash while it is the default one: the version files and chunk stamps of configs made before it
/// existed keep their names. A config that changes any deep number hashes apart.
fn strip_default_deep(map: &mut Map<String, Value>, strip_ruins: bool) {
    // (the default, seen through the same strips as the document)
    let mut default = Map::new();
    default.insert("deep".into(), serde_json::to_value(crate::types::DeepConfig::default()).expect("DeepConfig serialises"));
    if strip_ruins {
        strip_default_ruins(&mut default);
    }
    strip_default_cave_builder(&mut default);
    if map.get("deep") == default.get("deep") {
        map.remove("deep");
    }
}

/// The cave builder's keys (WG-F6) are left out of the hash while they hold what an older file implies (lava, no extra carvers, size 1, no stone mix):
/// every config made before them keeps its hash, and so do its version files and chunk stamps.
fn strip_default_cave_builder(map: &mut Map<String, Value>) {
    fn carvers(v: Option<&mut Value>) {
        let Some(Value::Object(k)) = v else { return };
        if k.get("liquid").and_then(Value::as_str) == Some("lava") {
            k.remove("liquid");
        }
        if k.get("extra").and_then(Value::as_array).is_some_and(Vec::is_empty) {
            k.remove("extra");
        }
        // (WG-CAVES2: the keys of the new kinds and options, at their defaults, are left out of every extra carver: an older file's carvers hash as before)
        if let Some(Value::Array(list)) = k.get_mut("extra") {
            for e in list.iter_mut().filter_map(Value::as_object_mut) {
                strip_default_cave_kinds(e);
            }
        }
        for key in ["caves", "ravines"] {
            if let Some(Value::Object(o)) = k.get_mut(key) {
                if o.get("size").and_then(Value::as_f64) == Some(1.0) {
                    o.remove("size");
                }
            }
        }
    }
    carvers(map.get_mut("carvers"));
    if let Some(Value::Object(d)) = map.get_mut("deep") {
        carvers(d.get_mut("carvers"));
        if d.get("stone_mix").and_then(Value::as_array).is_some_and(Vec::is_empty) {
            d.remove("stone_mix");
        }
    }
}

/// The WG-CAVES2 keys of one extra carver that hold their default (0, no list, no band biome, the narrow rift) are removed.
fn strip_default_cave_kinds(e: &mut Map<String, Value>) {
    for key in ["pillars", "scale", "spacing", "shell_block", "shell_thickness", "crystal_block", "crystal_chance"] {
        if e.get(key).and_then(Value::as_f64) == Some(0.0) {
            e.remove(key);
        }
    }
    for key in ["recipe", "rules"] {
        if e.get(key).and_then(Value::as_array).is_some_and(Vec::is_empty) {
            e.remove(key);
        }
    }
    if e.get("band_biome").is_some_and(Value::is_null) {
        e.remove("band_biome");
    }
    if e.get("variant").and_then(Value::as_str) == Some("narrow") {
        e.remove("variant");
    }
}

/// The node positions of the graphs (WG-T2, `graph.ui`) are editor-only: they leave the hash, so moving a node never makes a new version.
fn strip_graph_ui(map: &mut Map<String, Value>) {
    fn graph(g: Option<&mut Value>) {
        if let Some(Value::Object(g)) = g {
            g.remove("ui");
        }
    }
    fn carvers(v: Option<&mut Value>) {
        let Some(Value::Object(k)) = v else { return };
        if let Some(Value::Array(list)) = k.get_mut("extra") {
            for e in list.iter_mut().filter_map(Value::as_object_mut) {
                graph(e.get_mut("graph"));
            }
        }
    }
    if let Some(Value::Array(list)) = map.get_mut("band_biomes") {
        for b in list.iter_mut().filter_map(Value::as_object_mut) {
            graph(b.get_mut("graph"));
            // (WG-LAYERS) the graph of a legacy_graph layer
            if let Some(Value::Array(layers)) = b.get_mut("layers") {
                for l in layers.iter_mut().filter_map(Value::as_object_mut) {
                    if let Some(Value::Object(k)) = l.get_mut("kind") {
                        graph(k.get_mut("graph"));
                    }
                }
            }
        }
    }
    carvers(map.get_mut("carvers"));
    if let Some(Value::Object(d)) = map.get_mut("deep") {
        carvers(d.get_mut("carvers"));
    }
}

/// The vertical biomes (WG-E1) are left out of the hash while there are none: every config made before them keeps its hash.
fn strip_empty_bands(map: &mut Map<String, Value>) {
    for key in ["bands", "band_biomes"] {
        if map.get(key).and_then(Value::as_array).is_some_and(Vec::is_empty) {
            map.remove(key);
        }
    }
    // the placement lists of the layer stack (WG-F1) the same way
    if let Some(Value::Object(layers)) = map.get_mut("layers") {
        for key in ["placements", "rare_variants", "sub_biomes", "biome_sizes"] {
            if layers.get(key).and_then(Value::as_array).is_some_and(Vec::is_empty) {
                layers.remove(key);
            }
        }
    }
}

/// Upgrade the object to [`FORMAT_VERSION`]; `format` is required.
fn migrate(map: &mut Map<String, Value>, first: u32, steps: &[MigrationStep]) -> Result<(), ConfigError> {
    let target = first + steps.len() as u32;
    let found = match map.get("format") {
        None => return Err(ConfigError::Format("format: missing (this file needs \"format\": 1 or newer)".into())),
        Some(v) => v.as_u64().ok_or_else(|| ConfigError::Format("format: must be a whole number".into()))?,
    };
    if found > target as u64 {
        return Err(ConfigError::Format(format!(
            "format {found} was written by a newer version of the game (this one reads up to format {target})"
        )));
    }
    if found < first as u64 {
        return Err(ConfigError::Format(format!("format {found} is too old to upgrade (the oldest supported is {first})")));
    }
    for v in found as u32..target {
        steps[(v - first) as usize](map).map_err(|e| ConfigError::Migration(format!("format {v} -> {}: {e}", v + 1)))?;
        map.insert("format".into(), Value::from(v + 1));
    }
    Ok(())
}

/// Lay `over` on `base`: objects merge key by key (recursively), every other value replaces. The `decorators` list
/// merges by its `biome` key, so a file can change one biome's counts without repeating the other 22.
fn merge_object(base: &mut Value, over: Map<String, Value>, path: &str) -> Result<(), ConfigError> {
    let Value::Object(b) = base else {
        return Err(ConfigError::Structure(format!("{}: must not be an object", path_or_root(path))));
    };
    for (k, v) in over {
        let child_path = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
        match b.get_mut(&k) {
            // An unknown key is kept so the typed parse names it ("unknown field `terain`, expected one of ...").
            None => {
                b.insert(k, v);
            }
            Some(slot) => match (slot.is_object(), v) {
                (true, Value::Object(o)) => merge_object(slot, o, &child_path)?,
                (true, _) => return Err(ConfigError::Structure(format!("{child_path}: must be an object"))),
                (false, Value::Array(items)) if child_path == "decorators" && slot.is_array() => merge_decorators(slot, items)?,
                (false, v) => *slot = v,
            },
        }
    }
    Ok(())
}

fn path_or_root(path: &str) -> &str {
    if path.is_empty() {
        "the config"
    } else {
        path
    }
}

fn merge_decorators(base: &mut Value, items: Vec<Value>) -> Result<(), ConfigError> {
    let Value::Array(list) = base else { unreachable!("checked by the caller") };
    for (i, item) in items.into_iter().enumerate() {
        let Value::Object(o) = item else {
            return Err(ConfigError::Structure(format!("decorators[{i}]: must be an object")));
        };
        let id = o
            .get("biome")
            .and_then(Value::as_i64)
            .ok_or_else(|| ConfigError::Structure(format!("decorators[{i}]: needs a whole-number \"biome\" id")))?;
        let existing = list.iter_mut().find(|e| e.get("biome").and_then(Value::as_i64) == Some(id));
        match existing {
            Some(e) => merge_object(e, o, &format!("decorators[{i}]"))?,
            None => list.push(Value::Object(o)),
        }
    }
    Ok(())
}
