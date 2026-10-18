//! Differential tests (T3): the edge of the loaded area (`loadedge`: ScenarioLoadedge) at `view-distance` 3, 5, 6 and 8. Everything
//! the original reads goes through `ServerChunkCache.getChunk`, which loads and generates; the port must make the same chunks in
//! the same order and send the same packets (oracle/golden/worldviewdist*.golden).

#[allow(dead_code)]
mod common;
mod stage;

fn run(n: u32, ticks: usize) {
    let name = format!("viewdist{n}");
    stage::run_stage(&format!("world{name}.golden"), ticks, &name, |run, t| {
        if (164..170).contains(&t) {
            for e in run.server.world.entity_map.values() {
                let b = e.base();
                if (4100..=4113).contains(&b.network_id) {
                    eprintln!("VD {t} {} ({}, {}, {}) removed {} chunk loaded {}", b.network_id, b.x, b.y, b.z, b.removed, run.server.world.is_chunk_loaded_at((b.x.floor() as i32) >> 4, (b.z.floor() as i32) >> 4));
                }
            }
        }
        stage::loadedge::compare_chunks(run, t);
    });
}

#[test]
fn viewdist3_matches_oracle() {
    run(3, 480);
}

#[test]
fn viewdist5_matches_oracle() {
    run(5, 480);
}

#[test]
fn viewdist6_matches_oracle() {
    run(6, 480);
}

#[test]
fn viewdist8_matches_oracle() {
    run(8, 480);
}
