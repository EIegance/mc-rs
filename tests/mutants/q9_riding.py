"""Mutants of Q9 (the own player while riding, the horse jump bar): crates/client/src/game/horse_jump.rs, game/remote.rs (tick_riding),
entity_render.rs (rider_body_yaw)."""
H = 'crates/client/src/game/horse_jump.rs'
R = 'crates/client/src/game/remote.rs'
E = 'crates/client/src/entity_render.rs'
MUTS = [
    (H, '        let prev = std::mem::replace(&mut self.prev_jumping, jumping);', '        let prev = jumping;'),
    (H, '        if self.timer < 0 {', '        if self.timer <= 0 {'),
    (H, '            if self.timer == 0 {', '            if self.timer != 0 {'),
    (H, '            self.timer = -10;', '            self.timer = -9;'),
    (H, '            send = Some((self.size * 100.0f32) as i32);', '            send = Some((self.size * 10.0f32) as i32);'),
    (H, '            if self.timer < 10 {', '            if self.timer <= 10 {'),
    (H, '                self.size = self.timer as f32 * 0.1f32;', '                self.size = self.timer as f32 * 0.2f32;'),
    (H, '                self.size = 0.8f32 + 2.0f32 / (self.timer - 9) as f32 * 0.1f32;', '                self.size = 0.8f32 + 2.0f32 / (self.timer - 8) as f32 * 0.1f32;'),
    (R, '    b.base.vehicle = None;', '    // (mutant: deleted)'),
    (R, '    b.base.vehicle = Some(vid as u64);', '    // (mutant: deleted)'),
    (R, '    let on_horse = e.kind == "horse";', '    let on_horse = e.kind != "horse";'),
    (R, '        r.net.send(&mc_net::packets_gen::PlayerMovementAction { id, action: 6, data: power });', '        r.net.send(&mc_net::packets_gen::PlayerMovementAction { id, action: 7, data: power });'),
    (R, '        r.horse_jump.tick(false, keys.jump);', '        // (mutant: deleted)'),
    (E, '    if var13 < -85.0 {', '    if var13 < -84.0 {'),
    (E, '    if var13 >= 85.0 {', '    if var13 > 85.0 {'),
    (E, '    if var13 * var13 > 2500.0 {', '    if var13 * var13 >= 2500.0 {'),
    (E, '        body_yaw += var13 * 0.2;', '        body_yaw += var13 * 0.3;'),
]
