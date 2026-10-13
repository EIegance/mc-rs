//! Differential test (D167): maps (`maps`: ScenarioMaps). An empty map used in the air makes `map_0` around the player; held
//! selected it is painted from the terrain a few columns a tick and streamed to him (the map packet 131: the scale, the
//! decorations, one column a tick); an item frame takes it (the frame's own marker, the update to every player each 10 ticks,
//! a second player a holder too); the other empty map makes `map_1`; the player walks along a stone strip with it (his marker
//! moves, the colours change). Both connections, every entity's state, the first player's state and save data and the save
//! data of both maps (`mapnbt`) match the original's (oracle/golden/worldmaps.golden).

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

#[test]
fn maps_match_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run: &mut Run, t: i32| {
            for r in run.records.iter().filter(|r| r.op == "mapnbt").cloned().collect::<Vec<_>>() {
                if t != 299 {
                    continue;
                }
                let id = r.v(0).i();
                let m = run.server.world.maps.get(&id).unwrap_or_else(|| panic!("map_{id} does not exist"));
                let ours = mc_core::nbt::write_ref(&mc_jvm::JString::from(""), &m.to_nbt()).expect("encodes");
                assert!(ours == r.bytes(1), "tick {t}: the save data of map_{id} differs");
            }
        }),
        after: Box::new(|_, _| {}),
    };
    d164::run_scenario("worldmaps.golden", 300, "maps", hooks);
}
