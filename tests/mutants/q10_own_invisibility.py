"""Q10: the own player's invisibility flag (packet 40, data 0 bit 5) on the client: the production lines.

Run: remote.py mutate tests/mutants/q10_own_invisibility.py --test client/unused --vm gcp -n 2 -- --testpar "-p client -k the_effect_packets_of_the_own"
"""
NE = 'crates/client/src/net_client/mod.rs'
RM = 'crates/client/src/game/remote.rs'
HD = 'crates/client/src/game/hand.rs'
MUTS = [
    # the bit: `Entity.setInvisible` is flag 5 (0x20) of synced data 0
    (NE, '(0, Some(mc_net::packets::SyncedValue::Byte(b))) => invisible = Some(*b & 0x20 != 0),', '(0, Some(mc_net::packets::SyncedValue::Byte(b))) => invisible = Some(*b & 0x10 != 0),'),
    (NE, '(0, Some(mc_net::packets::SyncedValue::Byte(b))) => invisible = Some(*b & 0x20 != 0),', '(0, Some(mc_net::packets::SyncedValue::Byte(b))) => invisible = Some(*b & 0x20 == 0),'),
    # the event is not sent
    (NE, 'ev.push(Event::SelfInvisible(v));', 'let _ = v;'),
    # the game does not set the body's flag (no test reads the body: a known gap, expected to survive)
    (RM, 'b.base.invisible = v;', 'let _ = v;'),
    # the first person arm is drawn whatever the flag (expected to survive: no test renders the hand)
    (HD, 'b.base.invisible,', 'false,'),
]
