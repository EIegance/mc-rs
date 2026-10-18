"""S5: looting, respiration, offers' tag names (oracle_looting, oracle_respiration, oracle_trade2)."""
M_ = 'crates/mc-core/src/world/mobs.rs'
C_ = 'crates/mc-core/src/world/combat.rs'
J_ = 'crates/mc-core/src/world/projectiles.rs'
P_ = 'crates/mc-core/src/world/protection.rs'
H_ = 'crates/mc-core/src/world/hazards.rs'
S_ = 'crates/mc-core/src/world/monsters.rs'
MUTS = [
    # the rare drop and the equipment drop
    (M_, 'let r = l.random.next_int_bounded(200) - looting;', 'let r = l.random.next_int_bounded(200);'),
    (M_, 'l.random.next_float() - looting as f32 * 0.01f32 < chance', 'l.random.next_float() - looting as f32 * 0.02f32 < chance'),
    # the attacker's looting level: melee, an arrow's shooter
    (C_, 'looting: super::monsters::ench_level(held.as_ref(), 21) };', 'looting: super::monsters::ench_level(held.as_ref(), 22) };'),
    (J_, 'Some(Entity::Player(sp)) => Attacker { id: sid, x: sp.base.x, y: sp.base.y, z: sp.base.z, player: true, living: true, looting: super::monsters::ench_level(sp.inventory.items[sp.selected_slot as usize].as_ref(), 21) },\n            Some(Entity::PathMob(sm)) => Attacker { id: sid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true, looting: 0 },\n            Some(_) => panic!',
     'Some(Entity::Player(sp)) => Attacker { id: sid, x: sp.base.x, y: sp.base.y, z: sp.base.z, player: true, living: true, looting: 0 },\n            Some(Entity::PathMob(sm)) => Attacker { id: sid, x: sm.base.x, y: sm.base.y, z: sm.base.z, player: false, living: true, looting: 0 },\n            Some(_) => panic!'),
    (M_, 'let looting = attacker.filter(|a| a.player).map_or(0, |a| a.looting);', 'let looting = attacker.map_or(0, |a| a.looting);'),
    # each kind's dropItems
    (M_, '                    if looting > 0 {\n                        count += r.next_int_bounded(looting + 1);\n                    }', '                    if looting > 1 {\n                        count += r.next_int_bounded(looting + 1);\n                    }'),
    (M_, 'let n = r.next_int_bounded(3) + r.next_int_bounded(1 + looting);\n                for _ in 0..n {\n                    drops.push(crate::item::ItemStack::new(288, 1, 0));', 'let n = r.next_int_bounded(3) + r.next_int_bounded(1);\n                for _ in 0..n {\n                    drops.push(crate::item::ItemStack::new(288, 1, 0));'),
    (M_, 'let n = r.next_int_bounded(3) + 1 + r.next_int_bounded(1 + looting);\n                for _ in 0..n {\n                    drops.push(crate::item::ItemStack::new(if burning { 320 }', 'let n = r.next_int_bounded(3) + 1 + r.next_int_bounded(1);\n                for _ in 0..n {\n                    drops.push(crate::item::ItemStack::new(if burning { 320 }'),
    (M_, 'let n = r.next_int_bounded(3) + 1 + r.next_int_bounded(1 + looting);\n                for _ in 0..n {\n                    drops.push(crate::item::ItemStack::new(if burning { 364 }', 'let n = r.next_int_bounded(3) + 1 + r.next_int_bounded(1);\n                for _ in 0..n {\n                    drops.push(crate::item::ItemStack::new(if burning { 364 }'),
    (M_, 'Loot::Zombie => {\n                let mut n = r.next_int_bounded(3);\n                if looting > 0 {', 'Loot::Zombie => {\n                let mut n = r.next_int_bounded(3);\n                if looting > 1 {'),
    (M_, '// ZombiePigmanEntity.dropItems: rotten flesh, then gold nuggets\n                let n = r.next_int_bounded(2 + looting);', '// ZombiePigmanEntity.dropItems: rotten flesh, then gold nuggets\n                let n = r.next_int_bounded(2);'),
    (M_, 'Loot::Skeleton => {\n                let n = r.next_int_bounded(3 + looting);', 'Loot::Skeleton => {\n                let n = r.next_int_bounded(3);'),
    (M_, 'r.next_int_bounded(3 + looting) - 1;', 'r.next_int_bounded(3) - 1;'),
    (M_, '|| r.next_int_bounded(1 + looting) > 0) {', '|| r.next_int_bounded(1) > 0) {'),
    (M_, 'let n = r.next_int_bounded(3) + r.next_int_bounded(1 + looting);\n                for _ in 0..n {\n                    drops.push(crate::item::ItemStack::new(289', 'let n = r.next_int_bounded(3) + r.next_int_bounded(1);\n                for _ in 0..n {\n                    drops.push(crate::item::ItemStack::new(289'),
    (M_, 'let n = r.next_int_bounded(2 + looting);\n                    for _ in 0..n {\n                        drops.push(crate::item::ItemStack::new(369', 'let n = r.next_int_bounded(2);\n                    for _ in 0..n {\n                        drops.push(crate::item::ItemStack::new(369'),
    (M_, 'let mut n = r.next_int_bounded(4) - 2;\n                    if looting > 0 {', 'let mut n = r.next_int_bounded(4) - 2;\n                    if looting > 1 {'),
    (M_, 'Loot::Enderman => {\n                let n = r.next_int_bounded(2 + looting);', 'Loot::Enderman => {\n                let n = r.next_int_bounded(2);'),
    (M_, 'let n = r.next_int_bounded(3 + looting) + 1;', 'let n = r.next_int_bounded(3) + 1;'),
    # respiration
    (P_, 'if level > 0 && random.next_int_bounded(level + 1) > 0 {', 'if level > 0 && random.next_int_bounded(level + 1) >= 0 {'),
    (P_, 'let level = highest_level(equipment, 5);\n    if level > 0 &&', 'let level = highest_level(equipment, 6);\n    if level > 0 &&'),
    (H_, 'super::protection::update_breath_underwater(&p.inventory.armor, p.living.breath, &p.living.random);', 'super::protection::update_breath_underwater(&p.inventory.armor[1..], p.living.breath, &p.living.random);'),
    (M_, 'super::protection::update_breath_underwater(&l.equipment, l.breath, &l.random);', 'super::protection::update_breath_underwater(&[], l.breath, &l.random);'),
    # the offers' stack tags renamed by the villager's save (an enchanted book in the result slot)
    (S_, '                        Self::rename_offer_list(&mut ctx.offers);', '                        let _ = &ctx;'),
    (S_, '                    m.living.equipment.iter_mut().for_each(rename);\n                    Self::rename_offer_tags(m);', '                    m.living.equipment.iter_mut().for_each(rename);'),
]
