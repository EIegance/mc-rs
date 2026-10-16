"""E1 mutants (client effects: packets 41 / 42 / 44, the client's effect tick, the swirl, the jump boost, the effect list)."""
MUTS = [
    # the multiplayer branch of the player's effect tick
    ('crates/mc-core/src/world/effects.rs', '        if self.is_multiplayer {\n            self.client_player_tick_effects(p);', '        if !self.is_multiplayer {\n            self.client_player_tick_effects(p);'),
    # packet 41: the undead immunities, the combine, the flag
    ('crates/mc-core/src/world/effects.rs', '        if !Self::can_have_effect(undead, inst.id) {\n            return;\n        }\n        let id = inst.id;\n        if let Some(cur)', '        let id = inst.id;\n        if let Some(cur)'),
    ('crates/mc-core/src/world/effects.rs', '            cur.combine(&inst);\n        } else {\n            self.effects.insert(id, inst);', '            *cur = inst;\n        } else {\n            self.effects.insert(id, inst);'),
    # packet 42
    ('crates/mc-core/src/world/effects.rs', '    pub fn client_remove_effect(&mut self, id: i32) {\n        self.effects.remove(&id);', '    pub fn client_remove_effect(&mut self, id: i32) {\n        let _ = id;'),
    # the client tick: the time runs down, nothing is removed
    ('crates/mc-core/src/world/effects.rs', '            if inst.duration > 0 {\n                inst.duration -= 1;\n            }\n            if inst.duration > 0 && inst.duration % 600 == 0 {', '            if inst.duration > 0 {\n                inst.duration += 0;\n            }\n            if inst.duration > 0 && inst.duration % 600 == 0 {'),
    # the swirl: ambient name, colour channels, height, draws
    ('crates/mc-core/src/world/effects.rs', 'name: if ambient { "mobSpellAmbient" } else { "mobSpell" }.into(),', 'name: if !ambient { "mobSpellAmbient" } else { "mobSpell" }.into(),'),
    ('crates/mc-core/src/world/effects.rs', 'vel: ((color >> 16 & 0xFF) as f64 / 255.0,', 'vel: ((color >> 8 & 0xFF) as f64 / 255.0,'),
    ('crates/mc-core/src/world/effects.rs', 'e.y + dy * e.height as f64 - e.eye_height as f64,', 'e.y + dy * e.height as f64 + e.eye_height as f64,'),
    ('crates/mc-core/src/world/effects.rs', 'pos: (e.x + (dx - 0.5) * e.width as f64,', 'pos: (e.x + (dx + 0.5) * e.width as f64,'),
    ('crates/mc-core/src/world/effects.rs', '            if ambient {\n                v &= self.random.next_int_bounded(5) == 0;\n            }\n            if v && color > 0 {\n                let dx', '            if !ambient {\n                v &= self.random.next_int_bounded(5) == 0;\n            }\n            if v && color > 0 {\n                let dx'),
    # the jump boost
    ('crates/mc-core/src/world/mobs.rs', 'e.velocity_y += ((amp + 1) as f32 * 0.1f32) as f64;', 'e.velocity_y += (amp as f32 * 0.1f32) as f64;'),
    ('crates/mc-core/src/world/mobs.rs', 'e.velocity_y += ((amp + 1) as f32 * 0.1f32) as f64;', 'e.velocity_y += ((amp + 1) as f32 * 0.2f32) as f64;'),
    # the client's handling
    ('crates/client/src/game/remote.rs', '    inst.permanent = duration == 32767;', '    inst.permanent = duration != 32767;'),
    ('crates/client/src/game/remote.rs', '                body.living.speed_mods = mods;\n                body.living.speed_dirty = true;', '                body.living.speed_mods.extend(mods);\n                body.living.speed_dirty = true;'),
    ('crates/client/src/game/remote.rs', '                body.living.max_health = mc_core::entity::attribute_value(*base, &mods) as f32;', '                body.living.max_health = *base as f32;'),
    ('crates/client/src/game/remote.rs', '            "generic.movementSpeed" => {\n                body.living.speed_mods = mods;', '            "generic.movementSpeed2" => {\n                body.living.speed_mods = mods;'),
    # the packet -> event step
    ('crates/client/src/net_client/mod.rs', '                    ev.push(Event::SelfEffectRemoved(p.effect as i32));', '                    let _ = p.effect;'),
    ('crates/client/src/net_client/mod.rs', '(7, Some(mc_net::packets::SyncedValue::Int(c))) => color = Some(*c),', '(8, Some(mc_net::packets::SyncedValue::Int(c))) => color = Some(*c),'),
    ('crates/client/src/net_client/mod.rs', '                    let entries = p.entries.iter().map(|e| (e.id.to_string(), e.baseValue, e.modifiers.iter().map(|m| (m.value, m.operation, m.id)).collect())).collect();', '                    let entries = p.entries.iter().map(|e| (e.id.to_string(), e.baseValue, e.modifiers.iter().map(|m| (m.value, 0, m.id)).collect())).collect();'),
    # the effect list's permanent duration
    ('crates/client/src/inventory_screen.rs', '    if permanent {\n        "**:**"', '    if !permanent {\n        "**:**"'),
    # Blindness stops a sprint from starting
    ('crates/mc-core/src/world/walk.rs', 'if keys.sprint && p.base.on_ground && forward >= 0.8f32 && !sneaking && !p.base.sprinting && can_sprint && p.item_in_use.is_none() && !p.living.has_effect(super::effects::BLINDNESS) {', 'if keys.sprint && p.base.on_ground && forward >= 0.8f32 && !sneaking && !p.base.sprinting && can_sprint && p.item_in_use.is_none() {'),
]
