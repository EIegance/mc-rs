//! WG-D2 tests: the deep / high bands of a column, the world accessors over the bounds, chunk format v2 and its upgrade path.
use crate::block_entity::{BlockEntity, ChestBlockEntity};
use crate::chunk::{Chunk, ChunkError, Section};
use crate::chunk_bands::{Band, BandState};
use crate::nbt::{Nbt, NbtCompound};
use crate::world::storage::RegionStorage;
use crate::world::World;
use mc_jvm::JString;
use mc_worldgen_config::WorldBounds;

const TALL: WorldBounds = WorldBounds::TALL;

fn bytes(n: &NbtCompound) -> Vec<u8> {
    crate::nbt::write_ref(&JString::new(), n).expect("compound encodes")
}

fn root_of(level: NbtCompound) -> NbtCompound {
    let mut root = NbtCompound::new();
    root.put("Level", Nbt::Compound(level));
    root
}

/// A chunk with a few core blocks (and its height map).
fn core_chunk() -> Chunk {
    let mut c = Chunk::empty(2, -3);
    for (x, y, z, id) in [(1, 0, 1, 7), (1, 1, 1, 1), (4, 70, 5, 3), (9, 255, 9, 1), (15, 128, 0, 54)] {
        assert!(c.set_block(x, y, z, id, 0, true));
    }
    c.biomes = vec![1; 256];
    c.populate_height_map(true);
    c
}

fn reload(c: &Chunk) -> Chunk {
    let level = c.write_nbt(7, true, &[]);
    // through the byte form, as a region file holds it
    let named = crate::nbt::read(&bytes(&root_of(level))).expect("reads back");
    Chunk::load_nbt(&named.compound, c.x, c.z, true, &mut Vec::new()).expect("loads").expect("a chunk")
}

#[test]
fn a_v1_chunk_is_written_and_loaded_byte_identically_whatever_the_bounds() {
    let plain = core_chunk();
    let v1 = bytes(&plain.write_nbt(7, true, &[]));
    assert!(!v1.windows(10).any(|w| w == b"MCRS.Forma"), "no v2 tag in a vanilla chunk");

    // the same chunk adopted by a tall world with empty bands: still exactly v1 (absent bands cost nothing)
    let mut tall = plain.clone();
    tall.adopt_bounds(TALL);
    assert_eq!(tall.bounds(), TALL);
    assert_eq!(bytes(&tall.write_nbt(7, true, &[])), v1);

    // v1 loads unchanged, and saves again to the same bytes (also after the world adopts it)
    let mut back = reload(&plain);
    assert!(back.ext.is_none());
    assert_eq!(bytes(&back.write_nbt(7, true, &[])), v1);
    back.adopt_bounds(TALL);
    assert_eq!(bytes(&back.write_nbt(7, true, &[])), v1);
    assert_eq!(back.height_map, plain.height_map);
}

#[test]
fn accessors_across_the_band_edges() {
    let mut c = Chunk::empty(0, 0);
    // a vanilla chunk: everything outside 0..256 reads as air and refuses writes (it used to panic below 0)
    for y in [-129, -128, -1, 256, 511, 512] {
        assert_eq!(c.get_block(1, y, 1), 0, "y {y}");
        assert!(!c.set_block(1, y, 1, 1, 0, true), "y {y}");
        assert!(c.section_at(y).is_none());
    }
    c.adopt_bounds(TALL);
    let expect: [(i32, bool); 8] = [(-129, false), (-128, true), (-1, true), (0, true), (255, true), (256, true), (511, true), (512, false)];
    for (i, (y, inside)) in expect.into_iter().enumerate() {
        let id = 1 + i as i32;
        assert_eq!(c.set_block(2, y, 3, id, i as i32, true), inside, "y {y}");
        assert_eq!(c.get_block(2, y, 3), if inside { id } else { 0 }, "y {y}");
        assert_eq!(c.get_metadata(2, y, 3), if inside { i as i32 } else { 0 }, "y {y}");
        assert_eq!(c.section_at(y).is_some(), inside, "y {y}");
    }
    // the section offsets are the signed ones
    assert_eq!(c.section_at(-128).unwrap().offset_y(), -128);
    assert_eq!(c.section_at(-1).unwrap().offset_y(), -16);
    assert_eq!(c.section_at(511).unwrap().offset_y(), 496);
    assert_eq!(c.section_at(256).unwrap().offset_y(), 256);
    // air into a missing high section does not make it; air into a missing deep section does (pristine would come back as stone)
    assert!(!c.set_block(0, 300, 0, 0, 0, true));
    assert!(c.section_at(300).is_none());
    assert!(c.set_block(0, -50, 0, 0, 0, true));
    assert!(c.section_at(-50).is_some());
    // a world with a lower ceiling stops at its own bounds
    let mut low = Chunk::empty(0, 0);
    low.adopt_bounds(WorldBounds::new(-32, 320).unwrap());
    assert!(low.set_block(0, -32, 0, 1, 0, true) && low.set_block(0, 319, 0, 1, 0, true));
    assert!(!low.set_block(0, -33, 0, 1, 0, true) && !low.set_block(0, 320, 0, 1, 0, true));
}

#[test]
fn a_v2_chunk_with_deep_and_high_blocks_saves_and_loads_lazily() {
    let mut c = core_chunk();
    c.adopt_bounds(TALL);
    let edits = [(3, -128, 4, 7), (3, -1, 4, 1), (8, -70, 8, 4), (5, 256, 5, 4), (6, 400, 7, 2), (15, 511, 15, 20)];
    for (x, y, z, id) in edits {
        assert!(c.set_block(x, y, z, id, id & 15, true));
    }
    c.populate_height_map(true);
    assert_eq!(c.get_height(5, 5), 257, "the height map sees the high band");
    assert_eq!(c.get_height(6, 7), 401);
    assert_eq!(c.get_height(3, 4), 0, "a block at y -1 makes the height 0");
    assert_eq!(c.get_height(8, 8), -69, "heights below 0 are legal in a deep world");

    let level = c.write_nbt(7, true, &[]);
    assert_eq!(level.get_int("MCRS.Format"), Some(2));
    assert!(level.contains("MCRS.Deep") && level.contains("MCRS.High") && level.contains("MCRS.Heights"));
    let vanilla_heights = level.get("HeightMap").map(|h| if let Nbt::IntArray(v) = h { v.clone() } else { vec![] }).unwrap();
    assert!(vanilla_heights.iter().all(|h| (0..=256).contains(h)), "the vanilla-shaped height map stays in range");

    let mut back = reload(&c);
    assert_eq!(back.bounds(), TALL);
    {
        let e = back.ext.as_ref().unwrap();
        assert!(e.is_pending(Band::Deep) && e.is_pending(Band::High), "the bands stay compressed until someone needs them");
    }
    // the core band and the height map are available without parsing
    assert_eq!(back.get_block(4, 70, 5), 3);
    assert_eq!(back.get_height(5, 5), 257);
    assert_eq!(back.get_height(6, 7), 401);
    assert_eq!(back.get_height(8, 8), -69, "negative heights come back from MCRS.Heights");
    assert_eq!(back.get_block(6, 400, 7), 0, "a pending band reads as air for the plain chunk accessor");
    // saving a chunk whose bands were never read writes the very same blobs
    let again = back.write_nbt(7, true, &[]);
    assert_eq!(again.get("MCRS.Deep").map(|n| format!("{n:?}")), level.get("MCRS.Deep").map(|n| format!("{n:?}")));
    assert_eq!(bytes(&again), bytes(&level));

    back.ensure_band(Band::High, true).unwrap();
    assert!(!back.ext.as_ref().unwrap().is_pending(Band::High) && back.ext.as_ref().unwrap().is_pending(Band::Deep));
    for (x, y, z, id) in edits.into_iter().filter(|e| e.1 >= 256) {
        assert_eq!((back.get_block(x, y, z), back.get_metadata(x, y, z)), (id, id & 15));
    }
    back.ensure_all_bands(true).unwrap();
    for (x, y, z, id) in edits {
        assert_eq!((back.get_block(x, y, z), back.get_metadata(x, y, z)), (id, id & 15), "y {y}");
    }
    // a parsed chunk saves to the same bytes as the original
    assert_eq!(bytes(&back.write_nbt(7, true, &[])), bytes(&level));
    // deep sections that were stored are dirty (stored again); sky light of a high section came back as stored
    assert!(back.ext.as_ref().unwrap().is_dirty(-1) && back.ext.as_ref().unwrap().is_dirty(-8) && !back.ext.as_ref().unwrap().is_dirty(-2));
    assert_eq!(back.section_at(256).unwrap().get_sky_light(0, 4, 0), 15);
}

#[test]
fn pristine_deep_sections_cost_nothing_and_emptied_ones_are_remembered() {
    let mut c = core_chunk();
    c.adopt_bounds(TALL);
    let before = bytes(&c.write_nbt(7, true, &[]));
    // a generated deep section with blocks is not stored while it is untouched
    let mut s = Section::new(-32, true);
    s.set_block(1, 1, 1, 1);
    assert!(c.ext.as_mut().unwrap().insert_generated(-2, s));
    assert_eq!(c.get_block(1, -31, 1), 1);
    assert_eq!(bytes(&c.write_nbt(7, true, &[])), before, "regenerable from its stamp: not saved");
    // touched: saved. Emptied again: still saved (else it would be regenerated as stone)
    assert!(c.set_block(1, -31, 1, 0, 0, true));
    let level = c.write_nbt(7, true, &[]);
    assert!(level.contains("MCRS.Deep") && !level.contains("MCRS.High"));
    let mut back = reload(&c);
    back.ensure_all_bands(true).unwrap();
    assert!(back.section_at(-31).is_some() && back.ext.as_ref().unwrap().is_dirty(-2));
    assert_eq!(back.get_block(1, -31, 1), 0);
    // an emptied high section is simply gone
    let mut h = core_chunk();
    h.adopt_bounds(TALL);
    h.set_block(0, 300, 0, 1, 0, true);
    assert!(h.write_nbt(7, true, &[]).contains("MCRS.High"));
    h.set_block(0, 300, 0, 0, 0, true);
    assert_eq!(bytes(&h.write_nbt(7, true, &[])), before, "nothing left in the bands: back to v1");
}

#[test]
fn block_entities_in_a_band_travel_in_its_blob() {
    let mut c = core_chunk();
    c.adopt_bounds(TALL);
    assert!(c.set_block(3, 300, 4, 54, 0, true));
    assert!(c.set_block(6, -20, 6, 54, 0, true));
    c.add_block_entity(BlockEntity::Chest(ChestBlockEntity::default()), 2 * 16 + 15, 128, -3 * 16).unwrap();
    c.add_block_entity(BlockEntity::Chest(ChestBlockEntity::default()), 2 * 16 + 3, 300, -3 * 16 + 4).unwrap();
    c.add_block_entity(BlockEntity::Chest(ChestBlockEntity::default()), 2 * 16 + 6, -20, -3 * 16 + 6).unwrap();
    assert_eq!(c.block_entities.len(), 3, "the core chest and the two band chests");
    let level = c.write_nbt(7, true, &[]);
    let core_tiles = level.get_list("TileEntities").unwrap().elements.len();
    assert_eq!(core_tiles, 1, "only the core chest is in the vanilla-shaped list");

    let mut back = reload(&c);
    assert_eq!(back.block_entities.len(), 1, "band block entities load with their band");
    back.ensure_all_bands(true).unwrap();
    assert_eq!(back.block_entities.len(), 3);
    assert_eq!(bytes(&back.write_nbt(7, true, &[])), bytes(&level));
}

#[test]
fn damaged_bands_are_kept_not_replaced_and_newer_formats_are_refused() {
    let mut c = core_chunk();
    c.adopt_bounds(TALL);
    c.set_block(3, 300, 4, 1, 0, true);
    let mut level = c.write_nbt(7, true, &[]);
    // a band blob that is not zlib data
    level.put("MCRS.High", Nbt::ByteArray(vec![1, 2, 3, 4]));
    let mut back = Chunk::load_nbt(&root_of(level.clone()), 2, -3, true, &mut Vec::new()).unwrap().unwrap();
    assert!(back.ensure_band(Band::High, true).is_err());
    assert!(matches!(back.ext.as_ref().unwrap().state(Band::High), BandState::Corrupt(_)));
    assert_eq!(back.get_block(3, 300, 4), 0);
    assert!(!back.set_block(3, 300, 4, 1, 0, true), "a corrupt band refuses writes");
    let saved = back.write_nbt(7, true, &[]);
    assert_eq!(saved.get("MCRS.High").map(|n| format!("{n:?}")), level.get("MCRS.High").map(|n| format!("{n:?}")), "the bytes stay as stored");
    // a section outside its band
    let mut e = core_chunk();
    e.adopt_bounds(TALL);
    e.set_block(3, 300, 4, 1, 0, true);
    let mut lv = e.write_nbt(7, true, &[]);
    let deep_blob = {
        let mut d = core_chunk();
        d.adopt_bounds(TALL);
        d.set_block(0, -5, 0, 1, 0, true);
        match d.write_nbt(7, true, &[]).take("MCRS.Deep") {
            Some(Nbt::ByteArray(b)) => b,
            _ => panic!("a deep blob"),
        }
    };
    lv.put("MCRS.High", Nbt::ByteArray(deep_blob));
    let mut wrong = Chunk::load_nbt(&root_of(lv), 2, -3, true, &mut Vec::new()).unwrap().unwrap();
    assert_eq!(wrong.ensure_band(Band::High, true), Err(ChunkError::ArrayIndexOutOfBounds));
    // a format from the future
    let mut future = c.write_nbt(7, true, &[]);
    future.put("MCRS.Format", Nbt::Int(3));
    assert_eq!(Chunk::load_nbt(&root_of(future), 2, -3, true, &mut Vec::new()).unwrap_err(), ChunkError::NewerFormat);
}

#[test]
fn a_chunk_without_a_world_bounds_keeps_the_bands_it_stored() {
    // a world opened with vanilla bounds after its bounds file was lost must not eat the bands of its chunks
    let mut c = core_chunk();
    c.adopt_bounds(TALL);
    c.set_block(1, 450, 1, 1, 0, true);
    let mut w = World::new(true);
    w.insert_chunk(reload(&c));
    assert_eq!(w.bounds(), WorldBounds::VANILLA);
    assert_eq!(w.get_block(2 * 16 + 1, 450, -3 * 16 + 1), 0, "outside this world's bounds");
    let kept = w.chunk(2, -3).unwrap().write_nbt(7, true, &[]);
    assert!(kept.contains("MCRS.High"), "the stored band is still written");
}

#[test]
fn the_world_accessors_follow_the_bounds() {
    let mut vanilla = World::new(true);
    vanilla.insert_chunk(Chunk::empty(0, 0));
    for y in [-129, -1, 256, 300, 512] {
        assert!(!vanilla.set_block_with_metadata(1, y, 1, 1, 0, 3), "y {y}");
        assert_eq!(vanilla.get_block(1, y, 1), 0);
    }
    assert!(!vanilla.is_area_loaded_box(0, 256, 0, 5, 300, 5) && !vanilla.is_area_loaded_box(0, -20, 0, 5, -1, 5));
    assert!(vanilla.is_area_loaded_box(0, 0, 0, 5, 255, 5));

    let mut w = World::new(true);
    w.set_bounds(TALL);
    w.insert_chunk(Chunk::empty(0, 0));
    for (y, inside) in [(-129, false), (-128, true), (-1, true), (0, true), (255, true), (256, true), (511, true), (512, false)] {
        assert_eq!(w.set_block_with_metadata(1, y, 1, 1, 0, 3), inside, "y {y}");
        assert_eq!(w.get_block(1, y, 1), if inside { 1 } else { 0 }, "y {y}");
        assert_eq!(w.y_in_world(y), inside);
    }
    assert!(w.set_block_metadata(1, 256, 1, 5, 3) && w.get_block_metadata(1, 256, 1) == 5);
    assert!(w.set_block_with_metadata(2, 300, 2, 54, 0, 3) && w.get_block_entity(2, 300, 2).is_some(), "a chest high up gets its block entity");
    assert!(w.is_area_loaded_box(0, 256, 0, 5, 300, 5) && w.is_area_loaded_box(0, -100, 0, 5, 10, 5));
    assert!(!w.is_area_loaded_box(0, 512, 0, 5, 520, 5) && !w.is_area_loaded_box(0, -200, 0, 5, -129, 5));
    // the height follows the highest opaque block, also when it is removed again
    assert!(w.set_block_with_metadata(7, 300, 7, 1, 0, 3));
    assert_eq!(w.get_height(7, 7), 301);
    assert!(w.set_block_with_metadata(7, 400, 7, 1, 0, 3));
    assert_eq!(w.get_height(7, 7), 401);
    assert!(w.set_block_with_metadata(7, 400, 7, 0, 0, 3));
    assert_eq!(w.get_height(7, 7), 301, "falls back to the block at 300");
    assert!(w.set_block_with_metadata(7, 300, 7, 0, 0, 3));
    assert_eq!(w.get_height(7, 7), 0, "an empty column has height 0, as in vanilla");
    // a chunk loaded after the bounds were set gets its bands too
    w.insert_chunk(Chunk::empty(5, 5));
    assert!(w.set_block_with_metadata(5 * 16 + 3, -100, 5 * 16 + 3, 1, 0, 2));
    assert_eq!(w.get_block(5 * 16 + 3, -100, 5 * 16 + 3), 1);
}

#[test]
fn a_world_saves_and_reloads_its_bands_through_the_region_files() {
    let dir = std::env::temp_dir().join(format!("mc-bands-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    {
        let mut w = World::new(true);
        w.set_bounds(TALL);
        w.insert_chunk(Chunk::empty(0, 0));
        w.insert_chunk(Chunk::empty(1, 0));
        assert!(w.set_block_with_metadata(3, 300, 3, 1, 0, 3));
        assert!(w.set_block_with_metadata(3, -90, 3, 4, 2, 3));
        assert!(w.set_block_with_metadata(3, 64, 3, 1, 0, 3));
        w.storage = Some(RegionStorage::new(&dir));
        w.save_all_chunks().unwrap();
        let level = RegionStorage::new(&dir).read(0, 0).unwrap().get_compound("Level").unwrap().clone();
        assert_eq!(level.get_int("MCRS.Format"), Some(2));
        let untouched = RegionStorage::new(&dir).read(1, 0).unwrap().get_compound("Level").unwrap().clone();
        assert!(!untouched.contains("MCRS.Format"), "a chunk whose bands were never touched is still a v1 record");
    }
    let mut w = World::new(true);
    w.set_bounds(TALL);
    w.storage = Some(RegionStorage::new(&dir));
    w.load_chunk(0, 0);
    w.load_chunk(1, 0);
    assert_eq!(w.get_block(3, 64, 3), 1);
    assert_eq!((w.get_block(3, 300, 3), w.get_block(3, -90, 3), w.get_block_metadata(3, -90, 3)), (1, 4, 2));
    assert_eq!(w.get_block(3, 301, 3), 0);
    // a plain v1 world reading the same files sees the core band and keeps the bands for when it is widened again
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn heights_and_bounds_survive_a_world_that_widens_later() {
    // a v1 chunk from a vanilla world, then the world is upgraded: the chunk loads, adopts the bounds and becomes v2 only when a band is touched
    let dir = std::env::temp_dir().join(format!("mc-bands-up-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut old = World::new(true);
    old.insert_chunk(core_chunk());
    old.storage = Some(RegionStorage::new(&dir));
    old.save_all_chunks().unwrap();
    let v1_bytes = bytes(&RegionStorage::new(&dir).read(2, -3).unwrap());

    let mut w = World::new(true);
    w.set_bounds(TALL);
    w.storage = Some(RegionStorage::new(&dir));
    w.load_chunk(2, -3);
    assert_eq!(w.get_block(2 * 16 + 4, 70, -3 * 16 + 5), 3);
    w.save_all_chunks().unwrap();
    assert_eq!(bytes(&RegionStorage::new(&dir).read(2, -3).unwrap()), v1_bytes, "loading and saving an old chunk in a tall world changes nothing");
    assert!(w.set_block_with_metadata(2 * 16 + 3, 500, -3 * 16 + 3, 1, 0, 2));
    w.save_all_chunks().unwrap();
    assert_ne!(bytes(&RegionStorage::new(&dir).read(2, -3).unwrap()), v1_bytes);
    let _ = std::fs::remove_dir_all(&dir);
}

/// WORLDGEN-FIX-A #2: `get_surface_height` scans from the top of the high band too, so a peak above 256 answers its own top (the
/// core-band-only scan answered 256, inside the rock). A vanilla-bounds world keeps the vanilla scan.
#[test]
fn surface_height_sees_peaks_above_the_core_band() {
    let mut w = World::new(true);
    w.set_bounds(TALL);
    w.insert_chunk(Chunk::empty(0, 0));
    for y in 1..=300 {
        assert!(w.set_block_with_metadata(5, y, 5, 1, 0, 2));
    }
    assert_eq!(w.get_surface_height(5, 5), 301, "the 300-high peak's top");
    // leaves do not count, a movement-blocking block above them does
    assert!(w.set_block_with_metadata(5, 301, 5, 18, 0, 2));
    assert_eq!(w.get_surface_height(5, 5), 301);
    assert!(w.set_block_with_metadata(6, 270, 6, 1, 0, 2));
    assert_eq!(w.get_surface_height(6, 6), 271, "a lone block in the high band");
    assert_eq!(w.get_surface_height(9, 9), -1, "an empty column");
    // a column that stays inside the core band is as before
    for y in 1..=80 {
        assert!(w.set_block_with_metadata(7, y, 7, 1, 0, 2));
    }
    assert_eq!(w.get_surface_height(7, 7), 81);

    let mut v = World::new(true);
    v.insert_chunk(Chunk::empty(0, 0));
    for y in 1..=255 {
        assert!(v.set_block_with_metadata(5, y, 5, 1, 0, 2));
    }
    assert_eq!(v.get_surface_height(5, 5), 256);
    assert_eq!(v.get_surface_height(6, 6), -1);
}

/// WORLDGEN-FIX-A #2: a new player in a tall world with a 300-high peak under the spawn is put on top of it, not into the cave
/// at y 260 that the 256-capped surface height lifted him into.
#[test]
fn a_new_player_lands_on_top_of_a_peak_above_256() {
    let mut w = World::new(true);
    w.set_bounds(TALL);
    w.insert_chunk(Chunk::empty(0, 0));
    for x in 0..16 {
        for z in 0..16 {
            for y in 1..=300 {
                // a one-block-high cave over the whole chunk at y 260..=262
                if !(260..=262).contains(&y) {
                    assert!(w.set_block_with_metadata(x, y, z, 1, 0, 2));
                }
            }
        }
    }
    let p = w.new_server_player("peak", (8, 64, 8), 0, 0);
    assert!(p.base.y >= 301.0, "the player stands on the summit, got y {}", p.base.y);
    assert!(p.base.y < 303.0, "and not high above it, got y {}", p.base.y);
}

mod wg_d5;

// LONGRUN-FIX-13 (P1): a chunk with bands is saved when it changed, like a vanilla one (it used to be saved at every autosave)

#[test]
fn a_deep_chunk_saved_once_is_not_saved_again_unchanged() {
    let mut c = core_chunk();
    c.adopt_bounds(TALL);
    assert!(c.ext.is_some());
    assert!(c.set_block(3, -20, 4, 1, 0, true));
    assert!(c.should_save(100), "a changed deep chunk is saved");
    c.saved(100, false);
    assert!(!c.should_save(100) && !c.should_save(5000), "unchanged, no entities: not saved again");
    // read paths do not dirty it
    let _ = (c.get_block(3, -20, 4), c.section_at(-20), c.bounds());
    assert!(!c.should_save(6000));
}

#[test]
fn a_band_block_or_light_write_makes_the_chunk_dirty() {
    let mut c = core_chunk();
    c.adopt_bounds(TALL);
    c.saved(0, false);
    // a deep and a high block write
    assert!(c.set_block(1, -9, 1, 1, 0, true));
    assert!(c.should_save(1));
    c.saved(1, false);
    assert!(c.set_block(1, 300, 1, 1, 0, true));
    assert!(c.should_save(2));
    c.saved(2, false);
    // the explicit band writer
    assert!(c.ext_mut().is_some());
    assert!(c.should_save(3));
    c.saved(3, false);
    // a light write is not a change of what is stored (the light of a band is computed when it loads)
    let _ = c.section_at_light_mut(-9);
    assert!(!c.should_save(4));
    // a high-band section is stored with its light: a light write there is a change
    let _ = c.section_at_light_mut(300);
    assert!(c.should_save(5));
    // so is a core section's light in a chunk with bands
    c.saved(5, false);
    let _ = c.section_at_light_mut(70);
    assert!(c.should_save(6));
    // a chunk without bands: ext_mut is None
    let mut plain = core_chunk();
    plain.saved(0, false);
    assert!(plain.ext.is_none() && !plain.should_save(1));
}

#[test]
fn a_world_with_bands_autosaves_only_the_chunks_that_changed() {
    let mut w = World::new(true);
    w.set_bounds(TALL);
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    let _ = w.autosave_flags_only();
    assert!(w.chunk_map().values().all(|c| c.ext.is_some()), "every chunk of the world has bands");
    assert!(w.autosave_flags_only().is_empty(), "nothing changed: the second autosave queues no chunk");
    w.set_block_with_metadata(1, -61, 1, 1, 0, 2);
    assert_eq!(w.autosave_flags_only(), vec![(0, 0)], "only the chunk with the edit");
    assert!(w.autosave_flags_only().is_empty());
}
