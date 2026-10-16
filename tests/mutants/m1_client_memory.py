"""Mutants of slice M1 (the client's memory growth): the render window (`WorldRenderer::in_window`, `drop_outside_window`, the sorted flag),
the dirty queue's `prune_columns` and the bound of what the world remembers of removed entities (`remember_removed`).
Tests: the client's lib tests (`render_world::tests`, `mesh_queue::tests`) and mc-core's `world::entities::add_log_tests`."""
MUTS = [
    ('crates/client/src/mesh_queue.rs', '            .filter(|c| gone(c.x, c.z))\n', '            .filter(|c| !gone(c.x, c.z))\n'),
    ('crates/client/src/mesh_queue.rs', '        self.state.retain(|&(x, z), _| !gone(x, z));', '        self.state.retain(|&(x, z), _| gone(x, z));'),
    ('crates/client/src/mesh_queue.rs', '        for k in dirty {\n            self.remove(k);\n        }\n        self.state.retain', '        for k in dirty.into_iter().take(1) {\n            self.remove(k);\n        }\n        self.state.retain'),
    ('crates/client/src/mesh_queue.rs', '.flat_map(|c| (0..16).filter(move |&sy| c.mask >> sy & 1 != 0)', '.flat_map(|c| (0..15).filter(move |&sy| c.mask >> sy & 1 != 0)'),
    ('crates/client/src/render_world.rs', '        o.0 == cx.wrapping_mul(16) && o.2 == cz.wrapping_mul(16)', '        o.0 == cx.wrapping_mul(16) || o.2 == cz.wrapping_mul(16)'),
    ('crates/client/src/render_world.rs', '        let (x, z) = (cx.rem_euclid(self.count_x), cz.rem_euclid(self.count_z));', '        let (x, z) = (cx.rem_euclid(self.count_x), cz.rem_euclid(self.count_z - 1));'),
    ('crates/client/src/render_world.rs', 'filter(|k| !loaded(k.0, k.2) && !self.in_window(k.0, k.2))', 'filter(|k| !loaded(k.0, k.2) || !self.in_window(k.0, k.2))'),
    ('crates/client/src/render_world.rs', 'filter(|k| !loaded(k.0, k.2) && !self.in_window(k.0, k.2))', 'filter(|k| loaded(k.0, k.2) && !self.in_window(k.0, k.2))'),
    ('crates/client/src/render_world.rs', '        let _ = cy;\n        self.window_sorted = true;', '        let _ = cy;\n        self.window_sorted = false;'),
    ('crates/client/src/render_world.rs', '        self.prev_cam = (-9999.0, -9999.0, -9999.0);\n        self.window_sorted = false;', '        self.prev_cam = (-9999.0, -9999.0, -9999.0);\n        self.window_sorted = true;'),
    ('crates/mc-core/src/world/entities.rs', '        if self.removed_positions.insert(id, pos).is_none() {', '        if self.removed_positions.insert(id, pos).is_some() {'),
    ('crates/mc-core/src/world/entities.rs', '                    self.removed_names.remove(&old);\n', ''),
    ('crates/mc-core/src/world/entities.rs', '                    self.removed_eyes.remove(&old);\n', ''),
    ('crates/mc-core/src/world/entities.rs', '                    self.removed_positions.remove(&old);\n                    self.removed_names', '                    self.removed_names'),
    ('crates/mc-core/src/world/entities.rs', '            for _ in 0..REMOVED_LIMIT / 4 {', '            for _ in 0..REMOVED_LIMIT / 2 {'),
]
