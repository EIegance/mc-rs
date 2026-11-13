//! The backports of BP-13 on a world: observers (203). Placing (the facing is the way the player looks), a change in front (block id or metadata) giving a
//! pulse out of the back (2 ticks delay, 2 ticks on), no pulse for the other sides / a repeated write / a powered observer, chains and clocks, a piston
//! moving it, the index that makes the hook free without observers, and the world with the switch off (placed observers keep working).

use super::*;
use crate::chunk::Chunk;
use crate::entity::PlayerEntity;
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

const OBS: i32 = 203;
// directions in the piston's numbering
const DOWN: i32 = 0;
const UP: i32 = 1;
const NORTH: i32 = 2;
const SOUTH: i32 = 3;
const WEST: i32 = 4;
const EAST: i32 = 5;

fn on() -> Backports {
    Backports::none().with(Feature::Observer, true)
}

/// A stone plateau (y 0..=63) over 3 x 3 chunks with the backports `b`, and a survival player at (8.5, 64, 8.5).
fn plateau(b: Backports) -> (World, PlayerEntity) {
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
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.backports = b;
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

/// An empty chunk (`from_blocks` cannot hold ids over 127) with an observer at the local cell.
fn chunk_with_observer(cx: i32, cz: i32, lx: i32, y: i32, lz: i32) -> Chunk {
    let mut c = Chunk::empty(cx, cz);
    assert!(c.set_block(lx, y, lz, OBS, 0, true));
    c.populate_height_map(true);
    c
}

/// One game tick of the scheduled ticks (the clock moves first, as `tick_server` does).
fn step(w: &mut World) {
    w.time += 1;
    w.do_scheduled_ticks(false);
}

fn powered(w: &mut World, x: i32, y: i32, z: i32) -> bool {
    w.get_block_metadata(x, y, z) & 8 != 0
}

/// The pulse of an observer over the next `n` ticks as a string of `.` (off) and `#` (on), one per tick.
fn pulse(w: &mut World, at: (i32, i32, i32), n: usize) -> String {
    (0..n)
        .map(|_| {
            step(w);
            if powered(w, at.0, at.1, at.2) { '#' } else { '.' }
        })
        .collect()
}

#[test]
fn an_observer_is_placed_facing_the_way_the_player_looks() {
    let (mut w, mut p) = plateau(on());
    assert_eq!(w.bp_blocks_used, 0);
    // yaw 0 looks south (+z), 90 west, 180 north, 270 east: the observer watches that side, its output is towards the player
    for (yaw, want) in [(0.0, SOUTH), (90.0, WEST), (180.0, NORTH), (270.0, EAST)] {
        World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, yaw, 0.0);
        w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
        let mut stack = ItemStack::new(OBS, 2, 0);
        assert!(w.block_item_use_on(&mut p, &mut stack, 12, 63, 12, 1, 0.5, 0.5, 0.5), "yaw {yaw}");
        assert_eq!((w.get_block(12, 64, 12), w.get_block_metadata(12, 64, 12)), (OBS, want), "yaw {yaw}");
        assert_eq!(stack.size, 1);
    }
    assert_eq!(w.bp_blocks_used, 1 << 3, "the world stamp learns of the observer (bit n = id 200 + n)");
    assert_eq!(crate::bp_ext::blocks::stamp_keys(w.bp_blocks_used), ["observer"]);
    // standing right over / under the cell (within two blocks) it looks up or down
    World::set_position_and_angles(&mut p.base, &mut p.living, 9.5, 64.0, 8.5, 0.0, 0.0);
    w.set_block_with_metadata(9, 62, 8, 0, 0, 3);
    let mut stack = ItemStack::new(OBS, 1, 0);
    assert!(w.block_item_use_on(&mut p, &mut stack, 9, 61, 8, 1, 0.5, 0.5, 0.5));
    assert_eq!(w.get_block_metadata(9, 62, 8), DOWN, "the player is above: the observer looks down");
    // never powered by being placed
    assert!(!powered(&mut w, 9, 62, 8));
}

#[test]
fn a_change_in_front_gives_a_two_tick_pulse_out_of_the_back_after_a_two_tick_delay() {
    let (mut w, _) = plateau(on());
    // an observer at (12, 64, 12) watching east (13, 64, 12); a redstone lamp behind it (11, 64, 12)
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    w.set_block_with_metadata(11, 64, 12, 123, 0, 3);
    assert_eq!(pulse(&mut w, (12, 64, 12), 3), "...", "nothing changed in front yet");
    assert_eq!(w.get_signal(12, 64, 12, EAST), 0);
    // the block in front changes: stone placed
    w.set_block_with_metadata(13, 64, 12, 1, 0, 3);
    assert!(!powered(&mut w, 12, 64, 12), "not at once");
    // tick 1 nothing, tick 2 on, tick 3 on, tick 4 off
    assert_eq!(pulse(&mut w, (12, 64, 12), 6), ".##...");
    // the output: 15 to the block behind it (the direction towards the observer from there is its facing), nothing out of the other sides
    w.set_block_with_metadata(13, 64, 12, 0, 0, 3);
    step(&mut w);
    step(&mut w);
    assert!(powered(&mut w, 12, 64, 12));
    assert_eq!(w.get_signal(12, 64, 12, EAST), 15, "out of the back");
    for d in [DOWN, UP, NORTH, SOUTH, WEST] {
        assert_eq!(w.get_signal(12, 64, 12, d), 0, "side {d}");
    }
    assert_eq!(w.get_direct_signal(12, 64, 12, EAST), 15, "strong, like a repeater");
    assert_eq!(w.get_neighbor_signal(11, 64, 12), 15, "the block behind sees it");
    assert_eq!(w.get_block(11, 64, 12), 124, "a lamp behind it lights");
}

#[test]
fn only_the_watched_cell_counts_and_a_metadata_change_counts_as_much_as_a_new_block() {
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    // the back, the sides, above and below
    for (x, y, z) in [(11, 64, 12), (12, 65, 12), (12, 63, 12), (12, 64, 11), (12, 64, 13), (14, 64, 12)] {
        w.set_block_with_metadata(x, y, z, 35, 0, 3);
        assert_eq!(pulse(&mut w, (12, 64, 12), 5), ".....", "a change at ({x}, {y}, {z})");
    }
    // the same block and metadata written again is no change
    w.set_block_with_metadata(13, 64, 12, 35, 4, 3);
    assert_eq!(pulse(&mut w, (12, 64, 12), 5), ".##..", "wool placed");
    assert!(!w.set_block_with_metadata(13, 64, 12, 35, 4, 3));
    assert_eq!(pulse(&mut w, (12, 64, 12), 5), ".....", "a repeated write");
    // only the metadata changes: the colour of the wool, with any flags (even none)
    w.set_block_metadata(13, 64, 12, 5, 0);
    assert_eq!(pulse(&mut w, (12, 64, 12), 5), ".##..", "a metadata change");
    // breaking the block
    w.set_block_with_metadata(13, 64, 12, 0, 0, 2);
    assert_eq!(pulse(&mut w, (12, 64, 12), 5), ".##..", "the block removed");
}

#[test]
fn a_change_while_pulsing_or_waiting_adds_nothing() {
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    w.set_block_with_metadata(13, 64, 12, 35, 0, 3);
    step(&mut w); // t+1: a tick is waiting
    w.set_block_metadata(13, 64, 12, 1, 2); // a second change meanwhile: still one pulse
    assert_eq!(pulse(&mut w, (12, 64, 12), 6), "##....", "on at t+2 and t+3, off at t+4");
    // changed while it is on: ignored, so no second pulse follows
    w.set_block_metadata(13, 64, 12, 2, 2);
    step(&mut w);
    step(&mut w);
    assert!(powered(&mut w, 12, 64, 12));
    w.set_block_metadata(13, 64, 12, 3, 2);
    assert_eq!(pulse(&mut w, (12, 64, 12), 6), "#.....");
}

#[test]
fn every_facing_watches_its_own_side() {
    for (facing, (dx, dy, dz)) in [(DOWN, (0, -1, 0)), (UP, (0, 1, 0)), (NORTH, (0, 0, -1)), (SOUTH, (0, 0, 1)), (WEST, (-1, 0, 0)), (EAST, (1, 0, 0))] {
        let (mut w, _) = plateau(on());
        let o = (12, 70, 12);
        w.set_block_with_metadata(o.0, o.1, o.2, OBS, facing, 3);
        // a change on the other five sides: nothing
        for f in [DOWN, UP, NORTH, SOUTH, WEST, EAST].into_iter().filter(|f| *f != facing) {
            let d = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][f as usize];
            w.set_block_with_metadata(o.0 + d.0, o.1 + d.1, o.2 + d.2, 1, 0, 3);
        }
        assert_eq!(pulse(&mut w, o, 5), ".....", "facing {facing}");
        w.set_block_with_metadata(o.0 + dx, o.1 + dy, o.2 + dz, 1, 0, 3);
        assert_eq!(w.get_block(o.0 + dx, o.1 + dy, o.2 + dz), 1);
        // (it was air before, so stone is a change; the back side's stone is not)
        w.set_block_with_metadata(o.0 + dx, o.1 + dy, o.2 + dz, 0, 0, 3);
        assert_eq!(pulse(&mut w, o, 5), ".##..", "facing {facing}");
        // the output is on the opposite side
        step(&mut w);
        assert_eq!(w.get_signal(o.0, o.1, o.2, facing), 0);
    }
}

#[test]
fn an_observer_watching_an_observer_pulses_after_it_and_a_pair_facing_each_other_clocks() {
    // a chain: B (11) watches A (12), A watches the block east of it
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    w.set_block_with_metadata(11, 64, 12, OBS, EAST, 3);
    w.set_block_with_metadata(13, 64, 12, 35, 0, 3);
    let (mut a, mut b) = (String::new(), String::new());
    for _ in 0..9 {
        step(&mut w);
        a.push(if powered(&mut w, 12, 64, 12) { '#' } else { '.' });
        b.push(if powered(&mut w, 11, 64, 12) { '#' } else { '.' });
    }
    assert_eq!(a, ".##......");
    assert_eq!(b, "...##....", "the second observer sees the first switch on, two ticks later");
    // a pair facing each other, kicked once by placing the second, pulses for as long as we look
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    w.set_block_with_metadata(13, 64, 12, OBS, WEST, 3);
    let mut ons = 0;
    let mut last = false;
    for _ in 0..120 {
        step(&mut w);
        let now = powered(&mut w, 12, 64, 12) || powered(&mut w, 13, 64, 12);
        if now && !last {
            ons += 1;
        }
        last = now;
    }
    assert!(ons >= 15, "the clock keeps running: {ons} pulses in 120 ticks");
}

#[test]
fn a_powered_observer_that_arrives_from_a_piston_or_a_command_is_switched_off() {
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(11, 64, 12, 123, 0, 3);
    w.set_block_with_metadata(12, 64, 12, OBS, EAST | 8, 3);
    assert!(!powered(&mut w, 12, 64, 12), "its tick is gone, so it does not stay on");
    assert_eq!(w.get_block_metadata(12, 64, 12), EAST);
    // a piston can move it (a plain stone block of no block entity)
    assert!(w.piston_can_move(OBS, 12, 64, 12, false));
    assert_eq!(crate::block::by_id(OBS).unwrap().piston_move_behavior, 0);
    // it is an ordinary mineable cube: a pickaxe is needed, it drops itself
    w.break_block(12, 64, 12);
    let drops: Vec<_> = w.entity_map.values().filter_map(|e| if let crate::entity::Entity::Item(i) = e { Some((i.stack.id, i.stack.metadata)) } else { None }).collect();
    assert_eq!(drops, [(OBS, 0)]);
}

#[test]
fn the_hook_is_free_without_observers_and_reads_nothing_outside_the_index() {
    let (mut w, _) = plateau(on());
    assert!(w.bp_observer_chunks.is_empty());
    w.set_block_with_metadata(13, 64, 12, 35, 0, 3);
    w.set_block_metadata(13, 64, 12, 3, 2);
    w.set_block_with_metadata(13, 64, 12, 0, 0, 3);
    assert!(w.bp_observer_chunks.is_empty() && w.ticks.is_empty(), "nothing was indexed or scheduled");
    // a placed observer indexes its chunk
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    assert!(w.bp_observer_chunks.contains(&(0, 0)) && w.bp_observer_chunks.len() == 1);
    // a change next to an observer whose neighbours are not loaded reads nothing and loads nothing
    let mut edge = World::new(true);
    edge.insert_chunk(chunk_with_observer(0, 0, 15, 70, 8));
    assert!(edge.bp_observer_chunks.contains(&(0, 0)));
    edge.observers_saw(16, 70, 8); // the observer's east neighbour, in the chunk (1, 0) that is not loaded
    edge.observers_saw(16, 300, 8);
    edge.observers_saw(-1, -5, 8);
    edge.observers_saw(15, 71, 8);
    assert!(!edge.chunks.contains_key(&(1, 0)), "no chunk was loaded to look");
    // a chunk read from disk that holds an observer joins the index; one without does not
    let mut w2 = World::new(true);
    w2.insert_chunk(chunk_with_observer(4, -2, 5, 70, 5));
    w2.insert_chunk(Chunk::empty(5, -2));
    assert_eq!(w2.bp_observer_chunks.iter().copied().collect::<Vec<_>>(), [(4, -2)]);
    // a client's world never indexes or schedules
    let mut c = World::new(true);
    c.is_multiplayer = true;
    c.insert_chunk(chunk_with_observer(4, -2, 5, 70, 5));
    assert!(c.bp_observer_chunks.is_empty());
}

#[test]
fn with_the_switch_off_a_placed_observer_still_works_and_nothing_gives_a_new_one() {
    let (mut w, _) = plateau(Backports::none());
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    w.set_block_with_metadata(13, 64, 12, 1, 0, 3);
    assert_eq!(pulse(&mut w, (12, 64, 12), 5), ".##..", "a block the world has keeps its behaviour");
    assert!(!crate::bp_ext::blocks::in_creative(Backports::none(), OBS) && !crate::bp_ext::blocks::crafts(Backports::none(), OBS));
    // and a world with no observers and the switch off is 1.6.4: the hook has nothing to index
    let (mut v, _) = plateau(Backports::none());
    v.set_block_with_metadata(13, 64, 12, 1, 0, 3);
    assert!(v.bp_observer_chunks.is_empty());
}

#[test]
fn an_observer_in_a_high_band_pulses_after_a_save_and_a_reload() {
    use mc_worldgen_config::WorldBounds;
    // a tall world: the observer at (12, 300, 12) watches east, the cell (13, 300, 12)
    let mut w = World::new(true);
    w.set_bounds(WorldBounds::TALL);
    w.backports = on();
    w.insert_chunk(Chunk::empty(0, 0));
    // (a band sleeps without a player near it: its ticks wait, so it is woken as a player would wake it)
    w.wake_band(0, 0, crate::chunk_bands::Band::High);
    w.set_block_with_metadata(12, 300, 12, OBS, EAST, 3);
    w.set_block_with_metadata(13, 300, 12, 1, 0, 3);
    assert_eq!(pulse(&mut w, (12, 300, 12), 4), ".##.");
    // saved and read back: the high band comes back as its stored blob, not parsed
    let root = w.saved_chunk_root(0, 0);
    let mut ticks = Vec::new();
    let mut back = Chunk::load_level(root.get_compound("Level").unwrap().clone(), 0, 0, true, &mut ticks).unwrap().unwrap();
    back.adopt_bounds(WorldBounds::TALL);
    let mut w2 = World::new(true);
    w2.set_bounds(WorldBounds::TALL);
    w2.backports = on();
    w2.insert_chunk(back);
    w2.wake_band(0, 0, crate::chunk_bands::Band::High);
    assert_eq!(w2.get_block(12, 300, 12), OBS, "the observer is there after the reload");
    assert_eq!(w2.get_block_metadata(12, 300, 12) & 7, EAST);
    // the watched cell is cleared: the observer finds the change in its band and pulses
    w2.set_block_with_metadata(13, 300, 12, 0, 0, 3);
    assert_eq!(pulse(&mut w2, (12, 300, 12), 4), ".##.");
}

#[test]
fn an_observer_survives_a_save_and_a_load() {
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    w.set_block_with_metadata(13, 64, 12, 1, 0, 3);
    step(&mut w);
    step(&mut w);
    assert!(powered(&mut w, 12, 64, 12));
    // the chunk's NBT keeps the id and the metadata (the facing and the pulse)
    let level = w.chunks[&(0, 0)].write_nbt(w.time, true, &[]);
    let mut root = crate::nbt::NbtCompound::new();
    root.put("Level", crate::nbt::Nbt::Compound(level));
    let back = Chunk::load_nbt(&root, 0, 0, true, &mut Vec::new()).unwrap().expect("a chunk");
    assert_eq!((back.get_block(12, 64, 12), back.get_metadata(12, 64, 12)), (OBS, EAST | 8));
    let mut w2 = World::new(true);
    w2.insert_chunk(back);
    assert!(w2.bp_observer_chunks.contains(&(0, 0)), "the loaded chunk is indexed again");
}

/// `bp_stonecutter`: a stonecutter is placed facing the player (its front towards them), the four horizontal directions kept in the metadata
/// (0 south, 1 west, 2 north, 3 east of the front; the player looking south gets a front that faces north).
#[test]
fn a_stonecutter_is_placed_facing_the_player_in_four_directions() {
    let (mut w, mut p) = plateau(Backports::none().with(Feature::Stonecutter, true));
    for (yaw, want) in [(0.0, 2), (90.0, 3), (180.0, 0), (270.0, 1)] {
        World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, yaw, 0.0);
        w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
        let mut stack = ItemStack::new(200, 2, 0);
        assert!(w.block_item_use_on(&mut p, &mut stack, 12, 63, 12, 1, 0.5, 0.5, 0.5), "yaw {yaw}");
        assert_eq!((w.get_block(12, 64, 12), w.get_block_metadata(12, 64, 12)), (200, want), "yaw {yaw}");
    }
}

/// An observer at (12, 64, 12) watching east, a note block at (13, 64, 12) with `above` on top of it.
fn observer_at_a_note_block(above: i32) -> (World, PlayerEntity) {
    let (mut w, p) = plateau(on());
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    w.set_block_with_metadata(13, 64, 12, 25, 0, 3);
    w.set_block_with_metadata(13, 65, 12, above, 0, 3);
    for _ in 0..6 {
        step(&mut w);
    }
    assert!(!powered(&mut w, 12, 64, 12), "settled");
    (w, p)
}

/// Observers and note blocks: tuning (right-click), playing (left-click) and powering (rising edge) are seen by the observer even when a block above
/// the note block stops the sound; the falling edge and a repeat of the same state are not.
#[test]
fn an_observer_sees_a_note_block_tuned_played_or_powered_even_with_a_block_above() {
    for above in [0, 1] {
        // tuned
        let (mut w, _) = observer_at_a_note_block(above);
        w.block_use(13, 64, 12, 0, 0.0, None);
        assert_eq!(pulse(&mut w, (12, 64, 12), 5), ".##..", "tuned, above {above}");
        // played
        let (mut w, mut p) = observer_at_a_note_block(above);
        w.player_start_mining(&mut p, 13, 64, 12);
        assert_eq!(pulse(&mut w, (12, 64, 12), 5), ".##..", "played, above {above}");
        // powered: a block of redstone next to it (rising edge), then removed (falling edge: nothing)
        let (mut w, _) = observer_at_a_note_block(above);
        w.set_block_with_metadata(13, 64, 13, 152, 0, 3);
        assert_eq!(pulse(&mut w, (12, 64, 12), 5), ".##..", "powered, above {above}");
        w.set_block_with_metadata(13, 64, 13, 0, 0, 3);
        assert_eq!(pulse(&mut w, (12, 64, 12), 6), "......", "the falling edge is not seen, above {above}");
    }
}

#[test]
fn a_note_block_without_observers_schedules_nothing() {
    let (mut w, mut p) = plateau(on());
    w.set_block_with_metadata(13, 64, 12, 25, 0, 3);
    w.block_use(13, 64, 12, 0, 0.0, None);
    w.player_start_mining(&mut p, 13, 64, 12);
    assert!(w.bp_observer_chunks.is_empty() && w.ticks.is_empty());
}

/// An observer (east) -> stone (11) -> lamp (10) in a row: the pulse lights the lamp through the stone.
fn lamp_through_stone(w: &mut World) {
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    w.set_block_with_metadata(11, 64, 12, 1, 0, 3);
    w.set_block_with_metadata(10, 64, 12, 123, 0, 3);
    w.set_block_with_metadata(13, 64, 12, 1, 0, 3);
    step(w);
    step(w);
    assert!(powered(w, 12, 64, 12));
    assert_eq!(w.get_block(10, 64, 12), 124, "the lamp is lit through the stone");
}

#[test]
fn breaking_a_powered_observer_switches_off_what_it_powered_through_a_block() {
    let (mut w, _) = plateau(on());
    lamp_through_stone(&mut w);
    w.break_block(12, 64, 12);
    for _ in 0..6 {
        step(&mut w);
    }
    assert_eq!(w.get_block(10, 64, 12), 123, "the lamp goes out");
}

#[test]
fn replacing_a_powered_observer_with_a_moving_block_switches_off_what_it_powered() {
    let (mut w, _) = plateau(on());
    lamp_through_stone(&mut w);
    // (a piston's flags-4 write of the moving block over the observer runs the same removal chain)
    w.set_block_with_metadata(12, 64, 12, 36, 0, 4);
    for _ in 0..6 {
        step(&mut w);
    }
    assert_eq!(w.get_block(10, 64, 12), 123, "the lamp goes out");
}

#[test]
fn breaking_an_unpowered_observer_updates_nothing_extra() {
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(12, 64, 12, OBS, EAST, 3);
    w.set_block_with_metadata(11, 64, 12, 1, 0, 3);
    w.set_block_with_metadata(10, 64, 12, 123, 0, 3);
    w.break_block(12, 64, 12);
    step(&mut w);
    assert_eq!(w.get_block(10, 64, 12), 123);
}
