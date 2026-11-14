//! Differential test (AUTOSAVE-DIRTY; oracle/golden/worldchunksave.golden, ScenarioChunksave): which chunks the autosave writes.
//! `ServerChunkCache.save(true)` writes a chunk when `WorldChunk.shouldSave(true)`: `dirty` (a block, metadata or light write, the height
//! map, `populateChunk`, `World.notifyBlockEntityChanged`), or `lastSaveHadEntities` with the world time moved on since `lastSaveTime`; the
//! save sets `lastSaveTime`, `lastSaveHadEntities` (an entity was written) and clears `dirty`. The probe records the three fields of every
//! loaded chunk around two autosaves (900, 1800) of a world where a chest, a stone cube, a wool block and two pigs are placed and a
//! chest gets an item; the port's chunks have the same flags at every one of those ticks, and everything else the generic replay
//! compares (both connections, every entity's state) matches too.

mod common;
use common::*;
#[path = "common/d164.rs"]
mod d164;

use mc_core::item::ItemStack;

#[test]
fn chunksave_matches_oracle() {
    let hooks = d164::Hooks {
        before: Box::new(|run, t| {
            // the probe's first act: the flag the generation's entities left on the chunks is cleared (`ScenarioChunksave`: i == 1), within its
            // window around the player's chunk (the probe's `cflags` header names it)
            if t == 1 {
                let head = run.records.iter().find(|r| r.op == "cflags").expect("the header").clone();
                let (pcx, pcz, win) = (head.v(2).i(), head.v(3).i(), head.v(4).i());
                let keys: Vec<(i32, i32)> = run.server.world.chunk_map().keys().copied().collect();
                for k in keys {
                    if (k.0 - pcx).abs() <= win && (k.1 - pcz).abs() <= win {
                        run.server.world.chunk_mut(k.0, k.1).unwrap().last_save_had_entities = false;
                    }
                }
            }
            // `ChestBlockEntity.setItem` (`cset i:tick i:x i:y i:z i:slot i:item i:count`), between ticks
            let recs: Vec<_> = run.records.at_tick(t).filter(|r| r.op == "cset" && r.v(0).i() == t).cloned().collect();
            for r in recs {
                let (x, y, z, slot, item, count) = (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).i(), r.v(6).i());
                run.server.world_edit_at(t, |w| w.chest_set_item(x, y, z, slot, ItemStack::new(item, count, 0)));
            }
        }),
        after: Box::new(|run, t| {
            // MinecraftServer.tick: every 900 ticks the chunks are saved (this server has no storage: only the flags a save leaves)
            if t % 900 == 0 {
                let picked = run.server.world.autosave_flags_only();
                eprintln!("autosave at {t}: {} of {} chunks picked", picked.len(), run.server.world.chunk_map().len());
            }
            // the probe's snapshot of iteration t + 1 is the state after tick t
            let want: Vec<_> = run.records.at_tick(t + 1).filter(|r| r.op == "cf").cloned().collect();
            if want.is_empty() {
                return;
            }
            // (the probe looks at the chunks within a window of the player's chunk: `cflags i:tick i:count i:cx i:cz i:window`)
            let head = run.records.at_tick(t + 1).find(|r| r.op == "cflags").expect("the header").clone();
            let (pcx, pcz, win) = (head.v(2).i(), head.v(3).i(), head.v(4).i());
            let mut have: Vec<(i32, i32, i32, i32, i64)> = run
                .server
                .world
                .chunk_map()
                .iter()
                .filter(|(&(cx, cz), _)| (cx - pcx).abs() <= win && (cz - pcz).abs() <= win)
                .map(|(&(cx, cz), c)| (cx, cz, c.dirty as i32, c.last_save_had_entities as i32, c.last_save_time))
                .collect();
            have.sort();
            let want: Vec<(i32, i32, i32, i32, i64)> = want.iter().map(|r| (r.v(1).i(), r.v(2).i(), r.v(3).i(), r.v(4).i(), r.v(5).l())).collect();
            let mut msgs: Vec<String> = Vec::new();
            if have.len() != want.len() {
                msgs.push(format!("tick {t}: {} chunks loaded, the original has {}", have.len(), want.len()));
            }
            let dirty_have = have.iter().filter(|c| c.2 == 1).count();
            let dirty_want = want.iter().filter(|c| c.2 == 1).count();
            let ents_have = have.iter().filter(|c| c.3 == 1).count();
            let ents_want = want.iter().filter(|c| c.3 == 1).count();
            msgs.push(format!("tick {t}: {} chunks, dirty {dirty_have} (original {dirty_want}), with entities {ents_have} (original {ents_want})", have.len()));
            let mut diffs = msgs.len() - 1;
            for (h, w) in have.iter().zip(want.iter()) {
                if h != w {
                    if diffs < 14 {
                        let listed = run.server.world.entity_sections.get(&(w.0, w.1)).map_or(0, |s| s.iter().map(|l| l.len()).sum::<usize>());
                        msgs.push(format!("tick {t}: chunk ({}, {}): (dirty, entities, lastSaveTime) have ({}, {}, {}), original ({}, {}, {}); {listed} entities listed", w.0, w.1, h.2, h.3, h.4, w.2, w.3, w.4));
                    }
                    diffs += 1;
                }
            }
            // (a passing run's stderr is not shown by the runner: the details travel in the panic message)
            if diffs != 0 {
                panic!("the chunk flags differ from the original's:\n{}", msgs.join("\n"));
            }
        }),
    };
    d164::run_scenario("worldchunksave.golden", 1810, "chunksave", hooks);
}
