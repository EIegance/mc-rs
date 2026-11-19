//! The records of the T3 scenario (`ScenarioLoadedge`) the stage driver replays: `lmap i:tick i:id i:scale i:cx i:cz` (map data made
//! as the empty map does, with a scale) and `lmob i:tick i:kind d:x d:y d:z f:yaw` (a mob added, not initialized); and the check of
//! `lchunks i:tick i:n (i:cx i:cz){n}`, the overworld's loaded chunks in `ServerChunkCache.chunks` order.

use crate::common::*;
use mc_core::entity::{Entity, MobKind};

/// Replays this tick's records (before the tick).
pub fn apply(run: &mut Run, t: i32) {
    let recs: Vec<_> = run.records.at_tick(t).filter(|r| matches!(r.op.as_str(), "lmap" | "lmob" | "lload") && r.v(0).i() == t).cloned().collect();
    for r in recs {
        match r.op.as_str() {
            // a chunk the probe read (`getChunk` loads it)
            "lload" => {
                let (cx, cz) = (r.v(1).i(), r.v(2).i());
                run.server.world_edit_at(t, |w| w.load_chunk(cx, cz));
            }
            "lmap" => {
                let id = r.v(1).i();
                // (`SavedDataStorage.getNextCount("map")`)
                let w = &mut run.server.world;
                w.map_count = Some(match w.map_count {
                    None => 0,
                    Some(c) => c.wrapping_add(1),
                });
                assert_eq!(w.map_count.map(i32::from), Some(id), "tick {t}: the next map id");
                w.maps.insert(
                    id,
                    mc_core::world::MapData {
                        center_x: r.v(3).i(),
                        center_z: r.v(4).i(),
                        dimension: w.dimension as i8,
                        scale: r.v(2).i() as i8,
                        colors: vec![0; 16384],
                        holders: Vec::new(),
                        decorations: Vec::new(),
                        dirty: true,
                    },
                );
            }
            "lmob" => {
                let kind = match r.v(1).i() {
                    50 => MobKind::Creeper,
                    51 => MobKind::Skeleton,
                    52 => MobKind::Spider,
                    54 => MobKind::Zombie,
                    90 => MobKind::Pig,
                    91 => MobKind::Sheep,
                    92 => MobKind::Cow,
                    93 => MobKind::Chicken,
                    95 => MobKind::Wolf,
                    120 => MobKind::Villager,
                    k => panic!("mob kind {k} is not ported in the loadedge test"),
                };
                let (x, y, z, yaw) = (r.v(2).d(), r.v(3).d(), r.v(4).d(), r.v(5).f());
                let mut m = run.server.world.new_animal(kind, x, y, z);
                mc_core::world::World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
                assert!(run.server.add_entity_at(Entity::PathMob(Box::new(m)), t), "tick {t}: the mob is added");
            }
            other => unreachable!("{other}"),
        }
    }
}

/// The loaded chunks after tick `t` against the `lchunks` record in force at the probe's iteration `t + 1`.
#[allow(dead_code)]
pub fn compare_chunks(run: &Run, t: i32) {
    let Some(r) = run.records.iter().rfind(|r| r.op == "lchunks" && r.v(0).i() <= t + 1) else { return };
    let n = r.v(1).i() as usize;
    let want: Vec<(i32, i32)> = (0..n).map(|k| (r.v(2 + 2 * k).i(), r.v(3 + 2 * k).i())).collect();
    let have = run.server.world.chunk_list_order();
    if have != want.as_slice() {
        let hs: std::collections::HashSet<_> = have.iter().copied().collect();
        let ws: std::collections::HashSet<_> = want.iter().copied().collect();
        let mut only_have: Vec<_> = hs.difference(&ws).copied().collect();
        let mut only_want: Vec<_> = ws.difference(&hs).copied().collect();
        only_have.sort();
        only_want.sort();
        panic!(
            "tick {t}: the loaded chunks (record of tick {}): {} here, {} there; only here {:?}; only there {:?}; same set, order differs: {}",
            r.v(0).i(),
            have.len(),
            want.len(),
            only_have,
            only_want,
            hs == ws
        );
    }
}
