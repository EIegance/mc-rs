"""Q26 mutants (client render gaps: the angry enderman's shake and its pinned Random, the converting zombie's turn, the brightness of
the dying / hurt overlay). The GL-only parts (which kind takes the shake, the overlay colour, the wolf shade) are covered by the screens
suite (occl_zoo*, ents_hurt, ents_states), not by a unit test.

Run: remote.py mutate tests/mutants/Q26_render_gaps.py --test client/unused --vm oracle -n 2 -- --testpar "-p client -k entity_render::tests"
"""
ER = 'crates/client/src/entity_render.rs'
MUTS = [
    # the shake: dz sign, the 0.02 factor, the draw order (dz first), the pin of the seed
    (ER, 'let dz = d.2 + r.next_gaussian() * var10;', 'let dz = d.2 - r.next_gaussian() * var10;'),
    (ER, 'let var10 = 0.02;', 'let var10 = 0.2;'),
    (ER, 'let dx = d.0 + r.next_gaussian() * var10;\n        let dz = d.2 + r.next_gaussian() * var10;', 'let dz = d.2 + r.next_gaussian() * var10;\n        let dx = d.0 + r.next_gaussian() * var10;'),
    (ER, 'ENDERMAN_SEED.with(|s| s.set(Some(seed)));', 'ENDERMAN_SEED.with(|s| s.set(None));'),
    (ER, 'if let Some(seed) = ENDERMAN_SEED.with(|s| s.get()) {\n        ENDERMAN_RANDOM.with(|r| r.set_seed(seed));', 'if let Some(seed) = ENDERMAN_SEED.with(|s| s.get()) {\n        let _ = seed;'),
    # the brightness: blaze and magma cube are full bright, the rest ask the cell
    (ER, 'if matches!(k, Kind::Blaze | Kind::MagmaCube { .. }) {\n        1.0', 'if matches!(k, Kind::MagmaCube { .. }) {\n        1.0'),
    (ER, '    } else {\n        world()\n    }', '    } else {\n        1.0\n    }'),
    # the converting turn: pigmen too, the 3.25 factor, the quarter turn
    (ER, 'Kind::ZombiePigman { converting: true } | Kind::ZombieVillager { converting: true } = k {\n        (mc_jvm', 'Kind::ZombieVillager { converting: true } = k {\n        (mc_jvm'),
    (ER, 'ticks as f64 * 3.25) * std::f64::consts::PI * 0.25) as f32\n    } else {', 'ticks as f64 * 3.5) * std::f64::consts::PI * 0.25) as f32\n    } else {'),
    (ER, 'std::f64::consts::PI * 0.25) as f32\n    } else {\n        0.0', 'std::f64::consts::PI * 0.5) as f32\n    } else {\n        0.0'),
]
