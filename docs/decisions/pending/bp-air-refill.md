# BP-AIR (`bp_air_refill`, Gradual Air Refill): choices made

Spec: user roadmap 2026-11-03 "No instant air bubble refill"; modern `LivingEntity.increaseAirSupply` (+4 a tick, cap 300, 75 ticks for a full breath).
Setting `bp_air_refill`, Backports > Gameplay, default on (all backports on), Next world, shown like the other backport rows (`bp()`: launcher,
server key `bp-air-refill`; server-side because the air is server state). Code: `mc-core/src/bp_ext/air.rs` (`out_of_water`), gates in `world/hazards.rs` (player),
`world/mobs.rs` (mobs, bats, other living), `world/client_mobs.rs` (client prediction of remote entities).

- **Rule**: out of the water (or dead, as in 1.6.4's else branch) the air is `min(air + 4, 300)`; off it is `300` at once, byte-for-byte the old value.
- **Under water unchanged**: the count down, the Respiration save, the -20 drown and its bubbles. A partial value is kept on re-entry.
- **Water mobs** (squid): their out-of-water count still runs down (`WaterMobEntity.baseTick` overwrites the value after the shared rule), so the switch changes nothing for them.
- **Client**: no HUD code change. The local player's bubbles read the server's `SelfAir` value (unchanged). Remote entities are predicted by `client_drown_tick`,
  which now uses the same rule when the server announced the bit.
- **Bit 21** of the `MCRS|Ext` v2 flags announces the feature to the client (a client predicts it, so it has a flag bit). Older clients ignore the bit and
  predict vanilla (harmless: prediction only). No new packet or field, so `mc_update::COMPAT` is NOT bumped.
- **Backports set widened to u64**: the 33rd feature does not fit the u32 set (`Backports`, `bp_ext::render` and `bp_ext::blocks` atomics now u64).
  The flags stay u32 (bits 0..21 used). The table order and `Feature::index` are process-local; the wire bits are unchanged.
- **Cost**: while a player or mob refills, the tracker sends its air (a short) every tick, for at most 75 ticks per breath. Nothing else is sent.
- **Not done**: no HUD bubble animation change (the bubbles are drawn from the value, so they refill one by one already).
