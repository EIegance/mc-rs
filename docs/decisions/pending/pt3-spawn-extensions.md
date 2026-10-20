## D-pending: PT3 extensions: monster-spawn-max-light and /setworldspawn

What: two server extensions (not vanilla 1.6.4), both default to vanilla.
1. `monster-spawn-max-light` (0..15, default 7; read only when the file has the key, never written back). The cap applies to
   `MonsterEntity.canSpawnAtLightLevel` (`monster_light_ok`) and to the swamp-slime light check: the second threshold becomes
   `nextInt(8).min(cap)`.
2. `/setworldspawn [x y z]`: sets the overworld spawn point, requests a save (level.dat with the spawn, as save-all), sends packet 6
   to every player. No coordinates = the executor's block (console = 0 0 0). Dispatched but NOT listed in /help or tab completion.

Why: the playtest needs hostile mobs at light 0 only, and a way to move the spawn at runtime.

Alternatives: (a) replace the random threshold with the value: rejected, at 7 it would no longer be vanilla and would shift the
oracle tests. (b) cap the random value with min: chosen, the same draws as vanilla at every setting, so the RNG stream is unchanged.
(c) list the command in /help: rejected, /help is compared with the vanilla golden (oracle_mpbasics); documented in HOSTING.md instead.

Evidence: unit tests in settings.rs (read, clamp, notice); mc-core tests/monster_spawn_light.rs (the vanilla two-draw formula per seed
at cap 7; caps 0 and 5 refuse brightness 6 and keep the draws); mc-server tests/spawn_extensions.rs (three dimensions; console set,
packet 6 bytes, save and reopen; usage line). Full mc-core + mc-server regression on the AWS VM: 945 passed, 0 failed.

Open: the cap does not reach passive animals (no light check) nor ghasts/blazes (no light check in vanilla). Values above 7 are
accepted and change nothing, as vanilla never draws above 7.
