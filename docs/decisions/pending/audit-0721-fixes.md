# audit-0721-fixes (branch audit-0721-fixes, from `postbuild-0721-audit.md` should-fix 1-4)

1. **Distant Fog (`lod_fog`) is wired; Distance Haze (`lod_haze`) stays its own switch.** They are not the same effect: the fog is the real chunks' linear fog
   (`game.rs setup_fog`, one range for terrain, sky edge and the distant terrain), the haze is the LOD shader's own aerial-perspective mix toward the sky colour
   from the real-chunk edge outward (`lod.wgsl`). Haze on + fog Off is a valid look (haze alone, no end-of-range fade). `lod_cfg::fog_range`:
   Far = the shipped curve (start 25 % -> 75 % of the extent as the distant terrain eases in, end = the extent; still the default, so the default look is
   unchanged), Scaled = vanilla's quarter start moved out to the extent, Off = start and end pushed out of the world as the ease reaches 1 (no fog on the
   distant terrain; the hard far-plane edge at 1.2 x the extent is then visible by design). It applies only where the vanilla plan applies (the `fog_mode`
   presets / curve and the thick Nether/End fog keep precedence, as the Far value always did) and only while the distant terrain is drawn. Live.
2. Terrain Fade-In hint now "Distant terrain that appears fades in instead of popping."; the two comments (`lod.wgsl`, `lod_draw.rs`) say the level band follows
   the Level Blend slider alone. The Distant Fog hint (<= 125 chars) names the three words.
3. **High-band marker (real, fixed).** Confirmed by reasoning and a test: an open-sky air section 16 carries no light and no blocks, so the window pass never sends
   it; a column with a block at y 255 and nothing above waited for ever (`high_pending`), the LOD drawn coplanar over the real top. Fix without a wire change:
   when the window wants section 16, the server's high band is bare (`Chunk::high_band_bare`: block at y 255, no high section with blocks or light) the pass sends
   a synthesized open-sky air section 16 in an ordinary `BandSections` packet (`send_band_sections`); the client then holds a high section and stops waiting.
   The server's chunk gets no section. No new or changed packet (the same packet and record format), so `COMPAT` is not bumped; an older client just stores an air
   section. A player below y 32 (the high band outside the window) still waits, as before: nothing to see up there.
4. **Light shafts idle rebuild: not on origin/main.** `shafts_idle_step` / the shafts idle count exist only on the pending `review-1124-lows` branch (63ee4a1e7);
   main frees nothing for the shafts passes. Nothing to fix here; the audit's fix (count idle frames only while the option is off) belongs on that branch.
