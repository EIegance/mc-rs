"""Mutants of B4c (the tail of an end portal crossing for non-living entities, the maps' holders in other dimensions, the helmet under an anvil)."""
C = 'crates/mc-core/src/world/dimension.rs'
M = 'crates/mc-core/src/world/mobs.rs'
P = 'crates/mc-core/src/world/mining.rs'
A = 'crates/mc-core/src/world/anvil.rs'
MP = 'crates/mc-core/src/world/maps.rs'
S = 'crates/mc-server/src/lib.rs'
MUTS = [
    # the helmet under an anvil: the mobs' path, the player's path, the wear formula, the softening
    (M, '        if flags.block && l.equipment[4].is_some() {', '        if false && l.equipment[4].is_some() {'),
    (M, '            let wear = (amount * 4.0f32 + l.random.next_float() * amount * 2.0f32) as i32;', '            let wear = (amount * 4.0f32 + l.random.next_float() * amount * 1.0f32) as i32;'),
    (M, '            amount *= 0.75f32;\n        }\n        l.walk_animation_speed = 1.5;', '            amount *= 0.5f32;\n        }\n        l.walk_animation_speed = 1.5;'),
    (P, "if matches!(source, PlayerDamage::Anvil | PlayerDamage::FallingBlock) && p.inventory.armor[3].is_some() {", "if matches!(source, PlayerDamage::Anvil) && p.inventory.armor[3].is_some() {"),
    (P, '            let wear = (amount * 4.0f32 + p.living.random.next_float() * amount * 2.0f32) as i32;', '            let wear = (amount * 4.0f32 + p.living.random.next_float() * amount * 3.0f32) as i32;'),
    (P, '            amount *= 0.75f32;\n        }\n        let l = &mut p.living;', '            amount *= 1.0f32;\n        }\n        let l = &mut p.living;'),
    (A, '                m.living.damage_flags = crate::entity::DamageFlags::BLOCK;\n', ''),
    # the tail of the non-living kinds in the destination
    (C, '                    self.item_tick_rest(it, x, y, z);', '                    let _ = (it, x, y, z);'),
    (C, '                    self.orb_tick_rest(o);', '                    let _ = o;'),
    (C, '            Entity::FallingBlock(f) => self.falling_tick_rest(f, damage, fizz, x, z),', '            Entity::FallingBlock(_) => {}'),
    (C, '            Entity::PrimedTnt(t) => self.tnt_tick_rest(t, damage, fizz, x, z),', '            Entity::PrimedTnt(_) => {}'),
    (C, '            Entity::Firework(f) => self.firework_move_after(f, damage, fizz, x, z),', '            Entity::Firework(_) => {}'),
    (C, '        Self::move_tail_fire(base, contact, wet, 0)\n', '        let _ = (contact, wet);\n        false\n'),
    (C, '        if contact && !base.immune_to_fire {\n            damage.push(crate::entity::HazardOp::Fire);', '        if false {\n            damage.push(crate::entity::HazardOp::Fire);'),
    # the maps' holders in other dimensions
    (MP, '            _ => foreign.iter().find(|p| p.base.id == pid && p.base.network_id == nid),', '            _ => None,'),
    (MP, '            Some(Entity::Player(p)) if p.base.network_id == nid => Some(p),', '            Some(Entity::Player(p)) => Some(p),'),
    (S, '                .filter(|p| p.dim != world.dimension)\n                .filter_map(|p| match self.others.iter().find(|o| o.world.dimension == p.dim)?.world.entity_map.get(&p.eid) {\n                    Some(mc_core::entity::Entity::Player(pl)) => Some((**pl).clone()),', '                .filter(|p| p.dim == world.dimension)\n                .filter_map(|p| match self.others.iter().find(|o| o.world.dimension == p.dim)?.world.entity_map.get(&p.eid) {\n                    Some(mc_core::entity::Entity::Player(pl)) => Some((**pl).clone()),'),
]
