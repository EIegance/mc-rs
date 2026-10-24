//! What the Rust client of the build list was built with, read from the bytes of its executable (never by running it): the client keeps
//! `mc-rs-feature:vulkan;` and `mc-rs-feature:perf-layer;` in its binary (`MARKER_*` in `crates/client/src/main.rs`). The Extensions tab hides the
//! Vulkan rows when no Vulkan client is in the build list, and the defaults that follow the build (`occlusion_culling`) read the performance layer.

use std::io::Read;
use std::path::Path;

const VULKAN: &[u8] = b"mc-rs-feature:vulkan;";
const PERF_LAYER: &[u8] = b"mc-rs-feature:perf-layer;";

/// The features of a client build. `Default`: no client found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuildFeatures {
    /// An executable was read.
    pub found: bool,
    pub vulkan: bool,
    pub perf_layer: bool,
}

impl BuildFeatures {
    /// The features of the bytes of an executable.
    #[cfg(test)]
    pub fn of_bytes(bytes: &[u8]) -> BuildFeatures {
        BuildFeatures { found: true, vulkan: contains(bytes, VULKAN), perf_layer: contains(bytes, PERF_LAYER) }
    }

    /// The features of an executable on disk (read in pieces; an unreadable file counts as not found).
    pub fn of_file(path: &Path) -> BuildFeatures {
        let Ok(mut file) = std::fs::File::open(path) else { return BuildFeatures::default() };
        let keep = PERF_LAYER.len() - 1;
        let mut out = BuildFeatures { found: true, vulkan: false, perf_layer: false };
        let mut buf = vec![0u8; 4 << 20];
        let mut have = 0;
        loop {
            let n = match file.read(&mut buf[have..]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(_) => return BuildFeatures::default(),
            };
            let end = have + n;
            out.vulkan |= contains(&buf[..end], VULKAN);
            out.perf_layer |= contains(&buf[..end], PERF_LAYER);
            if out.vulkan && out.perf_layer {
                break;
            }
            // (a marker may straddle two reads: the last bytes go to the front of the next)
            let tail = keep.min(end);
            buf.copy_within(end - tail..end, 0);
            have = tail;
        }
        out
    }
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    let first = needle[0];
    let mut at = 0;
    while let Some(i) = hay[at..].iter().position(|&b| b == first) {
        let start = at + i;
        if hay.len() - start < needle.len() {
            return false;
        }
        if &hay[start..start + needle.len()] == needle {
            return true;
        }
        at = start + 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_markers_are_found_in_bytes_and_in_a_file_across_the_read_boundary() {
        assert_eq!(BuildFeatures::of_bytes(b"MZ.. nothing"), BuildFeatures { found: true, vulkan: false, perf_layer: false });
        assert_eq!(BuildFeatures::of_bytes(b"x mc-rs-feature:vulkan; y"), BuildFeatures { found: true, vulkan: true, perf_layer: false });
        assert_eq!(BuildFeatures::of_bytes(b"mc-rs-feature:perf-layer;mc-rs-feature:vulkan;"), BuildFeatures { found: true, vulkan: true, perf_layer: true });
        let dir = tempfile::tempdir().unwrap();
        // the marker sits across the 4 MiB read size
        let mut bytes = vec![b'm'; (4 << 20) - 7];
        bytes.extend_from_slice(VULKAN);
        bytes.extend_from_slice(&[0u8; 100]);
        let path = dir.path().join("mc-client.exe");
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(BuildFeatures::of_file(&path), BuildFeatures { found: true, vulkan: true, perf_layer: false });
        assert_eq!(BuildFeatures::of_file(&dir.path().join("missing.exe")), BuildFeatures::default());
    }
}
