//! The library (ST-3): `<game dir>/packs/` holds the packs a person made or downloaded; the old `<game dir>/worldgen-packs/` folder of `.mcwg`
//! files is still read (today's packs keep working). Create World, Edit World, the Server Manager and the World Studio pick from here and copy a
//! pack into a world's `content/packs/`.

use std::path::{Path, PathBuf};

use crate::pack::{self, Summary};

/// The library folder.
pub const FOLDER: &str = "packs";
/// The folder of ST-3's predecessor (WG-F5), still listed.
pub const OLD_FOLDER: &str = "worldgen-packs";

pub fn folder(game_dir: &Path) -> PathBuf {
    game_dir.join(FOLDER)
}

/// A pack of the library.
#[derive(Clone, Debug)]
pub struct LibraryEntry {
    pub path: PathBuf,
    pub file_name: String,
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub version: String,
    pub summary: Summary,
    /// 1: a `.mcwg`; 2: an `.mcsp`.
    pub format: u32,
    pub size: u64,
    pub warnings: Vec<String>,
}

/// What a listing found.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub entries: Vec<LibraryEntry>,
    /// Files that are not usable packs: (file name, why).
    pub refused: Vec<(String, String)>,
}

/// The packs of a folder (`*.mcsp`, `*.mcwg`), by file name.
pub fn list_folder(dir: &Path, limit: usize) -> Listing {
    let mut out = Listing::default();
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    let mut files: Vec<PathBuf> = rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case(pack::EXTENSION) || x.eq_ignore_ascii_case(mc_worldgen_config::pack::EXTENSION)))
        .collect();
    files.sort();
    for path in files {
        if out.entries.len() >= limit {
            break;
        }
        let file_name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        match pack::read_file(&path) {
            Ok(p) => out.entries.push(LibraryEntry {
                file_name,
                id: p.manifest.id.clone(),
                name: p.manifest.name.clone(),
                author: p.manifest.author.clone(),
                description: p.manifest.description.clone(),
                version: p.manifest.version.clone(),
                summary: p.summary(),
                format: p.source_format,
                size: std::fs::metadata(&path).map_or(0, |m| m.len()),
                warnings: p.warnings.clone(),
                path,
            }),
            Err(e) => out.refused.push((file_name, e.to_string())),
        }
    }
    out
}

/// The library of a game directory: `packs/` first, then the old `worldgen-packs/`.
pub fn list(game_dir: &Path, limit: usize) -> Listing {
    let mut l = list_folder(&folder(game_dir), limit);
    let old = list_folder(&game_dir.join(OLD_FOLDER), limit.saturating_sub(l.entries.len()));
    l.entries.extend(old.entries);
    l.refused.extend(old.refused);
    l
}

/// Copy a pack file into the library (`packs/`, made when needed) under a free name; returns the new path.
pub fn install(game_dir: &Path, src: &Path) -> Result<PathBuf, String> {
    let p = pack::read_file(src).map_err(|e| e.to_string())?;
    let dir = folder(game_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let base = p.manifest.id.clone();
    let mut path = dir.join(format!("{base}.{}", pack::EXTENSION));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}-{n}.{}", pack::EXTENSION));
        n += 1;
    }
    pack::write_file(&path, &p).map_err(|e| e.to_string())?;
    Ok(path)
}
