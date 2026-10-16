"""Mutants for P9 (the burn-out sound of a redstone torch), hand-picked from the commit's redstone.rs lines (mutgen's list
was mostly the new test's own lines). Test: mc-server/oracle_torchburn."""
MUTS = [
    ('crates/mc-core/src/world/redstone.rs', '                    let pitch = 2.6f32 + (r1 - r2) * 0.8f32;', '                    let pitch = 2.6f32 + (r2 - r1) * 0.8f32;'),
    ('crates/mc-core/src/world/redstone.rs', '                    let pitch = 2.6f32 + (r1 - r2) * 0.8f32;', '                    let pitch = 2.7f32 + (r1 - r2) * 0.8f32;'),
    ('crates/mc-core/src/world/redstone.rs', '                    let pitch = 2.6f32 + (r1 - r2) * 0.8f32;', '                    let pitch = 2.6f32 + (r1 - r2) * 0.9f32;'),
    ('crates/mc-core/src/world/redstone.rs', '                    let (r1, r2) = (self.random.next_float(), self.random.next_float());', '                    let (r1, r2) = (self.random.next_float(), self.random.next_double() as f32);'),
    ('crates/mc-core/src/world/redstone.rs', '                    let (sx, sy, sz) = ((x as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.5f32) as f64);', '                    let (sx, sy, sz) = ((x as f32 + 0.6f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.5f32) as f64);'),
    ('crates/mc-core/src/world/redstone.rs', '                    let (sx, sy, sz) = ((x as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.5f32) as f64);', '                    let (sx, sy, sz) = ((x as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.0f32) as f64);'),
    ('crates/mc-core/src/world/redstone.rs', '                    self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.5f32, pitch, except: None });', '                    self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.6f32, pitch, except: None });'),
    ('crates/mc-core/src/world/redstone.rs', '                    self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.5f32, pitch, except: None });', '                    // (mutant: the sound deleted)'),
    ('crates/mc-core/src/world/redstone.rs', '                    for _ in 0..5 {\n                        self.random.next_double();', '                    for _ in 0..4 {\n                        self.random.next_double();'),
    ('crates/mc-core/src/world/redstone.rs', '                    for _ in 0..5 {\n                        self.random.next_double();', '                    for _ in 0..5 {\n                        self.random.next_float();'),
    ('crates/mc-core/src/world/redstone.rs', '                if n >= 8 {', '                if n >= 9 {'),
    ('crates/mc-core/src/world/redstone.rs', '                if n >= 8 {', '                if n >= 7 {'),
    ('crates/mc-core/src/world/redstone.rs', '            if tx == x && ty == y && tz == z {', '            if tx == x && ty == y && tz != z {'),
    ('crates/mc-core/src/world/redstone.rs', '        while !self.torch_toggles.is_empty() && self.time - self.torch_toggles[0].3 > 60 {', '        while !self.torch_toggles.is_empty() && self.time - self.torch_toggles[0].3 > 61 {'),
]
