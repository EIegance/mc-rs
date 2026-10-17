"""Q12: the entry burst's draws (two offsets and the bubble's velocity jitter per bubble) stay in vanilla's order and count.

Run: remote.py mutate tests/mutants/q12_bobber_draws.py --test mc-server/oracle_fishing --vm gcp -n 2
"""
FI = 'crates/mc-core/src/world/fishing.rs'
MUTS = [
    # the bubble's velocity draw is dropped: the Random stream of the bobber shifts (the bites that follow change)
    (FI, '\n                    let dvy = t.random.next_float() * 0.2f32;', '\n                    let dvy = 0.0f32;'),
]
