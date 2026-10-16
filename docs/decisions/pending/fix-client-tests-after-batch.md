## D-pending: the player's baseTick eyes - sandbox body vs the walk probe's hand-moved body

**What.** pnbt (db535a2) changed the eyes `World::player_base_tick` uses for `isInWall` / `isSubmergedIn(WATER)` from
`y - eyeHeight + 1.62` to `y + 1.62`, because the oracle walk probe's body (ServerPlayerEntity with `eyeHeight` 1.62 and `y` set to the
eyes by hand) has vanilla eyes at `y + getEyeHeight()`. The sandbox's body (client `make_body`) has the same data but stands for the
server player at `y - eyeHeight`; with `y + 1.62` its eyes were 1.62 too high again (D210: nether-portal lintel suffocated it, drowning
check wrong). Fix: `PlayerEntity.eyes_over_y` (default false = D210's feet-based eyes, sleeping offset 0 as before); `oracle_walk` sets it
on its hand-moved body. Real server players (eyeHeight 0) are the same under both formulas.

**Sandbox throw test.** `a_sandbox_throw_follows_the_original` hardcoded the golden's entity-Random counters (15, 26, 31, 34, 40, 47, 53).
The GCP capture of worldthrowarc (recaptured with enbt) has 15, 26, 29, 34, 41, 44, 46: the falling sand between throws differs per
capture, so the seed (found by a bit-exact search over offsets) moved, nothing in the throw physics. The counter and the network id
advance together, so the seed is now `15 + (id - first throw's id)` from the golden itself (works for either capture).

**Evidence.** client survival::tests (portal, water, drowning) + a_sandbox_throw ok on GCP; oracle_walk, oracle_throwarc, oracle_placeframe ok.
