"""Q8: the client's portal step (walk.rs), the swirl / overlay arithmetic (game.rs) and the Nausea id (effects.rs)."""
W = 'crates/mc-core/src/world/walk.rs'
G = 'crates/client/src/game.rs'
MUTS = [
    (W, '        self.last_portal_time = self.portal_time;\n', '        // (mutant: deleted)\n'),
    (W, '            if self.portal_time == 0.0f32 {\n', '            if self.portal_time != 0.0f32 {\n'),
    (W, '            self.portal_time += 0.0125f32;', '            self.portal_time += 0.0126f32;'),
    (W, '            if self.portal_time >= 1.0f32 {\n                self.portal_time = 1.0f32;\n            }\n            p.base.in_portal = false;', '            if self.portal_time >= 1.1f32 {\n                self.portal_time = 1.0f32;\n            }\n            p.base.in_portal = false;'),
    (W, '            p.base.in_portal = false;\n        } else if', '        } else if'),
    (W, '.is_some_and(|e| e.duration > 60)', '.is_some_and(|e| e.duration >= 60)'),
    (W, '            self.portal_time += 0.006666667f32;', '            self.portal_time += 0.006666668f32;'),
    (W, '                self.portal_time -= 0.05f32;', '                self.portal_time -= 0.06f32;'),
    (W, '            if self.portal_time < 0.0f32 {\n                self.portal_time = 0.0f32;', '            if self.portal_time < -1.0f32 {\n                self.portal_time = 0.0f32;'),
    (W, '        if p.base.portal_cooldown > 0 {\n            p.base.portal_cooldown -= 1;\n        }\n    }\n\n    /// `syncAbilities()`', '    }\n\n    /// `syncAbilities()`'),
    (W, '            self.portal_close_screen = true;', '            self.portal_close_screen = false;'),
    (W, 'next_float() * 0.4f32 + 0.8f32);\n            }\n            self.portal_time += 0.0125f32', 'next_float() * 0.4f32 + 0.9f32);\n            }\n            self.portal_time += 0.0125f32'),
    ('crates/mc-core/src/world/effects.rs', 'pub const NAUSEA: i32 = 9;', 'pub const NAUSEA: i32 = 10;'),
    (G, '    let speed = if nausea { 7.0f32 } else { 20.0f32 };', '    let speed = if nausea { 8.0f32 } else { 20.0f32 };'),
    (G, '(portal * portal + 5.0f32) - portal * 0.04f32', '(portal * portal + 4.0f32) - portal * 0.04f32'),
    (G, '(portal * portal + 5.0f32) - portal * 0.04f32', '(portal * portal + 5.0f32) - portal * 0.05f32'),
    (G, '    ((ticks + partial) * speed, 1.0f32 / var6)', '    ((ticks + partial) * speed, var6)'),
    (G, '        portal_time = portal_time * 0.8f32 + 0.2f32;', '        portal_time = portal_time * 0.8f32 + 0.3f32;'),
    (G, '    !nausea && portal > 0.0f32', '    portal > 0.0f32'),
]
