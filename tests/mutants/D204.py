"""D204 mutants (mutgen's first pass was mostly the scripted-run harness; these are the lines the fixes stand on):
cargo test --release -p mc-core --test tnt_live_craters && cargo test --release -p client an_explosion"""
MUTS = [
    # live play seeds World.random, Math.random and Explosion's Random from the clock
    ('crates/mc-core/src/world.rs', '        self.random.set_seed(seed ^ 0x0005_DEEC_E66D ^ 0x3C01);', '        // (mutant: deleted)'),
    ('crates/mc-core/src/world.rs', '        self.math_random = JavaRandom::new(seed ^ 0x0005_DEEC_E66D ^ 0x3C02);', '        // (mutant: deleted)'),
    ('crates/mc-core/src/world.rs', '        self.explosion_random = JavaRandom::new(seed ^ 0x0005_DEEC_E66D ^ 0x3C03);', '        // (mutant: deleted)'),
    ('crates/mc-core/src/world.rs', '        self.live_seed = Some(seed);\n        // `World.random`', '        self.live_seed = None;\n        // `World.random`'),
    # a live TNT keeps its own hop (only the oracle pins it)
    ('crates/mc-core/src/world/entities.rs', '            Some(Entity::PrimedTnt(_)) if self.live_seed.is_some() => {}', '            Some(Entity::PrimedTnt(_)) if self.live_seed.is_none() => {}'),
    ('crates/mc-core/src/world/entities.rs', '            Some(Entity::PrimedTnt(_)) if self.live_seed.is_some() => {}', '            Some(Entity::PrimedTnt(_)) if false => {}'),
    # the explosion packet's cells are absolute; the player's push is added as it is
    ('crates/client/src/net_client/mod.rs', '        let at = (b.x, b.y, b.z);\n        chunks::set_block', '        let at = (b.x + p.x as i32, b.y + p.y as i32, b.z + p.z as i32);\n        chunks::set_block'),
    ('crates/client/src/net_client/mod.rs', '        let at = (b.x, b.y, b.z);\n        chunks::set_block', '        let at = (b.x, b.y + 1, b.z);\n        chunks::set_block'),
    ('crates/client/src/net_client/mod.rs', 'velocity: (p.playerVelocityX, p.playerVelocityY, p.playerVelocityZ) }', 'velocity: (p.playerVelocityX, p.playerVelocityZ, p.playerVelocityY) }'),
    ('crates/client/src/game/remote.rs', '    b.base.velocity_x += v.0 as f64;', '    b.base.velocity_x -= v.0 as f64;'),
    ('crates/client/src/game/remote.rs', '    b.base.velocity_y += v.1 as f64;', '    b.base.velocity_y = v.1 as f64;'),
    ('crates/client/src/game/remote.rs', '    b.base.velocity_z += v.2 as f64;', '    b.base.velocity_z += v.1 as f64;'),
]
