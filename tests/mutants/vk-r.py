"""VK-R mutants (hand-picked from tools/scripts/mutgen.py's output: the `rod_fix` key, the tip's sprite and item transform, the FOV
conversion, the line's origin offset, the first person hand chain, the launcher's key). Not here: the GL-only code (the queued lines'
drawing, `view_to_relative` with a real camera, the render_held hook), which the `fish_*` / `rodfix_*` screens and `MC_ROD_FIX_CHECK`
cover."""
G = 'crates/client/src/gfx_options.rs'
R = 'crates/client/src/rod_fix.rs'
H = 'crates/client/src/game/hand.rs'
L = 'crates/launcher/src/game.rs'
MUTS = [
    # --- the key
    (G, '    renderer == "vulkan"\n}', '    renderer != "vulkan"\n}'),
    (G, '    LIVE[1].store(o.rod_fix, Ordering::Relaxed);', '    LIVE[1].store(false, Ordering::Relaxed);'),
    (G, '    LIVE[1].load(Ordering::Relaxed)', '    LIVE[0].load(Ordering::Relaxed)'),
    (G, '    o.rod_fix = default_rod_fix(&o.renderer);', '    o.rod_fix = true;'),
    (G, '            Some(b) => o.rod_fix = b,', '            Some(b) => o.rod_fix = !b,'),
    (G, 'const KNOWN_KEYS: [&str; 3] = ["renderer", "particle_culling", "rod_fix"];', 'const KNOWN_KEYS: [&str; 2] = ["renderer", "particle_culling"];'),
    # --- the launcher
    (L, '    renderer == "vulkan"\n}', '    renderer != "vulkan"\n}'),
    (L, '            ("rod_fix", if self.rod_fix { "on" } else { "off" }.to_string()),', '            ("rod_fix", if self.rod_fix { "off" } else { "on" }.to_string()),'),
    (L, 'Self { particle_culling: true, rod_fix: rod_fix_default(GRAPHICS_RENDERER) }', 'Self { particle_culling: true, rod_fix: true }'),
    # --- the sprite's tip and the item transform
    (R, '        ROD => 1.5,', '        ROD => 2.5,'),
    (R, '        STICK => 2.5,', '        STICK => 1.5,'),
    (R, '    Some([1.0 - 14.0 / 16.0, 1.0 - row / 16.0, -0.03125])', '    Some([14.0 / 16.0, 1.0 - row / 16.0, -0.03125])'),
    (R, '    Some([1.0 - 14.0 / 16.0, 1.0 - row / 16.0, -0.03125])', '    Some([1.0 - 14.0 / 16.0, row / 16.0, -0.03125])'),
    (R, '    Some([1.0 - 14.0 / 16.0, 1.0 - row / 16.0, -0.03125])', '    Some([1.0 - 14.0 / 16.0, 1.0 - row / 16.0, 0.0])'),
    (R, '    let m = scale(&m, 1.5, 1.5, 1.5);', '    let m = scale(&m, 1.0, 1.0, 1.0);'),
    (R, '    let m = rotate(&m, 50.0, 0.0, 1.0, 0.0);', '    let m = rotate(&m, 40.0, 0.0, 1.0, 0.0);'),
    (R, '    let m = rotate(&m, 335.0, 0.0, 0.0, 1.0);', '    let m = rotate(&m, 25.0, 0.0, 0.0, 1.0);'),
    (R, '    let m = translate(&IDENTITY, -0.0, -0.3, 0.0);', '    let m = translate(&IDENTITY, -0.0, -0.2, 0.0);'),
    (R, '    let m = translate(&m, -0.9375, -0.0625, 0.0);', '    let m = translate(&m, -0.9375, -0.0625, 0.1);'),
    # --- the FOV conversion, the origin offset, the queue
    (R, '    [p[0] * k, p[1] * k, p[2]]', '    [p[0] * k, p[1], p[2]]'),
    (R, '    [p[0] * k, p[1] * k, p[2]]', '    [p[0] * k, p[1] * k, p[2] * k]'),
    (R, '(world_fov as f64 * std::f64::consts::PI / 360.0).tan() / (hand_fov as f64', '(hand_fov as f64 * std::f64::consts::PI / 360.0).tan() / (hand_fov as f64'),
    (R, '(t[1] - (l.d.1 + 0.25)) as f32 as f64', '(t[1] - l.d.1) as f32 as f64'),
    (R, '(t[0] - l.d.0) as f32 as f64', '(t[0] - l.d.0)'),
    (R, '        None => l.vanilla,', '        None => (0.0, 0.0, 0.0),'),
    (R, '    let Some(tip) = item_tip(item) else { return };', '    let Some(tip) = item_tip(ROD) else { return };'),
    (R, '    set_tip(id, point(&mv, tip));', '    set_tip(id, tip);'),
    (R, '        s.holder = None;\n    });\n}\n\n/// The batch is done', '    });\n}\n\n/// The batch is done'),
    (R, '    STATE.with(|s| s.borrow_mut().lines.push(Line { thrower, d, vanilla }));', '    STATE.with(|s| s.borrow_mut().lines.push(Line { thrower, d: vanilla, vanilla: d }));'),
    (R, '        STATE.with(|s| s.borrow_mut().tips.insert(id, rel));', '        STATE.with(|s| s.borrow_mut().tips.insert(id + 1, rel));'),
    # --- the first person chain
    (H, '    rod_fix::rotate(&m, 180.0, 0.0, 1.0, 0.0)\n}', '    rod_fix::rotate(&m, 0.0, 0.0, 1.0, 0.0)\n}'),
    (H, '    let var22 = 0.8f32;\n    // (a rod', '    let var22 = 0.9f32;\n    // (a rod'),
    (H, '    if h.use_timer <= 0 {', '    if h.use_timer < 0 {'),
    (H, '    m = rod_fix::rotate(&m, (h.pitch - h.eased_pitch) * 0.1, 1.0, 0.0, 0.0);', '    m = rod_fix::rotate(&m, (h.pitch - h.eased_pitch) * 0.2, 1.0, 0.0, 0.0);'),
    (H, '    m = rod_fix::rotate(&m, (h.yaw - h.eased_yaw) * 0.1, 0.0, 1.0, 0.0);', '    m = rod_fix::rotate(&m, (h.eased_yaw - h.yaw) * 0.1, 0.0, 1.0, 0.0);'),
    (H, '        m = rod_fix::translate(&m, -var43 * 0.4, sin(sqrt(h.swing) * pi * 2.0) * 0.2, -var35 * 0.2);', '        m = rod_fix::translate(&m, -var43 * 0.4, sin(sqrt(h.swing) * pi * 2.0) * 0.2, var35 * 0.2);'),
    (H, '    m = rod_fix::translate(&m, 0.7 * var22, -0.65 * var22 - (1.0 - h.height) * 0.6, -0.9 * var22);', '    m = rod_fix::translate(&m, 0.7 * var22, -0.65 * var22 + (1.0 - h.height) * 0.6, -0.9 * var22);'),
    (H, '    m = rod_fix::rotate(&m, -var37 * 20.0, 0.0, 1.0, 0.0);', '    m = rod_fix::rotate(&m, var37 * 20.0, 0.0, 1.0, 0.0);'),
    (H, '    m = rod_fix::rotate(&m, -var45 * 80.0, 1.0, 0.0, 0.0);', '    m = rod_fix::rotate(&m, -var45 * 70.0, 1.0, 0.0, 0.0);'),
    (H, '    let var54 = 0.4f32;\n    m = rod_fix::scale', '    let var54 = 0.5f32;\n    m = rod_fix::scale'),
    (H, '        m = rod_fix::rotate(&m, sin(var4 * pi) * var5 * 3.0, 0.0, 0.0, 1.0);', '        m = rod_fix::rotate(&m, sin(var4 * pi) * var5 * 2.0, 0.0, 0.0, 1.0);'),
    (H, '        m = rod_fix::rotate(&m, var6, 1.0, 0.0, 0.0);', '        m = rod_fix::rotate(&m, -var6, 1.0, 0.0, 0.0);'),
    (H, '            m = rod_fix::rotate(&m, tilt, 0.0, 0.0, 1.0);', '            m = rod_fix::rotate(&m, -tilt, 0.0, 0.0, 1.0);'),
    (H, '            m = rod_fix::rotate(&m, roll, 0.0, 0.0, 1.0);', '            m = rod_fix::rotate(&m, -roll, 0.0, 0.0, 1.0);'),
    (H, '    rod_fix::hand_to_world_view(eye, hand_fov, fov)\n}', '    rod_fix::hand_to_world_view(eye, fov, hand_fov)\n}'),
]
# Survivors kept out of the list (explained in docs/decisions/pending/vk-r-rod-fix.md): the `("rod_fix", false)` default of BOOL_KEYS (the
# second field is documentation: nothing reads it); the `get()` in `rod_fix()` (it seeds the live value from the file / environment, which a
# unit test cannot set after the options were read: `MC_GFX_ROD_FIX=1` on the screens shows it); `invert(&mv)` in `view_to_relative`, the
# `s.id == 346` filter and the `view_bobbing` condition of `Game::rod_hand`, and the call of `rod_tip_in_world_view` in
# `first_person_rod_tip` (they need a `Game` and a live camera: the on / off screens cover them).
