# cast-audit: integer casts, overflow and float->int (read-only sweep, 2026-11-11)

Scope: mc-core, mc-server, mc-net, client. Release has `overflow-checks = false` (wraps like Java int); `checked`/dev panic.
Not repeated: the Deep rows (deep-audit, deep-audit-2) and packet / NBT sizes (robustness-audit-fixes). No cargo run.

## Suspected bugs, ranked

1. **`f32::clamp(0.0, max_health)` panics when max health is NaN; Java's `MathHelper.clamp` does not.** Confidence: HIGH (code),
   not reproduced. Severity: HIGH (a panic in the world tick crashes the server / the single-player game).
   Sites: `mc-core/src/world/mobs.rs:988` (damage), `mining.rs:2370` (player damage), `effects.rs:460` (heal),
   `players.rs:594` (starvation regen), `horses.rs:104`, `pets.rs:195`, `pets.rs:222`, `pets.rs:274`, `dragon.rs:132`,
   `client_mobs.rs:612`. Rust's `clamp` asserts `min <= max` and that neither is NaN; Java's `clamp(v, min, max)` returns v.
   Scenario: `attribute_value` (`entity.rs:2873`) keeps NaN like `RangedAttribute` does. NaN is easy to get with finite input:
   an `AttributeModifiers` entry for `generic.maxHealth` with op 0 amounts adding past f64::MAX gives inf, then an op 1 entry with
   amount 0 gives inf*0 = NaN (`item_attrs.rs:195-203`). The item can come from a creative client (`menu_net.rs:308-309` checks only
   id / damage / count, not the NBT) or an op's `/summon ... {Attributes:[{Base:1e400d,...}]}` (snbt.rs:233 lets `1e400` through as inf).
   The next hit or heal panics. The load path already does it right: `entity_nbt.rs:912` uses `math_helper::clamp_f`.
   Fix: use `crate::math_helper::clamp_f(h, 0.0, max)` at all 10 sites (byte-identical for finite values). Bug (the original keeps running).

2. **`f32`/`f64` `min`/`max` drop NaN; Java's `Math.min`/`Math.max` return it.** Confidence: MEDIUM. Severity: LOW.
   `mc-server/src/handler.rs:328`: a move packet with x = NaN passes "Illegal stance/position" in both, and in vanilla
   `var19 = Math.min(NaN, |vx|)` = NaN, so "moved too quickly" never fires. Here `mx = |vx|`, so a player with |velocity| > 10
   blocks/tick is teleported back where vanilla takes the NaN position. Same class: about 160 float `.min/.max` sites in
   `mc-core/src/world` (exhaustion `min(40)`, absorption `max(0)`, skeleton power `mobs.rs:3635`, explosion bounds
   `explosion.rs:927-949`). They differ only when an operand is NaN (Java also gives `max(-0.0, 0.0) = 0.0`, which Rust leaves
   unspecified). Fix: add `mc_jvm` helpers `jmin`/`jmax` with Java semantics, use them in handler.rs:328 first, then go through
   the other ported `Math.min/max` calls on floats when they are touched. Parity (not a crash).

3. **Moon phase on a negative day time.** `mc-core/src/world/monsters.rs:525` `MOON[((day_time / 24000) % 8) as usize]` and
   `client/src/sky.rs:177`. Vanilla is `(int)(t / 24000L) % 8` (cast before `%`). A negative day time (only from an edited
   level.dat: `/time set|add` take values >= 0) panics here and throws AIOOBE in vanilla: parity crash. The cast order only matters
   past 5e13 ticks. Fix (optional): none for parity; cast before `%` if this code is ever touched. Confidence: HIGH, severity: LOW.

## Vanilla overflow behaviour kept on purpose (parity, no change)
- Entity network ids: `next_network_id: i32` (`world.rs:690`, plain `+= 1`) wraps after 2^31 spawns, like `Entity.nextEntityId`.
  A busy farm at 100 entities/s gets there in about 248 days of uptime, and ids can then collide. Internal ids are u64 (`world.rs:603`).
- Tick counters: `Net.ticks` / `Net.tick` i32 (`mc-server/src/lib.rs:90,355`), entity `ticks` / `age` i32: wrap after
  2^31 ticks = 3.40 years at 20 TPS, like `MinecraftServer.ticks`. `%` on a negative i32 matches Java. The wrapping differences
  (`art_net.rs:737`, `lib.rs:1368`) stay right across the wrap in release.
- World time / day time are i64 (`world.rs:529,967`, `level.rs:72-73`): no wrap in practice. Saved tick delays use
  `time.wrapping_sub(now) as i32` (`chunk.rs:1101`, `band_load.rs:404,594,622`) like vanilla's `(int)(scheduled - worldTime)`.
- `(float)ticks + partial` animations lose sub-tick steps after 2^24 ticks (about 9.7 days of an entity's or client's life): vanilla too.
- Region file: chunk timestamps `as_secs() as i32` (`world/storage.rs:40`, wraps in 2038), `sector.wrapping_mul(4096)` and
  `length as i32 / 4096` (`region.rs:277,349`): same as the original `RegionFile`.
- `writeData` / `writeCompound` short lengths wrap above 32767 (`mc-net/src/lib.rs:274,285`), documented there.
- XP: `orbs.rs:249` keeps vanilla's `Integer.MAX_VALUE - xp` clamp; levels wrap like `int`.

## Checked and fine
- Float to byte/short casts go through i32 first (`as i32 as i8`: tracker yaw/pitch `tracker.rs:1590-1667`, maps `maps.rs:181-211`),
  so they truncate like Java's narrowing instead of saturating. Deltas use `floor_f` / `wrapping_sub`.
- `math_helper::floor_d/floor_f/ceil_*` use `wrapping_sub/add` (Java's `MIN - 1 = MAX` past +-2^31), and `abs_i` uses `wrapping_neg`.
  Plain `.floor() as i32` (beds, tick.rs:280-455, walk.rs:96) only differs below -2^31, past the 30M border check.
- Fire protection `floor(ticks * (level * 0.15F))` matches `ProtectionEnchantment.java:75` (the same grouping).
- Key packing sign-extends nothing: `as u32 as u64` (`hoppers.rs:204`, `pending_ticks.rs:142`, `block_entity_render.rs:150`).
- NBT arrays: negative length -> NegativeArraySize, size cap, capped `with_capacity` (`nbt.rs:229-284`). Region header checks
  `len <= 0` and the sector range before the cast (`region.rs:339-357`). Sponge varints stop at shift 28 (`schematic_sponge.rs:398`).
- Untrusted indices: creative slot `1..45` (`menu_net.rs:307`), pick slot `<= 8` (`pick_channel.rs:51`), LOD node level and range
  via `unsigned_abs` (`lod_service.rs:69,441`), art lengths (`art_channel.rs:428,471,922`), selector count `< 0` (`selector.rs:239`).
  The enchanting button id is unchecked (`menu.rs:873,953`), but the panic is caught per packet and kicks with "Internal server error",
  which is what the original's AIOOBE does (`lib.rs:1306-1308`).
- Config ranges that would make `clamp(lo, hi)` or a division panic are validated (`ench_ext/config.rs:297` offer-cap >= 2).
- Timestamps: `Instant::duration_since` saturates (Rust >= 1.60); keep-alive ping math matches vanilla; `lod_ingest.rs:39`
  u32 seconds wrap in 2106.
- `len() - 1` in mc-server/mc-net: every one is guarded by a non-empty check or a literal (art_net.rs:496, suggest.rs:344, tickstat.rs:22).
