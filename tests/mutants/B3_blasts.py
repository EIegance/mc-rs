"""Mutants of B3 (mass TNT minecart blasts, explosion knockback, the vector pool): crates/mc-core/src/world/explosion.rs (the nested blast on a
fresh stack, the carts in flight, the ray and density counts), vec3_pool.rs, vehicles.rs (push), ai.rs (navigation counts), targets.rs / mobs.rs
(the visibility cache), items.rs (liquid drag counts). Tests: mc-server/oracle_tntcarts, oracle_blastknock, oracle_blastzoo, oracle_poolmobs."""
X = 'crates/mc-core/src/world/explosion.rs'
P = 'crates/mc-core/src/world/vec3_pool.rs'
V = 'crates/mc-core/src/world/vehicles.rs'
A = 'crates/mc-core/src/world/ai.rs'
T = 'crates/mc-core/src/world/targets.rs'
M = 'crates/mc-core/src/world/mobs.rs'
MUTS = [
    # the blast inside a blast
    (X, '        const LEVELS_PER_STACK: u32 = 2;', '        const LEVELS_PER_STACK: u32 = 1_000_000;'),
    (X, '                            self.carts_in_flight.push((id, m.base.clone(), Vec::new()));', '                            // (mutant: deleted)'),
    (X, '                                m.base.velocity_x += dx;', '                                m.base.velocity_x -= dx;'),
    (X, '                    let (ex, ey, ez) = (eb.x - x, eb.y + 0.0 - y, eb.z - z);', '                    let (ex, ey, ez) = (eb.x - x, eb.y + 1.0 - y, eb.z - z);'),
    (X, '                if let Some(k) = self.carts_in_flight.iter().rposition(|c| c.0 == id) {', '                if let Some(k) = self.carts_in_flight.iter().position(|c| c.0 == id) {'),
    (X, '                        if !self.entity_map.contains_key(&id) && self.carts_in_flight.iter().any(|c| c.0 == id && c.1.shape.intersects(b)) {', '                        if !self.entity_map.contains_key(&id) && self.carts_in_flight.iter().any(|c| c.0 == id && false) {'),
    # the vector pool
    (X, '                    let warm = !new;', '                    let warm = new;'),
    (X, '        // (`Vec3d var37 = getVec3dPool().create(x, y, z)`, the blast\'s centre)\n        self.vec3_pool.create_n(1);', '        // (`Vec3d var37 = getVec3dPool().create(x, y, z)`, the blast\'s centre)'),
    (X, '    (hit, 2 + made + if hit.is_some() { 2 } else { 0 })', '    (hit, 2 + made + if hit.is_some() { 1 } else { 0 })'),
    (X, '            // (`getVec3dPool().create(from.x, from.y, from.z)` at every step)\n            self.vec3_pool.create_n(1);', '            // (`getVec3dPool().create(from.x, from.y, from.z)` at every step)'),
    (P, '        let new = self.this_tick >= self.vectors;', '        let new = self.this_tick > self.vectors;'),
    (P, '    const TRIM_PERIOD: i32 = 300;', '    const TRIM_PERIOD: i32 = 299;'),
    (P, '    const TRIM_SIZE: usize = 2000;', '    const TRIM_SIZE: usize = 1999;'),
    (P, '        if self.this_tick > self.vectors {\n            self.vectors = self.this_tick;', '        if self.this_tick >= self.vectors + 1 {\n            self.vectors = self.this_tick + 1;'),
    # the carts' push
    (V, '            let len = crate::math_helper::sqrt_d(ox * ox + oz * oz) as f64;', '            let len = (ox * ox + oz * oz).sqrt();'),
    (V, '            if var16 < 0.8f32 as f64 {\n                return 4;', '            if var16 < 0.8f32 as f64 {\n                return 3;'),
    # the navigation's vectors and the visibility cache
    (A, '            // (`path.getCurrentPos(mob)`)\n            self.vec3_pool.create_n(1);', '            // (`path.getCurrentPos(mob)`)'),
    (T, '        self.mob_visibility.entry(e.id).or_default().push((target, seen));', '        // (mutant: deleted)'),
    (M, '        self.mob_visibility.remove(&e.id);\n        m.target_selector_ticks += 1;', '        m.target_selector_ticks += 1;'),
]
