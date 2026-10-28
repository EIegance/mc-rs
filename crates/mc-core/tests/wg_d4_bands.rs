//! Vertical loading (world gen project, WG-D4): band tickets, dormant entities and ticks, light on band load, band writes that light and
//! notify. A world with vanilla bounds is not touched by any of it.

use mc_core::chunk::Chunk;
use mc_core::chunk_bands::Band;
use mc_core::entity::{Entity, XpOrbEntity};
use mc_core::world::storage::RegionStorage;
use mc_core::world::{BandLoadConfig, BandStatus, DeepFill, LightType, World};
use mc_worldgen_config::WorldBounds;

const STONE: i32 = 1;
const TORCH: i32 = 50;

/// A 64-block-high stone plain with bedrock at 0 (sky light made).
fn flat_chunk(cx: i32, cz: i32) -> Chunk {
    let mut blocks = [0u8; 256];
    for b in blocks.iter_mut().take(64) {
        *b = STONE as u8;
    }
    blocks[0] = 7;
    let mut c = Chunk::from_flat_layers(&blocks, &[0u8; 256], cx, cz, true);
    c.populate_height_map(true);
    c
}

/// Chunks -1..=1 of a tall world (-128..512).
fn tall_world() -> World {
    let mut w = World::new(true);
    w.set_bounds(WorldBounds::TALL);
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(flat_chunk(cx, cz));
        }
    }
    w
}

fn status(w: &World, band: Band) -> BandStatus {
    w.band_status(0, 0, band)
}

fn orbs(w: &World) -> Vec<(f64, f64, f64)> {
    let mut v: Vec<_> = w
        .entity_map
        .values()
        .filter(|e| matches!(e, Entity::XpOrb(_)) && !e.base().removed)
        .map(|e| (e.base().x, e.base().y, e.base().z))
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v
}

/// Sweeps with the clock advancing, as the server's ticks would.
fn sweep_for(w: &mut World, ticks: i64) {
    w.time += ticks;
    w.band_sweep();
}

#[test]
fn a_player_at_the_surface_keeps_every_band_out_of_memory() {
    let mut w = tall_world();
    w.set_deep_fill(DeepFill::Stone);
    w.set_block_with_metadata(5, 300, 5, STONE, 0, 2);
    assert_eq!(status(&w, Band::High), BandStatus::Parsed, "a write parses the band");
    w.players = vec![(8.5, 64.0, 8.5)];
    sweep_for(&mut w, 1000);
    sweep_for(&mut w, 1000);
    for band in Band::ALL {
        assert_ne!(status(&w, band), BandStatus::Awake);
    }
    assert_eq!(status(&w, Band::High), BandStatus::Stored, "nobody needs it: it is the blob again");
    assert_eq!(status(&w, Band::Deep), BandStatus::Stored);
    assert_eq!(w.band_watch_len(), 0, "nothing left for the sweep to look at");
    // and it still reads and writes, by itself
    assert_eq!(w.get_block(5, 300, 5), STONE);
    assert_eq!(w.get_block(5, -50, 5), STONE, "the deep stub is stone");
    assert_eq!(w.get_block(5, -129, 5), 0, "below the bounds");
}

#[test]
fn descending_wakes_the_deep_band_and_leaving_puts_it_to_sleep_with_its_entities_and_ticks() {
    let mut w = tall_world();
    w.set_deep_fill(DeepFill::Stone);
    w.players = vec![(8.5, 20.0, 8.5)];
    w.band_sweep();
    assert_eq!(status(&w, Band::Deep), BandStatus::Awake);
    assert_eq!(w.band_status(1, 1, Band::Deep), BandStatus::Awake, "the neighbours within the distance too");
    assert_eq!(status(&w, Band::High), BandStatus::Stored, "the player is far below the high band");
    // something lives in the deep band, and a tick waits there
    w.set_block_with_metadata(8, -40, 8, 0, 0, 2);
    let id = w.add_entity_id(Entity::XpOrb(XpOrbEntity::new(8.5, -40.0, 8.5, 3, 0))).expect("added");
    let scheduled_at = w.time;
    w.schedule_tick(5, -60, 5, STONE, 40, 0);
    assert_eq!(w.scheduled_ticks().count(), 1);
    assert_eq!(orbs(&w).len(), 1);

    // the player climbs out: still awake inside the grace, asleep after it
    w.players = vec![(8.5, 100.0, 8.5)];
    sweep_for(&mut w, 50);
    assert_eq!(status(&w, Band::Deep), BandStatus::Awake);
    sweep_for(&mut w, 100);
    assert_eq!(status(&w, Band::Deep), BandStatus::Parsed);
    w.tick_entities();
    assert!(!w.entity_map.contains_key(&id) && orbs(&w).is_empty(), "the orb is dormant: not in the world");
    assert_eq!(w.scheduled_ticks().count(), 0, "the tick is dormant: not pending");
    let m = w.chunk(0, 0).unwrap().ext.as_ref().unwrap().meta(Band::Deep);
    assert_eq!((m.dormant_entities.len(), m.dormant_ticks.len()), (1, 1));
    let frozen = i64::from(m.dormant_ticks[0].delay);
    assert_eq!(frozen, scheduled_at + 40 - w.time, "the delay is what was left when it went to sleep");

    // ... and out of memory after another while; the changed cell and the dormant content are in the blob
    sweep_for(&mut w, 200);
    assert_eq!(status(&w, Band::Deep), BandStatus::Stored);
    assert!(w.chunk(0, 0).unwrap().ext.as_ref().unwrap().is_pending(Band::Deep));

    // back down: parsed, woken, the orb is made again and the tick pending with the frozen delay
    w.players = vec![(8.5, 20.0, 8.5)];
    w.band_sweep();
    assert_eq!(status(&w, Band::Deep), BandStatus::Awake);
    assert_eq!(w.get_block(8, -40, 8), 0, "the dug cell stayed dug");
    assert_eq!(w.get_block(8, -41, 8), STONE);
    let o = orbs(&w);
    assert_eq!(o.len(), 1, "one orb");
    assert!((o[0].1 - -40.0).abs() < 1.0, "{o:?}");
    let t = w.scheduled_ticks().copied().collect::<Vec<_>>();
    assert_eq!(t.len(), 1);
    assert_eq!((t[0].x, t[0].y, t[0].z), (5, -60, 5));
    assert_eq!(t[0].time - w.time, frozen);
}

#[test]
fn rising_wakes_the_high_band_by_height_and_horizontal_distance() {
    let mut w = tall_world();
    w.set_band_config(BandLoadConfig { high_distance: 0, ..BandLoadConfig::default() });
    for (x, z) in [(5, 5), (21, 5)] {
        w.set_block_with_metadata(x, 300, z, STONE, 0, 2);
    }
    w.players = vec![(8.5, 120.0, 8.5)];
    sweep_for(&mut w, 500);
    assert_ne!(status(&w, Band::High), BandStatus::Awake, "far below the high band");
    w.players = vec![(8.5, 210.0, 8.5)];
    w.band_sweep();
    assert_eq!(status(&w, Band::High), BandStatus::Awake);
    assert_ne!(w.band_status(1, 0, Band::High), BandStatus::Awake, "the next chunk is outside the distance");
    // a ticket wakes the other one for a while
    w.add_band_ticket(1, 0, Band::High, 30);
    w.band_sweep();
    assert_eq!(w.band_status(1, 0, Band::High), BandStatus::Awake);
    w.players.clear();
    sweep_for(&mut w, 500);
    sweep_for(&mut w, 500);
    assert_eq!(status(&w, Band::High), BandStatus::Stored);
    assert_eq!(w.band_status(1, 0, Band::High), BandStatus::Stored);
    assert_eq!(w.get_block(5, 300, 5), STONE);
    assert_eq!(w.get_block(21, 300, 5), STONE);
}

#[test]
fn an_entity_that_wanders_into_a_sleeping_band_is_parked_not_ticked() {
    let mut w = tall_world();
    w.players = vec![(8.5, 70.0, 8.5)];
    // a ground orb at y 70 falls through a hole into the deep band (air there)
    let id = w.add_entity_id(Entity::XpOrb(XpOrbEntity::new(8.5, 70.0, 8.5, 3, 0))).expect("added");
    w.entity_map.get_mut(&id).unwrap().base_mut().y = -30.5;
    sweep_for(&mut w, 1);
    w.tick_entities();
    assert!(orbs(&w).is_empty(), "parked in the band that is not awake");
    assert_eq!(w.band_load_stats().3, 1);
    // the player comes down: the orb is back
    w.players = vec![(8.5, 10.0, 8.5)];
    sweep_for(&mut w, 1);
    assert_eq!(orbs(&w).len(), 1);
}

#[test]
fn dormant_entities_and_ticks_survive_a_save_and_reload() {
    let dir = std::env::temp_dir().join(format!("mc-wg-d4-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    {
        let mut w = tall_world();
        w.players = vec![(8.5, 20.0, 8.5)];
        w.band_sweep();
        w.add_entity_id(Entity::XpOrb(XpOrbEntity::new(8.5, -40.0, 8.5, 3, 0))).unwrap();
        w.schedule_tick(5, -60, 5, STONE, 40, 0);
        w.set_block_with_metadata(5, 300, 5, STONE, 0, 2);
        w.schedule_tick(5, 301, 5, STONE, 9, 0);
        // saved while awake: both the entity and the ticks go into the bands' blobs, not into the vanilla-shaped lists
        w.storage = Some(RegionStorage::new(&dir));
        w.save_all_chunks().unwrap();
        let level = RegionStorage::new(&dir).read(0, 0).unwrap().get_compound("Level").unwrap().clone();
        assert!(level.get_list("Entities").unwrap().elements.is_empty(), "the orb is the deep band's");
        assert!(level.get_list("TileTicks").is_none_or(|l| l.elements.is_empty()), "so are the ticks");
        assert!(level.contains("MCRS.Deep") && level.contains("MCRS.High"));
    }
    let mut w = World::new(true);
    w.set_bounds(WorldBounds::TALL);
    w.storage = Some(RegionStorage::new(&dir));
    w.load_chunk(0, 0);
    assert_eq!(status(&w, Band::Deep), BandStatus::Stored);
    assert!(orbs(&w).is_empty() && w.scheduled_ticks().count() == 0, "nothing is ticking: the bands are asleep on disk");
    // a player next to them: awake with the orb and both ticks
    w.players = vec![(8.5, 20.0, 8.5)];
    w.band_sweep();
    assert_eq!(orbs(&w).len(), 1);
    assert_eq!(w.scheduled_ticks().count(), 1);
    w.players = vec![(8.5, 230.0, 8.5)];
    w.band_sweep();
    assert_eq!(w.scheduled_ticks().count(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sky_light_follows_the_global_heights_even_with_the_high_band_out_of_memory() {
    let mut w = tall_world();
    assert_eq!(w.get_light(LightType::Sky, 8, 200, 8), 15);
    // a floating block at y 300 shades the column below it (and the core band's light shows it)
    assert!(w.set_block_with_metadata(8, 300, 8, STONE, 0, 2));
    assert_eq!(w.get_height(8, 8), 301);
    for y in [64, 100, 200, 255, 256, 299] {
        assert_eq!(w.get_light(LightType::Sky, 8, y, 8), 14, "y {y}: lit from the sides only");
    }
    assert_eq!(w.get_light(LightType::Sky, 8, 301, 8), 15, "above it the sky is open");
    assert_eq!(w.get_light(LightType::Sky, 9, 200, 8), 15);
    // the high band leaves memory: the core light does not change, the band is read as its approximation
    assert!(w.evict_band(0, 0, Band::High));
    assert_eq!(status(&w, Band::High), BandStatus::Stored);
    assert_eq!(w.get_light(LightType::Sky, 8, 200, 8), 14);
    assert_eq!(w.get_light(LightType::Sky, 8, 400, 8), 15, "open sky");
    // ... and when it loads again, the band's light is made from the heights and the sides
    assert_eq!(w.get_block(8, 300, 8), STONE);
    assert_eq!(status(&w, Band::High), BandStatus::Parsed);
    for y in [256, 280, 299] {
        assert_eq!(w.get_light(LightType::Sky, 8, y, 8), 14, "y {y} after the load");
    }
    assert_eq!(w.get_light(LightType::Sky, 8, 301, 8), 15);
    // the block goes: the column is open again, in both bands
    assert!(w.set_block_with_metadata(8, 300, 8, 0, 0, 2));
    assert_eq!(w.get_height(8, 8), 64);
    for y in [64, 100, 255, 256, 299, 300] {
        assert_eq!(w.get_light(LightType::Sky, 8, y, 8), 15, "y {y} reopened");
    }
}

#[test]
fn block_light_crosses_the_band_edges_before_and_after_a_load() {
    let mut w = tall_world();
    // a torch in the high band lights the core band under it
    // (WG-D3: the torch hangs on a wall block, or its added callback breaks it)
    assert!(w.set_block_with_metadata(7, 258, 8, STONE, 0, 2));
    assert!(w.set_block_with_metadata(8, 258, 8, TORCH, 1, 2));
    assert_eq!(w.get_light(LightType::Block, 8, 258, 8), 14);
    assert_eq!(w.get_light(LightType::Block, 8, 256, 8), 12);
    assert_eq!(w.get_light(LightType::Block, 8, 255, 8), 11, "across the edge");
    assert_eq!(w.get_light(LightType::Block, 8, 250, 8), 6);
    assert_eq!(w.get_light(LightType::Block, 8, 243, 8), 0);
    // the band leaves memory and comes back: the same light (computed on load, the core cells keep theirs)
    assert!(w.evict_band(0, 0, Band::High));
    assert_eq!(w.get_light(LightType::Block, 8, 255, 8), 11);
    assert_eq!(w.get_block(8, 258, 8), TORCH);
    assert_eq!(w.get_light(LightType::Block, 8, 258, 8), 14);
    assert_eq!(w.get_light(LightType::Block, 8, 256, 8), 12);
    // the torch goes: the light goes from both bands
    assert!(w.set_block_with_metadata(8, 258, 8, 0, 0, 2));
    for y in [250, 255, 256, 258] {
        assert_eq!(w.get_light(LightType::Block, 8, y, 8), 0, "y {y}");
    }

    // a torch in the core band next to the top lights an air section above it that was not in memory at all
    assert!(w.set_block_with_metadata(8, 252, 8, STONE, 0, 2));
    assert!(w.set_block_with_metadata(8, 253, 8, TORCH, 5, 2));
    assert_eq!(w.get_light(LightType::Block, 8, 253, 8), 14);
    assert_eq!(w.get_light(LightType::Block, 8, 255, 8), 12);
    assert_eq!(w.get_light(LightType::Block, 8, 256, 8), 11, "across the edge, upwards");
    assert_eq!(w.get_light(LightType::Block, 8, 260, 8), 7);
    assert!(w.evict_band(0, 0, Band::High));
    assert_eq!(w.get_light(LightType::Block, 8, 256, 8), 0, "the approximation of a band that is not in memory");
    w.get_block(8, 256, 8);
    assert_eq!(w.get_light(LightType::Block, 8, 256, 8), 11, "pulled from the core band when the band loaded");
    assert_eq!(w.get_light(LightType::Block, 8, 260, 8), 7);
    assert_eq!(w.get_light(LightType::Block, 12, 256, 12), 3, "sideways too");
    assert!(w.set_block_with_metadata(8, 253, 8, 0, 0, 2));
    assert_eq!(w.get_light(LightType::Block, 8, 256, 8), 0, "and the light leaves the band with the torch");

    // a torch in a shaft that runs from the deep band up through the edge into the core band
    w.set_deep_fill(DeepFill::Stone);
    for y in -10..=3 {
        assert!(w.set_block_with_metadata(8, y, 8, 0, 0, 2), "y {y}");
    }
    assert!(w.set_block_with_metadata(8, -10, 8, TORCH, 5, 2));
    for (y, light) in [(-10, 14), (-5, 9), (-1, 5), (0, 4), (3, 1), (4, 0)] {
        assert_eq!(w.get_light(LightType::Block, 8, y, 8), light, "y {y}");
    }
    assert!(w.evict_band(0, 0, Band::Deep));
    assert_eq!(w.get_light(LightType::Block, 8, -5, 8), 0, "not in memory");
    assert_eq!(w.get_light(LightType::Block, 8, 0, 8), 4, "the core band keeps its light");
    assert_eq!(w.get_block(8, -10, 8), TORCH);
    for (y, light) in [(-10, 14), (-5, 9), (-1, 5), (0, 4), (3, 1)] {
        assert_eq!(w.get_light(LightType::Block, 8, y, 8), light, "y {y} after the load");
    }
    assert!(w.set_block_with_metadata(8, -10, 8, 0, 0, 2));
    for y in [-10, -1, 0, 3] {
        assert_eq!(w.get_light(LightType::Block, 8, y, 8), 0, "y {y} after the torch went");
    }
}

#[test]
fn a_band_write_tells_its_neighbours() {
    let mut w = tall_world();
    // a wall torch on a block in the high band: when the block goes, the torch comes off, as it does in the core band
    assert!(w.set_block_with_metadata(8, 300, 8, STONE, 0, 2));
    assert!(w.set_block_with_metadata(9, 300, 8, TORCH, 1, 2));
    assert_eq!(w.get_block(9, 300, 8), TORCH);
    assert!(w.set_block_with_metadata(8, 300, 8, 0, 0, 3));
    assert_eq!(w.get_block(9, 300, 8), 0, "the torch lost its wall");
    // a metadata change with flag 1 tells them too (a torch on a block that stays: nothing happens)
    assert!(w.set_block_with_metadata(8, 300, 8, STONE, 0, 3));
    assert!(w.set_block_with_metadata(9, 300, 8, TORCH, 1, 2));
    assert!(w.set_block_metadata(8, 300, 8, 1, 3));
    assert_eq!(w.get_block(9, 300, 8), TORCH);
}

#[test]
fn a_tick_for_a_band_that_is_not_awake_waits_with_the_band() {
    let mut w = tall_world();
    w.set_block_with_metadata(5, 300, 5, STONE, 0, 2);
    w.schedule_tick(5, 300, 5, STONE, 3, 0);
    assert_eq!(w.scheduled_ticks().count(), 0, "kept in the band");
    assert_eq!(w.chunk(0, 0).unwrap().ext.as_ref().unwrap().meta(Band::High).dormant_ticks.len(), 1);
    w.add_band_ticket(0, 0, Band::High, 100);
    w.band_sweep();
    assert_eq!(w.scheduled_ticks().count(), 1, "pending once the band is awake");
}

#[test]
fn a_world_with_vanilla_bounds_has_no_bands_to_load() {
    let mut w = World::new(true);
    w.insert_chunk(flat_chunk(0, 0));
    w.players = vec![(8.5, 20.0, 8.5)];
    w.band_sweep();
    assert_eq!(w.band_status(0, 0, Band::Deep), BandStatus::None);
    assert_eq!(w.band_watch_len(), 0);
    assert_eq!(w.band_load_stats(), (0, 0, 0, 0));
    // the light above the core band is the clamped one, as ever
    for y in [255, 256, 400, -5, 0] {
        let clamped = y.clamp(0, 255);
        assert_eq!(w.get_light(LightType::Sky, 8, y, 8), w.get_light(LightType::Sky, 8, clamped, 8));
    }
}

#[test]
fn block_entities_of_a_sleeping_band_do_not_tick_and_come_back_with_it() {
    let mut w = tall_world();
    assert!(w.set_block_with_metadata(2, 300, 2, 54, 0, 2));
    assert!(w.get_block_entity(2, 300, 2).is_some(), "a chest high up has its block entity");
    assert!(!w.be_list.contains(&(2, 300, 2)), "the band is not awake: it is not in the ticking list");
    w.add_band_ticket(0, 0, Band::High, 50);
    w.band_sweep();
    assert!(w.be_list.contains(&(2, 300, 2)), "woken with the band");
    sweep_for(&mut w, 300);
    assert_eq!(status(&w, Band::High), BandStatus::Parsed);
    assert!(!w.be_list.contains(&(2, 300, 2)), "asleep again");
    sweep_for(&mut w, 300);
    assert_eq!(status(&w, Band::High), BandStatus::Stored);
    assert!(w.chunk(0, 0).unwrap().block_entities.iter().next().is_none(), "in the blob, not in memory");
    assert!(w.get_block_entity(2, 300, 2).is_some(), "back with the band");
}

/// Perf: a tall world where nobody leaves the core band against the same scene with vanilla bounds, the same server ticks (interleaved rounds).
/// `cargo test -p mc-core --release --test wg_d4_bands band_tick_cost -- --ignored --nocapture`
#[test]
#[ignore]
fn band_tick_cost_in_a_tall_world_nobody_leaves_the_core_band() {
    fn scene(bounds: WorldBounds) -> World {
        let mut w = World::new(true);
        w.set_bounds(bounds);
        for cx in -9..=9 {
            for cz in -9..=9 {
                w.insert_chunk(flat_chunk(cx, cz));
            }
        }
        w.players = vec![(8.5, 64.0, 8.5)];
        w
    }
    let mut worlds = [scene(WorldBounds::VANILLA), scene(WorldBounds::TALL)];
    let mut total = [std::time::Duration::ZERO; 2];
    for round in 0..6 {
        for (i, w) in worlds.iter_mut().enumerate() {
            let t = std::time::Instant::now();
            for _ in 0..300 {
                w.tick_server();
            }
            if round > 0 {
                total[i] += t.elapsed();
            }
        }
    }
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0 / 1500.0;
    println!("tick_server: vanilla bounds {:.4} ms, tall bounds {:.4} ms per tick ({:+.2} %)", ms(total[0]), ms(total[1]), (ms(total[1]) / ms(total[0]) - 1.0) * 100.0);
    println!("bands in memory after the run: {} watched columns", worlds[1].band_watch_len());
    // the sweep alone
    let w = &mut worlds[1];
    let t = std::time::Instant::now();
    for _ in 0..100_000 {
        w.band_sweep();
    }
    println!("band_sweep, nobody near a band: {:.0} ns", t.elapsed().as_nanos() as f64 / 100_000.0);
}

/// (population recurses deeply)
fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// Mountains that reach well above y 255, generated, populated, then unloaded by the sweep and loaded again: the same blocks and heights, and
/// the light of the loaded band is a fixed point of the light rules.
#[test]
fn a_generated_tall_world_unloads_and_reloads_its_high_band_unchanged() {
    use mc_core::biome_layer::WorldGeneratorType;
    use mc_core::overworld::OverworldGenerator;
    use mc_core::world::ChunkSource;
    use std::sync::Arc;
    const SEED: i64 = 43;
    big(|| {
        let cfg = Arc::new(mc_worldgen_config::preset("tall-mountains-classic").unwrap().gen);
        let mut g = OverworldGenerator::with_config(SEED, cfg.clone());
        g.set_top(512);
        let h = g.column_height();
        let (mut pcx, mut pcz) = (0, 0);
        'scan: for cx in -8..8 {
            for cz in -8..8 {
                let raw = g.generate(cx, cz);
                if raw.blocks.chunks(h).any(|col| col.iter().rposition(|&b| b != 0).unwrap_or(0) > 300) {
                    (pcx, pcz) = (cx, cz);
                    break 'scan;
                }
            }
        }
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, cfg)));
        w.set_bounds(WorldBounds { min_y: 0, max_y: 512 });
        w.seed_unpinned(SEED);
        for cx in pcx - 2..=pcx + 2 {
            for cz in pcz - 2..=pcz + 2 {
                w.load_chunk(cx, cz);
            }
        }
        let snapshot = |w: &mut World| -> (Vec<i32>, Vec<i32>) {
            let mut blocks = Vec::new();
            for y in (250..512).step_by(3) {
                for x in 0..16 {
                    for z in 0..16 {
                        blocks.push(w.get_block(pcx * 16 + x, y, pcz * 16 + z));
                    }
                }
            }
            (blocks, w.chunk(pcx, pcz).unwrap().height_map.clone())
        };
        let before = snapshot(&mut w);
        assert!(before.0.iter().any(|&b| b != 0) && before.1.iter().any(|&h| h > 300));
        // nobody is near: every high band goes out of memory
        w.time += 1000;
        w.band_sweep();
        w.time += 1000;
        w.band_sweep();
        assert_eq!(w.band_status(pcx, pcz, Band::High), BandStatus::Stored);
        assert_eq!(w.band_watch_len(), 0);
        assert!(w.band_load_stats().2 > 0);
        // reading it loads it again
        assert_eq!(snapshot(&mut w), before);
        assert_eq!(w.band_status(pcx, pcz, Band::High), BandStatus::Parsed);
        // all the neighbours' bands too, then every cell of the middle column is lit by the rules
        for cx in pcx - 1..=pcx + 1 {
            for cz in pcz - 1..=pcz + 1 {
                w.get_block(cx * 16 + 8, 300, cz * 16 + 8);
                w.get_block(cx * 16 + 8, 400, cz * 16 + 8);
            }
        }
        let bad = w.band_light_violations(pcx, pcz, 256, 511);
        assert!(bad.is_empty(), "{} cells of the high band are not lit by the rules, first {:?}", bad.len(), &bad[..bad.len().min(6)]);
    });
}

/// A tiny deterministic generator (the tests need no more).
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n
    }
}

/// Random edits across both band edges and the middle of the core band, with the bands leaving and coming back in between: after every edit the
/// light of the middle column is a fixed point of the light rules (every cell is what its block and its neighbours make it).
#[test]
fn light_stays_consistent_under_random_edits_across_the_band_edges() {
    const GLASS: i32 = 20;
    const GLOWSTONE: i32 = 89;
    let mut w = tall_world();
    w.set_deep_fill(DeepFill::Stone);
    // all bands in memory, so no cell reads an approximation
    for cx in -1..=1 {
        for cz in -1..=1 {
            for band in Band::ALL {
                w.get_block(cx * 16 + 8, if band == Band::Deep { -5 } else { 300 }, cz * 16 + 8);
            }
        }
    }
    let rows: Vec<i32> = (-24..=-1).chain(0..=20).chain(236..=255).chain(256..=290).collect();
    let mut rng = Lcg(0x5EED);
    let mut placed = 0;
    for step in 0..600 {
        if step % 97 == 96 {
            // a band leaves and comes back
            let band = if rng.next(2) == 0 { Band::Deep } else { Band::High };
            assert!(w.evict_band(0, 0, band));
            w.get_block(8, if band == Band::Deep { -5 } else { 300 }, 8);
        }
        let (x, z) = (4 + rng.next(9) as i32, 4 + rng.next(9) as i32);
        let y = rows[rng.next(rows.len() as u64) as usize];
        let id = [0, 0, 1, 1, GLASS, GLOWSTONE, TORCH][rng.next(7) as usize];
        if id == TORCH && (0..256).contains(&y) {
            continue;
        }
        w.set_block_with_metadata(x, y, z, id, 0, 2);
        let bad = w.band_light_violations(0, 0, -30, 300);
        assert!(bad.is_empty(), "step {step}: set ({x},{y},{z}) to {id}: {} cells wrong, first {:?}", bad.len(), &bad[..bad.len().min(6)]);
        if w.get_block(x, y, z) == id && id != 0 {
            placed += 1;
        }
    }
    assert!(placed > 100, "the edits really happened ({placed})");
    // the check can fail: a wrong light value is found
    let y = (256..=290).find(|&y| w.get_block(8, y, 8) == 0).unwrap();
    let cur = w.get_light(LightType::Block, 8, y, 8);
    w.set_light(LightType::Block, 8, y, 8, (cur + 5).min(15) - if cur >= 10 { 10 } else { 0 });
    assert!(!w.band_light_violations(0, 0, -30, 300).is_empty());
}
