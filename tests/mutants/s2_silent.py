"""Curated mutants of the S2 silent client sounds: the orb's client path, the projectile ticks' mute, the mob listener gate.

Run: remote.py mutate tests/mutants/s2_silent.py --test client/unused --vm gcp -n 2 -- --testpar "-p client -k client_sound -k orb"
"""
OB = 'crates/mc-core/src/world/orbs.rs'
CT = 'crates/mc-core/src/world/client_ticks.rs'
MB = 'crates/mc-core/src/world/mobs.rs'
MUTS = [
    # the orb's sound on a client: the gate must stay (the server's path is `entity_notify`)
    (OB, '        if self.remote_mob_move {\n            return;\n        }\n        let (x, y, z) = (o.base.x, o.base.y - o.base.eye_height as f64, o.base.z);',
         '        if self.remote_mob_move && false {\n            return;\n        }\n        let (x, y, z) = (o.base.x, o.base.y - o.base.eye_height as f64, o.base.z);'),
    # the draws of the orb's sounds: the lava pitch and the move's fizz pitch are still drawn
    (OB, 'let pitch = 2.0f32 + o.random.next_float() * 0.4f32;', 'let pitch = 2.0f32;'),
    (OB, 'let pitch = 1.6f32 + (o.random.next_float() - o.random.next_float()) * 0.4f32;', 'let pitch = 1.6f32 + (o.random.next_float() * 0.0f32) * 0.4f32;'),
    (OB, 'o.base.velocity_x = ((o.random.next_float() - o.random.next_float()) * 0.2f32) as f64;', 'o.base.velocity_x = (o.random.next_float() * 0.2f32) as f64;'),
    (OB, 'o.base.velocity_y = 0.2f32 as f64;', 'o.base.velocity_y = 0.25f32 as f64;'),
    # the projectile ticks of a client are muted: a bobber's sounds too
    (CT, 'Entity::Firework(_) | Entity::Bobber(_) | Entity::Fireball(_) | Entity::EnderEye(_));',
         'Entity::Firework(_) | Entity::Fireball(_) | Entity::EnderEye(_));'),
    (CT, '        if muted {\n            self.remote_sounds.clear();\n        }', '        if false {\n            self.remote_sounds.clear();\n        }'),
    # the mob listener gate (`living_sound` on a client)
    (MB, "    pub(super) fn living_sound(&mut self, e: &EntityBase, name: &'static str, volume: f32, pitch: f32) {\n        if self.remote_mob_move {",
         "    pub(super) fn living_sound(&mut self, e: &EntityBase, name: &'static str, volume: f32, pitch: f32) {\n        if self.remote_mob_move && false {"),
]
