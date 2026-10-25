## D-pending: GFXFIX-2 Biome Blend radius (Video page, both renderers, live)

**What.** Key `biome_blend` (registry row on Video, Choice `0..7` labelled Off, 3x3, 5x5 ... 15x15, default `1` = vanilla's 3x3, env
`MC_GFX_BIOME_BLEND`, Live). `crates/client/src/biome_blend.rs` holds the radius and a generation (like `leaf_cull.rs`);
`gfx_options::apply_live` sets it, `Game::reload_renderers` remeshes when the generation moves.

**Mesher.**
- Radius 1 takes the old `tint_average` path untouched (one branch at `tint_value`).
- Other radii: per kind (grass / foliage / water) a summed-area table per channel over the (16 + 2r)^2 window of biome columns
  (`biome_blend::Sat`), built on the first tinted block of a section; each section column is O(1); the per-column result is cached in
  the SOD-3 `avg` cells. Colour is memoised per biome id while the window is read. Storage is pooled in the SOD-12 `scratch`.
- Columns outside the section (any caller) take the direct sum `biome_blend::average`, which is also the brute-force reference.
- Tall grass (meta != 0) and vines take the radius too when r != 1 (they use their own column in vanilla and keep it at r = 1).
- Block-break chips (`particles/display.rs`) use the same `average` for leaves / water / tall grass / vines (at r = 1 the same 3x3 as before).

**Evidence.**
- Mesh hash (`mesh_bench/hash.rs`, `MC_MESH_HASH=1`, all bench worlds incl. swamp / river / tint_soup, fancy and fast, 20 sets):
  total `6b01863510fb4a0d` on this branch and on main's `block_renderer.rs` / `display.rs`: identical.
- `biome_blend_meshes_are_identical`: tables vs direct sum equal for r 0..=7, from the world and from a `MeshInput`-style copy (no read escapes).
- `the_biome_blend_radius_gives_the_brute_force_average`, `biome_blend` unit tests: summed-area == brute force, r = 1 == vanilla's /9.
- Cost (`MC_MESH_BENCH=1`, `biome_blend_bench`, oracle VM, release, per drawn section 530-590 us): r = 7 is +0.5 to +0.65 % on explore / forest /
  jungle / swamp / river and about -0.2 % on the tint soup (noise); r 0 is -0.1 to -0.9 %. The radius is not a cost.
- Screens: `biome_border` (oracle capture, seed 1, forest / swamp / taiga shore) 0.000 %; Rust-only `xfix_blend0` / `xfix_blend3` / `xfix_blend7`.

**Alternatives.** A sliding-window box blur (O(1) per column too, but needs a second pass and a per-row buffer) or per-column direct sums
(225 reads per column at r = 7) were not used: the table is simpler and costs under 1 %.

**Seen, not fixed.** Earlier camera views of the biome_border world showed a 0.1 to 0.8 % mismatch on some leaves (red patches in the diff on
a big oak's leaves) that is identical on main (same figures with main's `block_renderer.rs`), so it is not from this slice; the final
view avoids them. Worth an audit of leaves vs the oracle.
