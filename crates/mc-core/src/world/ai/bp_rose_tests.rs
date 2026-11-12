//! `bp_wither_rose`: mobs path around a wither rose (modern gives it a damage path type); with the switch off a rose is an open plant cell as in
//! 1.6.4's table (the block cannot exist there anyway).
use super::*;
use crate::chunk::{Chunk, Section};
use mc_backports::{Backports, Feature};

fn put(c: &mut Chunk, x: i32, y: i32, z: i32, id: i32) {
    let s = c.sections[(y >> 4) as usize].get_or_insert_with(|| Box::new(Section::new((y >> 4) << 4, true)));
    s.set_block(x, y & 15, z, id);
}

/// Stone up to y 60 over chunks -3..=3, the backports `b`, wither roses (204) standing at the given cells (local to chunk 0).
fn world_with_roses(b: Backports, roses: &[(i32, i32)]) -> World {
    let mut w = World::new(true);
    for cx in -3..=3 {
        for cz in -3..=3 {
            let mut c = Chunk::empty(cx, cz);
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..=60 {
                        put(&mut c, x, y, z, 1);
                    }
                }
            }
            if cx == 0 && cz == 0 {
                for &(x, z) in roses {
                    put(&mut c, x, 61, z, 204);
                }
            }
            w.insert_chunk(c);
        }
    }
    w.backports = b;
    w
}

fn mob(x: f64, z: f64) -> EntityBase {
    let mut e = EntityBase::default();
    e.set_size(0.6, 1.8);
    e.set_position(x, 61.0, z);
    e.on_ground = true;
    e
}

fn rose_on() -> Backports {
    Backports::none().with(Feature::WitherRose, true)
}

#[test]
fn a_cell_with_a_wither_rose_is_blocked_only_with_the_switch() {
    let e = mob(2.5, 2.5);
    let mut on = world_with_roses(rose_on(), &[(7, 2)]);
    assert_eq!(on.pathfinder_blocking_type(&e, 7, 61, 2, (1, 2, 1), false, false, false), -3, "the rose cell: blocked, no stepping up");
    assert_eq!(on.pathfinder_blocking_type(&e, 8, 61, 2, (1, 2, 1), false, false, false), 1, "the next one is open");
    // a bigger mob that overlaps the rose cell is blocked too
    assert_eq!(on.pathfinder_blocking_type(&e, 6, 61, 2, (2, 2, 1), false, false, false), -3);
    let mut off = world_with_roses(Backports::none(), &[(7, 2)]);
    assert_eq!(off.pathfinder_blocking_type(&e, 7, 61, 2, (1, 2, 1), false, false, false), 1, "off: a plant is open, as before");
}

#[test]
fn a_path_goes_around_a_wither_rose() {
    let e = mob(2.5, 2.5);
    let target = (12.5, 61.0, 2.5);
    let mut on = world_with_roses(rose_on(), &[(7, 2)]);
    let p = on.find_path_to_entity(&e, false, &Navigation::new(), target, 16.0, 3).expect("a way around");
    assert!(p.nodes.iter().all(|&(x, y, z)| !(x == 7 && y == 61 && z == 2)), "{:?}", p.nodes);
    // a line of roses across the chunk: the way (if any) goes round its end, never over a rose
    let wall: Vec<(i32, i32)> = (0..16).map(|z| (7, z)).collect();
    let mut walled = world_with_roses(rose_on(), &wall);
    let q = walled.find_path_to_entity(&e, false, &Navigation::new(), target, 16.0, 3);
    assert!(q.is_none_or(|q| q.nodes.iter().all(|&(x, _, z)| !(x == 7 && (0..16).contains(&z)))), "no cell of the rose line is walked");
    // switch off: the straight way through the rose is as short as in 1.6.4
    let mut off = world_with_roses(Backports::none(), &[(7, 2)]);
    let p = off.find_path_to_entity(&e, false, &Navigation::new(), target, 16.0, 3).expect("a path");
    assert!(p.nodes.iter().any(|&(x, y, z)| x == 7 && y == 61 && z == 2));
}
