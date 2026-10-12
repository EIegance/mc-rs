C = 'crates/mc-core/src/world/combat.rs'
E = 'crates/mc-core/src/world/entities.rs'
MUTS = [
    # CowEntity.interactMob: the bucket rule and the milk add / drop fallback
    (C, '            if was == 1 {', '            if was == 2 {'),
    (C, '            let was = st.size;\n            st.size -= 1;', '            let was = st.size;\n            st.size -= 0;'),
    (C, '                if !p.inventory.add_item(&mut milk, creative) {', '                if p.inventory.add_item(&mut milk, creative) {'),
    (C, '                    self.player_drop_item(p, ItemStack::new(335, 1, 0));', '                    self.player_drop_item(p, ItemStack::new(335, 2, 0));'),
    # SheepEntity.interactMob: the shears conditions (baby, sheared)
    (C, '        if kind == MobKind::Sheep && held == Some(359) && !matches!(m.living.loot, Loot::Sheep { sheared: true, .. }) && !m.living.baby {', '        if kind == MobKind::Sheep && held == Some(359) && !matches!(m.living.loot, Loot::Sheep { sheared: true, .. }) {'),
    (C, '        if kind == MobKind::Sheep && held == Some(359) && !matches!(m.living.loot, Loot::Sheep { sheared: true, .. }) && !m.living.baby {', '        if kind == MobKind::Sheep && held == Some(359) && !m.living.baby {'),
    # SheepEntity.shearing: the wool count, the three velocity deltas and their draw order, sheared flag, wear, sound
    (C, '        let count = 1 + m.living.random.next_int_bounded(3);', '        let count = 1 + m.living.random.next_int_bounded(2);'),
    (C, '            let dy = (r.next_float() * 0.05f32) as f64;', '            let dy = (r.next_float() * 0.1f32) as f64;'),
    (C, '            let dx = ((r.next_float() - r.next_float()) * 0.1f32) as f64;', '            let dx = ((r.next_float() - r.next_float()) * 0.05f32) as f64;'),
    (C, '            let dz = ((r.next_float() - r.next_float()) * 0.1f32) as f64;', '            let dz = ((r.next_float() - r.next_float()) * 0.2f32) as f64;'),
    (C, '            let dy = (r.next_float() * 0.05f32) as f64;\n            let dx = ((r.next_float() - r.next_float()) * 0.1f32) as f64;', '            let dx = ((r.next_float() - r.next_float()) * 0.1f32) as f64;\n            let dy = (r.next_float() * 0.05f32) as f64;'),
    (C, '            let dx = ((r.next_float() - r.next_float()) * 0.1f32) as f64;\n            let dz = ((r.next_float() - r.next_float()) * 0.1f32) as f64;', '            let dz = ((r.next_float() - r.next_float()) * 0.1f32) as f64;\n            let dx = ((r.next_float() - r.next_float()) * 0.1f32) as f64;'),
    (C, '        if self.take_damage_and_break(p, sel, 1) {', '        if self.take_damage_and_break(p, sel, 2) {'),
    (C, '        m.living.loot = Loot::Sheep { sheared: true, color };', '        m.living.loot = Loot::Sheep { sheared: false, color };'),
    (C, '        self.living_sound(&base, "mob.sheep.shear", 1.0f32, 1.0f32);', '        self.living_sound(&base, "mob.sheep.say", 1.0f32, 1.0f32);'),
    # PigEntity.interactMob: the saddle conditions, the size decrement, the clearing of an empty stack
    (C, '            if !pig_saddled && !pig_baby {', '            if !pig_saddled {'),
    (C, '                if !creative {\n                    p.inventory.items[sel].as_mut().expect("held").size -= 1;', '                if creative {\n                    p.inventory.items[sel].as_mut().expect("held").size -= 1;'),
    (C, '            if !creative && p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {', '            if !creative && p.inventory.items[sel].as_ref().is_some_and(|s| s.size < 0) {'),
    (C, '            if !creative && p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {\n                p.inventory.items[sel] = None;\n            }', '            if !creative && p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {\n            }'),
    # player_attack: SaddleItem.attack on a pig (saddle conditions and size decrement)
    (C, '                        if m.kind == MobKind::Pig && !m.living.baby && !matches!(m.living.loot, Loot::Pig { saddled: true }) {', '                        if m.kind == MobKind::Pig && !matches!(m.living.loot, Loot::Pig { saddled: true }) {'),
    (C, '                            m.living.loot = Loot::Pig { saddled: true };\n                            p.inventory.items[sel].as_mut().expect("held").size -= 1;', '                            m.living.loot = Loot::Pig { saddled: true };\n                            p.inventory.items[sel].as_mut().expect("held").size -= 0;'),
    # entities.rs: the delta part of pin_after_notify, and add_item_velocity (deferred vs immediate)
    (E, '                it.base.velocity_x += dx;', '                it.base.velocity_x -= dx;'),
    (E, '        if let Some(i) = self.pending_item_deltas.iter().position(|d| d.0 == id) {', '        if let Some(i) = self.pending_item_deltas.iter().position(|d| d.0 == u64::MAX) {'),
    (E, '        if self.pending_pins.iter().any(|p| p.0 == id) {', '        if false {'),
    (E, '            self.pending_item_deltas.push((id, dx, dy, dz));', '            self.pending_item_deltas.push((id, dx, -dy, dz));'),
]
