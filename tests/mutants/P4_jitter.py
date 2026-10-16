"""P4 jitter family: mutants of the headless-covered code (the rider's own tick, the seat, the two views of the body). The code the
scenes cover (billboard angles, item frame tickDelta 0, the scene hand's lerp, the item frame and bobber scenes) is not here: a
mutant there is killed by `screens.py all` (the negative controls were run by hand), not by a cargo test.
Run: python -I tools/scripts/remote.py mutate tests/mutants/P4_jitter.py --cmd "cargo test -p client --release -- vehicles:: third_person::" -n 2 --vm gcp"""
TP = 'crates/client/src/game/third_person.rs'
VH = 'crates/client/src/game/vehicles.rs'
MUTS = [
    (TP, '        l.last_x = e.x;', '        // (mutant: deleted)'),
    (TP, '        l.last_y = e.y;', '        // (mutant: deleted)'),
    (TP, '        l.last_z = e.z;', '        // (mutant: deleted)'),
    (TP, '        l.last_attack_animation_progress = l.attack_animation_progress;', '        // (mutant: deleted)'),
    (TP, '        b.arm_swinging_ticks += 1;', '        // (mutant: deleted)'),
    (TP, '    b.living.attack_animation_progress = b.arm_swinging_ticks as f32 / duration as f32;', '    // (mutant: deleted)'),
    (TP, '    ride_tick(b, true);', '    // (mutant: deleted)'),
    (TP, '    b.base.set_position(seat.0, seat.1, seat.2);', '    b.base.set_position(seat.0, seat.1, seat.2);\n    b.living.last_x = seat.0;'),
    (TP, '    b.base.set_position(seat.0, seat.1, seat.2);', '    b.base.set_position(seat.0, seat.1, seat.2);\n    b.living.last_y = seat.1;'),
    (TP, '    pose_after(b);', '    // (mutant: deleted)'),
    (TP, '    if !counted {', '    if counted {'),
    (VH, "    // (what a frame lerps from moves with it: `lastY` is the same player's place one tick ago)\n    p.living.last_y += p.base.y - y;",
         "    // (what a frame lerps from moves with it: `lastY` is the same player's place one tick ago)\n    p.living.last_y -= p.base.y - y;"),
    (VH, "    // a rider drew from the feet's `lastY` up to the eyes' `y`, the whole 1.62 each tick)\n    p.living.last_y += p.base.y - y;",
         "    // a rider drew from the feet's `lastY` up to the eyes' `y`, the whole 1.62 each tick)\n    p.living.last_y -= p.base.y - y;"),
    (VH, "    // (what a frame lerps from moves with it: `lastY` is the same player's place one tick ago)\n    p.living.last_y += p.base.y - y;",
         "    // (mutant: deleted)"),
    (VH, "    // a rider drew from the feet's `lastY` up to the eyes' `y`, the whole 1.62 each tick)\n    p.living.last_y += p.base.y - y;",
         "    // (mutant: deleted)"),
]
