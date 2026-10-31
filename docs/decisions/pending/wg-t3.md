# WG-T3 Stamps: decisions and open items (builder, 2026-10-31)

Decisions (closest to DESIGN-TOOLS.md section 2; change on request):
1. **Library = a process-wide content-addressed cache** (`mc_worldgen_config::stamps`): the world store loads `worldgen/stamps/*.stamp` on
   open, packs and the Studio register into it, the generator looks stamps up by sha. A stamp that is not in the library is skipped (no crash).
   `WorldGenStore::add_version` writes every referenced stamp into the world folder and refuses a config whose stamp is missing.
2. **Packs** carry `worldgen/stamps/<name>.stamp` (MAX_ENTRIES 96, 64 stamps, 512 KiB each); `write_pack` takes the bytes from the library, `read_pack`
   registers them and refuses a config whose stamp is not in the pack. `.mcsp` content packs do not carry stamps yet.
3. Scale is **horizontal only**; heights change with `amplitude` (a taller volcano is a bigger amplitude, not a bigger size). `falloff` feathers
   **inward** from the stamp edge. `blend` is applied per placement in lattice order (x, then z): `max` / `min` start from 0 (stamps only raise / only lower).
4. Cave stamps: y is a hash draw inside `min_y..max_y` (the range is the jitter), rotation about y only (no "any axis" yet), mirror in x. The
   stamps carver (`ExtraKind::Stamps`) and the cave graph `scatter` node use different owner ids, so they place differently.
5. Terrain stamp heights are added in blocks to the biome's height offset after the shaping terms / graph, weighted by the biome's share (like a
   graph offset; not converted for the stretched tall world).
6. A biome with stamps counts toward the 16 shaped biomes (same limit as shaping / graph).
7. Sculpt window = a full-window overlay with a software-projected mesh (egui painter, no GL), not the maximised preview dock; volumes are drawn as
   surface points. Saving makes a new sha; "point the entries at the new version" (default on) rewrites the config's `stamp.sha`.
8. Studio's own stamps live in `%APPDATA%/mc-world-studio/stamps` (`MC_STUDIO_STAMPS` overrides).
9. `COMPAT` not bumped: only the server / Studio read the stamps; the client receives chunks.

Open (not built): "grab from preview" start shape; test-bed regeneration with the stamp placed once on release; carve/fill brushes picked on a
3D x-ray of the real generator; cave stamps with any-axis tilt; stamps in `.mcsp` content packs; budget numbers on the VM (terrain +10 %, carver
1.0 ms) not measured; fuzz of random stamp lists in `exactness_fuzz.rs`.
