//! Differential tests (T3): the edge of the loaded area (`loadedge`: ScenarioLoadedge) at `view-distance` 3, 5, 6 and 8. Everything
//! the original reads goes through `ServerChunkCache.getChunk`, which loads and generates; the port must make the same chunks in
//! the same order (`lchunks`, every tick) and send the same packets (oracle/golden/worldviewdist*.golden). The script: maps of scale
//! 0 to 4 at chunk offsets 0 / 15, eight mobs 40 to 112 blocks away and a walk towards them, then a plot at the ticked ring's edge
//! (saplings, fire, lava, water, sand, TNT, leaves, a piston, a hopper), rain and lightning.

#[allow(dead_code)]
mod common;
mod stage;

fn run(n: u32, ticks: usize) {
    let name = format!("viewdist{n}");
    // the plot: the piston `putlate` (id 33) is at (plotX + 12, 151, plotZ + 29)
    let mut plot: Option<(i32, i32)> = None;
    let mut stats = std::collections::BTreeMap::<i32, usize>::new();
    stage::run_stage(&format!("world{name}.golden"), ticks, &name, |run, t| {
        // (the probe records the list at the start of an iteration: the state after the last tick is not in the golden)
        if (t as usize) < ticks {
            stage::loadedge::compare_chunks(run, t);
        }
        let (px, pz) = *plot.get_or_insert_with(|| {
            let r = run.records.iter().find(|r| r.op == "putlate" && r.v(4).i() == 33).expect("the piston record");
            (r.v(1).i() - 12, r.v(3).i() - 29)
        });
        if t == 470 {
            for x in px..px + 16 {
                for z in pz..pz + 32 {
                    for y in 149..160 {
                        *stats.entry(run.server.world.get_block(x, y, z)).or_default() += 1;
                    }
                }
            }
        }
    });
    eprintln!("{name}: the plot's blocks by id at tick 470: {stats:?}");
    // the lava met the water (obsidian) and the pistons, fire and sand did their part (the original did the same: the packets match)
    assert!(stats.get(&49).copied().unwrap_or(0) >= 1, "{name}: obsidian formed at the plot");
}

#[test]
fn viewdist3_matches_oracle() {
    run(3, 500);
}

#[test]
fn viewdist5_matches_oracle() {
    run(5, 500);
}

#[test]
fn viewdist6_matches_oracle() {
    run(6, 500);
}

#[test]
fn viewdist8_matches_oracle() {
    run(8, 500);
}
