//! WG-D6: what the client draws of a world with bands (sections below 0 and from 16 on, `docs/extensions/worldgen/PLAN.md` section 3): the mesher reads
//! the bands' blocks and light, the level slice and the chunk path give the same mesh, a world whose bands are empty meshes its core band as a vanilla
//! world does, and the rain walks down from the top of the high band. (The copy the performance layer's workers mesh from is tested in `mesh_ahead`.)

use crate::block_renderer::{BlockView, ChunkMapView};
use crate::mesh_bench::{resources, same_mesh, MODES};
use crate::render_world;
use mc_core::chunk::Chunk;
use mc_core::pos_hash::ChunkMap;
use mc_core::worldgen_ext::WorldBounds;

/// 3 x 3 columns: stone to y 59 and grass at 60 in the core band; with `bands`, a stone slab from -128 to -61 with a cave (x, z 4..12, y -100..-95) in
/// the deep band, and a stone pillar (x = z = 13, y 256..300) with a floating slab of stone bricks over the middle of the middle column (y 330) in the
/// high band.
pub fn world(bands: bool) -> ChunkMap<Chunk> {
    let mut chunks = ChunkMap::default();
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut c = Chunk::empty(cx, cz);
            if bands {
                c.adopt_bounds(WorldBounds::TALL);
            }
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..60 {
                        c.set_block(x, y, z, 1, 0, true);
                    }
                    c.set_block(x, 60, z, 2, 0, true);
                    if !bands {
                        continue;
                    }
                    for y in -128..-60 {
                        let cave = (4..12).contains(&x) && (4..12).contains(&z) && (-100..-95).contains(&y);
                        if !cave {
                            c.set_block(x, y, z, 1, 0, true);
                        }
                    }
                    if x == 13 && z == 13 {
                        for y in 256..300 {
                            c.set_block(x, y, z, 1, 0, true);
                        }
                    }
                    if cx == 0 && cz == 0 && (4..12).contains(&x) && (4..12).contains(&z) {
                        c.set_block(x, 330, z, 98, 0, true);
                    }
                }
            }
            c.populate_height_map(true);
            chunks.insert((cx, cz), c);
        }
    }
    chunks
}

#[test]
fn the_mesher_draws_the_sections_of_the_bands() {
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let chunks = world(true);
    let drawn = |key| render_world::compile_chunk(&chunks, &atlas, &colors, true, 2, true, key).is_some();
    // the deep band: the cave's walls, the floor of the world (its bottom faces), the top of the slab; a buried section draws nothing
    for key in [(0, -7, 0), (0, -6, 0), (0, -8, 0), (0, -4, 0)] {
        assert!(drawn(key), "deep section {key:?}");
    }
    assert!(!drawn((0, -5, 0)), "a section inside the slab has no open face");
    // the high band: the pillar through three sections, the floating slab
    for key in [(0, 16, 0), (0, 17, 0), (0, 18, 0), (0, 20, 0)] {
        assert!(drawn(key), "high section {key:?}");
    }
    assert!(!drawn((0, 19, 0)) && !drawn((0, 21, 0)), "air");
    // the core band as ever; and keys outside the world or without a column
    assert!(drawn((0, 0, 0)) && drawn((0, 3, 0)) && !drawn((0, 1, 0)));
    assert!(!drawn((0, -9, 0)) && !drawn((0, 40, 0)) && !drawn((9, 0, 9)));
}

/// The level slice (modes 1 and 2) and the chunk path (mode 0) give the same mesh for every section of the bands, the cave's and the pillar's.
#[test]
fn the_level_slice_and_the_chunk_path_mesh_the_bands_the_same() {
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let chunks = world(true);
    let mut drawn = 0;
    for sy in -8..32 {
        for (cx, cz) in [(0, 0), (1, 1), (-1, 0)] {
            let key = (cx, sy, cz);
            crate::level_slice::set_mode(0);
            let direct = render_world::compile_chunk(&chunks, &atlas, &colors, true, 2, true, key);
            for mode in [1, 2] {
                crate::level_slice::set_mode(mode);
                let sliced = render_world::compile_chunk(&chunks, &atlas, &colors, true, 2, true, key);
                assert!(same_mesh(&direct, &sliced), "section {key:?} differs with the slice (mode {mode})");
            }
            drawn += usize::from(direct.is_some());
        }
    }
    crate::level_slice::set_mode(2);
    assert!(drawn >= 20, "{drawn} sections drawn");
}

/// A world whose bands are empty (no section in them) draws its core band as the vanilla world does: the same mesh for every section.
#[test]
fn a_world_with_empty_bands_draws_its_core_band_as_a_vanilla_one() {
    let Some((atlas, colors)) = resources() else {
        eprintln!("no client jar: skipped");
        return;
    };
    let _g = MODES.lock().unwrap_or_else(|e| e.into_inner());
    let vanilla = world(false);
    let mut tall = world(false);
    for c in tall.values_mut() {
        c.adopt_bounds(WorldBounds::TALL);
    }
    for mode in [0, 2] {
        crate::level_slice::set_mode(mode);
        for sy in 0..16 {
            let key = (0, sy, 0);
            let a = render_world::compile_chunk(&vanilla, &atlas, &colors, true, 2, true, key);
            let b = render_world::compile_chunk(&tall, &atlas, &colors, true, 2, true, key);
            assert!(same_mesh(&a, &b), "section {key:?} differs in a world with empty bands (mode {mode})");
        }
    }
    crate::level_slice::set_mode(2);
}

/// The light a band's sections hold is what the mesher and the view read; the rows outside the world are dark below and open above.
#[test]
fn the_view_reads_the_bands_light_and_the_rows_outside_the_world() {
    let mut chunks = world(true);
    {
        let c = chunks.get_mut(&(0, 0)).unwrap();
        // a lantern's worth of block light in the cave and a sky-lit row over the floating slab's section
        c.section_at_light_mut(-97).unwrap().set_block_light(8, (-97i32) & 15, 8, 11);
        c.section_at_light_mut(320).unwrap().set_sky_light(8, 320 & 15, 8, 9);
    }
    let v = ChunkMapView::new(&chunks, true);
    assert_eq!(v.light_color(8, -97, 8, 0) >> 4 & 15, 11, "block light of a deep row");
    assert_eq!(v.light_color(8, 320, 8, 0) >> 20 & 15, 9, "sky light of a high row");
    // over everything nothing shades: open sky
    assert_eq!(v.light_color(8, 400, 8, 0) >> 20 & 15, 15);
    // the rows beyond the world's bounds read their nearest row
    assert_eq!(v.light_color(8, -500, 8, 0), v.light_color(8, -128, 8, 0));
    assert_eq!(v.light_color(8, 900, 8, 0), v.light_color(8, 511, 8, 0));
    // blocks of the bands, air outside
    assert_eq!(v.get_block(8, -128, 8), 1);
    assert_eq!(v.get_block(13, 299, 13), 1);
    assert_eq!(v.get_block(13, 300, 13), 0);
    assert_eq!(v.get_block(8, 330, 8), 98);
    assert_eq!(v.get_block(8, -129, 8), 0);
    assert_eq!(v.get_block(8, 512, 8), 0);
    assert_eq!(v.raw_brightness(8, -300, 8), 0, "below the world");
    assert_eq!(v.raw_brightness(8, 600, 8), 15, "above it");
    // a section nobody sent below the core band is dark (a core section that is not there is open sky, as ever)
    let mut chunks = world(true);
    chunks.get_mut(&(0, 0)).unwrap().ext.as_mut().unwrap().remove_section(-3);
    let v = ChunkMapView::new(&chunks, true);
    assert_eq!(v.raw_brightness(8, -40, 8), 0);
}

/// The rain's height of a column walks down from the top of the high band: over the pillar it stops on it, elsewhere on the grass or the slab.
#[test]
fn the_rain_stops_on_what_the_high_band_holds() {
    let chunks = world(true);
    let c = chunks.get(&(0, 0)).unwrap();
    assert_eq!(crate::weather::precipitation_height(c, 13, 13), 300);
    assert_eq!(crate::weather::precipitation_height(c, 2, 2), 61);
    assert_eq!(crate::weather::precipitation_height(c, 6, 6), 331, "under the floating slab it is the slab's top");
    // a vanilla chunk is as ever
    let v = world(false);
    assert_eq!(crate::weather::precipitation_height(v.get(&(0, 0)).unwrap(), 8, 8), 61);
}
