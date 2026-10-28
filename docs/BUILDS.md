# Builds

Version scheme `0.MINOR.PATCH`: MINOR is a milestone / playtest cycle, PATCH is each build handed to the user.
`VERSION` (repo root) holds the version of the NEXT build. The packagers (`tools/scripts/package_personal.py`,
`package_friend.py`) name the zip with it, append a row here and bump its PATCH (`--no-bump` for test builds).
To start a new milestone, edit `VERSION` by hand to `0.N+1.0`.

| version | date UTC | commit | type | highlights |
|---|---|---|---|---|
| 0.6.0 | 2026-10-18 | 879323cf | personal | playtest-6 fixes, crash sweep, stats + achievements, resource packs, command blocks |
| 0.6.1 | 2026-10-19 | 01a19453 | personal | - |
| 0.6.2 | 2026-10-19 | ef6ccf81 | personal | Vulkan renderer (native terrain/particles/entities, GPU culling), fog presets + curve, render distance to 32, smooth frame limiter + FPS slider, detail toggles, relight option, bed + menu-sound fixes |
| 0.6.3 | 2026-10-19 | a4a79714 | personal | in-game Rust Graphics screens (Video Settings: Rust Graphics bottom right, VSync left, FPS + render-distance sliders), fog-curve editor, settings persist |
| 0.6.4 | 2026-10-20 | 9af97406 | personal | server playtest: server manager app (console, extensions, worlds, files, import a 1.6.4 server folder), monster-spawn-max-light extension, /setworldspawn + World spawn field, ARM float parity, spawner minecarts |
| 0.6.5 | 2026-10-21 | fc428e2f | personal | server playtest 2: PT1 multiplayer crash fixes (kick/ban/stop crash of vanilla clients, monster-hit and tracker panics, stop kicks with Server closed), launcher redesign + Extensions page, SP4 mob tick speed-up, superflat Customize/Presets + bonus chest, COV3c/COV3d fixes (unverified full suite: built before verify) |
| 0.6.6 | 2026-10-21 | 8b47f65a | personal | fog follows the render distance only (vanilla rule), on top of v0.6.5 fc428e2f |
| 0.6.7 | 2026-10-23 | 3e7bf959 | personal | enchanting rework (vanilla text by default, Enchanting hints option), Sodium SOD-1..4 + SOD-8 (meshing ~1.45x, lazy animation uploads), SP15 server, audits (GUI screens, containers, particles, sounds, movement, save/load), skin transparency, modern stats screen, CTM (off), chat achievements |
| 0.6.8 | 2026-10-23 | 71377115 | personal | App icons for the client, launcher, server and server manager |
| 0.6.9 | 2026-10-25 | 7ad172c2 | personal | settings hub (one registry, launcher+game share rust-extensions.txt), connected textures + pack CTM, zoom options, depth fog slider, F9 light overlay, AF seam fix, item model fix, biome blend slider, fog culling, render scale, fast rain, leaf culling; Sodium SOD-5/6/7/10/12/15-18/20 (Vulkan), sound audit fixes, enchanting needs the offer level |
| 0.6.10 | 2026-10-26 | a9cef990 | personal | Inventory sorting (R sort, V deposit, layout editor; off by default), anti-aliasing (FXAA/SMAA/MSAA), AF cutout + seam fix, survival pick block, dynamic lights, mob caps + night spawn fix, dynamic mob difficulty config, Server Manager extension editor, interaction + sound audits, dropped-item smoothness, depth fog fix |
| 0.6.11 | 2026-10-26 | dd0990f0 | personal | item crash fix (blank sprite with Item Model Fix), TAAU anti-aliasing, quick stack/restock + remembered chests + sort buttons, mob difficulty bonuses (DMD-2, off by default) |
| 0.6.12 | 2026-10-26 | e9da4c15 | personal | overnight phase 2: mob difficulty commands + detection/tracking + creeper lunge/blast + skeleton burst (DMD-3..6, off by default), modern trapdoors (option), HUD opacity + idle fade, far clouds, sorting tested vs the original server, FSR/sharp upscalers, lossless speedups: late sky (-4..18 % GPU), entity graph cull, A* pathfinding (-8..14 % busy tick) |
| 0.6.13 | 2026-10-27 | a28ed909 | personal | PLAYTEST 9 fixes: true chunk fade (no white), fog curve fps fix, MSAA torch particles fixed, Non-Native Rendering switch (off), dynamic lights strength (default 50 %), Fog/Sky/Clouds page; DMD: improved skeleton aim + lead from level 30, parkour redone after mobs-attempt-parkour, creeper keys grouped; mob caps underground = sky light 0; modern trapdoors on by default; rain/snow GPU -36..49 %; draw lists -28 % main-thread CPU; worldgen settings + presets (extension, off) |
| 0.6.14 | 2026-10-28 | 3fbbb660 | personal | stair shading fix (Slab Shading Fix option now covers stairs set into walls); world gen: World Studio (seed map, 3D viewer, tweak pages, live server link, fly-through, blend preview), chunk blending, taller/deeper worlds (-128..512, below-bedrock layer, existing-world upgrade - singleplayer tall worlds not yet); perf: PERF-1..8, rain GPU -36..49 %, A* -8..14 % |
