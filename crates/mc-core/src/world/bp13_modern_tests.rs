//! BP-13 observers against the modern game (`reference/modern`, 26.x): dust beside an observer, the placement yaw of a vertical observer, a chain of
//! observers into a sticky piston, an observer landing after a piston's push.

use super::*;
use crate::chunk::Chunk;
use crate::entity::PlayerEntity;
use mc_backports::{Backports, Feature};

const OBS: i32 = 203;
const STICKY: i32 = 29;
const WOOL: i32 = 35;
const DOWN: i32 = 0;
const UP: i32 = 1;
const NORTH: i32 = 2;
const SOUTH: i32 = 3;
const WEST: i32 = 4;
const EAST: i32 = 5;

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
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.backports = Backports::none().with(Feature::Observer, true);
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

/// One whole server tick (scheduled ticks, block events, block entities).
fn tick(w: &mut World) {
    // (`tick_server`'s order: the clock, the scheduled ticks, the block events; then `tickEntities` runs the moving blocks)
    w.time += 1;
    w.do_scheduled_ticks(false);
    w.do_block_events();
    w.tick_entities();
}

fn lit(w: &mut World, x: i32, y: i32, z: i32) -> bool {
    w.get_block_metadata(x, y, z) & 8 != 0
}

/// A sticky piston (facing north) at `(10, 64, 12)` with a wool block in front of it, driven by `n` observers in a row to its east that all face east
/// (the first one's back is the piston); the trigger is placed after one quiet tick. Returns the wool's z after `ticks` ticks (10: spat out, 11:
/// pulled back), the last observer's pulse and the piston's extended flag per tick.
fn chain(n: i32, ticks: usize) -> (i32, String, String) {
    let (mut w, _p) = plateau();
    w.set_block_with_metadata(10, 64, 12, STICKY, NORTH, 3);
    w.set_block_with_metadata(10, 64, 11, WOOL, 0, 3);
    // (the far one first: an observer placed in front of another one would set it off)
    for i in (0..n).rev() {
        w.set_block_with_metadata(11 + i, 64, 12, OBS, EAST, 3);
    }
    // (placing one observer in front of another set it off: let the setup settle)
    for _ in 0..12 {
        tick(&mut w);
    }
    assert_eq!(w.get_block_metadata(10, 64, 12), NORTH, "the piston is at rest");
    assert_eq!(w.get_block(10, 64, 11), WOOL);
    w.set_block_with_metadata(11 + n, 64, 12, WOOL, 0, 3);
    let (mut pis, mut last) = (String::new(), String::new());
    for _ in 0..ticks {
        tick(&mut w);
        pis.push(if w.get_block_metadata(10, 64, 12) & 8 != 0 { '#' } else { '.' });
        last.push(if lit(&mut w, 11, 64, 12) { '#' } else { '.' });
    }
    let z = if w.get_block(10, 64, 10) == WOOL {
        10
    } else if w.get_block(10, 64, 11) == WOOL {
        11
    } else {
        -1
    };
    (z, pis, last)
}

#[test]
fn a_chain_of_observers_into_a_sticky_piston_gives_it_a_one_tick_pulse() {
    // an observer is a solid cube that conducts no redstone (modern `isRedstoneConductor` never): the observer before it does not power the piston
    // through it, only the last observer's own output does - 2 game ticks, so the sticky piston spits its block out as it does for one observer
    for n in 1..=4 {
        let (z, piston, last) = chain(n, 30);
        assert_eq!(last.matches('#').count(), 2, "{n} observers: the last one pulses for 2 ticks ({last})");
        let on = last.find('#').unwrap();
        assert_eq!(piston[..on], ".".repeat(on), "{n} observers: nothing powers the piston before the last one turns on ({piston})");
        assert_eq!(piston.matches('#').count(), 2, "{n} observers: the piston is out for 2 ticks ({piston})");
        assert_eq!(z, 10, "{n} observers: the wool is left where the piston pushed it, not pulled back");
    }
    let _ = (DOWN, UP, SOUTH, WEST, OBS, STICKY);
}

fn put(w: &mut World, x: i32, y: i32, z: i32, id: i32, meta: i32) {
    w.set_block_with_metadata(x, y, z, id, meta, 3);
}

#[test]
fn dust_connects_to_the_back_of_an_observer_only() {
    // an observer at (13, 64, 12): its back (the output) is the cell behind the side it watches
    for (facing, back) in [(EAST, (12, 64, 12)), (WEST, (14, 64, 12)), (NORTH, (13, 64, 13)), (SOUTH, (13, 64, 11))] {
        let (mut w, _p) = plateau();
        put(&mut w, 13, 64, 12, OBS, facing);
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let at = (13 + dx, 64, 12 + dz);
            put(&mut w, at.0, at.1, at.2, 55, 0);
            let (west, east, north, south) = w.wire_sides(at.0, at.1, at.2);
            // the dust sees the observer on the side opposite to its offset
            let towards = match (dx, dz) {
                (-1, 0) => east,
                (1, 0) => west,
                (0, -1) => south,
                _ => north,
            };
            assert_eq!(towards, at == back, "facing {facing}, dust at {at:?}");
            assert_eq!(west || east || north || south, towards, "facing {facing}, dust at {at:?}: no other side connects");
            put(&mut w, at.0, at.1, at.2, 0, 0);
        }
    }
}

#[test]
fn an_observer_powers_the_dust_at_its_back_and_not_the_dust_beside_it() {
    let (mut w, _p) = plateau();
    put(&mut w, 13, 64, 12, OBS, EAST);
    put(&mut w, 12, 64, 12, 55, 0); // the back
    put(&mut w, 13, 64, 11, 55, 0); // the side
    tick(&mut w);
    put(&mut w, 14, 64, 12, WOOL, 0); // the trigger
    let mut top = (0, 0);
    for _ in 0..8 {
        tick(&mut w);
        top = (top.0.max(w.get_block_metadata(12, 64, 12)), top.1.max(w.get_block_metadata(13, 64, 11)));
    }
    assert_eq!(top, (15, 0), "the dust behind it gets 15, the one beside it nothing");
}

#[test]
fn a_vertical_observer_remembers_the_axis_the_player_looked_along() {
    let (mut w, mut p) = plateau();
    // standing over the cell: it watches down; the player looks along z (yaw 0 / 180) or x (90 / 270)
    for (yaw, want) in [(0.0, DOWN), (180.0, DOWN), (90.0, 6), (270.0, 6)] {
        World::set_position_and_angles(&mut p.base, &mut p.living, 9.5, 64.0, 8.5, yaw, 0.0);
        put(&mut w, 9, 62, 8, 0, 0);
        let mut stack = crate::item::ItemStack::new(OBS, 1, 0);
        assert!(w.block_item_use_on(&mut p, &mut stack, 9, 61, 8, 1, 0.5, 0.5, 0.5), "yaw {yaw}");
        assert_eq!(w.get_block_metadata(9, 62, 8), want, "yaw {yaw}");
    }
    // under the cell: up
    for (yaw, want) in [(0.0, UP), (90.0, 7)] {
        World::set_position_and_angles(&mut p.base, &mut p.living, 9.5, 64.0, 8.5, yaw, 0.0);
        put(&mut w, 9, 70, 8, 0, 0);
        put(&mut w, 9, 69, 8, 1, 0);
        let mut stack = crate::item::ItemStack::new(OBS, 1, 0);
        assert!(w.block_item_use_on(&mut p, &mut stack, 9, 69, 8, 1, 0.5, 0.5, 0.5), "yaw {yaw}");
        assert_eq!(w.get_block_metadata(9, 70, 8), want, "yaw {yaw}");
    }
    // 6 is down in every rule: it watches the cell below and its output is up
    put(&mut w, 9, 62, 8, OBS, 6);
    tick(&mut w);
    tick(&mut w);
    put(&mut w, 9, 61, 8, 0, 0);
    let mut pulses = String::new();
    for _ in 0..5 {
        tick(&mut w);
        pulses.push(if lit(&mut w, 9, 62, 8) { '#' } else { '.' });
    }
    assert_eq!(pulses, ".##..", "an observer with 6 watches down");
    assert_eq!(w.get_block_metadata(9, 62, 8), 6, "and keeps its axis");
}

/// A sticky piston facing east at `(10, 64, 12)` with an observer watching north in front of it, powered by a redstone block (10, 64, 13) for `hold`
/// ticks. Returns the x of the observer afterwards and whether it was seen powered at any time after the push.
fn push_observer(hold: usize) -> (i32, bool) {
    let (mut w, _p) = plateau();
    put(&mut w, 10, 64, 12, STICKY, EAST);
    put(&mut w, 11, 64, 12, OBS, NORTH);
    for _ in 0..5 {
        tick(&mut w);
    }
    assert!(!lit(&mut w, 11, 64, 12));
    put(&mut w, 10, 64, 13, 152, 0);
    for _ in 0..hold {
        tick(&mut w);
    }
    put(&mut w, 10, 64, 13, 0, 0);
    let mut seen = false;
    let mut cell = -1;
    for _ in 0..16 {
        tick(&mut w);
        for x in [11, 12] {
            if w.get_block(x, 64, 12) == OBS {
                cell = x;
                seen |= lit(&mut w, x, 64, 12);
            }
        }
    }
    (cell, seen)
}

#[test]
fn an_observer_pushed_by_a_piston_pulses_when_it_lands_whatever_the_pulse() {
    // 1 tick of power (a 0-tick pulse), 2 (a 1-tick pulse: the sticky piston spits the block out) and longer ones (the block is pulled back)
    for (hold, cell) in [(1, 12), (2, 12), (3, 11), (8, 11)] {
        let (at, seen) = push_observer(hold);
        assert_eq!(at, cell, "hold {hold}");
        assert!(seen, "hold {hold}: the observer fired");
    }
}
