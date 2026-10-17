## D-pending: B2 mutation campaign (broad mutants over the recent modules)

**What.** Whole-file mutants (`tests/mutants/B2_*.py`, `mutgen --files`) of nether_mobs, wither, combat (run), pets, walk, server tracker/netio and client
chunks/entities (lists only). Results and survivor explanations: docs/MUTANTS_VM.md "B2 mutation campaign".
**Findings.** 44 % of the nether_mobs mutants and 26 % of the wither mutants survived: real gaps were flying-mob liquid movement, fireballs in
lava/water (splash draws, fire timers), the fireball's block-face fire, the sprinting punch on a fireball (knockback only observable at yaw != 0), the easy-difficulty
skull, the last tick of the wither's invulnerability. No divergence from the original was found (every new golden matched at first run).
**New tests.** `oracle_fireball2`, `oracle_witherinv`, `mc-core/tests/explosion_fire.rs`.
**Why a unit test for the explosion fire.** The original draws the fire from `Explosion`'s unseeded Random, so a golden cannot repeat it (scenarios stand on glass; a stone floor made `worldfireball2` non-deterministic).
**Harness notes.** Both VMs are at 90-95 % disk because of per-agent target dirs: `-n 1 --force-disk`. `remote.py promote` skips a snapshot while one of its jobs runs, so a golden needed by a running mutate job was copied by hand into ~/mc-rs/oracle/golden.
**Next.** Run `tests/mutants/B2_r2.py`, B2_combat (report on the VM), B2_pets, B2_walk, B2_srv_tracker, B2_srv_netio, client lists (`--cmd "cargo test -p client --release --bin mc-client net_client"`).
