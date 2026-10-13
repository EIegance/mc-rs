"""Survivors of an earlier run, re-run with more tests (from D162_potions.py)."""
MUTS = [
    ('crates/mc-core/src/chunk.rs', '            BlockEntity::BrewingStand(BrewingStandBlockEntity { inventory, timer, custom_name, ingredient: 0, has_potion: 0 })', '            BlockEntity::BrewingStand(BrewingStandBlockEntity { inventory, timer, custom_name, ingredient: 1, has_potion: 0 })'),
    ('crates/mc-core/src/menu.rs', '        if matches!(self.menu.kind, MenuKind::Brewing(..)) && slot < 4 {', '        if matches!(self.menu.kind, MenuKind::Brewing(..)) || slot < 4 {'),
    ('crates/mc-core/src/menu.rs', '                    self.move_item_from_slot(slot, &mut st, 4, 40, false)', '                    self.move_item_from_slot(slot, &mut st, 5, 40, false)'),
    ('crates/mc-core/src/potion.rs', '            v = get_flag_inverse(metadata, self.operand);', '            // (mutant: deleted)'),
    ('crates/mc-core/src/potion.rs', '        if var4 >= 0 && var4 < to {', '        if var4 > 0 && var4 < to {'),
    ('crates/mc-core/src/potion.rs', '                            term = Term::new();\n                        }\n                    } else {', '                            // (mutant: deleted)\n                        }\n                    } else {'),
    ('crates/mc-core/src/potion.rs', '                    a = 0;', '                    a = 1;'),
    ('crates/mc-core/src/potion.rs', '        16 => 2039713,', '        17 => 2039713,'),
    ('crates/mc-core/src/world/brewing.rs', '            _ => false,', '            _ => true,'),
    ('crates/mc-core/src/world/brewing.rs', '                stack.size -= 1;', '                stack.size -= 2;'),
    ('crates/mc-core/src/world/brewing.rs', '            if m < 3 {', '            if m < 4 {'),
]
