M = 'crates/mc-core/src/world/mobs.rs'
A = 'crates/mc-core/src/world/ai.rs'
T = 'crates/mc-server/src/tracker.rs'
MUTS = [
    (M, '                if l.random.next_float() >= 0.02f32 {\n                    return false;\n                }\n                *target = self.nearest_player(e.x, e.y, e.z, *range as f64);', '                if l.random.next_float() >= 0.03f32 {\n                    return false;\n                }\n                *target = self.nearest_player(e.x, e.y, e.z, *range as f64);'),
    (M, '                *target = self.nearest_player(e.x, e.y, e.z, *range as f64);', '                *target = self.nearest_player(e.x, e.y, e.z, *range as f64 + 1.0);'),
    (M, '                if dx * dx + dy * dy + dz * dz > (*range * *range) as f64 {', '                if dx * dx + dy * dy + dz * dz > (*range * *range) as f64 - 9.0 {'),
    (M, '                *look_time > 0\n', '                *look_time > 1\n'),
    (M, '            Goal::LookAtPlayer { look_time, .. } => *look_time = 40 + l.random.next_int_bounded(40),', '            Goal::LookAtPlayer { look_time, .. } => *look_time = 41 + l.random.next_int_bounded(40),'),
    (M, '                    look.look_at(x, y + 1.62f32 as f64, z, 10.0, 40.0);', '                    look.look_at(x, y + 1.62f32 as f64, z, 11.0, 40.0);'),
    (M, '                    look.look_at(x, y + 1.62f32 as f64, z, 10.0, 40.0);', '                    look.look_at(x, y + 0.12f32 as f64, z, 10.0, 40.0);'),
    (M, '                    look.look_at(x, y + 1.62f32 as f64, z, 30.0, 40.0);', '                    look.look_at(x, y + 1.62f32 as f64, z, 10.0, 40.0);'),
    (M, '                    if dx * dx + dy * dy + dz * dz < 6.25 {', '                    if dx * dx + dy * dy + dz * dz < 4.0 {'),
    (M, '                *delay = 100;', '                *delay = 99;'),
    (M, '                nav.can_float = *in_water;', '                nav.can_float = true;'),
    (M, '                nav.can_float = false;\n            }\n            Goal::LookAtPlayer', '                nav.can_float = true;\n            }\n            Goal::LookAtPlayer'),
    (M, '        *player = self.nearest_player(e.x, e.y, e.z, 10.0);', '        *player = self.nearest_player(e.x, e.y, e.z, 9.0);'),
    (M, "(3, Goal::Tempt { delay: 0, speed: 1.1, item: 296,", "(3, Goal::Tempt { delay: 0, speed: 1.0, item: 296,"),
    (M, "            Some(Entity::Player(p)) => p.equipment(0).is_some_and(|s| s.id == *item),", "            Some(Entity::Player(p)) => p.equipment(0).is_some_and(|s| s.id != *item),"),
    (M, '                        MobKind::Cow => ("mob.cow.say", 0.4f32),', '                        MobKind::Cow => ("mob.cow.say", 1.0f32),'),
    (M, '                    let pitch = (c.living.random.next_float() - c.living.random.next_float()) * 0.2f32 + 1.0f32;', '                    let pitch = (c.living.random.next_float() - c.living.random.next_float()) * 0.3f32 + 1.0f32;'),
    (M, '                        Some(name) => self.living_sound(e, name, 0.15f32, 1.0f32),', '                        Some(name) => self.living_sound(e, name, 0.25f32, 1.0f32),'),
    (M, '        let (x, y, z) = (e.x, e.y - e.eye_height as f64, e.z);\n        self.entity_notify(EntityEvent::Sound { name, x, y, z, volume, pitch, except: None });\n    }', '        let (x, y, z) = (e.x, e.y + 1.0, e.z);\n        self.entity_notify(EntityEvent::Sound { name, x, y, z, volume, pitch, except: None });\n    }'),
    (M, '                e.velocity_dirty = true;\n                l.jumping_cooldown = 10;', '                l.jumping_cooldown = 10;'),
    (A, '        self.find_path(e, in_water, nav, target, (range + 16.0f32) as i32, range, safe_fall)', '        self.find_path(e, in_water, nav, (target.0, target.1 + 0.5, target.2), (range + 16.0f32) as i32, range, safe_fall)'),
    (A, '        let Some(path) = self.find_path_to_entity(e, l.in_water, nav, target, range, safe_fall) else { return false };', '        let Some(path) = self.find_path_to_entity(e, l.in_water, nav, target, range, safe_fall) else {\n            nav.path = None;\n            return false;\n        };'),
    (T, '                self.tracked_mut(nid).last_head_yaw = floor_f(l.head_yaw * 256.0f32 / 360.0f32);', ''),
]
