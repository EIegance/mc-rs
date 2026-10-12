"""Hand-written mutants for D135 (06a6a57): tools/scripts/mutgen.py produced 0 (the D135 lines in mining.rs were
changed by later commits, so they are skipped). Each old string occurs exactly once in mining.rs."""
MUTS = [
    # mining.rs:549 PlantBlock.canBePlaced soil list: farmland dropped
    ('crates/mc-core/src/world/mining.rs', '6 | 31 | 37 | 38 => below == 2 || below == 3 || below == 60,', '6 | 31 | 37 | 38 => below == 2 || below == 3,'),
    # mining.rs:549 dirt dropped from the soil list
    ('crates/mc-core/src/world/mining.rs', '6 | 31 | 37 | 38 => below == 2 || below == 3 || below == 60,', '6 | 31 | 37 | 38 => below == 2 || below == 60,'),
    # mining.rs:549 grass dropped from the soil list
    ('crates/mc-core/src/world/mining.rs', '6 | 31 | 37 | 38 => below == 2 || below == 3 || below == 60,', '6 | 31 | 37 | 38 => below == 3 || below == 60,'),
    # mining.rs:549 && instead of || in the soil list
    ('crates/mc-core/src/world/mining.rs', '6 | 31 | 37 | 38 => below == 2 || below == 3 || below == 60,', '6 | 31 | 37 | 38 => below == 2 && below == 3 || below == 60,'),
    # mining.rs:549 the red flower (38) loses its soil check
    ('crates/mc-core/src/world/mining.rs', '6 | 31 | 37 | 38 =>', '6 | 31 | 37 =>'),
    # mining.rs:549 the sapling (6) loses its soil check
    ('crates/mc-core/src/world/mining.rs', '6 | 31 | 37 | 38 =>', '31 | 37 | 38 =>'),
    # mining.rs:547 the soil is read one block up
    ('crates/mc-core/src/world/mining.rs', 'let below = self.get_block(x, y - 1, z);', 'let below = self.get_block(x, y + 1, z);'),
    # mining.rs:550 carpet support inverted
    ('crates/mc-core/src/world/mining.rs', '171 => below != 0,', '171 => below == 0,'),
    # mining.rs:550 carpet support dropped
    ('crates/mc-core/src/world/mining.rs', '171 => below != 0,', '171 => true,'),
    # mining.rs:553 the support check is not in the conjunction
    ('crates/mc-core/src/world/mining.rs', 'replaceable)) && support', 'replaceable))'),
    # mining.rs:553 air-only placement (the replaceable materials refused)
    ('crates/mc-core/src/world/mining.rs', '(at == 0 || crate::block::by_id(at).is_some_and(|b| b.material.props().replaceable))', '(at == 0)'),
    # mining.rs:553 || instead of && on the entity check
    ('crates/mc-core/src/world/mining.rs', 'block > 0 && ex.is_none()', 'block > 0 || ex.is_none()'),
    # mining.rs:560 every block id accepted (the table dropped)
    ('crates/mc-core/src/world/mining.rs', 'Some(b) if block < 256 && is_placeable_item(block) => b,', 'Some(b) if block < 256 => b,'),
    # mining.rs:560 the table check negated
    ('crates/mc-core/src/world/mining.rs', 'Some(b) if block < 256 && is_placeable_item(block) => b,', 'Some(b) if block < 256 && !is_placeable_item(block) => b,'),
    # mining.rs:383 the table: 159 (stained clay) swapped for 160 (not a placeable block item)
    ('crates/mc-core/src/world/mining.rs', '159, 171, 172, 173,', '160, 171, 172, 173,'),
    # mining.rs:383 the table: 17 (log, part II) added for 19 (sponge)
    ('crates/mc-core/src/world/mining.rs', '16, 19, 20, 21', '16, 17, 20, 21'),
    # mining.rs:397 the damage is not the metadata of the wool (35)
    ('crates/mc-core/src/world/mining.rs', '5 | 6 | 24 | 31 | 35 | 97 | 98 | 139 | 159 | 171 => damage,', '5 | 6 | 24 | 31 | 97 | 98 | 139 | 159 | 171 => damage,'),
    # mining.rs:397 the tall grass (31) loses its PlantBlockItem damage
    ('crates/mc-core/src/world/mining.rs', '5 | 6 | 24 | 31 | 35 | 97 | 98 | 139 | 159 | 171 => damage,', '5 | 6 | 24 | 35 | 97 | 98 | 139 | 159 | 171 => damage,'),
    # mining.rs:397 the cobblestone walls (139) lose their damage
    ('crates/mc-core/src/world/mining.rs', '5 | 6 | 24 | 31 | 35 | 97 | 98 | 139 | 159 | 171 => damage,', '5 | 6 | 24 | 31 | 35 | 97 | 98 | 159 | 171 => damage,'),
    # mining.rs:591 the metadata is always 0 (getBlockMetadata of a plain BlockItem)
    ('crates/mc-core/src/world/mining.rs', 'let meta = item_block_meta(block, stack.metadata);', 'let meta = item_block_meta(block, 0);'),
    # mining.rs:592 the placement flags 3 -> 1 (no neighbour update)
    ('crates/mc-core/src/world/mining.rs', 'self.set_block_with_metadata(x, y, z, block, meta, 3)', 'self.set_block_with_metadata(x, y, z, block, meta, 1)'),
    # mining.rs:604 the stack is not consumed
    ('crates/mc-core/src/world/mining.rs', 'stack.size -= 1;', '// (mutant: deleted)'),
    # mining.rs:601 the place sound pitch
    ('crates/mc-core/src/world/mining.rs', 'pitch: s.pitch * 0.8f32,', 'pitch: s.pitch * 0.9f32,'),
    # mining.rs:584 the top-of-world refusal on the wrong y
    ('crates/mc-core/src/world/mining.rs', 'if y == 255 && b.material', 'if y == 254 && b.material'),
]
