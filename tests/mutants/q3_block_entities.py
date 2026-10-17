C = 'crates/mc-core/src/world/chests.rs'
B = 'crates/mc-core/src/world/block_entities.rs'
P = 'crates/mc-core/src/world/pistons.rs'
K = 'crates/mc-core/src/chunk.rs'
N = 'crates/client/src/net_client/chunks.rs'
E = 'crates/client/src/net_client/block_entities.rs'
R = 'crates/client/src/block_entity_render.rs'
MUTS = [
    # the kind a chest block entity reads from its block (0 a chest, 1 a trapped chest)
    (C, '        let kind = (id == 146) as i32;\n        if let Some(c) = self.chest_entity(x, y, z) {', '        let kind = (id == 54) as i32;\n        if let Some(c) = self.chest_entity(x, y, z) {'),
    # updateShape pairs by the kind of the chest itself
    (C, '        let kind = self.chest_type_of(x, y, z);\n        let found = self.chest_find_neighbors(kind, x, y, z);\n        if let Some(c) = self.chest_entity(x, y, z) {', '        let kind = 0;\n        let found = self.chest_find_neighbors(kind, x, y, z);\n        if let Some(c) = self.chest_entity(x, y, z) {'),
    # markRemoved tells the neighbours it is removed
    (C, '                self.chest_combine(nx, ny, nz, me, dir, true);', '                self.chest_combine(nx, ny, nz, me, dir, false);'),
    # the server's recount of the viewers does not run on a client
    (C, '        let recount = !multiplayer && c.viewers != 0', '        let recount = c.viewers != 0'),
    # World.playSound of a client is silent (the chest's opening sound)
    (C, '            if !self.is_multiplayer {\n                self.entity_notify(EntityEvent::Sound { name: "random.chestopen", x: sx, y: y as f64 + 0.5, z: sz, volume: 0.5f32, pitch, except: None });', '            if self.is_multiplayer {\n                self.entity_notify(EntityEvent::Sound { name: "random.chestopen", x: sx, y: y as f64 + 0.5, z: sz, volume: 0.5f32, pitch, except: None });'),
    # an ender chest of a client does not queue its block event
    (C, '            if self.is_multiplayer {\n                // (`World.addBlockEvent` on a client runs `doEvent` at once', '            if false {\n                // (`World.addBlockEvent` on a client runs `doEvent` at once'),
    # the client's list: ender chests and beacons tick
    (C, '                Some(BlockEntity::EnderChest(_)) => self.ender_chest_tick(x, y, z),\n                Some(BlockEntity::Beacon', '                Some(BlockEntity::EnderChest(_)) => {}\n                Some(BlockEntity::Beacon'),
    (C, '                Some(BlockEntity::Beacon { .. }) => self.beacon_tick(x, y, z),', '                Some(BlockEntity::Beacon { .. }) => {}'),
    # block event 54 goes to the block entity that is there
    (C, '            Some(BlockEntity::EnderChest(c)) if kind == 1 => c.viewers = data,', '            Some(BlockEntity::EnderChest(c)) if kind == 2 => c.viewers = data,'),
    (P, '            54 | 146 | 130 => {', '            54 | 146 => {'),
    # a changed block removes the old block's entity only when the block is another one
    (B, '        if old != 0 && Self::is_block_entity_provider(old) && old != new {', '        if old != 0 && Self::is_block_entity_provider(old) {'),
    (B, '            if Self::is_block_entity_provider(new) {\n                self.client_clear_block_cache(x, y, z);', '            if Self::is_block_entity_provider(new) {\n                let _ = self.get_block_entity(x, y, z);'),
    (B, '        if let Some(BlockEntity::Chest(c)) = self.get_block_entity(x, y, z) {\n            c.shape_checked = false;', '        if let Some(BlockEntity::Chest(c)) = self.get_block_entity(x, y, z) {\n            c.shape_checked = true;'),
    # packet 132 reads the skull's rotation
    (K, '            *rotation = get_byte(t, "Rot")? as i32;', '            *rotation = get_byte(t, "SkullType")? as i32;'),
    # a full chunk packet over a loaded chunk is a new chunk without block entities
    (N, '    } else if p.full {\n        world.client_forget_block_entities(cx, cz);\n    }', '    }'),
    # WorldChunk.update clears the block entities' caches
    (N, '            c.shape_checked = false;\n        }\n    }\n    Ok(())', '            c.shape_checked = true;\n        }\n    }\n    Ok(())'),
    # only blocks that have a block entity list it for the renderer
    (R, '.is_some_and(|b| b.has_block_entity)));\n    }\n    out', '.is_some()));\n    }\n    out'),
    # a sign that cannot be edited keeps its text
    (E, '            if *editable {', '            if !*editable {'),
]
