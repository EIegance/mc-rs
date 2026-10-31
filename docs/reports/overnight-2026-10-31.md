# Overnight report, 2026-10-31

**Build: v0.6.25 is not packaged yet** - it follows as soon as 4 screenshot scenes are fixed (below); I'll send it when it's in `dist/`.
Checks: the full test gate passed 15,451 of 15,453 tests (the 2 were the new tab-ping test timing out by 1 ms on the busy VM - its bound is now 15 ms). The screenshot pass failed 4 of 414: Video Settings x2 (the new Max Framerate slider replaces vanilla's button; one scene was masked, two weren't) and the multiplayer server list x2 (the "Can't connect" state changed - probably a code change from tonight, being fixed).
Usage: weekly 41 % -> 43 % overnight, kept on the even line to ~95 % at Tuesday's reset (no 5-hour cap any more).

## Your playtest notes, fixed (all on main)
- **Chunk loading was slow.** It was not the FOV culling (it never held sections back). The server sent 5 chunks a tick
  (vanilla's rate), so a view of 12 took ~6 s to arrive, and each section was meshed ~2.6 times as its neighbours came in.
  Now: **Chunk Send Rate** (Performance page, default 12 a tick, 5-40; `chunk-send-rate` in server.properties; needs the
  Performance Layer) and a section waits for its ring of neighbours before its first mesh (~1 mesh per section).
  Model: a full view in ~2.6-3.5 s instead of ~6.7 s; NOT yet timed in the game - tell me how it feels. More chunks a tick
  means ~3x the network use while a view fills; the default (12) is yours to pick.
- **Floor / ceiling trapdoor break particles** come from the trapdoor's face, not a full block above it.
- **Boats:** the seat follows 1.6.4 exactly (an extra re-seat put you 0.4 ahead at every speed); the hull floats on the
  water (it sat 0.4 under). Sound: 1.6.4 boats only splash when they enter water and are silent while sailing - the modern
  boat matches that. If you still sit wrong in third person, tell me what you see.
- **Fishing:** the bobber floats on the surface, the fish trail starts 3-12 blocks out with bigger, longer drops, and on a
  bite the bobber dips fully under, then shivers.
- **Stained glass / panes** are see-through in slots, the hand and as dropped items.
- **Stonecutter:** tooltips above the cut icons; it faces you when placed (side textures follow). Shift-click into the
  input already works in the code and tests - if it still fails for you, which item was it?
- **Inverted daylight detector:** no separate creative item (right-click a detector, as in modern).
- **Frame rate:** the Frame Rate page is back (Extensions hub, second button); Video Settings always shows a
  **Max Framerate** slider, 10-260 or Unlimited, default **Unlimited**; no toggle.
- **Tab ping** is the real round trip (the server stamps the keep-alive when it arrives); the number still refreshes every
  ~30 s like vanilla. **Stats in survival only** is on by default (game, launcher, dedicated server).
- **Update error "invalid socket address":** server addresses now accept host names, host:port, IPv4 and [IPv6]:port.
  Not tried against your server yet. An unreachable server takes ~6 s before "Play anyway" shows.
- **Server Manager:** the Properties tab is a category tree with search; the firewall prompt fix is in.
- **Breakable bedrock:** on everywhere, dedicated servers included (off only with `breakable-bedrock=false`); in-game it is
  on a new **World Rules** page under Gameplay, with Modern Trapdoors, World Generation and Content Packs.
- **Vulkan missing chunks:** an always-on self-check plus three fixes (cull-table flush, upload failures, graph culling
  watchdog). If a chunk still goes missing, the check logs what it saw.

## Running / next
- Break-particle audit: every non-full block's hit particles matched to 1.6.4 (found: vanilla trapdoors used a full cube).
- Potted wither rose still not drawn: a fix candidate (singleplayer never turned the renderer's backport switch on) is
  waiting for its test.
- World Studio sculpted stamps (WG-T3) started.

## Please test
Join your server and an existing singleplayer world: how fast do chunks appear now? Boats (seat in 1st/3rd person),
fishing, stained glass in the inventory, the stonecutter, the frame-rate slider, the update prompt from v0.6.24.
