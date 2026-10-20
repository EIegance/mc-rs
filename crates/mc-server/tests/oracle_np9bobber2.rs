//! Differential test (NP9): a burning fishing bobber crosses the End's end portal block into a rainy overworld, and a second one meets fire
//! there (`np9bobber2`: ScenarioNp9bobber2): the rest of `Entity.move` in the destination finds the first wet and burning and puts it out
//! (`random.fizz`), the second in a fire source. Every packet, the player's state, the entities and Randoms of all three worlds match the
//! original's (oracle/golden/worldnp9bobber2.golden).

mod common;
use common::dims::run_dims;
use common::Ticks;
use mc_core::entity::Entity;

#[test]
fn np9_burning_bobber_in_the_rain_matches_oracle() {
    let seen = run_dims(
        "worldnp9bobber2.golden",
        70,
        &mut |run, t| {
            // `setOnFireFor(5)` of the bobber the probe made (`dent i:tick i:dim i:190 d:x d:y d:z d:0 d:0 d:0 i:2`)
            let burning: Vec<i32> = run.records.at_tick(t).filter(|r| r.op == "dent" && r.v(0).i() == t && r.v(2).i() == 190 && r.v(9).i() == 2).map(|r| r.v(1).i()).collect();
            for dim in burning {
                run.server.world_edit_in_at(dim, t, |w| {
                    let id = *w.entity_order.iter().rev().find(|id| matches!(w.entity_map[*id], Entity::Bobber(_))).expect("the bobber");
                    if let Some(Entity::Bobber(b)) = w.entity_map.get_mut(&id) {
                        b.base.on_fire_timer = 100;
                    }
                });
            }
        },
        &mut |_run, _t| {},
    );
    eprintln!("np9bobber2: {seen:?}");
    assert!(seen.hops >= 2, "the player changed dimension {} times", seen.hops);
    eprintln!("np9bobber2: {} packets in 70 ticks identical", seen.packets);
}
