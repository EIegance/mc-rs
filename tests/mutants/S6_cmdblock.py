"""S6 mutants (command blocks that run): the neighbour update / tick of the block, the command block as a CommandSource, sendSuccess' commandBlockOutput gate."""
BE = 'crates/mc-core/src/world/block_entities.rs'
CM = 'crates/mc-server/src/commands/mod.rs'
BA = 'crates/mc-server/src/commands/basic.rs'
MUTS = [
    (BE, 'if powered && !triggered {', 'if powered {'),
    (BE, 'self.set_block_metadata(x, y, z, meta | 1, 4);', 'self.set_block_metadata(x, y, z, meta, 4);'),
    (BE, 'self.set_block_metadata(x, y, z, meta | 1, 4);', 'self.set_block_metadata(x, y, z, meta | 1, 2);'),
    (BE, 'self.schedule_tick(x, y, z, 137, 1, 0);', 'self.schedule_tick(x, y, z, 137, 2, 0);'),
    (BE, 'self.set_block_metadata(x, y, z, meta & -2, 4);', 'self.set_block_metadata(x, y, z, meta, 4);'),
    (BE, 'self.update_neighbor_comparators(x, y, z, 137);\n    }\n\n    /// `CommandBlockBlockEntity.setCommand', 'let _ = (x, y, z);\n    }\n\n    /// `CommandBlockBlockEntity.setCommand'),
    (BE, 'Some(BlockEntity::Command { success_count, .. }) => *success_count = count,', 'Some(BlockEntity::Command { success_count, .. }) => *success_count = count.min(1),'),
    (CM, 'Source::Block => level <= 2,', 'Source::Block => level <= 3,'),
    (CM, 'Source::Block => level <= 2,', 'Source::Block => level <= 1,'),
    (CM, 'let tell_ops = *src != Source::Block || self.block_source.as_ref().is_some_and(|b| b.output);', 'let tell_ops = true;'),
    (CM, 'let tell_ops = *src != Source::Block || self.block_source.as_ref().is_some_and(|b| b.output);', 'let tell_ops = *src != Source::Block;'),
    (CM, 'if !self.command_blocks {\n            return 0;', 'if false {\n            return 0;'),
    (CM, 'let output = self.overworld_rules(world).get_bool("commandBlockOutput");', 'let output = true;'),
    (CM, '        self.block_source = outer;\n        self.drain_entity_events(world);\n', '        self.block_source = outer;\n'),
    (CM, 'None if *src == Source::Block => self.block_source.as_ref().expect("a command block runs").pos,', 'None if *src == Source::Block => (0, 0, 0),'),
    (CM, 'Source::Block => self.block_source.as_ref().expect("a command block runs").name.clone(),', 'Source::Block => "@".to_string(),'),
    (BA, 'if *src != Source::Block {\n            return Err(CmdErr::cmd("commands.testfor.failed", Vec::new()));\n        }', 'if false {\n            return Err(CmdErr::cmd("commands.testfor.failed", Vec::new()));\n        }'),
    (BA, 'b.output = world.game_rules.get_bool("commandBlockOutput");', 'b.output = true;'),
]
