# lod-forest (2026-11-17, code only, not compiled)

- Statistical trees at EVERY seed level, tree-shaped at levels 0-1, instead of the real population near (V2-7): the 30 minute scope. The
  user's answer ("real vanilla population near") is still open; this is the far half plus a stand-in near.
- A tree stays inside its chunk (no neighbour generation); tries under an earlier canopy are dropped (vanilla-like density, same at all levels).
- Levels 4+ always put the canopy voxel over the ground's own voxel (real mips would lose half the canopies inside the ground voxel): look first.
- `Sampler::forests` is off under `cfg!(test)` of mc-core so the older sampler tests keep their bare-generator reference.
- `SAMPLER_VERSION` 3. Far grain picks level-0 texels (T4, first half); the render-vk tier C picture hashes must be re-pinned.
- `lod_plants` was already default on in the registry: nothing to change.
Details and the builder's list: `docs/extensions/lod/FORESTS.md`.
