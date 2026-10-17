"""Q12: the client bobber's entry burst (Entity.checkWaterCollisions: bubbles, then splash) reaches the particle list.

Run: remote.py mutate tests/mutants/q12_bobber_entry.py --test client/unused --vm gcp -n 2 -- --testpar "-p client -k a_client_bobber_entering_water"
"""
FI = 'crates/mc-core/src/world/fishing.rs'
MUTS = [
    # the client's base tick gets no particle list: the burst is dropped
    (FI, 'let _ = self.bobber_base_tick(t, Some(&mut *out));', 'let _ = self.bobber_base_tick(t, None);'),
    # the splash is named as a bubble (the bubbles are then the only ones, and the splash is missing)
    (FI, 'name: "splash".into(),\n                            pos: (v.x + dx as f64', 'name: "bubble".into(),\n                            pos: (v.x + dx as f64'),
    # the bubble's velocity loses the Random's 0.2 jitter (position and velocity are not checked by the test: expected to survive)
    (FI, 'vel: (v.velocity_x, v.velocity_y - dvy as f64, v.velocity_z),', 'vel: (v.velocity_x, v.velocity_y, v.velocity_z),'),
    # the burst's height is floor(minY) + 0 (positions not checked: expected to survive)
    (FI, 'let surface = floor_d(t.base.shape.min_y) as f32 + 1.0f32; // var2 + 1.0F', 'let surface = floor_d(t.base.shape.min_y) as f32 + 0.0f32; // var2 + 1.0F'),
]
