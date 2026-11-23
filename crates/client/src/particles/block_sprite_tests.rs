//! CPU audit 1123 #8: the distilled block-sprite list of layer 1 answers what the walk over every particle answers, through adds, ticks, removals and clears.

use super::*;
use mc_jvm::JavaRandom;

fn rnd() -> fx::Rnd<'static> {
    fx::Rnd { own: Box::leak(Box::new(JavaRandom::new(3))), math: Box::leak(Box::new(JavaRandom::new(4))) }
}

#[test]
fn the_distilled_list_equals_the_walk_through_adds_ticks_and_clears() {
    let mut pm = ParticleManager::new(11);
    let mut w = World::new(true);
    assert_eq!(pm.animated_block_sprites(), pm.animated_block_sprites_walk(), "empty");
    let names: [Option<&'static str>; 4] = [None, Some("stone"), Some("water_still"), Some("lava_flow")];
    for step in 0..120usize {
        match step % 7 {
            0..=3 => {
                let mut p = kinds::block(rnd(), 0.0, 64.0, 0.0, 0.0, 0.1, 0.0, names[step % 4]);
                p.lifetime = 1 + (step % 3) as i32;
                pm.add(p);
            }
            4 => pm.tick(&mut w, None),
            5 if step % 35 == 5 => pm.clear(),
            _ => {
                // a particle that does not draw from the block atlas (a smoke puff is layer 0; a layer 1 foreign one is made by hand)
                pm.add(kinds::smoke(rnd(), 0.0, 64.0, 0.0, 0.0, 0.0, 0.0, 1.0));
            }
        }
        assert_eq!(pm.animated_block_sprites(), pm.animated_block_sprites_walk(), "step {step}");
        let distinct: std::collections::HashSet<_> = pm.layers[1].iter().filter_map(|p| match p.surface {
            fx::Surface::Block(n) => Some(n),
            _ => None,
        }).collect();
        if !pm.l1_foreign {
            assert_eq!(pm.l1_surfaces.iter().copied().collect::<std::collections::HashSet<_>>(), distinct, "step {step}");
        }
    }
    // a foreign surface in layer 1 means every sprite
    let mut p = kinds::block(rnd(), 0.0, 64.0, 0.0, 0.0, 0.0, 0.0, Some("stone"));
    p.surface = fx::Surface::Sheet;
    pm.clear();
    pm.add(p);
    assert!(pm.l1_foreign || { pm.animated_block_sprites(); pm.l1_foreign });
    assert_eq!(pm.animated_block_sprites(), pm.animated_block_sprites_walk());
}
