//! Differential test: `VeinFeature` (WorldGenMinable) placed 960 times in fabricated stone and netherrack volumes, each
//! vein checked cell by cell (worldveins.golden, VeinProbe): the box hash after the vein, the number of changed cells,
//! the changed cells themselves for every 16th vein, and the Random's state after.

use mc_core::chunk::Chunk;
use mc_core::feature::VeinFeature;
use mc_core::world::World;
use mc_golden::{load, Token};
use mc_jvm::JavaRandom;

/// VeinProbe's box: x-2..x+17, z-2..z+17, y-14..y+14 clipped to 0..127.
fn box_of(x: i32, y: i32, z: i32) -> (i32, i32, i32, i32, i32, i32) {
    (x - 2, x + 17, y.saturating_sub(14).max(0), (y + 14).min(127), z - 2, z + 17)
}

#[test]
fn veins_match_oracle() {
    let records = load("worldveins.golden");
    let mut world = World::new(true);
    let mut veins = 0usize;
    let mut cells_total = 0usize;
    let mut cell_lists = 0usize;
    let mut top_or_bottom = 0usize;
    let mut kinds = std::collections::BTreeMap::<(i32, i32), usize>::new();
    // the cell list of the last veincells record, checked against the vein it follows
    let mut pending_cells: Option<Vec<i32>> = None;
    let mut last_k = -1;
    for r in &records {
        match r.op.as_str() {
            "veinsite" => {
                let (target, cx0, cz0) = (r.v(0).i(), r.v(1).i(), r.v(2).i());
                for cx in cx0..cx0 + 4 {
                    for cz in cz0..cz0 + 4 {
                        let blocks = vec![target as u8; 16 * 16 * 128];
                        world.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
                    }
                }
            }
            "veinop" => {
                let k = r.v(0).i();
                let (block, size, repl) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
                let (x, y, z) = (r.v(4).i(), r.v(5).i(), r.v(6).i());
                let seed = r.v(7).l();
                let (ok, want_hash, want_n) = (r.v(8).i(), r.v(9).i(), r.v(10).i());
                let want_next = r.v(11).l();
                let (x0, x1, y0, y1, z0, z1) = box_of(x, y, z);
                // the box is pristine (the probe restores it after every vein)
                for bx in x0..=x1 {
                    for by in y0..=y1 {
                        for bz in z0..=z1 {
                            assert_eq!(world.get_block(bx, by, bz), repl, "vein {k}: box not pristine at {bx} {by} {bz}");
                            assert_eq!(world.get_block_metadata(bx, by, bz), 0);
                        }
                    }
                }
                let rnd = JavaRandom::new(seed);
                let placed = VeinFeature { block, size, replaceable: repl }.place(&mut world, &rnd, x, y, z);
                assert_eq!(placed as i32, ok, "vein {k}: return value");
                let mut h = 1i32;
                let mut changed: Vec<i32> = Vec::new();
                for bx in x0..=x1 {
                    for by in y0..=y1 {
                        for bz in z0..=z1 {
                            let id = world.get_block(bx, by, bz);
                            let meta = world.get_block_metadata(bx, by, bz);
                            h = h.wrapping_mul(31).wrapping_add(id);
                            h = h.wrapping_mul(31).wrapping_add(meta);
                            if id != repl {
                                changed.extend([bx, by, bz, id, meta]);
                            }
                        }
                    }
                }
                let n = changed.len() as i32 / 5;
                assert_eq!(h, want_hash, "vein {k} (block {block} size {size} at {x} {y} {z} seed {seed}): box hash");
                assert_eq!(n, want_n, "vein {k}: changed cells");
                assert_eq!(rnd.next_long(), want_next, "vein {k}: Random draws");
                cells_total += n as usize;
                veins += 1;
                if y <= 3 || y >= 124 {
                    top_or_bottom += 1;
                }
                *kinds.entry((block, repl)).or_default() += 1;
                last_k = k;
                pending_cells = if n > 0 { Some(changed) } else { Some(Vec::new()) };
                // restore the target
                for bx in x0..=x1 {
                    for by in y0..=y1 {
                        for bz in z0..=z1 {
                            if world.get_block(bx, by, bz) != repl {
                                world.set_block_with_metadata(bx, by, bz, repl, 0, 2);
                            }
                        }
                    }
                }
            }
            "veincells" => {
                let k = r.v(0).i();
                assert_eq!(k, last_k, "veincells follows its vein");
                let want: Vec<i32> = r.tokens[1..]
                    .iter()
                    .map(|t| match t {
                        Token::Val(v) => v.i(),
                        other => panic!("{other:?}"),
                    })
                    .collect();
                let got = pending_cells.take().expect("veincells without a vein");
                assert_eq!(got, want, "vein {k}: changed cells");
                cell_lists += 1;
            }
            other => panic!("unexpected record {other}"),
        }
    }
    assert_eq!(veins, 960);
    assert!(cell_lists == 60, "every 16th vein lists its cells, got {cell_lists}");
    assert!(top_or_bottom > 100, "veins near y 0 and the top: {top_or_bottom}");
    eprintln!(
        "veins: {veins} veins, {cells_total} changed cells identical; {cell_lists} cell lists; {} kinds; {top_or_bottom} at y<=3 or y>=124",
        kinds.len()
    );
}
