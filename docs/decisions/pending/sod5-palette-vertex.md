## D-pending: SOD-5, the exact palette vertex (`vk_vertex_palette`, default on)

**What.** The Vulkan native terrain's vertex goes from 28 to 16 bytes with no change to the picture. A section layer keeps one palette of the distinct
`f32` bit patterns of its x, y, z, u, v (a storage buffer, binding 6; one buffer for all regions, sub-allocated by `Book`, grown by a GPU copy, frees
deferred by the frames in flight like the arenas). A vertex holds five `u16` indices, block/sky light (2 x u8) and rgba: `[x y z u v | light | rgba]` = 16 B.
The shader (`terrain.wgsl`, new entry point `vs_pal`; `vs_main` and `vs_pal` share `place()`, which is the old body unchanged) fetches the floats from the palette,
so the values are the mesher's own bits and the NoContraction matrix chain is untouched. The layer of the pass (`grp.z`) picks `pal0` / `pal1` of the section's table
entry (the old `pad0` / `pad1`). The VK11 cull table, the draw commands, the index buffer and the octree are unchanged (they count vertices, not bytes).

**Where it is made.** `vertex::encode_palette` (open-addressing dedup of the bit patterns, `-0.0` and NaN payloads kept apart) runs on the meshing workers right after
`compact_layer` while `vertex::palette_encoding()` is on (`CompactLayer::palette`). A layer that arrives without one (prepared before a switch) is encoded in
`Inner::upload_section`. Overflow (> 65536 distinct values, which no 1.6.4 mesh comes near: tens to a few thousand a layer) gives the *raw* form: the vertex holds its
number, the palette holds the five values of every vertex unshared (bit-exact, bigger than 28 B for that layer). The brief said "falls back to 28 B for that
section"; arenas have one stride, so a 28-byte section cannot live among 16-byte ones without a second arena set. The raw form is the same exactness at a cost nobody pays.

**Option.** `vk_vertex_palette=on|off` (env `MC_GFX_VK_VERTEX_PALETTE`), default on; in-game row "Compact Vertices" (Rust Graphics > Performance, the Renderer page is
full), launcher checkbox, `GRAPHICS_KEYS` + file order. A change is live: `Terrain::set_vertex_palette` (queued in the emulator's command stream) drops every
section (arenas change stride; `PhysArena::stride`, a new buffer without a copy; pipelines keyed with bit 7) and `vk_backend::vertex_palette_generation` makes the game
mesh every section again (`Game::reload_renderers`, the terrain_path switch's way). The picture is blank until the world is meshed again, as after a terrain_path switch.

**Stats.** `TerrainStats::{vertex_bytes, palette_bytes, vertex_stride}` and a fourth F3 line ("VK vertices: 16 B each, 39 350 B a section ...").

**Evidence.**
- `MC_GFX_DIFF=vertex_palette:N:seed` (`palette_diff.py`; the two forms cannot be interleaved because a switch re-meshes, so all cameras are drawn in the 28-byte form,
  the key is switched, the same cameras are drawn again, frames compared by hash), Vulkan, CPU draw lists (`--gpu-culling off`; the GPU lists' append order is
  not deterministic even 28 B against 28 B: explore had 1 of 300 cameras differ with `off,off`, 2 of 300 with `off,on`, none at the other cameras):
  watertight on: occl_caves 2000/2000, sg_cave 2000/2000, sg_mountain 500, sg_village 500, explore 500 identical; watertight off: the same 5 scenes x 500 identical;
  blocks1c/e/g/i/k/m/o, water, ice, forest, leaves_big, overhang_b: 100/100 each; view_water 99/100 (camera 0 differs also 28 B against 28 B: the scene's first frame
  of a phase, not the vertex form).
- `crates/render-vk/tests/terrain_palette.rs` (lavapipe, validation layer 0/0): 7 sections in 2 regions, both layers, odd values (1/9, 0.12501953, plants), a 20 000-quad
  section that takes the raw form, 24 random cameras x watertight on/off: 28 B, worker-made palettes, palettes made at the upload, 28 B again after a palette run: byte-identical.
  Unit tests: bit-exact round trip incl. NaN payloads, -0.0, subnormals, exactly 65536 values still 16-bit, raw above, palette allocator holds frees back with the section.
- Real worlds (stats line): explore 68 342 -> 39 350 B a section (136.8 -> 78.8 MB, palettes 0.6 MB, -42.4 %), sg_mountain 118 775 -> 68 154 (-42.6 %), occl_caves 60 152 -> 34 476.
- `terrain_bench --palette ab` (dense, 8405 sections, PC RTX 4060 Ti, 3 interleaved rounds, another agent's client ran on the GPU: ratios only): lattice geometry
  (positions on the 1/16 grid, a few sprite uv, like a mesher) 237.8 -> 153.4 MB (-35.5 %), GPU ms -8.0 % (facing buckets), -4.8 % (GPU culling), -13.8 % (nothing culled, vertex-bound);
  random floats (the palette's worst case, ~1 300 values a section) -25.0 %, GPU -10.4 / -8.3 / -13.4 %; at 2560x1440 -4.0 / -2.7 / -12.4 % (lattice). The dev PC has bandwidth to spare and is
  CPU-bound; on an iGPU the 12 saved bytes of 28 are what counts. The frame (wall) times carry the other agent's load (+-25 %) and show no trend.
- Encoder cost: +19 us a section (lattice) / +33 us (random) on top of the 28-byte conversion (~29 us) and the ~500 us a section takes to mesh: ~4 %, on the workers.

**Alternatives.** (a) Quantised 16-bit positions/uv (VK9's 16 B): no, VKDIFF moved texel edges. (b) Palette inside the region arena: needs a descriptor per arena. (c) A
second arena set for wide sections: the raw form is simpler. (d) One palette per section for both layers: the layers are made by separate workers' calls.
