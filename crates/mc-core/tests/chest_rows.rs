//! Rows of chests (play-test 2: "triple click storage" and breaking a chest with items crashed): a single, double and triple chest, in x and
//! z, with items in every one, broken in each order with the world ticking in between.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::item::ItemStack;
use mc_core::server;
use mc_core::world::World;

fn fill(w: &mut World, x: i32, y: i32, z: i32) {
    w.chest_set_item(x, y, z, 0, ItemStack::new(4, 40, 0));
    w.chest_set_item(x, y, z, 5, ItemStack::new(17, 3, 0));
    w.chest_set_item(x, y, z, 13, ItemStack::new(267, 1, 17));
}

fn build(w: &mut World, cells: &[(i32, i32)], y: i32) {
    for dx in -6..=6 {
        for dz in -6..=6 {
            w.set_block_with_metadata(dx + 100, y - 1, dz + 100, 1, 0, 3);
            for dy in 0..3 {
                w.set_block_with_metadata(dx + 100, y + dy, dz + 100, 0, 0, 3);
            }
        }
    }
    // (placed one by one, as the player does: onAdded makes each one's facing)
    for &(x, z) in cells {
        w.set_block_with_metadata(x, y, z, 54, 0, 3);
        fill(w, x, y, z);
    }
}

fn permutations(n: usize) -> Vec<Vec<usize>> {
    if n == 1 {
        return vec![vec![0]];
    }
    let mut out = Vec::new();
    for p in permutations(n - 1) {
        for i in 0..=p.len() {
            let mut q = p.clone();
            q.insert(i, n - 1);
            out.push(q);
        }
    }
    out
}

#[test]
fn chests_in_rows_break_one_by_one() {
    let started = server::start_with(42, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.entities_ticked = true;
    let y = 120;
    let shapes: [&[(i32, i32)]; 5] = [
        &[(100, 100)],
        &[(100, 100), (101, 100)],
        &[(100, 100), (100, 101)],
        &[(99, 100), (100, 100), (101, 100)],
        &[(100, 99), (100, 100), (100, 101)],
    ];
    for cells in shapes {
        for order in permutations(cells.len()) {
            build(&mut world, cells, y);
            for _ in 0..3 {
                world.tick_entities();
            }
            for &k in &order {
                let (x, z) = cells[k];
                world.set_block_with_metadata(x, y, z, 0, 0, 3);
                for _ in 0..2 {
                    world.tick_entities();
                }
            }
            for _ in 0..30 {
                world.tick_entities();
            }
        }
    }
}
