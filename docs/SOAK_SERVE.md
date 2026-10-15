# mc_serve monster soak results

## Setup
- Host: Linux VM (ubuntu@147.224.55.70), repo `~/mc-rs` at `be209ada` (`docs: D217 block-item placement`).
- Build: `cargo build --release -p mc-server -j 4` under `nice -n 10`. Finished clean.
- Three instances, bound to 127.0.0.1, each with its own world dir and stdin FIFO:
  - w1: `--seed 3 --port 25561`, world `~/soak/w1/world`
  - w2: `--seed 42 --port 25562`, world `~/soak/w2/world`
  - w3: `--seed 12345 --port 25563`, world `~/soak/w3/world`
- Console set on each: `difficulty 3` (hard), `time set 13000` (night), `weather thunder`.
- Monsters: on (the `mc_serve` default; `--no-monsters` not passed).
- Other VM load: a Haiku mutation job ran alongside. Left untouched; at most 4 cores used.

## Duration
- About 48 minutes wall clock (00:33 to 01:22 UTC on 2026-10-15), all three servers alive throughout.
- Stopped with `stop` on stdin. All three logged `commands.stop.start` and exited.

## Players and monsters
- No player bot was run. `mc_serve` has no `/summon`, and 1.6.4 only spawns hostile mobs in chunks near a connected player.
- So the soak exercised the empty-world tick loop, night and thunder world state, and the console commands only. Mob spawning, mob AI, combat and mob-death paths were **not** exercised.
- The repo's `tools/scripts/check_multiplayer_net.py` drives the Rust client, which needs a display. A headless protocol bot (login, keepalive, position updates near spawn) is needed to soak monsters.

## Panics
- None. `grep -c panicked` and `grep "not ported"` returned 0 for all three `server.log` files.
- The logs contain only setup lines and the console acknowledgements (`commands.difficulty.success`, `commands.time.set`, `commands.weather.thunder`, `commands.stop.start`).

## Next step
- Write a minimal headless bot (offline login, keepalive, stand near spawn), then rerun this soak with at least one bot connected so mob spawning is exercised.
