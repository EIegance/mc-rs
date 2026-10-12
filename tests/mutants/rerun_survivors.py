# Survivors of the menu, interact and chat mutation runs, re-collected by triage.
MUTS = [
    # menu#0
    ('crates/mc-core/src/inventory.rs', '    s.max_damage() > 0', '    s.max_damage() >= 0'),
    # menu#1
    ('crates/mc-core/src/inventory.rs', '                    && is_stackable(s)', '                    || is_stackable(s)'),
    # menu#2
    ('crates/mc-core/src/inventory.rs', '                    && (!has_custom_data(s) || s.metadata == item.metadata)', '                    && (!has_custom_data(s) || s.metadata != item.metadata)'),
    # menu#3
    ('crates/mc-core/src/inventory.rs', '                    && matches_nbt(s, item)', '                    || matches_nbt(s, item)'),
    # menu#4
    ('crates/mc-core/src/inventory.rs', '        if item.max_size() == 1 {', '        if item.max_size() != 1 {'),
    # menu#5
    ('crates/mc-core/src/inventory.rs', '        if n > MAX_STACK - s.size {', '        if n >= MAX_STACK - s.size {'),
    # menu#6
    ('crates/mc-core/src/inventory.rs', '            n = MAX_STACK - s.size;', '            n = MAX_STACK + s.size;'),
    # menu#8
    ('crates/mc-core/src/inventory.rs', '            if item.size == before && creative {', '            if item.size != before && creative {'),
    # menu#9
    ('crates/mc-core/src/inventory.rs', '            5..=8 => self.armor[3 - (slot - 5)].as_ref(),', '            5..=8 => self.armor[3 - (slot - 6)].as_ref(),'),
    # menu#10
    ('crates/mc-core/src/menu.rs', '        61 => "buildFurnace",', '        62 => "buildFurnace",'),
    # menu#11
    ('crates/mc-core/src/menu.rs', '        290 => "buildHoe",', '        291 => "buildHoe",'),
    # menu#12
    ('crates/mc-core/src/menu.rs', '        274 => "buildBetterPickaxe",', '        275 => "buildBetterPickaxe",'),
    # menu#19
    ('crates/mc-core/src/menu.rs', '            Some(cur) if cur.size <= amount => s.take(),', '            Some(cur) if cur.size < amount => s.take(),'),
    # menu#22
    ('crates/mc-core/src/menu.rs', '            64', '            65'),
    # menu#24
    ('crates/mc-core/src/menu.rs', '                Some(a) => a == slot - 5,', '                Some(a) => a == slot - 6,'),
    # menu#25
    ('crates/mc-core/src/menu.rs', '                None => (item.id == 86 || item.id == 397) && slot == 5,', '                None => (item.id == 87 || item.id == 397) && slot == 5,'),
    # menu#26
    ('crates/mc-core/src/menu.rs', '                None => (item.id == 86 || item.id == 397) && slot == 5,', '                None => (item.id == 86 || item.id == 397) && slot == 6,'),
    # menu#29
    ('crates/mc-core/src/menu.rs', '                if matches!(s.id, 326 | 327 | 335 | 373 | 438) || props(s.id).max_damage < 0 {', '                if matches!(s.id, 326 | 327 | 336 | 373 | 438) || props(s.id).max_damage < 0 {'),
    # menu#30
    ('crates/mc-core/src/menu.rs', '                if matches!(s.id, 326 | 327 | 335 | 373 | 438) || props(s.id).max_damage < 0 {', '                if matches!(s.id, 327 | 327 | 335 | 373 | 438) || props(s.id).max_damage < 0 {'),
    # menu#31
    ('crates/mc-core/src/menu.rs', '                if matches!(s.id, 326 | 327 | 335 | 373 | 438) || props(s.id).max_damage < 0 {', '                if matches!(s.id, 326 | 327 | 335 | 373 | 438) && props(s.id).max_damage < 0 {'),
    # menu#38
    ('crates/mc-core/src/menu.rs', '                        } else if s.size < max {', '                        } else if s.size <= max {'),
    # menu#41
    ('crates/mc-core/src/menu.rs', '            self.move_item_from_slot(slot, &mut st, 5 + a, 6 + a, false)', '            self.move_item_from_slot(slot, &mut st, 5 + a, 6 - a, false)'),
    # menu#43
    ('crates/mc-core/src/menu.rs', '            self.move_item_from_slot(slot, &mut st, 5 + a, 6 + a, false)', '            self.move_item_from_slot(slot, &mut st, 5 + a, 7 + a, false)'),
    # menu#50
    ('crates/mc-core/src/menu.rs', '                    && self.allowed(slot, &cur)', '                    || self.allowed(slot, &cur)'),
    # menu#51
    ('crates/mc-core/src/menu.rs', '                    && cur.size > self.menu.drag_slots.len() as i32', '                    || cur.size > self.menu.drag_slots.len() as i32'),
    # menu#52
    ('crates/mc-core/src/menu.rs', '                    && !self.menu.drag_slots.contains(&slot)', '                    || !self.menu.drag_slots.contains(&slot)'),
    # menu#53
    ('crates/mc-core/src/menu.rs', '                        if self.can_drag_into(Some(s), Some(&cur), true) && self.allowed(s, &cur) && cur.size >= self.menu.drag_slots.len() as i32 {', '                        if self.can_drag_into(Some(s), Some(&cur), true) || self.allowed(s, &cur) && cur.size >= self.menu.drag_slots.len() as i32 {'),
    # menu#54
    ('crates/mc-core/src/menu.rs', '                            if put.size > put.max_size() {', '                            if put.size >= put.max_size() {'),
    # menu#63
    ('crates/mc-core/src/menu.rs', '                            if h.id == cur.id && h.metadata == cur.metadata && matches_nbt(&h, &cur) {', '                            if h.id == cur.id && h.metadata == cur.metadata || matches_nbt(&h, &cur) {'),
    # menu#64
    ('crates/mc-core/src/menu.rs', '                                if n > self.max_stack(slot) - h.size {', '                                if n > self.max_stack(slot) + h.size {'),
    # menu#65
    ('crates/mc-core/src/menu.rs', '                            && (!props(h.id).has_custom_data || h.metadata == cur.metadata)', '                            && (!props(h.id).has_custom_data && h.metadata == cur.metadata)'),
    # menu#66
    ('crates/mc-core/src/menu.rs', '                            && matches_nbt(&h, &cur)', '                            || matches_nbt(&h, &cur)'),
    # menu#67
    ('crates/mc-core/src/menu.rs', '                                if rest.is_some_and(|r| r.size == 0) {', '                                if rest.is_some_and(|r| r.size != 0) {'),
    # menu#68
    ('crates/mc-core/src/menu.rs', '            let mut fits = hot_item.is_none() || in_inv && hot_item.as_ref().is_some_and(|h| self.allowed(slot, h));', '            let mut fits = hot_item.is_none() || in_inv || hot_item.as_ref().is_some_and(|h| self.allowed(slot, h));'),
    # menu#69
    ('crates/mc-core/src/menu.rs', '                fits |= empty > -1;', '                fits |= empty >= -1;'),
    # menu#70
    ('crates/mc-core/src/menu.rs', '        } else if action == 4 && self.inv.cursor.is_none() && id >= 0 {', '        } else if action == 4 && self.inv.cursor.is_none() || id >= 0 {'),
    # menu#72
    ('crates/mc-core/src/menu.rs', '        } else if action == 6 && id >= 0 {', '        } else if action != 6 && id >= 0 {'),
    # menu#73
    ('crates/mc-core/src/menu.rs', '        } else if action == 6 && id >= 0 {', '        } else if action == 6 && id > 0 {'),
    # menu#74
    ('crates/mc-core/src/menu.rs', '        } else if action == 6 && id >= 0 {', '        } else if action == 6 || id >= 0 {'),
    # menu#78
    ('crates/mc-core/src/menu.rs', '                            && (pass != 0 || self.get(s).unwrap().size != self.get(s).unwrap().max_size());', '                            || (pass != 0 || self.get(s).unwrap().size != self.get(s).unwrap().max_size());'),
    # menu#79
    ('crates/mc-core/src/menu.rs', '                            let n = (cur.max_size() - cur.size).min(self.get(s).unwrap().size);', '                            let n = (cur.max_size() + cur.size).min(self.get(s).unwrap().size);'),
    # menu#80
    ('crates/mc-core/src/menu.rs', '                            if taken.size <= 0 {', '                            if taken.size < 0 {'),
    # menu#83
    ('crates/mc-server/src/menu_net.rs', '            "buildHoe" => 6,', '            "buildHoe" => 7,'),
    # interact#0
    ('crates/mc-core/src/world/mining.rs', '        let eye = p.base.y + 1.62f32 as f64;', '        let eye = p.base.y - 1.62f32 as f64;'),
    # interact#1
    ('crates/mc-core/src/world/mining.rs', '        if id != 0 && crate::block::by_id(id).is_some_and(|b| b.material == Material::Water) {', '        if id != 0 && crate::block::by_id(id).is_some_and(|b| b.material != Material::Water) {'),
    # interact#2
    ('crates/mc-core/src/world/mining.rs', '            if meta >= 8 {', '            if meta > 8 {'),
    # interact#3
    ('crates/mc-core/src/world/mining.rs', '            let loss = (meta + 1) as f32 / 9.0f32 - 0.11111111f32;', '            let loss = (meta + 1) as f32 / 10.0f32 - 0.11111111f32;'),
    # interact#4
    ('crates/mc-core/src/world/mining.rs', '            let loss = (meta + 1) as f32 / 9.0f32 - 0.11111111f32;', '            let loss = (meta + 1) as f32 / 9.0f32 - 0.121111f32;'),
    # interact#7
    ('crates/mc-core/src/world/mining.rs', '            if matches!(e.id, 8 | 9 | 10 | 11 | 51) || e.material.props().replaceable {', '            if matches!(e.id, 8 | 9 | 11 | 11 | 51) || e.material.props().replaceable {'),
    # interact#8
    ('crates/mc-core/src/world/mining.rs', '            if matches!(e.id, 8 | 9 | 10 | 11 | 51) || e.material.props().replaceable {', '            if matches!(e.id, 8 | 9 | 10 | 11 | 52) || e.material.props().replaceable {'),
    # interact#9
    ('crates/mc-core/src/world/mining.rs', '            if matches!(e.id, 8 | 9 | 10 | 11 | 51) || e.material.props().replaceable {', '            if matches!(e.id, 8 | 9 | 10 | 11 | 51) && e.material.props().replaceable {'),
    # interact#10
    ('crates/mc-core/src/world/mining.rs', '        if ex.is_some_and(|e| e.material == Material::Decoration) && block == 145 {', '        if ex.is_some_and(|e| e.material != Material::Decoration) && block == 145 {'),
    # interact#11
    ('crates/mc-core/src/world/mining.rs', '        block > 0 && ex.is_none() && (at == 0 || crate::block::by_id(at).is_some_and(|b| b.material.props().replaceable))', '        block > 0 || ex.is_none() && (at == 0 || crate::block::by_id(at).is_some_and(|b| b.material.props().replaceable))'),
    # interact#12
    ('crates/mc-core/src/world/mining.rs', '            Some(b) if block < 256 && PLACEABLE.contains(&b.class) && block != 35 && block != 159 => b,', '            Some(b) if block < 256 && PLACEABLE.contains(&b.class) && block != 35 && block != 160 => b,'),
    # interact#13
    ('crates/mc-core/src/world/mining.rs', '            Some(b) if block < 256 && PLACEABLE.contains(&b.class) && block != 35 && block != 159 => b,', '            Some(b) if block < 256 && PLACEABLE.contains(&b.class) || block != 35 && block != 159 => b,'),
    # interact#14
    ('crates/mc-core/src/world/mining.rs', '            Some(b) if block < 256 && PLACEABLE.contains(&b.class) && block != 35 && block != 159 => b,', '            Some(b) if block < 257 && PLACEABLE.contains(&b.class) && block != 35 && block != 159 => b,'),
    # interact#15
    ('crates/mc-core/src/world/mining.rs', '            Some(b) if block < 256 && PLACEABLE.contains(&b.class) && block != 35 && block != 159 => b,', '            Some(b) if block < 256 || PLACEABLE.contains(&b.class) && block != 35 && block != 159 => b,'),
    # interact#17
    ('crates/mc-core/src/world/mining.rs', '        } else if clicked != 106 && clicked != 31 && clicked != 32 {', '        } else if clicked != 106 && clicked != 31 || clicked != 32 {'),
    # interact#19
    ('crates/mc-core/src/world/mining.rs', '                2 => z -= 1,', '                3 => z -= 1,'),
    # interact#20
    ('crates/mc-core/src/world/mining.rs', '                3 => z += 1,', '                4 => z += 1,'),
    # interact#21
    ('crates/mc-core/src/world/mining.rs', '                5 => x += 1,', '                6 => x += 1,'),
    # interact#24
    ('crates/mc-core/src/world/mining.rs', '                z: (z as f32 + 0.5f32) as f64,', '                z: (z as f32 + 0.51f32) as f64,'),
    # interact#31
    ('crates/mc-core/src/world/mining.rs', '        let angle = r.next_float() * pi * 2.0f32;', '        let angle = r.next_float() * pi * 3.0f32;'),
    # interact#37
    ('crates/mc-server/src/interact.rs', '            if dx * dx + dy * dy + dz * dz < 1024.0 {', '            if dx * dx + dy * dy + dz * dz < 1029.0 {'),
    # interact#38
    ('crates/mc-server/src/interact.rs', '            if dx * dx + dy * dy + dz * dz < 64.0 * 64.0 {', '            if dx * dx + dy * dy + dz * dz <= 64.0 * 64.0 {'),
    # interact#42
    ('crates/mc-server/src/interact.rs', '        if world.get_block(x, y, z) == 51 {', '        if world.get_block(x, y, z) == 52 {'),
    # interact#43
    ('crates/mc-server/src/interact.rs', '        let elapsed = self.players[idx].interaction.ticks - self.players[idx].interaction.mining_start;', '        let elapsed = self.players[idx].interaction.ticks + self.players[idx].interaction.mining_start;'),
    # interact#44
    ('crates/mc-server/src/interact.rs', '            if speed >= 0.7f32 {', '            if speed >= 0.71f32 {'),
    # interact#45
    ('crates/mc-server/src/interact.rs', '            if speed >= 0.7f32 {', '            if speed > 0.7f32 {'),
    # interact#46
    ('crates/mc-server/src/interact.rs', '        self.world_event(world, Some(nid), 2001, x, y, z, id + (meta << 12));', '        self.world_event(world, Some(nid), 2001, x, y, z, id + (meta << 13));'),
    # interact#47
    ('crates/mc-server/src/interact.rs', '        if action <= 2 {', '        if action < 2 {'),
    # interact#48
    ('crates/mc-server/src/interact.rs', '            if y >= 256 {', '            if y > 256 {'),
    # interact#51
    ('crates/mc-server/src/interact.rs', '            if !p.arm_swinging || p.arm_swinging_ticks >= 6 / 2 || p.arm_swinging_ticks < 0 {', '            if !p.arm_swinging || p.arm_swinging_ticks >= 6 / 3 || p.arm_swinging_ticks < 0 {'),
    # interact#52
    ('crates/mc-server/src/interact.rs', '            if !p.arm_swinging || p.arm_swinging_ticks >= 6 / 2 || p.arm_swinging_ticks < 0 {', '            if !p.arm_swinging || p.arm_swinging_ticks >= 7 / 2 || p.arm_swinging_ticks < 0 {'),
    # interact#53
    ('crates/mc-server/src/interact.rs', '            if !p.arm_swinging || p.arm_swinging_ticks >= 6 / 2 || p.arm_swinging_ticks < 0 {', '            if !p.arm_swinging || p.arm_swinging_ticks >= 6 / 2 || p.arm_swinging_ticks <= 0 {'),
    # interact#57
    ('crates/mc-server/src/interact.rs', '        } else if y < 255 || face != 1 && y < 256 {', '        } else if y < 256 || face != 1 && y < 256 {'),
    # interact#59
    ('crates/mc-server/src/interact.rs', '        } else if y < 255 || face != 1 && y < 256 {', '        } else if y < 255 || face == 1 && y < 256 {'),
    # interact#60
    ('crates/mc-server/src/interact.rs', '            let (dx, dy, dz) = (px - (x as f64 + 0.5), py - (y as f64 + 0.5), pz - (z as f64 + 0.5));', '            let (dx, dy, dz) = (px - (x as f64 + 0.5), py - (y as f64 + 0.5), pz - (z as f64 + 0.51));'),
    # interact#61
    ('crates/mc-server/src/interact.rs', '            let (dx, dy, dz) = (px - (x as f64 + 0.5), py - (y as f64 + 0.5), pz - (z as f64 + 0.5));', '            let (dx, dy, dz) = (px - (x as f64 + 0.5), py - (y as f64 - 0.5), pz - (z as f64 + 0.5));'),
    # interact#63
    ('crates/mc-server/src/interact.rs', '            let (dx, dy, dz) = (px - (x as f64 + 0.5), py - (y as f64 + 0.5), pz - (z as f64 + 0.5));', '            let (dx, dy, dz) = (px - (x as f64 + 0.51), py - (y as f64 + 0.5), pz - (z as f64 + 0.5));'),
    # interact#64
    ('crates/mc-server/src/interact.rs', '            if self.players[idx].teleported && dx * dx + dy * dy + dz * dz < 64.0 {', '            if self.players[idx].teleported && dx * dx + dy * dy + dz * dz <= 64.0 {'),
    # interact#66
    ('crates/mc-server/src/interact.rs', '                        if self.players[idx].teleported && used.is_some() {', '                        if self.players[idx].teleported || used.is_some() {'),
    # interact#67
    ('crates/mc-server/src/interact.rs', '                2 => z -= 1,', '                3 => z -= 1,'),
    # interact#68
    ('crates/mc-server/src/interact.rs', '                5 => x += 1,', '                6 => x += 1,'),
    # interact#69
    ('crates/mc-server/src/interact.rs', '            (Some(a), Some(b)) => a.size == b.size && a.id == b.id && a.metadata == b.metadata && a.nbt.is_none() && b.nbt.is_none(),', '            (Some(a), Some(b)) => a.size == b.size && a.id == b.id && a.metadata == b.metadata || a.nbt.is_none() && b.nbt.is_none(),'),
    # chat#0
    ('crates/mc-server/src/chat.rs', '            \'\\u{8}\' => out.push_str("\\\\b"),', '            \'\\u{9}\' => out.push_str("\\\\b"),'),
    # chat#1
    ('crates/mc-server/src/chat.rs', '            \'<\' | \'>\' | \'&\' | \'=\' | \'\\\'\' | \'\\u{2028}\' | \'\\u{2029}\' => out.push_str(&format!("\\\\u{:04x}", c as u32)),', '            \'<\' | \'>\' | \'&\' | \'=\' | \'\\\'\' | \'\\u{2029}\' | \'\\u{2029}\' => out.push_str(&format!("\\\\u{:04x}", c as u32)),'),
    # chat#7
    ('crates/mc-server/src/chat.rs', '        if self.players[idx].message_cooldown > 200 {', '        if self.players[idx].message_cooldown > 201 {'),
    # chat#8
    ('crates/mc-server/src/handler.rs', '        if health != sp.last_health || sp.last_hunger != food || (saturation == 0.0) != sp.was_hungry {', '        if health != sp.last_health || sp.last_hunger != food || (saturation != 0.0) != sp.was_hungry {'),
    # chat#9
    ('crates/mc-server/src/handler.rs', '        if health != sp.last_health || sp.last_hunger != food || (saturation == 0.0) != sp.was_hungry {', '        if health != sp.last_health || sp.last_hunger == food || (saturation == 0.0) != sp.was_hungry {'),
    # chat#12
    ('crates/mc-server/src/handler.rs', '            if pk.x == tx && d * d < 0.01 && pk.z == tz {', '            if pk.x == tx && d * d < 0.01 || pk.z == tz {'),
    # chat#13
    ('crates/mc-server/src/handler.rs', '            if self.players[idx].handler_ticks % 20 == 0 {', '            if self.players[idx].handler_ticks % 20 != 0 {'),
    # chat#14
    ('crates/mc-server/src/handler.rs', '            if self.players[idx].handler_ticks % 20 == 0 {', '            if self.players[idx].handler_ticks % 21 == 0 {'),
    # chat#15
    ('crates/mc-server/src/handler.rs', '        if has_pos && pk.min_y == -999.0 && pk.y == -999.0 {', '        if has_pos || pk.min_y == -999.0 && pk.y == -999.0 {'),
    # chat#16
    ('crates/mc-server/src/handler.rs', '        if has_pos && pk.min_y == -999.0 && pk.y == -999.0 {', '        if has_pos && pk.min_y == -999.0 && pk.y == -1004.0 {'),
    # chat#17
    ('crates/mc-server/src/handler.rs', '        if has_pos && pk.min_y == -999.0 && pk.y == -999.0 {', '        if has_pos && pk.min_y == -1004.0 && pk.y == -999.0 {'),
    # chat#18
    ('crates/mc-server/src/handler.rs', '        if has_pos && pk.min_y == -999.0 && pk.y == -999.0 {', '        if has_pos && pk.min_y == -999.0 && pk.y != -999.0 {'),
    # chat#19
    ('crates/mc-server/src/handler.rs', '            if stance > 1.65 || stance < 0.1 {', '            if stance > 1.65 || stance <= 0.1 {'),
    # chat#20
    ('crates/mc-server/src/handler.rs', '            if pk.x.abs() > 3.2E7 || pk.z.abs() > 3.2E7 {', '            if pk.x.abs() >= 3.2E7 || pk.z.abs() > 3.2E7 {'),
    # chat#21
    ('crates/mc-server/src/handler.rs', '            if pk.x.abs() > 3.2E7 || pk.z.abs() > 3.2E7 {', '            if pk.x.abs() > 3.2E7 || pk.z.abs() >= 3.2E7 {'),
    # chat#24
    ('crates/mc-server/src/handler.rs', '        let speed2 = mx * mx + my * my + mz * mz;', '        let speed2 = mx * mx + my * my - mz * mz;'),
    # chat#26
    ('crates/mc-server/src/handler.rs', '                p.exhaustion = (p.exhaustion + 0.2f32).min(40.0f32);', '                p.exhaustion = (p.exhaustion - 0.2f32).min(40.0f32);'),
    # chat#27
    ('crates/mc-server/src/handler.rs', '                p.exhaustion = (p.exhaustion + 0.2f32).min(40.0f32);', '                p.exhaustion = (p.exhaustion + 0.21f32).min(40.0f32);'),
    # chat#29
    ('crates/mc-server/src/handler.rs', '        let moved_wrongly = ex * ex + 0.0 * 0.0 + ez * ez > 0.0625 && !creative;', '        let moved_wrongly = ex * ex + 0.0 * 0.01 + ez * ez > 0.0625 && !creative;'),
    # chat#30
    ('crates/mc-server/src/handler.rs', '        let moved_wrongly = ex * ex + 0.0 * 0.0 + ez * ez > 0.0625 && !creative;', '        let moved_wrongly = ex * ex + 0.0 * 0.0 + ez * ez >= 0.0625 && !creative;'),
    # chat#31
    ('crates/mc-server/src/handler.rs', '        let moved_wrongly = ex * ex + 0.0 * 0.0 + ez * ez > 0.0625 && !creative;', '        let moved_wrongly = ex * ex + 0.01 * 0.0 + ez * ez > 0.0625 && !creative;'),
    # chat#32
    ('crates/mc-server/src/handler.rs', '        let moved_wrongly = ex * ex + 0.0 * 0.0 + ez * ez > 0.0625 && !creative;', '        let moved_wrongly = ex * ex + 0.0 * 0.0 - ez * ez > 0.0625 && !creative;'),
    # chat#33
    ('crates/mc-server/src/handler.rs', '        let moved_wrongly = ex * ex + 0.0 * 0.0 + ez * ez > 0.0625 && !creative;', '        let moved_wrongly = ex * ex - 0.0 * 0.0 + ez * ez > 0.0625 && !creative;'),
    # chat#34
    ('crates/mc-server/src/handler.rs', '        let moved_wrongly = ex * ex + 0.0 * 0.0 + ez * ez > 0.0625 && !creative;', '        let moved_wrongly = ex * ex + 0.0 * 0.0 + ez * ez > 0.0725 && !creative;'),
    # chat#35
    ('crates/mc-server/src/handler.rs', '            let b = p.base.shape.grown(g, g, g).expanded(0.0, -0.55, 0.0);', '            let b = p.base.shape.grown(g, g, g).expanded(0.0, -0.56, 0.0);'),
    # chat#36
    ('crates/mc-server/src/handler.rs', '            p.abilities.creative_mode || w.contains_non_air(&b)', '            p.abilities.creative_mode && w.contains_non_air(&b)'),
    # chat#37
    ('crates/mc-server/src/handler.rs', '        } else if dy >= -0.03125 {', '        } else if dy >= -0.04125 {'),
    # chat#38
    ('crates/mc-server/src/handler.rs', '        with_player(world, eid, |w, p| w.player_handle_fall(p, cur_y - start_y, pk.on_ground));', '        with_player(world, eid, |w, p| w.player_handle_fall(p, cur_y + start_y, pk.on_ground));'),
    # chat#39
    ('crates/mc-server/src/handler.rs', '            11 => {', '            12 => {'),
    # chat#40
    ('crates/mc-server/src/handler.rs', '            14 => {', '            15 => {'),
    # chat#45
    ('crates/mc-server/src/handler.rs', '                        pl.player_flags &= !2;', '                        pl.player_flags &= !3;'),
    # chat#48
    ('crates/mc-server/src/handler.rs', '            102 => {', '            103 => {'),
    # chat#49
    ('crates/mc-server/src/handler.rs', '            15 => {', '            16 => {'),
]
