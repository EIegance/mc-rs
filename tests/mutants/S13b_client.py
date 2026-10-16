"""Mutants of slice 1.3b (client side): EmitterParticle and the integrated server's created world. Run: remote.py mutate
tests/mutants/S13b_client.py --cmd "cargo test -p client --release -- emitter_tests created_for_the_integrated" -n 2 --vm gcp"""
K = 'crates/client/src/particles/kinds.rs'
P = 'crates/client/src/particles/mod.rs'
W = 'crates/client/src/world_load.rs'
MUTS = [
    (K, '        let var2 = (rnd.next_float() * 2.0f32 - 1.0f32) as f64;', '        let var2 = (rnd.next_float() * 2.0f32 - 0.9f32) as f64;'),
    (K, '        if var2 * var2 + var4 * var4 + var6 * var6 <= 1.0 {', '        if var2 * var2 + var4 * var4 + var6 * var6 <= 2.0 {'),
    (K, '            let x = tx + var2 * f(width) / 4.0;', '            let x = tx + var2 * f(width) / 2.0;'),
    (K, '            let z = tz + var6 * f(width) / 4.0;', '            let z = tz + var6 * f(width) / 2.0;'),
    (K, '            let y = tmin_y + (height / 2.0f32) as f64 + var4 * f(height) / 4.0;', '            let y = tmin_y + var4 * f(height) / 4.0;'),
    (K, '            spawns.push(Spawn { name: if magic { "magicCrit" } else { "crit" }, x, y, z, vx: var2, vy: var4 + 0.2, vz: var6 });', '            spawns.push(Spawn { name: if magic { "crit" } else { "magicCrit" }, x, y, z, vx: var2, vy: var4 + 0.2, vz: var6 });'),
    (K, '    if p.age >= p.lifetime {\n        p.removed = true;\n    }\n}\n\n/// `LargeExplosionParticle(textureManager', '    if p.age > p.lifetime {\n        p.removed = true;\n    }\n}\n\n/// `LargeExplosionParticle(textureManager'),
    (K, '    p.lifetime = 3;\n    p.age = 0;', '    p.lifetime = 4;\n    p.age = 0;'),
    (K, '        Kind::Footstep { .. } | Kind::LargeExplosion { .. } | Kind::Emitter { .. } => 3,', '        Kind::Footstep { .. } | Kind::LargeExplosion { .. } => 3,'),
    (P, '        let Some(&bx) = self.emit_boxes.get(&target) else { return };', '        let bx = self.emit_boxes.get(&target).copied().unwrap_or((0.0, 0.0, 0.0, 0.6, 1.8));'),
    (P, '        kinds::tick(&mut p, world, &self.math, &mut spawns, None);\n        for s in spawns {', '        for s in spawns {'),
    (P, '                    if let Some(b) = self.emit_boxes.get(target) {\n                        *bx = *b;\n                    }', '                    let _ = (target, &bx);'),
    (W, '                drop(w.world.take());', '                // (mutant: deleted)'),
]
