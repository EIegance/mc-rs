P = 'crates/mc-core/src/world/projectiles.rs'
Q = 'crates/mc-core/src/world/players.rs'
M = 'crates/mc-core/src/world/mobs.rs'
I = 'crates/mc-server/src/interact.rs'
T = 'crates/mc-server/src/tracker.rs'
MUTS = [
    (P, '        if (power as f64) < 0.1 {', '        if (power as f64) < 0.09 {'),
    (P, '        let mut power = (f * f + f * 2.0f32) / 3.0f32;', '        let mut power = (f * f + f * 2.0f32) / 2.0f32;'),
    (P, '        if power == 1.0f32 {\n            arrow.critical = true;', '        if power >= 0.9f32 {\n            arrow.critical = true;'),
    (P, '        let mut arrow = self.new_shot_arrow(p, power * 2.0f32);', '        let mut arrow = self.new_shot_arrow(p, power * 1.9f32);'),
    (P, '        let pitch = 1.0f32 / (r.next_float() * 0.4f32 + 1.2f32) + power * 0.5f32;', '        let pitch = 1.0f32 / (r.next_float() * 0.4f32 + 1.2f32) + power * 0.4f32;'),
    (P, '        if self.take_damage_and_break(p, slot, 1) {', '        if self.take_damage_and_break(p, slot, 2) {'),
    (P, '            st.size -= 1;\n            if st.size <= 0 {\n                p.inventory.items[i] = None;', '            st.size -= 0;\n            if st.size <= 0 {\n                p.inventory.items[i] = None;'),
    (P, '        let y = shooter.base.y + 1.62f32 as f64 - 0.1f32 as f64;', '        let y = shooter.base.y + 1.62f32 as f64 - 0.2f32 as f64;'),
    (P, '        let x = shooter.base.x - (crate::math_helper::cos(yaw / 180.0f32 * pi) * 0.16f32) as f64;', '        let x = shooter.base.x - (crate::math_helper::cos(yaw / 180.0f32 * pi) * 0.15f32) as f64;'),
    (P, '        a.dispense(vx as f64, vy as f64, vz as f64, speed * 1.5f32, 1.0f32);\n        a\n', '        a.dispense(vx as f64, vy as f64, vz as f64, speed * 1.4f32, 1.0f32);\n        a\n'),
    (P, '        a.pickup = 1;\n        let (yaw, pitch) = (shooter.base.yaw', '        a.pickup = 2;\n        let (yaw, pitch) = (shooter.base.yaw'),
    (P, '            if !e.has_collision() || (Some(id) == a.shooter && a.in_air_ticks < 5) {', '            if !e.has_collision() || (Some(id) == a.shooter && a.in_air_ticks < 4) {'),
    (P, '            if a.critical {\n                dmg += a.random.next_int_bounded(dmg / 2 + 2);', '            if a.critical {\n                dmg += a.random.next_int_bounded(dmg / 2 + 1);'),
    (P, '                let pitch = 1.2f32 / (a.random.next_float() * 0.2f32 + 0.9f32);\n                let (x, y, z) = (a.base.x, a.base.y - a.base.eye_height as f64, a.base.z);\n                self.entity_notify(EntityEvent::Sound { name: "random.bowhit", x, y, z, volume: 1.0f32, pitch, except: None });\n                a.base.removed = true;', '                let pitch = 1.2f32 / (a.random.next_float() * 0.2f32 + 0.9f32);\n                let (x, y, z) = (a.base.x, a.base.y - a.base.eye_height as f64, a.base.z);\n                self.entity_notify(EntityEvent::Sound { name: "random.bowhit", x, y, z, volume: 1.0f32, pitch, except: None });\n                a.base.removed = false;'),
    (P, '                    m.living.stuck_arrows = ((m.living.stuck_arrows + 1) as i8) as i32;', '                    m.living.stuck_arrows = ((m.living.stuck_arrows + 2) as i8) as i32;'),
    (P, '        if !(a.in_ground && a.shake <= 0) {\n            return;', '        if !(a.in_ground && a.shake <= 1) {\n            return;'),
    (P, '            let pitch = ((a.random.next_float() - a.random.next_float()) * 0.7f32 + 1.0f32) * 2.0f32;', '            let pitch = ((a.random.next_float() - a.random.next_float()) * 0.6f32 + 1.0f32) * 2.0f32;'),
    (P, '        if (p.abilities.creative_mode || p.inventory.items.iter().any(|s| s.as_ref().is_some_and(|s| s.id == 262))) && p.item_in_use != Some(sel) {', '        if p.item_in_use != Some(sel) {'),
    (P, '            p.item_use_timer = 72000;', '            p.item_use_timer = 71999;'),
    (P, '        let used = 72000 - remaining;', '        let used = 72000 - remaining + 1;'),
    (Q, '                } else if matches!(self.entity_map.get(&id), Some(Entity::Arrow(a)) if !a.base.removed) {\n                    self.arrow_on_player_collision(id, p);', '                } else if matches!(self.entity_map.get(&id), Some(Entity::Arrow(a)) if a.base.removed) {\n                    self.arrow_on_player_collision(id, p);'),
    (M, '                l.arrow_despawn_timer = 20 * (30 - n);', '                l.arrow_despawn_timer = 20 * (29 - n);'),
    (M, '            l.arrow_despawn_timer -= 1;\n            if l.arrow_despawn_timer <= 0 {\n                l.stuck_arrows', '            l.arrow_despawn_timer -= 2;\n            if l.arrow_despawn_timer <= 0 {\n                l.stuck_arrows'),
    (I, '                with_player(world, eid, |w, p| w.player_stop_using_item(p));\n                self.drain_entity_events(world);\n                return;', '                self.drain_entity_events(world);\n                return;'),
    (I, '                if !using {\n                    assert!(matches!(&world.entity_map[&eid]', '                if using {\n                    assert!(matches!(&world.entity_map[&eid]'),
    (T, '(9, Byte(l.stuck_arrows as i8))', '(9, Byte(0))'),
    (T, 'Box::new(add(60, if a.shooter.is_some() { a.shooter_network_id } else { b.network_id }))', 'Box::new(add(60, b.network_id))'),
]
