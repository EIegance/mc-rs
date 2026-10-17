"""Q15: packet 62's pitch byte read back as a 63rd (`SoundEventPacket.getPitch`) on the client.

Run: remote.py mutate tests/mutants/q15_sound_pitch.py --test client/unused --vm gcp -n 2 -- --testpar "-p client -k a_named_sound_pitch"
"""
NE = 'crates/client/src/net_client/mod.rs'
MUTS = [
    (NE, 'byte as f32 / 63.0f32', 'byte as f32 / 64.0f32'),
]
