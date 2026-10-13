"""Survivors of an earlier run, re-run with more tests (from D164_anvil.py)."""
MUTS = [
    ('crates/mc-core/src/anvil.rs', 'pub type EnchMap = Vec<(i32, i32)>;', '// (mutant: deleted)'),
    ('crates/mc-core/src/anvil.rs', '        302..=305 | 306..=309 => 265,', '        302..=306 | 306..=309 => 265,'),
    ('crates/mc-core/src/anvil.rs', '        d.remove("Name");', '        // (mutant: deleted)'),
    ('crates/mc-core/src/anvil.rs', '        34 if is_damageable(s.id) => true,', '        34 if is_damageable(s.id) => false,'),
    ('crates/mc-core/src/anvil.rs', '            if is_damageable(var5.id) && !var8 {', '            if is_damageable(var5.id) || !var8 {'),
    ('crates/mc-core/src/anvil.rs', '                    if var18 != var28 && !enchant::is_compatible(var28, var18) {', '                    if var18 != var28 || !enchant::is_compatible(var28, var18) {'),
    ('crates/mc-core/src/anvil.rs', '            var2 += var4;\n            reset_hover_name(&mut var5);', '            var2 -= var4;\n            reset_hover_name(&mut var5);'),
    ('crates/mc-core/src/anvil.rs', '    if st.repair_cost >= 40 && !creative {', '    if st.repair_cost > 40 && !creative {'),
    ('crates/mc-core/src/menu.rs', '            self.anvil_dirty();\n            self.anvil_dirty();', '            // (mutant: deleted)\n            self.anvil_dirty();'),
    ('crates/mc-core/src/world/anvil.rs', '                let var9 = f.metadata & 3;', '                let var9 = f.metadata & 4;'),
    ('crates/mc-core/src/world/anvil.rs', '                        m.fast_movement_cooldown = 60;', '                        m.fast_movement_cooldown = 61;'),
    ('crates/mc-core/src/world/drops.rs', '        138 => Drop::Item(138, 0),', '        139 => Drop::Item(138, 0),'),
    ('crates/mc-core/src/world/entities.rs', '                // dropItem(new ItemStack(block, 1, getDropItemMetadata(metadata)), 0): sand and gravel drop damage 0, an anvil its wear\n                let damage = if f.block == 145 { f.metadata >> 2 } else { 0 };', '                // dropItem(new ItemStack(block, 1, getDropItemMetadata(metadata)), 0): sand and gravel drop damage 0, an anvil its wear\n                let damage = if f.block != 145 { f.metadata >> 2 } else { 0 };'),
    ('crates/mc-core/src/world/entities.rs', '        e.landed_fall = 0.0;', '        e.landed_fall = 0.1;'),
    ('crates/mc-core/src/world/items.rs', '    if theirs.nbt.is_some() && !super::monsters::nbt_matches(theirs.nbt.as_ref(), mine.nbt.as_ref()) {\n        return false;', '    if theirs.nbt.is_some() && !super::monsters::nbt_matches(theirs.nbt.as_ref(), mine.nbt.as_ref()) {\n        return true;'),
    ('crates/mc-server/src/menu_net.rs', '            a.size == b.size && a.id == b.id && a.metadata == b.metadata && World::item_nbt_matches(theirs.as_ref(), a.nbt.as_ref())', '            a.size == b.size || a.id == b.id && a.metadata == b.metadata && World::item_nbt_matches(theirs.as_ref(), a.nbt.as_ref())'),
]
