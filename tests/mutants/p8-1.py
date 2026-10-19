"""P8-1 mutants of DyeItem.spawnParticles (`bone_meal` in crates/client/src/particles/events.rs), the code the bone meal
test `bone_meal_makes_fifteen_happy_villagers_over_the_block` covers. Hand-picked: mutgen's --max 15 selection on that file
reached one line of bone_meal and the other world events."""
MUTS = [
    ('crates/client/src/particles/events.rs', 'let color = if color == 0 { 15 } else { color };', 'let color = if color == 0 { 14 } else { color };'),
    ('crates/client/src/particles/events.rs', 'map_or(1.0, |b| b.shape[4]);', 'map_or(1.0, |b| b.shape[3]);'),
    ('crates/client/src/particles/events.rs', 'let px = x as f64 + self.wrnd.next_float() as f64;', 'let px = x as f64 + self.wrnd.next_float() as f64 * 0.5;'),
    ('crates/client/src/particles/events.rs', 'let py = y as f64 + self.wrnd.next_float() as f64 * max_y;', 'let py = y as f64 + self.wrnd.next_float() as f64;'),
    ('crates/client/src/particles/events.rs', 'let pz = z as f64 + self.wrnd.next_float() as f64;', 'let pz = z as f64 + self.wrnd.next_float() as f64 * 0.5;'),
    ('crates/client/src/particles/events.rs', 'self.try_add(world, "happyVillager", px, py, pz, vx, vy, vz);', 'self.try_add(world, "depthsuspend", px, py, pz, vx, vy, vz);'),
    ('crates/client/src/particles/events.rs', 'if var5 == 0 {', 'if var5 != 0 {'),
    ('crates/client/src/particles/events.rs', 'for _ in 0..color {', 'for _ in 0..color.min(14) {'),
    ('crates/client/src/particles/events.rs', 'for _ in 0..color {\n            let vx = self.wrnd.next_gaussian() * 0.02;', 'for _ in 0..color {\n            let vx = self.wrnd.next_gaussian() * 0.03;'),
    ('crates/client/src/particles/events.rs', 'let px = x as f64 + self.wrnd.next_float() as f64;\n            let py = y as f64 + self.wrnd.next_float() as f64 * max_y;', 'let py = y as f64 + self.wrnd.next_float() as f64 * max_y;\n            let px = x as f64 + self.wrnd.next_float() as f64;'),
]
