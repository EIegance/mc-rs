"""Mutants of P18b (the local player's limbs swung twice a tick; the sneak camera of the `sim=` scenes): `swing_limbs` / `pose_after` of the
third person pose, the key script and the tick of the scene sim.
Run: python -I tools/scripts/remote.py mutate tests/mutants/p18b_limbs_crouch.py --test client/none -n 2 --vm gcp -- --testpar "-p client -k scene_sim" """
TP = 'crates/client/src/game/third_person.rs'
SS = 'crates/client/src/game/scene_sim.rs'
MUTS = [
    # the double swing the user saw: the pose after the tick swings the limbs again
    (TP, '    b.base.ticks += 1;\n    let (x, z, yaw, on_ground) = (b.base.x, b.base.z, b.base.yaw, b.base.on_ground);', '    swing_limbs(b);\n    b.base.ticks += 1;\n    let (x, z, yaw, on_ground) = (b.base.x, b.base.z, b.base.yaw, b.base.on_ground);'),
    (TP, '    b.base.ticks += 1;\n    let (x, z, yaw, on_ground) = (b.base.x, b.base.z, b.base.yaw, b.base.on_ground);', '    let (x, z, yaw, on_ground) = (b.base.x, b.base.z, b.base.yaw, b.base.on_ground);'),
    (TP, '    swing_limbs(b);\n    pose_after(b);', '    pose_after(b);'),
    (TP, '    let mut s = ((dx * dx + dz * dz).sqrt() as f32) * 4.0f32;\n    if s > 1.0 {\n        s = 1.0;\n    }\n    l.walk_animation_speed', '    let mut s = ((dx * dx + dz * dz).sqrt() as f32) * 3.0f32;\n    if s > 1.0 {\n        s = 1.0;\n    }\n    l.walk_animation_speed'),
    (TP, '    let mut s = ((dx * dx + dz * dz).sqrt() as f32) * 4.0f32;\n    if s > 1.0 {\n        s = 1.0;\n    }\n    l.walk_animation_speed', '    let mut s = ((dx * dx + dz * dz).sqrt() as f32) * 4.0f32;\n    if s > 2.0 {\n        s = 1.0;\n    }\n    l.walk_animation_speed'),
    (TP, '    let mut s = ((dx * dx + dz * dz).sqrt() as f32) * 4.0f32;\n    if s > 1.0 {\n        s = 1.0;\n    }\n    l.walk_animation_speed', '    let mut s = ((dx * dx + dz * dz).sqrt() as f32) * 4.0f32;\n    if s > 1.0 {\n        s = 2.0;\n    }\n    l.walk_animation_speed'),
    (TP, '    l.walk_animation_speed += (s - l.walk_animation_speed) * 0.4f32;\n    l.walk_animation_progress += l.walk_animation_speed;\n}', '    l.walk_animation_speed += (s - l.walk_animation_speed) * 0.5f32;\n    l.walk_animation_progress += l.walk_animation_speed;\n}'),
    (TP, '    l.walk_animation_progress += l.walk_animation_speed;\n}', '    l.walk_animation_progress += s;\n}'),
    (TP, 'pub fn swing_limbs(b: &mut PlayerEntity) {\n    let (x, z) = (b.base.x, b.base.z);\n    let l = &mut b.living;\n    l.last_walk_animation_speed = l.walk_animation_speed;', 'pub fn swing_limbs(b: &mut PlayerEntity) {\n    let (x, z) = (b.base.x, b.base.z);\n    let l = &mut b.living;'),
    (TP, '    let dx = x - l.last_x;\n    let dz = z - l.last_z;\n    let mut s =', '    let dx = x - l.last_x;\n    let dz = 0.0;\n    let mut s ='),
    # the key script and the tick of the scene sim
    (SS, "jump: s.contains('j')", "jump: s.contains('f')"),
    (SS, "sneak: s.contains('s')", "sneak: s.contains('j')"),
    (SS, "forward: s.contains('f')", "forward: s.contains('b')"),
    (SS, ".filter(|(t, _)| *t <= n)", ".filter(|(t, _)| *t < n)"),
    (SS, ".max_by_key(|(t, _)| *t)", ".min_by_key(|(t, _)| *t)"),
    (SS, '    for n in 1..=sim.freeze {\n        prev =', '    for n in 1..sim.freeze {\n        prev ='),
    (SS, '        prev = (b.base.x, b.base.y, b.base.z);\n        tick_body(', '        tick_body('),
    (SS, '    third_person::pose_before(b);\n    walk.tick(w, b, keys);', '    walk.tick(w, b, keys);'),
    (SS, '    walk.tick(w, b, keys);\n    third_person::pose_after(b);', '    walk.tick(w, b, keys);'),
    (SS, '    crate::survival::set_mode(&mut b, true);', '    crate::survival::set_mode(&mut b, false);'),
]
