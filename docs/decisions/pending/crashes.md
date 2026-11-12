# crashes: np-reachability + cast-audit fixes (2026-11-11)

Fixed (tests in `crates/mc-core/src/world/crash_fix_tests.rs`, `mc-worldgen-config/tests/config.rs`, `mc-jvm` unit test):
1. Lit TNT in a nether portal (client): `client_tnt_tick` passes `portal_ok = true`; the portal touch is dropped (vanilla's TNT never calls `tickPortal`).
2. Unknown biome id: `creature_entries` returns the plains list (as `creature_entries_in` does), `GenConfig::decorator` falls back to plains' decorator.
3. Spawner entry with `Riding`: the mob spawns WITHOUT the mount (the mount chain is not ported; one log line). An entry that does not read back spawns nothing (log line, delay kept). Decision: no proper mount port, reach is operator / import only.
4. Ten `f32::clamp(0.0, max_health)` sites use `math_helper::clamp_f` (Java `MathHelper.clamp` semantics, a NaN bound returns the value).
5. Snow golem spawner: `"SnowMan"` arm in `mob_kind_of_name` (was a silent no-op).
6. `mc_jvm::jmin_d/jmax_d/jmin_f/jmax_f` (Java `Math.min/max`: NaN wins, -0.0 < 0.0); used at `handler.rs` "moved too quickly". The other ~160 float `.min/.max` sites are NOT converted (differ only for NaN operands).
7. Moon phase of a negative day time: cast to i32 before the modulus and `rem_euclid(8)` (vanilla throws AIOOBE; here the phase wraps). Server `moon_size` and client `sky.rs`.

Left (parity or very low reach): np-reachability #4 (crafted NBT that vanilla also crashes on), #6 (thrower forgotten after 16384 removals, 7 panic sites in projectiles / potions / explosion), #7 (`use_not_ported` registry test, `maps.rs:362`).
