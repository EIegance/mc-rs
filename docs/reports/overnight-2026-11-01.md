# Overnight report, 2026-11-01

**Build: the installer build (v0.6.27) is being finished** - the full gate (all tests + screenshots) is running on everything below; mimalloc, the singleplayer no-compression change and the installer polish land right after it, then I package and send it (about 16:00 UTC).
Checks: every change passed its own Azure check; the full gate result comes with the build.
Usage: weekly 49 % -> 56 % overnight (three Sonnets in parallel while under the even line to ~95 % at Tuesday's reset).

## Performance (measured on your PC, Vulkan; fps / frame ms p50 / p99)
**Your friend's 600 -> <300 fps drop is fixed.** The always-on Vulkan chunk self-check (from the stutter fix) cost 0.41 ms
every frame on the thread that paces frames - nothing at 60 fps, half the frame rate at 600+. It now checks a small slice
every 4th frame.

| RD | | v0.6.24 | v0.6.26 | now (fix) |
|---|---|---|---|---|
| 12 | standing | 2793 / 0.31 / 1.97 | 1383 / 0.69 / 1.93 | 2714 / 0.33 / 1.55 |
| 12 | flying | 2311 / 0.38 / 1.95 | 1163 / 0.68 / 6.64 | 2132 / 0.34 / 2.15 |
| 16 | standing | 1392 / 0.57 / 2.83 | 836 / 0.87 / 8.50 | 1361 / 0.47 / 3.77 |
| 24 | standing | 1014 / 0.83 / 3.03 | 565 / 1.70 / 3.27 | 960 / 0.96 / 2.92 |
| 32 | standing | 450 / 2.05 / 4.43 | 52 / 18.96 / 25.17 | 476 / 1.95 / 4.46 |

**Loading new areas is smoother:** in-view chunks are meshed first (out-of-view get only leftover time), and the mesh
budget scales with the frame (40 %, 1.5-6 ms). At RD 12, frames over 5 ms while flying: 1524 -> 164 per 40 s.

**Wasted mesh work removed ("lean marking", two passes):** every version rebuilt each chunk section ~5 times (neighbour
arrivals, server resends, lava re-marking hidden sections, empty air sections, the front row twice). Mesh builds for the
same flight:

| RD | v0.6.24 | v0.6.26 | now |
|---|---|---|---|
| 12 | 136k | 117k | 18k |
| 16 | 172k | 150k | 25k |
| 24 | 206k | 160k | 21k |
| 32 | 241k | 155k | 29k |

Flying fps after the first pass: RD 12 2059 -> 2458, RD 24 616 -> 790, RD 32 297 -> 387 (p99 13.4 -> 10.6 ms). The far
edge row can now appear up to ~1.3 s later while flying fast (it waits for its neighbours instead of being built twice).

**Client-paced chunk sending (HZ-2, Auto, the new default):** your client tells the server how far behind its meshing is
and the server sends 16-64 chunks a tick accordingly. Simulated: a fast client gets a full view-12 in ~0.65 s (was 2.6 s);
a slow client no longer builds a huge backlog. Not yet timed on your PC.

**Fewer terrain draw commands (HZ-5):** -24..28 % at every render distance, identical picture (12 scenes byte-identical).
No fps change on your 4060 Ti; aimed at integrated GPUs (unmeasured there).

**Player builds use an optimised profile (HZW-1):** ~6-7 % less CPU. Packaging takes ~2.8x longer;
`package_personal.py --fast` keeps the old quick build.

## Your reports, fixed
- **HUD opacity:** chests (and the other block-model items) now fade with the slider.
- **Stained glass/panes:** connected textures (same colour joins only; needs the CTM + stained glass switches).
- **Stonecutter and observer:** mine like stone with any pickaxe (Efficiency works) and drop themselves; slow by hand,
  no drop. Inverted detector follows the normal detector.
- **Baby zombies** (new backport "Baby Zombie Drops", on): baby zombies / zombie villagers / pigmen drop loot, picked-up
  gear and XP (12) like adults.
- **Redstone dot/cross** (new backport "Dust Dots", on): a lone dust is a dot that powers only down; right-click makes a
  cross that powers all four sides. **Note:** in old worlds a lone dust that powered a block beside it stops until you
  right-click it into a cross (1.6.4 lone dust powered all four sides) - turn the switch off for exact 1.6.4.
- **Weighted pressure plates and trapped chests:** both are exact 1.6.4 (new oracle tests prove it). The trapped chest's
  redstone switches off a hopper next to it while someone has it open - vanilla.
- **World Studio:** idle frame cost 34 -> 3.4 ms (no more 15-25 fps / laggy window); **per-biome size** (0.25-4 on every
  vanilla and custom biome; the global size was already on the Biomes page); **per-carver rarity + groups** for the deep.
- **Settings:** the new layout (six big pages with headers, a description beside every control, cost tags, search).

## Installer (all five steps built)
1. **Main PC:** run `Minecraft-1.6.4-RS-Setup-<ver>.exe` (offline installer; choose LocalAppData, Program Files or a drive root
   like `D:\Minecraft 1.6.4 RS`). On the last page you can import worlds/servers/options/screenshots from your old portable
   installs (they stay untouched). SmartScreen warns (unsigned exe): More info -> Run anyway.
2. **Publish:** open the launcher -> Server Manager -> **Builds...** -> Publish the newest build -> start the host (port
   **25580**; accept the firewall prompt). Your router must forward TCP 25580 to the main PC (minecraft.boak.website points
   there).
3. **Second PC:** download `http://minecraft.boak.website:25580/setup.exe` (web setup), install, done.
4. **Updates:** publish a new build on the main PC; both launchers show it on their **Updates** tab (checked at start and
   every 30 min) -> Update downloads only the changed files and installs once the other apps are closed. The main PC updates
   from its own host (localhost:25580).
Details: `docs/extensions/installer/HOW-TO.md`. None of the setup screens or real Windows steps (shortcuts, uninstall entry,
UAC) have been run yet - you are the first tester.

## Worth knowing
- Update compatibility is now 6 (new packets for chunk pacing and dust): every older client is offered this build.
- Azure's 495 GB disk fills with three agents + a full gate (~52 GB per agent build, 82 GB for the land build); I clear
  finished agents' folders, but a bigger disk or a shared build cache would remove the limit - your call.
- 32 backports is the limit of the current switch mask; the next backport needs a wider mask (small change).

## Running now
Far ring (see past the server's view distance from saved chunks, near-zero server cost), mimalloc + no compression on the
singleplayer connection, installer polish (Program Files publishing, first-run import prompt, how-to guide).
