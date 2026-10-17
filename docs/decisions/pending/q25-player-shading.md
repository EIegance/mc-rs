## D-pending: Q25 shading of other players - not reproduced; light cell and body animation pinned by tests and scenes

**What.** Playtest (2026-10-16/17): the shading of other players flickers while they move. Checked against the original client and
the vanilla source; every suspect of the brief matches vanilla, so no behaviour was changed.

**Suspect 1, light sampled at the interpolated place: not the cause.** `Entity.getLightLevel` reads the cell of the CURRENT position
(`floor(x)`, `floor(y - yOffset + (maxY - minY) * 0.66)`, `floor(z)`); the tick delta is no parameter of the sample. The port did
exactly that (`game.rs` closures). Scenes `q25_light_p0 / p25 / p75` (4 players walking across a block-light step z 9.9 -> 10.1 at night
beside torches, with yaw / body / head / limb states of two ticks, drawn at partial 0, 0.25, 0.75) are pixel-identical to the original
client (0.000 % mismatch, max 0). The sample is now one function, `entity_render::light_cell`, with unit tests (current vs drawn cell,
0.66 of 1.8 above the feet, negative coordinates, `yOffset` 0 for a remote player and 1.62 for the local one).

**Suspect 2, GL diffuse lighting: not the cause.** `Lighting.turnOn` uses vanilla's directions (0.2, 1, -0.7) / (-0.2, 1, 0.7), 0.4 ambient,
0.6 diffuse, FLAT; the three scenes above (swinging limbs, turned heads, sneak, held items, armour) match to the pixel.

**Suspect 3, body yaw re-derived from position deltas: it is vanilla, and the port equals the vanilla formula.**
`LivingEntity.tick` derives the body from the last tick's movement (`atan2(dz, dx)`, 0.3 per tick, within 75 degrees of the yaw). A model of
exactly those formulas with Java `float` rounding after every operation (packets +6/32 block at server ticks 0, 2, 4; 3 lerp steps) gives
the per-tick x and body yaw the client has to the last digit (`remote_player_tests`). A data packet mid-walk (sneak flag: the client
rebuilds the player from its data) leaves position, body, head and limb animation fields unchanged; only `walkProgress`, which nothing draws,
restarts.

**Live trace.** A Rust server with two Rust clients (walker, watcher): the watcher's per-tick trace of the walker (position, last position,
yaw / body / head, limb speed, light sample) is smooth: light steps one level at a time at cell borders (as vanilla), body yaw eases without
oscillation, the position increments are the 3-step ease. 40 screenshots 2 ticks apart show no brightness jumps of the player's pixels beyond
the dusk's own fade.

**Left.** The playtest symptom may be what vanilla does too (discrete light steps and the pairs of equal position increments of the 3-step ease
between packets every 2 ticks), or fixed by a change of the same day (Q13 squid jitter, P4 jitter family, Q20 culling). If it is seen again: a
screen recording with the player's name and the time would say which. Alternatives not taken: smoothing the light or the body yaw (would break
bug-for-bug parity).
