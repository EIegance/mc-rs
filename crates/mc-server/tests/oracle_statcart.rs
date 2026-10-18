//! Differential test (A1, the statistics and achievements the server sends: packet 200): `statcart` (ScenarioStatcart,
//! oracle/golden/worldstatcart.golden). The minecart kilometre ("onARail"): once the rider is 1000 blocks (squared distance
//! 1000000, float arithmetic, three axes) from the block where the ride's first moving tick was, the achievement is sent on every
//! tick it moves. The probe sets the player's private start position (`mcstart`) 999 blocks behind and gives the cart its speed
//! (`mcvel`); the player gets off (the start position is cleared); a second ride sends nothing, until the start position is set
//! 599 blocks behind in x, 640 above and 480 ahead in z (squared distance 998801) and the cart moves one block more (exactly 1000000). Both connections, every entity's state and the
//! player's save data match the original's.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_core::entity::Entity;

#[test]
fn statcart_matches_oracle() {
    let before = Box::new(|run: &mut common::Run, t: i32| {
        // a minecart's velocity set by the probe (`mcvel i:tick i:networkId d:vx d:vy d:vz`)
        for r in run.records.iter().filter(|r| r.op == "mcvel" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let nid = r.v(1).i();
            let id = *run.server.world.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| id).expect("the minecart");
            let b = run.server.world.entity_map.get_mut(&id).expect("the minecart").base_mut();
            (b.velocity_x, b.velocity_y, b.velocity_z) = (r.v(2).d(), r.v(3).d(), r.v(4).d());
        }
        // the player's private minecartTravelStartPos (`mcstart i:tick i:x i:y i:z`)
        for r in run.records.iter().filter(|r| r.op == "mcstart" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let eid = run.eid;
            if let Some(Entity::Player(p)) = run.server.world.entity_map.get_mut(&eid) {
                p.minecart_travel_start = Some((r.v(1).i(), r.v(2).i(), r.v(3).i()));
            }
        }
    });
    let hooks = d164::Hooks { before, after: Box::new(|_, _| {}) };
    d164::run_scenario("worldstatcart.golden", 120, "statcart", hooks);
}
