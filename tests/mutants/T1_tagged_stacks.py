"""T1: tagged stacks in pickups / hoppers, the held-item slot packet, the bat spawn egg (oracle_tagstacks)."""
I_ = 'crates/mc-core/src/inventory.rs'
H_ = 'crates/mc-core/src/world/hoppers.rs'
S_ = 'crates/mc-core/src/world/monsters.rs'
X_ = 'crates/mc-server/src/interact.rs'
E_ = 'crates/mc-core/src/world/spawn_eggs.rs'
MUTS = [
    # PlayerInventory.getSlotWithSpace
    (I_, '                    && (!has_custom_data(s) || s.metadata == item.metadata)\n                    && matches_nbt(s, item)', '                    && (!has_custom_data(s) || s.metadata == item.metadata)'),
    (I_, '    crate::world::World::item_nbt_matches(a.nbt.as_ref(), b.nbt.as_ref())\n}', '    let _ = (a, b);\n    true\n}'),
    (I_, 's.nbt = item.nbt.as_ref().map(|n| n.copy());', 's.nbt = None;'),
    # HopperBlockEntity.canMergeItems
    (H_, '        super::monsters::nbt_matches(a.nbt.as_ref(), b.nbt.as_ref())\n    }', '        let _ = (a, b);\n        true\n    }'),
    (H_, '        if a.size > a.max_size() {\n            return false;\n        }\n        // ItemStack.matchesNbt', '        if a.size >= a.max_size() {\n            return false;\n        }\n        // ItemStack.matchesNbt'),
    (H_, 'if a.id != b.id || a.metadata != b.metadata {\n            return false;\n        }\n        if a.size > a.max_size()', 'if a.id != b.id {\n            return false;\n        }\n        if a.size > a.max_size()'),
    # the tag comparison itself
    (S_, '        (None, Some(_)) => false,\n        (Some(a), Some(b)) => nbt_eq(a, b),', '        (None, Some(_)) => true,\n        (Some(a), Some(b)) => nbt_eq(a, b),'),
    (S_, '        (Some(a), Some(b)) => nbt_eq(a, b),\n        (Some(_), None) => false,', '        (Some(a), Some(b)) => nbt_eq(a, b),\n        (Some(_), None) => true,'),
    # handlePlace: ItemStack.matches(selected, packet.itemInHand)
    (X_, '&& mc_core::world::World::item_nbt_matches(a.nbt.as_ref(), theirs.as_ref())', '&& a.nbt.is_none() && theirs.is_none()'),
    (X_, 'a.size == b.size && a.id == b.id && a.metadata == b.metadata && mc_core::world::World::item_nbt_matches', 'a.id == b.id && a.metadata == b.metadata && mc_core::world::World::item_nbt_matches'),
    (X_, '                    c.name = n.name.clone();\n                    c\n                });\n                a.size == b.size && a.id == b.id && a.metadata == b.metadata && mc_core::world::World::item_nbt_matches', '                    c\n                });\n                a.size == b.size && a.id == b.id && a.metadata == b.metadata && mc_core::world::World::item_nbt_matches'),
    # the bat spawn egg
    (E_, '        let g = b.living.random.next_gaussian();\n        b.living.follow_mods', '        let g = 0.0;\n        b.living.follow_mods'),
    (E_, 'if b.roosting && b.living.random.next_int_bounded(4) != 0 {', 'if b.roosting && b.living.random.next_int_bounded(4) == 0 {'),
    (E_, '+ 1.0f32) * 0.95f32;\n        let (x, y, z) = (b.base.x, b.base.y - b.base.eye_height as f64, b.base.z);\n        self.entity_notify(EntityEvent::Sound { name: "mob.bat.idle"', '+ 1.0f32);\n        let (x, y, z) = (b.base.x, b.base.y - b.base.eye_height as f64, b.base.z);\n        self.entity_notify(EntityEvent::Sound { name: "mob.bat.idle"'),
    (E_, 'let yaw = wrap_degrees_f(self.random.next_float() * 360.0f32);\n        Self::set_position_and_angles(&mut b.base', 'let yaw = 0.0f32;\n        Self::set_position_and_angles(&mut b.base'),
    (E_, '        b.living.head_yaw = b.base.yaw;\n        b.living.body_yaw = b.base.yaw;\n        // MobEntity.initialize', '        b.living.body_yaw = b.base.yaw;\n        // MobEntity.initialize'),
    (E_, 'volume: 0.1f32, pitch, except: None });\n    }\n\n    /// `initialize(null)`', 'volume: 0.2f32, pitch, except: None });\n    }\n\n    /// `initialize(null)`'),
    (E_, 'b.living.custom_name = n;', 'let _ = n;'),
    (E_, '                self.bat_play_ambient_sound(&mut b);\n                self.entity_map.insert(eid, Entity::Bat(b));', '                self.entity_map.insert(eid, Entity::Bat(b));'),
]
