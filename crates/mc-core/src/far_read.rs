//! Read-only access to the chunks a save holds, for the server's far ring (SRV-RD): a reader thread asks for a chunk by position and gets the
//! chunk as the region file on disk stores it (entities and block entities left out), or "absent". Nothing is written, nothing is generated and
//! the chunk never enters a [`crate::world::World`]; it is a viewer's copy to encode and send.
//!
//! The region files on disk lag the running server (they are written when it saves), so a chunk read here can be older than the one in memory.
//! A region file is opened for each call and closed again, so a later save is seen and a file the server replaces is never held.

use crate::blend::DiskFile;
use crate::chunk::Chunk;
use crate::region::RegionFile;
use std::path::PathBuf;

/// What a read found.
pub enum FarRead {
    /// The save has no such chunk (no region file, or no entry in it), it cannot be read, or the entry holds a chunk of another position.
    Absent,
    /// The chunk and the time (seconds) its region file says it was saved.
    Chunk { chunk: Box<Chunk>, saved: i32 },
}

/// The region files of one dimension, opened for reading. Nothing is kept open between calls: a handle held on a region file could stop the
/// server's own save, which replaces the file, from finishing (Windows), and a file open is a few hundred microseconds next to the work after it.
pub struct FarReader {
    dir: PathBuf,
}

impl FarReader {
    /// `region_dir` is the folder holding `r.X.Z.mca` (`<world>/region`).
    pub fn new(region_dir: PathBuf) -> Self {
        Self { dir: region_dir }
    }

    fn open(&self, cx: i32, cz: i32) -> Option<RegionFile<DiskFile>> {
        let file = std::fs::File::open(self.dir.join(format!("r.{}.{}.mca", cx >> 5, cz >> 5))).ok()?;
        let len = file.metadata().ok()?.len();
        // (a file under its two header sectors is not a region: `RegionFile::open` would try to write one)
        if len < 8192 {
            return None;
        }
        RegionFile::open(DiskFile::new(file, len), Box::new(|| 0)).ok()
    }

    /// The time the file says chunk (cx, cz) was saved, if it has the chunk (a cheap look at the header).
    pub fn saved(&mut self, cx: i32, cz: i32) -> Option<i32> {
        let r = self.open(cx, cz)?;
        if r.location(cx & 31, cz & 31)? == 0 {
            return None;
        }
        r.save_time(cx & 31, cz & 31)
    }

    /// `(cx, cz, save time)` of every chunk region (rx, rz) holds, from one look at its header (empty when there is no such file).
    pub fn saved_in_region(&mut self, rx: i32, rz: i32) -> Vec<(i32, i32, i32)> {
        let Some(r) = self.open(rx * 32, rz * 32) else { return Vec::new() };
        let mut v = Vec::new();
        for lz in 0..32 {
            for lx in 0..32 {
                if r.location(lx, lz).is_some_and(|l| l != 0) {
                    if let Some(t) = r.save_time(lx, lz) {
                        v.push((rx * 32 + lx, rz * 32 + lz, t));
                    }
                }
            }
        }
        v
    }

    /// The chunk (cx, cz) as the save holds it; `has_sky` as the dimension has sky light.
    pub fn read(&mut self, cx: i32, cz: i32, has_sky: bool) -> FarRead {
        let Some(mut r) = self.open(cx, cz) else { return FarRead::Absent };
        let (Some(loc), Some(saved)) = (r.location(cx & 31, cz & 31), r.save_time(cx & 31, cz & 31)) else { return FarRead::Absent };
        if loc == 0 {
            return FarRead::Absent;
        }
        let Some(stream) = r.chunk_stream(cx & 31, cz & 31) else { return FarRead::Absent };
        drop(r);
        let Some(root) = stream.read_nbt().ok().map(|n| n.compound) else { return FarRead::Absent };
        match Chunk::load_nbt_view_only(&root, cx, cz, has_sky) {
            // (a chunk stored at another position: a read that raced a save which moved the chunk and reused its sectors; the loader keeps the
            // vanilla relocation, so the chunk it returns carries the stored position)
            Ok(Some(chunk)) if chunk.x != cx || chunk.z != cz => FarRead::Absent,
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
