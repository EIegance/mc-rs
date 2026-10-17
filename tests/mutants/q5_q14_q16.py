R = 'crates/client/src/block_renderer.rs'
E = 'crates/client/src/block_entity_render.rs'
C = 'crates/client/src/chat.rs'
D = 'crates/client/src/death.rs'
G = 'crates/client/src/game/remote.rs'
M = 'crates/client/src/main.rs'
MUTS = [
    # Q5: the moving base's top sprite follows its stickiness (29 sticky, 33 normal)
    (E, '    if base == 29 {\n        "piston_top_sticky"', '    if base == 33 {\n        "piston_top_sticky"'),
    (E, '        let top = t.atlas.sprite(piston_top_sprite_name(id));', '        let top = t.atlas.sprite("piston_top_normal");'),
    (E, '        r.set_piston_head_forced_sprite(Some(top));', '        r.set_piston_head_forced_sprite(None);'),
    (E, '    if id == 34 && progress < 0.5 {', '    if id == 34 && progress < 0.6 {'),
    (R, '            let top = crate::block_entity_render::piston_top_sprite_name(id);', '            let top = "piston_top_normal";'),
    (R, '            if let Some(f) = self.piston_head_forced {', '            if let Some(f) = self.piston_head_forced.filter(|_| false) {'),
    # Q14: the open chat shows 20 lines, the closed one 10; 100 kept; Page Up is visible - 1
    (C, 'Self::height_of(if self.focused { o.chat_height_focused } else { o.chat_height_unfocused })', 'Self::height_of(if self.focused { o.chat_height_unfocused } else { o.chat_height_focused })'),
    (C, '        (chat_height * (180 - 20) as f32 + 20_f32).floor() as i32', '        (chat_height * (180 - 20) as f32 + 40_f32).floor() as i32'),
    (C, '        while self.trimmed.len() > 100 {', '        while self.trimmed.len() > 101 {'),
    (C, '        if self.scroll > n - visible {', '        if self.scroll > n - visible + 1 {'),
    (C, '            let n = chat.visible_lines(&ctx.options) - 1;', '            let n = chat.visible_lines(&ctx.options);'),
    # Q16: the respawn packet closes the death screen; the first click on Respawn is Respawn
    (G, '                r.respawned = true;', '                r.respawned = false;'),
    (M, '        if respawned && self.stack.last().is_some_and(|s| s.is_death()) {', '        if respawned && self.stack.last().is_some_and(|s| s.is_sleep()) {'),
    (D, '        (1, false) => Click::Respawn,', '        (1, false) => Click::TitleScreen,'),
]
