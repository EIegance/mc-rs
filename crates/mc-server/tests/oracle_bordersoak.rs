//! Differential test (B2 soak 1): a contraption centred on the corner of four chunks - hopper chains and rail lanes with hopper / chest /
//! rideable minecarts across the x and z borders, a repeater-ring clock whose sticky piston pushes a row of blocks over the border,
//! sand / gravel columns, water and lava meeting at the border, a seeded random contraption (pistons, rails, hoppers, chests, redstone
//! blocks) and a wave of mobs, items, boats and minecarts every 300 ticks, for 1200 ticks; the blocks of the area (`cdelta`), the packets of
//! both players and every entity's state match the original's (oracle/golden/worldbordersoak.golden, ScenarioBordersoak).

#[allow(dead_code)]
mod common;
#[path = "common/cells.rs"]
mod cells;
mod stage;

use mc_core::block_entity::BlockEntity;
use mc_core::entity::Entity;
use std::collections::HashMap;

#[derive(Default)]
struct Stats {
    falling_ticks: usize,
    /// Per minecart (entity id): (min x, max x, min z, max z).
    carts: HashMap<u64, (f64, f64, f64, f64)>,
    items_max: usize,
    boats: usize,
    /// The items that reached the chests at the ends of the two hopper lanes.
    chest_items: Vec<usize>,
}

fn soak(name: &str) {
    let ticks = 1200usize;
    let mut cells: Option<cells::Cells> = None;
    let mut st = Stats::default();
    let mut corner = (0, 0, 0);
    stage::run_stage(&format!("world{name}.golden"), ticks, name, |run, t| {
        let c = cells.get_or_insert_with(|| cells::Cells::new(run));
        c.check(run, t, ticks as i32);
        if corner == (0, 0, 0) {
            let r = run.records.iter().find(|r| r.op == "cbox").expect("cbox");
            corner = (r.v(0).i() + 12, r.v(1).i() + 2, r.v(2).i() + 8);
        }
        let mut falling = false;
        let mut items = 0;
        let mut boats = 0;
        for (id, e) in run.server.world.entity_map.iter() {
            match e {
                Entity::FallingBlock(_) => falling = true,
                Entity::Item(_) => items += 1,
                Entity::Boat(_) => boats += 1,
                Entity::Minecart(m) => {
                    let (x, z) = (m.base.x, m.base.z);
                    let s = st.carts.entry(*id).or_insert((x, x, z, z));
                    s.0 = s.0.min(x);
                    s.1 = s.1.max(x);
                    s.2 = s.2.min(z);
                    s.3 = s.3.max(z);
                }
                _ => {}
            }
        }
        st.falling_ticks += falling as usize;
        st.items_max = st.items_max.max(items);
        st.boats = st.boats.max(boats);
        if t == ticks as i32 {
            let (bx, py, bz) = corner;
            for (x, y, z) in [(bx + 4, py, bz - 6), (bx + 8, py, bz + 7)] {
                if let Some(BlockEntity::Chest(ch)) = run.server.world.get_block_entity(x, y, z) {
                    st.chest_items.push(ch.inventory.iter().flatten().map(|s| s.size as usize).sum());
                }
            }
        }
    });
    let c = cells.expect("cells");
    let (bx, _, bz) = corner;
    let across_x = st.carts.values().filter(|s| s.0 < bx as f64 && s.1 > bx as f64).count();
    let across_z = st.carts.values().filter(|s| s.2 < bz as f64 && s.3 > bz as f64).count();
    let stats = format!(
        "{name}: {} cell changes in {} ticks; falling-block ticks {}, max items {}, boats {}; lane chests {:?}; carts {} (across x {across_x}, across z {across_z})",
        c.changes,
        c.changed_ticks,
        st.falling_ticks,
        st.items_max,
        st.boats,
        st.chest_items,
        st.carts.len()
    );
    eprintln!("{stats}");
    assert!(c.changes > 1000, "the contraption kept moving: {stats}");
    assert!(st.falling_ticks > 5, "sand and gravel fell: {stats}");
    assert!(across_x > 0, "a minecart crossed the x border: {stats}");
    assert!(st.chest_items.iter().any(|&n| n > 0), "items crossed a border by hoppers: {stats}");
}

#[test]
fn bordersoak_matches_oracle() {
    soak("bordersoak");
}

#[test]
fn bordersoak2_matches_oracle() {
    soak("bordersoak2");
}
