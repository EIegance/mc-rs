# Overnight report, 2026-10-15 22:00 UTC to 2026-10-16 ~15:40 UTC

The coordinator ran unattended from ~04:56 UTC. Range: `a0f6dc2..origin/main` = **133 commits** (last one 15:36 UTC).
Four more commits are on local `main`, not pushed (see 2). All times UTC.

## 1. Landed (pushed to origin)
**User playtest fixes**
- `/tp` far away: camera follows the body, chat no longer shows raw `%.2f` (U1) - 0a2f0a6
- Minecarts draw their block (chest, lit furnace, TNT, hopper), cart/boat shadows (U2) - 0642be1
- F5 head pitch/yaw follow the mouse (U3) - c619d63
- P1 squid pile-up: the sandbox never despawned any mob - 768485f
- P4 jitter family (fishing line, item frames, riders in third person, hand) - 8cfd5ba
- P17 arrow/fireball on an end crystal panicked - d5e6f78
- P22 creative breaks of mob/piston heads drop nothing - cd56b52
- P23 lava item fizz, fire-extinguish fizz - 62e9a33
- P20 part: crit sparks on the client; also dragon parts splash in water, create-world on the integrated server - e052668

**Single player through the integrated server**
- 1.1 host library `mc_server::host` - 92e3bbf; 1.2 server thread + memory pipe (Opus-reviewed) - e2c5a86, 8ba63ad
- 1.3 client on the pipe behind `--integrated` - 81f96f9; 1.3b - e052668
- 1.4 integrated rules + `IntegratedProbe` oracle - b2657bd; 1.5 Open to LAN - b9a9816
- 1.6 single player runs the integrated server by default, sandbox is `--sandbox` - fa8ce69

**Oracle / fidelity**
- `enbt` per-tick entity NBT hash, with the fixes it exposed - d17dc3a, f91cfea, 32e72b6
- `pnbt` per-tick player NBT hash + two walk divergences - db535a2
- Soak/stormsoak/fishing test-side fixes after enbt - 863b12f, d3cb664, 804a70b
- `/spreadplayers`, throwables/arrows/bobbers hitting dragon parts - e755ee7
- AdvCdm payload, zombie/skeleton horse menu - 4f8fbf4
- Piston/rail/boat edge soaks and ten fixes - 2632b9e
- Launcher perf-layer checkbox - 8e9df43

**Tooling**
- GCP disk guard, `oracle.py` drops reruns early - 122412c
- Per-worktree golden overlays - 8da2c55; promote-on-VM fix, mutate sees the overlay - 7a8bb3e

**Docs**
- Integrated server spec - 4434ef4; DECISIONS gap cleanup - 383126b; D252/D253 - 47d5f5a
- WORKFLOW lessons - 079f216, a313bea, f6b6120; pace rules - 40ad2bd, 8e8746c, 295f2d1, 8827b90

## 2. In flight
- **P18** done 821d3c9, merged locally (16a9444), **not pushed**: still has to pass `land.py` verify.
- **M1** (client memory growth): branch `worktree-agent-ae5365be1df441040`, commit f66a44a (15:48 UTC) exists; the QUEUE row still says running. Not landed.
- Slice 1.4's Opus probe-check branch `worktree-agent-aa0ad58cf2376bea7` holds one merge commit; harmless leftover.
- 1.2b, 1.7, M2 are `todo`. Nothing else is running.
- `docs/PROGRESS.md` is stale (written 03:15 UTC: says R0 unlanded, single player on the sandbox). The QUEUE "Running" table holds one long R0 landed-list row.

## 3. Findings
**Bugs the oracles found (all fixed)**
- Soaks (2632b9e): sticky-pull sound position, rail `onAdded` panic, boat/cart metadata dirtiness, server eye height 1.62 not 1.53, missing lava/rain fizz sounds and wrong order, boat in lava and lily-pad panics, `inWater` for boats, raw vs cooked cow drop, falling block into a moving piston panic.
- pnbt (db535a2): player `extinguish()` set the wrong timer; eyes in `baseTick` used feet-based y.
- enbt: thrown potion count, arrow hitting primed TNT, portal cooldown on transfer.
- P17 oracle: a bobber hitting a crystal takes the blast push in its own tick.
- Integrated server: wall clock, packet 255 handling, panic over the memory pipe (8ba63ad).
- P1: the real cause was tick order in the sandbox, not the spawner. The original also reaches 20 squid in 890 ticks (`oracle_squidocean`).

**Mutation runs**: slice 1.4 34/34 killed; slice 1.5 20/30 (10 equivalent or live-only); P14-P16 pistons 30/55, rails 38/55, boats 22/45 killed (real survivors listed in suggestion 5).

**GCP disk filled 3 times**: 23:03 (capture killed, with a PC reset), 23:45 (an 8-way mutate next to a capture), 02:05 (agent targets + mutate). Each agent target is ~22 GB, mutate workers 15-20 GB. Fixed by the disk guard (122412c) and briefs (`-n 2`, 30 GB free, delete your own target).

**Goldens**: `worldsoak` and `worldnaturaljockey` differ run to run on GCP (identity-hash order, from tick 481). The Oracle VM recapture was deterministic for every suite (252 lines in the notes, 253 in QUEUE). QUEUE item 15 still says `worldnight` is nondeterministic on the Oracle VM: check which is current.

**Temp cleanup**: Windows cleaned `%TEMP%` at ~15:18 UTC and deleted the land logs (a false "failure" report). Logs now go to `U:/mcwt/reports/coord-*.txt`.

**Tooling bugs fixed**: `oracle.py` captures crashed after the work (`as_completed` over dict keys); server captures were broken since 1.4 (`IntegratedProbe` compiled against the server jar); the overlay promote on the VMs ran a /tmp copy of `golden_paths.py`. Two land runs failed: 03:55 (test setup after enbt), 14:25 (VM promote; promoted by hand).

## 4. User playtest items
- **Fixed**: P1 768485f, P4 8cfd5ba, P17 d5e6f78, P22 cd56b52, P23 part 62e9a33, P20 crit sparks e052668, U1-U3 above.
- **P14-P16** (accepted deviations, you keep the Rust behaviour): server-side runs are identical to the original; all three glitches are client prediction. Ten real bugs found and fixed (section 3).
- **P18**: fixed in 821d3c9 (unpushed): ridden horse follows rider yaw, rider input x0.98, pig rider body, remote swing 6 ticks. Horse slide is vanilla (`oracle_horseglide`: 14235 packets over 420 ticks identical). Limb speed and crouch smoothing were judged vanilla / not reproduced from tick traces; you say both are real, so **P18b is open, top of Next** (needs mid-tick scenes). Also open: a rearing horse does not lift its rider.
- **P23 vanilla**: XP pickup pitch (client plays a second `random.orb`), button pitch (0.6 / 0.5 as vanilla). **Not reproduced**: silent levers / buttons (server packets match; check with `MC_SOUND_LOG=1`).
- **P20 vanilla**: the server crit was right (`pvpcrit`, `critcow`); the old `pvp` 19.0 vs 17.0 was a test-script problem.
- **Open, not started**: P2, P3, P5-P13, P19, P20 (rest), P21, P24-P26. Several in P19/P20 were sandbox-only suspects; recheck now that the integrated server is the default.

## 5. Decisions taken without you
New `## D` headings: only **D252** (survivor kill pass) and **D253** (enbt) are real decisions. D58b, D146, D154, D168, D173-D175, D181, D188, D218, D240 are numbering / doc cleanup (383126b), no new behaviour.
26 notes sit in `docs/decisions/pending/`. Deviations from vanilla to review:
- **accepted-glitch-deviations**: the three glitches kept out (your decision; an exception to rule 1).
- Slice 5 (LAN): the chat line comes 1-50 ms late; the detector waits 200 ms (vanilla 5 s); test-only env knobs.
- Slice 6: a "not ported" panic returns to the title screen, where vanilla would crash the client; real server exceptions crash it as vanilla does.
- Spec: shared item-stack count with effects is logged as a known deviation.
- Overlays: `.claude/settings.json` does not yet deny reading `oracle/golden-overlay`.

## 6. Usage per 5-hour window
- 22:00-03:00: ~11-12 % (one Sonnet ~1-1.2 %/h, plus the coordinator).
- 03:00-08:00: **16 %**, over the 15 % ceiling: 3-4 Sonnets, an Opus review (~3 Sonnets) and a 4th-Sonnet experiment, coordinator at 230k+ context; the last hours ran 4 %/h.
- 08:00-13:00: ~11-12 %. Haikus on debugging-heavy items cost 250-300k tokens each, nearly a Sonnet.
- 13:00-18:00: in progress; 7 % at 15:33 (line 7.7 %), projected ~16 %, so no new agents.
- Pace changes: fleet of 2 Sonnets, then 3-4 with hourly checks, back to 2 plus a third under a 12 % projection; Haikus for small items with an exact reference; start nothing when the projection passes 12 %.

## 7. Suggestions (ranked)
1. Land P18 and M1 with `land.py`; refresh PROGRESS.md and the QUEUE top row (rule 6).
2. P18b first: it is your own correction and needs partial-tick scenes.
3. Before slice 1.7 (delete the sandbox), triage P19-P21 on the integrated server with a Haiku; many may be gone. Then run 1.7 and move the `MC_SANDBOX_*` demos to a test-only setup.
4. Confirm M1 with a long soak; unbounded oracle-observation logs and per-entity render maps remain.
5. Kill the piston / rail survivors: rail soft connections, curve shape 6, detector-rail update, piston-moved item / cart hazards, hanging entities moved by pistons, 29 untested round-2 survivors; plus slice 5's 10 and M2.
6. Capture worldsoak / jockey only on the Oracle VM; settle the `worldnight` claim.
7. Add a pre-land check (test filters list `enbt` / `pnbt`, VM promote dry run); both failed lands were avoidable.
8. Coordinator cost: ~1 %/h at 300k+ context, and it cannot hand off while you are away. Consider a standing hand-off permission.
9. Fold the accepted deviations into `docs/ref/CONVENTIONS.md` and add the overlay path to the Read deny list.
