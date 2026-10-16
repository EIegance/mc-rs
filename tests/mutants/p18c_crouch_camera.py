"""Mutants of P18c (the crouch camera in live play: the original's frames against the port's tick states and the frame's lerp): the camera lerp,
the sneak key's offset of 0.2, its decay by 0.4 a tick and the position it leaves (`y = minY + eyeHeight - offset`). (`Game::camera`, the one-line
wrapper that hands `prev` and `pos` to the lerp, needs a window's `Game`: `tools/scripts/check_crouch_live.py` covers it.)
Run: python -I tools/scripts/remote.py mutate tests/mutants/p18c_crouch_camera.py --test client/none -n 2 --vm gcp -- --testpar "-p client -k live_crouch" """
G = 'crates/client/src/game.rs'
W = 'crates/mc-core/src/world/walk.rs'
E = 'crates/mc-core/src/world/entities.rs'
LERP = '(prev.0 + (pos.0 - prev.0) * p, prev.1 + (pos.1 - prev.1) * p, prev.2 + (pos.2 - prev.2) * p)'
MUTS = [
    # the frame's lerp
    (G, LERP, '(prev.0 + (pos.0 - prev.0) * p, pos.1, prev.2 + (pos.2 - prev.2) * p)'),
    (G, LERP, '(prev.0 + (pos.0 - prev.0) * p, prev.1, prev.2 + (pos.2 - prev.2) * p)'),
    (G, LERP, '(prev.0 + (pos.0 - prev.0) * p, prev.1 + (pos.1 - prev.1) * 0.5, prev.2 + (pos.2 - prev.2) * p)'),
    (G, LERP, '(prev.0 + (pos.0 - prev.0) * p, prev.1 + (pos.1 - prev.1) * (1.0 - p), prev.2 + (pos.2 - prev.2) * p)'),
    (G, LERP, '(prev.0 + (pos.0 - prev.0) * p, pos.1 + (prev.1 - pos.1) * p, prev.2 + (pos.2 - prev.2) * p)'),
    (G, '    let p = partial as f64;\n    (prev.0', '    let p = (partial * partial) as f64;\n    (prev.0'),
    # the sneak key's offset and what it leaves
    (W, 'p.base.eye_height_sneak_offset = 0.2f32;', 'p.base.eye_height_sneak_offset = 0.3f32;'),
    (W, 'p.base.eye_height_sneak_offset = 0.2f32;', 'p.base.eye_height_sneak_offset = 0.0f32;'),
    (W, 'if i.sneaking && p.base.eye_height_sneak_offset < 0.2f32 {', 'if !i.sneaking && p.base.eye_height_sneak_offset < 0.2f32 {'),
    (E, '        e.eye_height_sneak_offset *= 0.4f32;\n        if e.in_cobweb {', '        e.eye_height_sneak_offset *= 0.5f32;\n        if e.in_cobweb {'),
    (E, '        e.eye_height_sneak_offset *= 0.4f32;\n        if e.in_cobweb {', '        if e.in_cobweb {'),
    (E, '        e.y = e.shape.min_y + e.eye_height as f64 - e.eye_height_sneak_offset as f64;\n        e.z = (e.shape.min_z + e.shape.max_z) / 2.0;\n        e.colliding_horizontally', '        e.y = e.shape.min_y + e.eye_height as f64 + e.eye_height_sneak_offset as f64;\n        e.z = (e.shape.min_z + e.shape.max_z) / 2.0;\n        e.colliding_horizontally'),
    (E, '        e.y = e.shape.min_y + e.eye_height as f64 - e.eye_height_sneak_offset as f64;\n        e.z = (e.shape.min_z + e.shape.max_z) / 2.0;\n        e.colliding_horizontally', '        e.y = e.shape.min_y + e.eye_height as f64;\n        e.z = (e.shape.min_z + e.shape.max_z) / 2.0;\n        e.colliding_horizontally'),
]
