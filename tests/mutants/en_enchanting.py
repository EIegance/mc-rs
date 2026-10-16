"""EN: mutants of the client's enchanting work (the glint rule, the rarity and tooltip lines of an enchanted stack, the screen's book animation).
The renders themselves (ench_gui_0 / ench_gui_15 / ents_glint) are pixel-checked by tools/scripts/screens.py, not by these unit tests."""
MUTS = [
    # Item.hasEnchantmentGlint: the overriding items (a plain golden apple has none), the default `ench` tag
    ('crates/client/src/item_render.rs', '        403 | 384 | 322 | 399 | 373 | 387 => gui(stack).is_some_and(|g| g.glint),', '        403 | 384 | 399 | 373 | 387 => gui(stack).is_some_and(|g| g.glint),'),
    ('crates/client/src/item_render.rs', '        _ => stack.nbt.as_ref().is_some_and(|n| n.contains("ench")),\n    }\n}', '        _ => false,\n    }\n}'),
    ('crates/client/src/item_render.rs', '        403 | 384 | 322 | 399 | 373 | 387 => gui(stack)', '        403 | 384 | 322 | 399 | 373 | 387 => !gui(stack)'),
    # Item.getRarity: RARE (aqua, 11) with an `ench` tag, the table's value otherwise
    ('crates/client/src/item_render.rs', '    if table == 15 && stack.nbt.as_ref().is_some_and(|n| n.contains("ench")) {\n        11', '    if table != 15 && stack.nbt.as_ref().is_some_and(|n| n.contains("ench")) {\n        11'),
    ('crates/client/src/item_render.rs', '    if table == 15 && stack.nbt.as_ref().is_some_and(|n| n.contains("ench")) {\n        11', '    if table == 15 && stack.nbt.as_ref().is_some_and(|n| n.contains("ench")) {\n        13'),
    # the tooltip's enchantment lines: where they go, the name and level, getShort of a missing tag
    ('crates/client/src/item_render.rs', '.map_or(lines.len(), |p| p + 1);', '.map_or(lines.len(), |p| p);'),
    ('crates/client/src/item_render.rs', '            Some(format!("{} {}", lang.translate(&key), lang.translate(&format!("enchantment.level.{lvl}"))))', '            Some(format!("{} {}", lang.translate(&key), lang.translate(&format!("enchantment.level.{id}"))))'),
    ('crates/client/src/item_render.rs', '    let Some(list) = stack.nbt.as_ref().and_then(|n| n.get_list("ench")) else { return Vec::new() };', '    let Some(list) = stack.nbt.as_ref().and_then(|n| n.get_list("StoredEnchantments")) else { return Vec::new() };'),
    # EnchantingTableScreen.tickEnchantingScreen
    ('crates/client/src/container_screens/enchanting_table.rs', '            self.next_turning_speed += 0.2;', '            self.next_turning_speed += 0.1;'),
    ('crates/client/src/container_screens/enchanting_table.rs', '        if self.next_turning_speed > 1.0 {\n            self.next_turning_speed = 1.0;', '        if self.next_turning_speed > 2.0 {\n            self.next_turning_speed = 1.0;'),
    ('crates/client/src/container_screens/enchanting_table.rs', '        let mut var5 = (self.approximate_page_angle - self.next_page_angle) * 0.4;', '        let mut var5 = (self.approximate_page_angle - self.next_page_angle) * 0.5;'),
    ('crates/client/src/container_screens/enchanting_table.rs', '        self.page_rotation_speed += (var5 - self.page_rotation_speed) * 0.9;', '        self.page_rotation_speed += (var5 - self.page_rotation_speed) * 0.8;'),
    ('crates/client/src/container_screens/enchanting_table.rs', '        let var4 = 0.2f32;', '        let var4 = 0.3f32;'),
    ('crates/client/src/container_screens/enchanting_table.rs', '            a.size == b.size\n                && a.id == b.id', '            a.id == b.id'),
    ('crates/client/src/container_screens/enchanting_table.rs', '        self.ticks_open += 1;', '        self.ticks_open += 2;'),
    ('crates/client/src/container_screens/enchanting_table.rs', '        if self.pinned {\n            return;\n        }\n', ''),
    ('crates/client/src/container_screens/enchanting_table.rs', '        let any = costs.iter().any(|&c| c != 0);', '        let any = costs.iter().all(|&c| c != 0);'),
]
