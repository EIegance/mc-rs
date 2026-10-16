"""Mutants of P18d (sneaking while walking: `Entity.move`'s `makesSteps() && !var20` - no walk distance, no step sound for a sneaking player on the
ground - and the original's live ticks of the view bobbing's inputs). (`Game::tick_world` calling `tick_fov` before the body's tick needs a window's
`Game`: `tools/scripts/check_sneak_walk_live.py` covers it.)
Run: python -I tools/scripts/remote.py mutate tests/mutants/p18d_sneak_walk.py --test client/none -n 2 --vm gcp -- --testpar "-p client -k a_sneaking_player" """
M = 'crates/mc-core/src/world/mobs.rs'
E = 'crates/mc-core/src/world/entities.rs'
W = 'crates/mc-core/src/world/walk.rs'
GUARD = 'if l.makes_steps && !m.sneak_edge && e.vehicle.is_none() {'
MUTS = [
    # the original bug: a sneaking player on the ground made walk distance
    (M, GUARD, 'if l.makes_steps && e.vehicle.is_none() {'),
    (M, GUARD, 'if l.makes_steps && m.sneak_edge && e.vehicle.is_none() {'),
    (E, 'MoveResult { dx0, dy0, dz0, dx, dy, dz, sneak_edge }', 'MoveResult { dx0, dy0, dz0, dx, dy, dz, sneak_edge: false }'),
    (E, 'let sneak_edge = e.on_ground && e.sneaking && e.portal_player;', 'let sneak_edge = e.on_ground && e.portal_player;'),
    # what the walk distance and the sneak speed are made of
    (M, 'e.walk_distance = (e.walk_distance as f64 + sqrt_d(dx * dx + dz * dz) as f64 * 0.6) as f32;', 'e.walk_distance = (e.walk_distance as f64 + sqrt_d(dx * dx + dz * dz) as f64 * 0.5) as f32;'),
    (W, 'forward = (forward as f64 * 0.3) as f32;', 'forward = (forward as f64 * 0.4) as f32;'),
]
