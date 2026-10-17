S = 'crates/client/src/sign_screen.rs'
B = 'crates/client/src/block_entity_render.rs'
G = 'crates/client/src/game/sign.rs'
M = 'crates/client/src/net_client/mod.rs'
MUTS = [
    # the key chain of SignEditScreen.keyPressed
    (S, '            self.row = self.row.wrapping_sub(1) & 3;', '            self.row = self.row.wrapping_add(1) & 3;'),
    (S, '            self.row = self.row.wrapping_add(1) & 3;', '            self.row = self.row.wrapping_add(1) & 1;'),
    (S, 'key == KEY_DOWN || key == crate::keys::RETURN || key == crate::keys::NUMPADENTER', 'key == KEY_DOWN || key == crate::keys::RETURN'),
    (S, 'valid_character(chr) && line.len() < 15', 'valid_character(chr) && line.len() < 16'),
    (S, '            u.pop();', '            u.clear();'),
    (S, '    u16::try_from(chr as u32).is_ok_and(mc_core::world::signs::is_valid_chat_character)', '    chr as u32 > 31'),
    (S, '        key == crate::keys::ESCAPE\n', '        key == crate::keys::RETURN\n'),
    # the editable flag, the packet, the blinking
    (S, '        self.editable = false;', '        self.editable = true;'),
    (S, '        self.editable = true;\n        self.closed = true;', '        self.editable = false;\n        self.closed = true;'),
    (S, 'NetOut::SignUpdate { x: self.x, y: self.y, z: self.z, lines: self.lines.clone() }', 'NetOut::SignUpdate { x: self.x, y: self.z, z: self.y, lines: self.lines.clone() }'),
    (S, '        if self.ticks / 6 % 2 == 0 {', '        if self.ticks / 5 % 2 == 0 {'),
    (S, '        if self.pinned {\n            return;', '        if false {\n            return;'),
    # the block entity cache of a sign the world does not hold
    (S, '        if self.cached_meta == -1 {', '        if true {'),
    (S, '        if self.cached_block.is_none() && self.live.0 != 0', '        if self.live.0 != 0'),
    # the pose
    (B, '        return (meta * 360) as f32 / 16.0;', '        return (meta * 360) as f32 / 8.0;'),
    (B, '        yaw = 180.0;', '        yaw = 90.0;'),
    (B, '        yaw = -90.0;', '        yaw = 90.0;'),
    # the game's side
    (G, '        Found::Nothing if action == 0 =>', '        Found::Nothing if action != 0 =>'),
    (G, '        Found::Other => return None,', '        Found::Other => return Some(SignOpen::Unported("x")),'),
    (G, '                    *editable = s.editable;', '                    *editable = true;'),
    (G, '                    *lines = s.lines.clone();', '                    let _ = &s.lines;'),
    (G, '    sessions.retain(|s| !s.borrow().closed);', '    sessions.retain(|_| true);'),
    (G, '        s.live = live;\n', ''),
    (G, '        if std::mem::take(&mut s.mark_dirty) {', '        if false && std::mem::take(&mut s.mark_dirty) {'),
    # the packets
    (M, 'ev.push(Event::OpenSignEditor { action: p.action, x: p.x, y: p.y, z: p.z });', 'ev.push(Event::OpenSignEditor { action: p.action, x: p.x, y: p.z, z: p.y });'),
    (M, 'self.send(&mc_net::packets::SignUpdate { x, y, z, lines: Some(lines.to_vec()) });', 'self.send(&mc_net::packets::SignUpdate { x: z, y, z: x, lines: Some(lines.to_vec()) });'),
]
