"""Hand-written mutants of Q7 (the client names, colours and draws a potion by its damage value); tests: the potion_gui unit tests of crates/client."""
GUI = 'crates/client/src/potion_gui.rs'
REN = 'crates/client/src/item_render.rs'
MUTS = [
    # the potion route of gui()
    (REN, '    if stack.id == 373 {\n        return Some(crate::potion_gui::of(stack));', '    if stack.id == 374 {\n        return Some(crate::potion_gui::of(stack));'),
    # the water bottle is damage 0 only
    (GUI, '    if meta == 0 {\n        return marker("item.emptyPotion.name");', '    if meta == 1 {\n        return marker("item.emptyPotion.name");'),
    # the splash prefix of a potion with effects
    (GUI, 'let prefix = if potion::is_splash(meta) {', 'let prefix = if !potion::is_splash(meta) {'),
    # PotionHelper.getPrefix: buildPotionId(metadata, 5, 4, 3, 2, 1)
    (GUI, 'let idx = bit(5) << 4 | bit(4) << 3 | bit(3) << 2 | bit(2) << 1 | bit(1);', 'let idx = bit(5) << 3 | bit(4) << 4 | bit(3) << 2 | bit(2) << 1 | bit(1);'),
    (GUI, 'let idx = bit(5) << 4 | bit(4) << 3 | bit(3) << 2 | bit(2) << 1 | bit(1);', 'let idx = bit(5) << 4 | bit(4) << 3 | bit(3) << 2 | bit(2) << 1 | bit(0);'),
    # the effect line: harmful effects in red, the amplifier and the duration shown
    (GUI, 'matches!(id, 2 | 7 | 18 | 19)', 'matches!(id, 2 | 7 | 18)'),
    (GUI, 'if e.amplifier > 0 {', 'if e.amplifier >= 0 {'),
    (GUI, 'if e.duration > 20 {', 'if e.duration > 2000 {'),
    # "No Effects" in grey
    (GUI, 'out.push(format!("\\u{a7}7{}", marker("potion.empty")))', 'out.push(format!("\\u{a7}c{}", marker("potion.empty")))'),
    # the glint of a potion with effects; the bottle; the liquid colour
    (GUI, 'glint: effects.as_ref().is_some_and(|e| !e.is_empty()),', 'glint: true,'),
    (GUI, 'Some(if potion::is_splash(meta) { "potion_bottle_splash" } else { "potion_bottle_drinkable" })', 'Some(if potion::is_splash(meta) { "potion_bottle_drinkable" } else { "potion_bottle_splash" })'),
    (GUI, 'tint: [potion::color(meta), 0xffffff],', 'tint: [0x385dc6, 0xffffff],'),
    (GUI, 'tint: [potion::color(meta), 0xffffff],', 'tint: [potion::color(meta), potion::color(meta)],'),
    # one entry per damage value
    (GUI, 'cache.entry(stack.metadata).or_insert_with', 'cache.entry(stack.metadata & 0xff).or_insert_with'),
    # the attribute modifier lines
    (GUI, 'let n = f64::from(e.amplifier + 1);', 'let n = f64::from(e.amplifier);'),
    (GUI, 'let mut shown = if op == 1 || op == 2 { value * 100.0 } else { value };', 'let mut shown = if op == 1 { value * 100.0 } else { value };'),
    (GUI, '            shown *= -1.0;\n', '            shown *= 1.0;\n'),
    (GUI, '    s.trim_end_matches(\'0\').trim_end_matches(\'.\').to_string()', '    s.trim_end_matches(\'0\').to_string()'),
]
