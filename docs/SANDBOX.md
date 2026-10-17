# The client sandbox - DELETED (slice 1.7)

> The sandbox was the Rust client's own simulated single-player world (`--sandbox`, the `MC_SANDBOX_*` demo and script modes, the F4 / P /
> Ctrl-sprint keys, its own saving, commands and the walking body that ticked a local `mc_core::world::World`). It existed for hands-on testing
> before the server was ported. Since integrated-server slice 1.6 single player is the integrated server (`Minecraft.startGame`: the client
> starts an `IntegratedServer` thread and plays through the in-memory `LocalConnection`, the same packets and rules as a dedicated server;
> `docs/decisions/pending/integrated-server-spec.md`), and slice 1.7 removed the old path (`docs/decisions/pending/s17-delete-sandbox.md`
> lists what went and what stayed).
>
> What replaced each part:
>
> | Sandbox | Now |
> |---|---|
> | the world, its tick, saving, dimensions, commands, game rules | the integrated server (`mc-server` host, `crates/client/src/integrated_start.rs`); the commands are the server's (`/give`, `/tp`, ...) |
> | the walking body, mining, placing, using items, containers | the server game (`game/remote.rs`, `net_client/interaction.rs`): the client predicts and the server decides |
> | F4 creative / survival, P pause, Ctrl sprint | gone (not vanilla); `/gamemode`, the game menu pauses (`GameMenuScreen`), sprint is the double tap of forward |
> | `MC_SANDBOX_PLAY=...` scripted scenes, `--gui <container>` demos | gone; the scripted checks of a server game are `MC_REMOTE_PLAY=d210:...`, `--do` scripts and `MC_STDIN_CHAT=1` (the console); the oracle scenes (`--scene`) are viewed worlds and are unchanged |
> | `play-sandbox.bat` | `play.bat` (same game folder `run\sandbox`, so existing worlds are found) |
>
> Test knobs of the integrated path (not vanilla): `MC_STDIN_CHAT=1` (stdin lines are chat lines), `MC_INTEGRATED_VIEW=N` (view distance),
> `MC_REMOTE_PLAY=d210:...` (scripted checks of a server game), `MC_AUTO_RESPAWN=1`, `--do @FILE` (the steps in a file) and
> `--open new:SEED[:cheats]`. The scripted checks `check_d210.py`, `check_interactions.py`, `check_remesh.py`, `check_anim.py`,
> `check_tnt_crater.py` and `check_tp_far.py` run on the integrated server (their `--sandbox` variants are deleted).

The two parts of this page that are not about the sandbox stay below.

## Diagnostics overlay (F6; not vanilla, off by default)

F6 (unbound in 1.6.4; nothing on a server) toggles an overlay at the top right, under the memory lines,
with a graph of the last 120 frame times (green up to 16.7 ms, yellow up to 33.4 ms, red above):

- frame time: the last frame, the average and the 99th percentile over the last second, and the fps
- client tick rate (ticks per second) and the server's: `integrated` for a local world, `remote (not measured)` for a
  server (the protocol gives no tick rate), `none` in a viewed scene
- chunk updates per second (sections compiled with blocks in them), the mesh queue length, the loaded chunks
- entities (the last frame's count, camera included), particles, memory
- the game's own state: world time, moving blocks (no simulation time any more), the targeted block, and the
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
- Measured (PERF.md 10.4), a single-player world: minimized 0 frames instead of ~90 a second, unfocused 14 instead of ~49,
  20 ticks a second throughout; the process used 1.8 s of CPU in 15 s unfocused instead of 11.5 s.

This is the idea of the Dynamic FPS mod (MIT) for modern Minecraft; vanilla 1.6.4 renders as fast as it can (or at
the options' frame limit) whether the window is focused or not.
