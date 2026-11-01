//! Read-only access to the chunks a save holds, for the server's far ring (SRV-RD): a reader thread asks for a chunk by position and gets the
//! chunk as the region file on disk stores it (entities and block entities left out), or "absent". Nothing is written, nothing is generated and
//! the chunk never enters a [`crate::world::World`]; it is a viewer's copy to encode and send.
//!
//! The region files on disk lag the running server (they are written when it saves), so a chunk read here can be older than the one in memory.
//! A region file is held open for [`KEEP`] and then opened again, so a later save is seen and a file the server replaces is not held.

use crate::blend::DiskFile;
use crate::chunk::Chunk;
use crate::region::RegionFile;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long a region file stays open before it is opened again (a save replaces the file; the header is read again with it).
pub const KEEP: Duration = Duration::from_secs(3);
/// Region files held open at once.
const MAX_OPEN: usize = 6;

/// What a read found.
pub enum FarRead {
    /// The save has no such chunk (no region file, or no entry in it), or it cannot be read.
    Absent,
    /// The chunk and the time (seconds) its region file says it was saved.
    Chunk { chunk: Box<Chunk>, saved: i32 },
}

struct Open {
    at: Instant,
    /// `None`: no file, or one that cannot be read as a region file.
    region: Option<RegionFile<DiskFile>>,
}

/// The region files of one dimension, opened for reading.
pub struct FarReader {
    dir: PathBuf,
    open: HashMap<(i32, i32), Open>,
}

impl FarReader {
    /// `region_dir` is the folder holding `r.X.Z.mca` (`<world>/region`).
    pub fn new(region_dir: PathBuf) -> Self {
        Self { dir: region_dir, open: HashMap::new() }
    }

    fn region(&mut self, cx: i32, cz: i32) -> Option<&mut RegionFile<DiskFile>> {
        let key = (cx >> 5, cz >> 5);
        let fresh = self.open.get(&key).is_some_and(|o| o.at.elapsed() < KEEP);
        if !fresh {
            if self.open.len() >= MAX_OPEN {
                self.open.retain(|_, o| o.at.elapsed() < KEEP);
                if self.open.len() >= MAX_OPEN {
                    self.open.clear();
                }
            }
            let region = std::fs::File::open(self.dir.join(format!("r.{}.{}.mca", key.0, key.1)))
                .ok()
                .and_then(|file| {
                    let len = file.metadata().ok()?.len();
                    // (a file under its two header sectors is not a region: `RegionFile::open` would try to write one)
                    if len < 8192 {
                        return None;
                    }
                    RegionFile::open(DiskFile { file, len, pos: 0 }, Box::new(|| 0)).ok()
                });
            self.open.insert(key, Open { at: Instant::now(), region });
        }
        self.open.get_mut(&key)?.region.as_mut()
    }

    /// The time the file says chunk (cx, cz) was saved, if it has the chunk (a cheap look at the header).
    pub fn saved(&mut self, cx: i32, cz: i32) -> Option<i32> {
        let r = self.region(cx, cz)?;
        if r.location(cx & 31, cz & 31)? == 0 {
            return None;
        }
        r.save_time(cx & 31, cz & 31)
    }

    /// The chunk (cx, cz) as the save holds it; `has_sky` as the dimension has sky light.
    pub fn read(&mut self, cx: i32, cz: i32, has_sky: bool) -> FarRead {
        let Some(saved) = self.saved(cx, cz) else { return FarRead::Absent };
        let Some(r) = self.region(cx, cz) else { return FarRead::Absent };
        let Some(stream) = r.chunk_stream(cx & 31, cz & 31) else { return FarRead::Absent };
        let Some(root) = stream.read_nbt().ok().map(|n| n.compound) else { return FarRead::Absent };
        match Chunk::load_nbt_view_only(&root, cx, cz, has_sky) {
            Ok(Some(chunk)) => FarRead::Chunk { chunk: Box::new(chunk), saved },
            _ => FarRead::Absent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_or_file_is_absent_not_an_error() {
        let mut r = FarReader::new(PathBuf::from("this/folder/does/not/exist"));
        assert!(r.saved(0, 0).is_none());
        assert!(matches!(r.read(3, -7, true), FarRead::Absent));
        assert!(matches!(r.read(-1000, 1000, false), FarRead::Absent));
    }
}
