//! Which blocks the pending scheduled ticks of a freshly started world belong to, and how soon they are due.
use mc_core::biome_layer::WorldGeneratorType;

fn main() {
    let seed: i64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(42);
    let w = mc_core::server::start_with(seed, WorldGeneratorType::Default, true);
    let mut by: std::collections::BTreeMap<i32, (usize, i64, i64)> = Default::default();
    for t in w.world.scheduled_ticks() {
        let e = by.entry(t.block).or_insert((0, i64::MAX, i64::MIN));
        e.0 += 1;
        e.1 = e.1.min(t.time);
        e.2 = e.2.max(t.time);
    }
    println!("seed {seed}: time {}, ticks by block (count, first due, last due): {by:?}", w.world.time);
}
