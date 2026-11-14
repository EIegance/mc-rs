//! SPAWN-SONAR SN-1 / SN-2 in the core: the scan equals the spawner's own tests, the binning and the pockets, the recipe, the block's fuel and pings, its block entity.

use super::*;
use crate::block_entity::BlockEntity;
use crate::chunk::Chunk;
use crate::entity::{Entity, PlayerEntity};
use crate::world::mining::BlockUse;
use std::collections::BTreeMap;

/// A stone plateau (y 0..=63) over 3 x 3 chunks and a survival player at (8.5, 64, 8.5).
fn plateau() -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            let mut c = Chunk::from_blocks(&blocks, cx, cz, true);
            // the air above the plateau is real sections (a generated chunk has them to the top), so the light engine finds the sky there
            for i in 4..16 {
                c.sections[i] = Some(Box::new(crate::chunk::Section::new(i as i32 * 16, true)));
            }
            // the light a generated chunk has: the sky above the heights, none inside the stone
            c.populate_height_map(true);
            for s in c.sections.iter_mut().take(4).flatten() {
                for x in 0..16 {
                    for y in 0..16 {
                        for z in 0..16 {
                            s.set_sky_light(x, y, z, 0);
                        }
                    }
                }
            }
            w.insert_chunk(c);
        }
    }
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

fn carve(w: &mut World, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32) {
    for x in x0..=x1 {
        for y in y0..=y1 {
            for z in z0..=z1 {
                w.set_block_with_metadata(x, y, z, 0, 0, 3);
            }
        }
    }
}

fn scan_chunk0(w: &mut World, center: (i32, i32, i32)) -> Vec<SonarCell> {
    let mut out = Vec::new();
    scan_column(w, 0, 0, center, RADIUS, &mut out);
    out
}

fn dropped(w: &World) -> Vec<(i32, i32, i32)> {
    let mut v: Vec<_> = w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some((i.stack.id, i.stack.size, i.stack.metadata)) } else { None }).collect();
    v.sort();
    v
}

fn fuel_of(w: &mut World, x: i32, y: i32, z: i32) -> (i32, i32) {
    match w.get_block_entity(x, y, z) {
        Some(BlockEntity::Sonar(s)) => (s.fuel.as_ref().map_or(0, |f| f.size), s.burn),
        other => panic!("not a sonar: {other:?}"),
    }
}

fn place_sonar(w: &mut World, x: i32, y: i32, z: i32, dust: i32) {
    w.set_block_with_metadata(x, y, z, SONAR, 0, 3);
    if let Some(BlockEntity::Sonar(s)) = w.get_block_entity(x, y, z) {
        s.load(dust, dust);
    } else {
        panic!("a Sonar has its block entity");
    }
}

// ---------------------------------------------------------------------------------------------------------------- the scan

#[test]
fn a_sealed_cave_shows_its_floor_with_full_weight_and_the_surface_nothing() {
    let (mut w, _) = plateau();
    carve(&mut w, 4, 20, 4, 6, 22, 6);
    let cells = scan_chunk0(&mut w, (5, 21, 5));
    let mut want: Vec<(i32, i32, i32)> = (4..=6).flat_map(|x| (4..=6).map(move |z| (x, 20, z))).collect();
    let mut got: Vec<(i32, i32, i32)> = cells.iter().map(|c| (c.x, c.y, c.z)).collect();
    want.sort();
    got.sort();
    assert_eq!(got, want, "the nine floor cells only (the open top of the plateau has sky light)");
    assert!(cells.iter().all(|c| c.eighths == 8), "no light: weight 1.0");
}

#[test]
fn the_sphere_limits_the_scan() {
    let (mut w, _) = plateau();
    carve(&mut w, 4, 20, 4, 6, 22, 6);
    let mut out = Vec::new();
    scan_column(&mut w, 0, 0, (5, 21, 5 + 40), 30, &mut out);
    assert!(out.is_empty(), "40 blocks away is outside a radius of 30");
    scan_column(&mut w, 0, 0, (5, 21, 5 + 40), 45, &mut out);
    assert_eq!(out.len(), 9);
    // vertically: the floor is 20 below the centre at y 40
    let mut out = Vec::new();
    scan_column(&mut w, 0, 0, (5, 60, 5), 15, &mut out);
    assert!(out.is_empty(), "40 blocks below: {out:?}");
}

/// Every cell of the box: the scan's answer is the definition's (`cell_weight`).
fn assert_scan_equals_definition(w: &mut World, y_lo: i32, y_hi: i32) {
    let cells = scan_chunk0(w, (8, 21, 8));
    let by_pos: BTreeMap<(i32, i32, i32), u8> = cells.iter().map(|c| ((c.x, c.y, c.z), c.eighths)).collect();
    assert_eq!(by_pos.len(), cells.len(), "no cell twice");
    for x in 0..16 {
        for y in y_lo..=y_hi {
            for z in 0..16 {
                assert_eq!(by_pos.get(&(x, y, z)).copied(), cell_weight(w, x, y, z), "cell ({x},{y},{z})");
            }
        }
    }
}

/// A cave with every floor and feet kind the spawner's tests tell apart, and a torch.
fn feature_cave() -> World {
    let (mut w, _) = plateau();
    carve(&mut w, 2, 20, 2, 12, 23, 12);
    // the floor is y 19: odd floors
    w.set_block_with_metadata(4, 20, 4, 9, 0, 3); // water at the feet
    w.set_block_with_metadata(8, 19, 4, 44, 0, 3); // a bottom slab: no solid top
    w.set_block_with_metadata(10, 19, 4, 44, 8, 3); // a top slab: a solid top
    w.set_block_with_metadata(4, 19, 8, 53, 0, 3); // stairs, upright
    w.set_block_with_metadata(6, 19, 8, 53, 4, 3); // stairs, upside down
    w.set_block_with_metadata(8, 20, 8, 78, 0, 3); // a thin snow layer at the feet
    w.set_block_with_metadata(10, 19, 8, 78, 7, 3); // a full snow layer as a floor
    w.set_block_with_metadata(3, 19, 10, 7, 0, 3); // bedrock below
    w.set_block_with_metadata(5, 21, 5, 1, 0, 3); // a block over a cell: the head is solid
    w.set_block_with_metadata(11, 20, 11, 50, 5, 3); // a torch on the floor
    w
}

#[test]
fn the_scan_equals_the_spawners_tests_on_a_cave_with_slabs_stairs_liquids_bedrock_and_a_torch() {
    for limit in [7, 4, 0] {
        let mut w = feature_cave();
        w.monster_spawn_block_light_limit = limit;
        assert_scan_equals_definition(&mut w, 17, 25);
        let cells = scan_chunk0(&mut w, (8, 21, 8));
        assert!(limit < 7 || !cells.is_empty());
        assert!(cells.iter().all(|c| i32::from(c.eighths) >= 8 - limit.min(7)), "limit {limit}: a cell with light above the limit is not shown");
    }
    let mut w = feature_cave();
    let cells = scan_chunk0(&mut w, (8, 21, 8));
    let at = |x: i32, y: i32, z: i32| cells.iter().find(|c| (c.x, c.y, c.z) == (x, y, z)).map(|c| c.eighths);
    assert_eq!(at(4, 20, 4), None, "water");
    assert_eq!(at(8, 20, 4), None, "a bottom slab is no floor");
    assert!(at(10, 20, 4).is_some(), "a top slab is");
    assert_eq!(at(4, 20, 8), None, "upright stairs");
    assert!(at(6, 20, 8).is_some(), "upside-down stairs");
    assert_eq!(at(3, 20, 10), None, "bedrock");
    assert_eq!(at(5, 20, 5), None, "a solid head");
    // the torch (block light 14 at its cell, 1 less per block): bright cells are not spawnable, the weight follows the light
    assert_eq!(at(11, 20, 11), None, "the torch's own cell is bright");
    // every shown cell's weight follows its light (the torch lights the cave), and some are dimmer than 8
    for c in &cells {
        let l = w.get_raw_block_light(c.x, c.y, c.z);
        assert_eq!(i32::from(c.eighths), 8 - l, "cell ({},{},{})", c.x, c.y, c.z);
    }
    assert!(cells.iter().any(|c| c.eighths < 8), "a lit cell with a weight below 8");
}

#[test]
fn lava_at_the_feet_is_not_a_spawn_space_and_lights_the_cave() {
    let (mut w, _) = plateau();
    carve(&mut w, 4, 20, 4, 6, 22, 6);
    w.set_block_with_metadata(5, 20, 5, 11, 0, 3);
    let cells = scan_chunk0(&mut w, (5, 21, 5));
    assert!(cells.iter().all(|c| (c.x, c.y, c.z) != (5, 20, 5)));
    assert_eq!(cell_weight(&mut w, 5, 20, 5), None);
    // the lava lights the other floor cells beyond the light limit: nothing is shown
    assert!(cells.is_empty(), "{cells:?}");
}

#[test]
fn a_chunk_without_its_neighbours_is_not_scanned() {
    let (mut w, _) = plateau();
    assert!(can_scan(&w, 0, 0));
    assert!(!can_scan(&w, 1, 1), "the ring of the loaded area: its neighbours are missing");
    assert!(!can_scan(&w, 5, 5), "unloaded");
    // nothing was loaded by asking
    assert_eq!(w.get_block(8, 30, 8), 1);
}

#[test]
fn the_chunk_order_is_nearest_first_deterministic_and_inside_the_sphere() {
    let a = chunk_order((5, 40, 5), 128);
    assert_eq!(a, chunk_order((5, 40, 5), 128));
    assert_eq!(a[0], (0, 0), "the centre's column first");
    assert!(a.len() > 180 && a.len() < 280, "{}", a.len());
    // by the distance of the centre of the column, ties by (cx, cz)
    let d = |&(cx, cz): &(i32, i32)| i64::from(cx * 16 + 8 - 5).pow(2) + i64::from(cz * 16 + 8 - 5).pow(2);
    assert!(a.windows(2).all(|p| (d(&p[0]), p[0]) <= (d(&p[1]), p[1])));
    // every column meets the sphere, and no column that meets it is missing
    let set: std::collections::HashSet<_> = a.iter().copied().collect();
    for cx in -20..20 {
        for cz in -20..20 {
            let nx = 5i32.clamp(cx * 16, cx * 16 + 15);
            let nz = 5i32.clamp(cz * 16, cz * 16 + 15);
            let inside = (nx - 5).pow(2) + (nz - 5).pow(2) <= 128 * 128;
            assert_eq!(set.contains(&(cx, cz)), inside, "({cx},{cz})");
        }
    }
    assert_eq!(chunk_order((0, 0, 0), 0), vec![(0, 0)]);
}

// ---------------------------------------------------------------------------------------------------------------- bins and pockets

fn cell(x: i32, y: i32, z: i32, e: u8) -> SonarCell {
    SonarCell { x, y, z, eighths: e }
}

#[test]
fn cells_are_binned_with_weight_centroid_and_the_inner_flag() {
    // the centre is (0, 0, 0): a 4x4x4 bin at (3, 0, 0) holds x 12..15
    let cells = [cell(12, 0, 0, 8), cell(13, 0, 0, 4), cell(15, 3, 3, 8), cell(-1, 0, 0, 8), cell(100, 0, 0, 1)];
    let bins = bin_cells(&cells, (0, 0, 0), 4);
    assert_eq!(bins.len(), 3);
    let b = bins.iter().find(|b| (b.bx, b.by, b.bz) == (3, 0, 0)).unwrap();
    assert_eq!((b.eighths, b.cells), (20, 3));
    assert_eq!(b.centroid, (1, 1, 1));
    assert!(b.inner, "(12, 0, 0) is within 24 of the centre");
}

#[test]
fn a_bin_within_24_blocks_is_inner() {
    let bins = bin_cells(&[cell(10, 0, 0, 8), cell(30, 0, 0, 8), cell(-24, 0, 0, 8), cell(-25, 0, 0, 8)], (0, 0, 0), 4);
    let inner = |bx: i8| bins.iter().find(|b| b.bx == bx).unwrap().inner;
    assert!(inner(2), "10 blocks");
    assert!(!inner(7), "30 blocks");
    assert!(inner(-6), "24 blocks exactly");
    assert!(!inner(-7), "25 blocks");
}

#[test]
fn a_ping_with_too_many_bins_is_cut_again_at_the_coarse_edge() {
    let mut cells = Vec::new();
    for i in 0..20 {
        for j in 0..20 {
            for k in 0..16 {
                cells.push(cell(i * 4, j * 4, k * 4, 8));
            }
        }
    }
    assert_eq!(bin_cells(&cells, (0, 0, 0), 4).len(), 6400);
    let (bins, edge) = bin_for_ping(&cells, (0, 0, 0));
    assert_eq!(edge, BIN_COARSE);
    assert!(bins.len() <= MAX_BINS && !bins.is_empty());
    let (bins, edge) = bin_for_ping(&cells[..100], (0, 0, 0));
    assert_eq!((edge, bins.len()), (BIN, 100));
    assert_eq!(bin_for_ping(&[], (0, 0, 0)).0.len(), 0);
}

#[test]
fn touching_bins_are_one_pocket_and_far_ones_are_two() {
    // an L of three bins and a lone bin two bins away (not touching), plus one that touches the lone one
    let cells = [cell(0, 0, 0, 8), cell(4, 0, 0, 8), cell(4, 4, 0, 4), cell(20, 0, 0, 8), cell(20, 0, 4, 8)];
    let mut bins = bin_cells(&cells, (0, 0, 0), 4);
    let w = pockets(&mut bins);
    assert_eq!(w.len(), 2);
    let id = |bx: i8, by: i8, bz: i8| bins.iter().find(|b| (b.bx, b.by, b.bz) == (bx, by, bz)).unwrap().pocket;
    assert_eq!(id(0, 0, 0), id(1, 0, 0));
    assert_eq!(id(1, 0, 0), id(1, 1, 0));
    assert_eq!(id(5, 0, 0), id(5, 0, 1));
    assert_ne!(id(0, 0, 0), id(5, 0, 0));
    let mut sorted = w.clone();
    sorted.sort();
    assert_eq!(sorted, [16, 20], "the pockets' weights in eighths");
    // diagonal bins do not touch
    let mut bins = bin_cells(&[cell(0, 0, 0, 8), cell(4, 4, 0, 8)], (0, 0, 0), 4);
    assert_eq!(pockets(&mut bins).len(), 2);
    assert!(pockets(&mut []).is_empty());
}

// ---------------------------------------------------------------------------------------------------------------- the recipe and the strip routine

fn grid(items: [Option<(i32, i32)>; 9]) -> Vec<Option<ItemStack>> {
    items.iter().map(|c| c.map(|(id, m)| ItemStack::new(id, 1, m))).collect()
}

#[test]
fn the_recipe_is_four_iron_three_redstone_a_note_block_and_a_quartz_and_only_with_the_switch_on() {
    let items = grid(RECIPE_GRID);
    let g = Grid { width: 3, height: 3, items: &items };
    for on in [false, true] {
        scoped(on, || {
            let r = craft(&g);
            assert_eq!(r.map(|s| (s.id, s.size)), on.then_some((SONAR, 1)));
            assert_eq!(crafts(SONAR), on);
            assert_eq!(in_creative(SONAR), on);
            // the same through the crafting table's own entry (the vanilla and the backports' recipes come first)
            let mut slots = items.clone();
            let found = crate::crafting::result_in(3, 3, &mut slots, None);
            assert_eq!(found.map(|s| s.id), on.then_some(SONAR));
        });
    }
    // without the quartz, or with the note block elsewhere, it is nothing
    scoped(true, || {
        let mut no_quartz = RECIPE_GRID;
        no_quartz[4] = None;
        let items = grid(no_quartz);
        assert!(craft(&Grid { width: 3, height: 3, items: &items }).is_none());
        let mut swapped = RECIPE_GRID;
        swapped.swap(1, 7);
        let items = grid(swapped);
        assert!(craft(&Grid { width: 3, height: 3, items: &items }).is_none());
        assert!(craft(&Grid { width: 3, height: 3, items: &vec![None; 9] }).is_none());
    });
}

#[test]
fn the_strip_routine_turns_a_sonar_into_a_note_block_and_leaves_the_rest() {
    assert_eq!(strip_block(SONAR), Some(25));
    assert_eq!(strip_block(1), None);
    assert_eq!(strip_stack(&ItemStack::new(SONAR, 7, 0)).map(|s| (s.id, s.size)), Some((25, 7)));
    assert!(strip_stack(&ItemStack::new(1, 7, 0)).is_none());
}

// ---------------------------------------------------------------------------------------------------------------- the block

#[test]
fn the_block_places_breaks_and_drops_itself_and_its_fuel() {
    scoped(true, || {
        let (mut w, mut p) = plateau();
        w.tick_entities();
        assert!(crate::world::mining::is_placeable_item(SONAR));
        let mut stack = ItemStack::new(SONAR, 2, 0);
        assert!(w.block_item_use_on(&mut p, &mut stack, 12, 63, 12, 1, 0.5, 1.0, 0.5));
        assert_eq!(w.get_block(12, 64, 12), SONAR);
        assert!(matches!(w.get_block_entity(12, 64, 12), Some(BlockEntity::Sonar(_))), "with its block entity");
        assert_eq!(stack.size, 1);
        if let Some(BlockEntity::Sonar(s)) = w.get_block_entity(12, 64, 12) {
            s.load(10, 10);
        }
        w.break_block(12, 64, 12);
        assert_eq!(w.get_block(12, 64, 12), 0);
        let d = dropped(&w);
        assert!(d.contains(&(SONAR, 1, 0)), "{d:?}");
        assert!(d.iter().any(|&(id, n, _)| id == REDSTONE && n > 0), "the fuel falls out: {d:?}");
        let total: i32 = d.iter().filter(|e| e.0 == REDSTONE).map(|e| e.1).sum();
        assert_eq!(total, 10);
        // a block entity that is gone
        assert!(w.get_block_entity(12, 64, 12).is_none());
    });
}

#[test]
fn the_block_entity_round_trips_through_nbt() {
    let mut be = BlockEntity::Sonar(SonarBlockEntity { fuel: Some(ItemStack::new(REDSTONE, 33, 0)), burn: 123, reping: 45 });
    let nbt = be.write_nbt(3, 4, 5);
    let (back, x, y, z) = crate::chunk::block_entity_from_nbt(&nbt).expect("read");
    assert_eq!((x, y, z), (3, 4, 5));
    match back {
        BlockEntity::Sonar(s) => assert_eq!((s.fuel.map(|f| (f.id, f.size)), s.burn, s.reping), (Some((REDSTONE, 33)), 123, 45)),
        other => panic!("{other:?}"),
    }
    let mut empty = BlockEntity::create(SONAR).expect("created with the block");
    let nbt = empty.write_nbt(0, 0, 0);
    match crate::chunk::block_entity_from_nbt(&nbt).expect("read").0 {
        BlockEntity::Sonar(s) => assert!(s.fuel.is_none() && s.burn == 0),
        other => panic!("{other:?}"),
    }
}

#[test]
fn dust_in_hand_loads_the_fuel_and_anything_else_pings() {
    scoped(true, || {
        let (mut w, mut p) = plateau();
        place_sonar(&mut w, 12, 64, 12, 0);
        // empty hand, no fuel: a dull click, no request
        assert_eq!(w.block_use(12, 64, 12, 0, 0.0, Some(&mut p)), BlockUse::Used);
        assert!(w.sonar_requests.is_empty());
        // dust in hand: it goes in (the whole stack up to 64)
        let sel = p.selected_slot as usize;
        p.inventory.items[sel] = Some(ItemStack::new(REDSTONE, 70, 0));
        assert_eq!(w.block_use(12, 64, 12, 0, 0.0, Some(&mut p)), BlockUse::Used);
        assert_eq!(fuel_of(&mut w, 12, 64, 12), (64, 0));
        assert_eq!(p.inventory.items[sel].as_ref().map(|s| s.size), Some(6), "the rest stays in the hand");
        assert!(w.sonar_requests.is_empty(), "loading is not a ping");
        // a stack of another item pings: one dust is burnt
        p.inventory.items[sel] = Some(ItemStack::new(1, 1, 0));
        assert_eq!(w.block_use(12, 64, 12, 0, 0.0, Some(&mut p)), BlockUse::Used);
        assert_eq!(w.sonar_requests, vec![(12, 64, 12)]);
        assert_eq!(fuel_of(&mut w, 12, 64, 12), (63, BURN_TICKS));
        // no cooldown: another right-click pings again at once and burns nothing more
        assert_eq!(w.block_use(12, 64, 12, 0, 0.0, Some(&mut p)), BlockUse::Used);
        assert_eq!(w.sonar_requests.len(), 2);
        assert_eq!(fuel_of(&mut w, 12, 64, 12), (63, BURN_TICKS));
        // a creative player's dust is not used up
        p.abilities.creative_mode = true;
        p.inventory.items[sel] = Some(ItemStack::new(REDSTONE, 5, 0));
        w.block_use(12, 64, 12, 0, 0.0, Some(&mut p));
        assert_eq!(p.inventory.items[sel].as_ref().map(|s| s.size), Some(5));
        assert_eq!(fuel_of(&mut w, 12, 64, 12).0, 64);
    });
}

#[test]
fn a_dust_burns_30_seconds_and_pings_every_8_and_a_powered_sonar_takes_the_next_dust() {
    scoped(true, || {
        let (mut w, _) = plateau();
        place_sonar(&mut w, 12, 64, 12, 2);
        w.sonar_trigger(12, 64, 12);
        assert_eq!((w.sonar_requests.len(), fuel_of(&mut w, 12, 64, 12)), (1, (1, BURN_TICKS)));
        let mut at = Vec::new();
        for t in 1..=BURN_TICKS {
            let before = w.sonar_requests.len();
            w.sonar_tick(12, 64, 12);
            if w.sonar_requests.len() > before {
                at.push(t);
            }
        }
        assert_eq!(at, [160, 320, 480], "every 160 ticks while the dust burns, none when it is used up");
        assert_eq!(fuel_of(&mut w, 12, 64, 12), (1, 0), "burnt out, the second dust waits");
        // unpowered: nothing more happens
        w.sonar_tick(12, 64, 12);
        assert_eq!(w.sonar_requests.len(), 4);
        // powered (metadata bit 0): the next dust is taken and pings
        w.set_block_metadata(12, 64, 12, 1, 4);
        w.sonar_tick(12, 64, 12);
        assert_eq!((w.sonar_requests.len(), fuel_of(&mut w, 12, 64, 12)), (5, (0, BURN_TICKS)));
    });
}

#[test]
fn a_redstone_rising_edge_pings_once_and_not_without_fuel() {
    scoped(true, || {
        let (mut w, _) = plateau();
        place_sonar(&mut w, 12, 64, 12, 3);
        w.set_block_with_metadata(13, 64, 12, 152, 0, 3);
        assert_eq!(w.sonar_requests, vec![(12, 64, 12)], "the power came: one ping");
        assert_eq!(w.get_block_metadata(12, 64, 12) & 1, 1, "the power is remembered");
        // another neighbour changing while it stays powered does not ping again
        w.set_block_with_metadata(12, 65, 12, 1, 0, 3);
        assert_eq!(w.sonar_requests.len(), 1);
        // the power goes, comes again: a second edge pings (no cooldown; the dust still burns, so the fuel is not touched again)
        w.set_block_with_metadata(13, 64, 12, 0, 0, 3);
        assert_eq!(w.get_block_metadata(12, 64, 12) & 1, 0);
        w.set_block_with_metadata(13, 64, 12, 152, 0, 3);
        assert_eq!(w.sonar_requests.len(), 2);
        assert_eq!(fuel_of(&mut w, 12, 64, 12), (2, BURN_TICKS));
        // a sonar without fuel stays quiet
        place_sonar(&mut w, 4, 64, 4, 0);
        w.set_block_with_metadata(5, 64, 4, 152, 0, 3);
        assert_eq!(w.sonar_requests.len(), 2);
    });
}

#[test]
fn with_the_switch_off_a_placed_sonar_is_inert() {
    let (mut w, mut p) = plateau();
    scoped(true, || place_sonar(&mut w, 12, 64, 12, 5));
    scoped(false, || {
        assert_eq!(w.block_use(12, 64, 12, 0, 0.0, Some(&mut p)), BlockUse::Nothing);
        w.sonar_trigger(12, 64, 12);
        w.set_block_with_metadata(13, 64, 12, 152, 0, 3);
        w.sonar_tick(12, 64, 12);
        assert!(w.sonar_requests.is_empty());
        assert_eq!(fuel_of(&mut w, 12, 64, 12), (5, 0), "nothing burns");
    });
}

#[test]
fn a_hopper_above_fills_the_fuel_slot_with_dust_only_and_does_not_take_it_back() {
    scoped(true, || {
        let (mut w, _) = plateau();
        place_sonar(&mut w, 12, 64, 12, 0);
        // a hopper above, pointing down
        w.set_block_with_metadata(12, 65, 12, 154, 0, 3);
        if let Some(BlockEntity::Hopper(h)) = w.get_block_entity(12, 65, 12) {
            h.inventory[0] = Some(ItemStack::new(REDSTONE, 3, 0));
            h.inventory[1] = Some(ItemStack::new(1, 3, 0));
        } else {
            panic!("a hopper entity");
        }
        for _ in 0..60 {
            w.tick_entities();
        }
        let (fuel, _) = fuel_of(&mut w, 12, 64, 12);
        assert_eq!(fuel, 3, "the dust went in");
        match w.get_block_entity(12, 65, 12) {
            Some(BlockEntity::Hopper(h)) => assert!(h.inventory.iter().flatten().all(|s| s.id != REDSTONE) && h.inventory[1].as_ref().map(|s| s.size) == Some(3), "stone stays in the hopper"),
            other => panic!("{other:?}"),
        }
        // a hopper under the sonar does not pull the fuel out
        w.set_block_with_metadata(12, 65, 12, 0, 0, 3);
        w.set_block_with_metadata(12, 63, 12, 154, 0, 3);
        for _ in 0..60 {
            w.tick_entities();
        }
        assert_eq!(fuel_of(&mut w, 12, 64, 12).0, 3);
    });
}

#[test]
fn a_client_world_of_a_multiplayer_game_neither_burns_nor_pings() {
    scoped(true, || {
        let (mut w, mut p) = plateau();
        place_sonar(&mut w, 12, 64, 12, 4);
        w.is_multiplayer = true;
        w.sonar_trigger(12, 64, 12);
        w.sonar_tick(12, 64, 12);
        assert_eq!(w.block_use(12, 64, 12, 0, 0.0, Some(&mut p)), BlockUse::Used);
        assert!(w.sonar_requests.is_empty());
        assert_eq!(fuel_of(&mut w, 12, 64, 12), (4, 0));
    });
}

// ---------------------------------------------------------------------------------------------------------------- the scan in parts

#[test]
fn a_column_scanned_in_budgeted_parts_gives_the_cells_of_the_whole_scan_and_never_overruns_a_stack() {
    let (mut w, _) = plateau();
    carve(&mut w, 4, 20, 4, 6, 22, 6);
    carve(&mut w, 10, 30, 2, 12, 31, 9);
    let center = (5, 21, 5);
    let whole = scan_chunk0(&mut w, center);
    assert!(!whole.is_empty());
    let mut parts = Vec::new();
    let (mut at, mut calls) = (0usize, 0);
    while at < 256 {
        let mut budget = 300i64;
        at = scan_column_budget(&mut w, 0, 0, center, RADIUS, at, &mut budget, &mut parts);
        calls += 1;
        // a call stops once the budget is gone: at most one stack (a column's height) over
        assert!(300 - budget <= 300 + 260, "one call read {}", 300 - budget);
        assert!(calls < 10_000);
    }
    assert!(calls > 1, "a small budget needs several calls");
    assert_eq!(parts, whole, "the same cells in the same order");
    // an exhausted budget does nothing
    let mut none = 0i64;
    let mut out = Vec::new();
    assert_eq!(scan_column_budget(&mut w, 0, 0, center, RADIUS, 7, &mut none, &mut out), 7);
    assert!(out.is_empty());
}

#[test]
fn bins_added_in_parts_equal_the_bins_of_the_whole() {
    let cells: Vec<SonarCell> = (0..500).map(|i| cell(i * 3 - 700, (i % 37) - 18, (i * 7) % 200 - 100, 1 + (i % 8) as u8)).collect();
    for edge in [BIN, BIN_COARSE] {
        let whole = bin_cells(&cells, (0, 0, 0), edge);
        let mut b = Binner::new((0, 0, 0), edge);
        assert!(b.is_empty());
        for part in cells.chunks(37) {
            b.add(part);
        }
        assert_eq!(b.len(), whole.len());
        assert_eq!(b.finish(), whole);
    }
}
