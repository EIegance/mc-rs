//! WG-D5 in the core: band writes reach the chunk map's change log (flag 2), collisions read the bands, a client can drop a band section.
use super::*;
use crate::entity::Aabb;

fn tall_world() -> World {
    let mut w = World::new(true);
    w.set_bounds(TALL);
    w.log_changes = true;
    w.insert_chunk(Chunk::empty(0, 0));
    w
}

#[test]
fn band_writes_are_logged_for_the_chunk_map_like_core_writes() {
    let mut w = tall_world();
    assert!(w.set_block_with_metadata(1, 300, 2, 1, 0, 3));
    assert!(w.set_block_with_metadata(1, -50, 2, 4, 0, 3));
    assert!(w.set_block_with_metadata(1, 70, 2, 4, 0, 3));
    assert_eq!(std::mem::take(&mut w.changed_blocks), vec![(1, 300, 2), (1, -50, 2), (1, 70, 2)]);
    // flag 2 off: nothing is logged (as for a core row); the same block again changes nothing
    assert!(w.set_block_with_metadata(1, 301, 2, 1, 0, 1));
    assert!(!w.set_block_with_metadata(1, 300, 2, 1, 0, 3));
    assert!(w.changed_blocks.is_empty());
    // metadata of a band row
    assert!(w.set_block_metadata(1, 300, 2, 7, 3));
    assert_eq!(std::mem::take(&mut w.changed_blocks), vec![(1, 300, 2)]);
    // a world without the log (a client's) keeps none
    let mut client = tall_world();
    client.log_changes = false;
    assert!(client.set_block_with_metadata(1, 300, 2, 1, 0, 3));
    assert!(client.changed_blocks.is_empty());
}

#[test]
fn blocks_in_the_bands_collide() {
    let mut w = tall_world();
    for (y, id) in [(300, 1), (-50, 4), (255, 1), (256, 1), (-1, 1)] {
        assert!(w.set_block_with_metadata(3, y, 3, id, 0, 3));
    }
    for y in [300, -50, 255, 256, -1] {
        let inside = Aabb::new(3.2, y as f64 + 0.2, 3.2, 3.8, y as f64 + 0.8, 3.8);
        assert_eq!(w.get_block_collisions(&inside).len(), 1, "the block at y {y}");
        let above = Aabb::new(3.2, y as f64 + 1.0, 3.2, 3.8, y as f64 + 1.5, 3.8);
        let next = w.get_block_collisions(&above);
        // (the blocks at 255 / 256 and -1 / 0 touch the next row; the box starts at the top face, so only a block there collides)
        assert!(next.iter().all(|b| b.min_y >= y as f64 + 1.0 - 1e-9), "y {y}: {next:?}");
    }
    // outside the world, and a column with no band blocks, collide with nothing
    assert!(w.get_block_collisions(&Aabb::new(3.2, 600.0, 3.2, 3.8, 601.0, 3.8)).is_empty());
    assert!(w.get_block_collisions(&Aabb::new(3.2, -140.0, 3.2, 3.8, -139.0, 3.8)).is_empty());
    assert!(w.get_block_collisions(&Aabb::new(8.2, 300.0, 8.2, 8.8, 301.0, 8.8)).is_empty());
    // a vanilla world still has nothing above its top
    let mut vanilla = World::new(true);
    vanilla.insert_chunk(Chunk::empty(0, 0));
    assert!(vanilla.get_block_collisions(&Aabb::new(3.2, 300.0, 3.2, 3.8, 301.0, 3.8)).is_empty());
}

#[test]
fn a_band_that_was_stored_is_parsed_for_the_collision_scan() {
    let dir = std::env::temp_dir().join(format!("mc-bands-d5-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    {
        let mut w = tall_world();
        w.storage = Some(RegionStorage::new(&dir));
        assert!(w.set_block_with_metadata(3, 300, 3, 1, 0, 3) && w.set_block_with_metadata(3, -90, 3, 4, 0, 3));
        w.save_all_chunks().unwrap();
    }
    let mut w = World::new(true);
    w.set_bounds(TALL);
    w.storage = Some(RegionStorage::new(&dir));
    w.load_chunk(0, 0);
    assert!(w.chunk(0, 0).unwrap().ext.as_ref().unwrap().is_pending(Band::High), "the band is still a blob");
    // (the scan parses it: it does not read a band that "is not there")
    assert_eq!(w.get_block_collisions(&Aabb::new(3.2, 300.2, 3.2, 3.8, 300.8, 3.8)).len(), 1);
    assert_eq!(w.get_block_collisions(&Aabb::new(3.2, -89.8, 3.2, 3.8, -89.2, 3.8)).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_section_can_be_dropped_from_the_bands() {
    let mut c = Chunk::empty(0, 0);
    c.adopt_bounds(TALL);
    assert!(c.set_block(1, 300, 1, 1, 0, true) && c.set_block(1, -20, 1, 1, 0, true));
    let e = c.ext.as_mut().unwrap();
    assert!(e.remove_section(18) && e.remove_section(-2));
    assert!(!e.remove_section(18), "already gone");
    assert!(!e.remove_section(5), "a core section is not the bands'");
    assert!(!e.remove_section(40) && !e.remove_section(-9), "outside the bounds");
    assert!(!e.is_dirty(-2), "and not stored");
    assert_eq!((c.get_block(1, 300, 1), c.get_block(1, -20, 1)), (0, 0));
}
