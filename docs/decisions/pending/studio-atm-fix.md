# STUDIO-ATM-FIX (audit U:/mcwt/reports/studio-atm-audit-1121.md)

Branch studio-atm-fix. Fixed: #1 (HIGH), #2, #3, #4, #5, #6, #7, #8, #9, #10, #12, #13. Skipped: #11 (see below).

## User decision 2026-11-21: "Most opaque" = maximum fog thickness
`fog.max_opacity` is the thickest the haze gets (0.2 always see-through, 1.0 can fully hide distant land); the distance is set by the Density.
Shared math (`mc_content::atmos::fog::simple_tier`, game and Studio preview): the fog end is at optical depth 3 (`start + 3 / density`, `HAZE_DEPTH`),
the haze share at the end is `min(1 - e^(-density * (end - start)), max_opacity)`.
My choice (spec silent): the game's linear fog hides everything past its end, so a low cap would still hide land at the density's end. The end is therefore
`far - (far - density_end) * max_opacity`: a thin haze keeps the end near the game's own end (see-through, only tinted), a cap of 1 puts it at the density's.
Old profiles (cap m, default 0.9): the numbers stay valid; the end used to be `start + ln(1/(1-m)) / density` (11 blocks at density 0.02, m 0.2), it is now
nearer the game's end for low m and `start + 3/density` for m = 1. m = 0.9 at density 0.02 and far 160: old end 115, new about 151. A pack that wants the old
look raises the density. No format change (COMPAT untouched).

## Other choices
- #5: the game now names an untitled band biome by its registry name (`net_client/mod.rs`), and the Studio no longer aliases the registry name of a titled
  biome (the game never did): both resolve the same; a profile that lists a titled biome's registry name now warns in the page.
- #6: `AtmosWorld::biome_fog` (default None); the Studio world reads the band cell's fog (`fog_or_sky`, 0 = none) like the client.
- #4: unreadable / unowned atmosphere entries of a loaded pack are kept in the page and written back unchanged (an item of the same path wins).
- #8: the page has its own undo (64 steps, a drag is one step); Ctrl+Z / Ctrl+Y on the Atmosphere page never touch the world gen. Remove buttons are undoable
  (the message says so), no confirm dialog.
- #9: same emitters / profiles with new numbers keep the running simulation; the atlas is rebuilt and uploaded only when a strip changes (the sheet is still
  uploaded with it).
- #11 skipped: the title-bar dirty check is already throttled to twice a second; `pack_entries` in the page's error line and `feed` still run each frame.
