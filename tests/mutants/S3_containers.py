"""S3 mutants: brewing stand / beacon as hopper inventories, the jukebox comparator, the Nether's water bucket, ice and the daylight sensor."""
H = 'crates/mc-core/src/world/hoppers.rs'
MUTS = [
    # the brewing stand's slots by side: the ingredient slot from above, the potion slots otherwise
    (H, 'if side == 1 { vec![3] } else { vec![0, 1, 2] }', 'if side == 1 { vec![0, 1, 2] } else { vec![3] }'),
    # isItemAllowed: potions and glass bottles in the potion slots
    (H, 'item.id == 373 || item.id == 374 }', 'item.id == 373 }'),
    # isItemAllowed of the ingredient slot
    (H, 'if slot == 3 { crate::potion::is_potion_ingredient(item.id) }', 'if slot == 3 { true }'),
    # the beacon takes emeralds, diamonds, gold and iron ingots
    (H, 'matches!(item.id, 388 | 264 | 266 | 265)', 'matches!(item.id, 388 | 264 | 266)'),
    # BrewingStandBlockEntity.removeItem gives the whole stack
    (H, 'Some(_) if kind == Kind::Brewing => slot.take(),', 'Some(_) if false => slot.take(),'),
    # a brewing stand and a beacon do not cut a stack to 64
    (H, 'if !matches!(kind, Kind::Brewing | Kind::Beacon) {', 'if true {'),
    # the brewing stand is a SidedInventory
    (H, 'matches!(self.inv_kind(inv[0]), Kind::Furnace | Kind::Brewing)', 'matches!(self.inv_kind(inv[0]), Kind::Furnace)'),
    # hoppers see a brewing stand and a beacon as inventories
    (H, 'Some(BlockEntity::BrewingStand(_)) | Some(BlockEntity::Beacon { .. }) => 2,', 'Some(BlockEntity::BrewingStand(_)) => 2,'),
    # a hopper pulls from the side 0 slots of a sided inventory
    (H, 'self.sided_slots(&src, 0)', 'self.sided_slots(&src, 1)'),
    # a beacon holds one slot
    (H, '            return 1;\n        }\n        self.slots_mut(p).len()', '            return 2;\n        }\n        self.slots_mut(p).len()'),
    # BeaconBlockEntity.removeItem keeps the rest in the slot
    (H, 'part.size = amount;\n                st.size -= amount;', 'part.size = amount;\n                st.size -= amount - 1;'),
    # the jukebox's analog signal: id + 1 - 2256
    ('crates/mc-core/src/world/redstone.rs', 'r.id + 1 - 2256', 'r.id - 2256'),
    # the Nether's water bucket: the fizz draws 24 Math.random()
    ('crates/mc-core/src/world/tools.rs', 'for _ in 0..24 {', 'for _ in 0..16 {'),
    ('crates/mc-core/src/world/tools.rs', 'let pitch = 2.6f32 + (self.random.next_float() - self.random.next_float()) * 0.8f32;', 'let pitch = 2.6f32 + (self.random.next_float() - self.random.next_float()) * 0.4f32;'),
    ('crates/mc-core/src/world/tools.rs', 'if self.yeets_water && liquid == 8 {', 'if self.yeets_water && liquid == 10 {'),
    # IceBlock.tick in the Nether removes the block
    ('crates/mc-core/src/world/random_ticks.rs', '                    if self.yeets_water {\n                        self.set_block_with_metadata(x, y, z, 0, 0, 3);\n                        return true;\n                    }\n', ''),
    # the daylight sensor does nothing without a sky
    ('crates/mc-core/src/world/redstone_io.rs', '        if !self.has_sky_light {\n            return;\n        }\n        let m = self.get_block_metadata(x, y, z);', '        let m = self.get_block_metadata(x, y, z);'),
]
