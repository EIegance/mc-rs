"""A1 (part 1, statistics and achievements the server sends): mutants of the new call sites and of the table / achievement wiring."""
MUTS = [
    # onARail: the threshold, the three axes, the id, the start position reset
    ('crates/mc-core/src/world/vehicles.rs', 'if a * a + b * b + c * c >= 1000000.0f32 {', 'if a * a + b * b + c * c > 1000000.0f32 {'),
    ('crates/mc-core/src/world/vehicles.rs', '(sy - fy) as f32, (sz - fz) as f32);', '0.0f32, (sz - fz) as f32);'),
    ('crates/mc-core/src/world/vehicles.rs', '(sx - fx) as f32, (sy - fy) as f32, (sz - fz) as f32);', '(sx - fx) as f32, (sy - fy) as f32, 0.0f32);'),
    ('crates/mc-core/src/world/vehicles.rs', 'stat: 5242880 + 11, amount: 1', 'stat: 5242880 + 10, amount: 1'),
    ('crates/mc-core/src/world/players.rs', 'if p.base.vehicle.is_none() {\n            p.minecart_travel_start = None;', 'if false {\n            p.minecart_travel_start = None;'),
    # flyPig: the fall distance, the id
    ('crates/mc-core/src/world/mobs.rs', 'distance > 5.0f32 && !self.remote_mob_move', 'distance >= 5.0f32 && !self.remote_mob_move'),
    ('crates/mc-core/src/world/mobs.rs', 'stat: 5242880 + 15, amount: 1', 'stat: 5242880 + 14, amount: 1'),
    # snipeSkeleton: the distance, the id, the player attacker
    ('crates/mc-core/src/world/mobs.rs', 'if dx * dx + dz * dz >= 2500.0 {', 'if dx * dx + dz * dz >= 2000.0 {'),
    ('crates/mc-core/src/world/mobs.rs', 'if dx * dx + dz * dz >= 2500.0 {', 'if dx * dx + dz * dz >= 3300.0 {'),
    ('crates/mc-core/src/world/mobs.rs', 'stat: 5242880 + 16, amount: 1', 'stat: 5242880 + 17, amount: 1'),
    ('crates/mc-core/src/world/mobs.rs', 'if let Some(a) = attacker.filter(|a| a.player) {\n                let (dx, dz)', 'if let Some(a) = attacker {\n                let (dx, dz)'),
    # the carrot on a stick breaks
    ('crates/mc-core/src/world/pig_ride.rs', 'stat: 16973824 + CARROT_ON_A_STICK, amount: 1 });\n                }\n                if st.size == 0 {', 'stat: 16973824 + CARROT_ON_A_STICK + 1, amount: 1 });\n                }\n                if st.size == 0 {'),
    # recipe remainders
    ('crates/mc-core/src/menu.rs', 'if matches!(id, 326 | 327 | 335) {', 'if matches!(id, 326 | 327) {'),
    ('crates/mc-core/src/menu.rs', 'let mut rem = ItemStack::new(325, 1, 0);', 'let mut rem = ItemStack::new(325, 2, 0);'),
    # the achievements of the crafting menus and the pickups
    ('crates/mc-core/src/menu.rs', '116 => "enchantments",', '116 => "bookcase",'),
    ('crates/mc-core/src/menu.rs', 'if id == 350 {\n            self.events.push(MenuEvent::Achievement("cookFish"));', 'if id == 349 {\n            self.events.push(MenuEvent::Achievement("cookFish"));'),
    ('crates/mc-server/src/menu_net.rs', '"bakeCake" => 8,', '"bakeCake" => 9,'),
    ('crates/mc-core/src/world/players.rs', '264 => Some(17),', '264 => Some(16),'),
    ('crates/mc-core/src/world/players.rs', '369 => Some(20),', '369 => Some(21),'),
    # kills and deaths
    ('crates/mc-core/src/world/mobs.rs', 'stat: 5242880 + 13, amount: 1', 'stat: 5242880 + 12, amount: 1'),
    ('crates/mc-core/src/world/mobs.rs', 'player: k, stat: 2023, amount: 1', 'player: k, stat: 2024, amount: 1'),
    ('crates/mc-core/src/world/mining.rs', 'stat: 2022, amount: 1', 'stat: 2021, amount: 1'),
    ('crates/mc-core/src/world/hazards.rs', 'stat: 2024, amount: 1', 'stat: 2023, amount: 1'),
    # overkill
    ('crates/mc-core/src/world/combat.rs', 'if total >= 18.0f32 {', 'if total >= 200.0f32 {'),
    # the tables
    ('crates/mc-server/src/interact.rs', '*e = Some(16777216 + b);', '*e = Some(16777216 + b + 1);'),
    ('crates/mc-server/src/interact.rs', '(2, 3), (60, 3)];', '(2, 3), (60, 2)];'),
    ('crates/mc-server/src/interact.rs', 'p.max_damage > 0 && !p.has_custom_data).map(|_| 16973824 + id)', 'p.max_damage > 1 && !p.has_custom_data).map(|_| 16973824 + id)'),
]
