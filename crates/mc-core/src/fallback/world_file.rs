//! F5: the world file `<world>/mcrs/fallbacks.json`. Every save writes this build's fallback rows (id -> stand-in) with the table version and the build that wrote it; a build that
//! loads the world and lacks some of those ids reads the file and uses its rows for them ([`install`]), merged with its own table (its own rows win for ids it knows). A
//! missing, corrupt or newer-format file means "own table only": reading never fails the world.
//!
//! Format 1: `{"format":1,"compat":32,"build":"0.7.1","blocks":[{"id":240,"key":"sonar","since":31,"to":25,"meta":"zero"}],"items":[{"id":2400,"key":"..","since":30,"to":321,"damage":"zero"}]}`.
//! `meta` / `damage`: `"zero"`, `"keep"` or a table of 16 values (a `Meta::Map` of the writer). `to: -1` on an item: not sent. Rows of ids the writer did not know and the file
//! declared (an older build re-saving the world) are written back, so a rollback and a roll forward lose no declaration.

use super::{BlockFallback, ItemFallback, Meta};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// The format this build writes and reads (a newer file is ignored).
pub const FORMAT: u32 = 1;

/// Where a world's file is.
pub fn path(world: &Path) -> PathBuf {
    world.join("mcrs").join("fallbacks.json")
}

/// What a file declares.
#[derive(Clone, Debug, Default)]
pub struct WorldFile {
    pub compat: u32,
    pub build: String,
    pub blocks: Vec<BlockFallback>,
    pub items: Vec<ItemFallback>,
}

/// The names of the rows read from a file live as long as the process (a handful of strings, interned so a reload does not leak again).
fn intern(s: &str) -> &'static str {
    static POOL: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut pool = POOL.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(k) = pool.get(s) {
        return k;
    }
    let k: &'static str = Box::leak(s.to_string().into_boxed_str());
    pool.insert(s.to_string(), k);
    k
}

fn meta_json(m: Meta) -> Value {
    match m {
        Meta::Zero => json!("zero"),
        Meta::Keep => json!("keep"),
        Meta::Map(_) | Meta::Table(_) => json!((0..16).map(|i| m.apply(i)).collect::<Vec<_>>()),
    }
}

fn meta_from(v: Option<&Value>) -> Option<Meta> {
    match v? {
        Value::String(s) if s == "zero" => Some(Meta::Zero),
        Value::String(s) if s == "keep" => Some(Meta::Keep),
        Value::Array(a) if a.len() == 16 => {
            let mut t = [0i32; 16];
            for (i, x) in a.iter().enumerate() {
                t[i] = i32::try_from(x.as_i64()?).ok()?;
            }
            Some(if t == [0; 16] {
                Meta::Zero
            } else if t.iter().enumerate().all(|(i, v)| *v == i as i32) {
                Meta::Keep
            } else {
                static TABLES: OnceLock<Mutex<BTreeMap<[i32; 16], &'static [i32; 16]>>> = OnceLock::new();
                let mut pool = TABLES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
                let leaked: &'static [i32; 16] = pool.entry(t).or_insert_with(|| Box::leak(Box::new(t)));
                Meta::Table(leaked)
            })
        }
        _ => None,
    }
}

fn int(v: &Value, key: &str) -> Option<i32> {
    i32::try_from(v.get(key)?.as_i64()?).ok()
}

/// The text of the file for these rows (rows sorted by id).
pub fn render(compat: u32, build: &str, blocks: &[BlockFallback], items: &[ItemFallback]) -> String {
    let mut b: Vec<&BlockFallback> = blocks.iter().collect();
    b.sort_by_key(|r| r.id);
    let mut i: Vec<&ItemFallback> = items.iter().collect();
    i.sort_by_key(|r| r.id);
    let v = json!({
        "format": FORMAT,
        "compat": compat,
        "build": build,
        "blocks": b.iter().map(|r| json!({"id": r.id, "key": r.key, "since": r.since, "to": r.to, "meta": meta_json(r.meta)})).collect::<Vec<_>>(),
        "items": i.iter().map(|r| json!({"id": r.id, "key": r.key, "since": r.since, "to": r.to, "damage": meta_json(r.damage)})).collect::<Vec<_>>(),
    });
    let mut text = serde_json::to_string_pretty(&v).expect("plain data");
    text.push('\n');
    text
}

/// Parses a file. `Err`: not JSON, not an object, or a format this build does not read (the caller then uses its own table only). A malformed row is skipped.
pub fn parse(bytes: &[u8]) -> Result<WorldFile, String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("fallbacks.json: {e}"))?;
    let format = v.get("format").and_then(Value::as_u64).ok_or("fallbacks.json: no format")?;
    if format > u64::from(FORMAT) {
        return Err(format!("fallbacks.json has format {format}, this build reads up to {FORMAT}"));
    }
    let mut f = WorldFile {
        compat: v.get("compat").and_then(Value::as_u64).map_or(0, |c| c.min(u64::from(u32::MAX)) as u32),
        build: v.get("build").and_then(Value::as_str).unwrap_or("").to_string(),
        ..WorldFile::default()
    };
    for r in v.get("blocks").and_then(Value::as_array).into_iter().flatten() {
        let (Some(id), Some(since), Some(to), Some(meta), Some(key)) =
            (int(r, "id"), int(r, "since"), int(r, "to"), meta_from(r.get("meta")), r.get("key").and_then(Value::as_str))
        else {
            continue;
        };
        // (a block stand-in is a vanilla block; a row naming anything else would make the client draw a stand-in it cannot know)
        if !(crate::block::MAX_VANILLA_BLOCK_ID + 1..4096).contains(&id) || !(0..=crate::block::MAX_VANILLA_BLOCK_ID).contains(&to) || since < 0 {
            continue;
        }
        f.blocks.push(BlockFallback { id, key: intern(key), since: since as u32, to, meta });
    }
    for r in v.get("items").and_then(Value::as_array).into_iter().flatten() {
        let (Some(id), Some(since), Some(to), Some(damage), Some(key)) =
            (int(r, "id"), int(r, "since"), int(r, "to"), meta_from(r.get("damage")), r.get("key").and_then(Value::as_str))
        else {
            continue;
        };
        if !(0..=32000).contains(&id) || !(-1..=32000).contains(&to) || since < 0 {
            continue;
        }
        f.items.push(ItemFallback { id, key: intern(key), since: since as u32, to, damage, keep_tag: false });
    }
    Ok(f)
}

/// Reads the world's file: `None` when it has none or it cannot be used (the reason goes to stderr for a bad one).
pub fn read(world: &Path) -> Option<WorldFile> {
    let bytes = match std::fs::read(path(world)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            eprintln!("fallbacks.json of the world could not be read ({e}); using the built-in table only");
            return None;
        }
    };
    match parse(&bytes) {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("{e}; using the built-in table only");
            None
        }
    }
}

/// The rows of ids this build lacks (it has no built-in row and registers no such block / item): the only ones that matter, and the only ones kept.
fn foreign(f: WorldFile) -> (Vec<BlockFallback>, Vec<ItemFallback>) {
    // (the simulated older build of the rollback test lacks the ids of its own table: `lacks_*`)
    let blocks = f.blocks.into_iter().filter(|r| (super::block_row(r.id).is_none() || super::lacks_block(r.id)) && crate::block::registered(r.id).is_none()).collect();
    let items = f.items.into_iter().filter(|r| (super::item_row(r.id).is_none() || super::lacks_item(r.id)) && crate::item::registered(r.id).is_none()).collect();
    (blocks, items)
}

/// World open: feeds the lookups with the rows the world's file declares for ids this build lacks (none for no / a bad file: the previous world's rows are cleared).
pub fn install(world: &Path) {
    let (blocks, items) = read(world).map_or_else(Default::default, foreign);
    super::set_world_rows(blocks);
    super::set_world_item_rows(items);
}

/// The text this build writes for a world now: its own table, plus the rows the world declared for ids it lacks (installed by [`install`]).
pub fn current_text(compat: u32, build: &str) -> String {
    let (wb, wi) = super::world_rows_now();
    let mut blocks: Vec<BlockFallback> = super::BLOCKS.iter().filter(|r| !super::lacks_block(r.id)).copied().collect();
    blocks.extend(wb.into_iter().filter(|r| super::block_row(r.id).is_none() || super::lacks_block(r.id)));
    let mut items: Vec<ItemFallback> = super::ITEMS.iter().filter(|r| !super::lacks_item(r.id)).copied().collect();
    items.extend(wi.into_iter().filter(|r| super::item_row(r.id).is_none() || super::lacks_item(r.id)));
    render(compat, build, &blocks, &items)
}

/// World save: writes the file (a temporary file, then a rename) unless it already holds exactly this text. Never panics; an error is returned for the caller to log.
pub fn write(world: &Path, compat: u32, build: &str) -> std::io::Result<bool> {
    let text = current_text(compat, build);
    let p = path(world);
    // SAVE-LOAD-FIX S9: a file that exists but cannot be read, or is of a newer format, is never replaced (the rows it declares would be lost for good: this
    // build only knows its own table); one that does not parse is kept as `fallbacks.json.corrupt` first
    match crate::atomic_io::read_existing(&p) {
        Ok(None) => {}
        Ok(Some(old)) if old == text.as_bytes() => return Ok(false),
        Ok(Some(old)) => {
            if is_newer(&old) {
                return Err(std::io::Error::other(format!("fallbacks.json is of a newer format than this build reads ({FORMAT}); it is left as it is")));
            }
            if parse(&old).is_err() && !old.is_empty() {
                let bad = p.with_extension("json.corrupt");
                if !bad.exists() {
                    match std::fs::write(&bad, &old) {
                        Ok(()) => eprintln!("(the unreadable fallbacks.json is kept as {})", bad.display()),
                        Err(e) => eprintln!("(the unreadable fallbacks.json could not be kept: {e})"),
                    }
                }
            }
        }
        Err(e) => return Err(std::io::Error::new(e.kind(), format!("fallbacks.json exists but cannot be read ({e}); it is left as it is"))),
    }
    std::fs::create_dir_all(p.parent().expect("a file in mcrs"))?;
    // (synced, then renamed: a power cut leaves the old file or the new one whole)
    crate::atomic_io::write_atomic(&p, text.as_bytes())?;
    Ok(true)
}

/// Whether the file parses as JSON and names a format this build does not read.
fn is_newer(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes).ok().and_then(|v| v.get("format").and_then(Value::as_u64)).is_some_and(|f| f > u64::from(FORMAT))
}

#[cfg(test)]
mod tests;
