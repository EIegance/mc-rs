# LOD playtest 1115 (L1, L4, L8, L12): decisions

Branch of batch 10 + this slice. Notes: `U:/mcwt/reports/playtest-0713-notes.md`.

- **L1 fog curve.** The distant terrain's shader now includes `shaders/parts/lod_fog.wgsl` (same file text as the LK-7 branch `worktree-agent-a3c4d90a32c1d6c66`,
  plus the same `build.rs` `//#include` step): every fog mode of the terrain pass, the custom curve (mode 4) included, from the same `curve` points. Colour,
  start/end and density were already the terrain pass' (`vk_terrain.rs` hands the same `Fog`). The curve lane is appended after the 8 KB cover mask here (LK-7
  replaces the mask by a buffer and puts the lane in its place: a trivial conflict, keep LK-7's layout and its test constant).
- **L4 seedgen on servers.** New plugin channel `MCRS|Gen` (`mc_net::gen_channel`, fragments of `SeedInfo::to_wire`: seed, bounds, engine + sampler version, deflated
  config JSON); server property `lod-share-worldgen` (default true, Restart, dedicated rows); COMPAT 36 -> 37. The client registers the channel always, reads the
  message on a thread (`LodClient::offer_seed_wire`) and the existing `SeedSource` starts for a server that does not fill the cache itself (not server fed).
  Gaps (recorded, not solved): (1) the config sent is the ACTIVE version's (same as single player's `from_save`): a world whose older chunks were made by an older
  config shows the newer terrain in the far field, and blend-frontier regions are not blended; (2) the content packs' worldgen part is not sent separately: the S1
  sampler makes no structures or population, so it reads none (it goes with L3, seedgen population); (3) no hash/blob cache: the message is resent per join
  (typically a few tens of kB deflated); (4) the `client-built` cache is still wiped per connection, so seed sections are regenerated each session; (5) a
  Nether / End / superflat world sends nothing (superflat has no seed terrain; real chunks are all there is).
- **L12 world types.** The sampler no longer rejects anything: Beta 1.7.3 regions (Wonders, Beta Lands: chunks in the core are the Beta generator's, the edge
  bands the generator's blend, via `OverworldGenerator::beta_core_raw` / `beta_touches`) and the whole-world Beta mode (`BetaGenerator::generate_surface`, no
  caves). Level 2+ nodes over Beta chunks are made from the whole chunk (a few ms each) instead of a density column, so a far node that lies over a Beta
  region costs more than a vanilla one.
- **L8 dark areas.** `server_relight` / `server-relight` default is now ON (registry, integrated start, dedicated property: absent = on, the file does not
  gain it; the start notice is gone). The client relight (`client_relight`, FileOnly, a fallback for servers without the fix) stays off: it costs CPU on every
  chunk and the server fix does it better. The seedgen sampler's light was checked (straight-down sky, correct for the surface); the LOD voxelizer/mips are the
  other builder's (`lod_vox.rs`, `mip.rs`): stale light of REAL chunks reaches the LOD from the chunk it is made from, so the relight default fixes that source.
