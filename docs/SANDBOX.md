# The sandbox build (hands-on testing) - LEGACY, behind `--sandbox`

> **Since integrated-server slice 1.6 single player is the integrated server** (`Minecraft.startGame`: the client starts an `IntegratedServer`
> thread and plays through the in-memory `LocalConnection`, the same packets and rules as a dedicated server; docs/decisions/pending/
> integrated-server-spec.md). Singleplayer -> world list -> play / create goes through it by default: saving, commands, the pause menu,
> Open to LAN and the deaths are the server's. **This page describes the old sandbox**, which stays for one release behind `--sandbox`
> (and is implied by any `MC_SANDBOX_*` demo mode and by `--gui <container>`, which build their scenes in the sandbox's own world) and is
> deleted in slice 7. Its keys that vanilla does not have (F4, P, Ctrl sprint) and everything below about the sandbox's own world, body
> and demo modes apply to `--sandbox` only. The scripted checks that used it (`check_d210.py`, `check_interactions.py`,
> `check_remesh.py`, `check_anim.py`, `check_tnt_crater.py`, `check_tp_far.py`) run on the integrated server by default and keep their
> sandbox variants under `--sandbox`. The test knobs of the integrated path (not vanilla): `MC_STDIN_CHAT=1` (stdin lines are chat
> lines), `MC_INTEGRATED_VIEW=N` (view distance), `MC_REMOTE_PLAY=d210:...` (scripted checks of a server game), `MC_AUTO_RESPAWN=1`,
> `--do @FILE` (the steps in a file) and `--open new:SEED[:cheats]`.

A playable-ish build of the Rust client for trying what the port implements: walk around a **live, ticking** world
with a player body (vanilla physics: collision, gravity, sprint, sneak, swimming, ladders, creative flight), break
blocks (in survival with real mining times, drops and tool wear), place blocks, pick blocks from a creative
inventory, open crafting tables, chests, furnaces, dispensers, droppers and hoppers, light TNT, flip levers, pour
water and lava. The body cannot be hurt yet, and there is no health, hunger or saving. It is a
testing tool, not a port of the vanilla UI (see D58b in `docs/DECISIONS.md`).

## Run it

1. Build once (Git Bash: `. tools/env.sh`, PowerShell: `. .\tools\env.ps1`):
   `cargo build --release -p client`
2. Double-click `play-sandbox.bat` in the repo root, or run
   `target\release\mc-client.exe --jar vendor-private\1.6.4\client.jar --gameDir run\sandbox`
   (the jar is your own legally obtained 1.6.4 client; it is never committed).
3. Singleplayer -> Create New World (any seed; "Generate structures" works) or open a saved world. A new world
   takes ~10 s to generate and populate. Worlds created here are vanilla saves, and **the sandbox saves them** (D233): on
   "Save and Quit to Title", when the window is closed and every two minutes of play, every loaded chunk of the Overworld,
   the Nether (`DIM-1`) and the End (`DIM1`) with its entities goes back to its region file, and level.dat gets the time,
   weather, game rules and the player (position, dimension, inventory, health, food, experience, abilities); opening the world
   puts you back there. Not saved: village, scoreboard and map data files (they stay as the save has them); a rider's vehicle
   is saved without the rider; `MC_NO_SAVE=1` turns saving off (screenshots, tests).

## Controls

| Input | Action |
|---|---|
| W A S D | walk (collision, gravity, swimming, ladders) |
| Space | jump; in creative, double-tap Space toggles flight (Space up, Shift down while flying) |
| Shift | sneak: stops at the edges of blocks |
| Ctrl, or double-tap W | sprint (Ctrl is a non-vanilla extension of the sandbox, and does nothing on a server; 1.6.4 sprints by double-tapping forward) |
| Left click (hold) | mine the targeted block (see Mining below) |
| Right click | use the targeted block if it has a use (a lever flips, flint and steel lights TNT or makes fire, a crafting table / chest / furnace / dispenser / dropper / hopper opens its screen, unless sneaking with an item in hand); otherwise place the selected block / item: buckets pour water / lava |
| E | inventory: creative inventory in creative mode (click an icon = into the selected slot, 1-9 = into that slot, wheel / arrows = page, right-click a hotbar slot clears it), survival inventory otherwise. E or Esc closes an open screen |
| 1-9, mouse wheel | select the hotbar slot |
| F4 | sandbox only (not vanilla; nothing on a server): switch creative / survival (creative: instant breaking, flight; survival: mining, drops, reach 4.5) |
| P | pause / resume the simulation |
| F3 | vanilla's debug screen (GameGui.renderDebugInfo, D212): version, fps and chunk updates, render counts, entities, particles, position, the light and biome at the feet, memory |
| F6 | the diagnostics overlay (not vanilla, off by default; see below) |
| Esc | game menu |

The hotbar starts with TNT, a piston, a sticky piston, a redstone block, flint and steel, a water bucket, a lava
bucket, sand and stone.

## Mining

Survival (F4 off creative): hold the left button on a block and the crack overlay grows until it breaks. The break
time follows the vanilla tool speed: stone takes ~150 ticks (7.5 s) by hand, ~23 ticks with a wooden pickaxe and
~8 ticks with an iron pickaxe. Drops appear as item entities that you walk over to pick up into the hotbar; the
held tool loses durability with each break. Reach is 4.5 blocks.

Creative: a break is instant when the button goes down, then one more every 6 ticks while held, with no drops. A
sword in hand does not break blocks. Reach is 5.0 blocks.

## What is live

The world is the ported server world (`mc_core::world::World`), ticked 20 times a second with the player body as the
"player" for random ticks, so the verified behaviours run on what you build: liquid flow, falling sand and gravel,
fire (spread, burning TNT), primed TNT and explosions (with drops as item entities), pistons and sticky pistons
(redstone block, lever, torch power), powered / activator / detector rails, redstone wire and repeaters, plants and
saplings growing, snow and ice, weather. Chunks around you are generated on demand (population included).

`MC_SANDBOX_DEMO=1` at start builds a showcase (the F7 key is gone, D22x): a sticky piston next to a redstone block pushing a stone, a TNT stack beside a
fire, water and lava on ledges, sand above a gap, powered rails with a redstone block, and a lever with a second piston.

Container screens (D129): a crafting table, chest (single or double), furnace, dispenser, dropper and hopper open
from a right click and act on the world's own contents, so a furnace burns and a hopper moves items while the screen
is open. Escape or E closes them.

## What it cannot do (yet)

- **Anything not ported panics inside the port.** The sandbox catches it, shows `Not ported: ...` above the hotbar
  and carries on; the world may then be half-updated. After five failures in a row the simulation pauses (P resumes).
  Examples: ray tracing through stairs in an explosion, an unported block's drops, comparators, mobs.
- The body cannot be hurt (invulnerable), has no health, hunger or fall damage, and does not make sounds.
- Placing is lenient: only "the target cell is free or replaceable" is checked (no `canBePlaced`), so a torch on air
  just breaks again through its own neighbour update; doors, beds and signs are not offered.
- The renderer is the preview renderer (D39): flat lighting, simplified shapes (fences are posts, panes are crossed
  plates, rails are flat, a block in transit is not drawn), items are shown as small cubes (non-block items as a plain
  coloured cube), no sky colour changes, no clouds, no particles. The chunk meshes follow `WorldRenderer`'s dirty rules
  (D181): a block or light change marks the 3 x 3 x 3 box, a new chunk its eight neighbours, and the compile order is
  `DirtyChunkSorter`'s (within 16 blocks all at once, then the best far section per call).
- No saving, no multiplayer, no sounds.

## Automation (for checking the build without a mouse)

Environment variables, used with `--open new:<seed>` (creates "Preview <seed>") or `--open play:<folder>`, and
`--screenshot out.png --frames N` (N is converted to about N/3 world ticks after loading):

- `MC_SANDBOX_DEMO=1` builds the showcase at tick 3 and parks the camera over it.
- `MC_SANDBOX_TEST=1` places, lights and breaks blocks by script (`Game::scripted_test`).
- `MC_SANDBOX_MINE=1` survival mining by script: survival mode, a wooden pickaxe, the block under the crosshair
  becomes stone and is held until it breaks (the crack grows), the cobblestone drop is picked up into the hotbar
  (`Game::scripted_mine`; it prints `[mine]` lines).
- `MC_SANDBOX_INVENTORY=1` opens the creative inventory as soon as the world is up.
- `MC_SANDBOX_PLAY=torch` (D181) places a torch 5 blocks inside a chunk and prints `[torch] result PASS` once the sections across
  the chunk edges (side and diagonal) have new meshes with the new light; `python -I tools/scripts/check_remesh.py` runs it.
- `MC_SANDBOX_DEBUG=1` shows the F3 lines from the start.
- `MC_SANDBOX_RAYDEBUG=1` prints the voxels the aiming ray visits.

Command-line flags:

- `--gui creative[:TAB]|inventory` opens that inventory once in the world; `--gui survival` only switches the sandbox to
  survival mode (no screen; `--gui inventory` opens the survival inventory).
- `--gui crafting|chest|doublechest|furnace|dispenser|dropper|hopper` builds that block in front of the camera and
  opens its screen (for screenshots of the container screens).
- `--no-tips` hides the controls tip in the top left (for screenshots).
- `--mouse X,Y` keeps the cursor at window pixel X,Y (for screenshots of hover states).

## Diagnostics overlay (F6; not vanilla, off by default)

F6 (unbound in 1.6.4; nothing on a server) toggles a sandbox-only overlay at the top right, under the memory lines,
with a graph of the last 120 frame times (green up to 16.7 ms, yellow up to 33.4 ms, red above):

- frame time: the last frame, the average and the 99th percentile over the last second, and the fps
- client tick rate (ticks per second) and the server's: `integrated` for a local world, `remote (not measured)` for a
  server (the protocol gives no tick rate), `none` in a viewed scene
- chunk updates per second (sections compiled with blocks in them), the mesh queue length, the loaded chunks
- entities (the last frame's count, camera included), particles, memory
- the sandbox's own state: simulation milliseconds, PAUSED, world time, moving blocks, the targeted block, and the
  server line for a remote game

Code: `crates/client/src/debug_info.rs` (`Perf`, `draw_overlay`, `memory`), counted in `main.rs` (`frame`, the tick
loop) and `game.rs` (`count_render`). Memory is the working set / committed private memory / total physical memory on
Windows (the port has no heap, so these stand in for the JVM's used / allocated / max).

## Background frame cap (not vanilla; off by default)

For running many clients in the background (test clients, a world left open) without them using the machine:

- `MC_BG_FPS=N` (or `--bg-fps N`; N from 1 to 60, 0 = off) caps the frame rate at N while the window is
  **unfocused**, and draws **no frames** while it is **minimized**. Focus the window and it is back to the vanilla
  frame rate at once (the next frame comes within 1/N s).
- The game tick is untouched: the timer still runs 20 ticks a second (at most 10 per frame, as vanilla's `Timer`),
  so a hidden client keeps ticking its world, sending and receiving packets and running its script. Only the number of
  frames drawn changes, never what a frame draws.
- `--screenshot` and `--scene` runs (the screenshot oracle) ignore it and render every frame; a scripted run's
  `shot:` step always draws its frame.
- Launcher: on the Play tab with the Rust port build, tick **Background FPS cap** and set the frames per second
  (15 by default). The launcher passes it as `MC_BG_FPS` (0 when off, so its own environment never leaks in).
- Measured (PERF.md 10.4), a sandbox world: minimized 0 frames instead of ~90 a second, unfocused 14 instead of ~49,
  20 ticks a second throughout; the process used 1.8 s of CPU in 15 s unfocused instead of 11.5 s.

This is the idea of the Dynamic FPS mod (MIT) for modern Minecraft; vanilla 1.6.4 renders as fast as it can (or at
the options' frame limit) whether the window is focused or not.
