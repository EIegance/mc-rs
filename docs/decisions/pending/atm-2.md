# ATM-2 decisions (biome atmosphere, client particles)

- **Settings.** `biome_atmosphere` (Graphics > Atmosphere, Live, default off, Vulkan only) and `atmos_particles` (`auto` default / off / low / medium /
  high, needs the master). `auto` = device type until the micro-bench exists: discrete Medium, integrated Low, CPU / virtual / unknown Off. A new
  category "Atmosphere" on the Graphics page (`UiPage::categories`). Env: `MC_GFX_BIOME_ATMOSPHERE`, `MC_GFX_ATMOS_PARTICLES`, `MC_ATMOS_SEED`.
- **Vulkan only.** The quality is Off unless the native particle pass is in use (`vk_backend::particles_native()`); the GL sink's
  `draw_content` is a no-op. A deviation from plan section 2 ("GL texture"), as ATM-IMPL 2.3 already says.
- **Content batch rides inside the manager's render.** The native sink flushes at the end of `ParticleManager::render`, so the atmosphere's particles
  are handed over through two plain fields of the manager (`content`, `content_atlas`, set by `Game::render_particles`) and pushed just before
  `flush` (ATM-IMPL said "after pm.render", which would be after the flush). The manager holds no atmosphere state beyond that transport.
- **Draw order.** Content particles come after vanilla layers 0..2: alpha ones first, additive ones last, no depth sort inside a group.
- **Additive fog.** An additive instance (`FLAG_ADDITIVE`, bit 3) fades out towards black with the fog factor instead of mixing in the fog colour.
- **Rotation.** `FLAG_ROTATED` (bit 2), angle in bits 16..31 of the flags (65536 steps); corner signs (s, t) rotate before the view vectors scale
  them. Vanilla particles never set it (their corners are the old expression).
- **Sprite orientation.** Content frames use vanilla's `[u1, u0, v0, v1]` order, so a `vanilla:<n>` frame and a pack strip look as authored.
- **Biome names.** Resolved by the title of the vanilla table and the `MCRS|Biomes` definitions (normalised); the `pack:name` form of a custom
  biome is not available on the client (the wire definition carries only the title): a profile naming `pack:biome` logs a warning and is ignored.
  `mc_core::client_bands::generation()` was added; a changed band list rebuilds the set. First id wins a duplicate name (an unregistered id reads
  as plains, so `plains` stays id 1).
- **Cells.** Leaves = block 18 only (the backports add no leaf block). Solid = `is_solid_render`. Water tint is the default 0x3F76E4 (the port's
  biome table has no per-biome water colour).
- **Review follow-ups.** `AtmosSet::from_packs` caps the emitters at 65535 (a problem line says so); every set rebuild (new packs, new band list)
  clears the simulation.
- **Dust.** `replaces_dust_at` is one relaxed atomic load while no replacing profile runs. In a replaced biome the manager's own Random loses the
  skipped `depthsuspend` constructors' draws (the world's draws are kept).
- **Registry lifetime.** `set_packs` is called with the join sync's packs and with an empty list on `Remote::disconnect`; a server without a pack
  offer never calls it, so a stale registry from an earlier world is replaced only by a disconnect (every leave goes through it).
- **No COMPAT bump:** no packet, channel or format changed (the sections ride the existing `MCRS|Content`).
