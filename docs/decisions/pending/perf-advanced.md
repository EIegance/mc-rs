## D-pending: PERF-ADVANCED and VULKAN-DEFAULT (user 2026-11-09, one branch)

**PERF-ADVANCED.** "If something works and doesn't cause any visual change then we don't really need a setting for it ... move a lot of these options
behind an advanced options tree, leave anything that works on by default ... multithreaded entities was slower so have it off."

- Registry: `UiPage::PerfAdvanced` (title "Advanced Performance", not a tab) holds every same-picture row; the Performance tab keeps the trade-offs.
  `PageId` tree: Performance > Advanced Performance (`PerfAdvanced`) > Optimisations, Culling (`PerfCulling`, new), Vulkan Optimisations.
  Keys, defaults and the order of `SETTINGS` (= the file order) are unchanged; only `page` and `.at(..)` of 41 rows moved. Parallel Entities stays OFF.
- In the game: the Performance page's bottom row is Defaults, `Advanced...`, Done; the Advanced page's is Defaults, `Performance`, Done. The Performance
  tab stays selected (yellow) on the Advanced page. The search covers both (`SEARCH_PAGES`); old page names (`--open ext:optimisations`, `culling`,
  `vulkan optimisations`, `advanced`) open the Advanced page. Launcher: `page_list` walks the tree to any depth (indent per level).
- Moved to Advanced: net decode thread, toroidal window, chunk prep thread, raw local chunks, mesh inline cap, chunk apply cap, HUD cache, no-error
  context, lazy animation, draw lists, parallel entities, frame limiter, limiter point, every culling row (occlusion, particle, region, cull faces, entity
  graph, graph culling, table, GPU, GPU occlusion, cheap culling), the eleven Vulkan Optimisations rows, and the six Render Paths (native / emulated,
  "for comparison": the same picture).
- **Left on the main Performance page (judgement calls, say if one should move):** Performance Layer (the master switch of the threads; same picture,
  but a restart switch people may want to see), Vulkan Tier and Chunk Self-Check (hardware fallback / safety cost trade), Chunk Fill (changes how the
  world loads in), Far Chunks (draws more terrain), Max FPS, Background FPS, Uncapped FPS (power / tearing trade), Cull Leaves and Fog Culling (can change the
  picture), Render Scale / upscaler rows, Rain, Far Block Chips, Potion Swirls, the particle amounts, LOD cache, and the Flight Recorder (diagnostics).

**VULKAN-DEFAULT.** The registry's `renderer` default is `vulkan` (`Fixed`). A build without the cargo feature `vulkan` still starts gl
(`gfx_options::default_renderer`); a machine whose Vulkan cannot start falls back to gl (`fall_back_to_gl(reason)`), says so in the log and on the title
screen (yellow lines at the top, with the way to stop it: Renderer = OpenGL), and keeps working. A file that never named a renderer has Vulkan
(`mc_settings::file::renderers` reads an absent key as the default); an explicit `gl` is not the default, so the store writes it and it stays gl. The saved
"default gl" of an existing player is not preserved (user's decision). `screens.py` passes `MC_GFX_RENDERER=gl` unless the caller or the scene names a
renderer, so the OpenGL reference comparisons keep running on GL. Other bench / check scripts that start the client without naming a renderer now get Vulkan
(none of them compares to the original's pictures; the ones that need gl already set it).
Launcher: `ExtStore::effective` shows gl for the Renderer row and OpenGL defaults when the client found has no Vulkan; Vulkan otherwise.
