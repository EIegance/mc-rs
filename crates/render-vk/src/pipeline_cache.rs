//! PIPELINE-CACHE: one `VkPipelineCache` per device, kept on disk between runs (`vk_pipeline_cache`, lossless: the same pipelines, the
//! same pictures). The emulator makes its pipelines lazily on the render thread when a state first shows up; with a warm cache the
//! driver finds the compiled code and the first-use hitch is a lookup.
//!
//! The file is `<dir>/vk-pipeline-<vendor>-<device>-<driver>.bin`: our 28-byte header, then the driver's blob.
//! - bytes 0..8 the magic, 8..16 the build tag (crate version + the fingerprint of the compiled shaders), 16..20 the blob length,
//!   20..28 FNV-1a of the blob, then the blob (which starts with the Vulkan header `VkPipelineCacheHeaderVersionOne`);
//! - the Vulkan header (32 bytes: size, version 1, vendor id, device id, `pipelineCacheUUID`) must name this device and driver.
//!
//! Any mismatch, short or corrupt file is "start empty" (a file the driver rejects is never handed to it). A save goes to a temp file
//! next to the target and is renamed over it, so a crash never leaves a half-written cache.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const MAGIC: [u8; 8] = *b"MCRSPC01";
const OUR_HEADER: usize = 28;
const VK_HEADER: usize = 32;

/// The directory the cache files live in; `None` keeps the cache in memory only.
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
/// `vk_pipeline_cache`: whether the files are read and written (live: a save checks it again).
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Sets where the cache files live (the client's `cache` directory) and whether they are used. Read when a device is made (load) and
/// when it saves; call before the renderer is created.
pub fn configure(dir: Option<PathBuf>, enabled: bool) {
    if let Ok(mut d) = DIR.lock() {
        *d = dir;
    }
    ENABLED.store(enabled, Ordering::Relaxed);
}

/// `vk_pipeline_cache` live: off stops the saves (and a later device starts empty).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn dir() -> Option<PathBuf> {
    if !enabled() {
        return None;
    }
    DIR.lock().ok().and_then(|d| d.clone())
}

/// Who the driver's blob must belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ident {
    pub vendor_id: u32,
    pub device_id: u32,
    pub driver_version: u32,
    pub uuid: [u8; 16],
}

/// The build tag: the crate version and the fingerprint of the SPIR-V that was compiled in.
pub fn build_tag() -> u64 {
    let mut h = fnv(0xcbf2_9ce4_8422_2325, env!("CARGO_PKG_VERSION").as_bytes());
    h = fnv(h, include_str!(concat!(env!("OUT_DIR"), "/shader_hash.txt")).as_bytes());
    h
}

fn fnv(mut h: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// `vk-pipeline-<vendor>-<device>-<driver>.bin` (hex ids): one file per card and driver, so two cards never overwrite each other.
pub fn file_name(id: &Ident) -> String {
    format!("vk-pipeline-{:04x}-{:04x}-{:08x}.bin", id.vendor_id, id.device_id, id.driver_version)
}

/// The file's bytes: our header and the driver's blob.
pub fn encode(blob: &[u8], tag: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(OUR_HEADER + blob.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
    out.extend_from_slice(&fnv(0xcbf2_9ce4_8422_2325, blob).to_le_bytes());
    out.extend_from_slice(blob);
    out
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap_or_default())
}

/// The driver's blob of a cache file, when the file is ours, of this build, intact, and made by this card and driver; else `None`.
pub fn decode<'a>(file: &'a [u8], id: &Ident, tag: u64) -> Option<&'a [u8]> {
    if file.len() < OUR_HEADER + VK_HEADER || file[..8] != MAGIC {
        return None;
    }
    if u64::from_le_bytes(file[8..16].try_into().ok()?) != tag {
        return None;
    }
    let len = u32_at(file, 16) as usize;
    let blob = file.get(OUR_HEADER..)?;
    if blob.len() != len || len < VK_HEADER {
        return None;
    }
    if u64::from_le_bytes(file[20..28].try_into().ok()?) != fnv(0xcbf2_9ce4_8422_2325, blob) {
        return None;
    }
    // VkPipelineCacheHeaderVersionOne
    let header_size = u32_at(blob, 0) as usize;
    if header_size < VK_HEADER || header_size > len || u32_at(blob, 4) != 1 {
        return None;
    }
    if u32_at(blob, 8) != id.vendor_id || u32_at(blob, 12) != id.device_id || blob[16..32] != id.uuid {
        return None;
    }
    Some(blob)
}

/// Reads and validates the cache file of `id` in `dir`: the blob to start the `VkPipelineCache` with, or `None` (no file, unreadable,
/// stale, corrupt: the caller starts empty).
pub fn load(dir: &Path, id: &Ident, tag: u64) -> Option<Vec<u8>> {
    let file = std::fs::read(dir.join(file_name(id))).ok()?;
    decode(&file, id, tag).map(<[u8]>::to_vec)
}

/// Writes `bytes` to `path` atomically: a temp file in the same directory, flushed, then renamed over the target.
pub fn save_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let written = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// Saves the driver's blob of `id` into `dir` (our header added); an empty or header-only blob is not worth a file.
pub fn save(dir: &Path, id: &Ident, tag: u64, blob: &[u8]) -> std::io::Result<()> {
    if blob.len() <= VK_HEADER {
        return Ok(());
    }
    save_atomic(&dir.join(file_name(id)), &encode(blob, tag))?;
    prune(dir, id);
    Ok(())
}

/// Whether `name` is a cache file of the same card as `id` made by another driver version (`vk-pipeline-<vendor>-<device>-<8 hex>.bin`).
pub fn is_stale_file_of(name: &str, id: &Ident) -> bool {
    let prefix = format!("vk-pipeline-{:04x}-{:04x}-", id.vendor_id, id.device_id);
    let Some(rest) = name.strip_prefix(&prefix).and_then(|r| r.strip_suffix(".bin")) else { return false };
    rest.len() == 8 && rest.bytes().all(|b| b.is_ascii_hexdigit()) && name != file_name(id)
}

/// Deletes the cache files of this card that other driver versions left (a driver update starts a new file; the old ones are never read
/// again). Other cards' files stay. Best effort.
pub fn prune(dir: &Path, id: &Ident) -> usize {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    let mut n = 0;
    for e in rd.flatten() {
        if e.file_name().to_str().is_some_and(|name| is_stale_file_of(name, id)) && std::fs::remove_file(e.path()).is_ok() {
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> Ident {
        Ident { vendor_id: 0x8086, device_id: 0x46a6, driver_version: 7, uuid: [9; 16] }
    }

    /// A driver blob with a valid Vulkan header for `id()` and some payload.
    fn blob() -> Vec<u8> {
        let i = id();
        let mut b = Vec::new();
        b.extend_from_slice(&32u32.to_le_bytes());
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&i.vendor_id.to_le_bytes());
        b.extend_from_slice(&i.device_id.to_le_bytes());
        b.extend_from_slice(&i.uuid);
        b.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        b
    }

    fn tmp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mcrs-pc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn a_file_of_this_build_and_card_round_trips() {
        let f = encode(&blob(), 5);
        assert_eq!(decode(&f, &id(), 5), Some(&blob()[..]));
    }

    #[test]
    fn another_build_card_or_driver_blob_starts_empty() {
        let f = encode(&blob(), 5);
        assert!(decode(&f, &id(), 6).is_none(), "a new build / shader tag");
        assert!(decode(&f, &Ident { vendor_id: 0x10de, ..id() }, 5).is_none(), "another vendor");
        assert!(decode(&f, &Ident { device_id: 1, ..id() }, 5).is_none(), "another device");
        assert!(decode(&f, &Ident { uuid: [8; 16], ..id() }, 5).is_none(), "another pipelineCacheUUID (a driver update)");
    }

    #[test]
    fn corrupt_short_and_foreign_files_are_rejected() {
        let good = encode(&blob(), 5);
        assert!(decode(&[], &id(), 5).is_none());
        assert!(decode(&good[..10], &id(), 5).is_none());
        assert!(decode(&good[..good.len() - 1], &id(), 5).is_none(), "truncated");
        let mut flipped = good.clone();
        *flipped.last_mut().unwrap() ^= 0xff;
        assert!(decode(&flipped, &id(), 5).is_none(), "a flipped payload byte fails the checksum");
        let mut magic = good.clone();
        magic[0] = b'X';
        assert!(decode(&magic, &id(), 5).is_none());
        // a blob whose Vulkan header says version 2 / a bad size, with a matching checksum
        for (at, v) in [(4usize, 2u32), (0, 16)] {
            let mut b = blob();
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
            assert!(decode(&encode(&b, 5), &id(), 5).is_none(), "header field at {at} = {v}");
        }
        assert!(decode(&encode(&blob()[..20], 5), &id(), 5).is_none(), "a blob shorter than the Vulkan header");
    }

    #[test]
    fn the_file_name_names_card_and_driver() {
        assert_eq!(file_name(&id()), "vk-pipeline-8086-46a6-00000007.bin");
        assert_ne!(file_name(&id()), file_name(&Ident { driver_version: 8, ..id() }));
    }

    #[test]
    fn a_save_is_atomic_replaces_the_old_file_and_leaves_no_temp() {
        let dir = tmp_dir("save");
        save(&dir.join("sub"), &id(), 5, &blob()).unwrap();
        assert_eq!(load(&dir.join("sub"), &id(), 5), Some(blob()));
        let mut bigger = blob();
        bigger.extend_from_slice(&[7; 100]);
        save(&dir.join("sub"), &id(), 5, &bigger).unwrap();
        assert_eq!(load(&dir.join("sub"), &id(), 5), Some(bigger), "the second save replaced the first");
        let names: Vec<_> = std::fs::read_dir(dir.join("sub")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, [file_name(&id())], "no temp file stays");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_save_prunes_this_cards_files_of_other_drivers_only() {
        let dir = tmp_dir("prune");
        std::fs::create_dir_all(&dir).unwrap();
        let old = file_name(&Ident { driver_version: 3, ..id() });
        let other_card = file_name(&Ident { device_id: 0x1234, ..id() });
        for n in [&old, &other_card, "vk-pipeline-8086-46a6-notahexid.bin", "readme.txt"] {
            std::fs::write(dir.join(n), b"x").unwrap();
        }
        save(&dir, &id(), 5, &blob()).unwrap();
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        let mut want = vec![file_name(&id()), other_card, "vk-pipeline-8086-46a6-notahexid.bin".to_string(), "readme.txt".to_string()];
        want.sort();
        assert_eq!(names, want, "the old driver's file is gone, this one's, other cards' and foreign files stay");
        assert!(!is_stale_file_of(&file_name(&id()), &id()));
        // a missing directory is not an error
        assert_eq!(prune(&dir.join("nope"), &id()), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_unreadable_or_garbage_file_loads_as_empty() {
        let dir = tmp_dir("load");
        assert!(load(&dir, &id(), 5).is_none(), "no directory");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file_name(&id())), b"not a cache").unwrap();
        assert!(load(&dir, &id(), 5).is_none());
        // a directory where the file should be (read error)
        let other = Ident { device_id: 2, ..id() };
        std::fs::create_dir_all(dir.join(file_name(&other))).unwrap();
        assert!(load(&dir, &other, 5).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_empty_blob_is_not_saved() {
        let dir = tmp_dir("empty");
        save(&dir, &id(), 5, &[0; 8]).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn the_build_tag_is_stable_within_a_build() {
        assert_eq!(build_tag(), build_tag());
    }
}
