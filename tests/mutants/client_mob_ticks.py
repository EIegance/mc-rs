"""Curated mutants of the client's mob ticks (enderman, snow golem, horse, spider; D237 follow-ups): the production lines.

Run: remote.py mutate tests/mutants/client_mob_ticks.py --test client/unused --vm gcp -n 4 -- --testpar "-p client -k client_mob_tests"
"""
CM = 'crates/mc-core/src/world/client_mobs.rs'
EN = 'crates/mc-core/src/entity.rs'
OA = 'crates/mc-core/src/world/old_ai.rs'
MB = 'crates/mc-core/src/world/mobs.rs'
NE = 'crates/client/src/net_client/entities.rs'
SE = 'crates/client/src/scene_entities.rs'
MUTS = [
    # the enderman's tick on a client
    (CM, 'if self.entity_in_water_or_rain(&c.base, &c.living) || c.base.on_fire_timer > 0 {', 'if self.entity_in_water_or_rain(&c.base, &c.living) && c.base.on_fire_timer > 0 {'),
    (CM, '            self.enderman_teleport(&mut c.base, &mut c.living);\n        }\n        if c.living.ender_angry', '            let _ = &c;\n        }\n        if c.living.ender_angry'),
    (CM, 'c.living.random.next_int_bounded(100) == 0 {\n            c.living.set_ender_angry(false);', 'c.living.random.next_int_bounded(100) == 1 {\n            c.living.set_ender_angry(false);'),
    (CM, 'if c.living.ender_angry && !c.ender.attacked_by_player &&', 'if !c.ender.attacked_by_player &&'),
    (CM, 'let y = c.base.y + r.next_double() * c.base.height as f64 - 0.25;', 'let y = c.base.y + r.next_double() * c.base.height as f64 - 0.5;'),
    # the snow golem's trail
    (CM, 'self.get_biome(x, z).temperature < 0.8f32 && crate::block_logic', 'self.get_biome(x, z).temperature < 2.5f32 && crate::block_logic'),
    (CM, 'let x = floor_d(c.base.x + ((i % 2 * 2 - 1) as f32 * 0.25f32) as f64);', 'let x = floor_d(c.base.x + ((i % 2 * 2 - 1) as f32 * 0.75f32) as f64);'),
    (CM, 'MobKind::SnowGolem => self.snow_golem_client_tick(c),', 'MobKind::SnowGolem => {}'),
    # MobEntity.baseTick's ambient timer on a client
    (CM, 'if c.living.random.next_int_bounded(1000) < delay {\n                c.mob.ambient_sound_delay = -c.living.ambient_interval;', 'if c.living.random.next_int_bounded(1000) <= delay {\n                c.mob.ambient_sound_delay = -c.living.ambient_interval;'),
    (CM, 'c.mob.ambient_sound_delay += 1;\n            if c.living.random.next_int_bounded(1000)', 'c.mob.ambient_sound_delay += 2;\n            if c.living.random.next_int_bounded(1000)'),
    (MB, 'if self.remote_mob_move {\n            // the client plays it itself', 'if false {\n            // the client plays it itself'),
    (MB, 'if horse_before.is_some() {\n            c.living.horse = horse_before;\n        }', 'if horse_before.is_some() {\n            let _ = &horse_before;\n        }'),
    (CM, '        l.horse = before;\n', ''),
    # the horse
    (CM, '                Self::horse_mob_tick_pre(&mut c.living);\n            }', '                let _ = &c;\n            }'),
    (CM, 'c.living.horse.as_mut().expect("a horse").anim_driven = true;', 'c.living.horse.as_mut().expect("a horse").anim_driven = false;'),
    (CM, 'Self::horse_tick_tail(&mut c.living, true);', 'let _ = &c;'),
    ('crates/mc-core/src/world/horses.rs', 'if h.rear_counter > 8 {', 'if h.rear_counter > 9 {'),
    (EN, 'self.grass_anim += (1.0f32 - self.grass_anim) * 0.4f32 + 0.05f32;', 'self.grass_anim += (1.0f32 - self.grass_anim) * 0.5f32 + 0.05f32;'),
    (EN, '            self.grass_anim = 0.0f32;\n            self.angry_anim +=', '            self.angry_anim +='),
    (EN, 'self.eating_anim += (1.0f32 - self.eating_anim) * 0.7f32 + 0.05f32;', 'self.eating_anim += (1.0f32 - self.eating_anim) * 0.6f32 + 0.05f32;'),
    (EN, 'if self.flag(64) {\n            self.last_grass_anim = 0.0f32;', 'if self.flag(32) {\n            self.last_grass_anim = 0.0f32;'),
    # the enderman's teleport: the trail and the sounds
    (OA, 'let t = i as f64 / (128 - 1) as f64;', 'let t = i as f64 / 128.0;'),
    (OA, 'let vx = (r.next_float() - 0.5f32) * 0.2f32;', 'let vx = (r.next_float() - 0.5f32) * 0.3f32;'),
    (OA, 'let py = oy + (e.y - oy) * t + r.next_double() * e.height as f64;', 'let py = oy + (e.y - oy) * t + r.next_double() * e.width as f64;'),
    (OA, 'name: "mob.endermen.portal", pos: (ox, oy, oz), volume: 1.0, pitch: 1.0 });', 'name: "mob.endermen.portal", pos: (e.x, e.y, e.z), volume: 1.0, pitch: 1.0 });'),
    (OA, 'if self.remote_mob_move {\n                self.remote_particles.push(super::client_ticks::ClientParticle { name: "portal"', 'if false {\n                self.remote_particles.push(super::client_ticks::ClientParticle { name: "portal"'),
    # the data -> state side
    (NE, 'put("blockmeta", byte(d, 17).unwrap_or(0).to_string());', 'put("blockmeta", "0".to_string());'),
    (NE, '"spider" | "cavespider" => put("climbing", (byte(d, 16).unwrap_or(0) & 1).to_string()),', '"spider" | "cavespider" => put("climbing", (byte(d, 16).unwrap_or(0) & 2).to_string()),'),
    (NE, 'new.mob.ambient_sound_delay = old.mob.ambient_sound_delay;', 'let _ = &old;'),
    (NE, '(n.rear_counter, n.cooldown, n.angry_anim, n.last_angry_anim) = (o.rear_counter, o.cooldown, o.angry_anim, o.last_angry_anim);', '(n.cooldown, n.angry_anim) = (o.cooldown, o.angry_anim);'),
    (NE, '(n.grass_anim, n.last_grass_anim, n.eating_anim, n.last_eating_anim, n.anim_driven) =\n                        (o.grass_anim, o.last_grass_anim, o.eating_anim, o.last_eating_anim, o.anim_driven);', '(n.grass_anim, n.last_grass_anim, n.anim_driven) =\n                        (o.grass_anim, o.last_grass_anim, o.anim_driven);'),
    (NE, 'r.data.insert(18, SyncedValue::Byte(m.living.ender_angry as i8));', 'let _ = &r.data;'),
    (SE, 'm.ender.carried_meta = s.i("blockmeta", 0);', 'm.ender.carried_meta = 0;'),
    (SE, 'MobKind::Spider | MobKind::CaveSpider => m.living.climbing_wall = s.b("climbing"),', 'MobKind::Spider | MobKind::CaveSpider => m.living.climbing_wall = false,'),
]
