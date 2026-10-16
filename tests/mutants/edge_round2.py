"""Round 2 of the P14-P16 mutation runs: the survivors of edge_pistons / edge_rails / edge_boats against the extended tests."""
MUTS = [
    # crates/mc-core/src/world/pistons.rs:73 (round 1 #2 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '        if block <= 0 {\n            return false;', '        if block <= 0 {\n            return true;'),
    # crates/mc-core/src/world/pistons.rs:82 (round 1 #3 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '                self.chest_do_event(x, y, z, kind, data);', '                // (mutant: deleted)'),
    # crates/mc-core/src/world/pistons.rs:126 (round 1 #5 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '                let pitch = mc_jvm::java_math::pow(2.0, (e.data - 12) as f64 / 12.0) as f32;', '                let pitch = mc_jvm::java_math::pow(2.1, (e.data - 12) as f64 / 12.0) as f32;'),
    # crates/mc-core/src/world/pistons.rs:134 (round 1 #6 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '                self.entity_notify(EntityEvent::Sound { name, x: e.x as f64 + 0.5, y: e.y as f64 + 0.5, z: e.z as f64 + 0.5, volume: 3.0f32, pitch, except: None });', '                // (mutant: deleted)'),
    # crates/mc-core/src/world/pistons.rs:259 (round 1 #20 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '        while n < 13 {', '        while n < 14 {'),
    # crates/mc-core/src/world/pistons.rs:289 (round 1 #24 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '        let mut blocks = [0i32; 13];', '        let mut blocks = [0i32; 14];'),
    # crates/mc-core/src/world/pistons.rs:308 (round 1 #27 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '        let mut k = 0;', '        let mut k = 1;'),
    # crates/mc-core/src/world/pistons.rs:356 (round 1 #32 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '            5 => [[0.75, 0.0, 0.0, 1.0, 1.0, 1.0], [0.0, 0.375, 0.25, 0.75, 0.625, 0.75]],', '            5 => [[0.76, 0.0, 0.0, 1.0, 1.0, 1.0], [0.0, 0.375, 0.25, 0.75, 0.625, 0.75]],'),
    # crates/mc-core/src/world/pistons.rs:368 (round 1 #33 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '        self.block_bounds.insert(PISTON_HEAD, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);\n    }', '        // (mutant: deleted)\n    }'),
    # crates/mc-core/src/world/pistons.rs:458 (round 1 #38 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '                if !h.base.removed && dx * dx + dy * dy + dz * dz > 0.0 {', '                if !h.base.removed || dx * dx + dy * dy + dz * dz > 0.0 {'),
    # crates/mc-core/src/world/pistons.rs:472 (round 1 #39 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '                    self.item_move_after(it, damage, fizz, lx, lz);', '                    // (mutant: deleted)'),
    # crates/mc-core/src/world/pistons.rs:486 (round 1 #40 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '                    self.minecart_move_after(m, ops, fizz);', '                    // (mutant: deleted)'),
    # crates/mc-core/src/world/pistons.rs:501 (round 1 #41 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '            (mb.last_progress < 1.0 && mb.has_world, mb.x, mb.y, mb.z, mb.moved_block, mb.moved_metadata)', '            (mb.last_progress <= 1.0 && mb.has_world, mb.x, mb.y, mb.z, mb.moved_block, mb.moved_metadata)'),
    # crates/mc-core/src/world/pistons.rs:510 (round 1 #42 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '            }\n            self.remove_block_entity(x, y, z);\n            m.lock().unwrap().removed = true;', '            }\n            self.remove_block_entity(x, y, z);\n            // (mutant: deleted)'),
    # crates/mc-core/src/world/pistons.rs:537 (round 1 #44 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '                if mb.progress >= 1.0 {', '                if mb.progress >= 1.1 {'),
    # crates/mc-core/src/world/pistons.rs:556 (round 1 #45 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '            if id <= 0 || !block::by_id(id).is_some_and(|b| b.has_block_entity) {', '            if id < 0 || !block::by_id(id).is_some_and(|b| b.has_block_entity) {'),
    # crates/mc-core/src/world/pistons.rs:568 (round 1 #46 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '                    self.chunk_at(x >> 4, z >> 4).block_entities.remove(&key);', '                    self.chunk_at(x >> 5, z >> 4).block_entities.remove(&key);'),
    # crates/mc-core/src/world/pistons.rs:615 (round 1 #48 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '            m.lock().unwrap().removed = false;', '            // (mutant: deleted)'),
    # crates/mc-core/src/world/pistons.rs:641 (round 1 #49 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '                    p.lock().unwrap().removed = true;', '                    p.lock().unwrap().removed = false;'),
    # crates/mc-core/src/world/pistons.rs:660 (round 1 #50 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '                    m.lock().unwrap().removed = true;', '                    // (mutant: deleted)'),
    # crates/mc-core/src/world/pistons.rs:677 (round 1 #51 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '            self.moving_pending.remove(i);', '            // (mutant: deleted)'),
    # crates/mc-core/src/world/pistons.rs:690 (round 1 #52 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '        chunk.forget_kept_block_entity(x, y, z);\n    }', '        // (mutant: deleted)\n    }'),
    # crates/mc-core/src/world/pistons.rs:704 (round 1 #53 of edge_pistons.py)
    ('crates/mc-core/src/world/pistons.rs', '            if !removed && has_world && (0..256).contains(&y) && self.is_chunk_loaded_at(x >> 4, z >> 4) {', '            if !removed && has_world && (0..256).contains(&y) && self.is_chunk_loaded_at(x >> 5, z >> 4) {'),
    # crates/mc-core/src/world/rails.rs:39 (round 1 #1 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '            Some(b) => b.material.props().solid_blocking && b.is_cube,', '            Some(b) => b.material.props().solid_blocking || b.is_cube,'),
    # crates/mc-core/src/world/rails.rs:53 (round 1 #2 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '        if a >= 15 {', '        if a >= 16 {'),
    # crates/mc-core/src/world/rails.rs:61 (round 1 #3 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '        if b >= 15 {', '        if b > 15 {'),
    # crates/mc-core/src/world/rails.rs:227 (round 1 #17 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '                    n.connections[i] = (other.x, other.y, other.z);', '                    // (mutant: deleted)'),
    # crates/mc-core/src/world/rails.rs:267 (round 1 #20 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '        let mut shape = -1;\n        if north || south {', '        let mut shape = -2;\n        if north || south {'),
    # crates/mc-core/src/world/rails.rs:362 (round 1 #25 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '                        shape = 6;\n                    }\n                    if west && south {', '                        shape = 7;\n                    }\n                    if west && south {'),
    # crates/mc-core/src/world/rails.rs:463 (round 1 #34 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '            self.update_neighbors(x, y - 1, z, 28);\n        }\n        if found {', '            // (mutant: deleted)\n        }\n        if found {'),
    # crates/mc-core/src/world/rails.rs:477 (round 1 #35 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '            let s = m & 7;', '            let s = m & 8;'),
    # crates/mc-core/src/world/rails.rs:482 (round 1 #36 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '            if shape == 0 && (s == 1 || s == 2 || s == 3) {\n                return false;', '            if shape == 0 && (s == 1 || s == 2 || s == 3) {\n                return true;'),
    # crates/mc-core/src/world/rails.rs:497 (round 1 #37 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '        if depth >= 8 {', '        if depth >= 9 {'),
    # crates/mc-core/src/world/rails.rs:507 (round 1 #38 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '                    z -= 1;\n                }\n            }', '                    z -= 2;\n                }\n            }'),
    # crates/mc-core/src/world/rails.rs:521 (round 1 #39 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '                    x += 1;\n                    y += 1;', '                    x += 2;\n                    y += 1;'),
    # crates/mc-core/src/world/rails.rs:530 (round 1 #40 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '                    x -= 1;\n                    y += 1;', '                    x -= 1;\n                    y += 2;'),
    # crates/mc-core/src/world/rails.rs:541 (round 1 #41 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '                    z -= 1;\n                    y += 1;', '                    z -= 2;\n                    y += 1;'),
    # crates/mc-core/src/world/rails.rs:550 (round 1 #42 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '                    z += 1;\n                    y += 1;', '                    z += 1;\n                    y += 2;'),
    # crates/mc-core/src/world/rails.rs:565 (round 1 #43 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '            || self.powered_rail_by_connected(id, x, y, z, meta, true, 0)', '            || self.powered_rail_by_connected(id, x, y, z, meta, true, 1)'),
    # crates/mc-core/src/world/rails.rs:593 (round 1 #46 of edge_rails.py)
    ('crates/mc-core/src/world/rails.rs', '        let straight = id != RAIL;', '        let straight = id == RAIL;'),
    # crates/mc-core/src/world/boats.rs:15 (round 1 #0 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '        if !self.portal_resume {', '        if self.portal_resume {'),
    # crates/mc-core/src/world/boats.rs:82 (round 1 #5 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '            b.base.fall_distance *= 0.5f32;\n        }\n        if b.base.y < -64.0 {', '            b.base.fall_distance *= 0.5f32;\n        }\n        if b.base.y <= -64.0 {'),
    # crates/mc-core/src/world/boats.rs:109 (round 1 #7 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '                    b.base.removed = true;', '                    b.base.removed = false;'),
    # crates/mc-core/src/world/boats.rs:275 (round 1 #16 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '            let (dx, dy, dz) = (x - b.base.x, y - b.base.y, z - b.base.z);', '            let (dx, dy, dz) = (x + b.base.x, y - b.base.y, z - b.base.z);'),
    # crates/mc-core/src/world/boats.rs:283 (round 1 #17 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '        (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z) = b.lerp_velocity;', '        // (mutant: deleted)'),
    # crates/mc-core/src/world/boats.rs:311 (round 1 #18 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '                b.random.next_float();\n                let n = 1.0f32 + b.base.width * 20.0f32;', '                b.random.next_float();\n                let n = 1.1f32 + b.base.width * 20.0f32;'),
    # crates/mc-core/src/world/boats.rs:335 (round 1 #19 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '            b.base.on_fire_timer -= 1;\n        }\n        if b.base.y < -64.0 {', '            b.base.on_fire_timer -= 1;\n        }\n        if b.base.y <= -64.0 {'),
    # crates/mc-core/src/world/boats.rs:340 (round 1 #20 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '        b.base.first_tick = false;\n        if b.damaged_timer > 0 {\n            b.damaged_timer -= 1;', '        b.base.first_tick = false;\n        if b.damaged_timer > 0 {\n            b.damaged_timer -= 2;'),
    # crates/mc-core/src/world/boats.rs:366 (round 1 #21 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '            while (k as f64) < 1.0 + var23 * 60.0 {\n                let var11 = (b.random.next_float() * 2.0f32 - 1.0f32) as f64;', '            while (k as f64) < 1.1 + var23 * 60.0 {\n                let var11 = (b.random.next_float() * 2.0f32 - 1.0f32) as f64;'),
    # crates/mc-core/src/world/boats.rs:373 (round 1 #22 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '                    out.push(ClientParticle { name: "splash".into(), pos: (x, b.base.y - 0.125, z), vel: v });\n                } else {', '                    // (mutant: deleted)\n                } else {'),
    # crates/mc-core/src/world/boats.rs:383 (round 1 #23 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '            if b.lerp_steps > 0 {', '            if b.lerp_steps > 1 {'),
    # crates/mc-core/src/world/boats.rs:388 (round 1 #24 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '                b.pitch = (b.pitch as f64 + (b.lerp.4 - b.pitch as f64) / n) as f32;', '                // (mutant: deleted)'),
    # crates/mc-core/src/world/boats.rs:397 (round 1 #25 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '                    b.base.velocity_x *= 0.5;', '                    b.base.velocity_x *= 0.6;'),
    # crates/mc-core/src/world/boats.rs:407 (round 1 #26 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '            return out;\n        }\n        if var2 < 1.0 {', '            return out;\n        }\n        if var2 <= 1.0 {'),
    # crates/mc-core/src/world/boats.rs:452 (round 1 #27 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '        let _ = self.move_entity(&mut b.base, vx, vy, vz, false);\n        if !b.base.colliding_horizontally || var23 <= 0.2 {', '        let _ = self.move_entity(&mut b.base, vx, vy, vz, false);\n        if !b.base.colliding_horizontally || var23 < 0.2 {'),
    # crates/mc-core/src/world/boats.rs:468 (round 1 #28 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '        b.pitch %= 360.0f32;\n        out', '        b.pitch %= 360.1f32;\n        out'),
    # crates/mc-core/src/world/boats.rs:491 (round 1 #29 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '                self.entity_map.insert(rider, other);', '                // (mutant: deleted)'),
    # crates/mc-core/src/world/boats.rs:563 (round 1 #35 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '            return false;', '            return true;'),
    # crates/mc-core/src/world/boats.rs:588 (round 1 #38 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '        }\n        true', '        }\n        false'),
    # crates/mc-core/src/world/boats.rs:622 (round 1 #40 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '        let t = 1.0f32;', '        let t = 1.1f32;'),
    # crates/mc-core/src/world/boats.rs:632 (round 1 #41 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '        let v14 = c(-yaw * rad - pi);', '        let v14 = c(-yaw * rad + pi);'),
    # crates/mc-core/src/world/boats.rs:645 (round 1 #42 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '        let ls = s(-p.base.yaw * rad - pi);', '        let ls = s(-p.base.yaw * rad + pi);'),
    # crates/mc-core/src/world/boats.rs:671 (round 1 #44 of edge_boats.py)
    ('crates/mc-core/src/world/boats.rs', '        let g = -0.1;', '        let g = -0.2;'),
]
