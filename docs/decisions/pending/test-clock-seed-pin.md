## D-pending: test worlds pin the clock seed; the fall test builds its own floor

What: `HostConfig.clock_seed: Option<i64>` (None = the clock, as before; the `MC_HOST_CLOCK_SEED` replay stays a fallback).
The client's test worlds pin it to `CLIENT_TEST_CLOCK_SEED` (4242). The fall part of
`every_damage_of_the_own_player_shakes_the_view` clears a 3x3x11 column of air over a stone floor under the player
before it scripts the fall.

Why: the audit branch made `World::seed_unpinned` set `entity_randoms` from the clock. A new player's spawn search
(`new_server_player`) draws from its entity Random, so the spawn spot moved by up to 5 blocks between runs. In the
checked profile the test failed on 2 of 6 clock seeds (`packets []`). The failing spot had leaves 4 blocks above the
feet, so the scripted rise hit a wall; a pinned spot with a vine 8 blocks up was a climb, which stops fall damage.
Both are terrain of the spawn, not a timing problem: the hurt path has no wall-clock wait (the helpers only `step()`).

Alternatives:
- Only pin the seed: deterministic, but the scenario still depends on whatever terrain the pinned spawn has.
- Only clear the column: fixes this test, but other client tests keep a clock-dependent spawn.
- Teleport the player to a chosen spot: needs a move packet the server accepts, more moving parts than a block edit.

Evidence: `remote.py test --vm aws -- --profile checked --profile release -p client -k every_damage_of_the_own_player_shakes_the_view --repeat 2`
passes 4/4 after the fix (before: 2 of 6 checked repeats failed, and the pinned spot with the vine failed 1 of 1).
Live play is unchanged: `integrated_start.rs` and `mc_serve.rs` keep `clock_seed: None`.
