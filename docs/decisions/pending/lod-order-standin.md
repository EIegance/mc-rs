# lod-order-standin (LOD-ORDER + LOD-STANDIN, 2026-11-25)

User decisions (recorded verbatim in docs/extensions/lod/V2-PLAN.md): stand-in "Yes, never a gap"; near detail "Quick land, then details".

Choices the spec did not settle:
- **Ring numbers.** Base (level >= 4) = ring 0; the other leaves go in rings by distance, width = 2 leaf sizes of the leaf level at the ring's first leaf. A chain
  ancestor (and its siblings) takes the ring of the nearest leaf under its PARENT (`lod_order.rs`): the walk refines a node only when its four children are ready,
  so the chain of a ready ring must be complete or the near leaves would sit under a giant stand-in.
- **"level_finest_first".** Applied to leaves; the chain ancestors (non-leaves) of a ring go first, coarsest first, so a stand-in exists while the ring's leaves load.
  Horizon class / "behind" sort before the level (as in the key), inside a ring.
- **Gate.** Local seed only (a server round trip is not gated, only ordered). "Ready" for the 95 % rule = ready OR answered and not stale (a node that cannot be
  meshed does not stall the next ring). When the released rings hold no ask, the nearest unreleased ring is asked anyway (no stall).
- **Quick then populated.** One populating `SeedSource` now takes a mode per node (`want_modes`); level 0/1 are made as the quick land (stats stamp) first, the
  landing re-asks them (node_stale: the quick land stays drawn, the fade replaces it), the populated pass sorts `POPULATE_LAG` = 2 rings out. A quick ask never
  replaces a cached populated node (counts as made). Setting `lod_seed_populate=off`: quick only, as before.
- **Stand-in.** `too_coarse` kept as code behind `Selection::hide_coarse` (default off, `MC_LOD_HIDE_COARSE=1` = old rule) so the old tests stay as the A/B proof.
  Dead machinery to remove once tonight's pictures are accepted (uniform lane `sel.w` < 0 = off).
- No COMPAT bump: no packet, block id or world-format change (the stats stamp for levels 0/1 existed already).

Cost to measure: the walk now probes the four children of every ancestor of a section (the old rule skipped it for hidden nodes): GPU ms of `cs_cull`.

OPEN (needs the renderer, blocked on LOD-ATOMIC): the quick land -> populated swap of a node is an INSTANT mesh swap. The user's rule (dither only for swaps of terrain already on
screen) wants it crossfaded with the Level Blend crossfade. Design: `LodRenderer::upload` of a key that is resident keeps the old entry as a ghost (own table slot, flag +
swap stamp in the spare entry words) until `retire_at`; `cs_cull` gives the ghost the stand-in role (ROLE_FADE, code_f from the stamp) and the new entry ROLE_CHILD (code_c), the
same complementary pixel sets the stand-in -> children swap uses; the CPU path and `cull::reference` mirror it; the ghost is freed after `BIRTH_MS`. It rides on LOD-ATOMIC's
"keep the old entry until the new one is set" (`upload` / `apply_pending_quads`), which a parallel builder is rewriting, so it was not built here.
