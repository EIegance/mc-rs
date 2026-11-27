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

## Next step (done in the bot soak below)
- Write a minimal headless bot (offline login, keepalive, stand near spawn), then rerun this soak with at least one bot connected so mob spawning is exercised.

# Bot soak (D222, 2026-10-15)

## The bot
`crates/mc-server/src/bin/mc_bot.rs` (`mc_bot --host H --port P --bots N --seed S --minutes M [--no-kill] [--no-fall]`).
- N offline players `Bot1..BotN`: handshake 78, key exchange answered with a fresh secret (no session server), `ClientStatus 0`, login, settings + `MC|Brand`.
- 20 Hz: keep-alive echoes, a position packet every tick, server teleports (packet 13) echoed as vanilla's client does.
- No ground knowledge: it falls with vanilla gravity until the server corrects its position, probes for ground every 10 ticks, and walks seeded random headings.
- Seeded events every 5-20 s: chat, `/gamemode 0|1`, `/tp` 70-160 blocks up (a real fall), `/kill`, dig / place a block, `/give`, `/time set 13000|18000`, attack a mob it was told about (AddMob, packet 24).
- Death and respawn are the core of the loop: health packet 0 -> `ClientStatus 1` after 10-50 ticks, 10 s watchdog (`respawn_timeouts`). Disconnects are logged with the reason and the bot reconnects.
- Needs `mc_serve --op Bot1 --op Bot2 ...`. Summary per bot at the end (sessions, disconnects, deaths, respawns, teleports, ...).

## Setup
- Oracle VM (20 vCPU), release build of the worktree commits, `RUST_BACKTRACE=1`, servers on 127.0.0.1, own world per run, `difficulty 2|3`, `gamerule doDaylightCycle false`, `time set 13000` (permanent night), monsters on (bots also set the time to 13000 / 18000 at random).
- Runs (50-minute runs were 3000 s; seeds in brackets):

| run | build | bots | difficulty | length | outcome |
|---|---|---|---|---|---|
| A (11), B (77) | `ee6e581` | 5 / 3 | hard / normal | stopped at ~1 min | A: panic 1 (below), killed to rebuild |
| A2 (11), B2 (77) | `aca8587` | 5 / 3 | hard / normal | 45 min | A2: shutdown panic 2; B2: panic 3 at 27 min |
| C (99), D (5) | `eb803e2` | 5 / 4 | hard / normal | 50 min | no panic during play; shutdown panic 2 at the end |
| E (21), F (8) | `095c55b` | 5 / 4 | hard / normal | 50 min | no panic during play; shutdown panic 2 at the end |
| G (33) | `b4203d1` | 6 | hard | 35 min | **no panic**, clean `stop`; bots quit together without a panic |

- Totals: about 1480 deaths and as many respawns (no `respawn_timeout`, no unanswered respawn), up to 133 mobs known to a bot at once (so zombies, skeletons, spiders, creepers, bats ... spawned and fought), 1 to 7 million packets per run, tens of falls from 70-160 blocks.

## Panics found (all fixed in this branch, each with a regression test that fails without the fix)
1. **Quitting while dead** (`tracker.rs:557` `player_by_network_id`, "a connected player"): a dead player's body leaves the world 20 ticks after the death (D193) but the player stays on the server; a tracked entity created / moving later offers itself to it (it is still in the world's player list), so it becomes a viewer. When the dead client then quits (or is kicked: the bots were kicked for "Flying is not enabled" while dead) nothing took it out of the viewer sets (the removal event was long gone) and the next packet to that entity's viewers panicked. Fix: `lost_connection` drops the viewer from the trackers when the body is already out of the entity list (vanilla leaves it there and sends to a closed handler). Test: `mc-server/dead_quit::a_player_who_quits_dead_does_not_break_the_trackers`.
2. **Several players leaving in one tick** (same panic site, via `on_entity_removed` and `tracker_send`): the removal of the first player tells the viewers of its entity, and the second is one of them but already gone from the server's player list. This killed every pre-fix server when the bots quit together at the end of a run. Fix: viewers without a connection are skipped (vanilla's packet goes to a closed handler). Test: `dead_quit::two_players_leaving_in_one_tick_do_not_break_the_trackers`.
3. **An arrow whose shooter left the world** (`projectiles.rs` "an arrow whose shooter is gone is not ported", then `hazards.rs` "an attacker of that kind is not ported"): a skeleton died / despawned while its arrow flew. Vanilla's arrow keeps the shooter object, so the damage source uses its last position and name. Fix: the arrow uses `removed_positions` (as thrown items and fireballs already did) and a new `removed_names` for the death message. Test: `mc-server/arrow_gone_shooter`. Still panics: an arrow whose shooter was a player who left the server (the kind is not kept).

## Observations, not fixed
- "Flying is not enabled on this server" kicks: 1 to 32 per run (run F: 32), from one or two bots mostly. The bot has no collision, so it can hover where a client would have fallen (a teleport back into the air is the likely cause); the vanilla check (`ticksForFloatKick > 80`) is ported, but the kick rate was not compared with the original server. Worth a run of the same bot against the original jar.
- The console line of `/tp` prints `Teleported Bot to %.2f,%.2f,%.2f` (the format arguments are not substituted in the log text); the chat packet carries the numbers. Not checked against vanilla.
- Memory: `removed_positions` / `removed_names` grow with every entity that leaves the world (existing design); the 50-minute runs were fine, a multi-day server would want a bound.

## Rerun
`mc_serve --world W --port P --seed S --op Bot1 ... --op BotN`, console `difficulty 3`, `gamerule doDaylightCycle false`, `time set 13000`, then `mc_bot --port P --bots N --seed S --minutes 45`; grep the server log for `panicked`.

# Overnight soak (SOAK-NIGHT, `tools/scripts/soak_night.py`)

One command runs three lanes side by side for N hours on the FINAL build and writes `U:/mcwt/reports/soak-night-<date>/SUMMARY.md` (a PASS / WARN / FAIL per job, the first error lines, the
memory slope per hour, an hourly table, screenshots) next to the raw logs.

```
python -I tools/scripts/cross_build.py --extra-exe mc_bot.exe              # once, on the final commit: target/cross/dist/{mc-client,mc_serve,mc_bot}.exe
python -I tools/scripts/soak_night.py run --hours 14                       # the real run (PC lane 14 h; the VM lane builds first, then runs the same time)
python -I tools/scripts/soak_night.py run --smoke --smoke-minutes 4        # the dry run: every job 4 minutes (about 15 min in all)
python -I tools/scripts/soak_night.py plan --hours 14                      # the schedule only
python -I tools/scripts/soak_night.py summarize --out DIR                  # SUMMARY.md again from the raw results
```

| lane | where | jobs |
|---|---|---|
| pc | the PC GPU, 3 game sessions at once through bgproc / pc_gate (background windows, same half of the cores, below normal; the gate's LOW POWER mode applies, so the frame times are those of a weak machine) | `lod-fly-32`, `lod-fly-16` (bench-spec flights over new land, distant terrain on), `sp-defaults`, `sp-heavy` (integrated server, scripted player + console + LAN bots), `village`, `dims` (P7 portal save: walk in, die in the Nether, respawn), `deep` (tall world, surface <-> y -100), `mp-defaults` (mc_serve on 127.0.0.1 + bots), `hdr` (sp-heavy with HDR on). Weights: `KINDS` in the script. |
| vm | one VM (`--vm auto`; built there: `cargo build --release -p mc-server -p mc-agent --bins`) | `longhaul`: 12 / 16 / 20 / 24 bots with churn, portals and admin noise in cycles (`--cycle-min`), a restart each cycle (every 4th a kill -9), `check_world` after each stop (level.dat, every region header, a sample of chunks, player files, the chunk count never shrinks), tick time / memory per window; `presets`: every `WORLDGEN_PRESETS` entry as a new world with 6 bots (`--preset-minutes`) plus the integrity check |
| agent | the same VM | a real `mc-agent` in user mode (`install --no-systemd`; the server build is `mc_serve` copied to `builds/soak-1`), driven by `agent_soak` (crates/mc-agent/src/bin): file ops, uploads / downloads with sha256, uploads cut by closing the connection or cancelling and resumed from the `.mcpart`, backups (list, download, validate, delete), start / stop / restart with console traffic, worlds copy / delete, reconnects; sampled: agent RSS, fds, threads, disk of the root, log size, server RSS |

Tracked per PC job every `--sample` s (`pc/<slot>-<kind>/series.jsonl`): RSS, VRAM (the Windows `GPU Process Memory` counter of the client's pid), handles, frame time p50 / p99 and hitches
(> 100 ms / > 250 ms / > 1 s; the first 90 s of a run do not count) from `MC_PHASE_LOG`, the `[lod-ttd]` numbers (resident, queued, `view_waiting` = nodes in view that are not ready = holes), the
LOD cache folder size against its budget (`lod_cache_mb`, 2048), problem lines (panic, crash, not ported, Vulkan errors, `[lod-*]` lines with error / failed / could not / `errors: N`), exit codes.
A client that dies is restarted on the same world (up to 8 runs); every death is a FAIL line. RSS / VRAM growth over `--rss-slope-limit` / `--vram-slope-limit` MB/h (default 400, judged after 30 min) is a FAIL.
Screenshots: `pc/<job>/shots/` (4 per run: `shot:` script steps, `MC_SHOT_AGES` for the flights).

Limits of the first version: no End visit (no console command crosses dimensions; the Nether comes from the portal walk), no `--systemd` agent (user-mode agent only; on a dedicated VM run
`sudo mc-agent install` by hand and point `agent_soak --addr` at it), the PC bots need `mc_bot.exe` (cross_build `--extra-exe`), HDR needs an HDR display for the real swap chain.
