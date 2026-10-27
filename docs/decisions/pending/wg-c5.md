# WG-C5: World Studio blend preview (decisions)

- Code: `world-studio/src/blend_preview.rs` (engine + job, tests in `blend_preview/tests.rs`), `view3d.rs` (the "Blend preview" row, status),
  `mesh.rs` (seam tint + line), `voxel.rs` (`ChunkBlocks.origin`), `gen3d.rs` (`populate_area` = stage 2 pulled out, shared). No setting (an
  app feature; nothing in the game or server changed).
- **Exactness by reuse, not re-implementation.** The preview builds a scratch "mirror" of the real world (temp folder: the world's
  `worldgen/` versions, the saved chunks around the point as region files, the world's `data/*.dat`), runs the server's own
  `WorldGenSetup::publish(draft)` (= publish + activate: frontier from the mirror's region files), then loads the area through `World::load_chunk`
  with a `ChunkSource` set up as the host does. Tests compare every chunk (ids, metadata, biomes) with the same steps on a full copy of the
  world (offline, a world without `worldgen/`, far from every saved chunk, and live through a fake admin server): identical.
- Read-only offline: the real folder is read through `RegionStorage` (never flushed), `session.lock` is neither taken nor required (a
  listing of names/sizes/mtimes is unchanged after a preview, test). A held lock is shown by the app's existing note on opening the world.
- Margin: the saved chunks are read for the area + the load ring + 16 chunks (the widest carve reach, C3). Live: one `chunks(area)` request per
  16 x 16 block (<= 256), so a 16-chunk area is ~9 requests; the server answers them on its tick (8 jobs per tick). Scratch folder removed at the end.
- A world without a `worldgen/` folder (the extension was never on): the mirror gets a vanilla version 0 of the level type, as a server that switches
  the extension on would make; its chunks (no stamp) are "vanilla" for the exact continuation.
- Live gaps: `world_info` has no generator type (assumed `default`; Large Biomes / 1.1 worlds are only right offline) and no biome registry (vanilla);
  saved structure data is only used when the server runs on this PC (`<picked>/data` or `<picked>/<level>/data`).
- Load order is the 3D preview's (nearest the middle first), "one valid order" (question 12); a real server's order differs, so decoration
  at chunk borders can differ in detail. Area limited to 32 x 32 (all chunks decorated, no Far ring).
- Classification: saved = existed in the world; blended = generated chunk with `gen_blended` (terrain zone, 6 chunks / 96 blocks); new = the rest
  (a chunk that only got old-config carvers counts as new, as in C3). Band width shown = the largest distance (blocks) from a blended chunk's grid
  points to the nearest saved chunk column ("up to N blocks (M chunks)").
- UI: checkbox "Blend preview" (needs an opened world folder or a live connection; superflat refused), "Seam highlight" (blended chunks multiplied
  toward orange, magenta line on the top faces along the border, both sides), "Go to the edge of the explored land" (nearest saved/unsaved chunk
  border from the region headers; live only when the server folder is on this PC). Hooks: `MC_STUDIO_3D=...;blend=1;seam=0`, `MC_STUDIO_SIZE=WxH`.
- Left: a 2D map overlay of the explored chunks; Far (terrain-only) chunks beyond 32; caching the mirror between pans (each move/edit reruns the
  whole job, ~0.4-1.2 s for 8 x 8 .. 20 x 20 chunks on the demo world).
- Screenshot: `docs/extensions/worldgen/img/c5_blend_preview.png` (demo world: 8 x 8 saved chunks; draft with vertical scale 1500; saved on the
  right, magenta line, orange blend band, new terrain on the left because the camera looks from the north).
