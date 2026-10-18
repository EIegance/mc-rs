"""S4 mutants: spawn protection with operators (test mc-server/oracle_spawnprot)."""
MUTS = [
    # the Chebyshev distance: <= radius
    ('crates/mc-server/src/interact.rs', '.max(z.wrapping_sub(sz).wrapping_abs()) <= radius', '.max(z.wrapping_sub(sz).wrapping_abs()) < radius'),
    # the metric: max, not min
    ('crates/mc-server/src/interact.rs', 'x.wrapping_sub(sx).wrapping_abs().max(z.wrapping_sub(sz).wrapping_abs()) <= radius', 'x.wrapping_sub(sx).wrapping_abs().min(z.wrapping_sub(sz).wrapping_abs()) <= radius'),
    # an empty operator list protects nothing
    ('crates/mc-server/src/interact.rs', '|| self.ops.is_empty() ||', '|| false ||'),
    # operators are exempt
    ('crates/mc-server/src/interact.rs', '|| self.is_op(&self.players[idx].name) ||', '|| false ||'),
    # a radius of 0 turns it off
    ('crates/mc-server/src/interact.rs', '|| self.spawn_protection <= 0 {', '|| self.spawn_protection < 0 {'),
    # the dig start
    ('crates/mc-server/src/interact.rs', '                if !self.is_spawn_protected(world, idx, x, z) {\n                    self.start_mining_block(world, idx, x, y, z, face);', '                if true {\n                    self.start_mining_block(world, idx, x, y, z, face);'),
    # the block use
    ('crates/mc-server/src/interact.rs', ' < 64.0 && !self.is_spawn_protected(world, idx, x, z) {', ' < 64.0 && true {'),
    # World.canModify: the same distance
    ('crates/mc-core/src/world.rs', '.max((z.wrapping_sub(sz)).wrapping_abs()) > radius', '.max((z.wrapping_sub(sz)).wrapping_abs()) >= radius'),
    # the items that ask canModify
    ('crates/mc-core/src/world/tools.rs', '        if let Some(h) = hit.filter(|h| self.can_modify(h.x, h.z)) {', '        if let Some(h) = hit.filter(|h| true) {'),
    ('crates/mc-core/src/world/brewing.rs', '.filter(|h| self.can_modify(h.x, h.z)) {', '.filter(|h| true) {'),
    ('crates/mc-core/src/world/spawn_eggs.rs', '.filter(|h| self.can_modify(h.x, h.z)) {', '.filter(|h| true) {'),
    ('crates/mc-core/src/world/tools.rs', '        if let Some(h) = self.player_use_target(p, true).filter(|h| self.can_modify(h.x, h.z)) {\n            // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)\n            if self.get_material(h.x, h.y, h.z) == Material::Water && self.get_block_metadata(h.x, h.y, h.z) == 0', '        if let Some(h) = self.player_use_target(p, true).filter(|h| true) {\n            // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)\n            if self.get_material(h.x, h.y, h.z) == Material::Water && self.get_block_metadata(h.x, h.y, h.z) == 0'),
    # the lily pad needs air above the water and a still source
    ('crates/mc-core/src/world/tools.rs', ' && self.is_air(h.x, h.y + 1, h.z) {', ' && true {'),
    ('crates/mc-core/src/world/tools.rs', '&& self.get_block_metadata(h.x, h.y, h.z) == 0 && self.is_air(h.x, h.y + 1, h.z) {', '&& self.is_air(h.x, h.y + 1, h.z) {'),
]
