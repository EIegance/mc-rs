"""Q13 (squid previous-tick pose on the entity): mutants of the copies in SquidEntity.mobTick, the renderer's interpolation and the rebuild."""
M = 'crates/mc-core/src/world/mobs.rs'
R = 'crates/client/src/entity_render.rs'
E = 'crates/client/src/net_client/entities.rs'
MUTS = [
    (M, '        s.last_body_pitch = s.body_pitch;\n', '        // (mutant: deleted)\n'),
    (M, '        s.last_body_roll = s.body_roll;\n', '        // (mutant: deleted)\n'),
    (M, '        s.last_tentacle_rotation = s.tentacle_rotation;\n', '        // (mutant: deleted)\n'),
    (M, '        s.last_tentacle_movement = s.tentacle_movement;\n', '        // (mutant: deleted)\n'),
    (M, '        s.last_body_pitch = s.body_pitch;\n', '        s.last_body_pitch = s.body_roll;\n'),
    (M, '        s.last_body_roll = s.body_roll;\n', '        s.last_body_roll = s.body_pitch;\n'),
    (M, '        s.last_tentacle_rotation = s.tentacle_rotation;\n', '        s.last_tentacle_rotation = s.tentacle_movement;\n'),
    (R, 'lerp_f(s.last_tentacle_rotation, s.tentacle_rotation, partial)', 'lerp_f(s.last_tentacle_rotation, s.tentacle_rotation, 1.0)'),
    (R, 'lerp_f(s.last_body_pitch, s.body_pitch, partial)', 'lerp_f(s.body_pitch, s.body_pitch, partial)'),
    (R, 'lerp_f(s.last_body_roll, s.body_roll, partial)', 'lerp_f(s.last_body_roll, s.body_roll, 1.0 - partial)'),
    (R, 'lerp_f(s.last_tentacle_rotation, s.tentacle_rotation, partial)', 'lerp_f(s.last_body_pitch, s.tentacle_rotation, partial)'),
    (R, 'lerp_f(s.last_body_pitch, s.body_pitch, partial)', 'lerp_f(s.last_body_pitch, s.body_roll, partial)'),
    (E, '                new.squid = old.squid.clone();\n', '                let _ = &old.squid;\n'),
]
