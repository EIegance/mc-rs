"""Mutants of slice 1.3b (server side): the dragon parts in water (oracle_dragonwater), the shared checkWaterCollisions (also
oracle_squidocean for the living entities). Run: remote.py mutate tests/mutants/S13b_followups.py --test mc-server/oracle_dragonwater
--test mc-server/oracle_squidocean -n 2 --vm gcp"""
D = 'crates/mc-core/src/world/dragon.rs'
E = 'crates/mc-core/src/entity.rs'
M = 'crates/mc-core/src/world/mobs.rs'
MUTS = [
    # the parts' Randoms: the dragon's seed plus one for each part in construction order
    (E, 'DragonPart::new(6.0, 6.0, seed + 1),', 'DragonPart::new(6.0, 6.0, seed + 2),'),
    (E, 'DragonPart::new(8.0, 8.0, seed + 2),', 'DragonPart::new(8.0, 8.0, seed + 3),'),
    (E, 'DragonPart::new(4.0, 4.0, seed + 3),', 'DragonPart::new(4.0, 4.0, seed + 4),'),
    (E, 'DragonPart::new(4.0, 4.0, seed + 5),', 'DragonPart::new(4.0, 4.0, seed + 6),'),
    (E, 'DragonPart::new(4.0, 4.0, seed + 7),', 'DragonPart::new(4.0, 4.0, seed + 6),'),
    (E, 'first_tick: true, random: mc_jvm::JavaRandom::new(seed) }', 'first_tick: false, random: mc_jvm::JavaRandom::new(seed) }'),
    # the part as a plain entity
    (D, '            (e.x, e.y, e.z) = (p.x, p.y, p.z);', '            // (mutant: deleted)'),
    (D, '            e.shape = p.shape;', '            // (mutant: deleted)'),
    (D, '            (e.velocity_x, e.velocity_y, e.velocity_z) = p.velocity;', '            // (mutant: deleted)'),
    (D, '            e.first_tick = p.first_tick;', '            e.first_tick = false;'),
    (D, '            p.velocity = (e.velocity_x, e.velocity_y, e.velocity_z);', '            // (mutant: deleted)'),
    (D, '            self.check_water_collisions(&mut e, &mut p.in_water, &p.random, true);', '            // (mutant: deleted)'),
    (D, '        d.parts[k].first_tick = false;', '        // (mutant: deleted)'),
    # World.tickEntity: a NaN yaw / pitch of a mob goes back to the last one (the second dragon flies from its own target: a NaN velocity)
    ('crates/mc-core/src/world/entities.rs', '                        m.base.yaw = m.living.last_yaw;\n                    }\n                }\n                Entity::Bat(m) => {', '                        m.base.yaw = m.base.yaw;\n                    }\n                }\n                Entity::Bat(m) => {'),
    # checkWaterCollisions
    (M, '            if !*in_water && !e.first_tick {', '            if !*in_water {'),
    (M, '            if !*in_water && !e.first_tick {', '            if !e.first_tick {'),
    (M, '                let pitch = 1.0f32 + (random.next_float() - random.next_float()) * 0.4f32;', '                let pitch = 1.0f32 + (random.next_float() - random.next_float()) * 0.5f32;'),
    (M, '                let n = 1.0f32 + e.width * 20.0f32;', '                let n = 1.0f32 + e.width * 21.0f32;'),
    (M, '                    let dvy = random.next_float() * 0.2f32;', '                    let dvy = 0.0f32;'),
    (M, '            *in_water = true;', '            *in_water = false;'),
    (M, '        } else {\n            *in_water = false;\n        }', '        } else {\n        }'),
]
