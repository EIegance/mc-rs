//! Differential test (portal-linking soak; oracle/golden/worldportalsoak.golden, ScenarioPortalsoak): a creative flier (and, for two
//! crossings, a survivor) is teleported into lit portals of both worlds over 1800 ticks, with portals built, broken, moved, just
//! inside and just outside the 128-block search of `PortalForcer.findNetherPortal`, platforms made in solid rock, an item and a pig
//! sent through, and the cache (keyed by the entity's block column in the destination, renewed by a hit, purged after 600 ticks
//! unused) answering for portals that are gone. Every packet, every entity, both forcers' caches each tick and the blocks round each
//! arrival match the original's.

mod common;
use common::nether::run_nether;
use common::Ticks;

type Cache = Vec<(i64, i32, i32, i32, i64)>;

fn want_cache(r: &mc_golden::Record) -> Cache {
    let n = (r.tokens.len() - 3) / 5;
    (0..n).map(|j| (r.v(2 + 5 * j).l(), r.v(3 + 5 * j).i(), r.v(4 + 5 * j).i(), r.v(5 + 5 * j).i(), r.v(6 + 5 * j).l())).collect()
}

fn region_hash(w: &mut mc_core::world::World, height: i32, cx0: i32, cz0: i32) -> (i32, i64) {
    let (mut loaded, mut h) = (0, 17i64);
    for cx in cx0 - 2..=cx0 + 2 {
        for cz in cz0 - 2..=cz0 + 2 {
            if !w.has_chunk(cx, cz) {
                continue;
            }
            loaded += 1;
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..height {
                        let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                        h = h.wrapping_mul(1000003).wrapping_add((w.get_block(wx, y, wz) * 16 + w.get_block_metadata(wx, y, wz)) as i64);
                    }
                }
            }
        }
    }
    (loaded, h)
}

#[test]
fn portalsoak_matches_oracle() {
    let mut exp: [Cache; 2] = [Vec::new(), Vec::new()];
    let mut exp_rand = (0i64, 0i64);
    let mut hashes = 0;
    let mut changes = 0;
    let (total, in_nether) = run_nether("worldportalsoak.golden", 1800, &["*"], &mut |run, t| {
        for r in run.records.at_tick(t).filter(|r| r.op == "pcache" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            exp[if r.v(1).i() == 0 { 0 } else { 1 }] = want_cache(&r);
            changes += 1;
        }
        for r in run.records.at_tick(t).filter(|r| r.op == "mrand" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            exp_rand = (r.v(1).l(), r.v(2).l());
        }
        assert_eq!((run.server.world.math_random.internal_seed(), run.server.world.entity_randoms), exp_rand, "tick {t}: Math.random's seed, Randoms made");
        let have0 = run.server.world.portal_forcer.cache_snapshot();
        assert_eq!(have0, exp[0], "tick {t}: the overworld forcer's cache");
        let have1 = run.server.with_nether(|w| w.portal_forcer.cache_snapshot());
        assert_eq!(have1, exp[1], "tick {t}: the Nether forcer's cache");
        for r in run.records.at_tick(t).filter(|r| r.op == "phash" && r.v(0).i() == t).cloned().collect::<Vec<_>>() {
            let (dim, cx, cz) = (r.v(1).i(), r.v(2).i(), r.v(3).i());
            let (loaded, h) = if dim == 0 { region_hash(&mut run.server.world, 256, cx, cz) } else { run.server.with_nether(|w| region_hash(w, 128, cx, cz)) };
            assert_eq!((loaded, h), (r.v(4).i(), r.v(5).l()), "tick {t}: the blocks round the arrival in dimension {dim} (chunk {cx},{cz}): loaded chunks, hash");
            hashes += 1;
        }
    });
    eprintln!("portalsoak: {total} packets in 1800 ticks identical ({in_nether} ticks in the Nether), {changes} cache changes, {hashes} region hashes");
}
