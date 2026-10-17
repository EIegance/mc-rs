//! `World::explode_full`'s fire flag (B2, mutation campaign). A ghast's fireball (and a bed in the Nether) explodes flaming: the air
//! the blast reached over a block that renders solid catches fire on `nextInt(3) == 0` of the explosion's own Random, which the original
//! seeds from the clock, so no golden can hold it (the scenarios stand on glass). The flag is pinned here instead: with it a blast over
//! stone leaves fires, without it none.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::world::{ChunkSource, World};

fn stone_plain() -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::new(3, WorldGeneratorType::Default, false)));
    for cx in -2..=2 {
        for cz in -2..=2 {
            w.load_chunk(cx, cz);
        }
    }
    for x in -12..=12 {
        for z in -12..=12 {
            for y in 56..=60 {
                w.set_block_with_metadata(x, y, z, 1, 0, 2);
            }
            for y in 61..=75 {
                w.set_block_with_metadata(x, y, z, 0, 0, 2);
            }
        }
    }
    w
}

fn fires(w: &mut World) -> usize {
    let mut n = 0;
    for x in -12..=12 {
        for z in -12..=12 {
            for y in 56..=75 {
                if w.get_block(x, y, z) == 51 {
                    n += 1;
                }
            }
        }
    }
    n
}

#[test]
fn a_flaming_blast_over_stone_lights_fires() {
    let mut w = stone_plain();
    w.explode_full(None, 0.5, 62.0, 0.5, 4.0, false, true);
    let n = fires(&mut w);
    assert!(n > 0, "a flaming blast of power 4 over stone leaves fires: {n}");
}

#[test]
fn a_blast_without_the_flag_lights_none() {
    let mut w = stone_plain();
    w.explode_full(None, 0.5, 62.0, 0.5, 4.0, false, false);
    assert_eq!(fires(&mut w), 0);
}

#[test]
fn a_flaming_blast_lights_nothing_over_glass() {
    // (the scenarios' stage: glass does not render solid, so the golden does not depend on the explosion's Random)
    let mut w = stone_plain();
    for x in -12..=12 {
        for z in -12..=12 {
            w.set_block_with_metadata(x, 60, z, 20, 0, 2);
        }
    }
    w.explode_full(None, 0.5, 62.0, 0.5, 4.0, false, true);
    assert_eq!(fires(&mut w), 0);
}

#[test]
fn a_ghasts_fireball_explodes_flaming() {
    // (`FireballEntity.onImpact`: `newExplosion(null, x, y, z, power, true, mobGriefing)`: flaming whatever the rule)
    use mc_core::entity::Entity;
    for griefing in [true, false] {
        let mut w = stone_plain();
        w.do_mob_spawning = false;
        w.mob_griefing = griefing;
        let mut f = w.probe_projectile(0, None, 0.5, 62.0, 0.5, 0.0, -1.0, 0.0);
        f.explosion_power = 4;
        assert!(w.add_entity(Entity::Fireball(f)));
        for _ in 0..8 {
            w.tick_sandbox(Vec::new());
        }
        assert!(!w.entity_map.values().any(|e| matches!(e, Entity::Fireball(_))), "the fireball exploded (griefing {griefing})");
        let n = fires(&mut w);
        assert!(n > 0, "the blast lit fires (griefing {griefing}): {n}");
    }
}
