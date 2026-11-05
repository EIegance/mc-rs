# BEDROCK-TNT (`breakable_bedrock` / `breakable-bedrock`), user 2026-10-30

A lot of TNT breaks bedrock. Setting: Gameplay > World Rules (a sub-page; Gameplay itself is full), registry default on (the user's), NextWorld, shown in the game and the
launcher. Dedicated server (2026-10-31, user: ON everywhere): on unless `breakable-bedrock=false` is in server.properties (the registry's default,
so no SERVER_DIFFERENCES row; no log line at start). Core default off (`World.bedrock_tnt = None`), so oracle tests stay vanilla.
Constants: `bedrock-tnt.properties` (next to server.properties / in the game dir; written with comments on first use).

## Rules
1. Scope (user, final): ALL bedrock, every dimension, End included (its bedrock, the exit portal frame, the dragon fountain). No y filter.
   Consequences: breaking the -128 floor opens the void below (void damage starts at min_y - 64); breaking the Nether roof gives access to the
   roof; the End exit portal's bedrock frame can now be broken.
2. Damage per block 0..1, 1 breaks (becomes air, drops nothing; the block is `BREAK_AT` 0.9999 to absorb f32 sums). One power-4 TNT blast whose centre is
   within 1.5 blocks of the block centre (any cell next to it) does 0.10.
3. Only primed TNT and TNT minecarts count (flag `bedrock_blast_next`, set where they explode); creepers, ghasts, beds, the dragon do not.
4. Grouping: blasts of the same world within `group.ticks` (2) of the first one and within `group.radius` (4) of a member are one event, resolved
   once the window has passed (3 ticks after the first). Combined power P = sum of powers (a TNT minecart contributes its real power).
   Damage = `base * (P/4)^1.48 * falloff(d)`: 5 at once break a block (4 do 0.78), 10 at once do 3.02x the damage of 10 in a row.
   Falloff: 1 up to 1.5 blocks (centre to block centre), then `(1-t)^2` to 0 at `1.5 * sqrt(P)` blocks (3.0 for P=4; capped at 24).
   Centre of a group = power-weighted mean of its blasts. Events add up per block, capped at 1.
5. Persistence: damage lives in `World.bedrock_tnt` (per dimension), saved to `data/bedrock-tnt.dat` (`DIM-1/`, `DIM1/` for the others) when it
   changed (checked every 20 ticks) and once a minute; the file stores each block's age, so a restart keeps it within the window (ticks while the server is
   down do not count). After `decay.after.ticks` (6000 = 5 min) without new damage a block heals linearly over `decay.ticks` (600). A damaged block that is no longer bedrock
   (creative, command) is forgotten. Only loaded chunks are looked at, never loaded or generated.
6. Cracks: no new packet or channel. The server sends the existing `BlockMiningProgress` (55) with a synthetic breaker id (`crack_id(x,y,z)`, 0x4000_0000 | hash) per block,
   stage = floor(damage*10) clamped 0..9, on every change, again every `refresh.ticks` (200) to players within 32 blocks (the client drops a crack nobody updated for 400
   ticks and one farther than 32 blocks when drawn), and with stage -1 when the block heals or breaks (the client would draw a stone crack on air otherwise).
   Everyone sees them; a hash collision of two blocks would only merge two cracks. No client change, so `mc_update::COMPAT` stays 3.

## Open / notes
- The explosion's own rays never reach bedrock (resistance 6,000,000), so the bedrock damage is computed from distance only, plus the bedrock shielding of BEDROCK-TNT-2 below.

## BEDROCK-TNT-2 (user 2026-11-04): shielding by bedrock in between
User: bedrock TNT should not hit only the first block; bedrock behind other bedrock takes about 0.3, the next 0.1.
- Every bedrock block within reach is still damaged (the old distance rule: full up to `full.distance`, then `(1-t)^2`), now multiplied by a shield factor
  from the number N of OTHER bedrock blocks strictly between the group centre and the block centre along the straight line: N=0 -> 1, N=1 -> `shield.one`
  (0.3), N=2 -> `shield.two` (0.1), N>=3 -> 0 (cut-off; documented in the keys' comments). Two new keys in `bedrock-tnt.properties` (no registry change).
- Only bedrock shields (stone, obsidian, air do not): the line is a voxel walk (`bedrock_between`, centre to target cell centre); cells touched only at an
  edge/corner do not count (a tie steps all axes at once). Unloaded chunks count as not bedrock. Breaks of the same event do not change its shielding
  (hits are collected before any damage is applied).
- Damage accumulation, hit count (BREAK_AT), decay, saving: unchanged. The pass runs in `bedrock_tick`, after the explosion; the explosion's Random draws are untouched.
- Extension off: nothing changes.
- Break gives no sound/particles of its own (the blast's sound plays).
- Ticks of the 5-minute window count only while the world is ticked (unloaded dimensions do not decay).
