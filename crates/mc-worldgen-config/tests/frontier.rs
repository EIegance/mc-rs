//! The frontier snapshot taken when a config version is activated (WG-C1): region headers only.

use mc_worldgen_config::*;
use std::path::Path;

/// A region file whose location table has the given (x, z) entries set (the sector data is not needed: only the table is read).
fn fake_region(world: &Path, rx: i32, rz: i32, chunks: &[(usize, usize)]) {
    let mut bytes = vec![0u8; 8192];
    for &(x, z) in chunks {
        let at = (x + 32 * z) * 4;
        bytes[at..at + 4].copy_from_slice(&((2 << 8) | 1u32).to_be_bytes());
    }
    std::fs::create_dir_all(world.join("region")).unwrap();
    std::fs::write(world.join("region").join(format!("r.{rx}.{rz}.mca")), bytes).unwrap();
}

#[test]
fn a_new_world_has_no_frontier_and_leaves_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorldGenStore::create(dir.path(), &preset("rare-diamonds").unwrap()).unwrap();
    assert!(store.load_frontier(0).is_none());
    assert!(!store.frontier_path(0).exists());
}

#[test]
fn activating_a_version_records_the_chunks_that_exist_then() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    let mut store = WorldGenStore::create(w, &WorldgenConfig::vanilla()).unwrap();
    fake_region(w, 0, 0, &[(0, 0), (1, 0), (31, 31)]);
    fake_region(w, -1, 0, &[(31, 5)]);
    std::fs::write(w.join("region").join("r.0.0.mca.tmp"), [1u8; 5000]).unwrap(); // ignored
    let n = store.publish(&preset("wild-caves").unwrap()).unwrap();
    assert_eq!(n, 1);
    let f = store.load_frontier(1).expect("a frontier for version 1");
    let mut chunks: Vec<_> = f.chunks().collect();
    chunks.sort();
    assert_eq!(chunks, vec![(-1, 5), (0, 0), (1, 0), (31, 31)]);
    assert!(store.load_frontier(0).is_none(), "version 0 was activated on an empty world");

    // fixed afterwards: chunks that appear later are not in it; re-reading the folder gives the same set
    fake_region(w, 0, 0, &[(0, 0), (1, 0), (31, 31), (2, 2)]);
    let reopened = WorldGenStore::open(w).unwrap().unwrap();
    assert_eq!(reopened.load_frontier(1).unwrap(), f);
    assert!(!reopened.load_frontier(1).unwrap().contains(2, 2));

    // activating the same version again takes no new snapshot; activating another one does (undo = a new activation)
    let mut reopened = reopened;
    reopened.activate(1).unwrap();
    assert!(!reopened.load_frontier(1).unwrap().contains(2, 2));
    reopened.activate(0).unwrap();
    assert!(reopened.load_frontier(0).unwrap().contains(2, 2));
}

#[test]
fn a_damaged_frontier_file_means_no_frontier() {
    let dir = tempfile::tempdir().unwrap();
    let w = dir.path();
    let mut store = WorldGenStore::create(w, &WorldgenConfig::vanilla()).unwrap();
    fake_region(w, 0, 0, &[(0, 0)]);
    store.publish(&preset("wild-caves").unwrap()).unwrap();
    assert!(store.load_frontier(1).is_some());
    std::fs::write(store.frontier_path(1), b"garbage").unwrap();
    assert!(store.load_frontier(1).is_none());
    // a frontier file taken for another version number is not used
    let f = Frontier::scan_world(w);
    std::fs::write(store.frontier_path(1), f.encode(5)).unwrap();
    assert!(store.load_frontier(1).is_none());
}
