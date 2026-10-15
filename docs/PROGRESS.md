# Progress

> **Handing over? Start with `docs/HANDOFF.md`**: current state, how the oracle works (original jars only),
> conventions, and the detailed next steps.

## Handoff 2026-10-15 ~10:00 PDT (coordinator context 61%: fresh session)
- State: main = origin/main (aeec7ca + docs), D227-D240 merged, verified (PC verify 1416 + screens 140 at 0.000%), pushed. GCP verify is green too (D240 java_math; worlddragonskull / worldendcreative / worldplace captured there) - GCP can gate pushes: `remote.py verify REV --vm gcp`.
- No agents running. Weekly limit: ignore (user, 2026-10-15). Profile /aggressive, but pace 3-4 Sonnets per 5 h window (memory usage-normal-247) and follow memory token-efficiency.
- Token rules now in .claude/agents/porter.md + architect.md: no reading CLAUDE.md / HANDOFF / ledger / PERF / DECISIONS.md in full; decision entries go to docs/decisions/pending/<slug>.md (coordinator appends + numbers on merge); agents wait in the foreground; reports <= 250 words. Briefs: point at porter.md and name the exact files; <= ~350 words.
- Next (one Sonnet each, lean briefs):
  1. Client perf-layer nondeterminism: nv_day renders 1 level off in 2-3 of 8 runs with MCR_CLIENT_FEATURES=perf-layer (round 6 mesh_ahead / round 2 layer features): bisect the client layer features with repeated `screens.py all nv_day` renders; then ask the user to approve shipping perf-layer (server first).
  2. Fishing rod (interact.rs:631 item 346, EntityFishHook: cast, bobbing, catch timing and loot, reeling entities; client render of the line) with oracle scenarios.
  3. Single-player world on its own thread (vanilla's integrated server), deterministic (D215 notes), behind perf-layer or core.
  Also open: /spreadplayers; throwables / burning arrows on dragon parts (D238); client mob ticks: enderman client teleport, snow golem trail, horse animations, spider climbing, cart display blocks, minecart sounds (D237); mutation runs of D227-D240 slices.

## Session 38m - 2026-10-15 overnight (00:00-09:00 PDT): play-test 2, recovery, performance rounds 6-7
- **Changed:** every item of .gib/Playtest notes worked through (ledger "User play-test 2 report" Q1-Q7): D227 verify-gate fixes (furnace pickup properties), D228 server crash sweep, D229 client crashes, D230 minecart variants, D231 remote riders / boats, D232 client UX, D233 fidelity (doDaylightCycle, creative void, End portal fly, sandbox saving), D234 gameplay, D235 remote entity renders / leads / pistons / client mob tick, D236 perf round 6 (perf-layer), D237 remote mob client tick + body control, D238 End creative / dragon-part panics, D239 perf round 7 (pending ticks in time buckets in the core). Many reports proven vanilla with oracles (lava levels 5-7, portal obsidian, sand at first load, /tp rate, passive mix / white sheep, ghast aim, pearl sound, slime).
- **Verified:** every push gated by verify.py (1412 tests, both profiles, clippy) and screens.py (140 scenes 0.000%); last push 4c21cb4. PC goldens, reference, Zulu 8, Rust toolchain restored after the 14 Oct incident; screens oracle re-captured; screens.py -j race fixed.
- **Broken / open:** client perf-layer not bit-stable in nv_day (2-3 of 8 renders 1 level off); fishing rod; /spreadplayers; chest triple-click crash and death-screen space bar not reproduced; java_math (Linux) in progress; weekly usage ~90%.
- **Next 3:** (1) java_math merge + GCP verify as the push gate; (2) fix the client perf-layer nondeterminism, then ship perf-layer (server first, user's call); (3) fishing rod + single-player world on its own thread.
- Report: https://claude.ai/artifact/9dTFcNw1zmvtdu4eMbfu3x

## Performance round 6 - 2026-10-15 (an Opus; PERF.md section 12, D236 placeholder)
- Changed (performance layer only): packet 51 compressed on the zlib workers like 56 (`deferred.rs`); client meshes made ahead from verified copies of the cells they read (`mesh_ahead.rs`, `ViewBound`, `MeshQueue::likely_next`); probe phase `crowd`; `stress.py` probe arguments; a client perf-probe clippy fix.
- Verified: verify.py 042ba106 1372 passed + clippy; testpar release with both layers 691 passed; crowd stress (off / w1 / w8 / w2j7 / w16) identical regions and per-tick digests; screens 138 / 138 identical; unit test of the copies.
- Gains: 8 exploring players 10.1 -> 7.3 s tick CPU (core 17.0), p90 tick 53 -> 40 ms; a client teleport storm fills in in 15-20 s at the same fps where the core never finished in 50 s (0.77 -> 0.35 ms main-thread time per section).
- Next 3: ship the layer in the player builds (the user's call); the integrated world on its own thread; pending-tick time buckets.

## Friend packaging - 2026-10-14 (branch `friend-packaging`)
- Added `tools/scripts/package_friend.py` (release build of client / launcher / mc-server, zip into `dist/` with `tools/friend/README.txt` and `VERSION`; every zip entry is checked against Mojang material and the zip is refused on a match), its unit tests `tools/scripts/test_package_friend.py` (9 pass), and `docs/HOSTING.md` (mc_serve flags, firewall, port forwarding, public IP, offline-mode risk, virtual-LAN alternative, licence check before sharing).
- Verified: release build of the three binaries, `--no-build` packaging (5 entries, check clean), `cargo test -p launcher`.
- Gaps: mc_serve has no whitelist / kick / ban; the binaries need the VC++ runtime (VCRUNTIME140.dll).
- Next 3: a whitelist-by-name option in mc_serve (still offline, so weak); a `play.bat` in the zip; a third-party crate licence list in the zip (`cargo about`).

## Session 38l - 2026-10-14 evening: the user's play test P1-P18 (handoff)
- **Merged:** D206 pause / sleep, D207 pickup / Q / pick block, D208 commands (whitelist / bans / ops) + panics, D209 outlines / falling blocks / night vision / hotbar, D210 portal frames / tripwires / mob spawning / eye height, D211 overhang lighting, D212 F3 + F6 overlay, D213 sounds, D214 interpolation / pistons / F5 / inventory model, D215 frame pacing / load time, D216 no-focus test windows, friend packaging (docs/HOSTING.md), cloud scripts (docs/CLOUD.md).
- **Verify state:**
  - Last pushed verified: 1dc1345 (D213 + D214 batch), but check that its screens run reached 96 / 96 (task log `boelzyovu`).
  - The D207 + D208 batch passed (129 / 129 scenes) and is pushed: 61bd0b9.
- **Agents:** none. D217 (block-item placement) is merged on main but NOT yet verified / pushed: run verify.py on HEAD first.
- **Usage:** the window was at 72 % with 3 h left at handoff. The coordinator's context (about 800k tokens) was the main cost, hence this handoff.
- **Oracle VM (current):** `ssh -i ~/.ssh/oracle_build.key ubuntu@147.224.55.70`
  - mc-rs-build: VM.Standard.E5.Flex, 10 OCPU / 20 vCPU, 48 GB RAM, 193 GB disk, Ubuntu 24.04, Python 3.12. Paid from trial credits; the user wants to use the $300 within a week. The old 146.235.234.63 instance was terminated.
  - The repo is at `~/mc-rs`, cloned from a git bundle (no GitHub access; refresh with `git bundle create /tmp/mcrs.bundle main` + scp + `git pull ~/mcrs.bundle main`).
  - `cloud_setup.sh -j 8 worldbowench worldboltmix worldthornsmm` was started with nohup at about 23:50 UTC; log in `~/setup.log`.
  - Next on the VM: when it finishes, run the 3 oracle tests, then `mutate.py tests/mutants/D203.py` (local result: 42 of 55 killed), fill in docs/CLOUD.md, and give testpar / verify / mutate a "run on the VM over SSH" mode for the heavy headless jobs (screenshots stay local).
- **GCP VM:** `ssh -i ~/.ssh/gcp_build mc-rs-gcp@34.125.74.146`
  - mc-rs-gcp, us-west4-b, n2-custom 48 vCPU / 64 GB, 250 GB disk (the quota maximum), Ubuntu 24.04. About $1.72/h from the user's $300 credit, which the user wants spent within about a week; budget alert set.
  - It captures ALL oracle suites (~25 GB) and runs the full testpar plus mutation sweeps of the older slices (Haiku driver). The Oracle VM runs the D183-D217 mutation backlog (Haiku driver; results in docs/MUTANTS_VM.md).
  - Both VMs get code via a git bundle + scp. Mojang files stay on the VMs, are never in git, and are never copied between machines.
- **PC free (user):** no local tests, builds or verifies until the user says so; they are hosting a play test with serve-52047.bat plus the personal zip. Local main has unpushed commits after be209ad (D218 remote.py, package_personal.py, serve-52047.bat, docs) that still need a verify.
- **Next (ledger queue):**
  1. Verify and push acf4709.
  2. Finish the VM set-up.
  3. The ~13 block items that still panic on placing.
  4. An mc_serve soak with monsters on (before friend hosting).
  5. The frustum F 895 vs 805 difference.
  6. Remote pistons, remote sleeping.
  7. Capture D209's 26 scene oracles into main's run/screens.
- **Tooling rules learned:**
  - Before removing a worktree, rmdir every LINKS junction AND run `sccache --stop-server`.
  - Push only the verified commit.
  - Test clients run with MC_NO_FOCUS / MC_BG_FPS=30 (automatic for test flags).
  - A background PowerShell loop keeps the repo's processes at BelowNormal priority.

## Session 38k - 2026-10-14: overnight Aggressive run, then a pause at the user's request
- Merged and verified (each one: foreground merge, conflict check, verify.py, only the verified commit pushed). D178 particles, D179 part 3 (client vs the original server), D183 PvP, D184 dye / leads / explosions, D187 block use / mining, D190 / D193b / D198 / D205 performance rounds 1-4, D192 soak (300000 ticks identical, streamed, 0.13 GB), D193 placement / dead body, D194 creative / helmets / cart NBT, D195 client multiplayer gaps, D196 farmland / beds / beacon / named / thorns / containers, D197 protection enchantments, D199 cargo oracles for D195, D200 thunderstorms, D201 boat fall, D202 animated textures + enchanting book, D203 enchanted bows + lightning on all entities, D204 TNT craters (vanilla shape; fixed the remote ghost crater and live seeding).
- Last verify: c0dc151, both profiles, clippy clean, screens 94 / 94 at 0.000 %. Release build in target/release (mc-client, mc-launcher, mc_serve).
- Reports for the user: overnight https://claude.ai/artifact/Q6qz7LA4QC7wkHC2gNH1be ; performance round 4 https://claude.ai/artifact/JuWG2YKStyZAv7WhE7Xk2Y
- Tooling: heavy-run slots + sccache (D189); worktree removal must rmdir every LINKS junction first (the tools/jdk incident); push only the verified commit; agent ledger docs/AGENTS_LEDGER.md.
- Broken / open (details in the ledger queue): primed TNT fizz still asserts; arrows vs plates / tripwire / buttons and a mob riding a struck boat / minecart panic; live item-scatter pins; the worldstormsoak capture is unstable; the D197 burn-timer lead.
- Next 3: (1) the D203 open panics; (2) performance round 5 (a display list per block entity, the entity raycast); (3) the worldstormsoak capture determinism.
- PAUSED after this at the user's request (testing, PC restart). Resume only when the user says so.

## Session 38j — 2026-10-13 night: Normal profile, D180 / D181 / D185
- D180 resolved (Entity.push `+= 0.0` y term), D181 client meshing follows WorldRenderer, D185 two mc-core panics fixed (oracle capture pending).
- Incident: removing agent worktrees without first unlinking `tools/jdk` and `tools/bin` made git delete through the junctions: main lost `tools/jdk/zulu8` and `tools/bin` (remapper, Vineflower, Ornithe tools). Rust toolchain, vendor-private, reference and goldens intact. Oracle captures and screens.py oracle are blocked until they are re-fetched (setup_reference.py `tools` stage + Zulu 8.0.504 zip, D3). Rule now: rmdir every `worktree.py` LINKS junction before `git worktree remove`.
- User report (drops on top of trees in a fresh world): VANILLA. The original with a player at spawn decays leaves at once (seed 3: 608 leaves gone, 46 drops in 600 ticks; seed 42: 2); `oracle_leaves` (suites `worldleaves`, `worldleaves3`, ScenarioLeaves; ServerProbe variant "leaves") matches all 600 ticks and the 625 saved chunks. Tools restored (Zulu 8.0.504, SHA-256 checked; tiny-remapper, Vineflower; the Ornithe maven timed out - its 3 tools are only needed to rebuild the reference).

## Session 38i — 2026-10-13 evening: client features, wrap-up before the weekly reset
- Merged: D172 remaining mobs, D173 client screens / maps, D174 witch / ocelot / silverfish / cave spider renderers (47 scenes pixel-identical), D175 redstone contraption (identical, timing exact), D177 client sound, D181 chunk-meshing review (findings only), NOT_PORTED.md refreshed (338 sites).
- **Parked on branches (not merged, unverified):** D178 particles WIP - branch `worktree-agent-acb114bcb44a303db` (613dfb4: compiles; no tests / clippy / screenshots / screens.py yet; finish it, then merge). D179 client multiplayer network layer WIP - branch `worktree-agent-a43d2a32a9afe213b` (60043c2: the login (offline only - refuses a server whose key packet is not "-"), chunks 51 / 56, entities, chat JSON, mining / use packets; compiles; NOT wired: Join Server, `game/remote.rs`, chat screen, F3, window sync; no tests). Briefs only: `docs/briefs/D183_pvp.md`, `docs/briefs/D184_dye_leads_explosions.md`.
- In flight at the wrap-up: D176 client playability, D179 client multiplayer / chat, D180 squid flow fix, D182 F1 / F2, D167 / D172 mutation checks - merge each when its report arrives.
- Next (Normal profile: max 20 % of each window, Haiku first, one Sonnet when needed): finish D178; the D181 chunk-meshing fixes (after D176); D183 PvP; D184.

Merged after the wrap-up: D176 (client playability: block use, first-person hand, hurt / fire / water effects, sleeping, HUD bars; 25 new pixel scenes at 0.000 %), D182 (F1 / F2), D180 tests (`worldsquidflow` identical; `worldsquidriver` ignored, divergence narrowed to `liquid_flow` - see DECISIONS). Mutation D167: 10 killed / 10 survived (recheck: none flaky), survivors listed in the triage log, to classify; D172 not run. Next 3: classify D167 survivors and run D172 mutants; D180 flow fix; D181 chunk-meshing fixes.

## Session 38h — 2026-10-13: rendering pixel-identical, the client plays everything (D167-D171)
- D167 horse inventory / breeding / maps; D168 Hard-difficulty zombie doors; D169 the client sandbox plays vehicles, portals, the Nether / End and the dragon (new renderers for carts, boats, crystals, the dragon, frames, spawners, beacon beams, end portals); **D170 the screenshot oracle covers entities - all 46 scenes (world and every mob / item / player) pixel-identical to the original client**; D171 public-release audit (repo stays private: the port transcribes decompiled code - keep it that way, see memory).
- In flight at this point: D172 remaining mobs (witches, ocelots, silverfish, cave spiders, jockeys, leader zombies), D173 client screens (horse, anvil, beacon, maps).
- Next: merge D172 / D173; mutation checks of D167-D173; leashes, enchantment glint, dyed leather / skull helmets in the client; furnace / TNT / hopper minecarts; a long `mc_serve` play test with the original client.

## Session 38g — 2026-10-13: overnight Aggressive run (D155-D166)
Unattended overnight; Fable, Sonnet and Haiku agents; usage paced per 5-hour window (the weekly limit became binding: 82 % with 10 h left).
### What changed (all verified with `verify.py`, pushed)
- Gameplay, all oracle-identical: the Nether (D156 portals / second dimension / travel / pigmen; D158 ghasts, magma cubes, blazes, fortresses, wither skeletons, entities through portals), golems and village combat (D157), the End with the dragon fight and exit (D163), vehicles (D160 minecarts, boats, riding pigs and horses), potions / brewing / cauldrons (D162), paintings / item frames / anvils / ender chests / beacons / flower pots (D164), every dispenser behaviour, spawn eggs, fireworks, xp bottles, fire charges (D165).
- Client: renderers for villagers, golems, Nether mobs, fireballs, the trade screen (D159); the brewing / enchanting screens.
- **Rendering (D155):** the screenshot oracle on the original client; the lightmap, fog, sky, clouds, a faithful `RenderBlocks` port, the stitched atlas, rain / snow, the Video Settings wired. Exact pixel mismatch vs the original: night 0.000 %, forest without smooth lighting 0.000 %, plains_fast 0.004 %, rain 0.012 %, plains 0.017 %, sunset 0.115 %, forest 0.83 %, explore 1.9 %, ice 2.0 %, water 5.0 %.
- **D161: the capture non-determinism solved** (Fable): a `HashSet<ChunkPos>` tie-break drawing identity hashes depending on the File IO thread's progress; a clean-room gated `ChunkIo` in the probe. The 880-tick cap is gone.
### Open
- Leaf speckles with smooth lighting only (forest / ice): the AO path for leaves - a Fable puzzle.
- Water edge lines (5 %), the special block render types and block-entity renderers (step 6 running).
- The tame horse inventory / breeding, maps (D165 parts 2-3), D166 mutation checks D156-D164 and the D164 item-count drift (running).
### Next 3 steps
1. Merge D155 step 6 and D166; Fable on the leaf AO speckle when the weekly resets (~03:00 UTC).
2. The horse inventory and breeding; maps; the client sandbox wiring for vehicles / portals / the newer mobs' rendering (crystal, dragon).
3. Mutation checks of D156-D165; a long-play smoke test of `mc_serve` with the original client.

## Session 38f — 2026-10-12: playable-survival wave (D126, D138-D155)
Normal profile, later two Sonnets + one to three Haikus, one Opus at the end. All merged slices verified with `verify.py` and pushed.
### What changed
- Gameplay (all oracle-identical): placement part II (D138, 116 ids), Q drop / non-op commands / stew (D139), throwables (D141), wolves / horses / mooshrooms incl. population (D143), buckets / flint and steel / hoes / bone meal (D145), block entities removed with their block (D147), status effects and food effects (D148), villagers with AI, villages and trading (D150), weapons / tool attack damage / enchantment damage / crits (D152), the enchanting table (D126).
- Client: entity models (D137) and wolves / horses / mooshrooms / held items / armour (D149), launcher profiles with skins / capes / texture packs / world import (D142).
- Data safety: unported entities and block entities are kept verbatim through a save (D144).
- Fixes found on the way: vanilla's unseeded Randoms seeded for live play (bows / throws / dispensers / tables crashed `mc_serve` and the client); piston sounds, `fizz`, `random.fuse`, `ambient.cave` were drawn but never sent; door ray tracing in explosions.
- Harness / tooling: between-tick block sets through `world_edit_at` in every test (D151), `mutate.py` reliable (D153: byte-exact restore, rebuild check, per-run reports, worktree locks, `--recheck`), mutation gaps closed for D134-D136 (D140), the D133-D136 and D138-D145 mutation checks.
- D155 part 1: a screenshot oracle on the original client (`tools/scripts/screens.py`, `screendiff.py`, 7 scenes captured) - the renderer work itself is next.
### Open
- Capture non-determinism at the autosave ticks 900 / 1800 (D133): keep suites at <= 880 ticks.
- Re-captures in worktrees change the shared goldens (D142 note): only new suites in agent worktrees.
- The D138 piston-sound mutant survivor may point to sound coordinates not being compared (D154 note).
### Next 3 steps
1. D155: `mc-client --scene`, the baseline mismatch, then the lightmap, sky / fog / clouds, a real `BlockRenderer` with AO, the translucent pass, the video settings screen.
2. D156 the Nether from `docs/briefs/D156_nether.md` (two-world server, portals, travel, pigmen).
3. Iron golems + villager rendering / trade screen in the client; the D147 / D148 mutation runs and the survivor triage of D138-D145.

## Session 38e — 2026-10-12: fundamentals wave, Normal profile (D125, D127-D136; D137 in flight)
Profile normal: at most 2 Sonnet porters plus Haiku agents; usage paced to the 5-hour window (42% -> ~90%).
### What changed (all verified with `verify.py`, pushed)
- D125 beds (finished from the parked branch), D127 a walking player body (vanilla physics, `oracle_walk` bit-identical) in the client, D128 player damage and death (`oracle_survival`), D129 client container screens, D130 client survival mining, D131 client survival (damage, HUD bars, death screen, respawn, eating), D132 armour / sword blocking / equipping + the D128 gaps (`oracle_survival2`), D133 natural monster spawning, slimes, endermen, spiders (`oracle_nightspawn`), D135 block placement part I (Haiku), D136 right-click on air (Haiku), D134 part I mining hooks (Haiku, from a triage brief).
- `docs/NOT_PORTED.md`: the 151 not-ported panics ranked by how soon survival play hits them (Haiku).
- Haiku as a test-guarded porter worked well (D134 / D135 / D136 identical, each found real bugs); triage briefs saved Sonnet reading time.
### Open
- Capture non-determinism at the autosave ticks 900 / 1800 (D133 entry): three slices hit it; needs an architect look.
- Mutation results: D125 18/30, D127 6/30 (client-only survivors), D128 23/30 with survival2, D122 15/22; D133 / D134 / D135 / D136 mutants not run yet.
### Next 3 steps
1. Merge D137 (client entity models) when it lands; then the architect on the autosave non-determinism.
2. From NOT_PORTED's top list: placement part II (torches, logs, stairs, slabs, ladders, chests, furnaces ...), wolves / horses / mooshrooms (natural spawning panics in forests and plains), item use part II (buckets, snowballs, eggs, fishing rod).
3. Mining part II (cake, dragon egg, skull, infested + silverfish) and the piston retract on placement.

## Session 38d — 2026-10-12: second Aggressive wave (D119-D124, D121 client GUIs; D125 / D126 parked)

- Done, verified, pushed: D119 zombie wall scenario (D117 mutants 17 -> 27/40), D120 skeletons shooting players
  (Fable), D121 the client's HUD / survival / creative inventory screens (Opus; screenshots only, no pixel oracle yet),
  D122 creepers (two scenarios), D123 scenarios for the D115 / D120 survivors (two real bugs fixed: dropped equipment
  wear, experience from equipment), D124 dispenser / dropper / hopper menus. 294 tests pass (checked + release), clippy clean.
- Parked as WIP branches (not merged, not identical yet): `wip/D125-beds` (fields and bed block logic only; the
  porter's report lists the remaining steps in order: item / block use, trySleep + packets, the night skip, respawn,
  the scenario) and `wip/D126-enchant` (the pure `EnchantmentHelper` port in `crates/mc-core/src/enchant.rs` with the
  Java HashMap order of the entries; the menu, packet 108, the probe and the test remain). Resume each by
  `git checkout -b <branch> wip/...` in a porter worktree with its report as the brief.
- Tooling: `mutate.py` kills the process tree on a timeout (a looping mutant held a worktree an hour).
- Agent costs this wave: Fable D120 266k / 18 min; Opus D121 538k / 55 min; Sonnet D122 331k / 35 min, D123 116k /
  19 min, D124 175k / 11 min; parked: D125 302k / 11 min, D126 147k / 4 min.

### Next 3 steps
1. Finish D125 (beds) and D126 (enchanting) from their WIP branches (one porter each, the reports as briefs).
2. An oracle screenshot capture of the ORIGINAL client (fixed window size and GUI scale, `--open` of the creative /
   inventory screens) for pixel diffs against D121; then the label-colour question and a player model.
3. Natural monster spawning (slimes, endermen still missing), explosions hurting other mobs, players killed by mobs /
   arrows / explosions (the death messages), re-run the D122 mutants on the merged tree.

## Session 38c — 2026-10-12: first Aggressive wave (D115-D118)

- Four slices in parallel worktrees (three porters + the architect's D117 spec): doors / levers / buttons (D115), bows
  (D116), zombies vs players (D117), note blocks / repeaters / comparators / cake / pots / jukeboxes / dragon eggs
  (D118). All identical to the original; merged without conflicts; merged tree 134 release tests passing; verified.
- Agent costs: D115 162k tokens / 8.6 min, D118 245k / 29 min, D116 384k / 41 min, D117 spec 281k (Opus) + port
  325k / 20 min.
- Next 3 steps: creepers and skeletons (target + ignite / explode, ProjectileAttackGoal with the new bow arrows),
  arrows hitting players and monsters, natural monster spawning (slimes, endermen); then the old mutation survivors.

## Session 38b — 2026-10-12: the agent pipeline trial (D111-D113)

### What changed
- Pipeline (D111): `checked` profile, `tools/scripts/testpar.py` (every test its own process on all cores), `verify.py`
  (snapshot worktree + both profiles + clippy, non-blocking), `mutate.py` (worktrees, incremental builds, `--testpar`,
  `--base`), `oracle.py -j`; skills `/slice /verify /mutate /capture`, agents `porter` (Sonnet), `triage` (Haiku).
- D112 shearing / milking / saddles, ported by a Sonnet porter from an Opus brief; D113 signs by a second porter in its
  own worktree, in parallel.

### Measured
| Step | Before | Now |
|---|---|---|
| Full test suite (both profiles) | ~45 min debug + ~5 min release | 51-90 s build + 98-127 s tests |
| Verify a commit (snapshot, + clippy) | - (blocked the tree) | 204-223 s, in the background |
| Slice D112 (porter) | ~1.5-2.5 h of coordinator time per slice | 14.5 min, 178k Sonnet tokens, 63 tool calls, 1 test iteration |
| Haiku chores | - | 73 s / 96k tokens (survivor list), 2.6 min / 107k tokens (25 mutants) |
| Plan usage | - | 5-hour window 10% -> 15% for the whole trial; weekly unchanged at 22% |

Old mutation survivors (menus, block interaction, chat) re-run against every mc-server suite: 52 of the first 54 still
survive - they need new scenarios, not reruns (stopped; partial log kept).

Tuning after the trial (D114): profiles `/conservative /normal /aggressive`, `/handoff`, `mutgen.py`, scenario and
suite files of their own, below-normal priority for background runs, `architect` (Opus) and `fable` agents.

### Next 3 steps
1. Start a fresh coordinator session under a profile; run two porters in parallel (worktrees): monster natural
   spawning and targeting (architect spec first), and scenarios for the old mutation survivors (menus, digging).
2. Shard `oracle_shapes` (98 s, the longest test) after checking each shard rebuilds the same world.
3. Mutation schemata (one build for all mutants, picked by an environment variable).

## Session 38 — 2026-10-12: damage, death, eating, furnaces, experience orbs, animals around players, natural spawning, attacks, breeding (D102-D110)

### What changed
- Player damage, death and respawn (D102), containers scattering their contents (D103), eating (D104), furnaces (D105).
- Experience orbs (D106): the entity, its tick and pickup with the level arithmetic, NBT, tracking; ores and furnaces
  drop real orbs. Per-tick entity state records (`estate`) in the orbs / tempt suites.
- Animals around players (D107, suite `worldtempt`): look-at-player and tempt goals, paths to an entity, ambient /
  step / swim / fizz sounds sent, two tracker fixes (jump's `velocityDirty`, `lastHeadYaw` on AddMob).
- Natural spawning (D108, suite `worldspawning`): `NaturalSpawner.tick` for animals, bats and squid, with the
  spawner map's identity hashes from the probe; squid despawning, push velocity flags, bat take-off events.
- Attacks (D109, suite `worldattack`): `PlayerEntity.attack`, damage with an attacker (knockback, sounds, statuses,
  fleeing, kills with stats, drops, experience), fall sounds, pickup achievements.
- Breeding (D110, suite `worldbreed`): feeding, love, mating, babies (age, size, following); players' step sounds.

### Verified
- `oracle_death`, `oracle_breakchest`, `oracle_eat`, `oracle_furnace`, `oracle_orbs`, `oracle_tempt`: every packet on
  both connections identical; orbs and tempt also every entity's state every tick. Workspace tests pass (release and
  debug; 61 suites); clippy clean.
- Mutants: orbs 17/30 killed before the scenario was strengthened (survivors: ground friction, bounce, simultaneous
  pickups, level-math boundaries - the strengthened run is pending); menu 26/69, interact 21/63, chat 17/50 killed
  with only their own suites as the test command (to re-run against all mc-server suites); crafting 35/60 (fireworks,
  dyed armour, maps).

### Not done / known gaps
- Monsters' natural spawning (slimes, endermen, skeleton bows, spider jockeys), monsters targeting players,
  attacks and knockback, mob deaths' experience, status effects, beds, the Nether in mc_serve, structure data.

### Next 3 steps
1. Re-run the menu / interact / chat / crafting survivors against every mc-server suite; strengthen or explain.
2. Monsters at night: their natural spawning (needs slimes, endermen, skeleton bows) and targeting players.
3. Shearing, milking, saddles, leads and name tags: the rest of `interact` with an item.

## Session 37 — 2026-10-12: the real client joins; multiplayer play basics; worlds and players on disk (D88-D101)

### What changed
- `mc_serve` (D88, D95): TCP login (handshake, RSA / AES-CFB8, ping), 20 TPS loop, world directory (region files + level.dat; loads
  an existing world, autosave every 900 ticks, console `save-all` / `stop`), player files (D96). The original 1.6.4 client joins it.
- Multiplayer server slices, each against a new PlayerProbe variant: a second player joins and leaves (D89, `worldtwo`), survival
  digging (D90, `worlddig`), item pickup + inventory (D91, `worldpickup`), placing blocks (D92, `worldplace`), chat with Gson
  escaping and the spam kick (D93, `worldchat`), sneak / sprint / hotbar / settings / plugin messages / keep-alive answers (D94,
  `worldactions`), the inventory menu with crafting, drags, shift-clicks, repairs, swaps, drops, close and rejected clicks (D98,
  `worldmenu`); equipment packets and tool attack modifiers.
- Crafting (D97): suite `recipes` (the original's sorted recipe list + 5525 grids), generated `recipe_table.rs`, `crafting.rs`.
- Tools (D99, `worldtools`, generated `tool_table.rs`), crafting tables and generic menus (D100, `worldtable`), chests with lids, viewers,
  block events and double chests (D101, `worldchest`).
- `tools/scripts/check_world_export.py`: the original server loads and re-saves a world mc_serve saved.

### Verified
- `oracle_two`, `oracle_dig`, `oracle_pickup`, `oracle_place`, `oracle_chat`, `oracle_actions`, `oracle_menu`, `oracle_tools`,
  `oracle_table`, `oracle_chest`: every packet on both
  connections identical (100-200 ticks each); player files byte-identical (place, pickup with read-back, actions, menu);
  `oracle_recipes` 5522 grids identical (3 map upscalings not ported); export check OK (625 chunks). Release workspace tests and
  clippy pass; the debug run is in the commit message.
- Mutants: join/leave 27 (12 killed, the 15 survivors equivalent in that scenario, D89); the later slices are not mutation-tested yet.

### Not done / known gaps
- Not ported: enchanted tools, recipe remainders, the furnace / dispenser / other menus, chest contents dropping when broken while
  entities tick, item use (food, bows), commands, death and respawn, mob spawning, the Nether / End in mc_serve, structure data.

### Next 3 steps
1. Mutation-test D90-D98 (`mutate_par.py` with `MUT_CMD` per test) and triage.
2. Furnace menu (properties), containers' drops on breaking (the block classes' own Random, pinned by the probe).
3. Death, respawn and fall damage packets; then natural mob spawning so the world is alive for real players.

## Session 36 — 2026-10-11: players join, move and fly; the tracker; entities as NBT (D85, D86, D87)

### What changed
- New crates: `mc-net` (all 82 packet codecs, D84) and `mc-server` (D85-D87): `PlayerManager.onLogin`, `ChunkMap` (holders, 5 chunks a
  tick, block-change packets, unload on leaving the view), `EntityMap` / `TrackedEntity` (adds, moves, velocity, data, attributes
  by identity-hash order), keep-alives, time sync, `handlePlayerMove` and `tickPlayer`, hunger.
- `mc-core`: `Entity::Player`, `ServerHooks` (player tick and chunk-map tick run inside `World.tickEntities` / `tick_server`),
  logged `notifyBlockChanged` / entity events, chunk unload + save + reload (`write_nbt` / `load_nbt`), entity NBT
  (`entity_nbt.rs`), population animals as entities, `MobEntity.checkDespawn` with players, `spawn-animals`, chest first tick,
  `markDamaged` for fire damage.
- Oracle: suites `packets`, `worldjoin`, `worldfly`, `worldflyn/w/s`, `worldentitynbt` (PlayerProbe, EntityNbtProbe); mobstate2
  (the rest of each living entity's tick state) for the mob suites.

### Verified
- `oracle_packets`: 3931 records. `oracle_join`: every packet of 300 ticks after a login. `oracle_fly*`: 23 / 68 / 42 / 14 ticks of
  flights (player state, chunk streaming, unload / reload, spawned animals, falling blocks), identical up to the first unported
  thing. `oracle_entity_nbt`: 93 entities of 14 kinds. All workspace tests and clippy pass.
- Mutants: the packet codec run was never completed (D84 "mutants pending"); the mob mutant triage (98 survivors of 174) is open.

### Not done / known gaps
- The flights end at the first chest minecart (mineshaft), horse, wolf or container drop with an unseeded Random; entity events, sounds
  and world events are not packets yet; mobs do not react to players (look, tempt, attack); no second dimension.

### Next 3 steps
1. Minecarts (chest, rideable) with rails physics, then horses / wolves / villagers (village generation) so flights run longer.
2. Player-aware AI (looking at, tempting, targeting, attacking) and the entity-event / sound / world-event packets.
3. Block interaction (dig, place, use), inventory clicks, then natural spawning.

## Session 35 — 2026-10-11: spiders, hazards, squids notes; the protocol codec (D82, D83, D84)

### What changed
- Spiders, lava / drowning / void damage, squids were committed in D82 / D83 (suites `worldspiders`, `worldhazards`,
  `worldsquids`, identical every tick).
- New crate `mc-net` (D84): all 82 packet codecs of protocol 78; generator `tools/scripts/gen_packets.py`; oracle suite
  `packets`; `mc-jvm` gained `JavaKey for i32`, `mc-core::compression::inflate_once`.

### Verified
- `oracle_packets` 3931 records identical (bytes, rewrite, size, dump, truncation errors); clippy clean.
- Mutation run over mobs.rs / ai.rs (generated mutants): many survivors still to triage (a narrow-filter run, see HANDOFF).

### Next 3 steps
1. Triage the generated-mutant survivors in mobs.rs / ai.rs; strengthen suites or document equivalents.
2. Handshake / login / status sequences and encryption (RSA, AES-CFB8) over the codec; a loopback server skeleton.
3. Player entity + chunk streaming, then mob spawning.

## Session 34 — 2026-10-11: redstone contraptions (D81)

### What changed
- `world/redstone_io.rs` (levers, buttons, plates, tripwire, note blocks, trapdoors, daylight sensors by use / entity / signal);
  suite `worldredstone` (96 contraption areas); the live entity is visible to block collisions.

### Verified
- `worldredstone` identical every tick for 600 ticks; all differential suites pass; clippy clean.
- Mutation re-run with the fixed harness: D81 29/41 killed (survivors classified). D71-D79 mutant claims are still void (D80).

### Next 3 steps
1. Re-run the D72-D79 mutant sets (D80), strengthening suites where a survivor is real.
2. Spiders (old AI), then lava / drowning / void damage for living entities; experience orbs.
3. Daylight sensor and heavy-plate coverage in the redstone suite; ray tracing through remaining shapes.

## Session 33 — 2026-10-11: skeletons, creepers; mutation harness correction (D79, D80)

### What changed
- Skeletons and creepers (`MobKind`), path trimming (signed path length), suite `worldmonsters`.
- Found that this session's mutation harness was broken (WSL `bash`): every reported kill since D71 is void (D80).

### Verified
- `worldmonsters` identical every tick for 1100 ticks; all differential suites pass; clippy clean.
- NOT verified: mutation coverage of D71-D79 (re-run partial: D71 has 3 survivors).

### Next 3 steps
1. Re-run the mutant sets of D72-D79 with the fixed harness; close or explain survivors (D80).
2. Spiders (old AI: `PathFinderMobEntity.aiTick`, `MobEntity.aiTick`, old `bodyMovement`, wall climbing).
3. Lava, drowning, the void for living entities; experience orbs.

## Session 32 — 2026-10-11: zombies, fire damage (D78)

### What changed
- `PathMob` / `MobKind` (renamed from the animal types), the zombie; fire, cactus and fizz for living entities.

### Verified
- `worldzombies`: identical every tick for 1100 ticks; 17/17 mutants. Workspace tests and clippy clean.

### Next 3 steps
1. Skeletons (bow goal needs a target: idle), spiders (old-AI-style climbing, `aiEnabled` false), creepers (swell goal).
2. Lava, drowning and the void for living entities; experience orbs (animals bred / killed by players later).
3. Squid (old AI in water).

## Session 31 — 2026-10-11: pigs, cows, sheep (D76)

### What changed
- `AnimalEntity` by kind with a data-driven goal selector; pigs, cows, sheep (eat grass); per-mob debug records.
- Fixed: `blocksWalkedOn` starts at 1.
- Fall damage for living entities; drops inside `die` (D77).

### Verified
- `worldanimals`: identical every tick for 1100 ticks; 12/12 mutants. Workspace tests and clippy clean.

### Next 3 steps
1. Squid (old AI in water) and the old-AI path (`PathFinderMobEntity.aiTick`) - or wolves / ocelots (tameable).
2. Other damage sources (fire, lava, drowning, cactus) for living entities; experience orbs.
3. Monsters without players: zombies / skeletons burning in daylight, spiders, creepers idle.

## Session 30 — 2026-10-11: chickens, path finding (D75)

### What changed
- `world/ai.rs` (PathFinder, Path, PathNavigation, TargetFinder, movement / look controls); the chicken with its goal
  selector, jumping, pushing, step sounds, death drops. Suite `worldchickens`.

### Verified
- `worldchickens`: 37 chickens identical every tick for 400 ticks; 40/40 mutants. Workspace tests and clippy clean.

### Next 3 steps
1. More passive mobs on the same machinery: pig, cow, sheep (eat-grass goal, wool), squid (old AI, water).
2. Fall damage and other damage sources (fire, lava, drowning, cactus) for living entities; experience orbs.
3. Monsters: zombie / skeleton with attack goals need players or targets - start with creeper-free pieces (spiders?).

## Session 29 — 2026-10-11: Math.random pinned, bats (D73, D74)

### What changed
- The boot Random keeps Math.random()'s instance; boot suites reseed it, the port draws `World::math_random`.
- `world/mobs.rs`: LivingEntity / MobEntity basics and the bat; `Entity.move` stepping; suffocation damage and death.
- Suite `worldbats`.

### Verified
- `worldbats`: 41 bats identical every tick for 400 ticks; 30/30 mutants. Workspace tests and clippy clean.

### Next 3 steps
1. A mob with goals and path finding (a chicken or pig: wander, look around, panic, swim; PathFinder / PathNavigation).
2. Fall damage and more damage sources (fire, lava, drowning, cactus) for living entities.
3. Nether / End ticking suites.

## Session 28 — 2026-10-11: arrows (D71)

### What changed
- `ArrowEntity` and its tick, `World::ray_trace_ext` (pass through blocks without a collision box), dispensers shoot
  arrows. Long-fuse primed TNT targets in front of dispensers exercise projectile entity hits (D72).

### Verified
- `worlddispensers` with arrows: identical every tick (85 arrows at once); 14/14 mutants. With TNT targets: 19 TNT
  identical, 7 entity hits, 6/6 hit mutants. Workspace tests and clippy clean.

### Next 3 steps
1. The first mob (a pig or chicken): LivingEntity basics, movement, AI goals, with the entity Random infrastructure.
2. Nether / End ticking suites (lava spread, fire on netherrack, no weather).
3. Remaining dispenser behaviours (fire charges, buckets, minecarts, boats, spawn eggs, potions, armour).

## Session 27 — 2026-10-11: entity Randoms, snowballs (D69, D70)

### What changed
- The oracle's clean-room `java.util.Random` (boot class path) seeds entity Randoms by construction order; the port
  counts constructions. fdlibm atan / atan2. Thrown projectiles; dispensers throw snowballs and eggs.

### Verified
- `worlddispensers` with snowballs and water: identical every tick incl. the entity counts; `javamath` atan2 bit-exact.

### Next 3 steps
1. Arrows (ArrowEntity: sticking in blocks, pickup, damage) and entity hits (falling blocks / TNT in the path).
2. The first mob: a simple one (e.g. a chicken or a pig) with its AI goals, using the entity Random infrastructure.
3. Nether / End ticking suites.

## Session 26 — 2026-10-11: the End (D68)

### What changed
- `mc_core::end` (End terrain), `ChunkSource::new_end`, `populate_end` (veins, obsidian pillars, crystal and dragon
  recorded); suite `worldend`. All three dimensions now generate and populate identically to the original.

### Verified
- 10 raw End chunks and 289 server-saved chunks identical; 10 of 11 mutants caught. Workspace tests and clippy clean.

### Next 3 steps
1. Nether / End ticking suites (lava spread in the Nether, fire on netherrack, no weather in either).
2. The entity Random problem (an oracle agent making `Entity`'s `new Random()` deterministic) - then projectiles and mobs.
3. Players: chunk loading around a moving player, then the network protocol (offline mode).

## Session 25 — 2026-10-11: the Nether world, fortresses (D66, D67)

### What changed
- Fortress layout and blocks, Nether population, the Nether as a World (`ChunkSource::new_nether`). Suites
  `worldnether` (raw chunks + fortress layouts) and `worldnetherpop` (494 server-saved chunks).

### Verified
- 174 raw chunks, 8 + 300 fortress layouts, and 494 saved populated chunks identical; mutants 10/10 and 12/12 caught.
  Workspace tests (release) and clippy clean.

### Next 3 steps
1. The End (`TheEndChunkGenerator`, obsidian pillars; the crystals and the dragon are entities).
2. Nether ticking (lava spread, fire on netherrack, portals) with a Nether tick suite.
3. The entity Random problem (projectiles, mobs): an oracle agent that makes `Entity`'s `new Random()` deterministic.

## Session 24 — 2026-10-11: Nether raw generation (D65)

### What changed
- `mc_core::nether`: Nether terrain, surfaces and caves; `NetherProbe` and suite `worldnether`.

### Verified
- 174 raw Nether chunks identical (169 near spawn, 5 far); 10 of 10 mutants caught. Workspace tests pass.

### Next 3 steps
1. Fortress pieces and the fortress structure start.
2. Nether population and the Nether as a World (lighting without sky).
3. A whole-Nether comparison of saved chunks (server-generated around 0, 0).

## Session 23 — 2026-10-11: bone meal (D64)

### What changed
- `DyeItem.fertilize` for dispensers (saplings, mushrooms, stems, crops, cocoa, grass); `Item.random` pinned; per-tick
  per-area hashes in the circuits-style suites.

### Verified
- `worlddispensers` with 24 bone meal areas: 500 ticks and all chunks identical; 9 of 12 mutants caught. Workspace tests pass.

### Next 3 steps
1. Projectiles (arrows, snowballs, eggs) as entities, then their dispensing.
2. Brewing stands; interleave moving blocks into the block-entity list (D62).
3. Mobs (per-entity Random pinning, D49) - large.

## Session 22 — 2026-10-11: dispensers and droppers (D63)

### What changed
- Dispensers / droppers fire (default drop, TNT, flint and steel; droppers into inventories); their Randoms are pinned by
  the probe. Chest collision / ray shapes. Item pinning only replaces the constructor's velocity. New suite `worlddispensers`.

### Verified
- `worlddispensers`: 500 ticks, 658 dispensed items and all chunks identical; 9 of 11 mutants caught. All earlier suites
  unchanged with the refined pinning. Workspace tests pass.

### Next 3 steps
1. Projectile dispensing (arrows, snowballs, eggs) once projectiles exist; bone meal (plant growth with World.random).
2. Brewing stands; interleave moving blocks into the block-entity list (D62).
3. Mobs (per-entity Random pinning, D49) - large.

## Session 21 — 2026-10-11: hoppers (D62)

### What changed
- Hoppers (push / pull / item pickup, enable bit, collisions), container inventory operations, and the world's
  block-entity list in insertion order (furnaces and hoppers tick in it). New suite `worldhoppers`.

### Verified
- `worldhoppers`: 600 ticks, item entities and all chunks identical; 16 of 19 mutants caught (survivors in D62).
  `worldcircuits` / `worldfurnaces` recaptured with container contents in the hash, identical. Workspace tests pass.

### Next 3 steps
1. Brewing stands (the last ticking container) and dispensers / droppers firing (they need their unseeded Random pinned).
2. Interleave moving blocks into the block-entity list (D62).
3. Mobs (per-entity Random pinning, D49) - large.

## Session 20 — 2026-10-11: furnaces (D61)

### What changed
- Furnaces tick: fuel, smelting recipes, lit / unlit swap, comparator updates. New suite `worldfurnaces`.

### Verified
- `worldfurnaces`: 800 ticks and all chunks identical; 18 of 21 mutants caught (survivors in D61). Workspace tests pass.

### Next 3 steps
1. Hoppers (item transfer between containers and item entities; their block-entity tick is still refused).
2. A model of the world's block-entity list order (insertion order) so ticking order is exact (D61).
3. Mobs (needs per-entity Random pinning, D49) - large; see HANDOFF.

## Session 19 — 2026-10-11: comparators (D60)

### What changed
- `ComparatorBlock` and the analog signal sources; trapped chests and droppers; `worldcircuits` grew 48 comparator areas.

### Verified
- `worldcircuits`: 300 ticks and all chunks identical; 12 of 17 mutants caught (survivors in D60). Workspace tests pass.

### Next 3 steps
1. Hoppers (transfer logic, block entity ticking) and furnaces ticking: the comparator inputs exist, the machines do not.
2. Warm-up for `worldfalling*`, `worldtnt`, `worldplants`; the D50 / D58-D60 adversarial review.
3. Mobs: pin per-entity Randoms through the probe's listener like items (D49).

## Session 18 — 2026-10-11: shape oracle, redstone torches / repeater ticks, circuits oracle, warm-up (D58, D59)

### What changed
- D58: stairs ray tracing (8 octants, `ROTATIONS`, farthest hit), wall / cake / fence-gate shapes and collisions, redstone
  lamps, infested / cake / wall / lamp drop rules. `World::ray_trace` now returns the hit (`RayHit`: block, face, point).
- D58 direct oracle `worldshapes` (ShapeProbe, test `oracle_shapes`): 314 set-ups, 31,400 rays, 12,560 collision queries,
  628 leftover-bounds checks identical; every mutant of the new shape code is caught. It found three more gaps (fence
  gate ray shape, pane `getCollisionShape`, `PaneBlock.addCollisions` leftover bounds), fixed.
- D59: `RedstoneTorchBlock` (burn-out with `RECENT_TOGGLES`, signals, neighbour updates), `DiodeBlock.tick` for repeaters,
  `willTickThisTick`. Oracle `worldcircuits`: 60 random redstone areas + clock / burn-out / locked-repeater motifs, 300
  ticks identical, 20 torch burn-outs.
- Finding: generation leaves ~284k pending scheduled ticks (1000 run per tick). `worldcircuits`, `worldrails`,
  `worldpistons`, `worldfiretnt` now warm up (< 300 pending) first, with per-tick `warmstate` / `warmorder` records.

### Verified
- `cargo test --workspace` debug + release pass, clippy clean at 78db708. Mutation results are in D58 / D59.

### Not done / broken
- The D50 explosion reviewer never reported (usage limit; a second attempt died with a restart): still unreviewed.
- Comparators: investigated only, NO code written (see HANDOFF section 4, item 1, for the design notes).
- Surviving mutants in D59: torch burn-out 60-tick window boundary, east-attached torch side signal, the "behind"
  repeater priority.
- `worldfalling*`, `worldtnt`, `worldplants` still run under the scheduled-tick backlog (no warm-up yet).

### Next 3 steps
1. Comparators (`ComparatorBlock`, `updateNeighborComparators`, analog signal sources) with a `circuits` extension.
2. Warm-up for the remaining tick suites; kill the three surviving mutants with targeted motifs.
3. Run the unreviewed adversarial review of D50 and D58-D59.

## Session 18 — 2026-10-11: the sandbox build (D58)

### What changed
- The client runs the live world: block breaking / placing, a creative inventory, a ticking simulation (liquids, fire,
  TNT, pistons, rails, plants ...), on-demand chunk generation, entities as cubes, more block models, F7 showcase.
  `docs/SANDBOX.md`, `play-sandbox.bat`. mc-core only gained a dirty-block log (`World::dirty`) and two helpers.

### Verified
- Not differential-tested (it is a UI): checked by automated runs with screenshots (`MC_SANDBOX_DEMO`, `_TEST`,
  `_INVENTORY`; see SANDBOX.md): the showcase builds and runs (pistons extend, TNT burns and explodes, items drop),
  scripted place / light / break work with no refusals, saved worlds load into a live world, the inventory draws.
  Workspace tests (debug + release) and clippy unchanged.

### Next 3 steps
1. Save the sandbox's chunks back to the region files (`Chunk::write_nbt` already exists) so edits persist.
2. A player body with collision (`Entity.move` is ported) and survival-mode breaking, then mobs.
3. The remaining refusals the sandbox shows in practice (stairs ray tracing, hopper / comparator behaviour, drops).

## Session 17 — 2026-10-11: powered / activator / detector rails (D55)

### What changed
- Powered and activator rails (connected-rail power search), detector rails (no minecarts), rail dispatch for all four
  kinds; probe variant `rails`, suite `worldrails`; piston probe grew heavy-block pushes (kind 8).
- D56: drop rules for mineral / brick / quartz blocks and pane ray tracing; `worldfiretnt` recaptured with 48 sites.
- D57: block entities (chest, dispenser, furnace, spawner, moving block) are read from chunk NBT; found and fixed the dispenser's empty-CustomName rule.

### Verified
- `worldrails` identical every tick and in all 625 final chunks; `worldpistons` still identical; debug + release;
  clippy clean.

### Next 3 steps
1. Drop rules as panics appear; lightning striking entities; XP orbs.
2. Mob entities beyond population (pin their unseeded Randoms through the probe's listener).
3. A moving player (chunk loading/unloading), then the network protocol.

## Session 16 — 2026-10-11: pistons (D54)

### What changed
- Block events, piston base / head / moving block, `MovingBlockEntity` with the world's block-entity lists (moving blocks
  only), piston collision boxes, drops for the head and moving block; probe variant `pistons`, suite `worldpistons`.

### Verified
- `worldpistons` identical every tick (World.random, items, falling blocks, moving block entities) and in all 626 final
  chunks; 4 of 5 mutants caught; earlier suites unchanged; debug + release; clippy clean.

### Next 3 steps
1. Drop rules as panics appear; lightning striking entities; XP orbs; powered / detector rails.
2. Mob entities beyond population (pin their unseeded Randoms through the probe's listener).
3. A moving player (chunk loading/unloading), then the network protocol.

## Session 15 — 2026-10-11: fire burning TNT, ore drops (D52)

### What changed
- Committed the unfinished lightning slice (D51) after re-verifying it; fire primes TNT it burns; drop rules for ores,
  planks, sandstone, obsidian, mossy cobblestone; probe variant `firetnt`, suite `worldfiretnt`; HANDOFF refreshed.

### Verified
- `worldfiretnt` identical every tick (up to 19 primed TNT, 302 items at once) and in all final chunks; earlier suites
  unchanged; debug + release; clippy clean.

### Next 3 steps
1. Drop rules as panics appear; lightning striking entities; XP orbs.
2. Mob entities beyond population (pin their unseeded Randoms through the probe's listener).
3. A moving player (chunk loading/unloading), then the network protocol.

## Session 14 — 2026-10-11: ticking entities, Entity.move, falling blocks (D48)

### What changed
- `entity` module (Box, Entity.move state, FallingBlockEntity) and `world::entities` (tickEntities with the idle
  timeout, Entity.move, block collision boxes, falling-block ticks); carpet's callbacks and drop.
- Oracle: ticks option `entities` with falling-block targets; suites `worldfalling`, `worldfalling42`.

### Verified
- Both suites identical every tick (falling-block hash, item entities) and in all final chunks; mutants 12/15 caught
  (3 equivalent). Earlier suites unchanged; debug + release; clippy clean.

- Item entities (D49): drops are real entities; spawn randomness pinned by a world listener in the probe; chunk entity
  sections; identical every tick in both entity suites with targeted item set-ups; 21/24 mutants caught.

- Primed TNT and explosions (D50) with block ray tracing; suite `worldtnt` identical every tick.
- Lightning during thunder (D51); suite `worldthunder` identical (18 bolts over 18000 ticks).

### Next 3 steps
1. Lightning bolts ticking (striking entities) and fire igniting TNT.
2. Mob entities as data beyond population (their AI uses per-entity unseeded Randoms: pin like items).
3. A player that moves (chunk loading / unloading), then the network protocol.

## Session 13 — 2026-10-10: population animals, World.random after generation (D47)

### What changed
- `populate::spawn_animals` (`NaturalSpawner.populateChunk`) records the animals of new chunks; whole-world dumps now
  hold `worldrandom` and `worldentity` lines (`ServerProbe.generationState`).

### Verified
- Ten structure worlds (incl. new `worldseed4s` with mooshrooms): 1,460 animals and World.random after generation
  identical. The nine tick suites now start from that generated state (no reflection seeding; the LCG pinned in all)
  and stay identical every tick. Earlier suites unchanged; debug + release; clippy clean. Reviewer: no divergence; two
  probe issues fixed (dump only with structures, kept in ticks mode).

### Next 3 steps
1. Item / falling-block / primed-TNT entities with their ticks; lightning once entities tick.
2. A player that moves (chunk loading / unloading), then the network protocol.
3. Client: ported WorldRenderer / BlockRenderer, screenshot-diffed (replacing the D39 preview).

## Session 12 — 2026-10-10: saplings, stems, nether wart (D45); night and rain (D46)

### What changed
- Sapling growth through the ported tree features with notifying sets (`World::feature_notify`), stems with fruit,
  nether wart; their survival, neighbour checks and drops. `World.random` is an `Rc<JavaRandom>` (D45).
- Oracle: ServerProbe ticks option `plants`, suite `worldplants`; test `plants_match_oracle`.
- Night / rain variants of the player oracle (`worldnight`, `worldrain`); fixed the village siege's initial state
  (-1, D46), found by the night run.

### Verified
- `worldplants`: 12,000 ticks identical (World.random, LCG, weather, pending ticks, chunk order per tick) and all 625
  final chunks identical; mutation check 11/11 caught. All earlier suites unchanged; debug + release; clippy clean.
- `worldnight`, `worldrain`: 6000 ticks each identical per tick and in all final chunks; 4/4 mutants caught.

### Next 3 steps
1. Entities as data: population spawning (species via World.random, sheep colours), then item / falling-block /
   TNT entities with their ticks, so World.random after generation and the saves' Entities lists are reproducible.
2. Lightning (an entity) once entities exist; then thunder runs.
3. A player that moves (chunk loading / unloading), then the network protocol.

## Session 11 — 2026-10-10: fire, random ticks around a player (D43, D44)

### What changed
- Fire (`world::fire`), random ticks + light gaps + cave sound (`world::tick`, `world::random_ticks`), identity-hash
  tie breaks in `JavaHashMap`; ServerProbe ticks mode with `fire` / `player` options.

### Verified
- `worldfire` (1200 ticks), `worldplayer` (600), `worldplayer24` (6000): per tick World.random, LCG, ticking-chunk
  order, weather, pending ticks, and all final chunks identical. All earlier suites unchanged; debug + release; clippy.

### Next 3 steps
1. Saplings (tree growth through the ported tree features), stems, nether wart; night and rain runs of the player
   oracle (set the time / weather by reflection).
2. Entities as data (population spawning, item / falling-block / TNT entities) so World.random after generation and
   the saves' Entities lists can be reproduced.
3. A player that moves (chunk loading / unloading around it), then the network protocol.

## Session 10 — 2026-10-10: the server tick loop and World.random (D42)

### What changed
- `world::tick` (`ServerWorld.tick` without players), `world::drops` (`dropItems` draws), `World::random`,
  fizz draws, still-lava ticks, tripwire hook ticks; all breaking blocks drop through `break_block`.
- Oracle: `ServerProbe` ticks mode; suites `worldticks`, `worldticks53`, `worldticks3`; test `oracle_ticks`.

### Verified
- 400 / 600 / 24,100 server ticks identical after every tick (time, World.random, weather, darkness, pending ticks) and
  all saved chunks identical at the end; all earlier suites unchanged; debug + release; clippy clean. Reviewer: one real
  bug fixed (darkness in getActualLight), two gaps closed.

- Fire (D43): `world::fire`, still lava sets fire; suite `worldfire` (seed 3, 60 fires, 1200 ticks) identical.

### Next 3 steps
1. ~~Fire~~ (D43).
2. Entities as data: population spawning (species, sheep colours - the generation-time World.random), item and
   falling-block entities, so saves contain them and World.random after generation is reproducible.
3. Random ticks around a player (`tickChunks`, the LCG) with an oracle that places a fake player.

## Session 9 — 2026-10-10: villages (D41) - all overworld structures ported

### What changed
- `structure::village` (layout + 11 pieces, desert variants), `world::village_blocks` (doors, ladders, farmland,
  crop drops), furnace + `FurnaceBlockEntity`, crops' survival, `StructureStart.valid`. Client: worlds always generate
  with structures now (the fallback stays for not-ported behaviour such as piston movement).
- Oracle suites `worldseed3`, `worldseed60`, `worldseed36`, `worldseed138`.

### Verified
- Village layouts identical (`oracle_structures`); four village worlds byte-identical (`oracle_population`); earlier
  suites unchanged; workspace tests debug + release pass; clippy clean. Reviewer: no divergence.

### Next 3 steps
1. Block ticks and the server tick loop (random ticks, scheduled ticks over time, light-gap rechecks) with a new
   oracle that runs the original server for N ticks.
2. Make the client-created-world vanilla-load check an automated oracle test.
3. Entities as data (spawned mobs at population, villagers, witches, minecarts) so saves include them.

## Session 8 — 2026-10-10: temples and redstone placement (D40)

### What changed
- `structure::temple` (desert pyramid, jungle temple, witch hut), `world::redstone` (signals, wire, tripwire +
  hooks, piston check, repeater, lever, plates, flower pot, dispenser + its block entity, TNT check), wired into the
  block callbacks. Removed leftover DEBUG prints (478e0ba). Client: only villages make it fall back to no structures.
- Oracle: `FeatureProbe.temples` (60 temples), new suites `worldseed2`, `worldseed53`, `worldseed38`.

### Verified
- `worldfeatures`: 1,465 placements identical incl. 60 temples (20 witches placed); `oracle_population`: the three
  temple worlds byte-identical (625 chunks each); `oracle_structures`: temple layouts identical. Workspace tests debug +
  release pass; clippy clean. Reviewer: no divergence on the temple paths; fixed plate-on-nether-fence, blocked pistons,
  removal of wooden plates / powered repeaters, comments.

### Next 3 steps
1. Villages (structures part 3): the last structure; then every default world generates with structures.
2. Make the client-created-world vanilla-load check an automated oracle test.
3. Screenshot-diff harness for the menus.

## Session 7 — 2026-10-10: stronghold fix-up; client menus, world creation and a world preview

### What changed
- Stronghold slice (left mid-way by another agent) fixed and committed (d1a7960): the drop filter in
  `oracle_features` now counts only dungeon-loot item ids, shared with `FeatureProbe` (`CHEST_ONLY_LOOT`); op count
  and clippy fixed.
- `mc-core::level::NewLevel`: writes a new world's level.dat (WorldData.writeNbt order, default game rules).
  `Chunk::load_nbt_view_only` for viewers (entities / block entities dropped; never saved back).
- Client (D39): the full main menu - Singleplayer (world list, Create New World + More World Options, Rename,
  Delete, Re-Create), Multiplayer (servers.dat list, Add / Edit / Delete, Direct Connect), Options (Video,
  Controls with rebinding, Language, Multiplayer settings, Snooper; sliders), options.txt in vanilla format,
  the Game Menu. New modules: `screen`, `widgets` (text field, list), `options`, `options_screens`, `worlds`,
  `multiplayer`, `keys` (LWJGL codes), `time`, `world_load`, `render_world`, `game`.
- Create New World generates the spawn area with the ported server start-up on a background thread and saves a
  vanilla save; worlds (new or existing) open in a free-camera preview (WASD / Space / Shift / Ctrl, F3, Esc menu).
  Villages / temples: falls back to no structures (MapFeatures 0) with a note.
- `mc-client` flags for checks: `--gameDir DIR`, `--open singleplayer|multiplayer|options|video|controls|create|
  new:<seed>|play:<folder>` with `--screenshot out.png --frames N`.

### Verified
- `new_level_dat_matches_oracle`: level.dat bytes equal the original server's (minus LastPlayed) for the default
  and large-biomes worlds; spawn equals the golden spawn.
- A client-created world (seed 42) loaded in Mojang's original 1.6.4 server without regeneration; after its save
  all 625 chunks equal ours (blocks, data, light, biomes, height map, block entities, ticks) - scratch-script check.
- Client unit tests (options.txt round trip, Java float format, save-folder names, dates); clippy clean.
- Reviewer subagent: 9 differences found; 7 fixed (Re-Create generator / superflat options, wheel draining,
  options.txt charset, language fallback, U+007F, mouse buttons 4-5, key repeat), 2 accepted and recorded in D39.
- Menus and the world view checked by screenshot (no differential test yet: the GUI and the world view are
  previews, see FIDELITY).

### Broken / not done
- World view: not the vanilla renderer (no smooth lighting, entities, sky objects, clouds, block shapes beyond
  cubes / crosses); no player; nothing ticks; saves are opened read-only.
- Not ported: sounds, server ping / LAN / connect, resource packs, superflat, achievements, stats, Open to LAN.

### Next 3 steps
1. Villages and temples (structures part 2) so every world generates with structures.
2. Screenshot-diff harness against the original client for the title and option screens (pin the unseeded parts).
3. Make the vanilla-load check of a client-created world an automated oracle test.

## Session 6 — 2026-10-10: trees part B (big oak, giant jungle tree, huge mushrooms)

### What changed
- `mc-core::tree`: `LargeOakTreeFeature` (stateful, D31: per-biome persistent `height`, `prepare`),
  `GiantTreeFeature`, `HugeMushroomFeature`. `world.rs` guard lists: saplings, mycelium, huge-mushroom blocks,
  cocoa removal (all verified no-op callbacks).
- `FeatureProbe.treesPartB` (suite `worldfeatures`): 216 more placements on the original server. The earlier
  5,669 golden records are byte-identical to the previous capture; the capture is deterministic.

### Verified
- 831 placements + 270 scheduleTick calls identical (blocks, metadata, light, heights, ticks after each), plus
  the big-oak instance height after each of 103 big oaks (11 distinct heights, lowered heights included).
  Debug and release; clippy clean. Mutation check: 17/18 injected bugs caught (missed: platform `sin` for
  fdlibm, the accepted D29 deviation).
- Review: no divergence. Its coverage gaps are closed: the `Random` state after every placement is now recorded
  and compared for all 879 placements (catches extra/missing draws), plus 48 boundary cases (big-oak trunk
  obstacle at y+5 / y+6, giant-tree and huge-mushroom clearance radii). The five mutants that had survived are
  now caught.

- Review follow-up (commit 223099a): the `Random` state after every placement is verified; tree clearance
  boundaries added.
- Lakes (D32): `LakeFeature`, `World::{get_biome, can_freeze, get_precipitation_height}`, still-liquid `onAdded`
  (lava hardening guarded). 108 lakes identical; the freezing pass turns out to be nearly dead code in vanilla.

- Lakes review: no divergence; its gaps closed below (lake count corrected: 114, now 120).
- Neighbour updates + liquids (D33): `updateNeighbors` / `neighborChanged` (flag 1 no longer refused), immediate
  ticks, still/flowing water and lava incl. hardening, `FallingBlock.tryFall`, liquid falls and pockets. 1,091
  placements identical; vanilla's shared `spread` array across recursive ticks reproduced and proven by mutation.

- Liquids review: no divergence. Follow-up: infinite water's source-below rule, `tryFall` at y 0, and the
  harness records the server's other loaded chunks (`World::assume_loaded`) so loaded-area checks agree.
- Dungeons + block entities + items/loot (D34): new `items` suite (registries, 400 loot chests byte for byte),
  chest / mob spawner block entities in the chunk's Java-ordered map, chest callbacks, `DungeonFeature`. 1,323
  placements identical; 83 block entities compared as NBT.

- Snow and ice pass (D35): 24 passes identical.
- Dungeons review: no divergence. Follow-up: dropped chest loot recorded and compared, block-entity map order
  compared (unsorted dump), `getBlockEntity` before removal.

- **Population + server start-up (D36): four whole worlds without structures, 2,680 chunks byte-identical.**

- **Client preview (D37):** `mc-client.exe` shows the 1.6.4 title screen (panorama, logo, splash, buttons, font)
  from the user's client.jar; the launcher's "Rust port" build starts it. Unverified: screenshot diffs planned.

- **Structures part 1 (D38):** framework + mineshafts + rails/torches/signals. Layout oracle (69 mineshafts
  identical), post-processing probe, and **the default worlds with structures (`worlddefault`, `worldlarge`) are
  byte-identical**.

### Next 3 steps
1. Strongholds, villages, temples (layouts are ready in the golden data), then redstone (jungle temples need wire,
   tripwire, pistons, dispensers).
   Client: screenshot-diff harness against the original title screen, then the options / world list screens.
2. Population driver (`populateChunk`, decorator order, per-biome big-oak instances) + chunk provider.
3. Whole-world acceptance against `worlddefault` / `worldlarge`.

## Session 5 — 2026-10-10: world core + light engine

### What changed
- `mc-core::world`: World block access, `setBlockWithMetadata` (`setBlockWithMetadataAt`, `updateHeightMap`,
  `onHeightMapChanged`) and the light engine (`checkLight`, `findLight`, `updateLight`), ported statement by
  statement (D26). Block callbacks, block entities, neighbour updates and loading unloaded chunks are guarded
  (they panic) until ported.
- `LightProbe` (suite `worldlight`) scripts the original's live `ServerWorld` after spawn generation.

### Verified
- 1,159 edits: 859 deep inside the loaded area (incl. a 15x15 roof added and removed, and y 255 / the
  height `& 0xFF` path) and 300 at its edge. Height maps, blocks, metadata, block light and sky light of the
  25 surrounding chunks are identical after every edit, and the 40 final chunks are byte-identical. Debug
  and release; clippy clean.
- Review: no divergence. It confirmed by mutation testing that the test catches injected bugs. Its coverage
  gap (unloaded-area edges) is closed; the remaining gaps are listed in D26.

- Scheduled ticks + population part 1 (D27): `VeinFeature`, `BlockPatchFeature`, `ClayPatchFeature`,
  `FallingBlock.onAdded`. `FeatureProbe` (`worldfeatures`): 160 placements and 150 direct `scheduleTick`
  calls with identical blocks, light and pending ticks after each. The review found no divergence; its test
  gaps (world time 0, priorities, dedup) are closed.

- Plant features + `LeavesBlock.onRemoved`, `setBlockMetadata`, `getActualLight`, `hasSolidTop` (D27):
  425 placements and 150 tick calls identical. Review: no porting bugs; coverage gaps closed (leaves next
  to unflagged leaves, cave mushrooms), each confirmed by mutation testing.

- Trees part A (D27): oak, small jungle (vines, cocoa), birch, spruce, pine, swamp, jungle bush,
  `LogBlock.onRemoved`. 190 trees identical. `StrictMath.sin/cos` ported (D29).
- **Oracle now runs Mojang's original jars (D30).** The review found that the named jar's restored metadata
  changes reflection-dependent JVM behaviour (`HashMap` tree-bin lookup of `ScheduledTick`). A "duplicate
  tick" I had attributed to vanilla was such an artifact (D28, corrected). All 25 suites were recaptured
  from the original jars; all Rust tests pass.

### Next 3 steps
1. Trees part B: big oak (`LargeOakTreeFeature`, with its per-biome persistent `height` and fdlibm trig),
   giant jungle tree, huge mushrooms.
2. Lakes, liquid falls (`doTicksImmediately`, liquid ticks), dungeons (spawner and chest block entities,
   loot), snow and ice.
3. `populateChunk` + the decorator order, then whole-world acceptance against `worlddefault` / `worldlarge`.

## Session 4 — 2026-10-09: Ender Dragon decompile fix (FIELDREF gate) + biome layers

### What changed
- Reference build: the user found the recompiled client crashing on the Ender Dragon. Cause and fix in D21
  (shadowed fields -> `super.model`; constant inlining in PotionHelper / Long2ObjectHashMap). BytecodeDiff now
  gates field-resolution differences (`FIELDREF`).
- `mc-core::biome_layer`: the whole 1.6.4 biome layer stack (Layer LCG, `Layer.init` for default / largeBiomes /
  default_1_1, Island, Fuzzy/Normal zoom, AddIsland, AddSnowy, AddMushroom, RiverInit, River, Smooth, BiomeInit,
  RegionHills, Shore, HumidLakes, OceanRiverMixer, Voronoi). Object sharing replaced by identical copies (D22).
- Oracle suites `layers` (full id arrays) and `layerhash` (hash + histogram of large areas, stale IntCache).

### Verified
- `layers` 210/210 areas (76,051 ids), `layerhash` 1,080/1,080 areas (17,728,994 ids; every id the overworld can
  produce occurs, incl. FROZEN_OCEAN and TAIGA_HILLS), coordinates up to +-30,000,000. Debug and release; clippy
  clean; whole workspace tests pass (debug + release).
- Adversarial review: no fidelity deviation found for vanilla-reachable inputs. Fixed: int wrapping at extreme
  coordinates (new regression test), panic-safe layer state, a wrong comment in the probe. Documented the
  vanilla IntCache cross-thread race as an accepted deviation (D22).

- Second slice: `mc-core::{biome, biome_source, overworld}`. Biome table, `BiomeSource`, and overworld raw
  chunk generation (`buildTerrain`, `generateHeightMap`, `buildSurfaces`, caves, ravines). New `TerrainProbe`
  (suites `biomesrc`, `terrain`, `terrainbiomes`) runs the real generator on a constructor-less World (D23)
  and proves its staged replay equal to the game's `getChunk`.
- Verified: biome table 23/23, BiomeSource 1,344/1,344 records (incl. `findBiome` Random consumption);
  terrain 210/210 chunks, identical after every stage (terrain, surface, caves, ravines), plus 63 full block
  arrays; 183/183 chunks centred on every overworld biome. Covers negative and far coordinates (+-1.87M
  chunks), lava, rooms, ravines, sandstone, ice. Debug and release; clippy clean. The review found no
  deviation (extreme coordinates checked for panics); the structure side effect on `World.random` is noted
  in D23.

- Third slice: `mc-core::{block, block_table, chunk}`.
  - The block registry is generated from the original (`blocks` suite, `tools/scripts/gen_block_table.py`, D24):
    163 blocks x 40 properties, 33 materials and all 4,096 static-array slots identical.
  - Chunk sections, `populateHeightMap` and Anvil chunk NBT (`chunknbt` suite, `ChunkProbe`): 24 generated
    chunk states identical (height map, lowest height, counters, sky light), 24 chunks saved byte-identical
    (incl. scheduled ticks and their margin), 264 loads of intact and damaged data with the same result and
    exceptions (incl. worlds without sky light and partial tick loading).
  - The review found no bug in tested behaviour. Gaps it raised are now covered or gated: chunks with entities
    are refused until entities are ported, ticks read before a failure are kept, and out-of-range block ids
    fail like Java.

- Whole-world oracle (D25): the original dedicated server generates and populates its spawn area in-process
  (`worlddefault`, `worldlarge`; deterministic, entities masked). The biome arrays of all 1,253 saved chunks
  already match.



## Session 3 — 2026-10-09: save formats (NBT, compression, region files) + launcher world/NBT import

### What changed
- Oracle suites `nbt`, `nbtorder`, `compress`, `region` (oracle/java/src/oracle/NbtProbe.java). oracle.py now
  replaces only the suites it captures and checks determinism per suite (fixed: subset runs wiped other files).
- `mc-jvm`: `JString` (UTF-16 Java strings, modified UTF-8), `io` (DataInput/DataOutput with Java errors),
  `JavaHashMap` (exact JDK 8 order incl. red-black tree bins, D17).
- `mc-core`: `nbt`, `compression` (C zlib, byte-identical), `region` (RegionFile with its bugs) — D18.
- Launcher: tabs Play / Worlds / NBT viewer. Import a world from a folder or zip with a 1.6.4 compatibility
  report, into single-player saves or the local server (sets level-name); import player data; view NBT/region
  files (D19). Sources are never modified.

### Verified
- Differential: HashMap order 490/490 + 800,000 fuzz ops, NBT 643 round trips + 26 exact exceptions + 600 copies,
  compression 166/166 byte-identical, lazy stream reads 572/572, region 13 sessions byte-identical. Debug and
  release; clippy clean.
- Launcher: 11 tests incl. a real world written by the original server (625 chunks read, 0 problems), zip import,
  zip-slip/unsafe-name refusal, never-overwrite, padding-bug and crash detection, damaged-data semantics (lazy
  reads, regenerated chunks, level.dat_old fallback), player-data validation. GUI opens.
- Adversarial review of the slice fixed: a zip-slip hole (D20), eager decompression (now lazy like the game, new
  `streamread` suite), GZIP trailer/FDICT edge cases, OOM semantics, misleading report text (D19), symlink loops,
  case collisions, partial imports, region NPE/IllegalArgument paths; added the `hmfuzz` suite.

### Next 3 steps
1. Chunk NBT <-> chunk data (`AnvilChunkStorage`: sections, block IDs + add/metadata nibbles, light, height map,
   entities/tile entities as NBT) with an oracle suite of chunks saved by the original.
2. Biome layers (`world/biome/layer`), golden biome arrays per seed/area.
3. Overworld terrain shape + surface, golden chunk block arrays per seed and position.


## Session 2 — 2026-10-09: Gate R → Rust; oracle harness; first port slice; launcher

### What changed
- The human verified the `named` build plays exactly like the original and chose Rust (DECISIONS D13).
- Project-local Rust 1.99 in `tools/rust` (`--no-modify-path`); `tools/env.sh` / `tools/env.ps1` set up a shell.
- **Oracle harness (Phase 1 start):** `oracle/java/src/oracle/Probe.java` + `tools/scripts/oracle.py`. Suites
  `random`, `math`, `sine`, `noise`; every capture runs twice and must be byte-identical (it is).
- **Rust workspace:** `mc-jvm`, `mc-core`, `mc-golden`, `launcher`.
- **First port slice, bit-identical to the original** (FIDELITY.md table): Random, StrictMath.log, MathHelper,
  sine table, ImprovedNoise, PerlinNoise. ImprovedNoise was a "flow-only" (unproven) method in the decompiled
  reference; the oracle now proves the port.
- The oracle caught a real Java/Rust difference: NaN bit patterns of float `%` (D15).
- **Launcher:** `target/release/mc-launcher.exe` (D14). Tested: GUI opens; live test starts the named server
  through the launcher code, waits for "Done", sends `stop`, verifies clean shutdown.

### Verified
- `cargo test --workspace` and `cargo test --workspace --release`: all differential tests pass.
- `cargo clippy --workspace --all-targets`: 0 warnings.
- `cargo test -p launcher -- --include-ignored`: 2/2 (rules, live server start/stop).
- Adversarial review of the slice: fixed `strict_math::log` NaN bits for negative inputs (new `strictlog` suite,
  100,021 cases), added the reviewer's edge cases as permanent golden data, pinned the sine table by hash,
  accepted NaN-sign deviation for inf/NaN noise inputs (D16), corrected D15.

### Next 3 steps
1. NBT reader/writer + region (Anvil) IO in Rust; oracle suite = NBT/region files written by the original
   (round-trip byte-identical).
2. Biome layers (`world/biome/layer`, 16 classes) → oracle suite of biome arrays per seed/area, both world types.
3. Overworld terrain (`OverworldChunkGenerator` shape + surface, no carvers/structures yet) → oracle suite of
   raw chunk block arrays per seed and chunk position.


## Session 1 — 2026-10-09: Phase 0 (environment + reference build)

### Status: Phase 0 acceptance criteria met
"Deobfuscated reference compiles, launches client and dedicated server, and the stock client joins it."

### What changed
- Toolchain: project-local **Azul Zulu 8.0.504** in `tools/jdk/zulu8` (the user had installed Zulu 25; it is
  used only for build tools). Git repo initialised; `.gitignore` keeps all Mojang-derived material out.
- **RetroMCP does not support 1.6.4** (newest: 1.5.2). Replaced by our own pipeline,
  `tools/scripts/setup_reference.py` (Ornithe feather/raven/sparrow/nests + tiny-remapper + Vineflower). See
  DECISIONS D1–D9.
- `tools/bytecode-tools/`: `AccessWidener` (restores single-package linkage, D5) and `BytecodeDiff`
  (method-by-method fidelity report).
- `tools/scripts/run_reference.py`: runs client/server as `original`, `named` or `recompiled`; servers are forced
  to `online-mode=false`.
- `tools/dev/`: `bisect_gl.py` (finds which recompiled class causes a symptom by mixing builds) and
  `solve_narrow.py` (per-variable byte/int solver).
- 231 client / 156 server source patches in gitignored `vendor-private/patches/` (D7).
- `verify` is a default stage and gates against an accepted baseline (`vendor-private/verify-baseline/`, D12.4).
- `CLAUDE.md` moved to repo root; Commands section filled in.

### Verified (with output, see `reference/verify/`)
- Remap round-trip vs Mojang jars: client 13,264 / server 36,128 methods **identical**.
- Access widening changes nothing but access flags (same counts, identical).
- Clean rebuild from pristine decompile + patches reproduces the hand-fixed sources byte-for-byte; 0 javac errors.
- Recompiled vs original (net/minecraft): client **10,562 identical**, 1,927 flow-only, 347 ops diffs of 12,836;
  server **7,393 identical**, 1,313 flow-only, 164 ops diffs of 8,870. Bridges: 0 missing / 0 extra.
- Live oracle tests (local, offline mode):
  - original client → recompiled server: joins, 30 s, no errors;
  - named client → recompiled server: joins, 0 GL errors (same as original);
  - recompiled client → recompiled server: 60 s in-world with mobs, 0 GL errors, 0 crashes (re-run on the final
    build after the review fixes: 30 s, clean).
- Real bugs found and fixed: byte-wrapping display-list IDs (`GL ERROR 1281`, D10); byte-typed locals in
  structure generation and anvil cost (D10); a boxing change introduced by my own widening pass (server crash,
  D11); dropped bridges making cave spiders render as normal spiders, and shadowed anvil coordinates (both found by
  the adversarial reviewer, D12). None of the last two would have been caught by the original `verify`.

### Known broken / not yet verified
- **347 + 164 "ops" diffs** remain unreviewed (`reference/verify/*-recompiled.txt`). Known benign categories:
  receiver static type (`LivingEntity.x` vs `Entity.x`, `List.add` vs `ArrayList.add`), javac 8 `getClass()` null
  checks, `(byte)(flag?1:0)`, compound-assignment `DUP` patterns. Not every entry is classified.
- **1,927 + 1,313 "flow-only" diffs** are not proven equivalent; neither bucket detects swapped variables,
  reordered calls or inverted branches (D9 correction). Only Phase 1 oracle tests can establish them.
- Not yet in `verify` (reviewer suggestions): flat-vs-nested check for the nester step (it also adds an empty
  `FireworksParticles` outer class), the override-relation and member-resolution checks, hard-coded SHA-256s
  for Maven tools, pinning the tool JVM for reproducible Vineflower output.
- A few anonymous classes are still mis-paired by `BytecodeDiff` (e.g. some `Bootstrap$N` dispenser behaviours,
  `Minecraft$N` crash-report callables), inflating ops counts. Anvil breakage is fixed but not yet exercised in a
  live test.
- Skin downloads fail (`skins.minecraft.net` no longer resolves) — also true for the original client.
- Open question for the human (D7): may the source patches be committed to this private repo?

### Next 3 steps
1. **Phase 1 oracle harness (`oracle/`)**: headless driver for the ORIGINAL server jar (fixed seed, scripted
   commands via stdin, controlled tick count) that dumps chunk/region bytes and level.dat; run the same scenario
   against `named` and `recompiled` and diff. Start with world generation for a few seeds (it exercises the
   structure code touched by D10).
2. Triage the ops-diff list: script-classify the known benign categories, then hand-review what is left,
   prioritising world gen, entity AI, redstone/fluids, networking.
3. Decide with the human: patch storage (D7), and whether the bisect/oracle client tests should run windowed
   (they currently open game windows on the desktop).
