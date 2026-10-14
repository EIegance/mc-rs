"""D172 survivors outside oracle_silverfish / oracle_cavespider: spawner NBT, spawner weighted pick, spawn egg 59.

Copied from tests/mutants/D172_mobs.py (survivors 0, 1, 2, 8, 18 in U:\\mcwt\\reports\\D172_mobs-20261013-201755).
"""
MUTS = [
    # crates/mc-core/src/block_entity.rs:64
    ('crates/mc-core/src/block_entity.rs', '        let weight = n.get_int("Weight").unwrap_or(0);', '        let weight = n.get_int("Weight").unwrap_or(1);'),
    # crates/mc-core/src/block_entity.rs:86
    ('crates/mc-core/src/block_entity.rs', '                1 => "MinecartChest".into(),', '                2 => "MinecartChest".into(),'),
    # crates/mc-core/src/block_entity.rs:458
    ('crates/mc-core/src/block_entity.rs', '                        nbt.put("SpawnData", Nbt::Compound(p.copy()));', '                        // (mutant: deleted)'),
    # crates/mc-core/src/world/mob_spawner.rs:135
    ('crates/mc-core/src/world/mob_spawner.rs', '                if r < 0 {', '                if r <= 0 {'),
    # crates/mc-core/src/world/spawn_eggs.rs:68
    ('crates/mc-core/src/world/spawn_eggs.rs', '            59 => MobKind::CaveSpider,', '            60 => MobKind::CaveSpider,'),
]
