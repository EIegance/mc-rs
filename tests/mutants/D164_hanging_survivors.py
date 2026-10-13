"""Survivors of an earlier run, re-run with more tests (from D164_hanging.py)."""
MUTS = [
    ('crates/mc-core/src/entity.rs', '            var4 = 0.5;', '            var4 = 0.6;'),
    ('crates/mc-core/src/entity.rs', '        if dir == 3 {\n            var7 -= Self::position_offset(w);', '        if dir == 4 {\n            var7 -= Self::position_offset(w);'),
    ('crates/mc-core/src/entity.rs', '            Entity::Hanging(_) => true,', '            Entity::Hanging(_) => false,'),
    ('crates/mc-core/src/world/hanging.rs', '        if h.dir == 1 {', '        if h.dir == 2 {'),
    ('crates/mc-core/src/world/hanging.rs', '        if h.dir == 3 {\n            var5 = floor_d(h.base.z - half_w as f64);', '        if h.dir == 3 {\n            var5 = floor_d(h.base.z + half_w as f64);'),
    ('crates/mc-core/src/world/hanging.rs', '        let dir = [-1, -1, 2, 0, 1, 3][face as usize];', '        let dir = [-2, -1, 2, 0, 1, 3][face as usize];'),
    ('crates/mc-core/src/world/pistons.rs', '                    h.base.removed = true;', '                    h.base.removed = false;'),
    ('crates/mc-server/src/tracker.rs', '                    synced.mark_dirty(2);', '                    synced.mark_dirty(3);'),
]
