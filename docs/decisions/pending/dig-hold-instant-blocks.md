## D-pending: held left button works on the tick's own pick (instant blocks: one per tick, the click's tick included)

**Playtest (user, 2026-10-21)**: blocks with an instant break time (tall grass, flowers, crops, saplings, torches) went in bulk from one click.

**Finding**: the original has no cooldown for them either. `startMiningBlock` of a block with speed >= 1 breaks it and sets no `miningCooldown`
(only a finished progress dig and the creative path set 5), and `isMiningBlock` stays false, so a held button breaks the crosshair's block every tick
(20 per second along the line of sight). What the port did more: in the tick of the click it broke TWO blocks. `Minecraft.handleMouseDown` follows
`handleMouseClick` in the same `runTick` and reads the same `crosshairTarget` (picked at the START of the tick, `gameRenderer.pick(1.0F)`): the block the
click broke is air by now, and `tickBlockMining` -> `startMiningBlock` starts "mining" that air. The port's tick re-ray-traced after the click (and after the
body's move) and held on the next block. A tap that spans 2 ticks gave 3 blocks instead of 2; a hold got one block ahead of the original.

**Fix** (`game/remote.rs` `tick_remote`, `game.rs` `tick_pick`): the tick-start pick (`pick_for_clicks` / `pick_effect_at_tick_start`) is kept as `tick_pick`;
the held button (`tickBlockMining`, swing, hit particles, or `stopMiningBlock`) runs FIRST in `tick_remote` (before the connection and the body's update, as
`handleMouseDown` precedes `world.tickEntities`), on `tick_pick`, after the slot update (`ClientPlayerInteractionManager.tick`). The use button keeps its
mid-tick `target` (P7-2 is tuned to it). Side effect that is also vanilla: the mining speed now reads the body (on ground, in water) as the tick began.

**Evidence**: `tools/scripts/check_dig_hold.py` (new; SceneShot `simattack=<tick>:<hold>,<click>`, port `act:.../lmb=<hold>,<click>`, the click queued as a
window input; worlds `dighold` / `dighold_creative`: a ledge of grass with rows of tall grass, dandelions and torches level with the eye): 24 cases (tap,
3-tick press, 12-tick hold, 5 clicks, hold without click; survival and creative) compare the watched cells and the arm swing tick for tick:
before the fix `grass_tap3` original `0011100` blocks per tick, port `0021100`; after: 24 of 24 identical. Unit test
`instant_blocks_go_one_per_tick_while_the_button_is_held`. P8-6 cases (around, selfplace, edge_e30, edge_e31j, pillar10) stay identical.

**Alternatives**: giving instant breaks a cooldown (not vanilla; the original breaks them at tick rate); keeping the hold after the body's tick and only
swapping the target (left the arm swing one tick late against the original).
