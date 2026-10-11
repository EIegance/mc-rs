# The sandbox build (hands-on testing)

A playable-ish build of the Rust client for trying what the port implements: fly around a **live, ticking** world,
break and place blocks, pick blocks from a creative inventory, light TNT, flip levers, pour water and lava. There is
no player body, collision, health, mobs or saving yet. It is a testing tool, not a port of the vanilla UI
(see D58 in `docs/DECISIONS.md`).

## Run it

1. Build once (Git Bash: `. tools/env.sh`, PowerShell: `. .\tools\env.ps1`):
   `cargo build --release -p client`
2. Double-click `play-sandbox.bat` in the repo root, or run
   `target\release\mc-client.exe --jar vendor-private\1.6.4\client.jar --gameDir run\sandbox`
   (the jar is your own legally obtained 1.6.4 client; it is never committed).
3. Singleplayer -> Create New World (any seed; "Generate structures" works) or open a saved world. A new world
   takes ~10 s to generate and populate. Worlds created here are saved as vanilla saves, but **changes made in the
   sandbox are not saved** (not yet).

## Controls

| Input | Action |
|---|---|
| W A S D, Space, Shift | fly (Ctrl = faster) - there is no collision |
| Left click (hold repeats) | break the targeted block (creative: no drops) |
| Right click | place the selected block / use the item: a lever flips, flint and steel lights TNT or makes fire, buckets pour water / lava |
| E | creative inventory (click an icon = into the selected slot, 1-9 = into that slot, wheel / arrows = page, right-click a hotbar slot clears it) |
| 1-9, mouse wheel | select the hotbar slot |
| P | pause / resume the simulation |
| F7 | build a showcase in front of you (see below) |
| F3 | position, chunk / entity / tick counts, simulation time, the targeted block id:metadata |
| Esc | game menu |

The hotbar starts with TNT, a piston, a sticky piston, a redstone block, flint and steel, a water bucket, a lava
bucket, sand and stone.

## What is live

The world is the ported server world (`mc_core::world::World`), ticked 20 times a second with the camera as the
"player" for random ticks, so the verified behaviours run on what you build: liquid flow, falling sand and gravel,
fire (spread, burning TNT), primed TNT and explosions (with drops as item entities), pistons and sticky pistons
(redstone block, lever, torch power), powered / activator / detector rails, redstone wire and repeaters, plants and
saplings growing, snow and ice, weather. Chunks around you are generated on demand (population included).

F7 builds: a sticky piston next to a redstone block pushing a stone, a TNT stack beside a fire, water and lava on
ledges, sand above a gap, powered rails with a redstone block, and a lever with a second piston.

## What it cannot do (yet)

- **Anything not ported panics inside the port.** The sandbox catches it, shows `Not ported: ...` above the hotbar
  and carries on; the world may then be half-updated. After five failures in a row the simulation pauses (P resumes).
  Examples: ray tracing through stairs in an explosion, an unported block's drops, hoppers, comparators, mobs.
- Placing is lenient: only "the target cell is free or replaceable" is checked (no `canBePlaced`), so a torch on air
  just breaks again through its own neighbour update; doors, beds and signs are not offered.
- The renderer is the preview renderer (D39): flat lighting, simplified shapes (fences are posts, panes are crossed
  plates, rails are flat, a block in transit is not drawn), items are shown as small cubes (non-block items as a plain
  coloured cube), no sky colour changes, no clouds, no particles. Light is not re-propagated in the picture beyond the
  section of a changed block and its face neighbours (the simulation's light is right; the mesh lags).
- No saving, no multiplayer, no sounds, no inventory beyond the nine-slot hotbar.

## Automation (for checking the build without a mouse)

Environment variables, used with `--open new:<seed>` (creates "Preview <seed>") or `--open play:<folder>`, and
`--screenshot out.png --frames N` (N is converted to about N/3 world ticks after loading):

- `MC_SANDBOX_DEMO=1` builds the showcase at tick 3 and parks the camera over it.
- `MC_SANDBOX_TEST=1` places, lights and breaks blocks by script (`Game::scripted_test`).
- `MC_SANDBOX_INVENTORY=1` opens the creative inventory as soon as the world is up.
- `MC_SANDBOX_DEBUG=1` shows the F3 lines from the start.
- `MC_SANDBOX_RAYDEBUG=1` prints the voxels the aiming ray visits.
