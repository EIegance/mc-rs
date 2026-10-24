## D-pending: interaction audit (left/right clicks: held item x target x state, original client vs Rust client, packets and server state)

**STATUS: work in progress (paused 2026-10-24 for budget). The matrix runs are not all verified; see "Open".**

**Method.** `tools/scripts/check_interact_audit.py` (GPU job, PC) = the P8-6b harness (`check_p8_6b_useon.py`: both clients on their own integrated
server, same saved world, same scripted look/keys/buttons, one trace line per tick) over 430 cases (`tools/screens/interact_cases.py`, world
`interact` / `interact_creative` built by `build_world.py`, one spot per case; append new cases at the END, the spots are numbered by position).
Added to the P8-6b comparison: (1) the PACKETS the client sends (original: `SceneShot` `simpkt=1` wraps the client's `Connection` in a proxy and
logs `Packet.write` bytes + the exact cursor bits of a use packet; port: `MC_TRACE_PKT=1` in `net_client/conn.rs`), compared per tick group,
movement/steer/sneak packets (10-13, 19, 27) left out, entity ids masked; (2) the integrated SERVER's state (`simsrv` / `MC_TRACE_SRV`
in `mc-server/integrated.rs`: watched cells, inventory, food, entities that appeared near the spot); (3) sneaking, held use button, left button
(`simattack`), container windows closed by the escape key (`simesc`), `simscreens=1` (screens open in the live ticks), `spawn=` (the world spawn is
the spot: a far `/tp` made the original's entity tracker send no mob), SceneShot no longer removes the entities the server tells about (`simpkt`).
Matrix: 50 empty-hand block uses, 17 + 9 + 6 placements, 69 floor/face placements, 103 tool/item-on-block cases, 26 dig cases, 76 right-click
entity cases, 17 left-click entity cases, reach, creative/sneak variants.

**Fixed (each verified by the harness against the original):**
1. Client `Block.use` for the blocks with no `isMultiplayer` guard was not run: a wooden door, trap door, fence gate, button, repeater, comparator,
   cake and flower pot showed the server's answer 2-3 ticks late (vanilla flips them the tick of the click). New `World::client_block_use`
   (`mining.rs`), called before the packet; test `crates/mc-core/tests/client_block_use.rs`.
2. The packet carries the stack AFTER the client's own `use` (`player.inventory.getSelectedItem()`): a flower pot's plant (one less), flint and
   steel on TNT (damage 1, block removed at once, the hand does not dip: `Hand::adopt_in_place`).
3. Brewing stand pick shape: `resetShape()` ends both the renderer and `addCollisions`, so the clickable stand is the 0.125-high base plate
   (the ray passes over it; the port clicked the full cube). `renderer_shapes` in `game/remote.rs` (collision shape of the stand is still the cube: leftover).
4. `Minecraft.attackCooldown`: a left click that hits nothing (survival) blocks clicks and digging for 10 ticks while the button is held; not held
   resets it (`dig_air_then_block`: UNVERIFIED, run was interrupted).

**Harness findings that are NOT bugs:** the Rust integrated server answers 1-3 ticks after the original's (two ports in parallel make it worse:
re-run failures with `--pj 1`); drops that fly to random places (record from a jukebox, wool from shears) and are picked up; the original dies when a
sign editor / book screen opens in the harness (`screens=False` cases compare without packets); the original's `/tp` entity tracker quirk.

**Open (paused):** the full 430-case pass with the final harness (`full2`) was interrupted; the earlier pass had 0 differences left in the
`face_` placement group, `hand_` group (except bed at night: server-latency, known), and these still to re-run: `tool_*` (bucket flow timing,
bonemeal, hoe), `dig_*` (needs the swing alignment fix in `compare_all`, done), `rent_*` / `lent_*` (entities now visible in the original, first
results: cow, villager, wheat identical), minecart/boat riding (server latency), shears (drops). Leftovers not started: adventure mode on the client
(`startMiningBlock`/`finishMiningBlock` ignore `canMineBlock`), `attackCooldown = 10000` while a screen is open, `tp`-induced mob invisibility
(the port's tracker shows the mobs after a far teleport, the original's does not), brewing stand collision boxes.

## Resume state (2026-10-24 restart)
- Done and committed: harness (`check_interact_audit.py`, 430 cases, packets + server state), client `Block.use` prediction, brewing pick, attackCooldown, flint/TNT before the packet, hand `adopt_in_place` after mining/bow, horse `interactMob` answer (predict.rs), held-left-button ignores a block behind a mob. Last full pass (`full4`, scratchpad log): 50 non-`ents` fails, most = mob wander / server latency / drops; unverified after the last edits: `lent_*` hold, `dig_*` handh, horse/mooshroom answers.
- Open finding: in the Rust server the spot's own mob is sometimes missing at the start (`rent_cow_food`: id 179 absent from the `[psrv-ents]` list, neighbours present) - find why (chunk entity load?) before trusting `rent_*` misses; debug line `[psrv-ents]` is in `mc-server/integrated.rs` (remove or keep, env `MC_TRACE_SRV` only).
- Next: `export IAUD_RUN=<scratch>/iaud; MC_NO_FOCUS=1 python -I tools/scripts/check_interact_audit.py -j 1 --pj 1 --match rent_,lent_,dig_,tool_ > log` (goldens in oracle/golden-overlay/screens/iaud_*; fresh), triage with `--show NAME`; then `python -I tools/scripts/preland.py` (the client test `flint_and_steel_on_tnt_wears...` was updated for `client_block_use`, not re-run; run tests on `--vm oracle`, AWS is full), then finish this entry.
- VM dirs: AWS `~/mcwt/*agent-a5093b8496fbd24ee*` deleted; preland's last run left `target-s-agent-a5093b8496fbd24ee` on AWS - delete again (`python -I <scratch>/rmvm.py aws`) after any further run; Oracle: none yet.
