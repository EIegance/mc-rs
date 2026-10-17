## D-pending: S15 flaky and platform-dependent tests (causes, fixes, rates)

**Method.** `testpar.py` got `--repeat N` (every selected test N times, each its own process) and `--env K=V`; the runs were on the
Oracle VM at `-j 24..80` on 20 cores (4x oversubscribed), release profile. `host.rs` now prints `(clock seed N)` and takes
`MC_HOST_CLOCK_SEED=N`: the clock seeds the Randoms the original leaves unseeded (Nether / End, random-tick LCG, containers, entity
seeds), so a failed live test can be replayed exactly (`testpar -k <test> --env MC_HOST_CLOCK_SEED=N`).

| item | before | cause | fix | after |
|---|---|---|---|---|
| `a_bobber_floats_in_a_pond...` | 0 / 60 on Oracle (2 / 5 on GCP with the old single-tick check; the window check was already in) | the bobber's Random is seeded from the clock; a bite (1 in 500 ticks in water, vanilla) dips it for 10-40 ticks | `Entities::hover` seeded with a constant in the test | 0 / 60 |
| `a_sandbox_throw_follows_the_original` | - | the test was deleted in slice 1.7 (253bc52c); only a doc comment in `oracle_throwarc.rs` names it | none | - |
| `the_effect_packets_of_the_own_player_become_events` (found by the sweep) | 1 / 1200 live runs; replayed 4 / 4 with the failing clock seed | the test's client `World::new(true)` has no `empty_for_missing` (the game's `client_world` sets it): a mob the server tracks beyond the sent chunks ticked on the client and read a missing chunk -> `chunk 9,13 not loaded` panic | `live_client_world()` (`empty_for_missing`) in the 4 live tests that tick entities | replay 4 / 4 pass; 0 / 8 in the `-p client` sweep |
| `mc_serve` crash test (`crash_safety`) | 0 / 80 (race by construction) | the server panicked at tick 160 = 8 s after start; a login slower than that (loaded machine) found no player | hook `MC_SERVE_TEST_PANIC_TICK_WITH_PLAYER=N`: tick >= N with a player online | 0 / 40 |
| note block / sign editor client tests | 0 / 80 | 200 x 10 ms rounds (2 s) and a quiet-300-ms read | 60 s deadlines, read until the packet is in | 0 / 80 |
| live nether / End / squid tests (`run_lagging`, fixed 120 / 40 ticks) | 0 / 1040, 0 / 900 | stepped synchronously (`IntegratedServer::step`): the counts do not depend on speed; only the clock seeds vary | none needed (the polled loops of today stay) | 0 / 900 (300 runs each, `-j 40`) |
| other live tests (`integrated_loopback`, `socket_forward`, `nether_login`, `player_dimension_live`, ... 14 files; mc-core non-oracle 11 files; `-p client` whole) | - | - | none needed | 1320 / 1320, 440 / 440, 4160 / 4160 pass |
| `worldnight` golden | Oracle VM shared copy sha `fe04882c` != GCP `1d59b240` | a race inside the ORIGINAL server: from tick ~5505 the identity hashes (`System.identityHashCode`) of the ticking-chunk HashSet's colliding keys go to other positions, the random-tick order changes, `World.random` differs. 3 of 24 captures under 12 JVMs on 20 cores (the odd outcome was the same hash `15dcc16d` each time, a second mode), the other 21 of the 24 and 4 of 4 at -j 2 / -j 12 were the common outcome. The Oct-15 copy was a third outcome from the mass capture | `oracle.py`: a suite whose two runs differ is captured again, up to 3 times; the Oracle's shared `worldnight.golden` replaced by the common outcome (equal to GCP's bytes, manifest updated) | 6 suites x 2 runs deterministic at `-j 12` |
| mc-jvm `java_math.rs` survivors (6) | 6 | `out = 0.0` (31, 50): equivalent, the literal is gone (MaybeUninit); `<=` at pi/4 (72, 83): equivalent, x87 and fdlibm give the same bits at pi/4 (sin `3fe6a09e667f3bcc`, cos `...bcd`); `==` -> `!=` (126, 143): the Windows branch never runs on Linux | `invalid_nan32/64(a, x87)` take the platform flag, unit test of both rules on either platform | `tests/mutants/S15_java_math.py`: 9 / 10 killed (the sin boundary mutant at pi/4 - 1e-15 is equivalent too: x87 = fdlibm at the double below pi/4) |

**Worldnightspawn** differs between machines only in `calendar i:10 i:<day>` (the capture date): not a race.
**Other D239 survivors** (pending_ticks, feature.rs:63, storage.rs:227) are not touched: D241 classified them (killed by
`--lib pending_ticks chunk_tick_tests`; the rest are the model test's own generator).

**Alternatives.** Removing the clock seed from the live tests (changes what they cover); `-XX:hashCode=` for the probe JVM (changes
every golden that carries identity hashes: `tickorder` records are data the port consumes); a bigger retry count.
**Open.** The identity-hash race is vanilla's: only the capture can retry. The Oracle VM's other goldens from the mass capture of
Oct 15 could hide a third mode; `remote.py capture <suite> --vm oracle` rechecks any of them.
