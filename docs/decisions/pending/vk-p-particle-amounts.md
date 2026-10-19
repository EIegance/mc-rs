## D-pending: particle amounts, potion particles, far block particles (VK-P)

**What.** Launcher / file options (not vanilla; defaults keep every particle, so the GL scenes are unchanged):
- `particle_amount_<group>` 0..100 % for ten groups: block_break (`tilecrack`: the block chips of breaking and mining),
  explosion, smoke, water (bubble, splash, suspended, drips, rain splash), potion (spell, instant spell, mob swirls, witch),
  crit, portal, redstone, flame (flame, lava), other (everything else: notes, hearts, villagers, iconcrack, ...).
- `potion_particles=on|off`: off drops the mob and witch swirls (`mobSpell`, `mobSpellAmbient`, `witchMagic`).
- `far_block_particles=on|off`: off drops the block chips farther than 8 blocks from the camera (Flerovium's idea, the
  distance part only; no view cone). On = vanilla.

**How.** `ParticleManager::try_make` returns `Made::{Gone, Dropped, Kept}`. `Gone` is vanilla's null (the 16-block cull,
the minimal option, an unported name): nothing is constructed. `Dropped` is constructed with every draw of its
construction and then not added. `admitted` decides: the potion and far checks first, then the group's percentage, drawn
from `keep_rnd` (its own `JavaRandom`, seeded from the manager's seed) only for 1 to 99 %. The callers that draw after a
made particle (the splash potion's colour in event 2002) test `!= Gone`, so the same draws happen whether the cloud is
kept or dropped.

**Why.** The user wants fewer particles without changing the game's streams: the world's Random, the particles' own
seeds and `Math.random` must be vanilla's for any setting, so a later particle's look does not move with an option.
The keep Random is separate, so the drop choice never shifts another draw.

**Alternatives.** Skipping construction for dropped particles (cheaper, but it moves every later draw: rejected).
Judging on the particle's kind instead of its name (the mob swirl and the splash cloud share `Kind::Spell`: rejected).
A per-group keep table in `kinds.rs` (not needed; the group is a name match in `group_of`).

**Evidence.** `amount_tests` (9 tests, GCP release): 50 % and 0 % runs leave the world, particle, math and seed streams
identical to 100 % over 300 rounds of 13 kinds; the kept count is between a quarter and three quarters; 10 000 smoke
spawns at 25 % and 80 % keep within 200 of the setting; a 0 % or 100 % group takes no keep draw; the potion switch
drops only the swirls with the same streams; the far switch drops only the chips beyond 8 blocks; the 2002 colour draws
are the same at 0 % cloud. `particle_option_tests` (10) and the launcher round trip (`the_particle_options_...`) parse,
round-trip and warn as specified.

**Bench.** `MC_GFX_BENCH=particle_amount=<p>:N:rounds` alternates the options (100 %) with p per cent in one process.
Screens and bench numbers: see the report.

**Not done.** No Vulkan path (both renderers draw the particles the same way). The far block skip has no view cone.
